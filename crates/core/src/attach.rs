//! Attaching to what is written: the prompt, a new task's request, a new
//! local issue's description and an issue's edit each take screenshots,
//! files and links from their `+` menu. Images go to the prompt as images; everything else, and
//! everything attached to a form, is named in the text as a reference once
//! it is sent or saved.

use std::path::{Path, PathBuf};
use std::time::Duration;

use tsumugi_model::EnvironmentId;
use tsumugi_protocol::{KEEP_FILE, MAX_KEPT_FILE_BYTES};

use crate::content::shows_prompt;
use crate::effect::Effect;
use crate::host::Link;
use crate::state::ViewState;

/// What is written that takes attachments.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Input {
    /// The prompt, for the tab it shows.
    Prompt,
    /// The request of the New Task form.
    NewTask,
    /// The description of the new issue the Local Issues form writes.
    LocalIssue,
    /// The description of the issue being edited in the Local Issues sheet.
    IssueEdit,
}

impl Input {
    /// The id of the `+` button the window draws for it, where its menu
    /// opens from the keys.
    pub fn button(self) -> &'static str {
        match self {
            Input::Prompt => "attach-prompt",
            Input::NewTask => "attach-new-task",
            Input::LocalIssue => "attach-local-issue",
            Input::IssueEdit => "attach-issue-edit",
        }
    }
}

/// Whether `path` stands for an address rather than a file: a link is kept
/// among the attachments as a path is, so drafts keep it as they keep images.
pub fn is_address(path: &Path) -> bool {
    path.to_str()
        .is_some_and(|s| s.starts_with("https://") || s.starts_with("http://"))
}

/// Whether `path` is sent to the prompt's agent as an image; anything else
/// attached is named in the text instead.
pub fn is_picture(path: &Path) -> bool {
    !is_address(path) && crate::prompt::images::is_image(path)
}

pub use tsumugi_model::references::with_references;

/// What typed into the link field is attached: an address, or a path, as
/// typed; none for nothing.
pub fn typed_link(typed: &str) -> Option<PathBuf> {
    let typed = typed.trim();
    (!typed.is_empty()).then(|| PathBuf::from(typed))
}

/// The input the attach actions are for: a form open over the window, else
/// the prompt while the focused window shows it.
pub fn asking(state: &ViewState) -> Option<Input> {
    let overlays = &state.overlays;
    if overlays.new_task.is_some() {
        return Some(Input::NewTask);
    }
    if let Some(sheet) = overlays.local_issues.as_ref() {
        if sheet.editing.is_some() {
            return Some(Input::IssueEdit);
        }
        if sheet.selected.is_none() {
            return Some(Input::LocalIssue);
        }
    }
    shows_prompt(state.content.active()).then_some(Input::Prompt)
}

/// The attachments of a form open, none for the prompt, whose attachments
/// the window keeps with its drafts.
pub fn attached(state: &ViewState, input: Input) -> &[PathBuf] {
    let overlays = &state.overlays;
    match input {
        Input::Prompt => &[],
        Input::NewTask => overlays
            .new_task
            .as_ref()
            .map_or(&[][..], |t| t.attached.as_slice()),
        Input::LocalIssue => overlays
            .local_issues
            .as_ref()
            .map_or(&[][..], |l| l.attached.as_slice()),
        Input::IssueEdit => overlays
            .local_issues
            .as_ref()
            .map_or(&[][..], |l| l.edit_attached.as_slice()),
    }
}

pub(crate) fn attached_mut(state: &mut ViewState, input: Input) -> Option<&mut Vec<PathBuf>> {
    let overlays = &mut state.overlays;
    match input {
        Input::Prompt => None,
        Input::NewTask => overlays.new_task.as_mut().map(|t| &mut t.attached),
        Input::LocalIssue => overlays.local_issues.as_mut().map(|l| &mut l.attached),
        Input::IssueEdit => overlays.local_issues.as_mut().map(|l| &mut l.edit_attached),
    }
}

fn nothing_takes() -> Vec<Effect> {
    vec![Effect::Notice(
        "Show a prompt, or open New Task or Local Issues, to attach to it".into(),
    )]
}

/// Open the `+` menu of the input asking, where its button is.
pub(crate) fn menu(state: &mut ViewState) -> Vec<Effect> {
    match asking(state) {
        Some(input) => vec![Effect::OpenAttachMenu(input)],
        None => nothing_takes(),
    }
}

