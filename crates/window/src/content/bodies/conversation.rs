//! The session's human conversation, drawn in the document viewer's frame.

use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use arto_frontend::Libraries;
use dioxus::prelude::*;
use tsumugi_core::content::{Tab, WindowId, conversation_earlier};
use tsumugi_core::msg::Msg;
use tsumugi_core::viewers::{Effect, MarkdownState, ViewerState};

use crate::bridge::AppCtx;
use crate::console::Hub;
use crate::viewers::{self, frame_script, frame_scroll, page_frame, theme_message};

static NEXT: AtomicU64 = AtomicU64::new(1);

#[component]
pub(crate) fn ConversationScreen(
    tab: Tab,
    window: WindowId,
    commands: ReadSignal<Option<(WindowId, viewers::Command)>>,
) -> Element {
    let app = use_context::<AppCtx>();
    let palette = use_context::<Hub>().palette;
    let theme = use_memo(move || crate::themes::document(&palette.read()));
    let prefix = use_hook(|| {
        format!(
            "tsumugi-conversation-{}",
            NEXT.fetch_add(1, Ordering::Relaxed)
        )
    });
    let media_id = format!("{prefix}-media");
    let box_id = format!("{prefix}-box");
    let nonce = use_hook(|| {
        use std::hash::{BuildHasher, Hasher};
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u64(tsumugi_model::time::now_ms());
        format!("{:016x}", h.finish())
    });
    let mut frame_doc = use_signal(|| None::<String>);
    let mut state = use_signal(|| ViewerState::Markdown(MarkdownState::default()));
    let command = use_memo(move || commands().filter(|(w, _)| *w == window).map(|(_, c)| c));
    let last =
        use_hook(|| std::rc::Rc::new(std::cell::Cell::new(command.peek().map_or(0, |c| c.seq))));
    let read = use_memo(use_reactive((&tab,), {
        let snapshot = use_hook(|| {
            Rc::new(std::cell::RefCell::new(
                None::<Rc<tsumugi_protocol::TranscriptRead>>,
            ))
        });
        move |(tab,)| {
            let hosts = app.hosts.read();
            let readings = app.readings.read();
            let current = tsumugi_core::content::conversation_read_joined(&hosts, &readings, &tab);
            let mut previous = snapshot.borrow_mut();
            if previous.as_deref() != current {
                *previous = current.cloned().map(Rc::new);
            }
            previous.clone()
        }
    }));
    let paths = use_memo(move || {
        read.read()
            .iter()
            .flat_map(|r| &r.pictures)
            .flat_map(|p| p.keys())
            .map(|(path, stamp)| (path.clone(), stamp))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>()
    });
    let thumbs = crate::attach::use_picture_thumbs(tab.environment().clone(), paths());
    let issue_numbers = use_memo(use_reactive((tab.environment(),), move |(environment,)| {
        app.hosts
            .read()
            .work(&environment)
            .into_iter()
            .flat_map(|work| &work.tree.local_issues)
            .filter(|issue| issue.number != 0)
            .map(|issue| issue.number.to_string())
            .collect::<BTreeSet<_>>()
    }));
    // The sessions a code said in it leads to.
    let known = use_memo(use_reactive((&tab,), move |(tab,)| {
        tsumugi_core::ended::known(&app.hosts.read(), &app.readings.read(), &tab)
    }));
    // The session is still at its turn: its last calls may run and its
    // time is not yet known.
    let working = use_memo(use_reactive((&tab,), move |(tab,)| match &tab {
        Tab::Session(environment, id) => {
            app.hosts
                .read()
                .session(environment, id)
                .is_some_and(|(_, s)| {
                    matches!(
                        s.state,
                        tsumugi_model::State::Working
                            | tsumugi_model::State::Waiting(_)
                            | tsumugi_model::State::Starting
                    )
                })
        }
        _ => false,
    }));
    let renderer = use_hook(|| {
        Rc::new(std::cell::RefCell::new(
            viewers::ConversationRenderer::default(),
        ))
    });
    let rendered = use_memo(move || {
        let read = read.read();
        let working = working();
        let conversation = read.as_ref().map(|r| r.id.as_str()).unwrap_or_default();
        let messages = read
            .as_ref()
            .map(|r| r.messages.as_slice())
            .unwrap_or_default();
        let earlier = read.as_deref().and_then(conversation_earlier);
        let before = read.as_ref().map_or(0, |r| r.before);
        let fragment = renderer.borrow_mut().render_at(
            (conversation, before),
            messages,
            working,
            &known.read(),
            read.as_ref()
                .map(|r| r.pictures.as_slice())
                .unwrap_or_default(),
            &thumbs.read(),
        );
        (conversation.to_owned(), earlier, fragment)
    });
    use_effect({
        let (media_id, nonce) = (media_id.clone(), nonce.clone());
        move || {
            let rendered = rendered.read();
            let (conversation, earlier, fragment) = &*rendered;
            let libraries = Libraries::for_fragment(fragment);
            let issue_numbers = issue_numbers();
            if frame_doc.peek().is_none() {
                frame_doc.set(Some(viewers::conversation_document(
                    fragment,
                    libraries,
                    &theme.peek(),
                    &nonce,
                    conversation,
                    *earlier,
                    &issue_numbers,
                )));
            } else {
                let scripts: Vec<_> = viewers::library_names(libraries)
                    .into_iter()
                    .map(|n| format!("{}{}/{n}", viewers::ORIGIN, viewers::ARTO_PREFIX))
                    .collect();
                let message =
                    serde_json::json!({"markdown":fragment,"scripts":scripts,"conversation":conversation,"earlier":earlier,"issueNumbers":issue_numbers}).to_string();
                document::eval(&viewers::conversation_update_script(&media_id, &message));
            }
        }
    });
    use_effect({
        let media_id = media_id.clone();
        move || {
            document::eval(&frame_script(&media_id, &theme_message(&theme())));
        }
    });
    let current_tab = use_hook(|| Rc::new(std::cell::RefCell::new(tab.clone())));
    current_tab.replace(tab.clone());
    use_hook({
        let media_id = media_id.clone();
        move || {
            spawn(async move {
                let mut heard = viewers::FrameMessages::listen(
                    &media_id,
                    "if (typeof m.tsumugiConversationEarlier === 'number' || m.tsumugiConversationCopy === 1 ||
                         m.tsumugiViewerOpen === 1 || m.tsumugiConversationFocus === 1 ||
                         typeof m.tsumugiLocalIssue === 'string' || typeof m.tsumugiConversationPicture === 'string' ||
                         typeof m.tsumugiSessionCode === 'string') dioxus.send(m);",
                );
                while let Ok(m) = heard.recv::<serde_json::Value>().await {
                    let tab = current_tab.borrow().clone();
                    let environment = tab.environment().clone();
                    if let Some(messages) = m["tsumugiConversationEarlier"]
                        .as_u64()
                        .and_then(|n| usize::try_from(n).ok())
                    {
                        let valid = read.peek().as_deref().is_some_and(|r| {
                            m["conversation"].as_str() == Some(r.id.as_str())
                                && conversation_earlier(r).is_some_and(|next| messages <= next)
                        });
                        if valid {
                            app.dispatch(Msg::ConversationEarlier { tab, messages });
                        }
                    } else if m["tsumugiConversationFocus"] == 1 {
                        app.dispatch(Msg::WindowFocus(window));
                        app.dispatch(Msg::Focus(tsumugi_core::content::Area::Console));
                    } else if m["tsumugiConversationCopy"] == 1 {
                        if let Some(text) = m["text"].as_str() {
                            let _ = crate::clipboard::copy_to_clipboard(text);
                        }
                    } else if let Some(path) = m["tsumugiConversationPicture"].as_str() {
                        if let Some(path) = read.peek().as_ref().and_then(|r| picture_path(r, path))
                        {
                            app.dispatch(Msg::LightboxOpen(Tab::Viewer(environment.clone(), path)));
                        }
                    } else if let Some(number) = m["tsumugiLocalIssue"].as_str()
                        && let Ok(number) = number.parse()
                    {
                        crate::local_issues::show_reference(app, &environment, number);
                    } else if let Some(code) = m["tsumugiSessionCode"].as_str()
                        && let Ok(code) = code.parse()
                    {
                        app.dispatch(Msg::EndedShow(environment.clone(), code));
                    } else if let Some(url) = m["url"].as_str()
                        && (url.starts_with("https://") || url.starts_with("http://"))
                    {
                        app.dispatch(Msg::OpenLink {
                            environment: environment.clone(),
                            url: url.to_string(),
                            modifier: m["modifier"] == true,
                        });
                    }
                }
            })
        }
    });
    use_effect({
        let media_id = media_id.clone();
        move || {
            let Some(cmd) = command() else {
                return;
            };
            if cmd.seq == last.get() {
                return;
            }
            last.set(cmd.seq);
            match state.write().apply(cmd.action) {
                Effect::Scroll(s) => {
                    document::eval(&frame_script(&media_id, &frame_scroll(s)));
                }
                Effect::Close => {
                    app.dispatch(Msg::Window(tsumugi_core::actions::Action::WindowQuit))
                }
                Effect::Reload => app.dispatch(Msg::Relist),
                _ => {}
            }
        }
    });
    use_effect({
        let media_id = media_id.clone();
        move || {
            if let ViewerState::Markdown(s) = state() {
                document::eval(&frame_script(
                    &media_id,
                    &format!("{{\"zoom\":{}}}", s.zoom.factor()),
                ));
            }
        }
    });
    let zoom = match state() {
        ViewerState::Markdown(s) => s.zoom.factor(),
        _ => 1.0,
    };
    let answering = use_memo(use_reactive((&tab,), move |(tab,)| {
        let hosts = app.hosts.read();
        match &tab {
            Tab::Session(environment, id) => {
                hosts
                    .session(environment, id)
                    .is_some_and(|(_, s)| s.state.takes_every_key())
                    || (app.content.read().active() == Some(&tab) && app.console.read().dialog)
            }
            _ => false,
        }
    }))();
    let bot = use_memo(use_reactive((&tab,), move |(tab,)| {
        let hosts = app.hosts.read();
        crate::bot_picture::of_tab(hosts.work(tab.environment()), &tab).cloned()
    }))();
    rsx! {
        div { class: "conversation-screen",
            style { {viewers::CSS} }
            div { class: "conversation-heading",
                span { "Conversation" }
                if let Some(bot) = &bot {
                    span { class: "conversation-hint", {crate::bot_picture::picture(tab.environment(), bot, crate::bot_picture::ROW)} " {bot.name}" }
                } else {
                    span { class: "conversation-hint", "You and the assistant" }
                }
                button {
                    onclick: move |_| app.dispatch(Msg::SessionConversation { tab: tab.clone(), shown: false }),
                    if answering { "Answer in console" } else { "Console" }
                }
            }
            div { id: "{box_id}", class: "viewer-box",
                if let Some(doc) = frame_doc() {
                    // Left where it is on load, which is the latest reply it follows.
                    {page_frame(media_id, box_id.clone(), zoom, None, Some(theme.read().scheme), doc)}
                }
            }
        }
    }
}

fn picture_path(read: &tsumugi_protocol::TranscriptRead, path: &str) -> Option<std::path::PathBuf> {
    read.pictures
        .iter()
        .flat_map(|p| &p.paths)
        .find(|p| p.to_str() == Some(path))
        .cloned()
}

#[test]
fn conversation_picture_must_belong_to_this_transcript() {
    let read = tsumugi_protocol::TranscriptRead {
        pictures: vec![tsumugi_protocol::MessagePictures {
            stamps: Default::default(),
            message: 0,
            paths: vec!["/chart.png".into()],
        }],
        ..Default::default()
    };
    assert!(picture_path(&read, "/chart.png").is_some());
    assert!(picture_path(&read, "/other.png").is_none());
}
