//! The AI actions of the Changes list and diff tabs, which ask an agent as the
//! recipe of the repository says. Two write text into the prompt for the user
//! to read, edit and send: a commit message and a pull request. Two put a new
//! session's prompt in a draft in the worktree: fixing what a hook refused
//! and resolving the files in conflict. Nothing here commits, pushes or
//! sends: the user does, once they have read what was written. A guide's
//! checked result is shown in the diff tab.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use tsumugi_model::repository::{Change, Rev, Spot};
use tsumugi_model::review::JudgedGuide;
use tsumugi_model::{AiAction, CommitFailure, EnvironmentId};

use crate::content::{DraftOptions, Tab, shows_prompt};
use crate::effect::Effect;
use crate::settings::Resolved;
use crate::state::ViewState;
use crate::tree;

/// What the AI actions remember between one press and the next.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AiView {
    /// The commit last refused in each worktree, kept until one succeeds
    /// there: what a hook said, which Fix with AI is made from.
    failures: HashMap<(EnvironmentId, PathBuf), CommitFailure>,
    /// The text being written, so that one press is not asked twice.
    writing: Option<(EnvironmentId, PathBuf, AiAction)>,
    guides: HashMap<(EnvironmentId, PathBuf, Rev), ReviewGuideView>,
    next_guide_request: u64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ReviewGuideView {
    pub guide: Option<Box<JudgedGuide>>,
    pub error: Option<String>,
    pub loading: bool,
    pub generating: bool,
    request: u64,
}

impl AiView {
    pub fn failure(&self, environment: &EnvironmentId, worktree: &Path) -> Option<&CommitFailure> {
        self.failures
            .get(&(environment.clone(), worktree.to_path_buf()))
    }

    pub fn is_writing(&self) -> bool {
        self.writing.is_some()
    }

    pub fn review_guide_view(
        &self,
        environment: &EnvironmentId,
        worktree: &Path,
        rev: &Rev,
    ) -> Option<&ReviewGuideView> {
        self.guides
            .get(&(environment.clone(), worktree.to_path_buf(), rev.clone()))
    }

    pub fn review_guide(
        &self,
        environment: &EnvironmentId,
        worktree: &Path,
        rev: &Rev,
    ) -> Option<&JudgedGuide> {
        self.review_guide_view(environment, worktree, rev)?
            .guide
            .as_deref()
    }
}

pub(crate) fn generate_active_guide(state: &mut ViewState) -> Vec<Effect> {
    let Some(Tab::Diff {
        environment,
        worktree,
        spot,
    }) = state.content.active()
    else {
        return Vec::new();
    };
    let rev = match spot.as_ref() {
        Spot::Files(rev)
        | Spot::Stream(rev)
        | Spot::Diff(rev, _)
        | Spot::Lines(rev, _)
        | Spot::Whole(rev, _) => rev.clone(),
        Spot::Log | Spot::Branch => Rev::WorkingCopy,
    };
    ask_guide(state, environment.clone(), worktree.clone(), rev, true)
}

pub(crate) fn ask_guide(
    state: &mut ViewState,
    environment: EnvironmentId,
    worktree: PathBuf,
    rev: Rev,
    generate: bool,
) -> Vec<Effect> {
    let generation = if generate {
        if state.ai.is_writing() {
            return vec![Effect::Notice(
                "An agent is still writing; wait for it".into(),
            )];
        }
        match recipe(state, &environment, &worktree, AiAction::ReviewGuide) {
            Ok(resolved) => Some(resolved),
            Err(why) => return vec![Effect::Notice(why)],
        }
    } else {
        None
    };
    let view = state
        .ai
        .guides
        .entry((environment.clone(), worktree.clone(), rev.clone()))
        .or_default();
    if view.generating {
        return Vec::new();
    }
    state.ai.next_guide_request += 1;
    view.request = state.ai.next_guide_request;
    view.generating = generate;
    view.loading = !generate;
    view.error = None;
    let request = view.request;
    if generate {
        state.ai.writing = Some((environment.clone(), worktree.clone(), AiAction::ReviewGuide));
    }
    let mut effects = vec![Effect::ReviewGuide {
        environment: environment.clone(),
        worktree: worktree.clone(),
        rev: rev.clone(),
        request,
        generation,
    }];
    if !generate {
        effects.extend(crate::review_resume::reads(
            state,
            &environment,
            &worktree,
            &rev,
        ));
    }
    effects
}

