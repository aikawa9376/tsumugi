//! Hidden pages freed to give back their views' memory: the freeing itself.
//! What a freed page keeps is in `tsumugi_window_shared::browser::retention`.

use std::rc::Rc;

use dioxus::prelude::ReadableExt;
use tsumugi_core::content::BrowserId;
pub(super) use tsumugi_window_shared::browser::retention::{
    Saved, forget, freed, saved, scrolled, take, type_into, typed,
};

use super::{Page, Pool};
use crate::bridge::AppCtx;

/// Whether the page can be let go of without losing work: nothing holds it,
/// no field in it was edited, and no note on it waits to be sent. A command
/// of an agent holds the page for as long as it runs.
fn idle(page: &Rc<Page>) -> bool {
    Rc::strong_count(page) == 1
        && !page.edited.get()
        && page.notes.borrow().is_empty()
        && !page.selection.borrow().armed
}

/// Free the pages that have gone unviewed for as long as the settings say.
/// `listed` is every page open, those of every worktree's layout included.
pub(super) fn sweep(app: AppCtx, pool: &mut Pool, listed: &[BrowserId]) {
    let shown = |id| app.content.peek().window_of_page(id).is_some();
    let due = tsumugi_window_shared::browser::retention::due(
        listed,
        shown,
        app.page_idle_limit(),
        |id| pool.pages.get(&id).is_some_and(idle),
    );
    for id in due {
        free(app, pool, id);
    }
}

fn free(app: AppCtx, pool: &mut Pool, id: BrowserId) {
    let Some(page) = pool.pages.remove(&id) else {
        return;
    };
    let url = page.view.url().unwrap_or_default();
    // A page that was restored while its work machine was away shows nothing
    // yet; the address it was to load is the one it keeps.
    let address = if url.is_empty() || url == "about:blank" {
        page.home.borrow().clone()
    } else {
        page.ports
            .borrow_mut()
            .shown(&url, |local| app.work_port(&page.environment, local))
    };
    let saved = Saved {
        address,
        scroll: page.scroll.get(),
    };
    tsumugi_window_shared::browser::retention::free(id, saved);
    // The view and the memory it holds go with the last hold on the page.
    drop(page);
}
