//! An agent's browser commands. Each runs as a task of the runtime and visits
//! the pages between frames, so that no frame waits for a page. A page whose
//! tab is not shown is opened and read all the same.

use super::{Pool, Sheet};
use crate::sidebar::Draw;
use base64::Engine;
use eframe::egui;
use serde_json::{Value, json};
use std::{collections::HashMap, path::PathBuf, sync::mpsc, time::Duration};
use tokio::sync::oneshot;
use tsumugi_cef::{Ask, PageId};
use tsumugi_core::{
    agent_browser::{self, Reach},
    content::{BrowserId, Tab},
    msg::Msg,
};
use tsumugi_model::EnvironmentId;
use tsumugi_protocol::{
    Answer, Ask as HostAsk, BrowserCall, BrowserCommand, BrowserResult, ImageFormat,
};
use tsumugi_window_shared::browser::{
    address::{name_of, shown_address, target},
    agent::{
        LOAD, Log, SCRIPT, WENT_ON, answer_of, current, document_size, not_ready, of_log, script,
        wait,
    },
    capture::encode_as,
    profiles, retention, viewport,
};

/// What a command does on the thread of the window.
pub(super) type Visit = Box<dyn FnOnce(&mut Pool, &mut Draw<'_>, &egui::Context) + Send>;

/// What waits for a page to answer a call.
pub(super) enum Waiting {
    Evaluated(oneshot::Sender<String>),
    Made(oneshot::Sender<Result<String, String>>),
}

impl Waiting {
    fn given_up(&self) -> bool {
        match self {
            Self::Evaluated(to) => to.is_closed(),
            Self::Made(to) => to.is_closed(),
        }
    }
}

/// The commands on their way.
#[derive(Default)]
pub(super) struct Agent {
    visits: Option<(mpsc::Sender<Visit>, mpsc::Receiver<Visit>)>,
    /// The page commands act on in each worktree, once one was chosen.
    chosen: HashMap<(EnvironmentId, PathBuf), BrowserId>,
    /// By call, with the page asked.
    pub(super) waiting: HashMap<u64, (PageId, Waiting)>,
}

#[derive(Clone)]
struct Home {
    environment: EnvironmentId,
    worktree: PathBuf,
}

/// The task's way to the window.
#[derive(Clone)]
pub(super) struct Hands {
    visits: mpsc::Sender<Visit>,
    ctx: egui::Context,
}

impl Hands {
    /// Does `does` before the next frame is drawn.
    pub(super) async fn on<T: Send + 'static>(
        &self,
        does: impl FnOnce(&mut Pool, &mut Draw<'_>, &egui::Context) -> T + Send + 'static,
    ) -> Result<T, String> {
        let (done, answered) = oneshot::channel();
        let visit: Visit = Box::new(move |pool, draw, ctx| {
            let _ = done.send(does(pool, draw, ctx));
        });
        let _ = self.visits.send(visit);
        self.ctx.request_repaint();
        answered.await.map_err(|_| "The window is closing".into())
    }
}

impl Pool {
    pub(super) fn hands(&mut self, ctx: &egui::Context) -> Hands {
        let (visits, _) = self.agent.visits.get_or_insert_with(mpsc::channel);
        Hands {
            visits: visits.clone(),
            ctx: ctx.clone(),
        }
    }

    /// What the tasks have asked of the window since the last frame.
    pub(super) fn visited(&mut self, draw: &mut Draw<'_>, ctx: &egui::Context) {
        let visits: Vec<Visit> = self
            .agent
            .visits
            .as_ref()
            .map(|(_, visits)| visits.try_iter().collect())
            .unwrap_or_default();
        for visit in visits {
            visit(self, draw, ctx);
        }
    }

    /// Asks `page` something whose answer goes to `waiting`, which is dropped
    /// where the page is gone.
    fn call(&mut self, page: PageId, ask: impl FnOnce(u64) -> Ask, waiting: Waiting) {
        if self.page(page).is_none() {
            return;
        }
        let Some(link) = &self.link else { return };
        self.calls += 1;
        self.agent.waiting.retain(|_, (_, w)| !w.given_up());
        self.agent.waiting.insert(self.calls, (page, waiting));
        link.ask(&ask(self.calls));
    }

    /// The page of the tab `id`, made where it is not: none while Chromium is
    /// still starting. The number is that of the loads it has finished.
    fn wake(
        &mut self,
        home: &(EnvironmentId, PathBuf),
        id: BrowserId,
        ctx: &egui::Context,
    ) -> Result<Option<(PageId, u64)>, String> {
        if !self.ready(ctx) {
            return match &self.failed {
                Some((why, _)) => Err(format!("Browser could not start: {why}")),
                None => Ok(None),
            };
        }
        let sheet = self.sheets.entry(id).or_insert_with(|| Sheet {
            environment: Some(home.0.clone()),
            worktree: home.1.clone(),
            ..Default::default()
        });
        if sheet.page.name != 0 {
            // A command on it starts its idle time over.
            retention::take(id);
        } else {
            let at = self
                .starts
                .remove(&id)
                .or_else(|| retention::saved(id).map(|saved| saved.address))
                .or_else(|| Some(sheet.page.address.clone()).filter(|a| !a.is_empty()))
                .unwrap_or_else(|| "about:blank".into());
            let url = if at == "about:blank" {
                at
            } else {
                target(&at, Ok)?
            };
            if url != "about:blank" {
                sheet.typed = shown_address(&url, |_| None);
            }
            self.load(id, &url);
        }
        match self.sheets.get(&id) {
            Some(sheet) if sheet.page.name != 0 => Ok(Some((sheet.page.name, sheet.page.loads))),
            _ => Err("The browser page could not be opened".into()),
        }
    }

    /// The address of the tab `id` as far as it is known, opened or not.
    fn address_of(&self, id: BrowserId) -> String {
        self.sheets
            .get(&id)
            .map(|sheet| sheet.page.address.clone())
            .filter(|address| !address.is_empty())
            .or_else(|| self.starts.get(&id).cloned())
            .unwrap_or_default()
    }

    fn live(&self, id: BrowserId) -> Option<PageId> {
        let name = self.sheets.get(&id)?.page.name;
        (name != 0 && self.link.is_some()).then_some(name)
    }
}

/// Carries `call` out and answers the host.
pub(super) fn start(
    pool: &mut Pool,
    ctx: &egui::Context,
    runtime: &tokio::runtime::Handle,
    environment: EnvironmentId,
    call: BrowserCall,
) {
    let hands = pool.hands(ctx);
    // A command is a fresh try at a Chromium that did not start.
    pool.failed = None;
    runtime.spawn(async move {
        let number = call.call;
        let result = match execute(&hands, environment.clone(), call).await {
            Ok(result) => result,
            Err(text) => BrowserResult::Failed { text },
        };
        let _ = hands
            .on(move |_, draw, _| {
                let answer = HostAsk::BrowserResult {
                    call: number,
                    result,
                };
                draw.state.ask_in(&environment, answer, |answer| {
                    if !matches!(answer, Answer::Done) {
                        eprintln!("The work host took no browser result: {answer:?}");
                    }
                    vec![]
                });
            })
            .await;
    });
}

async fn execute(
    hands: &Hands,
    environment: EnvironmentId,
    call: BrowserCall,
) -> Result<BrowserResult, String> {
    call.command.check()?;
    let BrowserCall { dir, command, .. } = call;
    let at = environment.clone();
    // Only the pages of the worktree the session works in are reached.
    let (reach, now) = hands
        .on(move |pool, draw, _| {
            let reach = agent_browser::reach(&draw.state.view, &at, &dir)?;
            let chosen = pool.agent.chosen.get(&(at, reach.worktree.clone()));
            let shown = |page| draw.state.view.content.window_of_page(page).is_some();
            let now = current(&reach.pages, chosen.copied(), shown);
            Ok::<(Reach, Option<BrowserId>), String>((reach, now))
        })
        .await??;
    let home = Home {
        environment,
        worktree: reach.worktree.clone(),
    };
    let done = |value: Value| Ok(BrowserResult::Done { value });
    let none = "This worktree has no browser page open; use goto first";
    match command {
        BrowserCommand::TabList => {
            let mut tabs = Vec::new();
            for (index, id) in reach.pages.iter().copied().enumerate() {
                let (page, address, shown) = hands
                    .on(move |pool, draw, _| {
                        let shown = draw.state.view.content.window_of_page(id).is_some();
                        (pool.live(id), pool.address_of(id), shown)
                    })
                    .await?;
                // A page not opened is listed as it is kept, not loaded for
                // the sake of a list.
                let title = match page {
                    Some(page) => title_of(hands, page, &address).await,
                    None => name_of(&address),
                };
                tabs.push(json!({
                    "index": index,
                    "url": shown_address(&address, |_| None),
                    "title": title,
                    "active": Some(id) == now,
                    "shown": shown,
                }));
            }
            done(json!({ "tabs": tabs }))
        }
        BrowserCommand::TabCreate { url } => {
            let id = open(hands, &home, now, url).await?;
            wake(hands, &home, id).await?;
            let index = reach.pages.len();
            done(json!({"index": index, "id": id.to_string(), "active": true}))
        }
        BrowserCommand::TabSwitch { index } => {
            let Some(id) = reach.pages.get(index).copied() else {
                return Err(format!(
                    "There is no page {index}: this worktree has {} (counted from 0); tab list shows them",
                    reach.pages.len()
                ));
            };
            let shown = hands
                .on(move |pool, draw, _| {
                    pool.agent
                        .chosen
                        .insert((home.environment.clone(), home.worktree.clone()), id);
                    let tab = Tab::Browser {
                        environment: home.environment,
                        worktree: home.worktree,
                        id,
                    };
                    // A page in the layout shown is brought up; one in a layout
                    // put away is only the one commands act on.
                    let shown = draw.state.view.content.windows.shows_anywhere(&tab);
                    if shown {
                        draw.out.push(Msg::TabReveal(tab));
                    }
                    shown
                })
                .await?;
            done(json!({"index": index, "active": true, "shown": shown}))
        }
        BrowserCommand::Goto { url } => {
            let resolved = target(&url, Ok)?;
            let (id, was_live) = match now {
                Some(id) => {
                    let first = resolved.clone();
                    let live = hands
                        .on(move |pool, _, _| {
                            let live = pool.live(id).is_some();
                            if !live {
                                pool.starts.insert(id, first);
                            }
                            live
                        })
                        .await?;
                    (id, live)
                }
                None => (open(hands, &home, now, Some(url)).await?, false),
            };
            let (page, mut before) = wake(hands, &home, id).await?;
            if was_live {
                before = hands
                    .on(move |pool, _, _| {
                        let before = pool.page(page).map_or(0, |page| page.loads);
                        if let Some(link) = &pool.link {
                            link.ask(&Ask::Load {
                                page,
                                url: resolved,
                            });
                        }
                        before
                    })
                    .await?;
            }
            let waited = tokio::time::timeout(LOAD, async {
                loop {
                    let loads = hands
                        .on(move |pool, _, _| pool.page(page).map(|page| page.loads))
                        .await;
                    if !matches!(loads, Ok(Some(loads)) if loads == before) {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
            })
            .await;
            let at = address(hands, id).await?;
            done(json!({
                "url": shown_address(&at, |_| None),
                "title": title_of(hands, page, &at).await,
                "loaded": waited.is_ok(),
            }))
        }
        BrowserCommand::Screenshot => {
            let id = now.ok_or(none)?;
            let (page, url) = loaded(hands, &home, id).await?;
            let data = capture(hands, id, page, &url, None).await?;
            Ok(BrowserResult::Image {
                data,
                mime: ImageFormat::Png.mime().into(),
            })
        }
        BrowserCommand::FullScreenshot { format } => {
            let id = now.ok_or(none)?;
            let (page, url) = loaded(hands, &home, id).await?;
            let size = evaluate(hands, page, "window.tsumugiAgent?.size()".into()).await?;
            let size = document_size(&size)?;
            let format = format.unwrap_or(ImageFormat::Png);
            let mut data = capture(hands, id, page, &url, Some(size)).await?;
            if format != ImageFormat::Png {
                data = tokio::task::spawn_blocking(move || {
                    let engine = &base64::engine::general_purpose::STANDARD;
                    let png = engine.decode(data).map_err(|e| e.to_string())?;
                    let image = image::load_from_memory(&png).map_err(|e| e.to_string())?;
                    Ok::<_, String>(engine.encode(encode_as(&image, format)?))
                })
                .await
                .map_err(|e| e.to_string())??;
            }
            Ok(BrowserResult::Image {
                data,
                mime: format.mime().into(),
            })
        }
        BrowserCommand::Pdf => {
            let id = now.ok_or(none)?;
            let (page, _) = loaded(hands, &home, id).await?;
            let (done, made) = oneshot::channel();
            hands
                .on(move |pool, _, _| {
                    let paper = paper();
                    pool.call(
                        page,
                        |call| Ask::Print { page, call, paper },
                        Waiting::Made(done),
                    );
                })
                .await?;
            let data = tokio::time::timeout(Duration::from_secs(30), made)
                .await
                .map_err(|_| "The browser did not finish the PDF in time")?
                .map_err(|_| WENT_ON)??;
            Ok(BrowserResult::Pdf { data })
        }
        BrowserCommand::SetDevice { name } => {
            let id = now.ok_or(none)?;
            let device = viewport::device(&name)?;
            let shown = hands
                .on(move |_, draw, _| {
                    viewport::choose(id, device.id());
                    draw.state.view.content.window_of_page(id).is_some()
                })
                .await?;
            done(match device {
                viewport::Device::Preset(preset) => json!({
                    "device": preset.label.split(" — ").next().unwrap_or(preset.id),
                    "width": preset.width,
                    "height": preset.height,
                    "shown": shown,
                }),
                viewport::Device::Responsive => json!({"device": "Responsive", "shown": shown}),
            })
        }
        command @ BrowserCommand::Wait { .. } => match wait::plan(&command) {
            Some(wait::Plan::Pause(pause)) => {
                tokio::time::sleep(pause).await;
                done(json!({"paused": pause.as_millis() as u64}))
            }
            Some(wait::Plan::Until {
                conditions,
                timeout,
            }) => {
                let id = now.ok_or(none)?;
                let (page, _) = wake(hands, &home, id).await?;
                let script = conditions.script();
                wait::until(&conditions, timeout, || async {
                    let at = shown_address(&address(hands, id).await?, |_| None);
                    if !conditions.address_holds(&at) {
                        return Ok(false);
                    }
                    if !conditions.asks_page() {
                        return Ok(true);
                    }
                    match evaluate(hands, page, script.clone()).await {
                        Ok(said) => Ok(wait::held(&said)),
                        Err(failure) if not_ready(&failure) => Ok(false),
                        Err(failure) => Err(failure),
                    }
                })
                .await?;
                let at = address(hands, id).await?;
                done(json!({"waited": true, "url": shown_address(&at, |_| None)}))
            }
            None => Err("Nothing to wait for".into()),
        },
        command => {
            let id = now.ok_or(none)?;
            let (page, _) = wake(hands, &home, id).await?;
            let value = match of_log(&command) {
                Some(log) => {
                    let log = match log {
                        Log::Console(limit) => tsumugi_cef::Log::Console { limit },
                        Log::Network(limit) => tsumugi_cef::Log::Network { limit },
                        Log::Capture(on) => tsumugi_cef::Log::Capture { on },
                    };
                    answered(hands, page, move |call| Ask::Log { page, call, log }).await?
                }
                None => {
                    let script = script(&command)?.ok_or("This command is not known")?;
                    evaluate(hands, page, script).await?
                }
            };
            done(value)
        }
    }
}

/// A new tab under the worktree, behind what is shown.
async fn open(
    hands: &Hands,
    home: &Home,
    now: Option<BrowserId>,
    url: Option<String>,
) -> Result<BrowserId, String> {
    let url = url.map(|url| target(&url, Ok)).transpose()?;
    let home = home.clone();
    hands
        .on(move |pool, draw, _| {
            let tab = Tab::browser(home.environment.clone(), home.worktree.clone());
            let Tab::Browser { id, .. } = &tab else {
                unreachable!("a new page is a browser tab")
            };
            let id = *id;
            // A page an agent opens goes on as the user the page it works on is.
            if let Some(now) = now {
                profiles::inherit(now, id);
            }
            pool.sheets.insert(
                id,
                Sheet {
                    environment: Some(home.environment.clone()),
                    worktree: home.worktree.clone(),
                    ..Default::default()
                },
            );
            if let Some(url) = url {
                pool.starts.insert(id, url);
            }
            pool.agent
                .chosen
                .insert((home.environment, home.worktree), id);
            draw.out.push(Msg::OpenBehind(tab));
            id
        })
        .await
}

/// The page of the tab `id`, once Chromium runs.
async fn wake(hands: &Hands, home: &Home, id: BrowserId) -> Result<(PageId, u64), String> {
    let started = tokio::time::timeout(LOAD, async {
        loop {
            let at = (home.environment.clone(), home.worktree.clone());
            let page = hands
                .on(move |pool, _, ctx| pool.wake(&at, id, ctx))
                .await??;
            if let Some(page) = page {
                return Ok::<_, String>(page);
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    });
    started
        .await
        .map_err(|_| "Chromium did not start in time")?
}

async fn address(hands: &Hands, id: BrowserId) -> Result<String, String> {
    hands.on(move |pool, _, _| pool.address_of(id)).await
}

/// The page of `id`, when it shows something that can be photographed or
/// exported, with its address.
async fn loaded(hands: &Hands, home: &Home, id: BrowserId) -> Result<(PageId, String), String> {
    let (page, _) = wake(hands, home, id).await?;
    let url = address(hands, id).await?;
    if url.is_empty() || url == "about:blank" {
        return Err("The page is blank; use goto first".into());
    }
    Ok((page, url))
}

/// A PNG of the page in base64, of what is in view or of the `whole`.
pub(super) async fn capture(
    hands: &Hands,
    id: BrowserId,
    page: PageId,
    url: &str,
    whole: Option<[f64; 2]>,
) -> Result<String, String> {
    let (done, made) = oneshot::channel();
    hands
        .on(move |pool, _, _| {
            pool.call(
                page,
                |call| Ask::Capture { page, call, whole },
                Waiting::Made(done),
            );
        })
        .await?;
    let data = tokio::time::timeout(Duration::from_secs(10), made)
        .await
        .map_err(|_| "The browser image timed out")?
        .map_err(|_| WENT_ON)??;
    if address(hands, id).await? != url {
        return Err("The page changed while its image was captured".into());
    }
    Ok(data)
}

async fn answered(
    hands: &Hands,
    page: PageId,
    ask: impl FnOnce(u64) -> Ask + Send + 'static,
) -> Result<Value, String> {
    let (done, answered) = oneshot::channel();
    hands
        .on(move |pool, _, _| pool.call(page, ask, Waiting::Evaluated(done)))
        .await?;
    let raw = tokio::time::timeout(SCRIPT, answered)
        .await
        .map_err(|_| "The page did not answer; it may be busy or gone")?
        .map_err(|_| WENT_ON)?;
    answer_of(&raw)
}

async fn evaluate(hands: &Hands, page: PageId, script: String) -> Result<Value, String> {
    answered(hands, page, move |call| Ask::Evaluate {
        page,
        call,
        script,
    })
    .await
}

async fn title_of(hands: &Hands, page: PageId, address: &str) -> String {
    let title = tokio::time::timeout(
        Duration::from_secs(2),
        evaluate(hands, page, "JSON.stringify(document.title)".into()),
    )
    .await;
    match title {
        Ok(Ok(Value::String(title))) if !title.is_empty() => title,
        _ => name_of(address),
    }
}

/// The paper of the locale, in inches.
fn paper() -> [f64; 2] {
    let locale = ["LC_ALL", "LC_PAPER", "LANG"]
        .iter()
        .find_map(|name| std::env::var(name).ok().filter(|v| !v.is_empty()))
        .unwrap_or_default();
    paper_of(&locale)
}

fn paper_of(locale: &str) -> [f64; 2] {
    let letter = ["_US", "_CA"]
        .iter()
        .any(|country| locale.contains(country));
    if letter { [8.5, 11.] } else { [8.27, 11.69] }
}

#[test]
fn the_paper_is_that_of_the_locale() {
    assert_eq!(paper_of("en_US.UTF-8"), [8.5, 11.]);
    assert_eq!(paper_of("ja_JP.UTF-8"), [8.27, 11.69]);
}