pub(crate) fn guide_read(
    state: &mut ViewState,
    environment: EnvironmentId,
    worktree: PathBuf,
    rev: Rev,
    request: u64,
    result: Result<Option<Box<JudgedGuide>>, String>,
) -> Vec<Effect> {
    let Some(view) = state
        .ai
        .guides
        .get_mut(&(environment.clone(), worktree.clone(), rev.clone()))
    else {
        return Vec::new();
    };
    if view.request != request || !(view.loading || view.generating) {
        return Vec::new();
    }
    let generated = view.generating;
    if generated {
        state.ai.writing = None;
    }
    view.loading = false;
    view.generating = false;
    match result {
        Ok(guide) => view.guide = guide,
        Err(why) => {
            view.error = Some(why);
            return Vec::new();
        }
    }
    // A guide written again leaves the position made in the old one gone.
    if generated {
        crate::review_resume::reads(state, &environment, &worktree, &rev)
    } else {
        Vec::new()
    }
}

/// The recipe of `action` for the repository of `worktree`, or why it cannot
/// be used: arguments that do not split, or a profile that is not defined.
fn recipe(
    state: &ViewState,
    environment: &EnvironmentId,
    worktree: &Path,
    action: AiAction,
) -> Result<Resolved, String> {
    let work = state.hosts.work(environment);
    let primary = tree::listed(work)
        .workspace_of(worktree)
        .map_or_else(|| worktree.to_path_buf(), |w| w.root.clone());
    let settings = &state.config.settings;
    let mut resolved = settings.ai_actions.resolve(action, &primary)?;
    if action == AiAction::ReviewGuide {
        resolved.template = in_language(&resolved.template, &settings.language);
    }
    if let Some(id) = &resolved.profile
        && settings.find_profile(id).is_none()
    {
        return Err(format!(
            "The {} recipe names the profile `{id}`, which is not defined",
            action.key()
        ));
    }
    Ok(resolved)
}

/// A review guide is read by the user, so it is written in the language set
/// for speaking to the user; left unset, or English, the prompt is unchanged.
fn in_language(template: &str, language: &str) -> String {
    let language = language.trim();
    if language.is_empty() || language.eq_ignore_ascii_case("en") {
        return template.to_string();
    }
    let name = crate::settings::language_name(language);
    format!(
        "{template}\n\nWrite the summary, the section titles and the explanations in {name}. \
         Keep paths, code and the JSON keys and kinds as they are."
    )
}

/// What the user is told is being asked, by the agent's profile.
fn asking(state: &ViewState, resolved: &Resolved) -> String {
    let settings = &state.config.settings;
    let id = resolved
        .profile
        .clone()
        .unwrap_or_else(|| settings.profile.clone());
    settings
        .find_profile(&id)
        .map_or_else(|| id.to_string(), |p| p.label().to_string())
}

/// The files of the working copy as last read, staged ones and the rest.
fn working_files(state: &ViewState, environment: &EnvironmentId) -> Vec<Change> {
    let work = state.hosts.whole(environment);
    match crate::details::working_copy(&state.details, work).map(|v| v.listing) {
        Some(crate::details::Listing::Files(files)) => files,
        _ => Vec::new(),
    }
}

