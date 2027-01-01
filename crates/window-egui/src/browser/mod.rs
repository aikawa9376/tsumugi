//! The built-in browser: Tab::Browser (#540). Chromium draws the pages in a
//! program of its own, shared with the old window and its website data; the
//! pictures it makes are textures here.
use crate::{client::State, pane_router, part::Part, sidebar::Draw};
use eframe::egui::{self, Event, Ui};
use std::{
    cell::RefCell,
    collections::HashMap,
    path::PathBuf,
    sync::mpsc,
    time::{Duration, Instant},
};
use tsumugi_cef::{Ask, PageId, Place, Tell};
use tsumugi_core::{
    actions::Action,
    content::{Area, BrowserId, Opening, Tab, WindowId},
    effect::Effect,
    msg::Msg,
    state::ViewState,
};
use tsumugi_model::EnvironmentId;
use tsumugi_window_shared::browser::{
    address,
    closed::Closed,
    downloads::{self, Shelf},
    homes, profiles, reach, retention, reuse, viewport,
};

mod agent;
mod chromium;
mod keys;
mod markup;
mod notes;
mod page;
mod picture;
pub(crate) mod preview;
mod toolbar;
mod view;

use chromium::{Heard, Link};
use page::Page;

/// A tab's page with its toolbar.
#[derive(Default)]
struct Sheet {
    page: Page,
    environment: Option<EnvironmentId>,
    worktree: PathBuf,
    /// The work machine's own address, kept across disconnections and port
    /// forward changes.
    home: String,
    ports: reach::Ports,
    was_away: bool,
    typed: String,
    error: String,
    /// The search bar's words and what they found, while it is open.
    find: Option<toolbar::Find>,
    /// A profile being named.
    naming: Option<String>,
    /// Elements picked, notes on them and a still drawn on.
    feedback: notes::Feedback,
    /// Whether the address field takes the keys when it is next drawn.
    ask_address: bool,
    /// Whether it was drawn in this frame.
    seen: bool,
}

/// A window a script of a page opened, over the window.
struct Popup {
    owner: PageId,
    page: Page,
}

/// A paste on its way from the clipboard to a page.
struct Pasted {
    page: PageId,
    id: u64,
    text: String,
    html: String,
    png: Vec<u8>,
}

#[derive(Default)]
struct Pool {
    link: Option<Link>,
    starting: Option<mpsc::Receiver<Result<Link, String>>>,
    /// Why there is no Chromium, and when it was tried.
    failed: Option<(String, Instant)>,
    sheets: HashMap<BrowserId, Sheet>,
    popups: Vec<Popup>,
    /// The page the user gave the keys, by its name on the link.
    keys: Option<PageId>,
    /// Where pages opened for an address start.
    starts: HashMap<BrowserId, String>,
    closed: Closed,
    shelves: HashMap<Option<String>, Shelf>,
    /// The downloads running, by the name Chromium gave them.
    running: HashMap<u64, (Option<String>, String, PathBuf)>,
    pasted: Option<(mpsc::Sender<Pasted>, mpsc::Receiver<Pasted>)>,
    pastes: u64,
    chosen: Option<(mpsc::Sender<view::Chosen>, mpsc::Receiver<view::Chosen>)>,
    calls: u64,
    agent: agent::Agent,
    /// Fields of the toolbars drawn last.
    fields: Vec<egui::Id>,
    room: Vec<u8>,
}

thread_local! {
    // The pane, the part and the names of the tabs are one browser.
    static POOL: RefCell<Pool> = RefCell::default();
}

fn pool<T>(does: impl FnOnce(&mut Pool) -> T) -> T {
    POOL.with_borrow_mut(does)
}

#[cfg(target_os = "linux")]
pub(crate) fn failure() -> Option<String> {
    pool(|pool| pool.failed.as_ref().map(|(reason, _)| reason.clone()))
}

