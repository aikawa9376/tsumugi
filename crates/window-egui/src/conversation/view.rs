use super::document::{self, Point, Style};
use super::rows;
use crate::markdown::{self as md, Colouring, Syntax};
use crate::tokens::{height, radius, space};
use crate::{
    diagrams::{self, Kind as DiagramKind, Picture as DiagramPicture, State as DiagramState},
    emoji::{self, Emoji},
    sidebar::Draw,
    theme,
};
use eframe::egui::{
    text::{CCursor, CCursorRange},
    text_selection::visuals::paint_text_selection,
    *,
};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};
use tsumugi_core::{
    content::{Area, Tab, WindowId},
    icons::Icon,
    msg::Msg,
};
use tsumugi_model::conversation::{
    Message, Role,
    incoming::Kind as IncomingKind,
    runs,
    tools::{self, Kind as ToolKind, Phase, Step},
};
use tsumugi_protocol::TranscriptRead;
use tsumugi_term::Palette;
use unicode_segmentation::UnicodeSegmentation;

/// How far each level of a list stands in.
const LIST: f32 = 28.;

/// The byte each character of `cell` as drawn is of, `start` that of its
/// first, and then its end.
pub(crate) fn bytes(cell: &str, start: usize) -> Vec<usize> {
    let mut bytes = vec![];
    for (at, g) in cell.grapheme_indices(true) {
        if emoji::gapped(g).1.is_empty() {
            bytes.extend(g.char_indices().map(|(j, _)| start + at + j))
        } else {
            bytes.push(start + at)
        }
    }
    bytes.push(start + cell.len());
    bytes
}

/// Where the piece of code `code` stands in `galley`, line by line; `bytes`
/// are those of its characters.
pub(crate) fn chips(
    galley: &eframe::egui::Galley,
    bytes: &[usize],
    code: &std::ops::Range<usize>,
) -> Vec<Rect> {
    let a = bytes.partition_point(|b| *b < code.start);
    let b = bytes.partition_point(|b| *b < code.end);
    let mut chips: Vec<Rect> = vec![];
    for k in a..b {
        // The end of a character by the next one's start, which stands on
        // another line when the text wraps there.
        let start = galley.pos_from_cursor(CCursor::new(k));
        let end = galley.pos_from_cursor(CCursor::new(k + 1));
        let wraps = end.top() != start.top();
        // A place between two rows is told as the end of the first: a
        // character that opens a row starts at that row's edge, not there.
        let (start, right) = if wraps && end.left() > 0.5 {
            (Rect::from_min_max(pos2(0., end.top()), end.max), end.left())
        } else if wraps {
            (start, start.left() + 8.5)
        } else {
            (start, end.left())
        };
        // Before more text the room beside the code is in `right` already.
        let edge = if k + 1 == b && b + 1 < bytes.len() {
            -1.
        } else {
            4.
        };
        let room = (start.height() - 20.).max(0.) / 2.;
        let piece = Rect::from_min_max(
            pos2(start.left() - 4., start.top() + room),
            pos2(right + edge, start.bottom() - room),
        );
        match chips.last_mut() {
            Some(last) if last.top() == piece.top() => *last = last.union(piece),
            _ => chips.push(piece),
        }
    }
    chips
}

pub(super) fn prefix(before: usize, index: usize) -> f32 {
    if index != 0 {
        0.
    } else if before > 0 {
        66.
    } else {
        24.
    }
}

const PAD: f32 = space::BASE + space::XS;
/// Reserve the painted margins in the scroll and selection layout.
fn markdown_spacing(style: Style, list: bool, level: u8) -> (f32, f32) {
    let gap = if list { space::MD } else { 9. };
    match style {
        Style::Code => (md::HEADER + md::CODE_Y, md::CODE_Y + space::LG),
        Style::Heading => {
            let h = md::heading(level);
            (BODY * h.above, h.below + gap)
        }
        Style::Table => (7., 7.),
        Style::Rule => (12., 12.),
        _ => (0., gap),
    }
}

/// The size of what is written, as the other window has it.
const BODY: f32 = 16.;

pub fn whole(before: usize, n: usize) -> Option<usize> {
    (before > 0).then(|| before.saturating_add(n))
}

enum BlockGraphic {
    Ready {
        picture: DiagramPicture,
        size: Vec2,
        source: String,
    },
    Failed {
        note: String,
        label: &'static str,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DiffBand {
    None,
    Added,
    Removed,
    Same,
    Gap,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AskedState {
    Waiting,
    Answered,
    Dismissed,
}

/// What a row of a question drawn in the conversation is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum AskedRow {
    Header,
    Text,
    /// An option: its number, whether it was picked, whether a row about it
    /// follows.
    Option(usize, bool, bool),
    About(bool),
    Own,
}

struct RunHeader {
    title: String,
    target: String,
    icon: Icon,
    lines: (usize, usize),
    failed: usize,
    expanded: bool,
}

struct ItemHeader {
    top: f32,
    icon: Icon,
    verb: String,
    target: String,
    lines: (usize, usize),
    failed: bool,
    expanded: bool,
    indented: bool,
}

enum Card {
    None,
    User(f32),
    Incoming {
        icon: Icon,
        sender: String,
        role: Option<String>,
        code: Option<String>,
        summary: String,
        open: bool,
        has_more: bool,
        showing_more: bool,
        box_height: f32,
    },
    TurnError {
        preview: String,
        expanded: bool,
        box_height: f32,
    },
    Plan {
        done: usize,
        total: usize,
        failed: bool,
        steps: Vec<Step>,
        box_height: f32,
    },
    Asked {
        state: AskedState,
        title: &'static str,
        foot: String,
        rows: Vec<AskedRow>,
        box_height: f32,
    },
    Progress {
        box_height: f32,
    },
}

#[derive(Default)]
enum Decoration {
    #[default]
    None,
    Divider(f32),
    Quote(Option<md::Alert>, bool, f32),
    Task(bool),
    Table(usize, bool, f32),
}

struct Run {
    links: super::inline::Links,
    /// The grounds of its pieces of code, a rectangle for each line of one.
    chips: Vec<Rect>,
    code: Option<(String, Syntax)>,
    graphic: Option<BlockGraphic>,
    formulas: Vec<super::inline::InlineFormula>,
    failures: Vec<super::inline::InlineFailure>,
    pos: Pos2,
    galley: Arc<Galley>,
    bytes: Vec<usize>,
    pictures: Vec<Option<char>>,
    heading: Option<u8>,
    decoration: Decoration,
    diff: DiffBand,
    muted: bool,
    error_label: bool,
    indented: f32,
}

struct Layout {
    card: Card,
    header: Option<RunHeader>,
    item: Option<ItemHeader>,
    duration: Option<String>,
    pictures_y: f32,
    footer: f32,
    work: bool,
    has_diagrams: bool,
    pictures: Vec<(super::thumb::Key, super::thumb::Thumb)>,
    source: Message,
    codes: std::collections::BTreeSet<tsumugi_model::SessionCode>,
    height: f32,
    runs: Vec<Run>,
    /// What is drawn of it, which a selection counts its bytes in.
    text: String,
}

enum Toggle {
    Run(usize),
    Item(usize),
    Incoming(usize),
    IncomingMore(usize),
    Error(usize),
}

#[derive(Default)]
pub struct View {
    pub thread: String,
    before: usize,
    top: usize,
    offset: f32,
    end: bool,
    grab: f32,
    width: f32,
    scale: f32,
    ink: Option<Color32>,
    palette: Palette,
    diagrams_rev: u64,
    /// The `syntax::rev()` the code of the cached rows was coloured with.
    syntax_rev: u64,
    inline: super::inline::Ink,
    cache: HashMap<usize, Layout>,
    /// Pictures of rows laid out anew, not to be read again.
    kept: HashMap<super::thumb::Key, super::thumb::Thumb>,
    expanded: HashSet<usize>,
    expanded_items: HashSet<usize>,
    toggled_incoming: HashSet<usize>,
    expanded_more: HashSet<usize>,
    loading_earlier: Option<usize>,
    anchor: Point,
    head: Point,
    dragging: bool,
    copying: bool,
    keys: Vec<Key>,
    requested_prefix: bool,
    revision: Option<u64>,
    working: bool,
    groups: rows::Groups,
    known: tsumugi_model::KnownCodes,
    issues: HashSet<u64>,
}

impl View {
    pub fn new(thread: &str) -> Self {
        Self {
            thread: thread.into(),
            end: true,
            ..Default::default()
        }
    }

    fn drain_cache(&mut self) {
        self.kept
            .extend(self.cache.drain().flat_map(|(_, l)| l.pictures));
    }