/// The user asked for a commit message or a pull request to be written by
/// the recipe's agent: run it once, in the background, for text that is put in
/// the prompt, where it waits to be read.
pub(crate) fn generate(state: &mut ViewState, action: AiAction) -> Vec<Effect> {
    let Some(worktree) = state.details.shown.worktree.clone() else {
        return Vec::new();
    };
    let environment = state.details.shown.environment.clone();
    let what = match action {
        AiAction::CommitMessage => "commit message",
        AiAction::PullRequest => "pull request",
        _ => return Vec::new(),
    };
    if !shows_prompt(state.content.active()) {
        return vec![Effect::Notice(format!(
            "Open a session or a draft to write the {what} in its prompt"
        ))];
    }
    if state.ai.is_writing() {
        return vec![Effect::Notice(
            "An agent is still writing; wait for it".into(),
        )];
    }
    if action == AiAction::CommitMessage
        && !working_files(state, &environment)
            .iter()
            .any(Change::is_staged)
    {
        return vec![Effect::Notice(
            "Nothing is staged to write a commit message for".into(),
        )];
    }
    let resolved = match recipe(state, &environment, &worktree, action) {
        Ok(resolved) => resolved,
        Err(why) => return vec![Effect::Notice(why)],
    };
    let who = asking(state, &resolved);
    state.ai.writing = Some((environment.clone(), worktree.clone(), action));
    vec![
        Effect::Notice(format!(
            "Asking {who} to write the {what}; it is put in the prompt for you to read, nothing is committed or sent"
        )),
        Effect::GenerateText {
            environment,
            worktree,
            action,
            profile: resolved.profile,
            args: resolved.args,
            template: resolved.template,
        },
    ]
}

/// The work host answered with the text, or why there is none: put it in the
/// prompt as the message or pull request to read and send, or say why not.
pub(crate) fn generated(
    state: &mut ViewState,
    environment: EnvironmentId,
    worktree: PathBuf,
    action: AiAction,
    result: Result<String, String>,
) -> Vec<Effect> {
    let asked = (environment.clone(), worktree.clone(), action);
    if state.ai.writing.as_ref() == Some(&asked) {
        state.ai.writing = None;
    }
    let text = match result {
        Ok(text) => text,
        Err(why) => {
            return vec![Effect::Notice(format!(
                "Could not write the {}: {why}",
                match action {
                    AiAction::CommitMessage => "commit message",
                    _ => "pull request",
                }
            ))];
        }
    };
    match action {
        AiAction::CommitMessage => {
            let mut effects =
                crate::prompt::begin_commit_from(state, environment, worktree, false, Some(text));
            effects.push(Effect::Notice(
                "Wrote the commit message in the prompt; read it, edit it and send it to commit"
                    .into(),
            ));
            effects
        }
        AiAction::PullRequest => {
            crate::prompt::pull_request::begin_from(state, environment, worktree, Some(text))
        }
        _ => Vec::new(),
    }
}

/// A commit was refused with `output` for the message `message`, or made.
pub(crate) fn commit_refused(
    state: &mut ViewState,
    environment: EnvironmentId,
    worktree: PathBuf,
    message: String,
    output: String,
) -> Vec<Effect> {
    state
        .ai
        .failures
        .insert((environment, worktree), CommitFailure { message, output });
    Vec::new()
}

pub(crate) fn commit_made(
    state: &mut ViewState,
    environment: EnvironmentId,
    worktree: PathBuf,
) -> Vec<Effect> {
    state.ai.failures.remove(&(environment, worktree));
    Vec::new()
}

/// Open a draft in the worktree shown whose prompt asks the recipe's agent
/// to fix what refused the last commit. Sending it starts the session.
pub(crate) fn fix_commit_failure(state: &mut ViewState) -> Vec<Effect> {
    let Some(worktree) = state.details.shown.worktree.clone() else {
        return Vec::new();
    };
    let environment = state.details.shown.environment.clone();
    let Some(failure) = state.ai.failure(&environment, &worktree).cloned() else {
        return vec![Effect::Notice(
            "No commit was refused in this worktree; commit first".into(),
        )];
    };
    let resolved = match recipe(state, &environment, &worktree, AiAction::FixCommitFailure) {
        Ok(resolved) => resolved,
        Err(why) => return vec![Effect::Notice(why)],
    };
    let staged: Vec<Change> = working_files(state, &environment)
        .into_iter()
        .filter(Change::is_staged)
        .collect();
    let base = tsumugi_model::fix_commit_failure_prompt(
        &worktree.display().to_string(),
        &failure,
        &staged,
    );
    let prompt = tsumugi_model::session_request(&resolved.template, &base);
    session_draft(state, environment, worktree, resolved, prompt)
}

