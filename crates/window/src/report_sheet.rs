//! A scheduled run's report, read as a document over the window. Its words
//! are drawn in a frame of their own, as an agent wrote them.
use arto_frontend::Libraries;
use dioxus::prelude::*;
use tsumugi_core::msg::Msg;
use tsumugi_core::overlay::hints;
use tsumugi_core::report::{Source, source};
use tsumugi_core::viewers::Scroll;
use tsumugi_model::SessionId;
use tsumugi_model::time::{ago, now_ms};
use tsumugi_protocol::{Answer, Ask};

use crate::bridge::AppCtx;
use crate::components::{Button, Dialog, Hue, KeyHint};
use crate::console::Hub;
use crate::icons::Icon;

use crate::viewers::{
    self, frame_script, frame_scroll, page_frame, render_post, theme_message, thread_document,
};

const FRAME: &str = "tsumugi-report";
const BOX: &str = "tsumugi-report-box";

pub(crate) fn scroll(scroll: Scroll) {
    document::eval(&frame_script(FRAME, &frame_scroll(scroll)));
}

#[component]
pub(crate) fn ReportSheet() -> Element {
    let app = use_context::<AppCtx>();
    let shown = app.overlays.read().report.clone();
    rsx! {
        if let Some(shown) = shown {
            Sheet { key: "{shown.environment}:{shown.report.id}", shown }
        }
    }
}

/// `markdown` as the document of the sheet's frame, in `theme`.
fn document_of(markdown: &str, theme: &crate::themes::Document) -> String {
    let nonce = SessionId::new().to_string();
    let fragment = render_post(markdown);
    thread_document(&fragment, Libraries::for_fragment(&fragment), theme, &nonce)
}

#[component]
fn Sheet(shown: tsumugi_core::report::ReportSheet) -> Element {
    let app = use_context::<AppCtx>();
    let palette = use_context::<Hub>().palette;
    let theme = use_memo(move || crate::themes::document(&palette.read()));
    // What the frame is given is set once: another would reload it and lose
    // where it was scrolled to.
    let mut read = use_signal(|| None::<Result<String, String>>);
    let mut tries = use_signal(|| 0_u32);
    let environment = shown.environment.clone();
    let id = shown.report.id;
    use_effect({
        let environment = environment.clone();
        move || {
            let _ = tries();
            let asked = app.ask_in(&environment, Ask::ReadReport { id });
            spawn(async move {
                read.set(Some(match asked.await {
                    Answer::Report(report) => Ok(document_of(&report.body, &theme.peek())),
                    Answer::Failed { text } | Answer::Unconfirmed { text } => Err(text),
                    _ => Err("The work host returned an unexpected reply".into()),
                }));
            });
        }
    });
    use_effect(move || {
        document::eval(&frame_script(FRAME, &theme_message(&theme.read())));
    });
    // A link pressed in the report is opened as any other of the window.
    use_hook({
        let environment = environment.clone();
        move || {
            spawn(async move {
                let mut heard = document::eval(&format!(
                    "window.addEventListener('message', (e) => {{
                       const f = document.getElementById({FRAME:?});
                       if (!f || e.source !== f.contentWindow) return;
                       const m = e.data;
                       if (m && m.tsumugiViewerOpen === 1 && typeof m.url === 'string') dioxus.send([m.url, m.modifier === true]);
                     }});
                     await new Promise(() => {{}});"
                ));
                while let Ok((url, modifier)) = heard.recv::<(String, bool)>().await {
                    app.dispatch(Msg::OpenLink {
                        environment: environment.clone(),
                        url,
                        modifier,
                    });
                }
            });
        }
    });
    let report = &shown.report;
    let leads = source(app.hosts.read().work(&environment), report);
    let mut said: Vec<String> = report.bot.iter().cloned().collect();
    said.push(ago(now_ms().saturating_sub(report.at_ms)));
    let said = said.join(" · ");
    let hints = hints::report(&app.chrome.read().keymap, leads.is_some());
    rsx! {
        Dialog { kind: "sheet-dialog report-sheet", icon: Icon::FileText, hue: Hue::Bot, title: "{report.title}", escapes: true,
            onclose: move |_| app.dispatch(Msg::ReportClose),
            style { {viewers::CSS} }
            div { class: "report-said",
                span { "{said}" }
                if let Some(leads) = &leads {
                    Button { onclick: move |_| app.dispatch(Msg::ReportFollow),
                        if matches!(leads, Source::Session(_)) { "Open session" } else { "Open issue" }
                    }
                }
            }
            // Keys pressed in the frame come back to this box.
            div { id: BOX, class: "viewer-box report-body",
                onkeydown: move |event: Event<KeyboardData>| {
                    if let Some(key) = crate::keys::of_field(&event) {
                        event.prevent_default();
                        event.stop_propagation();
                        app.dispatch(Msg::HeldKey(key));
                    }
                },
                match read.read().clone() {
                    None => rsx! { div { class: "viewer-empty", "Reading the report…" } },
                    Some(Err(why)) => rsx! {
                        div { class: "viewer-empty", role: "alert",
                            "{why} "
                            Button { onclick: move |_| { read.set(None); tries += 1; }, "Try again" }
                        }
                    },
                    Some(Ok(document)) => page_frame(
                        FRAME.into(),
                        BOX.into(),
                        1.0,
                        Some(0.0),
                        Some(theme.read().scheme),
                        document,
                    ),
                }
            }
            div { class: "keys-help-footer",
                for hint in hints {
                    KeyHint { key: "{hint.keys}", keys: hint.keys.clone(), does: hint.does }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_is_drawn_as_markdown_and_runs_nothing_it_writes() {
        let document = document_of(
            "# 朝のブリーフィング\n\n- one\n\n<script>steal()</script>\n<img src=x onerror=steal()>",
            &crate::themes::document(&tsumugi_term::Palette::default()),
        );
        assert!(document.contains("朝のブリーフィング</h1>"), "{document}");
        assert!(document.contains("<li") && document.contains("one"));
        assert!(!document.contains("<script>steal()"));
    }
}