    fn layout(&mut self, ui: &Ui, read: &TranscriptRead, i: usize) -> &Layout {
        let m = &read.messages[i];
        let full = self.width;
        let abs = read.before + i;
        let group = self.groups.at(&read.messages, i, self.working);
        let first = group.map_or(i, |g| g.range.start);
        let run_expanded = self.expanded.contains(&(read.before + first));
        let item_expanded = self.expanded_items.contains(&abs);
        let working = self.working;
        let live_tail = working && i + 1 == read.messages.len();
        let known = &self.known;
        let issues = &self.issues;
        let toggled_incoming = self.toggled_incoming.contains(&abs);
        let showing_more = self.expanded_more.contains(&abs);
        let error_expanded = self.expanded.contains(&abs);
        let kept = &mut self.kept;
        self.cache.entry(i).or_insert_with(|| {
            // Merge consecutive thinking messages inside a work run onto the first of the streak.
            let merged_thought_tail = group.is_some()
                && i > first
                && m.thinking
                && m.tool.is_none()
                && read.messages[i - 1].thinking
                && read.messages[i - 1].tool.is_none();
            let hidden = (group.is_some() && !run_expanded && first != i) || merged_thought_tail;
            if hidden {
                return Layout {
                    card: Card::None,
                    header: None,
                    item: None,
                    duration: None,
                    pictures_y: 0.,
                    footer: 0.,
                    work: group.is_some(),
                    has_diagrams: false,
                    pictures: Vec::new(),
                    source: m.clone(),
                    codes: Default::default(),
                    height: 0.,
                    runs: Vec::new(),
                    text: String::new(),
                };
            }

            let mut card = Card::None;
            let mut header = None;
            let mut item = None;
            let mut doc = document::Document::default();
            let mut inset_x = 0f32;
            let mut y = 0f32;
            let mut user = false;
            let mut dim_body = false;

            if let Some(g) = group {
                let live = working && g.range.end == read.messages.len();
                if first == i {
                    header = Some(RunHeader {
                        title: g.title.clone(),
                        target: g.target.clone(),
                        icon: g.icon,
                        lines: g.lines,
                        failed: g.failed,
                        expanded: run_expanded,
                    });
                    y = height::LINE;
                }
                if run_expanded {
                    let show_detail = if g.single {
                        true
                    } else {
                        if first == i {
                            y += space::MD;
                        }
                        let top = y;
                        let ih = if let Some(tool) = &m.tool {
                            let phase = Phase::of(tool, live);
                            let line = tools::line(tool, phase);
                            let icon = match phase {
                                Phase::Running => Icon::Loader,
                                Phase::Failed => Icon::X,
                                Phase::Done => rows::kind_icon(ToolKind::of(&tool.name)),
                            };
                            let lines =
                                tools::edit(tool).map_or((0, 0), |c| tools::counted(tool, &c));
                            ItemHeader {
                                top,
                                icon,
                                verb: line.verb,
                                target: line.target,
                                lines,
                                failed: phase == Phase::Failed,
                                expanded: item_expanded,
                                indented: true,
                            }
                        } else {
                            ItemHeader {
                                top,
                                icon: Icon::Message,
                                verb: "Thought".into(),
                                target: String::new(),
                                lines: (0, 0),
                                failed: false,
                                expanded: item_expanded,
                                indented: true,
                            }
                        };
                        item = Some(ih);
                        y += height::LINE;
                        item_expanded
                    };
                    if show_detail {
                        inset_x = if g.single { 24. } else { 46. };
                        y += space::MD;
                        if let Some(tool) = &m.tool {
                            doc = document::tool_detail(tool, live);
                        } else {
                            // Gather any consecutive thinking messages in this streak.
                            let mut parts = vec![m.text.as_str()];
                            let mut k = i + 1;
                            while k < g.range.end
                                && read.messages[k].thinking
                                && read.messages[k].tool.is_none()
                            {
                                parts.push(read.messages[k].text.as_str());
                                k += 1;
                            }
                            doc = document::parse(&parts.join("\n\n"));
                            dim_body = true;
                        }
                    }
                }
            } else if let (Some(source), Some(tool)) = (&m.incoming, &m.tool) {
                let open = source.kind.open() ^ toggled_incoming;
                let (parsed, has_more) = if open {
                    document::incoming_doc(m, showing_more)
                } else {
                    (document::Document::default(), false)
                };
                let icon = match source.kind {
                    _ if source.compaction => Icon::Clock,
                    IncomingKind::Schedule => Icon::Clock,
                    IncomingKind::Slack => Icon::World,
                    IncomingKind::Message | IncomingKind::Report => Icon::Message,
                };
                doc = parsed;
                inset_x = 12.;
                y = if open { 38. } else { 32. };
                card = Card::Incoming {
                    icon,
                    sender: source.sender.clone(),
                    role: source.role.clone(),
                    code: source.code.clone(),
                    summary: tool.summary.clone(),
                    open,
                    has_more,
                    showing_more,
                    box_height: 0.,
                };
            } else if m.turn_error {
                let preview = runs::error_preview(&m.text);
                if error_expanded {
                    let mut d = document::Document::default();
                    d.rows.push((0..m.text.len(), Style::Code));
                    d.text = m.text.clone();
                    doc = d;
                }
                inset_x = 12.;
                y = if error_expanded { 36. } else { 32. };
                card = Card::TurnError {
                    preview,
                    expanded: error_expanded,
                    box_height: 0.,
                };
            } else if let Some(tool) = &m.tool
                && let Some(steps) = tools::plan(tool)
            {
                let done = steps.iter().filter(|(s, _)| *s == Step::Done).count();
                let total = steps.len();
                let mut d = document::Document::default();
                let mut step_states = Vec::with_capacity(total);
                for (step, text) in steps {
                    step_states.push(step);
                    let start = if d.rows.is_empty() {
                        0
                    } else {
                        d.text.push('\n');
                        d.text.len()
                    };
                    d.text.push_str(&text);
                    d.rows.push((start..d.text.len(), Style::Body));
                }
                doc = d;
                inset_x = 34.;
                y = 36.;
                card = Card::Plan {
                    done,
                    total,
                    failed: tool.failed,
                    steps: step_states,
                    box_height: 0.,
                };
            } else if let Some(tool) = &m.tool
                && let Some(asked) = tools::questions(tool)
            {
                let answers = tool.answered();
                let (state, foot) = match (&tool.output, tool.dismissed()) {
                    (_, true) => (AskedState::Dismissed, "Not answered".to_string()),
                    (Some(_), false) => (AskedState::Answered, "Answered".to_string()),
                    (None, false) if live_tail => {
                        let most = asked.first().map_or(0, |q| q.options.len()).min(9);
                        (
                            AskedState::Waiting,
                            if most > 1 {
                                format!("Press 1–{most} to answer, or answer in the console")
                            } else {
                                "Answer in the console".to_string()
                            },
                        )
                    }
                    (None, false) => (AskedState::Dismissed, "Not answered".to_string()),
                };
                let mut d = document::Document::default();
                let mut asked_rows = Vec::new();
                let mut push_row = |text: &str, style: Style, row: AskedRow| {
                    if !d.rows.is_empty() {
                        d.text.push('\n');
                    }
                    let start = d.text.len();
                    d.text.push_str(text);
                    d.rows.push((start..d.text.len(), style));
                    asked_rows.push(row);
                };
                for (at, q) in asked.iter().enumerate() {
                    if !q.header.is_empty() {
                        push_row(&q.header, Style::Body, AskedRow::Header);
                    }
                    if !q.text.is_empty() {
                        push_row(&q.text, Style::Body, AskedRow::Text);
                    }
                    let (chosen, own) = answers
                        .get(at)
                        .and_then(Option::as_deref)
                        .map(|a| q.split_answer(a))
                        .unwrap_or_default();
                    for (n, (label, about)) in q.options.iter().enumerate() {
                        let picked = chosen.contains(label);
                        let more = !about.is_empty();
                        push_row(label, Style::Body, AskedRow::Option(n + 1, picked, more));
                        if more {
                            push_row(about, Style::Body, AskedRow::About(picked));
                        }
                    }
                    if let Some(own) = own {
                        push_row(&own, Style::Quote, AskedRow::Own);
                    }
                }
                doc = d;
                inset_x = 14.;
                y = 36.;
                card = Card::Asked {
                    state,
                    title: if asked.len() == 1 {
                        "Question"
                    } else {
                        "Questions"
                    },
                    foot,
                    rows: asked_rows,
                    box_height: 0.,
                };
            } else if m.narration && m.tool.is_none() {
                doc = document::parse(&m.text);
                inset_x = 14.;
                y = 22.;
                dim_body = true;
                card = Card::Progress { box_height: 0. };
            } else {
                user = m.role == Role::User;
                doc = document::message(m, false);
                if user {
                    inset_x = rows::USER_INDENT;
                }
                y = 0.;
            }

            doc.link_issues(issues);
            let width = if user {
                rows::user_width(full)
            } else {
                (full - inset_x - if matches!(card, Card::None) { 0. } else { 12. }).max(1.)
            };
            let mut listed = false;
            let mut has_diagrams = false;
            let mut runs = vec![];
            let palette = &self.palette;
            let scale = self.scale.max(1.);
            for (row_idx, (range, style)) in doc.rows.into_iter().enumerate() {
                let line = &doc.text[range.clone()];
                let cells = if matches!(style, Style::Table) {
                    line.split('\t').collect::<Vec<_>>()
                } else {
                    vec![line]
                };
                // In a list the text hangs right of its mark.
                let list = doc.lists.get(&row_idx).copied();
                let asked = match &card {
                    Card::Asked { rows, state, .. } => {
                        let left = *state == AskedState::Waiting;
                        rows.get(row_idx).map(|row| (*row, left))
                    }
                    _ => None,
                };
                let step = match &card {
                    Card::Plan { steps, .. } => steps.get(row_idx).copied(),
                    _ => None,
                };
                // The room its box leaves around an option.
                let (inset_x, width) = match asked {
                    Some((AskedRow::Header, _)) => {
                        if row_idx > 0 {
                            y += 16.;
                        }
                        (inset_x + 8., width - 8.)
                    }
                    Some((AskedRow::Option(..), _)) => {
                        y += PAD;
                        (inset_x + 38., width - 68.)
                    }
                    Some((AskedRow::About(_), _)) => (inset_x + 38., width - 68.),
                    _ => (inset_x, width),
                };
                // Space again between a list and the text after it.
                if std::mem::replace(&mut listed, list.is_some()) && list.is_none() {
                    y += 6.;
                }
                let hang = list.map_or(0., |(depth, _)| depth as f32 * LIST);
                if matches!(style, Style::Mermaid | Style::Math) {
                    has_diagrams = true;
                    let kind = if matches!(style, Style::Mermaid) {
                        DiagramKind::Mermaid
                    } else {
                        DiagramKind::DisplayMath
                    };
                    let label = if matches!(style, Style::Mermaid) {
                        "Diagram"
                    } else {
                        "Formula"
                    };
                    let column = if list.is_some() { width - hang } else { width };
                    let state = diagrams::get(ui.ctx(), kind, line, palette, 16., scale);
                    match state {
                        DiagramState::Ready(picture) => {
                            let fitted = diagrams::fit(picture.size, (column - 16.).max(40.));
                            let galley = ui.painter().layout_no_wrap(
                                String::new(),
                                FontId::proportional(14.),
                                Color32::TRANSPARENT,
                            );
                            let pos = pos2(inset_x + hang, y);
                            runs.push(Run {
                                links: Vec::new(),
                                chips: Vec::new(),
                                code: None,
                                graphic: Some(BlockGraphic::Ready {
                                    picture,
                                    size: fitted,
                                    source: line.to_owned(),
                                }),
                                formulas: Vec::new(),
                                failures: Vec::new(),
                                pos,
                                galley,
                                bytes: vec![range.start, range.end],
                                pictures: Vec::new(),
                                heading: None,
                                decoration: Decoration::None,
                                diff: DiffBand::None,
                                muted: false,
                                error_label: false,
                                indented: inset_x,
                            });
                            y += (fitted.y + 16.).max(28.)
                                + markdown_spacing(style, list.is_some(), 1).1;
                            continue;
                        }
                        DiagramState::Pending | DiagramState::Failed(_) => {
                            y += md::HEADER + md::CODE_Y;
                            let laid = self.inline.layout_with_math(
                                ui,
                                line,
                                range.start,
                                &doc.spans,
                                FontId::monospace(14.),
                                (column - 2. * md::CODE_X).max(1.),
                                None,
                            );
                            let graphic = match state {
                                DiagramState::Failed(note) => {
                                    Some(BlockGraphic::Failed { note, label })
                                }
                                _ => None,
                            };
                            let extra = if graphic.is_some() { 20. } else { 0. };
                            let height = laid.galley.size().y.max(18.) + extra;
                            runs.push(Run {
                                links: laid.links,
                                chips: Vec::new(),
                                code: Some((line.to_owned(), Syntax::default())),
                                graphic,
                                formulas: Vec::new(),
                                failures: Vec::new(),
                                pos: pos2(inset_x + hang + md::CODE_X, y),
                                galley: laid.galley,
                                bytes: laid.bytes,
                                pictures: laid.pictures,
                                heading: None,
                                decoration: Decoration::None,
                                diff: DiffBand::None,
                                muted: false,
                                error_label: false,
                                indented: inset_x,
                            });
                            y += height + PAD + space::LG;
                            continue;
                        }
                    }
                }
                let level = doc.headings.get(&row_idx).copied().unwrap_or(1);
                let heading = md::heading(level);
                let alert = doc.alerts.get(&row_idx).copied();
                let first = doc.alert_heads.contains(&row_idx);
                let table = doc.tables.get(&row_idx).copied();
                let task = doc.tasks.get(&row_idx).copied();
                let (before, mut after) = markdown_spacing(style, list.is_some(), level);
                // What opens a message needs no room above its heading.
                if style != Style::Heading || row_idx > 0 {
                    y += before;
                }
                if first {
                    y += md::ALERT_TOP;
                }
                if alert.is_some() {
                    after += md::ALERT_BOTTOM;
                }
                let quoted = style == Style::Quote || alert.is_some();
                let inset_x = inset_x + if quoted { md::QUOTE_X } else { 0. };
                let width = width
                    - if quoted { md::QUOTE_X } else { 0. }
                    - if alert.is_some() { 12. } else { 0. };
                let pad = match style {
                    Style::Code => md::CODE_X,
                    Style::Table => 12.,
                    _ => 0.,
                };
                let row_start = runs.len();
                let diff = match style {
                    Style::DiffAdded => DiffBand::Added,
                    Style::DiffRemoved => DiffBand::Removed,
                    Style::DiffSame => DiffBand::Same,
                    Style::DiffGap => DiffBand::Gap,
                    _ => DiffBand::None,
                };
                let cells = match list {
                    Some((_, mark)) if mark > 0 => vec![&line[..mark], &line[mark..]],
                    _ => cells,
                };
                let marked = list.is_some_and(|(_, mark)| mark > 0);
                let column = if list.is_some() {
                    width - hang
                } else {
                    width / cells.len() as f32
                };
                let mut start = range.start;
                let mut height = if diff != DiffBand::None { 16f32 } else { 18f32 };
                for (col, cell) in cells.into_iter().enumerate() {
                    let font = match style {
                        _ if matches!(asked, Some((AskedRow::Header | AskedRow::About(_), _))) => {
                            FontId::proportional(12.)
                        }
                        _ if matches!(asked, Some((AskedRow::Text, _))) => theme::bold(14.),
                        _ if step == Some(Step::Doing) => theme::bold(13.),
                        Style::Heading => theme::bold(BODY * heading.scale),
                        Style::Table if table.is_some_and(|(n, _)| n == 0) => theme::bold(BODY),
                        Style::Code => FontId::monospace(13.5),
                        Style::DiffAdded
                        | Style::DiffRemoved
                        | Style::DiffSame
                        | Style::DiffGap => FontId::monospace(12.5),
                        Style::Label => theme::bold(12.),
                        _ if dim_body => FontId::proportional(13.),
                        _ if group.is_some()
                            || matches!(card, Card::Plan { .. } | Card::Asked { .. }) =>
                        {
                            FontId::proportional(13.)
                        }
                        _ => FontId::proportional(BODY),
                    };
                    let math_palette = (!matches!(
                        style,
                        Style::Code
                            | Style::Label
                            | Style::DiffAdded
                            | Style::DiffRemoved
                            | Style::DiffSame
                            | Style::DiffGap
                    ))
                    .then_some(palette);
                    let room = (column - if pad > 0. { 2. * pad } else { PAD }).max(1.);
                    let mut code = None;
                    let laid = if style == Style::Code {
                        let language = doc.languages.get(&row_idx).cloned();
                        let syntax = Syntax::new(cell, language, Colouring::AtOnce(ui.ctx()));
                        let galley = syntax.layout(ui, cell, BODY, room, &self.inline.syntax);
                        code = Some((cell.to_owned(), syntax));
                        super::inline::LaidOut {
                            galley,
                            bytes: bytes(cell, start),
                            pictures: emoji::gapped(cell).1,
                            links: vec![],
                            codes: vec![],
                            formulas: vec![],
                            failures: vec![],
                            has_math: false,
                        }
                    } else {
                        self.inline.layout_with_math(
                            ui,
                            cell,
                            start,
                            &doc.spans,
                            font,
                            room,
                            math_palette,
                        )
                    };
                    has_diagrams |= laid.has_math;
                    start += cell.len();
                    // The tab between two cells; a mark runs on into its text.
                    start += usize::from(!marked);
                    height = height.max(laid.galley.size().y);
                    let chips = laid
                        .codes
                        .iter()
                        .flat_map(|c| chips(&laid.galley, &laid.bytes, c))
                        .collect();
                    let pos = match list {
                        Some(_) if marked && col == 0 => {
                            pos2(inset_x + hang - 6. - laid.galley.size().x, y)
                        }
                        Some(_) => pos2(inset_x + hang + pad, y),
                        None => pos2(inset_x + col as f32 * column + pad, y),
                    };
                    let error_label = matches!(style, Style::Label) && cell == "Error";
                    let passed = |picked: bool, open: bool| !picked && !open;
                    let muted = dim_body
                        || matches!(style, Style::Label) && !error_label
                        || step == Some(Step::Done)
                        || match asked {
                            Some((AskedRow::Header | AskedRow::About(_), _)) => true,
                            Some((AskedRow::Option(_, picked, _), open)) => passed(picked, open),
                            _ => false,
                        };
                    runs.push(Run {
                        links: laid.links,
                        chips,
                        code,
                        graphic: None,
                        formulas: laid.formulas,
                        failures: laid.failures,
                        galley: laid.galley,
                        pos,
                        bytes: laid.bytes,
                        pictures: laid.pictures,
                        heading: None,
                        decoration: Decoration::None,
                        diff,
                        muted,
                        error_label,
                        indented: inset_x,
                    });
                }
                if style == Style::Rule {
                    height = 1.;
                }
                if let Some(run) = runs.get_mut(row_start) {
                    run.heading = (style == Style::Heading).then_some(level);
                    run.decoration = if let Some(done) = task {
                        Decoration::Task(done)
                    } else if let Some((row, last)) = table {
                        Decoration::Table(row, last, height)
                    } else if quoted {
                        Decoration::Quote(alert, first, height)
                    } else if style == Style::Rule {
                        Decoration::Divider(0.)
                    } else if style == Style::Heading && heading.below > 0. {
                        Decoration::Divider(height + heading.below - 1.)
                    } else {
                        Decoration::None
                    };
                }
                let gap = if let Some((row, _)) = asked {
                    match row {
                        AskedRow::Option(_, _, true) => space::SM,
                        AskedRow::Option(..) | AskedRow::About(_) => PAD + space::BASE,
                        AskedRow::Header => 6.,
                        AskedRow::Text | AskedRow::Own => 8.,
                    }
                } else if step.is_some() {
                    6.
                } else if diff != DiffBand::None {
                    2.
                } else if matches!(style, Style::Label) {
                    4.
                } else if table.is_some_and(|(_, last)| last) {
                    after + 9.
                } else {
                    after
                };
                y += height + gap;
            }
            let last = group
                .filter(|_| !run_expanded)
                .map_or(i, |g| g.range.end - 1);
            let pictures = (i..=last)
                .flat_map(|k| super::thumb::keys(&read.pictures, k))
                .collect::<Vec<_>>();
            let pictures_y = y + 6.;
            if !pictures.is_empty() {
                y += 92.;
            }
            if user {
                card = Card::User(y);
            }
            match &mut card {
                Card::Incoming {
                    open,
                    has_more,
                    box_height,
                    ..
                } => {
                    if *open && *has_more {
                        y += 26.;
                    }
                    if *open {
                        y += 8.;
                    }
                    *box_height = y;
                }
                Card::TurnError {
                    expanded,
                    box_height,
                    ..
                } => {
                    if *expanded {
                        y += 8.;
                    }
                    *box_height = y;
                }
                Card::Plan { box_height, .. } => {
                    y += 8.;
                    *box_height = y;
                }
                Card::Asked { box_height, .. } => {
                    y += 28.;
                    *box_height = y;
                }
                Card::Progress { box_height } => {
                    *box_height = y;
                }
                _ => {}
            }
            let footer = y;
            let show_footer = group.is_none()
                && !matches!(
                    card,
                    Card::Incoming { .. }
                        | Card::Plan { .. }
                        | Card::Asked { .. }
                        | Card::Progress { .. }
                );
            y += if group.is_some() {
                let ends = group.is_some_and(|g| last + 1 == g.range.end);
                if ends {
                    16.
                } else if !item_expanded {
                    space::MD
                } else {
                    12.
                }
            } else if show_footer {
                48.
            } else if matches!(card, Card::Progress { .. }) {
                8.
            } else {
                16.
            };
            let duration = rows::duration(&read.messages, last, working);
            if duration.is_some() {
                y += 32.
            }
            let prose = tsumugi_model::code_mentions(&[tsumugi_model::Run {
                text: &m.text,
                kind: tsumugi_model::RunKind::Prose,
            }]);
            let mut codes = m
                .quoted_codes()
                .filter(|c| known.running.contains(c) || known.ended.contains(c))
                .collect::<std::collections::BTreeSet<_>>();
            codes.extend(
                prose
                    .into_iter()
                    .filter(|m| known.standing(m).is_some())
                    .map(|m| m.code),
            );
            Layout {
                codes,
                pictures: pictures
                    .into_iter()
                    .map(|k| {
                        let thumb = kept.remove(&k).unwrap_or_default();
                        (k, thumb)
                    })
                    .collect(),
                text: doc.text,
                source: m.clone(),
                card,
                header,
                item,
                duration,
                pictures_y,
                footer,
                work: group.is_some(),
                has_diagrams,
                height: y,
                runs,
            }
        })
    }

