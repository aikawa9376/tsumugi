//! Capturing the screen for a project's resources or for what is written.
//! The window selects a part on the desktop itself where the system lets it,
//! and otherwise takes the screens whole, a part of one then chosen on a
//! still of it; either waits the delay asked for. A clip is recorded of a
//! part for a while and kept as one sheet of its frames.

use std::time::Duration;

use crate::actions::Action;
use crate::content::Tab;
use crate::cursor;
use crate::effect::Effect;
use crate::state::ViewState;
use crate::tree::Place;

/// A drag shorter than this, in pixels of the screen, is a click: it marks
/// no part.
pub const LEAST_DRAG: u32 = 2;

/// The longest a clip records.
pub const MOST_RECORDING: Duration = Duration::from_secs(15);

/// A part of the desktop, in its logical coordinates over every screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CaptureRegion {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// A capture under way, and what the part chosen is kept for.
#[derive(Debug, Clone, PartialEq)]
pub struct Capture {
    /// Tells what the window says of this capture from a late word of one
    /// that was cancelled.
    pub id: u64,
    /// The tab shown when it was asked for, which the prompt attached to is
    /// of however long the capture takes.
    pub tab: Option<Tab>,
    pub keeping: Keeping,
    /// Whether the part chosen is recorded rather than captured once.
    pub clip: bool,
    pub stage: Stage,
}