/// Capture the screen after `delay` for the input asking.
pub(crate) fn screenshot(state: &mut ViewState, delay: Duration) -> Vec<Effect> {
    match asking(state) {
        Some(input) => {
            crate::capture::start_for(state, delay, crate::capture::Keeping::Attachment(input))
        }
        None => nothing_takes(),
    }
}

/// Record a clip whose sheet is attached to the input asking, or stop the
/// one recording, whatever asks by now.
pub(crate) fn screen_clip(state: &mut ViewState) -> Vec<Effect> {
    if crate::capture::recording(state) {
        return crate::capture::stop(state);
    }
    match asking(state) {
        Some(input) => {
            crate::capture::record_for(state, crate::capture::Keeping::Attachment(input))
        }
        None => nothing_takes(),
    }
}

/// Open the picker on the files to attach to the input asking.
pub(crate) fn file(state: &mut ViewState) -> Vec<Effect> {
    match asking(state) {
        Some(input) => crate::picker::open(state, crate::picker::Purpose::Attach(input)),
        None => nothing_takes(),
    }
}

/// Open the field that takes a link or a path for the input asking.
pub(crate) fn link(state: &mut ViewState) -> Vec<Effect> {
    match asking(state) {
        Some(input) => {
            state.overlays.menu = None;
            state.overlays.linking = Some(input);
            Vec::new()
        }
        None => nothing_takes(),
    }
}

/// `paths` attached to `input`: the prompt's in the window, a form's here.
/// A form closed since is given nothing.
pub(crate) fn add(state: &mut ViewState, input: Input, paths: Vec<PathBuf>) -> Vec<Effect> {
    if state.overlays.linking == Some(input) {
        state.overlays.linking = None;
    }
    if paths.is_empty() {
        return Vec::new();
    }
    match attached_mut(state, input) {
        Some(attached) => {
            for path in paths {
                if !attached.contains(&path) {
                    attached.push(path);
                }
            }
            Vec::new()
        }
        None if input == Input::Prompt => vec![Effect::PromptAttach {
            tab: state.content.active().cloned(),
            paths,
        }],
        None => Vec::new(),
    }
}

/// `path` taken away from a form's attachments.
pub(crate) fn remove(state: &mut ViewState, input: Input, path: &Path) -> Vec<Effect> {
    if let Some(attached) = attached_mut(state, input) {
        attached.retain(|p| p != path);
    }
    Vec::new()
}

/// A form's attachments let go, once what they were attached to is saved.
pub(crate) fn clear(state: &mut ViewState, input: Input) -> Vec<Effect> {
    if let Some(attached) = attached_mut(state, input) {
        attached.clear();
    }
    Vec::new()
}

/// An image pasted while a form is open: kept for it on its work machine.
pub(crate) fn pasted(state: &ViewState, mime: String, data: String) -> Option<Vec<Effect>> {
    let into = form(state)?;
    Some(vec![Effect::KeepAttachment { into, mime, data }])
}

/// Files dropped while a form is open: copies of the images kept for it,
/// the other files attached as they are.
pub(crate) fn dropped(state: &mut ViewState, paths: &[PathBuf]) -> Option<Vec<Effect>> {
    let into = form(state)?;
    Some(route(
        state,
        into,
        paths.iter().map(|p| Chosen::dropped(p)).collect(),
    ))
}

/// A file dropped or chosen on this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chosen {
    pub path: PathBuf,
    /// Its size on this computer's disk. None for a file dropped, which is
    /// named to the work host as it is.
    pub size: Option<u64>,
}

impl Chosen {
    pub fn dropped(path: &Path) -> Self {
        Self {
            path: path.to_path_buf(),
            size: None,
        }
    }

    pub fn sized(path: PathBuf, size: u64) -> Self {
        Self {
            path,
            size: Some(size),
        }
    }
}

/// The machine `input` is written for: a form's, else the prompt shown's.
pub fn environment_of(state: &ViewState, input: Input) -> EnvironmentId {
    let overlays = &state.overlays;
    match input {
        Input::NewTask => overlays.new_task.as_ref().map(|t| t.environment.clone()),
        Input::LocalIssue | Input::IssueEdit => overlays
            .local_issues
            .as_ref()
            .map(|l| l.place.environment.clone()),
        Input::Prompt => None,
    }
    .unwrap_or_else(|| state.hosts.environment_of(state.content.active()).clone())
}

/// Whether the work host of `environment` speaks the version that keeps a
/// file of any kind.
fn keeps_files(state: &ViewState, environment: &EnvironmentId) -> bool {
    matches!(
        state.hosts.get(environment).map(|h| &h.link),
        Some(Link::Ready { version }) if *version >= KEEP_FILE
    )
}

