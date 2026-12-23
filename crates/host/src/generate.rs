//! Running an agent once for a commit message, a pull request or a review guide:
//! the prompt is made from what the worktree holds and the recipe's
//! template, the agent answers with text, and the window puts it in the
//! prompt for the user to edit. The work host validates and keeps review guides.
//! Short text the user waits for, as corrected dictation, is written by a
//! light model run the same way.

use std::path::{Path, PathBuf};
use std::time::Duration;

use tsumugi_core::settings::Settings;
use tsumugi_model::profile::ProfileId;
use tsumugi_model::repository::Rev;
use tsumugi_model::{Agent, AiAction, answer_text};
use tsumugi_protocol::Answer;

use crate::{programs, review_guides, settings};

/// The prompt `template` makes for `action` from what the worktree at `path`
/// holds. Only a one-shot action has one.
pub(crate) async fn prompt(
    path: &Path,
    action: AiAction,
    template: &str,
) -> Result<String, String> {
    match action {
        AiAction::CommitMessage => {
            let context = tsumugi_vcs::generate::commit_context(path)
                .await
                .map_err(|e| e.to_string())?;
            Ok(tsumugi_model::commit_message_request(template, &context))
        }
        AiAction::PullRequest => {
            let context = tsumugi_vcs::generate::pull_context(path)
                .await
                .map_err(|e| e.to_string())?;
            Ok(tsumugi_model::pull_request_request(template, &context))
        }
        AiAction::ReviewGuide => Err("A review guide requires the change to review".into()),
        AiAction::FixCommitFailure | AiAction::ResolveConflicts => Err(format!(
            "{} starts a session; it is not run once for text",
            action.key()
        )),
    }
}

/// Run the agent of `profile` once in `worktree` and answer with its text.
pub(crate) async fn generate(
    worktree: PathBuf,
    action: AiAction,
    profile: Option<ProfileId>,
    args: Vec<String>,
    template: String,
) -> Result<Answer, String> {
    let prompt = prompt(&worktree, action, &template).await?;
    let text = run(&worktree, profile, &args, &prompt).await?;
    let text = answer_text(&text);
    if text.is_empty() {
        return Err("The agent answered nothing".into());
    }
    Ok(Answer::Told { text })
}

async fn run(
    worktree: &Path,
    profile: Option<ProfileId>,
    args: &[String],
    prompt: &str,
) -> Result<String, String> {
    let settings = settings::current();
    let id = profile.unwrap_or_else(|| settings.profile.clone());
    let context = programs::for_profile(&settings, &id)?;
    tsumugi_agents::oneshot::generate(&context, worktree, args, prompt).await
}

/// The profile and model that write short text the user waits for: those
/// chosen to correct dictation, else those chosen for suggestions, else the
/// profile new sessions start from, which the user is surely logged in to, on
/// a small model where one is known.
pub(crate) fn light(settings: &Settings) -> (ProfileId, String) {
    let default = &settings.profile;
    if let Some(refiner) = &settings.voice_input.refiner {
        let profile = refiner.profile.as_ref().unwrap_or(default);
        return (profile.clone(), refiner.model.clone());
    }
    if let Some(suggester) = &settings.suggestions.generator {
        let profile = suggester.profile.as_ref().unwrap_or(default);
        return (profile.clone(), suggester.model.clone());
    }
    let claude = tsumugi_core::profiles::startable(settings)
        .iter()
        .any(|p| p.id == *default && p.agent() == Agent::Claude);
    let model = if claude { "haiku" } else { "" };
    (default.clone(), model.into())
}

/// Run the [light](light) model once on `prompt`, in no worktree, for at most
/// `within`.
pub(crate) async fn lightly(prompt: &str, within: Duration) -> Result<String, String> {
    let settings = settings::current();
    let (profile, model) = light(&settings);
    let agent = programs::for_profile(&settings, &profile)?;
    let dir = crate::paths::scratch_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let model = tsumugi_agents::oneshot::model_args(agent.agent(), &model);
    tsumugi_agents::oneshot::generate_within(&agent, &dir, &model, prompt, within).await
}

/// `text` cut to its first `most` characters.
pub(crate) fn head(text: &str, most: usize) -> &str {
    let end = text.char_indices().nth(most).map_or(text.len(), |(i, _)| i);
    &text[..end]
}