/// What the part of the screen chosen is kept for.
#[derive(Debug, Clone, PartialEq)]
pub enum Keeping {
    /// Among the resources of the project of the worktree at this place.
    Resource(Place),
    /// Attached to what is written there.
    Attachment(crate::attach::Input),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Stage {
    /// The part or the screens are being selected or taken.
    Taking,
    /// The delay is going by, before `region` is captured, or the screens
    /// where none was selected.
    Counting {
        length: Duration,
        region: Option<CaptureRegion>,
    },
    /// A clip is recording, for at most `length`.
    Recording { length: Duration },
    /// The sheet of a recording is being built.
    Composing,
    /// A still of each screen taken, by its size in pixels, the one `shown`
    /// chosen from, and the part of it marked: left, top, width and height.
    Choosing {
        screens: Vec<[u32; 2]>,
        shown: usize,
        part: Option<[u32; 4]>,
    },
}

impl Capture {
    /// Whether the stills are shown, holding the keys.
    pub fn choosing(&self) -> bool {
        matches!(self.stage, Stage::Choosing { .. })
    }
}

/// Take the screens after `delay`, for the project of the worktree the
/// details panel shows.
pub(crate) fn start(state: &mut ViewState, delay: Duration) -> Vec<Effect> {
    match shown_resource(state) {
        Ok(keeping) => start_for(state, delay, keeping),
        Err(effects) => effects,
    }
}

/// Record a clip for the project of the worktree the details panel shows, or
/// stop the one recording.
pub(crate) fn record(state: &mut ViewState) -> Vec<Effect> {
    if recording(state) {
        return stop(state);
    }
    match shown_resource(state) {
        Ok(keeping) => record_for(state, keeping),
        Err(effects) => effects,
    }
}

fn shown_resource(state: &ViewState) -> Result<Keeping, Vec<Effect>> {
    let shown = &state.details.shown;
    let Some(worktree) = shown.resource_dir() else {
        return Err(vec![Effect::Notice(
            "Show a worktree to keep a capture in its project".into(),
        )]);
    };
    let place = Place::at(&shown.environment, worktree);
    Ok(Keeping::Resource(place))
}

/// Take the screens after `delay`, the part chosen kept as `keeping` says.
pub(crate) fn start_for(state: &mut ViewState, delay: Duration, keeping: Keeping) -> Vec<Effect> {
    begin(state, keeping, false, |id| Effect::CaptureScreen {
        id,
        delay,
    })
}

/// Record a clip, its sheet kept as `keeping` says.
pub(crate) fn record_for(state: &mut ViewState, keeping: Keeping) -> Vec<Effect> {
    begin(state, keeping, true, |id| Effect::RecordScreen { id })
}

fn begin(
    state: &mut ViewState,
    keeping: Keeping,
    clip: bool,
    ask: impl FnOnce(u64) -> Effect,
) -> Vec<Effect> {
    if state.overlays.capture.is_some() {
        return vec![Effect::Notice(
            "A capture of the screen is being taken already".into(),
        )];
    }
    state.overlays.menu = None;
    state.overlays.captures += 1;
    let id = state.overlays.captures;
    state.overlays.capture = Some(Capture {
        id,
        tab: state.content.active().cloned(),
        keeping,
        clip,
        stage: Stage::Taking,
    });
    vec![ask(id)]
}

pub(crate) fn recording(state: &ViewState) -> bool {
    matches!(
        state.overlays.capture,
        Some(Capture {
            stage: Stage::Recording { .. },
            ..
        })
    )
}

/// End the recording under way, keeping what it holds.
pub(crate) fn stop(state: &mut ViewState) -> Vec<Effect> {
    match state.overlays.capture.as_mut() {
        Some(capture) if matches!(capture.stage, Stage::Recording { .. }) => {
            capture.stage = Stage::Composing;
            vec![Effect::StopRecording { id: capture.id }]
        }
        _ => Vec::new(),
    }
}

/// The part of capture `id` is recording, for at most `length`.
pub(crate) fn began(state: &mut ViewState, id: u64, length: Duration) -> Vec<Effect> {
    if let Some(capture) = pending(state, id) {
        capture.stage = Stage::Recording { length };
    }
    Vec::new()
}

/// The recording of capture `id` is over and its sheet is being built.
pub(crate) fn composing(state: &mut ViewState, id: u64) -> Vec<Effect> {
    if let Some(capture) = pending(state, id) {
        capture.stage = Stage::Composing;
    }
    Vec::new()
}

/// The sheet of capture `id` is built and is kept.
pub(crate) fn composed(state: &mut ViewState, id: u64) -> Vec<Effect> {
    if pending(state, id).is_none() {
        return Vec::new();
    }
    let Some(capture) = state.overlays.capture.take() else {
        return Vec::new();
    };
    vec![Effect::KeepClip {
        keeping: capture.keeping,
        tab: capture.tab,
    }]
}

/// The window is counting down to capture `id`.
pub(crate) fn counting(
    state: &mut ViewState,
    id: u64,
    length: Duration,
    region: Option<CaptureRegion>,
) -> Vec<Effect> {
    if let Some(capture) = pending(state, id) {
        capture.stage = Stage::Counting { length, region };
    }
    Vec::new()
}

/// The countdown of capture `id` is over and it is being taken.
pub(crate) fn counted(state: &mut ViewState, id: u64) -> Vec<Effect> {
    if let Some(capture) = pending(state, id) {
        capture.stage = Stage::Taking;
    }
    Vec::new()
}

/// Capture `id` took the part selected on the desktop, of this size in pixels,
/// which is kept whole.
pub(crate) fn shot(state: &mut ViewState, id: u64, size: [u32; 2]) -> Vec<Effect> {
    if pending(state, id).is_none() {
        // The still is of a capture given up; whatever took its place keeps
        // its own.
        return Vec::new();
    }
    let Some(capture) = state.overlays.capture.take() else {
        return Vec::new();
    };
    let [width, height] = size;
    vec![Effect::KeepCapture {
        keeping: capture.keeping,
        tab: capture.tab,
        screen: 0,
        part: [0, 0, width, height],
    }]
}

/// Capture `id`, unless it is gone or its stills are shown.
fn pending(state: &mut ViewState, id: u64) -> Option<&mut Capture> {
    state
        .overlays
        .capture
        .as_mut()
        .filter(|capture| capture.id == id && !capture.choosing())
}

/// The screens asked for were taken, each of this size.
pub(crate) fn taken(state: &mut ViewState, screens: Vec<[u32; 2]>) -> Vec<Effect> {
    match state.overlays.capture.as_mut() {
        Some(capture) if !capture.choosing() && !screens.is_empty() => {
            capture.stage = Stage::Choosing {
                screens,
                shown: 0,
                part: None,
            };
            Vec::new()
        }
        Some(capture) if !capture.choosing() => {
            state.overlays.capture = None;
            vec![
                Effect::DropCapture,
                Effect::Notice("No screen was captured".into()),
            ]
        }
        _ => vec![Effect::DropCapture],
    }
}

/// The screens could not be taken, for the reason `text` gives.
pub(crate) fn failed(state: &mut ViewState, text: String) -> Vec<Effect> {
    state.overlays.capture = None;
    vec![Effect::Notice(text)]
}

/// A drag over the still shown from `from` to `to`, in pixels of its screen;
/// `done` once it is let go, which keeps the part it marks.
pub(crate) fn drag(state: &mut ViewState, from: [f64; 2], to: [f64; 2], done: bool) -> Vec<Effect> {
    let Some(Capture {
        stage: Stage::Choosing {
            screens,
            shown,
            part,
        },
        ..
    }) = state.overlays.capture.as_mut()
    else {
        return Vec::new();
    };
    *part = marked(screens[*shown], from, to);
    if done && part.is_some() {
        keep(state)
    } else {
        Vec::new()
    }
}

/// The part between the corners `from` and `to`, inside a screen of `size`,
/// none for a click.
fn marked(size: [u32; 2], from: [f64; 2], to: [f64; 2]) -> Option<[u32; 4]> {
    let clamp = |v: f64, most: u32| v.round().clamp(0.0, f64::from(most)) as u32;
    let (x0, x1) = (clamp(from[0], size[0]), clamp(to[0], size[0]));
    let (y0, y1) = (clamp(from[1], size[1]), clamp(to[1], size[1]));
    let (left, top) = (x0.min(x1), y0.min(y1));
    let (width, height) = (x0.abs_diff(x1), y0.abs_diff(y1));
    (width >= LEAST_DRAG && height >= LEAST_DRAG).then_some([left, top, width, height])
}

/// A key's action while the stills are shown.
pub(crate) fn act(state: &mut ViewState, action: Option<Action>) -> Vec<Effect> {
    match action {
        Some(Action::OverlayChoose) => keep(state),
        Some(Action::OverlayClose) => {
            state.overlays.capture = None;
            vec![Effect::DropCapture]
        }
        Some(Action::OverlayDown) => next(state, 1),
        Some(Action::OverlayUp) => next(state, -1),
        _ => Vec::new(),
    }
}

fn next(state: &mut ViewState, delta: isize) -> Vec<Effect> {
    if let Some(Capture {
        stage: Stage::Choosing {
            screens,
            shown,
            part,
        },
        ..
    }) = state.overlays.capture.as_mut()
    {
        *shown = cursor::wrap(*shown, delta, screens.len());
        *part = None;
    }
    Vec::new()
}

/// Keep the part marked of the screen shown, or the whole of it; for a clip,
/// record that part.
fn keep(state: &mut ViewState) -> Vec<Effect> {
    if let Some(capture) = state.overlays.capture.as_mut()
        && capture.clip
        && let Stage::Choosing {
            screens,
            shown,
            part,
        } = &capture.stage
    {
        let screen = *shown;
        let [width, height] = screens[screen];
        let part = part.unwrap_or([0, 0, width, height]);
        capture.stage = Stage::Taking;
        return vec![Effect::RecordRegion {
            id: capture.id,
            screen,
            part,
        }];
    }
    let Some(Capture {
        keeping,
        tab,
        stage: Stage::Choosing {
            screens,
            shown,
            part,
        },
        ..
    }) = state.overlays.capture.take()
    else {
        return Vec::new();
    };
    let [width, height] = screens[shown];
    vec![Effect::KeepCapture {
        keeping,
        tab,
        screen: shown,
        part: part.unwrap_or([0, 0, width, height]),
    }]
}

#[cfg(test)]
mod tests;
