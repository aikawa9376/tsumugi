//! A window showing a pull request or an issue as GitHub shows its
//! conversation.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use arto_frontend::Libraries;
use dioxus::prelude::*;
use tsumugi_core::content::Tab;
use tsumugi_core::msg::Msg;
use tsumugi_core::prompt::github_write::{Act, act};
use tsumugi_core::pull_change::{may_request_reviewers, reviewers, supports_handoff};
use tsumugi_core::viewers::{Effect, Github, MarkdownState, ViewerAction, ViewerState};
use tsumugi_model::EnvironmentId;
use tsumugi_model::github::{Listing, PullKey, PullStage, Thread, Write};
use tsumugi_protocol::{Answer, Ask};

use crate::bridge::AppCtx;
use crate::components::{Button, Dialog};
use crate::content::WindowId;
use crate::themes::Document;
use crate::viewers::{
    self, frame_script, frame_scroll, page_frame, theme_message, thread_document, thread_fragment,
};

/// How long what is shown stands before it is read again.
const READ_EVERY: Duration = Duration::from_secs(60);

static NEXT: AtomicU64 = AtomicU64::new(1);

/// A window on the pull request or issue `number` of `listing` in the
/// repository at `repository` of `environment`, read whole from GitHub when
/// it opens, again every minute it stays and whenever the work is read
/// again; handed the viewer's actions sent to this window alone.
#[component]
pub(crate) fn GitHubWindow(
    window: WindowId,
    environment: EnvironmentId,
    repository: PathBuf,
    listing: Listing,
    number: u64,
    theme: ReadSignal<Document>,
    commands: ReadSignal<Option<(WindowId, viewers::Command)>>,
    on_close: EventHandler<()>,
) -> Element {
    let app = use_context::<AppCtx>();
    let command = use_memo(move || commands().filter(|(w, _)| *w == window).map(|(_, c)| c));
    let prefix = use_hook(|| format!("tsumugi-github-{}", NEXT.fetch_add(1, Ordering::Relaxed)));
    let media_id = format!("{prefix}-media");
    let box_id = format!("{prefix}-box");
    let nonce = use_hook(|| format!("{:016x}{:016x}", rand_part(), rand_part()));
    let mut state = use_signal(|| ViewerState::Markdown(MarkdownState::default()));
    let mut read = use_signal(|| None::<Result<Thread, String>>);
    // The frame's document is set once: a frame given another reloads and
    // loses its scroll, so what is read later reaches it by message.
    let mut frame_doc = use_signal(|| None::<(String, Libraries)>);
    let mut reads = use_signal(|| 0_u64);
    // The card the keys act on, by its number among the thread's posts.
    let mut selected = use_signal(|| None::<usize>);
    let mut entering_reviewers = use_signal(|| false);
    let mut reviewing_comments = use_signal(|| false);
    let last =
        use_hook(|| std::rc::Rc::new(std::cell::Cell::new(command.peek().map_or(0, |c| c.seq))));
    let slug = {
        let hosts = app.hosts.read();
        tsumugi_core::tree::github(hosts.work(&environment), &repository)
            .map(|r| r.slug.clone())
            .unwrap_or_default()
    };

    use_hook(move || {
        spawn(async move {
            loop {
                tokio::time::sleep(READ_EVERY).await;
                reads += 1;
            }
        })
    });

    use_effect({
        let (environment, repository) = (environment.clone(), repository.clone());
        move || {
            let _ = reads();
            let asked = app.ask_in(
                &environment,
                Ask::GitHubThread {
                    repository: repository.clone(),
                    listing,
                    number,
                },
            );
            spawn(async move {
                let answer = match asked.await {
                    Answer::Thread { thread } => Ok(*thread),
                    Answer::Failed { text } => Err(text),
                    other => Err(format!("the work host answered {other:?}")),
                };
                // A read that failed leaves what was read before shown.
                let keeps = answer.is_err() && matches!(*read.peek(), Some(Ok(_)));
                if !keeps {
                    read.set(Some(answer));
                }
            });
        }
    });

    // What was read is drawn into the frame: the first time as its
    // document, later by message.
    use_effect({
        let (media_id, nonce, slug) = (media_id.clone(), nonce.clone(), slug.clone());
        move || {
            let Some(Ok(thread)) = read() else {
                return;
            };
            let now = *app.clock.peek();
            let fragment = thread_fragment(&slug, &thread, now);
            let libraries = Libraries::for_fragment(&fragment);
            let had = frame_doc.peek().as_ref().map(|(_, l)| *l);
            match had {
                // A diagram, a formula or code needs bundles the frame may
                // not have loaded, which the message loads first.
                Some(_) => {
                    let scripts: Vec<String> = viewers::library_names(libraries)
                        .into_iter()
                        .map(|n| format!("{}{}/{n}", viewers::ORIGIN, viewers::ARTO_PREFIX))
                        .collect();
                    let message =
                        serde_json::json!({ "markdown": fragment, "scripts": scripts }).to_string();
                    document::eval(&frame_script(&media_id, &message));
                }
                None => {
                    let doc = thread_document(&fragment, libraries, &theme.peek(), &nonce);
                    frame_doc.set(Some((doc, libraries)));
                }
            }
        }
    });

    use_effect({
        let media_id = media_id.clone();
        move || {
            let theme = theme();
            document::eval(&frame_script(&media_id, &theme_message(&theme)));
        }
    });

    // The card selected is drawn so, in the page.
    let select = {
        let media_id = media_id.clone();
        move |card: usize| {
            selected.set(Some(card));
            document::eval(&frame_script(
                &media_id,
                &serde_json::json!({ "select": card }).to_string(),
            ));
        }
    };

    // A link pressed in the page is opened in the browser.
    use_hook({
        let media_id = media_id.clone();
        let environment = environment.clone();
        let mut select = select.clone();
        move || {
            spawn(async move {
                let mut heard = document::eval(&format!(
                    "window.addEventListener('message', (e) => {{
                       const f = document.getElementById({media_id:?});
                       if (!f || e.source !== f.contentWindow) return;
                       const m = e.data;
                       if (m && m.tsumugiViewerOpen === 1 && typeof m.url === 'string') dioxus.send(JSON.stringify({{ open: m.url, modifier: m.modifier === true }}));
                       else if (m && typeof m.tsumugiGithub === 'string') dioxus.send(JSON.stringify(m));
                     }});
                     await new Promise(() => {{}});"
                ));
                while let Ok(told) = heard.recv::<String>().await {
                    let Ok(told) = serde_json::from_str::<serde_json::Value>(&told) else {
                        continue;
                    };
                    if let Some(url) = told["open"].as_str() {
                        app.dispatch(Msg::OpenLink {
                            environment: environment.clone(),
                            url: url.to_string(),
                            modifier: told["modifier"] == true,
                        });
                        continue;
                    }
                    match told["tsumugiGithub"].as_str() {
                        // A card pressed becomes the one the keys act on.
                        Some("select") => {
                            if let Some(card) = told["card"].as_u64() {
                                select(card as usize);
                            }
                        }
                        // A box of a file pressed, which is the explicit act.
                        Some("viewed") => {
                            let pull = match read.peek().as_ref() {
                                Some(Ok(thread)) => thread.pull_id.clone(),
                                _ => String::new(),
                            };
                            if let (Some(path), Some(viewed)) =
                                (told["path"].as_str(), told["viewed"].as_bool())
                            {
                                app.dispatch(Msg::GitHubWrite(Write::Viewed {
                                    pull,
                                    path: path.to_string(),
                                    viewed,
                                }));
                            }
                        }
                        _ => {}
                    }
                }
            });
        }
    });

    let reviewers_supported =
        listing == Listing::Pulls && supports_handoff(&app.hosts.read(), &environment);
    let comment_label = (listing == Listing::Pulls
        && !slug.is_empty()
        && crate::pull_comments::supported(&app.hosts.read(), &environment))
    .then(|| {
        crate::pull_comments::inbox_mark(app.hosts.read().work(&environment), &slug, number)
            .map_or_else(
                || "Review comments".into(),
                |mark| format!("Review comments · {mark}"),
            )
    });
    let act_on_thread = {
        let environment = environment.clone();
        let mut select = select.clone();
        move |key| {
            if key == Github::Reviewers && !supports_handoff(&app.hosts.peek(), &environment) {
                return;
            }
            let thread = match read.peek().as_ref() {
                Some(Ok(thread)) => thread.clone(),
                _ => return,
            };
            match act(key, &thread, *selected.peek()) {
                Ok(Act::Select(card)) => select(card),
                Ok(Act::Compose(aim)) => app.dispatch(Msg::GitHubCompose(aim)),
                Ok(Act::Fix(fix)) => app.dispatch(Msg::GitHubFix(fix)),
                Ok(Act::Write(write)) => app.dispatch(Msg::GitHubWrite(write)),
                Ok(Act::Ask(write)) => app.dispatch(Msg::GitHubAsk(write)),
                Ok(Act::Reviewers) => entering_reviewers.set(true),
                Err(why) => app.notice(why),
            }
        }
    };
    use_effect({
        let media_id = media_id.clone();
        let mut act_on_thread = act_on_thread.clone();
        move || {
            let Some(cmd) = command() else {
                return;
            };
            if cmd.seq == last.get() {
                return;
            }
            last.set(cmd.seq);
            if let ViewerAction::Github(key) = cmd.action {
                act_on_thread(key);
                return;
            }
            match state.write().apply(cmd.action) {
                Effect::Scroll(s) => {
                    document::eval(&frame_script(&media_id, &frame_scroll(s)));
                }
                Effect::Reload => reads += 1,
                Effect::Close => on_close.call(()),
                Effect::CopyPath => {
                    if let Some(Ok(thread)) = read.peek().as_ref() {
                        let _ = crate::clipboard::copy_to_clipboard(&thread.item.url);
                    }
                }
                Effect::Redraw | Effect::Media(_) | Effect::Nothing => {}
            }
        }
    });

    use_effect({
        let media_id = media_id.clone();
        move || {
            if let ViewerState::Markdown(s) = state() {
                document::eval(&frame_script(
                    &media_id,
                    &format!("{{\"zoom\": {}}}", s.zoom.factor()),
                ));
            }
        }
    });

    let zoom = match state() {
        ViewerState::Markdown(s) => s.zoom,
        _ => Default::default(),
    };
    let reading = read();
    let stage = reading
        .as_ref()
        .and_then(|read| read.as_ref().ok())
        .and_then(Thread::pull_stage);
    let open = stage.is_some_and(|stage| !matches!(stage, PullStage::Closed | PullStage::Merged));
    let detail = match reading.as_ref() {
        None => "reading…".to_string(),
        Some(Err(why)) => why.clone(),
        Some(Ok(_)) => format!("{}%", zoom.percent()),
    };
    let body = match (frame_doc.read().clone(), reading.as_ref()) {
        (Some((doc, _)), _) => page_frame(
            media_id.clone(),
            box_id.clone(),
            zoom.factor(),
            Some(0.0),
            Some(theme.read().scheme),
            doc,
        ),
        (None, Some(Err(why))) => rsx! {
            div { class: "viewer-empty", "{why}" }
        },
        (None, _) => rsx! {},
    };
    let tab = Tab::GitHub {
        environment: environment.clone(),
        repository,
        listing,
        number,
    };
    let mut ready = act_on_thread.clone();
    let mut request = act_on_thread;
    rsx! {
        div { class: "win-viewer",
            div { class: "viewer",
                style { {viewers::CSS} }
                div { id: "{box_id}", class: "viewer-box", {body} }
                div { class: "viewer-status",
                    span { class: "name", "{slug}#{number}" }
                    if open {
                        Button { onclick: move |_| {
                            app.dispatch(Msg::WindowFocus(window));
                            ready(Github::Ready);
                        }, if stage == Some(PullStage::Draft) { "Mark ready" } else { "Convert to draft" } }
                    }
                    if reviewers_supported && open && stage != Some(PullStage::Draft) {
                        Button { onclick: move |_| {
                            app.dispatch(Msg::WindowFocus(window));
                            request(Github::Reviewers);
                        }, "Request reviewers" }
                    }
                    if let Some(label) = &comment_label {
                        Button { onclick: move |_| {
                            app.dispatch(Msg::WindowFocus(window));
                            reviewing_comments.set(true);
                        }, "{label}" }
                    }
                    span { "{detail}" }
                }
            }
            if comment_label.is_some() && reviewing_comments() && app.content.read().active() == Some(&tab) {
                crate::pull_comments::ReviewComments {
                    key: "{slug}#{number}",
                    environment,
                    pull: PullKey { repository: slug.to_ascii_lowercase(), number },
                    close: move |_| reviewing_comments.set(false),
                }
            }
            if reviewers_supported && entering_reviewers() && app.content.read().active() == Some(&tab) {
                ReviewerEntry {
                    number,
                    close: move |_| entering_reviewers.set(false),
                    submit: move |add| {
                        entering_reviewers.set(false);
                        let Some(Ok(thread)) = &*read.peek() else { return };
                        match may_request_reviewers(thread) {
                            Ok(()) => app.dispatch(Msg::GitHubAsk(Write::Reviewers { add })),
                            Err(why) => app.notice(why),
                        }
                    },
                }
            }
        }
    }
}