/// What a page's tab and row are called, once it is somewhere.
pub fn title(tab: &Tab) -> Option<String> {
    let Tab::Browser { id, .. } = tab else {
        return None;
    };
    POOL.with_borrow(|pool| {
        let sheet = pool.sheets.get(id)?;
        let at = if sheet.home.is_empty() {
            &sheet.page.address
        } else {
            &sheet.home
        };
        (!at.is_empty() && at != "about:blank").then(|| address::name_of(at))
    })
}

/// Whether a page has the keys, so that none is the window's.
pub fn has_keys(view: &ViewState) -> bool {
    POOL.with_borrow(|pool| pool.keyed(view).is_some())
}

/// What runs in every page before its own scripts, as in the old window.
fn scripts() -> Vec<String> {
    [
        include_str!("../../../window-shared/assets/js/browser.js"),
        include_str!("../../../window-shared/assets/js/browser-annotate.js"),
        include_str!("../../../window-shared/assets/js/browser-find.js"),
        include_str!("../../../window-shared/assets/js/browser-agent.js"),
    ]
    .map(Into::into)
    .into()
}

impl Pool {
    fn sheet(&mut self, name: PageId) -> Option<(&BrowserId, &mut Sheet)> {
        self.sheets.iter_mut().find(|(_, s)| s.page.name == name)
    }

    fn page(&mut self, name: PageId) -> Option<&mut Page> {
        if let Some(at) = self.popups.iter().position(|p| p.page.name == name) {
            return Some(&mut self.popups[at].page);
        }
        self.sheet(name).map(|(_, sheet)| &mut sheet.page)
    }

    /// The tab's page `name` belongs to.
    fn owner(&self, name: PageId) -> PageId {
        self.popups
            .iter()
            .find(|p| p.page.name == name)
            .map_or(name, |p| p.owner)
    }

    /// The page that has the keys as `view` stands.
    fn keyed(&self, view: &ViewState) -> Option<PageId> {
        let keys = self.keys?;
        let Some(Tab::Browser { id, .. }) = view.content.active() else {
            return None;
        };
        let shown = self.sheets.get(id)?.page.name;
        (view.content.focus == Area::Console
            && tsumugi_core::overlay::holder(view).is_none()
            && shown == self.owner(keys))
        .then_some(keys)
    }

    /// Starts Chromium where none runs, and tells whether one does.
    fn ready(&mut self, ctx: &egui::Context) -> bool {
        if let Some(Ok(started)) = self.starting.as_ref().map(mpsc::Receiver::try_recv) {
            self.starting = None;
            match started {
                Ok(link) => {
                    self.link = Some(link);
                    self.failed = None;
                }
                Err(why) => self.failed = Some((why, Instant::now())),
            }
        }
        if self.link.is_none() && self.starting.is_none() && self.failed.is_none() {
            self.starting = Some(chromium::start(ctx));
        }
        self.link.is_some()
    }

    fn hear(&mut self, draw: &mut Draw<'_>, ctx: &egui::Context) {
        if let Some((_, rx)) = &self.pasted {
            for p in rx.try_iter().collect::<Vec<_>>() {
                if let Some(link) = &self.link
                    && let Ok((ask, file)) =
                        tsumugi_cef::pictures::paste(p.page, p.id, &p.text, &p.html, &p.png)
                {
                    link.send(&ask, &file);
                }
            }
        }
        if let (Some((_, chosen)), Some(link)) = (&self.chosen, &self.link) {
            for (page, id, paths) in chosen.try_iter() {
                link.ask(&Ask::Input {
                    page,
                    event: tsumugi_cef::Input::Reply {
                        id,
                        reply: tsumugi_cef::Reply::Files(paths),
                    },
                });
            }
        }
        let Some(link) = self.link.take() else {
            return;
        };
        let mut gone = false;
        // Of the pictures waiting only the last of each page is drawn.
        let mut heard: Vec<_> = link.heard.try_iter().collect();
        let mut last = HashMap::new();
        for (at, heard) in heard.iter().enumerate() {
            if let Heard::Picture { page, popup, .. } = heard {
                last.insert((*page, *popup), at);
            }
        }
        for (at, heard) in heard.drain(..).enumerate() {
            match heard {
                Heard::Gone => gone = true,
                Heard::Told(tell) => self.told(&link, tell, draw, ctx),
                Heard::Picture {
                    page,
                    frame,
                    size,
                    popup,
                    file,
                } => {
                    let mut room = std::mem::take(&mut self.room);
                    if last.get(&(page, popup)) == Some(&at)
                        && let (Some(gpu), Some(drawn)) = (draw.gpu, self.page(page))
                    {
                        let to = if popup {
                            &mut drawn.list
                        } else {
                            &mut drawn.picture
                        };
                        to.draw(gpu, size, &file, &mut room);
                    }
                    self.room = room;
                    link.ask(&Ask::Release { page, frame });
                }
            }
        }
        if gone {
            self.ended();
        } else {
            self.link = Some(link);
        }
    }

