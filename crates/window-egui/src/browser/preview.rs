//! A file page never joins a browser profile or handles browser commands.
use super::{
    chromium::{self, Heard, Link},
    page::Page,
};
use crate::sidebar::Draw;
use eframe::egui::{self, Ui};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    mpsc,
};
use tsumugi_cef::{Ask, Reply, Surface, Tell};

pub(crate) struct Preview {
    waiting: mpsc::Receiver<Result<Link, String>>,
    link: Option<Link>,
    page: Page,
    url: String,
    movie: bool,
    server: tokio::task::JoinHandle<()>,
    pixels: Vec<u8>,
}

impl Drop for Preview {
    fn drop(&mut self) {
        self.server.abort();
        if let Some(link) = &self.link {
            link.ask(&Ask::Close {
                page: self.page.name,
            })
        }
    }
}

impl Preview {
    pub fn new(
        ctx: &egui::Context,
        url: String,
        server: tokio::task::JoinHandle<()>,
        movie: bool,
    ) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1 << 48);
        Self {
            waiting: chromium::start(ctx),
            link: None,
            page: Page::new(NEXT.fetch_add(1, Ordering::Relaxed)),
            url,
            movie,
            server,
            pixels: Vec::new(),
        }
    }

    pub fn media(&self, action: tsumugi_core::viewers::ViewerAction) {
        use tsumugi_core::viewers::{MovieState, ViewerAction as V};
        let Some(link) = &self.link else { return };
        let command = match action {
            V::PlayToggle => "v.paused ? v.play() : v.pause()".to_owned(),
            V::SeekBack => format!("v.currentTime -= {}", MovieState::SEEK),
            V::SeekForward => format!("v.currentTime += {}", MovieState::SEEK),
            _ => return,
        };
        self.page.input_script(
            link,
            &format!("((v)=>{{{command}}})(document.querySelector('video'))"),
        );
    }

    pub fn show(&mut self, ui: &mut Ui, draw: &Draw<'_>, scroll: f32, offset: Option<f32>) -> bool {
        let page = self.page.name;
        if self.link.is_none() {
            match self.waiting.try_recv() {
                Ok(Ok(link)) => {
                    link.ask(&Ask::Open {
                        page,
                        parent: 0,
                        size: self.page.size,
                        profile: Default::default(),
                        url: self.url.clone(),
                        scripts: vec![],
                    });
                    self.link = Some(link);
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ui.spinner();
                    return true;
                }
                _ => return false,
            }
        }
        let Some(link) = &self.link else { return false };
        while let Ok(heard) = link.heard.try_recv() {
            match heard {
                Heard::Gone | Heard::Told(Tell::Closed { .. } | Tell::Terminated { .. }) => {
                    return false;
                }
                Heard::Told(Tell::Title { title, .. }) if self.movie && title == "unsupported" => {
                    return false;
                }
                Heard::Picture {
                    frame,
                    size,
                    popup,
                    file,
                    ..
                } => {
                    let image = if popup {
                        &mut self.page.list
                    } else {
                        &mut self.page.picture
                    };
                    if let Some(gpu) = draw.gpu {
                        image.draw(gpu, size, &file, &mut self.pixels);
                    }
                    link.ask(&Ask::Release { page, frame });
                }
                Heard::Told(Tell::Navigating { question, url, .. }) => link.ask(&Ask::Navigate {
                    question,
                    allow: url.split('#').next() == Some(self.url.as_str()),
                }),
                Heard::Told(Tell::Popup { question, .. }) => link.ask(&Ask::Popup {
                    question,
                    place: None,
                }),
                Heard::Told(Tell::Downloading { question, .. }) => link.ask(&Ask::Download {
                    question,
                    path: None,
                }),
                Heard::Told(Tell::Surface { event, .. }) => match event {
                    Surface::Menu { id, .. } => self.page.reply(link, id, Reply::Command(None)),
                    Surface::Files { id, .. } => self.page.reply(link, id, Reply::Files(vec![])),
                    Surface::Script { id, .. } => self.page.reply(link, id, Reply::Text(None)),
                    Surface::Popup(_) | Surface::Cursor(_) | Surface::Tooltip(_) => {
                        self.page.surface(link, ui.ctx(), event)
                    }
                    _ => {}
                },
                _ => {}
            }
        }
        if let Some(y) = offset {
            self.page
                .input_script(link, &format!("window.scrollTo(0,{y})"))
        } else if scroll != 0. {
            self.page
                .input_script(link, &format!("window.scrollBy(0,{})", -scroll))
        }
        let rect = ui.available_rect_before_wrap();
        if self.page.draw(ui, rect, link) {
            self.page.focus(link, true)
        }
        true
    }
}
