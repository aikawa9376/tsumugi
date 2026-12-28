//! One window's socket: what is told goes out on it, and what the window asks
//! is brought to Chromium's UI thread.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::BufReader;
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use cef::*;
use tsumugi_cef::{Ask, PROTOCOL, Place, Tell};

use crate::pages;

/// How long Chromium waits for the window's answer before it takes it for no.
const ANSWER_WITHIN: Duration = Duration::from_secs(5);

pub enum Answer {
    Navigate(bool),
    Popup(Option<Place>),
    Download(Option<PathBuf>),
}

pub struct Link {
    /// Tells the link apart from those of other windows.
    pub id: u64,
    out: Mutex<UnixStream>,
    /// The questions the window has not answered yet.
    questions: Mutex<HashMap<u64, SyncSender<Answer>>>,
    next: AtomicU64,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Link {
    /// Connect to the window listening on `socket` and serve it until it
    /// closes the connection.
    pub fn open(socket: &Path) -> std::io::Result<Arc<Self>> {
        static LINKS: AtomicU64 = AtomicU64::new(1);
        let stream = UnixStream::connect(socket)?;
        let link = Arc::new(Self {
            id: LINKS.fetch_add(1, Ordering::Relaxed),
            out: Mutex::new(stream.try_clone()?),
            questions: Mutex::default(),
            next: AtomicU64::new(1),
        });
        link.tell(&Tell::Ready {
            protocol: PROTOCOL,
            wayland: crate::wayland(),
        });
        let serving = link.clone();
        std::thread::Builder::new()
            .name("window".into())
            .spawn(move || serving.listen(stream))?;
        Ok(link)
    }

    pub fn picture(&self, file: &std::fs::File, tell: &Tell) {
        let mut out = lock(&self.out);
        if tsumugi_cef::pictures::send(&mut out, file, tell).is_err() {
            let _ = out.shutdown(Shutdown::Both);
        }
    }
    pub fn tell(&self, tell: &Tell) {
        let mut out = lock(&self.out);
        if tsumugi_cef::write(&mut *out, tell).is_err() {
            // Ends `listen` too, which takes the window's pages away.
            let _ = out.shutdown(Shutdown::Both);
        }
    }

    /// What the window answers to the message `question` makes, or none when
    /// it does not. The UI thread waits here, so the answer comes past it.
    pub fn ask(&self, question: impl FnOnce(u64) -> Tell) -> Option<Answer> {
        self.ask_within(question, ANSWER_WITHIN)
    }

    fn ask_within(&self, question: impl FnOnce(u64) -> Tell, within: Duration) -> Option<Answer> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (give, take) = sync_channel(1);
        lock(&self.questions).insert(id, give);
        let question = question(id);
        self.tell(&question);
        let answer = take.recv_timeout(within).ok();
        lock(&self.questions).remove(&id);
        // A delivery that won the lock just after the timeout has already
        // sent its answer. Take it so a popup always has an owner.
        let answer = answer.or_else(|| take.try_recv().ok());
        // The window lists the download before answering. Chromium never
        // starts it after a timeout, so no completion will follow.
        if answer.is_none()
            && let Tell::Downloading { download, .. } = question
        {
            self.tell(&Tell::Downloaded {
                download,
                ok: false,
            });
        }
        answer
    }

    /// A window that already made room for a refused popup needs it closed.
    fn deliver(&self, question: u64, answer: Answer) -> Option<Place> {
        let mut questions = lock(&self.questions);
        if let Some(give) = questions.remove(&question) {
            let _ = give.send(answer);
        } else if let Answer::Popup(place) = answer {
            return place;
        }
        None
    }

    fn listen(self: Arc<Self>, stream: UnixStream) {
        let mut from = BufReader::new(stream);
        loop {
            let (question, answer) = match tsumugi_cef::read(&mut from) {
                Ok(Some(Ask::Navigate { question, allow })) => (question, Answer::Navigate(allow)),
                Ok(Some(Ask::Popup { question, place })) => (question, Answer::Popup(place)),
                Ok(Some(Ask::Download { question, path })) => (question, Answer::Download(path)),
                Ok(Some(ask)) => {
                    on_ui(self.clone(), Some(ask));
                    continue;
                }
                Ok(None) | Err(_) => break,
            };
            if let Some(place) = self.deliver(question, answer) {
                let late = Ask::Popup {
                    question,
                    place: Some(place),
                };
                on_ui(self.clone(), Some(late));
            }
        }
        // Whoever waits is let go: no answer will come.
        lock(&self.questions).clear();
        on_ui(self, None);
    }
}

fn on_ui(link: Arc<Link>, ask: Option<Ask>) {
    post_task(
        ThreadId::UI,
        Some(&mut Asked::new(link, RefCell::new(Some(ask)))),
    );
}

wrap_task! {
    struct Asked {
        link: Arc<Link>,
        ask: RefCell<Option<Option<Ask>>>,
    }

    impl Task {
        fn execute(&self) {
            match self.ask.take() {
                Some(Some(Ask::Popup { place: Some(place), .. })) => {
                    self.link.tell(&Tell::Closed { page: place.page });
                }
                Some(Some(ask)) => pages::asked(&self.link, ask),
                Some(None) => pages::disconnected(&self.link),
                None => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn connected() -> (Link, UnixStream) {
        let (out, window) = UnixStream::pair().unwrap();
        let link = Link {
            id: 1,
            out: Mutex::new(out),
            questions: Mutex::default(),
            next: AtomicU64::new(1),
        };
        (link, window)
    }

    #[test]
    fn a_popup_offered_after_timeout_must_be_closed() {
        let (link, _window) = connected();
        let ask = |question| Tell::Popup {
            page: 2,
            question,
            url: "about:blank".into(),
            size: None,
        };
        assert!(link.ask_within(ask, Duration::ZERO).is_none());
        let place = Place {
            page: 7,
            parent: 3,
            size: [800, 600],
        };
        assert_eq!(link.deliver(1, Answer::Popup(Some(place))), Some(place));

        let (give, take) = sync_channel(1);
        lock(&link.questions).insert(2, give);
        assert_eq!(link.deliver(2, Answer::Popup(Some(place))), None);
        assert!(matches!(take.try_recv(), Ok(Answer::Popup(Some(p))) if p == place));
    }

    #[test]
    fn a_timed_out_download_ends_even_when_the_window_answers_late() {
        let (link, window) = connected();
        let ask = |question| Tell::Downloading {
            page: 2,
            question,
            download: 7,
            url: "https://a.test/file".into(),
            name: "file".into(),
        };
        assert!(link.ask_within(ask, Duration::ZERO).is_none());
        drop(link);

        let mut from = BufReader::new(window);
        assert_eq!(tsumugi_cef::read(&mut from).unwrap(), Some(ask(1)));
        assert_eq!(
            tsumugi_cef::read(&mut from).unwrap(),
            Some(Tell::Downloaded {
                download: 7,
                ok: false,
            })
        );
    }
}
