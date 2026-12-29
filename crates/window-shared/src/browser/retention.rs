//! What a browser page freed to give back memory keeps to come back as it
//! was: its address, its scroll position and the address its bar was being
//! typed into. The policy that names the pages is the core's.

use std::cell::RefCell;
use std::collections::HashMap;
use std::time::{Duration, Instant};

use tsumugi_core::browser::retention::Retention;
use tsumugi_core::content::BrowserId;

/// What a freed page keeps.
#[derive(Debug, Clone, PartialEq)]
pub struct Saved {
    /// The address as the environment itself writes it.
    pub address: String,
    pub scroll: [f64; 2],
}

#[derive(Default)]
struct Keep {
    retention: Retention,
    saved: HashMap<BrowserId, Saved>,
    /// What was typed into each page's address bar and not yet entered.
    typed: HashMap<BrowserId, String>,
}

impl Keep {
    fn free(&mut self, id: BrowserId, saved: Saved) {
        self.saved.insert(id, saved);
        self.retention.free(id);
    }

    fn take(&mut self, id: BrowserId) -> Option<Saved> {
        self.retention.thaw(id);
        self.saved.remove(&id)
    }

    /// The page `id` is closed; what it kept is let go, and the address it
    /// was freed at is handed back.
    fn forget(&mut self, id: BrowserId) -> Option<String> {
        self.typed.remove(&id);
        self.saved.remove(&id).map(|saved| saved.address)
    }
}

thread_local! {
    static KEEP: RefCell<Keep> = RefCell::new(Keep::default());
    static STARTED: Instant = Instant::now();
}

/// Where a page says it is scrolled to: `scroll:<x>,<y>`, in pixels from the
/// top left of the document.
pub fn scrolled(message: &str) -> Option<[f64; 2]> {
    let (x, y) = message.strip_prefix("scroll:")?.split_once(',')?;
    let at = [x.parse::<f64>().ok()?, y.parse::<f64>().ok()?];
    at.iter().all(|v| v.is_finite() && *v >= 0.0).then_some(at)
}

/// What the page `id` kept when it was freed, still waiting to be loaded again.
pub fn saved(id: BrowserId) -> Option<Saved> {
    KEEP.with(|keep| keep.borrow().saved.get(&id).cloned())
}

/// The pages freed now.
pub fn freed() -> std::collections::HashSet<BrowserId> {
    KEEP.with(|keep| keep.borrow().saved.keys().copied().collect())
}

/// The page `id` is made again: what it kept is handed over to load.
pub fn take(id: BrowserId) -> Option<Saved> {
    KEEP.with(|keep| keep.borrow_mut().take(id))
}

/// The page `id` closed. Its address, when it was freed, is what to reopen.
pub fn forget(id: BrowserId) -> Option<String> {
    KEEP.with(|keep| keep.borrow_mut().forget(id))
}

/// `text` is what is typed into the address bar of the page `id` and not yet
/// entered; none when the bar shows the page's own address.
pub fn type_into(id: BrowserId, text: Option<String>) {
    KEEP.with(|keep| {
        let mut keep = keep.borrow_mut();
        match text {
            Some(text) => keep.typed.insert(id, text),
            None => keep.typed.remove(&id),
        };
    });
}

/// What is typed into the address bar of the page `id` and not yet entered.
pub fn typed(id: BrowserId) -> Option<String> {
    KEEP.with(|keep| keep.borrow().typed.get(&id).cloned())
}

/// Takes in how the pages of `listed` stand now, and names those to free:
/// the ones out of view for `idle_for` that `can_free` lets go of.
pub fn due(
    listed: &[BrowserId],
    shown: impl Fn(BrowserId) -> bool,
    idle_for: Option<Duration>,
    can_free: impl Fn(BrowserId) -> bool,
) -> Vec<BrowserId> {
    let now = STARTED.with(|started| started.elapsed());
    KEEP.with(|keep| {
        let mut keep = keep.borrow_mut();
        keep.retention.observe(now, listed, shown);
        idle_for.map(|idle_for| keep.retention.due(now, idle_for, can_free))
    })
    .unwrap_or_default()
}

/// The page `id` was freed, and keeps `saved`.
pub fn free(id: BrowserId, saved: Saved) {
    KEEP.with(|keep| keep.borrow_mut().free(id, saved));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saved_at(address: &str, y: f64) -> Saved {
        Saved {
            address: address.into(),
            scroll: [0.0, y],
        }
    }

    #[test]
    fn a_freed_page_keeps_its_address_and_scroll_until_it_is_made_again() {
        let mut keep = Keep::default();
        let id = BrowserId::new();
        keep.retention.observe(Duration::ZERO, &[id], |_| false);
        keep.free(id, saved_at("http://localhost:3000/a", 480.0));
        assert!(keep.retention.is_free(id));
        assert_eq!(
            keep.take(id),
            Some(saved_at("http://localhost:3000/a", 480.0))
        );
        assert!(!keep.retention.is_free(id));
        assert_eq!(keep.take(id), None);
    }

    #[test]
    fn a_page_tells_where_it_is_scrolled_to_and_nothing_else_is_taken_for_it() {
        assert_eq!(scrolled("scroll:0,480.5"), Some([0.0, 480.5]));
        for message in [
            "scroll:",
            "scroll:1",
            "scroll:a,b",
            "scroll:-1,2",
            "scroll:NaN,1",
            "focus",
        ] {
            assert_eq!(scrolled(message), None, "{message}");
        }
    }

    #[test]
    fn what_is_typed_into_the_bar_is_kept_for_the_page_it_was_typed_in() {
        let (a, b) = (BrowserId::new(), BrowserId::new());
        type_into(a, Some("exam".into()));
        assert_eq!(typed(a).as_deref(), Some("exam"));
        assert_eq!(typed(b), None);
        type_into(a, None);
        assert_eq!(typed(a), None);
    }

    #[test]
    fn closing_a_freed_page_hands_back_its_address_and_forgets_the_rest() {
        let mut keep = Keep::default();
        let id = BrowserId::new();
        keep.free(id, saved_at("https://example.com/", 0.0));
        keep.typed.insert(id, "half".into());
        assert_eq!(keep.forget(id).as_deref(), Some("https://example.com/"));
        assert!(keep.typed.is_empty() && keep.saved.is_empty());
        assert_eq!(keep.forget(id), None);
    }
}