    /// The program ended: each page opens again when it is loaded again.
    fn ended(&mut self) {
        self.popups.clear();
        self.agent.waiting.clear();
        self.keys = None;
        for (_, (profile, url, _)) in self.running.drain() {
            self.shelves
                .entry(profile)
                .or_default()
                .finished(&url, None, false);
        }
        for sheet in self.sheets.values_mut() {
            let address = std::mem::take(&mut sheet.page.address);
            sheet.page = Page::default();
            sheet.page.address = address;
            sheet.error = "The page process crashed — click Reload to open it again".into();
        }
    }

    fn told(&mut self, link: &Link, tell: Tell, draw: &mut Draw<'_>, ctx: &egui::Context) {
        match tell {
            Tell::Picture { .. } | Tell::Ready { .. } | Tell::Title { .. } => {}
            Tell::Surface { page, event } => {
                if let tsumugi_cef::Surface::Files { .. } = &event {
                    let (to, _) = self.chosen.get_or_insert_with(mpsc::channel);
                    view::choose(to, page, event, ctx);
                } else if let Some(page) = self.page(page) {
                    page.surface(link, ctx, event);
                }
            }
            Tell::Address { page, url } => {
                if let Some((id, sheet)) = self.sheet(page) {
                    let shown = match &sheet.environment {
                        Some(env) => sheet
                            .ports
                            .shown(&url, |local| draw.state.work_port(env, local)),
                        None => url.clone(),
                    };
                    reuse::at(*id, shown.clone());
                    if url != "about:blank" {
                        sheet.typed.clone_from(&shown);
                        sheet.home.clone_from(&shown);
                    }
                    sheet.page.address = url;
                } else if let Some(page) = self.page(page) {
                    page.address = url;
                }
            }
            Tell::Navigating { question, url, .. } => link.ask(&Ask::Navigate {
                question,
                allow: address::allowed(url),
            }),
            Tell::NewWindow { page, url } => {
                let page = self.owner(page);
                if address::allowed(url.clone()) {
                    link.ask(&Ask::Load { page, url });
                }
            }
            Tell::Popup {
                page,
                question,
                url,
                size,
            } => {
                let allowed = url.is_empty() || address::allowed(url);
                let place = allowed.then(|| {
                    let mut popup = Page::new(link.name());
                    let size = size.unwrap_or([600, 700]);
                    popup.size = size.map(|n| n.clamp(200, 1600));
                    let place = Place {
                        page: popup.name,
                        parent: 0,
                        size: popup.size,
                    };
                    self.keys = Some(popup.name);
                    let owner = self.owner(page);
                    self.popups.push(Popup { owner, page: popup });
                    place
                });
                link.ask(&Ask::Popup { question, place });
            }
            Tell::LoadStarted { page } => {
                // What was picked on the last document has gone with it.
                if let Some((_, sheet)) = self.sheet(page) {
                    sheet.feedback.selection.pending.clear();
                }
                if let Some(page) = self.page(page) {
                    page.loading = true;
                    page.edited = false;
                }
            }
            Tell::LoadFinished { page } => {
                let keys = self.keys;
                if let Some(page) = self.page(page) {
                    page.loading = false;
                    page.loads += 1;
                    if let Some([x, y]) = page.restore.take() {
                        link.ask(&Ask::Run {
                            page: page.name,
                            script: format!("window.scrollTo({x}, {y})"),
                        });
                    }
                    // The process that drew it since knows of no focus.
                    if keys == Some(page.name) {
                        page.focus(link, false);
                    }
                }
                // A page that has just loaded starts without the picker.
                if self
                    .sheet(page)
                    .is_some_and(|(_, sheet)| sheet.feedback.selection.armed)
                {
                    // The link is out of the pool while it is heard.
                    link.ask(&Ask::Run {
                        page,
                        script: "window.tsumugiInspector?.set(true)".into(),
                    });
                }
            }
            Tell::Message { page, text } => self.message(page, &text, draw),
            Tell::Evaluated { page, call, result } => {
                if let Some((_, waiting)) = self.agent.waiting.remove(&call) {
                    // Nobody is told where the page could not answer.
                    if let (agent::Waiting::Evaluated(to), Some(result)) = (waiting, result) {
                        let _ = to.send(result);
                    }
                } else if let Some((_, sheet)) = self.sheet(page)
                    && let Some(find) = &mut sheet.find
                {
                    find.answered(call, result.as_deref());
                }
            }
            Tell::Made { call, result, .. } => {
                if let Some((_, agent::Waiting::Made(to))) = self.agent.waiting.remove(&call) {
                    let _ = to.send(result);
                }
            }
            Tell::Downloading {
                page,
                question,
                download,
                url,
                name,
            } => {
                let owner = self.owner(page);
                let profile = self.sheet(owner).and_then(|(id, _)| profiles::chosen(*id));
                let home = tsumugi_model::paths::home();
                let said = std::fs::read_to_string(home.join(".config/user-dirs.dirs"));
                let folder = downloads::folder(&said.unwrap_or_default(), &home);
                let mut path = downloads::kept_as(&folder, &name);
                // Chromium says that it failed when the folder is not there.
                let _ = std::fs::create_dir_all(&folder);
                self.shelves.entry(profile.clone()).or_default().started(
                    url.clone(),
                    &mut path,
                    |path| path.exists(),
                );
                self.running.insert(download, (profile, url, path.clone()));
                let path = Some(path);
                link.ask(&Ask::Download { question, path });
            }
            Tell::Downloaded { download, ok } => {
                if let Some((profile, url, path)) = self.running.remove(&download) {
                    let shelf = self.shelves.entry(profile).or_default();
                    shelf.finished(&url, Some(path), ok);
                }
            }
            Tell::Focused { .. } => {}
            Tell::Terminated {
                page,
                out_of_memory,
            } => {
                if let Some((_, sheet)) = self.sheet(page) {
                    sheet.page.loading = false;
                    sheet.error = if out_of_memory {
                        "The page ran out of memory — click Reload to open it again".into()
                    } else {
                        "The page process crashed — click Reload to open it again".into()
                    };
                }
            }
            Tell::Closed { page } => {
                self.agent.waiting.retain(|_, (asked, _)| *asked != page);
                if self.keys == Some(page) {
                    self.keys = Some(self.owner(page)).filter(|owner| *owner != page);
                }
                self.popups.retain(|p| p.page.name != page);
            }
        }
    }