    pub fn input(
        &mut self,
        event: &Event,
        read: &TranscriptRead,
        tab: &Tab,
        out: &mut Vec<Msg>,
    ) -> bool {
        let (key, m) = match event {
            Event::Copy => {
                self.copying = self.head != self.anchor;
                return true;
            }
            Event::Key {
                key,
                modifiers,
                pressed: true,
                ..
            } => (*key, *modifiers),
            _ => return false,
        };
        match key {
            Key::A if m.command => {
                self.anchor = (0, 0);
                let n = read.messages.len();
                if let Some(messages) = whole(read.before, n) {
                    out.push(Msg::ConversationEarlier {
                        tab: tab.clone(),
                        messages,
                    });
                }
                self.head = (read.before + n - 1, usize::MAX);
            }
            Key::C if m.command => self.copying = self.head != self.anchor,
            Key::Home | Key::End | Key::PageUp | Key::PageDown => self.keys.push(key),
            _ if super::motion(key, m) => self.keys.push(key),
            _ => return false,
        }
        true
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        draw: &mut Draw<'_>,
        id: WindowId,
        tab: &Tab,
        read: &TranscriptRead,
        emoji: &mut Emoji,
    ) {
        let n = read.messages.len();
        if n == 0 {
            if let Some(messages) = tsumugi_core::content::conversation_earlier(read) {
                ui.vertical_centered(|ui| {
                    ui.add_space(12.);
                    self.earlier_button(ui, draw, tab, read.before, messages);
                });
            }
            ui.vertical_centered(|ui| {
                ui.add_space(48.);
                ui.colored_label(draw.theme.var("--text-2"), "No conversation yet.");
            });
            return;
        }
        let focused = draw.state.view.content.windows.focused_window() == Some(id)
            && draw.state.view.content.focus != Area::Sidebar
            && !ui.ctx().egui_wants_keyboard_input();
        let bounds = ui.available_rect_before_wrap();
        let h = bounds.height().max(1.);
        let width = rows::column(bounds.width());
        let left = bounds.center().x - width / 2.;
        let scale = ui.ctx().pixels_per_point();
        let ink = ui.visuals().text_color();
        let inline = super::inline::Ink::new(draw.theme);
        if self.inline != inline {
            self.inline = inline;
            self.drain_cache();
        }
        if self.before != read.before {
            self.top = (self.top + self.before).saturating_sub(read.before);
            self.before = read.before;
            self.loading_earlier = None;
            self.drain_cache();
        }
        self.top = self.top.min(n - 1);
        if self.width != width || self.scale != scale || self.ink != Some(ink) {
            self.drain_cache();
            self.width = width;
            self.scale = scale;
            self.ink = Some(ink);
        }
        if self.palette != draw.theme.palette {
            self.palette = draw.theme.palette.clone();
            self.drain_cache();
        }
        let syntax_rev = crate::syntax::rev();
        if self.syntax_rev != syntax_rev {
            self.syntax_rev = syntax_rev;
            self.drain_cache();
        }
        let diagrams_rev = diagrams::poll(ui.ctx());
        if self.diagrams_rev != diagrams_rev {
            self.diagrams_rev = diagrams_rev;
            let kept = &mut self.kept;
            self.cache.retain(|_, l| {
                if l.has_diagrams {
                    kept.extend(l.pictures.drain(..));
                    false
                } else {
                    true
                }
            });
        }
        if self.revision != Some(draw.state.revision) {
            self.revision = Some(draw.state.revision);
            self.groups = Default::default();
            self.working = matches!(tab,Tab::Session(env,s) if draw.state.hosts.session(env,s).is_some_and(|(_,s)|matches!(s.state,tsumugi_model::State::Working|tsumugi_model::State::Waiting(_)|tsumugi_model::State::Starting)));
            let known = tsumugi_core::ended::known(&draw.state.hosts, &draw.state.readings, tab);
            let issues = draw
                .state
                .hosts
                .work(tab.environment())
                .map(|work| work.tree.local_issues.iter().map(|i| i.number).collect())
                .unwrap_or_default();
            if self.known != known || self.issues != issues {
                self.known = known;
                self.issues = issues;
                self.drain_cache();
            }
            let kept = &mut self.kept;
            self.cache.retain(|i, l| {
                let stays = !l.work
                    && l.duration.is_none()
                    && i + 1 < read.messages.len()
                    && read.messages.get(*i) == Some(&l.source)
                    && l.pictures
                        .iter()
                        .map(|(k, _)| k)
                        .eq(super::thumb::keys(&read.pictures, *i).iter());
                if !stays {
                    kept.extend(l.pictures.drain(..));
                }
                stays
            });
        }
        let keys = std::mem::take(&mut self.keys);
        if focused && self.copying && self.anchor.min(self.head).0 >= read.before {
            self.copying = false;
            let relative = |(i, b): Point| {
                if i < read.before {
                    (0, 0)
                } else {
                    (i - read.before, b)
                }
            };
            let (from, to) = (relative(self.anchor), relative(self.head));
            // Where a selection starts and ends is counted in what is drawn,
            // which on a card is less than all it says.
            let ends = [from.0, to.0].map(|i| {
                let i = i.min(n - 1);
                (i, self.layout(ui, read, i).text.clone())
            });
            ui.copy_text(document::copy(n, from, to, |i| {
                if let Some((_, text)) = ends.iter().find(|(at, t)| *at == i && !t.is_empty()) {
                    return text.clone();
                }
                let abs = read.before + i;
                let group = self.groups.at(&read.messages, i, self.working);
                if let Some(g) = group {
                    let run_expanded = self.expanded.contains(&(read.before + g.range.start));
                    if !run_expanded {
                        return if i == g.range.start {
                            g.title.clone()
                        } else {
                            String::new()
                        };
                    }
                    let detail = g.single || self.expanded_items.contains(&abs);
                    return document::message(&read.messages[i], detail).text;
                }
                let expanded = if read.messages[i].turn_error {
                    self.expanded.contains(&abs)
                } else if let Some(source) = &read.messages[i].incoming {
                    source.kind.open() ^ self.toggled_incoming.contains(&abs)
                } else {
                    false
                };
                document::message(&read.messages[i], expanded).text
            }));
        }
        let mut delta = 0.;
        if ui
            .ctx()
            .pointer_hover_pos()
            .is_some_and(|p| bounds.contains(p))
        {
            delta = -ui.input(|i| i.smooth_scroll_delta().y);
        }
        for key in keys {
            match key {
                Key::Home => {
                    self.top = 0;
                    self.offset = 0.;
                    self.end = false;
                    delta = 0.;
                }
                Key::End => {
                    self.end = true;
                    delta = 0.;
                }
                Key::J => delta += 36.,
                Key::K => delta -= 36.,
                Key::PageUp => delta -= h * 0.9,
                Key::PageDown => delta += h * 0.9,
                _ => {}
            }
        }
        let extent = self.anchor_rows(ui, read, h, delta);
        // Icons and buttons of a message half scrolled away stay inside too.
        let outside = ui.clip_rect();
        ui.set_clip_rect(bounds.intersect(outside));
        let painter = ui.painter().clone();
        let track = bounds.with_min_x(bounds.right() - space::LG);
        if let Some(thumb) = thumb_length(h, extent) {
            let travel = h - thumb;
            let bar = ui.allocate_rect(track, Sense::click_and_drag());
            bar.widget_info(|| {
                WidgetInfo::labeled(eframe::egui::Role::ScrollBar, true, "Conversation")
            });
            let fraction = self.fraction(n, extent - h);
            if bar.is_pointer_button_down_on()
                && let Some(p) = bar.interact_pointer_pos()
            {
                let y = p.y - track.top();
                let pressed = ui.input(|i| i.pointer.primary_pressed());
                let mut seek = !pressed && ui.input(|i| i.pointer.delta().y != 0.);
                if pressed {
                    let d = y - fraction * travel;
                    self.grab = if (0. ..=thumb).contains(&d) {
                        d
                    } else {
                        seek = true;
                        thumb / 2.
                    };
                }
                if seek {
                    let f = ((y - self.grab) / travel).clamp(0., 1.);
                    self.top = ((f * n as f32) as usize).min(n - 1);
                    self.offset = if n == 1 { f * (extent - h) } else { 0. };
                    self.end = f >= 1.;
                    self.anchor_rows(ui, read, h, 0.);
                }
            }

            let active = bar.hovered() || bar.is_pointer_button_down_on();
            let width = if active { space::MD } else { space::SM };
            let left = bounds.right() - space::MD / 2. - width;
            let top = bounds.top() + travel * self.fraction(n, extent - h);
            painter.rect_filled(
                Rect::from_min_size(pos2(left, top), vec2(width, thumb)),
                radius::SM,
                draw.theme
                    .var(if active { "--text-3" } else { "--line-strong" }),
            );
        }
        let (pressed, down, pos, shift) = ui.input(|i| {
            (
                i.pointer.primary_pressed(),
                i.pointer.primary_down(),
                i.pointer.interact_pos(),
                i.modifiers.shift,
            )
        });
        let earlier = prefix(read.before, self.top);
        let start = bounds.top() - self.offset;
        if earlier > 0.
            && start + earlier > bounds.top()
            && let Some(messages) = tsumugi_core::content::conversation_earlier(read)
        {
            let rect = Rect::from_center_size(
                pos2(bounds.center().x, start + earlier - 29.),
                vec2(204., 28.),
            );
            ui.scope_builder(eframe::egui::UiBuilder::new().max_rect(rect), |ui| {
                ui.centered_and_justified(|ui| {
                    self.earlier_button(ui, draw, tab, read.before, messages);
                });
            });
        }
        if pressed {
            self.requested_prefix = false;
            self.dragging = pos.is_some_and(|p| {
                bounds.contains(p) && p.y >= start + earlier && p.x < track.left()
            }) && ui.rect_contains_pointer(bounds);
            if self.dragging {
                self.copying = false;
                draw.out.push(Msg::WindowFocus(id));
                draw.out.push(Msg::Focus(Area::Console));
            }
        }
        let dir = match tab {
            Tab::Session(env, session) => draw.state.hosts.session(env, session),
            _ => None,
        }
        .map(|(place, _)| place.worktree.clone())
        .unwrap_or_default();
        let mut closest = f32::INFINITY;
        let mut hit = None;
        let mut toggle: Option<Toggle> = None;
        let mut y = start + earlier;
        for i in self.top..self.top + self.cache.len() {
            let Some(l) = self.cache.get_mut(&i) else {
                continue;
            };
            if l.height == 0. {
                continue;
            }
            let index = read.before + i;
            let m = &l.source;
            let origin = vec2(left, y);
            let row = Rect::from_min_size(pos2(left, y), vec2(width, l.height));
            let speaker = if let Some(h) = &l.header {
                h.title.as_str()
            } else if let Card::Incoming { sender, .. } = &l.card {
                sender.as_str()
            } else if matches!(l.card, Card::TurnError { .. }) {
                "Turn error"
            } else if matches!(l.card, Card::Plan { .. }) {
                "Plan"
            } else if let Card::Asked { title, .. } = &l.card {
                title
            } else if matches!(l.card, Card::Progress { .. }) {
                "Progress summary"
            } else if m.role == Role::User {
                "You"
            } else {
                "Assistant"
            };
            let entry = ui.interact(row, ui.make_persistent_id(("entry", index)), Sense::hover());
            crate::a11y::entry(&entry, speaker, &m.text);

            // Card chrome behind the runs
            match &l.card {
                Card::None => {}
                Card::User(height) => {
                    painter.vline(
                        left + 1.25,
                        y..=(y + *height),
                        (2.5, draw.theme.var("--line-strong")),
                    );
                }
                Card::Incoming {
                    icon,
                    sender,
                    role,
                    code,
                    summary,
                    open,
                    has_more,
                    showing_more,
                    box_height,
                } => {
                    let box_rect = Rect::from_min_size(row.min, vec2(width, *box_height));
                    painter.rect(
                        box_rect,
                        8,
                        draw.theme.var("--raised"),
                        (1., draw.theme.var("--line-strong")),
                        StrokeKind::Inside,
                    );
                    let hdr = Rect::from_min_size(box_rect.min, vec2(width, 30.));
                    let resp = ui.interact(
                        hdr,
                        ui.make_persistent_id(("incoming-fold", index)),
                        Sense::click(),
                    );
                    crate::a11y::button(&resp, &format!("{sender}: {summary}"));
                    if resp.clicked() {
                        toggle = Some(Toggle::Incoming(index));
                    }
                    let icon_ink =
                        theme::kind(*icon).map_or(draw.theme.quiet, |v| draw.theme.var(v));
                    draw.pictures.icon(
                        ui,
                        *icon,
                        Rect::from_min_size(hdr.min + vec2(10., 7.), vec2(16., 16.)),
                        icon_ink,
                    );
                    let mut x = 32.;
                    let heading = match role {
                        Some(role) => format!("{sender} · {role}"),
                        None => sender.clone(),
                    };
                    let head_g = theme::line(
                        &painter,
                        &heading,
                        theme::bold(13.),
                        ink,
                        (width - 140.).max(40.),
                    );
                    let head_w = head_g.size().x;
                    painter.galley(
                        pos2(hdr.left() + x, hdr.center().y - head_g.size().y * 0.5),
                        head_g,
                        ink,
                    );
                    x += head_w + 8.;
                    if let Some(code_text) = code {
                        let code_g = painter.layout_no_wrap(
                            code_text.clone(),
                            FontId::monospace(11.5),
                            draw.theme.accent,
                        );
                        let code_rect = Rect::from_min_size(
                            pos2(hdr.left() + x, hdr.center().y - 9.),
                            vec2(code_g.size().x + 8., 18.),
                        );
                        painter.rect_filled(code_rect, 4, draw.theme.var("--surface-faint"));
                        painter.galley(
                            pos2(
                                code_rect.left() + 4.,
                                hdr.center().y - code_g.size().y * 0.5,
                            ),
                            code_g,
                            draw.theme.accent,
                        );
                        if let Ok(parsed) = code_text.parse::<tsumugi_model::SessionCode>()
                            && (self.known.running.contains(&parsed)
                                || self.known.ended.contains(&parsed))
                        {
                            let cresp = ui.interact(
                                code_rect,
                                ui.make_persistent_id(("incoming-code", index)),
                                Sense::click(),
                            );
                            if cresp.hovered() {
                                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                            }
                            if cresp.clicked() {
                                toggle = None;
                                draw.out
                                    .push(Msg::EndedShow(tab.environment().clone(), parsed));
                            }
                        }
                        x += code_rect.width() + 8.;
                    }
                    let mut avail = width - x - 34.;
                    if m.incoming.as_ref().is_some_and(|s| s.compaction)
                        && let Some(ms) = m.at_ms
                    {
                        let stamp = tsumugi_model::time::ago(
                            tsumugi_model::time::now_ms().saturating_sub(ms),
                        );
                        let rect = painter.text(
                            pos2(hdr.right() - 32., hdr.center().y),
                            Align2::RIGHT_CENTER,
                            stamp,
                            FontId::proportional(12.),
                            draw.theme.quiet,
                        );
                        avail -= rect.width() + 8.;
                    }
                    let avail = avail.max(10.);
                    let sum_g = theme::line(
                        &painter,
                        summary,
                        FontId::proportional(12.5),
                        draw.theme.quiet,
                        avail,
                    );
                    painter.galley(
                        pos2(hdr.left() + x, hdr.center().y - sum_g.size().y * 0.5),
                        sum_g,
                        draw.theme.quiet,
                    );
                    let chev = if *open {
                        Icon::ChevronDown
                    } else {
                        Icon::ChevronRight
                    };
                    draw.pictures.icon(
                        ui,
                        chev,
                        Rect::from_center_size(
                            pos2(hdr.right() - 16., hdr.center().y),
                            Vec2::splat(14.),
                        ),
                        draw.theme.quiet,
                    );
                    if *open && *has_more {
                        let more_rect = Rect::from_min_size(
                            pos2(box_rect.left() + 12., box_rect.bottom() - 28.),
                            vec2(92., 22.),
                        );
                        let label = if *showing_more {
                            "Show less"
                        } else {
                            "Show more"
                        };
                        if ui
                            .put(
                                more_rect,
                                Button::new(
                                    RichText::new(label).size(12.).color(draw.theme.accent),
                                )
                                .frame(false),
                            )
                            .clicked()
                        {
                            toggle = Some(Toggle::IncomingMore(index));
                        }
                    }
                }
                Card::TurnError {
                    preview,
                    expanded,
                    box_height,
                } => {
                    let box_rect = Rect::from_min_size(row.min, vec2(width, *box_height));
                    let fail = draw.theme.var("--fail");
                    painter.rect(
                        box_rect,
                        8,
                        draw.theme.var("--fail-tint"),
                        (1., fail.gamma_multiply(0.5)),
                        StrokeKind::Inside,
                    );
                    let hdr = Rect::from_min_size(box_rect.min, vec2(width, 30.));
                    let resp = ui.interact(
                        hdr,
                        ui.make_persistent_id(("turn-error-fold", index)),
                        Sense::click(),
                    );
                    crate::a11y::button(&resp, &format!("Turn error: {preview}"));
                    if resp.clicked() {
                        toggle = Some(Toggle::Error(index));
                    }
                    draw.pictures.icon(
                        ui,
                        Icon::AlertTriangle,
                        Rect::from_min_size(hdr.min + vec2(10., 7.), vec2(16., 16.)),
                        fail,
                    );
                    let text = format!("Turn error: {preview}");
                    let g = theme::line(
                        &painter,
                        &text,
                        theme::bold(13.),
                        fail,
                        (width - 62.).max(20.),
                    );
                    painter.galley(
                        pos2(hdr.left() + 32., hdr.center().y - g.size().y * 0.5),
                        g,
                        fail,
                    );
                    let chev = if *expanded {
                        Icon::ChevronDown
                    } else {
                        Icon::ChevronRight
                    };
                    draw.pictures.icon(
                        ui,
                        chev,
                        Rect::from_center_size(
                            pos2(hdr.right() - 16., hdr.center().y),
                            Vec2::splat(14.),
                        ),
                        fail,
                    );
                }
                Card::Plan {
                    done,
                    total,
                    failed,
                    steps,
                    box_height,
                } => {
                    let box_rect = Rect::from_min_size(row.min, vec2(width, *box_height));
                    let stroke = if *failed {
                        draw.theme.var("--fail").gamma_multiply(0.6)
                    } else {
                        draw.theme.var("--line-strong")
                    };
                    painter.rect(
                        box_rect,
                        10,
                        Color32::TRANSPARENT,
                        (1., stroke),
                        StrokeKind::Inside,
                    );
                    let hdr = Rect::from_min_size(box_rect.min, vec2(width, 30.));
                    draw.pictures.icon(
                        ui,
                        Icon::ListTree,
                        Rect::from_min_size(hdr.min + vec2(10., 7.), vec2(16., 16.)),
                        draw.theme.quiet,
                    );
                    painter.text(
                        pos2(hdr.left() + 32., hdr.center().y),
                        Align2::LEFT_CENTER,
                        "Plan",
                        theme::bold(13.),
                        ink,
                    );
                    painter.text(
                        pos2(hdr.right() - 12., hdr.center().y),
                        Align2::RIGHT_CENTER,
                        format!("{done} of {total}"),
                        FontId::proportional(12.),
                        draw.theme.quiet,
                    );
                    for (step, run) in steps.iter().zip(&l.runs) {
                        let (ic, color) = match step {
                            Step::Done => (Icon::Check, draw.theme.var("--done")),
                            Step::Doing => (Icon::ArrowRight, draw.theme.accent),
                            Step::Pending => (Icon::Circle, draw.theme.quiet),
                        };
                        let at = Rect::from_center_size(
                            pos2(
                                row.left() + 20.,
                                y + run.pos.y + run.galley.size().y.min(20.) * 0.5,
                            ),
                            Vec2::splat(14.),
                        );
                        draw.pictures.icon(ui, ic, at, color);
                        if *step == Step::Done {
                            let at = pos2(row.left() + run.pos.x, y + run.pos.y);
                            let ink = draw.theme.var("--text-2");
                            for line in &run.galley.rows {
                                let line = line.rect().translate(at.to_vec2());
                                painter.line_segment(
                                    [line.left_center(), line.right_center()],
                                    (1., ink),
                                );
                            }
                        }
                    }
                }
                Card::Asked {
                    state,
                    title,
                    foot,
                    rows,
                    box_height,
                } => {
                    let box_rect = Rect::from_min_size(row.min, vec2(width, *box_height));
                    let waiting = matches!(state, AskedState::Waiting);
                    let border = if waiting {
                        (2., draw.theme.var("--wait"))
                    } else {
                        (1., draw.theme.var("--line-strong"))
                    };
                    painter.rect(
                        box_rect,
                        10,
                        Color32::TRANSPARENT,
                        border,
                        StrokeKind::Inside,
                    );
                    let hdr = Rect::from_min_size(box_rect.min, vec2(width, 30.));
                    let ic_color = draw.theme.var(if waiting { "--wait" } else { "--text-2" });
                    draw.pictures.icon(
                        ui,
                        Icon::MessageQuestion,
                        Rect::from_min_size(hdr.min + vec2(10., 7.), vec2(16., 16.)),
                        ic_color,
                    );
                    painter.text(
                        pos2(hdr.left() + 32., hdr.center().y),
                        Align2::LEFT_CENTER,
                        *title,
                        theme::bold(13.),
                        ic_color,
                    );
                    for (at, (asked, run)) in rows.iter().zip(&l.runs).enumerate() {
                        let top = y + run.pos.y;
                        let bottom = top + run.galley.size().y;
                        match *asked {
                            AskedRow::Header => {
                                let pill = Rect::from_min_max(
                                    pos2(row.left() + run.pos.x - 8., top - 1.),
                                    pos2(
                                        row.left() + run.pos.x + run.galley.size().x + 8.,
                                        bottom + 1.,
                                    ),
                                );
                                painter.rect_filled(pill, 10, draw.theme.var("--raised"));
                            }
                            AskedRow::Option(n, picked, more) => {
                                let end = l
                                    .runs
                                    .get(at + 1)
                                    .filter(|_| more)
                                    .map_or(bottom, |r| y + r.pos.y + r.galley.size().y);
                                let option = Rect::from_min_max(
                                    pos2(box_rect.left() + 14., top - PAD),
                                    pos2(box_rect.right() - 14., end + PAD),
                                );
                                let (fill, edge) = if picked {
                                    (draw.theme.var("--done-tint"), draw.theme.var("--done"))
                                } else {
                                    (Color32::TRANSPARENT, draw.theme.var("--line-strong"))
                                };
                                painter.rect(option, 8, fill, (1., edge), StrokeKind::Inside);
                                let number = Rect::from_min_size(
                                    option.min + vec2(8., PAD),
                                    Vec2::splat(20.),
                                );
                                painter.rect_filled(number, 6, draw.theme.var("--raised"));
                                painter.text(
                                    number.center(),
                                    Align2::CENTER_CENTER,
                                    n,
                                    FontId::monospace(12.),
                                    draw.theme.var("--text-2"),
                                );
                                if picked {
                                    let mark = Rect::from_min_size(
                                        pos2(option.right() - 24., option.top() + 8.),
                                        Vec2::splat(16.),
                                    );
                                    let ink = draw.theme.var("--done");
                                    draw.pictures.icon(ui, Icon::Check, mark, ink);
                                }
                            }
                            _ => {}
                        }
                    }
                    painter.text(
                        pos2(box_rect.left() + 14., box_rect.bottom() - 14.),
                        Align2::LEFT_CENTER,
                        foot,
                        FontId::proportional(12.),
                        draw.theme.quiet,
                    );
                }
                Card::Progress { box_height } => {
                    painter.line_segment(
                        [
                            pos2(row.left() + 3., row.top() + 2.),
                            pos2(row.left() + 3., row.top() + (*box_height - 4.).max(2.)),
                        ],
                        (2., draw.theme.var("--line-strong")),
                    );
                    painter.text(
                        pos2(row.left() + 14., row.top() + 8.),
                        Align2::LEFT_CENTER,
                        "Progress (summary)",
                        theme::bold(11.5),
                        draw.theme.quiet,
                    );
                }
            }

            // Clickable conversation pictures (open in Lightbox)
            if draw.state.reaches(tab.environment()) && !l.pictures.is_empty() {
                let x = match l.card {
                    Card::User(_) => rows::USER_INDENT,
                    _ if l.work => 24.,
                    _ => 0.,
                };
                let step = ((width - x) / l.pictures.len() as f32).min(146.);
                for (j, (key, pic)) in l.pictures.iter_mut().enumerate() {
                    let p = pos2(left + x + j as f32 * step, y + l.pictures_y);
                    if let Some(pic_rect) = pic.draw(
                        draw.state,
                        tab.environment(),
                        &painter,
                        key,
                        p,
                        (step - 6.).max(1.),
                        draw.theme.var("--divider"),
                    ) {
                        let resp = ui.interact(
                            pic_rect,
                            ui.make_persistent_id(("conversation-picture", index, j)),
                            Sense::click(),
                        );
                        crate::a11y::button(&resp, "Enlarge picture");
                        if resp.hovered() {
                            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                        }
                        if resp.on_hover_text("Enlarge picture").clicked() {
                            draw.out.push(Msg::LightboxOpen(Tab::Viewer(
                                tab.environment().clone(),
                                key.0.clone(),
                            )));
                        }
                    }
                }
            }

            // Work run header
            if let Some(h) = &l.header {
                let rect = Rect::from_min_size(row.min, vec2(width, height::LINE));
                let response =
                    ui.interact(rect, ui.make_persistent_id(("fold", index)), Sense::click());
                crate::a11y::button(&response, &h.title);
                if response.hovered() || response.has_focus() {
                    painter.rect_filled(rect.expand2(vec2(6., 0.)), 6, draw.theme.var("--raised"));
                }
                if response.hovered() {
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                }
                if response.clicked() {
                    toggle = Some(Toggle::Run(i));
                }
                let icon_ink = draw.theme.var(rows::work_ink(h.icon));
                draw.pictures.icon(
                    ui,
                    h.icon,
                    Rect::from_min_size(
                        rect.min + vec2(0., (height::LINE - space::XL) * 0.5),
                        vec2(16., 16.),
                    ),
                    icon_ink,
                );
                let mut x = 24.
                    + emoji.line(
                        &painter,
                        rect.left_center() + vec2(24., 0.),
                        h.title.strip_suffix(&h.target).unwrap_or(&h.title),
                        FontId::proportional(13.),
                        draw.theme.quiet,
                        (width - 140.).max(40.),
                    );
                if !h.target.is_empty() {
                    let ink = draw.theme.var("--text");
                    let room = (width - x - 116.).max(40.);
                    let target =
                        theme::line(&painter, &h.target, FontId::monospace(12.), ink, room);
                    let at = rect.left_center() + vec2(x + 4., -target.size().y * 0.5);
                    x += 4. + target.size().x;
                    painter.galley(at, target, ink);
                }
                if h.lines != (0, 0) {
                    use tsumugi_core::standing::Tone;
                    for (text, tone) in [
                        (format!("+{}", h.lines.0), Tone::Done),
                        (format!("−{}", h.lines.1), Tone::Error),
                    ] {
                        let at = rect.left_center() + vec2(x + 6., 0.);
                        let font = FontId::proportional(12.);
                        let c = draw.theme.tone(tone);
                        x += 6. + painter.text(at, Align2::LEFT_CENTER, text, font, c).width();
                    }
                }
                if h.failed > 0 {
                    let at = rect.left_center() + vec2(x + 8., 0.);
                    let text = format!("{} failed", h.failed);
                    painter.text(
                        at,
                        Align2::LEFT_CENTER,
                        text,
                        FontId::proportional(12.),
                        draw.theme.var("--fail"),
                    );
                }
                if h.expanded || response.hovered() || response.has_focus() {
                    draw.pictures.icon(
                        ui,
                        if h.expanded {
                            Icon::ChevronDown
                        } else {
                            Icon::ChevronRight
                        },
                        Rect::from_center_size(
                            rect.right_center() - vec2(8., 0.),
                            Vec2::splat(16.),
                        ),
                        draw.theme.quiet,
                    );
                }
            }

            // Individual tool / thought row inside an expanded multi-item work run
            if let Some(ih) = &l.item {
                let indent = if ih.indented { 22. } else { 0. };
                if ih.indented {
                    painter.line_segment(
                        [
                            pos2(row.left() + 7., y + ih.top),
                            pos2(row.left() + 7., row.bottom() - 2.),
                        ],
                        (1., draw.theme.var("--line-strong")),
                    );
                }
                let rect = Rect::from_min_size(
                    pos2(row.left() + indent, y + ih.top),
                    vec2(width - indent, height::LINE),
                );
                let resp = ui.interact(
                    rect,
                    ui.make_persistent_id(("fold-item", index)),
                    Sense::click(),
                );
                let label = if ih.target.is_empty() {
                    ih.verb.clone()
                } else {
                    format!("{} {}", ih.verb, ih.target)
                };
                crate::a11y::button(&resp, &label);
                if resp.hovered() || resp.has_focus() {
                    painter.rect_filled(rect.expand2(vec2(6., 0.)), 6, draw.theme.var("--raised"));
                }
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                }
                if resp.clicked() {
                    toggle = Some(Toggle::Item(index));
                }
                let icon_ink = if ih.failed {
                    draw.theme.var("--fail")
                } else {
                    draw.theme.var(rows::work_ink(ih.icon))
                };
                draw.pictures.icon(
                    ui,
                    ih.icon,
                    Rect::from_min_size(
                        rect.min + vec2(0., (height::LINE - space::XL) * 0.5),
                        vec2(16., 16.),
                    ),
                    icon_ink,
                );
                let mut x = 24.;
                let verb_g =
                    painter.layout_no_wrap(ih.verb.clone(), FontId::proportional(13.), icon_ink);
                let verb_w = verb_g.size().x;
                painter.galley(
                    pos2(rect.left() + x, rect.center().y - verb_g.size().y * 0.5),
                    verb_g,
                    draw.theme.quiet,
                );
                x += verb_w + 8.;
                if !ih.target.is_empty() {
                    let avail = (rect.width() - x - 80.).max(20.);
                    let tgt_g = theme::line(
                        &painter,
                        &ih.target,
                        FontId::monospace(12.),
                        draw.theme.var("--text"),
                        avail,
                    );
                    let tgt_w = tgt_g.size().x;
                    painter.galley(
                        pos2(rect.left() + x, rect.center().y - tgt_g.size().y * 0.5),
                        tgt_g,
                        draw.theme.var("--text"),
                    );
                    x += tgt_w + 6.;
                }
                if ih.lines != (0, 0) {
                    use tsumugi_core::standing::Tone;
                    for (text, tone) in [
                        (format!("+{}", ih.lines.0), Tone::Done),
                        (format!("−{}", ih.lines.1), Tone::Error),
                    ] {
                        let at = rect.left_center() + vec2(x + 4., 0.);
                        x += 4.
                            + painter
                                .text(
                                    at,
                                    Align2::LEFT_CENTER,
                                    text,
                                    FontId::monospace(12.),
                                    draw.theme.tone(tone),
                                )
                                .width();
                    }
                }
                if ih.expanded || resp.hovered() || resp.has_focus() {
                    draw.pictures.icon(
                        ui,
                        if ih.expanded {
                            Icon::ChevronDown
                        } else {
                            Icon::ChevronRight
                        },
                        Rect::from_center_size(
                            rect.right_center() - vec2(8., 0.),
                            Vec2::splat(16.),
                        ),
                        draw.theme.quiet,
                    );
                }
            }

            if let Some(took) = &l.duration {
                draw.pictures.icon(
                    ui,
                    Icon::Clock,
                    Rect::from_center_size(pos2(left + 7., row.bottom() - 24.), Vec2::splat(14.)),
                    draw.theme.quiet,
                );
                painter.text(
                    pos2(left + 22., row.bottom() - 24.),
                    Align2::LEFT_CENTER,
                    took,
                    FontId::proportional(12.),
                    draw.theme.quiet,
                );
            }
            let header_rect = Rect::from_min_size(pos2(left, y + l.footer + 4.), vec2(100., 24.));
            let show_footer = !l.work
                && !matches!(
                    l.card,
                    Card::Incoming { .. }
                        | Card::Plan { .. }
                        | Card::Asked { .. }
                        | Card::Progress { .. }
                );
            if show_footer && ui.rect_contains_pointer(row) {
                let x = if matches!(l.card, Card::User(_)) {
                    left + rows::USER_INDENT
                } else {
                    left
                };
                if let Some(ms) = m.at_ms {
                    let time =
                        tsumugi_model::time::ago(tsumugi_model::time::now_ms().saturating_sub(ms));
                    painter.text(
                        pos2(x, header_rect.center().y),
                        Align2::LEFT_CENTER,
                        time,
                        FontId::proportional(12.),
                        draw.theme.quiet,
                    );
                }
                let copy = Rect::from_min_size(pos2(x + 94., header_rect.top()), vec2(58., 24.));
                if ui
                    .put(
                        copy,
                        Button::new(RichText::new("Copy").size(12.).color(draw.theme.quiet))
                            .frame(false)
                            .corner_radius(6),
                    )
                    .clicked()
                {
                    ui.copy_text(m.text.clone())
                }
            }
            if show_footer {
                for (j, code) in l.codes.iter().take(5).enumerate() {
                    let rect = header_rect
                        .translate(vec2(164. + j as f32 * 64., 0.))
                        .with_max_x(header_rect.right() + 124. + j as f32 * 64.);
                    if ui.put(rect, Link::new(code.as_str())).clicked() {
                        draw.out
                            .push(Msg::EndedShow(tab.environment().clone(), code.clone()))
                    }
                }
            }
            let right_edge = match l.card {
                Card::User(_) | Card::None => left + width,
                _ => left + width - 12.,
            };
            for (run_index, r) in l.runs.iter().enumerate() {
                let origin = (((r.pos + origin).to_vec2() * scale).round() / scale).to_pos2();
                if let Some(BlockGraphic::Ready {
                    picture,
                    size,
                    source,
                }) = &r.graphic
                {
                    let block_w = (right_edge - origin.x).max(size.x);
                    let block = Rect::from_min_size(origin, vec2(block_w, size.y + 16.));
                    let (sel_lo, sel_hi) = (self.anchor.min(self.head), self.anchor.max(self.head));
                    let start_pt = (index, r.bytes[0]);
                    let end_pt = (index, *r.bytes.last().unwrap_or(&r.bytes[0]));
                    if sel_lo != sel_hi && sel_lo < end_pt && sel_hi > start_pt {
                        painter.rect_filled(block, radius::MD, ui.visuals().selection.bg_fill);
                    }
                    let img_min =
                        pos2(origin.x + ((block_w - size.x) * 0.5).max(0.), origin.y + 8.);
                    let snapped = ((img_min.to_vec2() * scale).round() / scale).to_pos2();
                    let img_rect = Rect::from_min_size(snapped, *size);
                    painter.image(
                        picture.texture.id(),
                        img_rect,
                        Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                        Color32::WHITE,
                    );
                    if ui.rect_contains_pointer(block) {
                        let button =
                            Rect::from_min_size(block.right_top() - vec2(58., 0.), vec2(56., 24.));
                        if ui
                            .put(
                                button,
                                Button::new(
                                    RichText::new("Copy").size(12.).color(draw.theme.quiet),
                                )
                                .frame(false)
                                .corner_radius(6),
                            )
                            .clicked()
                        {
                            ui.copy_text(source.clone())
                        }
                    }
                    if self.dragging
                        && let Some(p) = pos
                    {
                        let d = block.clamp(p) - p;
                        let distance = d.y.abs() * 10000. + d.x.abs();
                        if distance < closest {
                            closest = distance;
                            let byte = if p.x < block.center().x {
                                r.bytes[0]
                            } else {
                                *r.bytes.last().unwrap_or(&r.bytes[0])
                            };
                            hit = Some((index, byte));
                        }
                    }
                    continue;
                }
                let rect = Rect::from_min_size(origin, r.galley.size());
                match r.decoration {
                    Decoration::Divider(offset) => {
                        painter.hline(
                            origin.x..=right_edge,
                            origin.y + offset,
                            (1., draw.theme.var("--divider")),
                        );
                        if offset == 0. {
                            continue;
                        }
                    }
                    Decoration::Quote(alert, first, height) => {
                        let min =
                            origin - vec2(md::QUOTE_X, if first { md::ALERT_TOP } else { 0. });
                        let max = pos2(
                            right_edge,
                            origin.y
                                + height
                                + if alert.is_some() {
                                    md::ALERT_BOTTOM
                                } else {
                                    0.
                                },
                        );
                        let ground = ui.painter().add(Shape::Noop);
                        md::quote(ui, Rect::from_min_max(min, max), alert, first, ground, draw);
                    }
                    Decoration::Task(done) => {
                        md::checkbox(ui, pos2(rect.right() - 7., rect.center().y), done, draw);
                        continue;
                    }
                    Decoration::Table(row, last, height) => {
                        let rect = Rect::from_min_max(
                            origin - vec2(12., 7.),
                            pos2(right_edge, origin.y + height + 7.),
                        );
                        let ground = painter.add(Shape::Noop);
                        md::table_row(&painter, ground, rect, row, last, draw.theme);
                        let line = (1., draw.theme.var("--divider"));
                        painter.vline(rect.left(), rect.y_range(), line);
                        painter.vline(rect.right(), rect.y_range(), line);
                        if row == 0 {
                            painter.hline(rect.x_range(), rect.top(), line);
                        }
                        if last {
                            painter.hline(rect.x_range(), rect.bottom(), line);
                        }
                    }
                    Decoration::None => {}
                }
                if r.diff != DiffBand::None {
                    let band = Rect::from_min_max(
                        pos2(left + r.indented - 4., rect.top() - 1.),
                        pos2(right_edge, rect.bottom() + 1.),
                    );
                    match r.diff {
                        DiffBand::Added => {
                            painter.rect_filled(band, 2, draw.theme.var("--done-tint"));
                        }
                        DiffBand::Removed => {
                            painter.rect_filled(band, 2, draw.theme.var("--fail-tint"));
                        }
                        DiffBand::Same => {
                            painter.rect_filled(band, 0, draw.theme.var("--surface-faint"));
                        }
                        DiffBand::Gap | DiffBand::None => {}
                    }
                } else if let Some((code, syntax)) = &r.code {
                    let mut block = rect.expand2(vec2(md::CODE_X, md::CODE_Y));
                    block.min.y -= md::HEADER;
                    block.max.x = right_edge;
                    if matches!(r.graphic, Some(BlockGraphic::Failed { .. })) {
                        block.max.y += 20.;
                    }
                    md::code_frame(
                        ui,
                        ui.scope_id().with(("copy", index, run_index)),
                        block,
                        code,
                        syntax,
                        &r.galley,
                        draw.theme,
                    );
                    if let Some(BlockGraphic::Failed { note, label }) = &r.graphic {
                        let note_text = format!("{label} not rendered: {note}");
                        let note_galley = theme::line(
                            &painter,
                            &note_text,
                            FontId::monospace(12.),
                            draw.theme.quiet,
                            (block.width() - 12.).max(1.),
                        );
                        painter.galley(
                            pos2(block.left() + 6., block.bottom() - 17.),
                            note_galley,
                            draw.theme.quiet,
                        );
                    }
                }
                for chip in &r.chips {
                    md::chip(&painter, chip.translate(origin.to_vec2()), draw.theme);
                }
                if !r.links.is_empty()
                    && let Some(p) = ui.pointer_hover_pos().filter(|p| rect.contains(*p))
                {
                    let cursor = r.galley.cursor_from_pos(p - origin).index.0;
                    if let Some((range, url)) = r
                        .links
                        .iter()
                        .find(|(range, _)| r.bytes.get(cursor).is_some_and(|b| range.contains(b)))
                    {
                        let a = r.bytes.partition_point(|b| *b < range.start);
                        let b = r
                            .bytes
                            .partition_point(|b| *b < range.end)
                            .min(r.bytes.len() - 1);
                        for k in a..b {
                            let start = r.galley.pos_from_cursor(CCursor::new(k)).left_bottom();
                            let end = r.galley.pos_from_cursor(CCursor::new(k + 1)).left_bottom();
                            if start.y == end.y {
                                painter.line_segment(
                                    [origin + start.to_vec2(), origin + end.to_vec2()],
                                    (1., self.inline.link),
                                );
                            }
                        }
                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                        // A click is one that did not move; egui no longer knows
                        // where it was pressed.
                        if ui.rect_contains_pointer(rect)
                            && ui.input(|i| i.pointer.primary_clicked())
                        {
                            match document::target(url, &dir) {
                                Some(document::Target::Web(url)) => {
                                    let modifier =
                                        ui.input(|i| i.modifiers.command || i.modifiers.shift);
                                    draw.out.push(Msg::OpenLink {
                                        environment: tab.environment().clone(),
                                        url,
                                        modifier,
                                    });
                                }
                                Some(document::Target::File(path)) => draw
                                    .out
                                    .push(Msg::OpenFile(tab.environment().clone(), path)),
                                Some(document::Target::Issue(number)) => {
                                    let env = tab.environment();
                                    let id = draw.state.hosts.work(env).and_then(|work| {
                                        let mut issues = work.tree.local_issues.iter();
                                        issues.find(|i| i.number == number).map(|i| i.id.clone())
                                    });
                                    if let Some(id) = id {
                                        draw.out.push(Msg::LocalIssueShow(env.clone(), id));
                                    }
                                }
                                None => {}
                            }
                        }
                    }
                }
                if self.dragging
                    && let Some(p) = pos
                {
                    let d = rect.clamp(p) - p;
                    let distance = d.y.abs() * 10000. + d.x.abs();
                    if distance < closest {
                        closest = distance;
                        let cursor = r.galley.cursor_from_pos(p - origin).index.0;
                        hit = Some((index, r.bytes[cursor.min(r.bytes.len() - 1)]));
                    }
                }
                let mut galley = r.galley.clone();
                let cursor = |p: Point| {
                    CCursor::new(
                        r.bytes
                            .partition_point(|b| (index, *b) < p)
                            .min(r.bytes.len() - 1),
                    )
                };
                let a = cursor(self.anchor);
                let b = cursor(self.head);
                if a != b {
                    paint_text_selection(&mut galley, ui.visuals(), &CCursorRange::two(a, b), None);
                }
                let mut pics = r.pictures.iter();
                for row in &galley.rows {
                    for g in &row.row.glyphs {
                        if g.chr == '\u{3000}'
                            && let Some(Some(c)) = pics.next()
                        {
                            emoji.alone(
                                &painter,
                                origin
                                    + row.pos.to_vec2()
                                    + vec2(g.pos.x + g.advance_width / 2., row.row.height() / 2.),
                                &c.to_string(),
                                16.,
                            );
                        }
                    }
                }
                let run_ink = match r.diff {
                    DiffBand::Added => draw.theme.var("--done"),
                    DiffBand::Removed => draw.theme.var("--fail"),
                    DiffBand::Gap => draw.theme.quiet,
                    DiffBand::Same | DiffBand::None => {
                        if let Some(level) = r.heading {
                            draw.theme.var(md::heading(level).color)
                        } else if matches!(r.decoration, Decoration::Quote(None, ..)) {
                            draw.theme.var("--text-2")
                        } else if r.error_label {
                            draw.theme.var("--fail")
                        } else if r.muted {
                            draw.theme.var("--text-2")
                        } else {
                            ink
                        }
                    }
                };
                painter.galley(origin, galley.clone(), run_ink);
                for formula in &r.formulas {
                    let g0 = galley.pos_from_cursor(CCursor::new(formula.glyph));
                    let center = origin + vec2(g0.left() + formula.size.x * 0.5, g0.center().y);
                    let min = ((center - formula.size * 0.5).to_vec2() * scale).round() / scale;
                    let img_rect = Rect::from_min_size(min.to_pos2(), formula.size);
                    painter.image(
                        formula.picture.texture.id(),
                        img_rect,
                        Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                        Color32::WHITE,
                    );
                }
                for fail in &r.failures {
                    let a = r.bytes.partition_point(|b| *b < fail.bytes.start);
                    let b = r
                        .bytes
                        .partition_point(|b| *b < fail.bytes.end)
                        .min(r.bytes.len().saturating_sub(1));
                    let mut area: Option<Rect> = None;
                    for k in a..b {
                        let start = galley.pos_from_cursor(CCursor::new(k));
                        let end = galley.pos_from_cursor(CCursor::new(k + 1));
                        let right = if end.top() == start.top() {
                            end.left()
                        } else {
                            start.left() + 8.
                        };
                        let seg = Rect::from_min_max(
                            origin + pos2(start.left(), start.top()).to_vec2(),
                            origin + pos2(right, start.bottom()).to_vec2(),
                        );
                        painter.line_segment(
                            [seg.left_bottom(), seg.right_bottom()],
                            (1., draw.theme.quiet),
                        );
                        area = Some(area.map_or(seg, |acc| acc.union(seg)));
                    }
                    if let Some(area) = area {
                        let id = ui.make_persistent_id(("math-fail", index, fail.bytes.start));
                        ui.interact(area, id, Sense::hover())
                            .on_hover_text(format!("Formula not rendered: {}", fail.note));
                    }
                }
            }
            y += l.height;
        }
        ui.set_clip_rect(outside);
        if let Some(which) = toggle {
            match which {
                Toggle::Run(i) => {
                    let abs = read.before + i;
                    if !self.expanded.insert(abs) {
                        self.expanded.remove(&abs);
                    }
                }
                Toggle::Item(abs) => {
                    if !self.expanded_items.insert(abs) {
                        self.expanded_items.remove(&abs);
                    }
                }
                Toggle::Incoming(abs) => {
                    if !self.toggled_incoming.insert(abs) {
                        self.toggled_incoming.remove(&abs);
                    }
                }
                Toggle::IncomingMore(abs) => {
                    if !self.expanded_more.insert(abs) {
                        self.expanded_more.remove(&abs);
                    }
                }
                Toggle::Error(abs) => {
                    if !self.expanded.insert(abs) {
                        self.expanded.remove(&abs);
                    }
                }
            }
            self.drain_cache();
            ui.ctx().request_repaint();
        }
        if let Some(point) = hit {
            if pressed && !shift {
                self.anchor = point;
            }
            if self.head != point {
                self.head = point;
                ui.ctx().request_repaint();
            }
            if down && let Some(p) = pos {
                if p.y < bounds.top() + 12. && (self.top > 0 || self.offset > 0.) {
                    self.offset -= 20.;
                    self.end = false;
                    ui.ctx().request_repaint();
                }
                if p.y > bounds.bottom() - 12. && !self.end {
                    self.offset += 20.;
                    ui.ctx().request_repaint();
                }
            }
        }
        if self.dragging
            && !self.requested_prefix
            && self.top == 0
            && self.offset <= 0.
            && read.before > 0
            && let Some(p) = pos
            && p.y <= bounds.top() + 12.
        {
            self.requested_prefix = true;
            self.loading_earlier = Some(read.before);
            draw.out.push(Msg::ConversationEarlier {
                tab: tab.clone(),
                messages: read.before.saturating_add(n),
            });
        }
        self.dragging &= down;
    }

