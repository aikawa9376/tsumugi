//! A conversation read in order: the user's words in bubbles, the replies as
//! prose, and the work between them folded into one line a run.

use std::{collections::HashMap, path::PathBuf, sync::Arc};
use tsumugi_core::icons::Icon;
use tsumugi_model::KnownCodes;
use tsumugi_model::conversation::runs::{self, Item, Part, RunState};
use tsumugi_model::conversation::tools::{self, Change, Kind, Phase, Question, Step};
use tsumugi_model::conversation::{CUT, Message, Role, Tool};
use tsumugi_protocol::MessagePictures;

use super::session_codes::link_codes;
use super::{escape, render_post};

pub fn conversation_update_script(id: &str, message: &str) -> String {
    let script = include_str!("../../assets/js/conversation-update.js");
    format!("{{const id = {id:?}; const message = {message}; {script}}}")
}

/// The icon a kind of call's line is drawn with, as Tabler names it.
fn kind_icon(kind: Kind) -> Icon {
    match kind {
        Kind::Command => Icon::Terminal2,
        Kind::Read => Icon::File,
        Kind::Edit => Icon::FilePencil,
        Kind::Search => Icon::Search,
        Kind::List => Icon::FolderSearch,
        Kind::Web => Icon::World,
        Kind::Agent => Icon::UsersGroup,
        Kind::Plan => Icon::ListTree,
        Kind::Notice => Icon::Bell,
        Kind::Other => Icon::Dots,
    }
}

#[cfg(test)]
/// The conversation as the page draws it. `working`: the session is still
/// at its turn, whose last calls may still run and whose time is not yet
/// known. The codes of the sessions `known` link to them.
pub fn conversation_fragment(
    messages: &[Message],
    working: bool,
    known: &KnownCodes,
    pictures: &[MessagePictures],
    thumbs: &HashMap<PathBuf, Option<Arc<str>>>,
) -> String {
    ConversationRenderer::default().render("", messages, working, known, pictures, thumbs)
}

#[derive(Default)]
pub struct ConversationRenderer {
    id: String,
    known: KnownCodes,
    parts: HashMap<usize, RenderedPart>,
    #[cfg(test)]
    draws: usize,
}

struct RenderedPart {
    messages: Vec<(usize, Message)>,
    live: bool,
    buttons: String,
    html: String,
}

impl ConversationRenderer {
    #[cfg(test)]
    fn render(
        &mut self,
        id: &str,
        messages: &[Message],
        working: bool,
        known: &KnownCodes,
        pictures: &[MessagePictures],
        thumbs: &HashMap<PathBuf, Option<Arc<str>>>,
    ) -> String {
        self.render_at((id, 0), messages, working, known, pictures, thumbs)
    }