    /// What the page's own script tells the window of.
    fn message(&mut self, name: PageId, text: &str, draw: &mut Draw<'_>) {
        let perform = |action| Msg::Perform {
            action,
            key: None,
            probe: Box::default(),
        };
        // These are told by pages out of view too.
        if let Some(page) = self.page(name) {
            if text == "edited" {
                page.edited = true;
                return;
            }
            if let Some(at) = retention::scrolled(text) {
                page.scroll = at;
                return;
            }
        }
        match text {
            "workspace" => self.keys = None,
            "address" if self.keys == Some(name) => {
                self.keys = None;
                if let Some((_, sheet)) = self.sheet(name) {
                    sheet.ask_address = true;
                }
            }
            "find" if self.keys == Some(name) => draw.out.push(perform(Action::BrowserFind)),
            "reopen" if self.keys == Some(name) => draw.out.push(perform(Action::BrowserReopen)),
            "focus" | "blur" | "address" | "find" | "reopen" => {}
            text => {
                if let Some((_, sheet)) = self.sheet(name) {
                    if text == "annotation-cancel" {
                        sheet.feedback.selection.stop();
                    } else {
                        sheet.feedback.selection.receive(text);
                    }
                }
            }
        }
    }

    /// Opens the page of the tab at `url`, or points it there.
    fn load(&mut self, id: BrowserId, url: &str) {
        let Some(link) = &self.link else {
            self.starts.insert(id, url.into());
            self.failed = None;
            return;
        };
        let Some(sheet) = self.sheets.get_mut(&id) else {
            return;
        };
        sheet.error.clear();
        if sheet.page.name == 0 {
            sheet.feedback.selection.stop();
        }
        if sheet.page.name != 0 {
            link.ask(&Ask::Load {
                page: sheet.page.name,
                url: url.into(),
            });
            return;
        }
        let Some(environment) = &sheet.environment else {
            return;
        };
        let profile = profiles::chosen(id);
        let folder = profiles::directory(&chromium::data(), environment, profile.as_deref());
        let mut page = Page::new(link.name());
        // Scrolled back only where it comes back to where it was.
        page.restore = retention::take(id)
            .filter(|saved| saved.address == url)
            .map(|saved| saved.scroll);
        link.ask(&Ask::Open {
            page: page.name,
            parent: 0,
            size: page.size,
            profile: folder,
            url: url.into(),
            scripts: scripts(),
        });
        sheet.page = page;
    }