/// Open the operating system's file chooser for the input asking.
pub(crate) fn browse(state: &mut ViewState) -> Vec<Effect> {
    match asking(state) {
        Some(input) => {
            state.overlays.menu = None;
            vec![Effect::BrowseFiles(input)]
        }
        None => nothing_takes(),
    }
}

/// Files chosen in the file chooser opened for `input`: nothing for none.
pub(crate) fn chosen(state: &mut ViewState, input: Input, files: Vec<Chosen>) -> Vec<Effect> {
    route(state, input, files)
}

/// Attach files that are on this computer, dropped or chosen, to `input`.
/// Where its work host is on this computer, an image is copied where the
/// host keeps images and any other file is named by its path. Where it is
/// on another, a path means nothing, so a file of a known size is uploaded
/// instead, unless it is too large for one ask or, when it is no image, the
/// host is too old to keep it; the others are attached all the same.
pub(crate) fn route(state: &mut ViewState, input: Input, files: Vec<Chosen>) -> Vec<Effect> {
    let environment = environment_of(state, input);
    let uploads = !state.hosts.is_local(&environment);
    let may_keep_files = keeps_files(state, &environment);
    let mut notices = Vec::new();
    let mut images = Vec::new();
    let mut named = Vec::new();
    let mut uploaded = Vec::new();
    let mut too_old = false;
    for Chosen { path, size } in files {
        match size {
            Some(size) if uploads => {
                if size > u64::from(MAX_KEPT_FILE_BYTES) {
                    let name = path.file_name().unwrap_or_default().to_string_lossy();
                    notices.push(Effect::Notice(format!(
                        "{name} is larger than {} KiB and was not attached",
                        MAX_KEPT_FILE_BYTES / 1024
                    )));
                } else if is_picture(&path) || may_keep_files {
                    uploaded.push(path);
                } else {
                    too_old = true;
                }
            }
            _ if is_picture(&path) => images.push(path),
            _ => named.push(path),
        }
    }
    let mut effects = Vec::new();
    if !images.is_empty() {
        effects.push(match input {
            Input::Prompt => Effect::KeepImageFiles(images),
            into => Effect::KeepAttachmentFiles {
                into,
                paths: images,
            },
        });
    }
    effects.extend(add(state, input, named));
    if !uploaded.is_empty() {
        effects.push(Effect::UploadFiles {
            into: input,
            paths: uploaded,
        });
    }
    if too_old {
        effects.push(Effect::Notice(
            "Update the work machine to attach files".into(),
        ));
    }
    effects.extend(notices);
    effects
}

/// The form open that takes what is pasted or dropped.
fn form(state: &ViewState) -> Option<Input> {
    asking(state).filter(|i| *i != Input::Prompt)
}

pub(crate) fn issue(state: &mut ViewState) -> Vec<Effect> {
    match asking(state) {
        Some(input) => crate::picker::open(state, crate::picker::Purpose::AttachIssue(input)),
        None => nothing_takes(),
    }
}

pub fn issue_text(before: Option<char>, word: &str) -> String {
    if before.is_some_and(|c| !c.is_whitespace() && !"([{<「『（【〈《“‘\"'、。・：/".contains(c))
    {
        format!(" {word} ")
    } else {
        format!("{word} ")
    }
}

pub fn matching_issues<'a>(
    issues: &'a [tsumugi_model::LocalIssue],
    project: Option<&str>,
    directory: Option<&Path>,
    query: &str,
) -> Vec<&'a tsumugi_model::LocalIssue> {
    use tsumugi_model::LocalIssueState::{Closed, Done};
    let term = query.trim().to_lowercase();
    let finished = |i: &tsumugi_model::LocalIssue| i.hidden || matches!(i.state, Done | Closed);
    let mut found: Vec<_> = issues
        .iter()
        .filter(|i| {
            if term.is_empty() {
                return !finished(i);
            }
            i.title.to_lowercase().contains(&term)
                || (i.number != 0 && i.number.to_string().contains(term.trim_start_matches('#')))
        })
        .collect();
    found.sort_by_key(|i| {
        let here = project.is_some() && i.project.as_deref() == project
            || directory == Some(i.dir.as_path());
        (
            if finished(i) { 2 } else { u8::from(!here) },
            std::cmp::Reverse(i.number),
        )
    });
    found
}

#[cfg(test)]
mod tests;
