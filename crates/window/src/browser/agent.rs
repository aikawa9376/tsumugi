//! The browser pages an agent drives, as this window reaches them: the rules
//! both windows go by are in `tsumugi_window_shared::browser::agent`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

use dioxus::prelude::*;
use serde_json::{Value, json};
use tsumugi_core::content::{BrowserId, Tab};
use tsumugi_core::msg::Msg;
use tsumugi_model::EnvironmentId;
use tsumugi_protocol::{BrowserCall, BrowserCommand, BrowserResult, ImageFormat};
use tsumugi_window_shared::browser::agent::{
    LOAD, SCRIPT, WENT_ON, answer_of, current, document_size, not_ready, of_log, script, wait,
};

use super::engine::PageView;
use super::{Browsers, Page, capture, name_of, shown_address, target, viewport};
use crate::bridge::AppCtx;

thread_local! {
    /// The commands the work host handed this window, until the loop of the
    /// pages takes them.
    static QUEUE: RefCell<Vec<(EnvironmentId, BrowserCall)>> = const { RefCell::new(Vec::new()) };
    /// The page commands act on in each worktree, once `tab create` or `tab
    /// switch` chose one.
    static CHOSEN: RefCell<HashMap<(EnvironmentId, PathBuf), BrowserId>> = RefCell::new(HashMap::new());
}

/// A command of `environment`'s work host, to carry out.
pub(crate) fn enqueue(environment: EnvironmentId, call: BrowserCall) {
    QUEUE.with(|queue| queue.borrow_mut().push((environment, call)));
}

pub(super) fn take() -> Vec<(EnvironmentId, BrowserCall)> {
    QUEUE.with(|queue| std::mem::take(&mut *queue.borrow_mut()))
}

/// Carry out `command`, which reads or acts on the page in place: its engine
/// does when it keeps the log the command is about, and else a script.
pub(super) async fn in_place(
    view: &dyn PageView,
    command: &BrowserCommand,
) -> Result<Value, String> {
    if let Some(log) = of_log(command) {
        let (done, answered) = tokio::sync::oneshot::channel();
        let taken = view.log(
            log,
            Box::new(move |raw| {
                let _ = done.send(raw);
            }),
        );
        if taken {
            return answer(answered).await;
        }
    }
    let script = script(command)?.expect("a command that reads or acts on the page");
    evaluate(view, &script).await
}

async fn evaluate(view: &dyn PageView, script: &str) -> Result<Value, String> {
    let (done, answered) = tokio::sync::oneshot::channel();
    view.evaluate_script_with_callback(
        script,
        Box::new(move |raw| {
            let _ = done.send(raw);
        }),
    )?;
    answer(answered).await
}

/// What the page answers.
async fn answer(answered: tokio::sync::oneshot::Receiver<String>) -> Result<Value, String> {
    let raw = tokio::time::timeout(SCRIPT, answered)
        .await
        .map_err(|_| "The page did not answer; it may be busy or gone".to_string())?
        .map_err(|_| WENT_ON.to_string())?;
    answer_of(&raw)
}

/// What the page has for a title.
async fn title_of(view: &dyn PageView) -> String {
    let title = tokio::time::timeout(
        Duration::from_secs(2),
        evaluate(view, "JSON.stringify(document.title)"),
    )
    .await;
    match title {
        Ok(Ok(Value::String(title))) if !title.is_empty() => title,
        _ => name_of(&view.url().unwrap_or_default()),
    }
}

/// Carry out `call`, which `environment`'s host handed the window, and tell
/// the host what came of it.
pub(super) async fn run(
    app: AppCtx,
    browsers: Browsers,
    environment: EnvironmentId,
    call: BrowserCall,
) {
    let number = call.call;
    let result = match execute(app, &browsers, &environment, call).await {
        Ok(result) => result,
        Err(text) => BrowserResult::Failed { text },
    };
    let answer = app
        .ask_in(
            &environment,
            tsumugi_protocol::Ask::BrowserResult {
                call: number,
                result,
            },
        )
        .await;
    if !matches!(answer, tsumugi_protocol::Answer::Done) {
        tracing::warn!(?answer, "the work host took no browser result");
    }
}