    /// Whether the page of `id` can be let go of without losing work.
    fn idle(&self, id: BrowserId) -> bool {
        self.sheets.get(&id).is_some_and(|sheet| {
            let page = &sheet.page;
            page.name != 0
                && sheet.feedback.idle()
                && !page.edited
                && !page.asks()
                && !page.address.is_empty()
                && page.address != "about:blank"
                && !self.popups.iter().any(|p| p.owner == page.name)
        })
    }

    /// Frees the page of `id`, which keeps where it was.
    fn rest(&mut self, id: BrowserId) {
        let Some(sheet) = self.sheets.get_mut(&id) else {
            return;
        };
        let from = std::mem::take(&mut sheet.page);
        sheet.page.address.clone_from(&from.address);
        retention::free(
            id,
            retention::Saved {
                address: from.address.clone(),
                scroll: from.scroll,
            },
        );
        if let Some(link) = &self.link {
            link.ask(&Ask::Close { page: from.name });
        }
        self.agent
            .waiting
            .retain(|_, (asked, _)| *asked != from.name);
        if self.keys == Some(from.name) {
            self.keys = None;
        }
    }

    /// Rests the pages that have gone unviewed for as long as the settings say.
    fn sweep(&mut self, view: &ViewState, open: &[BrowserId], ctx: &egui::Context) {
        let idle = view.config.settings.browser.memory_saver_idle();
        let shown = |id| view.content.window_of_page(id).is_some();
        for id in retention::due(open, shown, idle, |id| self.idle(id)) {
            self.rest(id);
        }
        // Nothing draws a frame by itself once the window is left alone.
        if idle.is_some() && open.iter().any(|id| !shown(*id) && self.idle(*id)) {
            ctx.request_repaint_after(Duration::from_secs(60));
        }
    }

    /// Closes the page of a tab that is gone.
    fn close(&mut self, sheet: Sheet) {
        let name = sheet.page.name;
        if let Some(link) = &self.link
            && name != 0
        {
            for popup in self.popups.iter().filter(|p| p.owner == name) {
                link.ask(&Ask::Close {
                    page: popup.page.name,
                });
            }
            link.ask(&Ask::Close { page: name });
        }
        self.popups.retain(|p| p.owner != name);
        self.agent.waiting.retain(|_, (asked, _)| *asked != name);
        if self.keys == Some(name) {
            self.keys = None;
        }
        if let Some(environment) = sheet.environment {
            self.closed
                .close(environment, sheet.worktree, sheet.page.address);
        }
    }