#[component]
fn ReviewerEntry(
    number: u64,
    close: EventHandler<()>,
    submit: EventHandler<Vec<String>>,
) -> Element {
    let mut text = use_signal(String::new);
    let names = reviewers(&text());
    let enabled = names.is_ok();
    let enter = move || {
        if let Ok(add) = reviewers(&text()) {
            submit.call(add);
        }
    };
    rsx! {
        Dialog { kind: "adding-dialog", title: "Request reviewers for PR #{number}", escapes: true, onclose: close,
            div { class: "adding-body",
                label { class: "adding-label", r#for: "github-reviewer-names", "GitHub logins or teams" }
                input { id: "github-reviewer-names", class: "adding-input", placeholder: "login, organization/team", value: "{text()}",
                        onmounted: move |e| async move { let _ = e.data().set_focus(true).await; },
                        oninput: move |e| text.set(e.value()),
                        onkeydown: move |e: Event<KeyboardData>| {
                            if crate::keys::of_field(&e).is_some_and(|key| key.key == "Enter") {
                                e.prevent_default();
                                enter();
                            }
                        },
                }
                div { class: "adding-address",
                    Button { onclick: move |_| close.call(()), "Cancel" }
                    Button { kind: "primary", disabled: !enabled, onclick: move |_| enter(), "Continue" }
                }
            }
        }
    }
}

/// Part of a nonce: what the clock and the process tell apart from one page
/// to the next. The nonce keeps out a script a post writes, which cannot
/// read it, not one that guesses it.
fn rand_part() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u64(tsumugi_model::time::now_ms());
    hasher.finish()
}