/// Open a draft in the worktree shown whose prompt asks the recipe's agent to
/// resolve the files in conflict; sending it starts the session. With none in
/// conflict, say so.
pub(crate) fn resolve_conflicts(state: &mut ViewState) -> Vec<Effect> {
    let Some(worktree) = state.details.shown.worktree.clone() else {
        return Vec::new();
    };
    let environment = state.details.shown.environment.clone();
    let work = state.hosts.whole(&environment);
    let files = crate::details::conflicts(&state.details, work);
    if files.is_empty() {
        return vec![Effect::Notice("No file is in conflict".into())];
    }
    let operation = crate::details::branch(&state.details, work).and_then(|b| b.operation);
    let resolved = match recipe(state, &environment, &worktree, AiAction::ResolveConflicts) {
        Ok(resolved) => resolved,
        Err(why) => return vec![Effect::Notice(why)],
    };
    let base =
        tsumugi_model::resolve_conflicts_prompt(&worktree.display().to_string(), operation, &files);
    let prompt = tsumugi_model::session_request(&resolved.template, &base);
    session_draft(state, environment, worktree, resolved, prompt)
}

/// A new session's draft in `worktree`, started from the recipe's profile,
/// with `prompt` written in it for the user to read and send.
fn session_draft(
    state: &mut ViewState,
    environment: EnvironmentId,
    worktree: PathBuf,
    resolved: Resolved,
    prompt: String,
) -> Vec<Effect> {
    if resolved.profile.is_some() {
        state.content.drafts.next.insert(
            environment.clone(),
            DraftOptions {
                profile: resolved.profile,
                ..DraftOptions::default()
            },
        );
    }
    crate::content::draft_written(state, environment, worktree, prompt)
}

#[cfg(test)]
mod guide_tests {
    use super::*;
    use crate::msg::Msg;
    use crate::scenario::Scenario;
    use tsumugi_model::repository::Rev;
    use tsumugi_model::review::{Guide, GuideDraft, GuideFreshness, JudgedGuide};

    #[test]
    fn guide_generation_uses_the_recipe_and_keeps_its_result_for_the_requested_change() {
        let environment = EnvironmentId::new("remote");
        let worktree = PathBuf::from("/remote/project");
        let rev = Rev::Base("abc".into());
        let run = Scenario::new()
            .send(Msg::OpenDiff {
                environment: environment.clone(),
                worktree: worktree.clone(),
                spot: Spot::Stream(rev.clone()),
                neovim: false,
                line: None,
            })
            .send(Msg::Perform {
                action: crate::actions::Action::ReviewGuide,
                key: None,
                probe: Default::default(),
            });
        let request = run
            .last_effects()
            .iter()
            .find_map(|effect| match effect {
                Effect::ReviewGuide {
                    environment: at,
                    worktree: dir,
                    rev: change,
                    request,
                    generation: Some(recipe),
                } if at == &environment
                    && dir == &worktree
                    && change == &rev
                    && recipe.template == "{basePrompt}" =>
                {
                    Some(*request)
                }
                _ => None,
            })
            .unwrap();
        let guide = JudgedGuide {
            guide: Guide {
                rev: rev.clone(),
                draft: GuideDraft {
                    summary: "A\nB".into(),
                    sections: vec![],
                },
                digests: Default::default(),
            },
            freshness: GuideFreshness::Fresh,
        };
        let run = run.send(Msg::ReviewGuideRead {
            environment: environment.clone(),
            worktree: worktree.clone(),
            rev: rev.clone(),
            request,
            result: Ok(Some(Box::new(guide.clone()))),
        });
        assert_eq!(
            run.state().ai.review_guide(&environment, &worktree, &rev),
            Some(&guide)
        );
        assert_eq!(
            run.state()
                .ai
                .review_guide(&environment, &worktree, &Rev::WorkingCopy),
            None
        );
        assert!(!run.state().ai.is_writing());
    }

    #[test]
    fn a_review_guide_is_asked_for_in_the_language_set_for_the_user() {
        assert_eq!(super::in_language("{basePrompt}", ""), "{basePrompt}");
        assert_eq!(super::in_language("{basePrompt}", "en"), "{basePrompt}");
        let japanese = super::in_language("{basePrompt}", "ja");
        assert!(japanese.starts_with("{basePrompt}"));
        assert!(japanese.contains("explanations in Japanese"));
        assert!(super::in_language("Brief. {basePrompt}", "nl").contains("in nl"));
    }
}