    fn paste(&mut self, ctx: &egui::Context, plain: bool) {
        let (Some(link), Some(page)) = (&self.link, self.keys) else {
            return;
        };
        self.pastes += 1;
        let id = self.pastes;
        // The page takes this for the user's own act while the clipboard is read.
        link.ask(&Ask::Input {
            page,
            event: tsumugi_cef::Input::BeginPaste(id),
        });
        let (tx, _) = self.pasted.get_or_insert_with(mpsc::channel);
        let (tx, ctx) = (tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let Ok(tsumugi_sys::desktop::Formats { text, html, image }) =
                tsumugi_sys::desktop::read_clipboard_formats()
            else {
                return;
            };
            let png = image.filter(|_| !plain).and_then(|(mime, bytes)| {
                if mime == "image/png" {
                    return Some(bytes);
                }
                let mut png = std::io::Cursor::new(Vec::new());
                let read = image::load_from_memory(&bytes).ok()?;
                read.write_to(&mut png, image::ImageFormat::Png).ok()?;
                Some(png.into_inner())
            });
            let _ = tx.send(Pasted {
                page,
                id,
                text,
                html: if plain { String::new() } else { html },
                png: png.unwrap_or_default(),
            });
            ctx.request_repaint();
        });
    }
}

#[derive(Default)]
struct Stage;

pub fn part() -> Box<dyn Part> {
    Box::<Stage>::default()
}

impl Part for Stage {
    fn effect(&mut self, state: &State, effect: Effect, out: &mut Vec<Msg>) -> Option<Effect> {
        match effect {
            Effect::LookForPageHome {
                environment,
                path,
                after,
            } if state.reaches(&environment) => {
                if let (Some(ctx), Some(runtime)) = (state.context(), &state.runtime) {
                    let hands = pool(|pool| pool.hands(ctx));
                    let link = state.link_in(&environment).cloned();
                    let handle = runtime.clone();
                    runtime.spawn(async move {
                        tokio::time::sleep(after).await;
                        // The look borrows the path across its asks, which a
                        // task that moves between threads cannot.
                        let looked = handle.clone().spawn_blocking(move || {
                            let there = link.and_then(|link| {
                                let ask = |ask: tsumugi_protocol::Ask| link.ask(ask);
                                handle.block_on(homes::there(&path, ask))
                            });
                            (path, there)
                        });
                        let Ok((path, there)) = looked.await else {
                            return;
                        };
                        let _ = hands
                            .on(move |_, draw, _| {
                                draw.out.push(Msg::PageHomeLookedFor {
                                    environment,
                                    path,
                                    there,
                                });
                            })
                            .await;
                    });
                }
            }
            Effect::OpenAddress {
                environment,
                worktree,
                url,
                how,
            } if state.reaches(&environment) => {
                let open = state.view.content.pages();
                pool(|pool| pool.open_at(&open, environment, worktree, url, how, out));
            }
            // What the settings send to the system's own browser.
            Effect::Open {
                environment,
                target,
            } if state.reaches(&environment)
                && ["https://", "http://"]
                    .iter()
                    .any(|s| target.starts_with(s)) =>
            {
                if let Some(ctx) = state.context() {
                    ctx.open_url(eframe::egui::OpenUrl::new_tab(target));
                }
            }
            Effect::OpenPort {
                environment,
                port,
                url,
            } if state.reaches(&environment) => match state.forward_port(&environment, port) {
                Ok(local) => {
                    if local != port {
                        out.push(Msg::Notice(format!(
                            "Forwarded port {port} of the work machine to localhost:{local}"
                        )));
                    }
                    let worktree = state.view.content.scratch().to_path_buf();
                    let open = state.view.content.pages();
                    pool(|pool| {
                        pool.open_at(&open, environment, worktree, url, Opening::Existing, out);
                    });
                }
                Err(text) => out.push(Msg::Notice(text)),
            },
            Effect::ReopenPage {
                environment,
                worktree,
            } => pool(|pool| match pool.closed.reopen(&environment, &worktree) {
                Some(url) => pool.open_at(&[], environment, worktree, url, Opening::Tab, out),
                None => out.push(Msg::Notice("No closed page to reopen".into())),
            }),
            Effect::Browser { environment, call } if state.reaches(&environment) => {
                if let (Some(ctx), Some(runtime)) = (state.context(), &state.runtime) {
                    pool(|pool| agent::start(pool, ctx, runtime, environment, call));
                }
            }
            Effect::FindInPage(_) => {
                if let Some(Tab::Browser { id, .. }) = state.view.content.active() {
                    pool(|pool| {
                        pool.keys = None;
                        if let Some(sheet) = pool.sheets.get_mut(id) {
                            sheet.find.get_or_insert_default().asked = true;
                        }
                    });
                }
            }
            other => return Some(other),
        }
        None
    }