fn page_of(
    app: AppCtx,
    browsers: &Browsers,
    environment: &EnvironmentId,
    id: BrowserId,
) -> Result<std::rc::Rc<Page>, String> {
    browsers.0.borrow_mut().page(id, environment, app)
}

/// The address `page` shows, when it shows a page that can be photographed
/// or exported.
fn page_address(page: &Page) -> Result<String, String> {
    let url = page.view.url().unwrap_or_default();
    if url.is_empty() || url == "about:blank" {
        return Err("The page is blank; use goto first".into());
    }
    Ok(url)
}

/// A picture of the page, as the host is handed it.
fn picture(bytes: Vec<u8>, format: ImageFormat) -> BrowserResult {
    use base64::Engine;
    BrowserResult::Image {
        data: base64::engine::general_purpose::STANDARD.encode(bytes),
        mime: format.mime().into(),
    }
}

async fn execute(
    app: AppCtx,
    browsers: &Browsers,
    environment: &EnvironmentId,
    call: BrowserCall,
) -> Result<BrowserResult, String> {
    call.command.check()?;
    // Only the pages of the worktree the session works in are reached: no
    // command names a page by anything that could lead elsewhere.
    let reach = app.reach(environment, &call.dir)?;
    let key = (environment.clone(), reach.worktree.clone());
    let chosen = CHOSEN.with(|chosen| chosen.borrow().get(&key).copied());
    let shown = |page| app.content.peek().window_of_page(page).is_some();
    let now = current(&reach.pages, chosen, shown);
    let done = |value: Value| Ok(BrowserResult::Done { value });
    let open = |url: Option<String>| -> Result<BrowserId, String> {
        let url = url
            .map(|url| target(&url, |port| app.forward_port(environment, port)))
            .transpose()?;
        let tab = Tab::browser(environment.clone(), reach.worktree.clone());
        let Tab::Browser { id, .. } = &tab else {
            unreachable!("a new page is a browser tab")
        };
        let id = *id;
        // A page an agent opens goes on as the user the page it works on is.
        if let Some(now) = now {
            super::profiles::inherit(now, id);
        }
        app.dispatch(Msg::OpenBehind(tab));
        let page = page_of(app, browsers, environment, id)?;
        if let Some(url) = url {
            page.view.load_url(&url)?;
        }
        CHOSEN.with(|chosen| chosen.borrow_mut().insert(key.clone(), id));
        Ok(id)
    };
    match call.command {
        BrowserCommand::TabList => {
            let mut tabs = Vec::new();
            for (index, id) in reach.pages.iter().enumerate() {
                // A page freed to save memory is listed as it was kept, not
                // loaded again for the sake of a list.
                if let Some(kept) = super::retention::saved(*id) {
                    tabs.push(json!({
                        "index": index,
                        "url": kept.address,
                        "title": name_of(&kept.address),
                        "active": Some(*id) == now,
                        "shown": shown(*id),
                    }));
                    continue;
                }
                let page = page_of(app, browsers, environment, *id)?;
                let url = page.view.url().unwrap_or_default();
                tabs.push(json!({
                    "index": index,
                    "url": shown_address(&url, |local| app.work_port(environment, local)),
                    "title": title_of(&*page.view).await,
                    "active": Some(*id) == now,
                    "shown": shown(*id),
                }));
            }
            done(json!({"tabs": tabs}))
        }
        BrowserCommand::TabCreate { url } => {
            let id = open(url)?;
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
            CHOSEN.with(|chosen| chosen.borrow_mut().insert(key.clone(), id));
            let tab = Tab::Browser {
                environment: environment.clone(),
                worktree: reach.worktree.clone(),
                id,
            };
            // A page in the layout shown is brought up; one in a layout put
            // away is only the one commands act on.
            let shown_now = app.content.peek().windows.shows_anywhere(&tab);
            if shown_now {
                app.dispatch(Msg::TabReveal(tab));
            }
            done(json!({"index": index, "active": true, "shown": shown_now}))
        }
        BrowserCommand::Goto { url } => {
            let (id, fresh) = match now {
                Some(id) => (id, false),
                None => (open(Some(url.clone()))?, true),
            };
            let page = page_of(app, browsers, environment, id)?;
            let before = page.loads.get();
            if !fresh {
                let resolved = target(&url, |port| app.forward_port(environment, port))?;
                page.view.load_url(&resolved)?;
            }
            let waited = tokio::time::timeout(LOAD, async {
                while page.loads.get() == before {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
            })
            .await;
            let at = page.view.url().unwrap_or_default();
            done(json!({
                "url": shown_address(&at, |local| app.work_port(environment, local)),
                "title": title_of(&*page.view).await,
                "loaded": waited.is_ok(),
            }))
        }
        BrowserCommand::Screenshot => {
            let id = now.ok_or("This worktree has no browser page open; use goto first")?;
            let page = page_of(app, browsers, environment, id)?;
            let url = page_address(&page)?;
            let (_, png) = capture::page(&*page.view, &url).await?;
            Ok(picture(png, ImageFormat::Png))
        }
        BrowserCommand::FullScreenshot { format } => {
            let id = now.ok_or("This worktree has no browser page open; use goto first")?;
            let page = page_of(app, browsers, environment, id)?;
            let url = page_address(&page)?;
            let size = document_size(&evaluate(&*page.view, "window.tsumugiAgent?.size()").await?)?;
            let format = format.unwrap_or(ImageFormat::Png);
            let image = capture::whole(&*page.view, &url, size).await?;
            Ok(picture(capture::encode_as(&image, format)?, format))
        }
        BrowserCommand::Pdf => {
            let id = now.ok_or("This worktree has no browser page open; use goto first")?;
            let page = page_of(app, browsers, environment, id)?;
            page_address(&page)?;
            use base64::Engine;
            Ok(BrowserResult::Pdf {
                data: base64::engine::general_purpose::STANDARD
                    .encode(capture::pdf(&*page.view).await?),
            })
        }
        BrowserCommand::SetDevice { name } => {
            let id = now.ok_or("This worktree has no browser page open; use goto first")?;
            let device = viewport::device(&name)?;
            viewport::choose(id, device.id());
            Ok(BrowserResult::Done {
                value: match device {
                    viewport::Device::Preset(preset) => json!({
                        "device": preset.label.split(" — ").next().unwrap_or(preset.id),
                        "width": preset.width,
                        "height": preset.height,
                        "shown": shown(id),
                    }),
                    viewport::Device::Responsive => {
                        json!({"device": "Responsive", "shown": shown(id)})
                    }
                },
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
                let id = now.ok_or("This worktree has no browser page open; use goto first")?;
                let page = page_of(app, browsers, environment, id)?;
                let script = conditions.script();
                let address = || {
                    shown_address(&page.view.url().unwrap_or_default(), |local| {
                        app.work_port(environment, local)
                    })
                };
                wait::until(&conditions, timeout, || async {
                    if !conditions.address_holds(&address()) {
                        return Ok(false);
                    }
                    if !conditions.asks_page() {
                        return Ok(true);
                    }
                    match evaluate(&*page.view, &script).await {
                        Ok(said) => Ok(wait::held(&said)),
                        Err(failure) if not_ready(&failure) => Ok(false),
                        Err(failure) => Err(failure),
                    }
                })
                .await?;
                done(json!({"waited": true, "url": address()}))
            }
            None => unreachable!("a wait is planned"),
        },
        command => {
            let id = now.ok_or("This worktree has no browser page open; use goto first")?;
            let page = page_of(app, browsers, environment, id)?;
            done(in_place(&*page.view, &command).await?)
        }
    }
}
