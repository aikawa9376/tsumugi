//! Attaching to what is written: the prompt, a new task's request, a new
//! local issue's description and an issue's edit each take screenshots,
//! files and links from their `+` menu. Images go to the prompt as images; everything else, and
//! everything attached to a form, is named in the text as a reference once
//! it is sent or saved.

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::content::shows_prompt;
use crate::effect::Effect;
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

/// `text` with each of `references` named on a line of its own below it,
/// for whoever reads it to open itself.
pub fn with_references(text: &str, references: &[PathBuf]) -> String {
    if references.is_empty() {
        return text.to_string();
    }
    let named: Vec<String> = references
        .iter()
        .map(|r| r.to_string_lossy().into_owned())
        .collect();
    let text = text.trim_end();
    match text.is_empty() {
        true => named.join("\n"),
        false => format!("{text}\n\n{}", named.join("\n")),
    }
}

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
    if let Some(sheet) = overlays.local_issues.as_ref().filter(|l| !l.leader) {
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

fn attached_mut(state: &mut ViewState, input: Input) -> Option<&mut Vec<PathBuf>> {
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
        None if input == Input::Prompt => vec![Effect::PromptAttach(paths)],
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
    let (images, files): (Vec<PathBuf>, Vec<PathBuf>) =
        paths.iter().cloned().partition(|p| is_picture(p));
    let mut effects = add(state, into, files);
    if !images.is_empty() {
        effects.push(Effect::KeepAttachmentFiles {
            into,
            paths: images,
        });
    }
    Some(effects)
}

/// The form open that takes what is pasted or dropped.
fn form(state: &ViewState) -> Option<Input> {
    asking(state).filter(|i| *i != Input::Prompt)
}

#[cfg(test)]
mod tests;