    /// Before the tabs are drawn: what Chromium told since the last frame.
    fn work(&mut self, ctx: &egui::Context, draw: &mut Draw<'_>) {
        let open = draw.state.view.content.pages();
        pool(|pool| {
            let gone: Vec<_> = pool
                .sheets
                .keys()
                .filter(|id| !open.iter().any(|(_, page)| page.id == **id))
                .copied()
                .collect();
            let ids: Vec<_> = open.iter().map(|(_, page)| page.id).collect();
            if !gone.is_empty() {
                profiles::prune(&ids);
                viewport::prune(&ids);
            }
            for id in gone {
                reuse::forget(id);
                retention::forget(id);
                if let Some(sheet) = pool.sheets.remove(&id) {
                    pool.close(sheet);
                }
            }
            pool.fields.clear();
            pool.hear(draw, ctx);
            pool.visited(draw, ctx);
            pool.sweep(&draw.state.view, &ids, ctx);
        });
    }

    fn show(&mut self, ctx: &egui::Context, draw: &mut Draw<'_>) {
        pool(|pool| {
            view::popups(pool, ctx, draw);
            let focused = ctx.input(|i| i.focused);
            let keyed = pool.keyed(&draw.state.view).filter(|_| focused);
            let Some(link) = &pool.link else { return };
            for sheet in pool.sheets.values_mut() {
                if !std::mem::take(&mut sheet.seen) && sheet.page.shown {
                    // Picking ends with the page out of view.
                    if sheet.feedback.selection.armed {
                        sheet.feedback.selection.stop();
                        sheet
                            .page
                            .input_script(link, "window.tsumugiInspector?.set(false)");
                    }
                    sheet.page.show(link, false);
                    if pool.keys == Some(sheet.page.name) {
                        pool.keys = None;
                    }
                }
            }
            let pages = (pool.sheets.values_mut().map(|s| &mut s.page))
                .chain(pool.popups.iter_mut().map(|p| &mut p.page));
            for page in pages {
                page.focus(link, keyed == Some(page.name));
            }
        });
    }
}

impl Pool {
    /// Opens `url` in a page under `worktree`: the one there already, unless
    /// another is asked for.
    fn open_at(
        &mut self,
        open: &[(EnvironmentId, tsumugi_core::tree::nav::Page)],
        environment: EnvironmentId,
        worktree: PathBuf,
        url: String,
        how: Opening,
        out: &mut Vec<Msg>,
    ) {
        let there = matches!(how, Opening::Existing)
            .then(|| {
                reuse::existing(open, &environment, &worktree, &url, |id| {
                    self.starts.get(&id).cloned()
                })
            })
            .flatten();
        let thing = match there {
            Some(id) => Tab::Browser {
                environment: environment.clone(),
                worktree: worktree.clone(),
                id,
            },
            None => {
                let thing = Tab::browser(environment.clone(), worktree.clone());
                if let Tab::Browser { id, .. } = &thing {
                    self.starts.insert(*id, url);
                }
                thing
            }
        };
        out.push(Msg::Show {
            thing,
            place: Some(tsumugi_core::tree::Place::at(&environment, worktree)),
            how: Some(how),
        });
    }
}

#[derive(Default)]
pub struct Pane;