    fn earlier_button(
        &mut self,
        ui: &mut Ui,
        draw: &mut Draw<'_>,
        tab: &Tab,
        before: usize,
        messages: usize,
    ) {
        let loading = self.loading_earlier == Some(before);
        let label = if loading {
            "Loading earlier messages…"
        } else {
            "Show earlier messages"
        };
        let button = Button::new(
            RichText::new(label)
                .size(13.)
                .color(draw.theme.var("--text-2")),
        )
        .frame(false)
        .corner_radius(6);
        let resp = ui.add_enabled(!loading, button);
        crate::a11y::button(&resp, label);
        if resp.clicked() {
            self.loading_earlier = Some(before);
            draw.out.push(Msg::ConversationEarlier {
                tab: tab.clone(),
                messages,
            });
        }
    }

    fn anchor_rows(&mut self, ui: &Ui, read: &TranscriptRead, h: f32, delta: f32) -> f32 {
        let n = read.messages.len();
        let padding = |i| prefix(read.before, i) + if i + 1 == n { 48. } else { 0. };
        if self.end && delta >= 0. {
            self.top = n - 1;
            self.offset = self.layout(ui, read, n - 1).height + padding(n - 1) - h;
        } else {
            self.offset += delta.clamp(-h * 2., h * 2.);
        }
        // Anchor the first visible item. Only a short tail needs backfilling.
        loop {
            while self.offset < 0. && self.top > 0 {
                self.top -= 1;
                let height = self.layout(ui, read, self.top).height + padding(self.top);
                self.offset += height;
            }
            self.offset = self.offset.max(0.);
            let mut y = -self.offset;
            let mut i = self.top;
            while i < n && y < h {
                let height = self.layout(ui, read, i).height + padding(i);
                y += height;
                i += 1;
                if y <= 0. && i < n {
                    self.top = i;
                    self.offset = -y;
                }
            }
            self.end = i == n && y <= h + 0.01;
            if self.end && y < h - 0.01 && (self.top > 0 || self.offset > 0.) {
                self.offset -= h - y;
                continue;
            }
            self.cache.retain(|k, _| (self.top..i).contains(k));
            if n == 1 || (self.top == 0 && i == n && y + self.offset <= h + 0.5) {
                return y + self.offset;
            }
            // A virtual transcript only measures visible rows. A few large
            // messages can overflow even when the count estimate fits.
            return (n as f32 * 150.).max(h * 1.5);
        }
    }