    pub fn render_at(
        &mut self,
        (id, before): (&str, usize),
        messages: &[Message],
        working: bool,
        known: &KnownCodes,
        pictures: &[MessagePictures],
        thumbs: &HashMap<PathBuf, Option<Arc<str>>>,
    ) -> String {
        if self.id != id || self.known != *known {
            self.parts.clear();
            id.clone_into(&mut self.id);
            self.known.clone_from(known);
        }
        let mut out = String::new();
        if before > 0 {
            out.push_str(r#"<button type="button" class="conversation-earlier" data-conversation-earlier>Show earlier messages</button>"#);
        }
        if messages.is_empty() {
            self.parts.clear();
            out.push_str(r#"<p class="conversation-empty">No conversation yet.</p>"#);
            return out;
        }
        let mut buttons = HashMap::<usize, String>::new();
        for picture in pictures {
            for (path, stamp) in picture.keys() {
                if let Some(Some(url)) = thumbs.get(path)
                    && let Some(path) = path.to_str()
                {
                    let path = escape(path);
                    let version = stamp
                        .map(|n| format!(r#" data-picture-stamp="{n}""#))
                        .unwrap_or_default();
                    buttons.entry(before + picture.message).or_default().push_str(&format!(
                    "<button type=\"button\" class=\"conversation-picture\" data-conversation-picture=\"{path}\" \
                     title=\"Enlarge picture\"{version}><img src=\"{}\" alt=\"{path}\"></button>",
                    escape(url)
                ));
                }
            }
        }
        let parts = runs::parts(messages);
        let last = parts.len().saturating_sub(1);
        let mut cached = std::mem::replace(&mut self.parts, HashMap::with_capacity(parts.len()));
        // When the turn under way began and when it last said or did anything.
        let mut turn: Option<(Option<u64>, Option<u64>)> = None;
        for (n, part) in parts.iter().enumerate() {
            let live = n == last && working;
            if let Part::Said(_, m) = part
                && m.role == Role::User
            {
                out.push_str(&turn_end(turn.take()));
                turn = Some((m.at_ms, None));
            } else if let Some((_, end)) = &mut turn {
                *end = part_at(messages, part).or(*end);
            }

            let indices = match part {
                Part::Work(work) => work.iter().map(|(i, _)| *i).collect::<Vec<_>>(),
                Part::Incoming(i, _)
                | Part::TurnError(i, _)
                | Part::Said(i, _)
                | Part::Progress(i, _)
                | Part::Plan(i, ..)
                | Part::Asked(i, ..) => vec![*i],
            };
            let index = before + indices[0];
            let images = match part {
                Part::Said(..) => buttons.remove(&index).unwrap_or_default(),
                Part::Work(_) => indices
                    .iter()
                    .filter_map(|i| buttons.remove(&(before + i)))
                    .collect(),
                _ => String::new(),
            };
            if let Some(previous) = cached.remove(&index)
                && previous.live == live
                && previous.buttons == images
                && previous
                    .messages
                    .iter()
                    .map(|(i, m)| (*i, m))
                    .eq(indices.iter().map(|&i| (before + i, &messages[i])))
            {
                out.push_str(&previous.html);
                self.parts.insert(index, previous);
                continue;
            }
            #[cfg(test)]
            {
                self.draws += 1;
            }
            let start = out.len();
            match part {
                Part::Incoming(_, card) => out.push_str(&incoming(index, card, known)),
                Part::TurnError(_, m) => out.push_str(&format!(
                    "<section class=\"conversation-message conversation-error\" data-message=\"{index}\">\
                    <details><summary>Turn error: {}</summary><pre>{}</pre></details>{}</section>",
                    escape(&runs::error_preview(&m.text)),
                    escape(&m.text),
                    foot(m)
                )),
                Part::Said(_, m) => out.push_str(&said(
                    m,
                    index,
                    known,
                    &images,
                )),
                Part::Plan(_, tool, steps) => out.push_str(&plan(tool, steps, index)),
                Part::Asked(_, tool, asked) => out.push_str(&question(tool, asked, index, live)),
                Part::Progress(_, m) => out.push_str(&progress(m, index, known)),
                Part::Work(work) => {
                    let run = run(work, before, live, known);
                    if images.is_empty() {
                        out.push_str(&run);
                    } else {
                        out.push_str(&format!(
                            "<div class=\"conversation-looked\">{run}\
                            <div class=\"conversation-looked-pictures\">{images}</div></div>"
                        ));
                    }
                }
            }
            let rendered = RenderedPart {
                messages: indices
                    .into_iter()
                    .map(|i| (before + i, messages[i].clone()))
                    .collect(),
                live,
                buttons: images,
                html: out[start..].to_owned(),
            };
            self.parts.insert(index, rendered);
        }
        if !working {
            out.push_str(&turn_end(turn));
        }
        out
    }
}

/// When the latest of a part's messages was recorded.
fn part_at(messages: &[Message], part: &Part) -> Option<u64> {
    match part {
        Part::Incoming(i, _)
        | Part::TurnError(i, _)
        | Part::Said(i, _)
        | Part::Progress(i, _)
        | Part::Plan(i, ..)
        | Part::Asked(i, ..) => messages[*i].at_ms,
        Part::Work(work) => work.iter().filter_map(|(_, m)| m.at_ms).max(),
    }
}

/// The line that ends a turn with how long it worked, when both its ends
/// were recorded.
fn turn_end(turn: Option<(Option<u64>, Option<u64>)>) -> String {
    match turn {
        Some((Some(start), Some(end))) if end > start => format!(
            "<div class=\"conversation-turn-end\">{}<span>Worked for {}</span></div>",
            icon(Icon::TimelineEvent),
            tools::took(end - start)
        ),
        _ => String::new(),
    }
}

/// `icon` as the page draws it, at the size of the text beside it.
fn icon(icon: Icon) -> String {
    let svg = icon.svg();
    let svg = svg.find("<svg").map_or(svg, |at| &svg[at..]);
    format!("<span class=\"conversation-icon\" aria-hidden=\"true\">{svg}</span>")
}

/// A message's foot: when it was said, filled in by the page in the
/// reader's time, and the button that copies it as it was written.
fn foot(m: &Message) -> String {
    let at = m
        .at_ms
        .map(|ms| format!("<time data-at=\"{ms}\"></time>"))
        .unwrap_or_default();
    format!(
        "<footer>{at}<button type=\"button\" data-conversation-copy=\"{}\" title=\"Copy\">{}Copy</button></footer>",
        escape(&m.text),
        icon(Icon::Copy),
    )
}

/// What is written in `markdown`, with the sessions it names linked.
fn post(markdown: &str, known: &KnownCodes) -> String {
    use lol_html::{RewriteStrSettings, element, html_content::ContentType, rewrite_str};
    let html = render_post(markdown);
    if !html.contains("<img") {
        return link_codes(html, known);
    }
    // Local files belong to the work host. Only its thumbnails can display them.
    let html = rewrite_str(
        &html,
        RewriteStrSettings::new().append_element_content_handler(element!("img", |img| {
            let src = img
                .get_attribute("src")
                .unwrap_or_default()
                .to_ascii_lowercase();
            if !["https://", "data:"]
                .iter()
                .any(|prefix| src.starts_with(prefix))
            {
                // Attribute entities are already escaped. Keep literal tags inert too.
                let alt = img
                    .get_attribute("alt")
                    .unwrap_or_default()
                    .replace('<', "&lt;")
                    .replace('>', "&gt;");
                img.replace(&alt, ContentType::Html);
            }
            Ok(())
        })),
    )
    .unwrap_or_else(|_| escape(markdown));
    link_codes(html, known)
}

fn incoming(index: usize, card: &runs::Card<'_>, known: &KnownCodes) -> String {
    use tsumugi_model::conversation::incoming::Kind;
    let source = card.source;
    let glyph = icon(match source.kind {
        Kind::Schedule => Icon::Clock,
        Kind::Slack => Icon::World,
        Kind::Message | Kind::Report => Icon::Message,
    });
    let sender = escape(&source.sender);
    let role = source
        .role
        .as_ref()
        .map(|s| format!(" · {}", escape(s)))
        .unwrap_or_default();
    let code = source
        .code
        .as_ref()
        .map(|s| link_codes(format!("<code>{}</code>", escape(s)), known))
        .unwrap_or_default();
    let time = card
        .at_ms
        .map(|ms| format!("<time data-at=\"{ms}\"></time>"))
        .unwrap_or_default();
    let open = if source.kind.open() {
        r#" open data-default="open""#
    } else {
        ""
    };
    let summary = escape(card.summary);
    let markdown = |s: &str| {
        format!(
            "<div class=\"conversation-text markdown-body\">{}</div>",
            post(s, known)
        )
    };
    let body = match &card.preview {
        Some(short) => format!(
            r#"{}<details data-progress="more-{index}"><summary>Show more</summary>{}</details>"#,
            markdown(short),
            markdown(&card.body)
        ),
        None => markdown(&card.body),
    };
    format!(
        r#"<details class="conversation-incoming" data-message="{index}" data-progress="incoming-{index}"{open}><summary>{glyph}<strong>{sender}{role}</strong>{code}<span class="conversation-run-heading">{summary}</span>{time}{}</summary>{body}</details>"#,
        icon(Icon::ChevronRight)
    )
}

fn said(m: &Message, index: usize, known: &KnownCodes, buttons: &str) -> String {
    match m.role {
        Role::User => format!(
            "<section class=\"conversation-message user\" data-message=\"{index}\">\
            <div class=\"conversation-bubble markdown-body\">{}{buttons}</div>{}</section>",
            post(&m.text, known),
            foot(m)
        ),
        Role::Assistant => format!(
            "<section class=\"conversation-message assistant\" data-message=\"{index}\">\
            <div class=\"conversation-text markdown-body\">{}{buttons}</div>{}</section>",
            post(&m.text, known),
            foot(m)
        ),
    }
}

/// A summary of progress the agent wrote before a call, as a dimmed note
/// that is not folded, headed as a summary, since the words are Claude
/// Code's shortening of what the agent said.
fn progress(m: &Message, index: usize, known: &KnownCodes) -> String {
    format!(
        "<section class=\"conversation-message conversation-progress\" data-message=\"{index}\">\
        <div class=\"conversation-progress-label\">Progress (summary)</div>\
        <div class=\"conversation-text markdown-body\">{}</div></section>",
        post(&m.text, known),
    )
}

/// The work between two things said: one line for a single thing done,
/// else one folded line telling all of it, which opens to a line each.
fn run(work: &[(usize, &Message)], before: usize, live: bool, known: &KnownCodes) -> String {
    let lines = lines(work, before, live, known);
    if lines.len() == 1 {
        return lines.into_iter().next().unwrap_or_default();
    }
    let heading = runs::heading(work, live);
    let state = match heading.state {
        RunState::Running => "running",
        RunState::Failed => "failed",
        RunState::Done => "done",
    };
    let counts = counts(heading.added, heading.removed);
    let failed = if heading.failed > 0 {
        format!(
            "<span class=\"conversation-run-failed\">{} failed</span>",
            heading.failed
        )
    } else {
        String::new()
    };
    let mark = match heading.state {
        RunState::Running => icon(Icon::Loader),
        RunState::Failed => icon(Icon::AlertTriangle),
        RunState::Done => icon(Icon::Check),
    };
    format!(
        "<details class=\"conversation-run {state}\" data-progress=\"run-{}\">\
        <summary>{mark}<span class=\"conversation-run-heading\">{}</span>{counts}{failed}{}</summary>\
        <div class=\"conversation-run-lines\">{}</div></details>",
        before + work[0].0,
        escape(&heading.text),
        icon(Icon::ChevronRight),
        lines.concat(),
    )
}

/// A line for each thing the work did: thinking that follows on, as one.
fn lines(work: &[(usize, &Message)], before: usize, live: bool, known: &KnownCodes) -> Vec<String> {
    runs::items(work)
        .into_iter()
        .map(|item| match item {
            Item::Call { index, tool } => call(tool, before + index, live),
            Item::Thought { index, text } => format!(
                "<details class=\"conversation-thought\" data-progress=\"thought-{}\">\
                <summary>{}<span class=\"conversation-tool-verb\">Thought</span>{}</summary>\
                <div class=\"conversation-thought-text markdown-body\">{}</div></details>",
                before + index,
                icon(Icon::Message),
                icon(Icon::ChevronRight),
                post(&text, known),
            ),
        })
        .collect()
}

/// A tool call as one line telling what it did, which opens to what it was
/// given, the edit it made, and what it returned.
fn call(tool: &Tool, index: usize, live: bool) -> String {
    let phase = Phase::of(tool, live);
    let line = tools::line(tool, phase);
    let kind = Kind::of(&tool.name);
    let edit = tools::edit(tool);
    let counts = edit
        .as_deref()
        .map(|changes| tools::counted(tool, changes))
        .map(|(a, r)| counts(a, r))
        .unwrap_or_default();
    let mark = match phase {
        Phase::Running => icon(Icon::Loader),
        Phase::Failed => icon(Icon::X),
        Phase::Done => icon(kind_icon(kind)),
    };
    let given = match (&edit, tools::command(tool)) {
        (Some(changes), _) => diff(changes, tools::edited_file(tool).as_deref()),
        // The line shows a command it holds whole; one cut short opens to it.
        (None, Some(command)) if command.trim() == line.target => String::new(),
        (None, Some(command)) => format!(
            "<pre class=\"conversation-command\"><code class=\"language-bash\">{}</code></pre>",
            escape(&command)
        ),
        (None, None) if tools::said_by_its_line(tool) => String::new(),
        (None, None) => part("Input", &tool.input),
    };
    let output = part(
        if phase == Phase::Failed {
            "Error"
        } else {
            "Output"
        },
        tool.output.as_deref().unwrap_or_default(),
    );
    format!(
        "<details class=\"conversation-tool {} {}\" data-progress=\"tool-{index}\">\
        <summary title=\"{}\">{mark}<span class=\"conversation-tool-verb\">{}</span>\
        <span class=\"conversation-tool-target\">{}</span>{counts}{}</summary>\
        <div class=\"conversation-tool-body\">{given}{output}</div></details>",
        phase.class(),
        kind.class(),
        escape(&line.title),
        escape(&line.verb),
        escape(&line.target),
        icon(Icon::ChevronRight),
    )
}

/// The lines an edit added and removed, when it changed any.
fn counts(added: usize, removed: usize) -> String {
    if added + removed == 0 {
        return String::new();
    }
    format!(
        "<span class=\"conversation-counts\"><span class=\"added\">+{added}</span><span class=\"removed\">−{removed}</span></span>"
    )
}

fn part(label: &str, text: &str) -> String {
    if text.trim().is_empty() {
        return String::new();
    }
    format!(
        "<div class=\"conversation-tool-part\"><b>{label}</b><pre>{}</pre></div>",
        escape(text)
    )
}

/// An edit's lines, each coloured in the language of the file it is in:
/// `path`'s, until a patch names another file.
fn diff(changes: &[Change], path: Option<&str>) -> String {
    let mut language = path.and_then(tools::language);
    let rows: String = changes
        .iter()
        .map(|c| {
            let (class, mark, text) = match c {
                Change::Same(t) => ("same", " ", t.as_str()),
                Change::Removed(t) => ("removed", "−", t.as_str()),
                Change::Added(t) => ("added", "+", t.as_str()),
                Change::Gap(t) => {
                    if !t.is_empty() && t != CUT {
                        language = tools::language(t);
                    }
                    ("gap", "", t.as_str())
                }
            };
            // Each line is a block of its own for the page to highlight; a
            // line of no known language is left plain, as one guessed at
            // alone is guessed wrong.
            let code = match language.filter(|_| class != "gap") {
                Some(language) => format!(
                    "<pre><code class=\"language-{language}\">{}</code></pre>",
                    escape(text)
                ),
                None => format!("<span>{}</span>", escape(text)),
            };
            format!("<div class=\"{class}\"><span class=\"mark\">{mark}</span>{code}</div>")
        })
        .collect();
    format!("<div class=\"conversation-diff\">{rows}</div>")
}

/// Questions the assistant asked, as a card of numbered options: while the
/// session waits on them, a number pressed picks one there; once answered,
/// the card keeps the answers.
fn question(tool: &Tool, asked: &[Question], index: usize, live: bool) -> String {
    let answers = tool.answered();
    let (state, foot) = match (&tool.output, tool.dismissed()) {
        (_, true) => ("dismissed", "Not answered".to_string()),
        (Some(_), false) => ("answered", "Answered".to_string()),
        (None, false) if live => {
            let most = asked.first().map_or(0, |q| q.options.len()).min(9);
            (
                "waiting",
                if most > 1 {
                    format!("Press 1–{most} to answer, or answer in the console")
                } else {
                    "Answer in the console".to_string()
                },
            )
        }
        (None, false) => ("dismissed", "Not answered".to_string()),
    };
    let cards: String = asked
        .iter()
        .enumerate()
        .map(|(at, q)| {
            let (chosen, own) = answers
                .get(at)
                .and_then(Option::as_deref)
                .map(|answer| q.split_answer(answer))
                .unwrap_or_default();
            let picked = |label: &String| chosen.contains(label);
            let options: String = q
                .options
                .iter()
                .enumerate()
                .map(|(n, (label, about))| {
                    let about = if about.is_empty() {
                        String::new()
                    } else {
                        format!("<span class=\"conversation-option-about\">{}</span>", escape(about))
                    };
                    format!(
                        "<li class=\"{}\"><span class=\"conversation-option-number\">{}</span>\
                        <span class=\"conversation-option-words\"><span class=\"conversation-option-label\">{}</span>{about}</span>{}</li>",
                        if picked(label) { "picked" } else { "" },
                        n + 1,
                        escape(label),
                        if picked(label) { icon(Icon::Check) } else { String::new() },
                    )
                })
                .collect();
            let own = own
                .map(|own| format!("<p class=\"conversation-question-own\">{}</p>", escape(&own)))
                .unwrap_or_default();
            let header = if q.header.is_empty() {
                String::new()
            } else {
                format!("<span class=\"conversation-question-header\">{}</span>", escape(&q.header))
            };
            format!(
                "<div class=\"conversation-question-one\">{header}<p class=\"conversation-question-text\">{}</p><ol>{options}</ol>{own}</div>",
                escape(&q.text)
            )
        })
        .collect();
    format!(
        "<section class=\"conversation-question {state}\" data-message=\"{index}\">\
        <header>{}<span>{}</span></header>{cards}<footer>{}</footer></section>",
        icon(Icon::MessageQuestion),
        if asked.len() == 1 {
            "Question"
        } else {
            "Questions"
        },
        escape(&foot),
    )
}

/// A plan the assistant wrote, as the checklist it is.
fn plan(tool: &Tool, steps: &[(Step, String)], index: usize) -> String {
    let done = steps.iter().filter(|(s, _)| *s == Step::Done).count();
    let items: String = steps
        .iter()
        .map(|(step, text)| {
            let (class, mark) = match step {
                Step::Done => ("done", icon(Icon::Check)),
                Step::Doing => ("doing", icon(Icon::ArrowRight)),
                Step::Pending => ("pending", icon(Icon::Circle)),
            };
            format!(
                "<li class=\"{class}\">{mark}<span>{}</span></li>",
                escape(text)
            )
        })
        .collect();
    format!(
        "<section class=\"conversation-plan{}\" data-message=\"{index}\">\
        <header>{}<span>Plan</span><span class=\"conversation-plan-count\">{done} of {}</span></header>\
        <ul>{items}</ul></section>",
        if tool.failed { " failed" } else { "" },
        icon(Icon::ListTree),
        steps.len(),
    )
}

#[test]
fn reading_back_keeps_absolute_messages_folds_and_pictures_without_redrawing_the_tail() {
    let mut messages = vec![
        Message {
            role: Role::User,
            text: "hello".into(),
            at_ms: None,
            thinking: false,
            incoming: None,
            turn_error: false,
            narration: false,
            tool: None,
        };
        400
    ];
    messages[201].role = Role::Assistant;
    messages[201].thinking = true;
    let mut renderer = ConversationRenderer::default();
    let thumbs = HashMap::from([(
        PathBuf::from("/a"),
        Some(Arc::<str>::from("data:image/png;base64,AA")),
    )]);
    let known = KnownCodes::default();
    for before in [300, 100] {
        let draws = renderer.draws;
        let pictures = [MessagePictures {
            stamps: Default::default(),
            message: 300 - before,
            paths: vec!["/a".into()],
        }];
        let html = renderer.render_at(
            ("a", before),
            &messages[before - 100..],
            false,
            &known,
            &pictures,
            &thumbs,
        );
        assert!(html.contains("data-conversation-earlier"));
        let (_, tail) = html.split_once(r#"data-message="300""#).unwrap();
        assert!(
            tail.split_once("</section>")
                .unwrap()
                .0
                .contains(r#"data-conversation-picture="/a""#)
        );
        assert!(tail.contains(r#"data-progress="thought-301""#));
        assert_eq!(renderer.draws - draws, 200);
    }
    assert!(
        !conversation_fragment(&messages, false, &known, &[], &thumbs)
            .contains("data-conversation-earlier")
    );
}

#[cfg(test)]
mod tests;