impl pane_router::Pane for Pane {
    fn input(&mut self, state: &State, _: &Tab, event: &Event, out: &mut Vec<Msg>) -> bool {
        pool(|pool| {
            let Some(name) = pool.keyed(&state.view) else {
                // As in the console: `i` writes into what is shown.
                if let (
                    Some(Tab::Browser { id, .. }),
                    Event::Key {
                        key,
                        pressed: true,
                        modifiers,
                        ..
                    },
                ) = (state.view.content.active(), event)
                    && *modifiers == egui::Modifiers::NONE
                    && matches!(key, egui::Key::I | egui::Key::A)
                    && let Some(sheet) = pool.sheets.get(id)
                    && sheet.page.name != 0
                {
                    pool.keys = Some(sheet.page.name);
                    return true;
                }
                return false;
            };
            if let Event::Key {
                key,
                modifiers: m,
                pressed: true,
                ..
            } = event
                && !m.alt
                && (*key == egui::Key::V && m.ctrl || *key == egui::Key::Insert && m.shift)
            {
                if let Some(ctx) = state.context() {
                    pool.paste(ctx, *key == egui::Key::V && m.shift);
                }
                return true;
            }
            let _ = &out;
            let Some(link) = pool.link.take() else {
                return false;
            };
            let took = pool.page(name).is_some_and(|page| page.key(&link, event));
            pool.link = Some(link);
            took
        })
    }

    fn editing(&self, ctx: &egui::Context) -> bool {
        let focused = ctx.memory(|m| m.focused());
        POOL.with_borrow(|pool| {
            let asks = |page: &Page| page.asks() && Some(page.name) == pool.keys;
            focused.is_some_and(|id| pool.fields.contains(&id))
                || pool.popups.iter().any(|popup| asks(&popup.page))
                || pool
                    .sheets
                    .values()
                    .any(|sheet| sheet.page.shown && asks(&sheet.page))
        })
    }

    fn show(&mut self, ui: &mut Ui, window: WindowId, tab: &Tab, draw: &mut Draw<'_>) -> bool {
        let Tab::Browser {
            environment,
            worktree,
            id,
        } = tab
        else {
            return false;
        };
        pool(|pool| {
            let sheet = pool.sheets.entry(*id).or_insert_with(|| Sheet {
                environment: Some(environment.clone()),
                worktree: worktree.clone(),
                ask_address: draw.state.view.content.focus != Area::Sidebar,
                ..Default::default()
            });
            sheet.seen = true;
            // A page put to rest comes back where it was.
            if sheet.page.name == 0
                && sheet.error.is_empty()
                && let Some(saved) = retention::saved(*id)
            {
                pool.starts.entry(*id).or_insert(saved.address);
            }
            if !draw.state.reaches(environment) {
                ui.label("This machine is not connected");
                return;
            }
            let status = draw.state.remote_status(environment);
            let pending_url = pool.starts.get(id).cloned();
            let check_url = if sheet.home.is_empty() {
                pending_url.as_deref().unwrap_or("")
            } else {
                &sheet.home
            };
            let away = reach::route(status.as_ref(), check_url).is_away();
            let returned = sheet.was_away && !away;
            sheet.was_away = away;
            if returned && !sheet.home.is_empty() {
                let home = sheet.home.clone();
                if matches!(
                    reach::reload(&home, sheet.page.name == 0),
                    reach::Reload::Through(_)
                ) {
                    pool.starts.entry(*id).or_insert(home);
                }
            }
            if !away
                && pool.ready(ui.ctx())
                && let Some(url) = pool.starts.remove(id)
            {
                if let Some(sheet) = pool.sheets.get_mut(id) {
                    sheet.home.clone_from(&url);
                    sheet.typed.clone_from(&url);
                    sheet.ask_address = false;
                }
                match address::target(&url, |port| draw.state.forward_port(environment, port)) {
                    Ok(resolved) => {
                        if let Some(sheet) = pool.sheets.get_mut(id) {
                            sheet.typed = sheet
                                .ports
                                .shown(&resolved, |local| draw.state.work_port(environment, local));
                        }
                        pool.load(*id, &resolved);
                    }
                    Err(why) => {
                        if let Some(sheet) = pool.sheets.get_mut(id) {
                            sheet.error = why;
                        }
                    }
                }
            }
            view::sheet(pool, ui, window, *id, draw);
        });
        true
    }
}