    fn fraction(&self, n: usize, overflow: f32) -> f32 {
        if self.end {
            1.
        } else if n == 1 {
            (self.offset / overflow).clamp(0., 1.)
        } else {
            self.top as f32 / n as f32
        }
    }
}

fn thumb_length(height: f32, content: f32) -> Option<f32> {
    let length = (height * height / content).max(space::XXL);
    (length < height - 0.5).then_some(length)
}

#[cfg(test)]
mod chip_tests {
    use super::*;
    use eframe::egui::{Color32, Context, FontId, RawInput};

    #[test]
    fn thumb_disappears_when_the_transcript_fits_and_has_a_minimum_length() {
        assert_eq!(thumb_length(400., 350.), None);
        assert_eq!(thumb_length(400., 400.25), None);
        assert_eq!(thumb_length(400., 800.), Some(200.));
        assert_eq!(thumb_length(400., 100_000.), Some(24.));
    }

    #[test]
    fn markdown_spacing_reserves_code_padding_and_copy_control() {
        assert_eq!(markdown_spacing(Style::Code, false, 1), (36., 22.));
        assert_eq!(
            markdown_spacing(Style::Heading, false, 1),
            (BODY * 1.4, 16.)
        );
        assert_eq!(markdown_spacing(Style::Code, true, 1), (36., 22.));
    }

    #[test]
    fn a_chip_that_wraps_to_the_next_row_leaves_nothing_at_the_end_of_the_first() {
        let ctx = Context::default();
        let mut out = ctx.run_ui(RawInput::default(), |ui| {
            let text = "some words before crates/core/src/actions.rs";
            let font = FontId::proportional(14.);
            let code = 18..text.len();
            let bytes: Vec<usize> = (0..=text.len()).collect();
            let laid = |room| {
                ui.painter()
                    .layout(text.into(), font.clone(), Color32::WHITE, room)
            };
            let whole = laid(f32::INFINITY);
            let before = whole.pos_from_cursor(CCursor::new(18)).left();
            assert_eq!(chips(&whole, &bytes, &code).len(), 1);
            let wrapped = laid(before + 20.);
            assert!(wrapped.rows.len() > 1);
            for chip in chips(&wrapped, &bytes, &code) {
                assert!(
                    chip.top() > 1.,
                    "a chip was left on the first row: {chip:?}"
                );
                assert!(
                    chip.left() < 1.,
                    "a row's chip starts past its edge: {chip:?}"
                );
            }
        });
        out.textures_delta.clear();
    }
}