/// `text` cut to its last `most` characters.
pub(crate) fn tail(text: &str, most: usize) -> &str {
    let skipped = text.chars().count().saturating_sub(most);
    let from = text
        .char_indices()
        .nth(skipped)
        .map_or(text.len(), |(i, _)| i);
    &text[from..]
}

pub(crate) async fn review_guide(
    worktree: PathBuf,
    rev: Rev,
    profile: Option<ProfileId>,
    args: Vec<String>,
    template: String,
) -> Result<Answer, String> {
    let prior = review_guides::current(worktree.clone(), rev.clone()).await?;
    let files = review_guides::diff(&worktree, &rev).await?;
    if files.is_empty() {
        return Err("There is no change to write a review guide for".into());
    }
    let context = tsumugi_vcs::generate::review_context(&worktree, &rev, &files)
        .await
        .map_err(|error| error.to_string())?;
    let prompt = tsumugi_model::review_guide_request(&template, &context);
    let text = run(&worktree, profile, &args, &prompt).await?;
    let draft = review_guides::parse(&text)?;
    let guide = review_guides::checked(rev, draft, &files)?;
    review_guides::keep_judged(
        worktree,
        guide,
        review_guides::Replacement::Unchanged(prior),
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_core::settings::{Refiner, Suggester};

    fn repo() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let run = |args: &[&str]| {
            let out = std::process::Command::new("git")
                .args(args)
                .current_dir(dir.path())
                .env("GIT_AUTHOR_NAME", "Test")
                .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
                .env("GIT_COMMITTER_NAME", "Test")
                .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
                .output()
                .unwrap();
            assert!(out.status.success(), "{args:?}: {out:?}");
        };
        run(&["init", "-q", "-b", "main"]);
        std::fs::write(dir.path().join("a.rs"), "fn old() {}\n").unwrap();
        run(&["add", "."]);
        run(&["commit", "-qm", "initial"]);
        std::fs::write(dir.path().join("a.rs"), "fn staged() {}\n").unwrap();
        run(&["add", "a.rs"]);
        dir
    }

    #[tokio::test]
    async fn a_commit_message_prompt_is_the_template_filled_with_the_staged_changes() {
        let dir = repo();
        let text = prompt(
            dir.path(),
            AiAction::CommitMessage,
            "Branch {branch}:\n{stagedPatch}",
        )
        .await
        .unwrap();
        assert!(text.starts_with("Branch main:\n"), "{text}");
        assert!(text.contains("+fn staged"));
        let default = prompt(dir.path(), AiAction::CommitMessage, "{basePrompt}")
            .await
            .unwrap();
        assert!(default.contains("Do not commit, push"), "{default}");
    }

    #[tokio::test]
    async fn a_session_action_is_not_run_once_and_nothing_staged_is_said() {
        let dir = repo();
        let wrong = prompt(dir.path(), AiAction::ResolveConflicts, "{basePrompt}")
            .await
            .unwrap_err();
        assert!(wrong.contains("starts a session"), "{wrong}");
        let clean = tempfile::tempdir().unwrap();
        let wrong = prompt(clean.path(), AiAction::CommitMessage, "{basePrompt}")
            .await
            .unwrap_err();
        assert!(!wrong.is_empty());
    }

    #[test]
    fn without_a_choice_the_suggestions_model_is_used_else_the_default_profile() {
        let mut settings = Settings::default();
        let of = |settings: &Settings| {
            let (profile, model) = light(settings);
            (profile.to_string(), model)
        };
        settings.profile = "claude".parse().unwrap();
        assert_eq!(of(&settings), ("claude".into(), "haiku".into()));
        settings.profile = "codex".parse().unwrap();
        assert_eq!(of(&settings), ("codex".into(), String::new()));
        settings.suggestions.generator = Some(Suggester {
            profile: None,
            model: "mini".into(),
        });
        assert_eq!(of(&settings), ("codex".into(), "mini".into()));
        settings.voice_input.refiner = Some(Refiner {
            profile: Some("claude".parse().unwrap()),
            model: "sonnet".into(),
        });
        assert_eq!(of(&settings), ("claude".into(), "sonnet".into()));
    }
}
