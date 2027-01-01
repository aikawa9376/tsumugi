//! `tsumugi issue`: save, read and change local issues from a command, through
//! the running work host that owns the queue.

use std::path::{Path, PathBuf};

use serde_json::json;
use tsumugi_model::{
    LocalIssue, LocalIssueAction, LocalIssueState, NewLocalIssue, Priority, TryAs,
};

use crate::command::Output;
use crate::delegation::{Code, Error};
use crate::local_issues::{IssueQueue, TaskLaunch};
use crate::watch::Watched;

crate::cli::help::operations! {
    USAGE, "issue", "Select an issue by number or unique ID prefix. Missing or ambiguous matches are refused.",
    ("list",
     "Filter issues by state, directory or project. Include hidden entries with --hidden.",
     "[--state <state>] [--dir <path>] [--project <project>] [--hidden] [--json] [--instance <name>]",
     "the state is unknown."),
    ("show",
     "Read an issue and its full request.",
     "<issue> [--json] [--instance <name>]",
     "the selector is missing or ambiguous."),
    ("create",
     "Open an issue or project task. Read the body from stdin with - and name dependencies with --after.",
     "--title <title> [--body <text|->] [--dir <path> | --project <project>] [--priority <high|normal|low>] [--after <issue>]... [--json] [--instance <name>]",
     "the title is missing or both directory and project are specified."),
    ("edit",
     "Change fields of an open issue. Use --after none to clear dependencies.",
     "<issue> [--title <title>] [--body <text|->] [--priority <high|normal|low>] [--after <issue>|none]... [--json] [--instance <name>]",
     "the issue is not open or no field is given."),
    ("start",
     "Queue an open issue, try profiles in separate worktrees, or launch a project task.",
     "<issue> [--attempt <profile>[:<model>]]... | start <issue> [task launch options] | start --project <project> --title <title> [--body <text|->] [--priority <high|normal|low>] [--after <issue>]... [task launch options] [--json] [--instance <name>]\ntask launch options: [--profile <profile>] [--model <model>] [--worker-profile <profile>] [--worker-model <model>] [--bot <bot>]",
     "the issue is active, attempts are mixed with launch options or a new task lacks a project or title."),
    ("cancel",
     "Cancel an open or queued request.",
     "<issue> [--json] [--instance <name>]",
     "work has started or the issue is already finished."),
    ("retry",
     "Queue a failed or cancelled request again.",
     "<issue> [--json] [--instance <name>]",
     "the issue has neither failed nor been cancelled."),
    ("close",
     "Close an issue without marking work completed.",
     "<issue> [--json] [--instance <name>]",
     "the issue is active, done or closed."),
    ("done",
     "Mark finished work done by hand.",
     "<issue> [--json] [--instance <name>]",
     "the issue is active, done or closed."),
    ("reopen",
     "Return a done, closed, failed or cancelled issue to open.",
     "<issue> [--json] [--instance <name>]",
     "it is already open, queued or active."),
    ("hide",
     "Hide an issue from normal listings.",
     "<issue> [--json] [--instance <name>]",
     "it is starting, running or waiting."),
    ("unhide",
     "Restore an issue to normal listings.",
     "<issue> [--json] [--instance <name>]",
     "the selector matches no issue."),
    ("delete",
     "Delete the issue record permanently.",
     "<issue> [--json] [--instance <name>]",
     "it is starting, running or waiting."),
    ("add-repo",
     "Add a project repository to a task by alias.",
     "<task> <alias> [--json] [--instance <name>]",
     "the task or repository alias is unknown."),
    ("sync",
     "Follow task worktrees in the main checkouts. Dirty checkouts are skipped.",
     "<task> [--json] [--instance <name>]",
     "the task is unknown."),
    ("unsync",
     "Stop following the task in the main checkouts.",
     "<task> [--json] [--instance <name>]",
     "the task is unknown."),
}

/// What `tsumugi issue` was asked.
#[derive(Debug, PartialEq, Eq)]
struct Asked {
    json: bool,
    what: What,
}

#[derive(Debug, PartialEq, Eq)]
enum What {
    List {
        state: Option<LocalIssueState>,
        dir: Option<PathBuf>,
        project: Option<String>,
        /// List only the issues taken off the lists, in place of the rest.
        hidden: bool,
    },
    Show(String),
    Edit {
        selector: String,
        title: Option<String>,
        body: Option<String>,
        priority: Option<Priority>,
        /// The issues it follows from now on; empty for `none`.
        after: Option<Vec<String>>,
    },
    Create {
        title: String,
        /// `-` is the standard input.
        body: Option<String>,
        dir: Option<PathBuf>,
        /// The project it is a task of, which keeps the folder it is worked
        /// in, so a directory is not named with it.
        project: Option<String>,
        priority: Option<Priority>,
        after: Vec<String>,
    },
    Act(LocalIssueAction, String),
    StartTask {
        project: String,
        title: String,
        body: Option<String>,
        priority: Option<Priority>,
        after: Vec<String>,
        launch: TaskLaunch,
    },
    StartSavedTask(String, TaskLaunch),
    /// Start the issue as one attempt for each of these.
    Try(String, Vec<TryAs>),
    /// Make the task's worktree of the repository its project knows by
    /// this alias.
    AddRepo(String, String),
    /// Sync the task with the main checkouts, or stop.
    Sync(String, bool),
}

fn parse(args: &[String]) -> Option<Asked> {
    let (verb, mut rest) = args.split_first()?;
    if !HELP.accepts(verb) {
        return None;
    }
    let (mut json, mut state, mut dir, mut title, mut body) = (false, None, None, None, None);
    let mut selector = None;
    let mut project = None;
    let mut tries = Vec::new();
    let mut launch = TaskLaunch::default();
    let mut alias = None;
    let mut priority = None;
    let mut hidden = false;
    let mut follows: Vec<String> = Vec::new();
    while let Some((word, after)) = rest.split_first() {
        rest = after;
        let mut value = || {
            let (value, after) = rest.split_first()?;
            rest = after;
            Some(value.clone())
        };
        match (verb.as_str(), word.as_str()) {
            (_, "--json") if !json => json = true,
            (_, "--instance") => {
                value().filter(|name| crate::paths::is_instance(name))?;
            }
            ("list", "--hidden") if !hidden => hidden = true,
            ("list", "--state") if state.is_none() => {
                state = Some(LocalIssueState::parse(&value()?)?);
            }
            ("list" | "create", "--dir") if dir.is_none() => dir = Some(PathBuf::from(value()?)),
            ("list" | "create" | "start", "--project") if project.is_none() => {
                project = Some(value()?)
            }
            ("create" | "edit" | "start", "--title") if title.is_none() => title = Some(value()?),
            ("create" | "edit" | "start", "--body") if body.is_none() => body = Some(value()?),
            ("create" | "edit" | "start", "--priority") if priority.is_none() => {
                priority = Some(Priority::parse(&value()?)?);
            }
            ("create" | "edit" | "start", "--after") => follows.push(value()?),
            ("start", "--attempt") => tries.push(TryAs::parse(&value()?)?),
            ("start", "--profile") if launch.leader.profile.is_none() => {
                launch.leader.profile = Some(value()?)
            }
            ("start", "--model") if launch.leader.model.is_none() => {
                launch.leader.model = Some(value()?)
            }
            ("start", "--worker-profile") if launch.worker.profile.is_none() => {
                launch.worker.profile = Some(value()?)
            }
            ("start", "--worker-model") if launch.worker.model.is_none() => {
                launch.worker.model = Some(value()?)
            }
            ("start", "--bot") if launch.bot.is_none() => launch.bot = Some(value()?),
            (_, name) if name.starts_with("--") => return None,
            (
                "show" | "edit" | "start" | "cancel" | "retry" | "close" | "done" | "reopen"
                | "hide" | "unhide" | "delete" | "add-repo" | "sync" | "unsync",
                selector_word,
            ) if selector.is_none() => {
                selector = Some(selector_word.to_owned());
            }
            ("add-repo", alias_word) if alias.is_none() => alias = Some(alias_word.to_owned()),
            _ => return None,
        }
    }
    let what = match verb.as_str() {
        "list" => What::List {
            state,
            dir,
            project,
            hidden,
        },
        "create" if dir.is_some() && project.is_some() => return None,
        "create" => What::Create {
            title: title?,
            body,
            dir,
            project,
            priority,
            after: follows,
        },
        "show" => What::Show(selector?),
        "edit"
            if title.is_some() || body.is_some() || priority.is_some() || !follows.is_empty() =>
        {
            What::Edit {
                selector: selector?,
                title,
                body,
                priority,
                // `none` frees the issue of what it followed.
                after: match follows.as_slice() {
                    [] => None,
                    [none] if none == "none" => Some(Vec::new()),
                    _ => Some(follows),
                },
            }
        }
        "add-repo" => What::AddRepo(selector?, alias?),
        "sync" => What::Sync(selector?, true),
        "unsync" => What::Sync(selector?, false),
        "start"
            if project.is_some()
                || title.is_some()
                || body.is_some()
                || priority.is_some()
                || !follows.is_empty() =>
        {
            if selector.is_some() || !tries.is_empty() {
                return None;
            }
            What::StartTask {
                project: project?,
                title: title?,
                body,
                priority,
                after: follows,
                launch,
            }
        }
        "start" if launch != TaskLaunch::default() => {
            if !tries.is_empty() {
                return None;
            }
            What::StartSavedTask(selector?, launch)
        }
        "start" if !tries.is_empty() => What::Try(selector?, tries),
        word => What::Act(LocalIssueAction::parse(word)?, selector?),
    };
    Some(Asked { json, what })
}

/// `tsumugi issue <args>`. Returns the process exit code.
pub fn cli(args: &[String]) -> i32 {
    let Some(asked) = parse(args) else {
        eprintln!("{USAGE}");
        return 2;
    };
    let input = match &asked.what {
        What::Create { body, .. } | What::Edit { body, .. } | What::StartTask { body, .. }
            if body.as_deref() == Some("-") =>
        {
            let mut text = String::new();
            if let Err(error) = std::io::Read::read_to_string(&mut std::io::stdin(), &mut text) {
                eprintln!("tsumugi: cannot read the description: {error}");
                return 1;
            }
            Some(text)
        }
        _ => None,
    };
    let mut ask = vec!["issue".to_owned()];
    ask.extend(args.iter().cloned());
    crate::work_host::run_command(ask, input)
}

/// `tsumugi issue <args>` as the work host runs it for a command run in `cwd`
/// with `input` on its standard input.
pub(crate) async fn run(
    watched: &Watched,
    args: &[String],
    cwd: &Path,
    input: Option<String>,
) -> Output {
    let Some(asked) = parse(args) else {
        return Output {
            wrote: Err(USAGE.into()),
            code: 2,
            effects_possible: false,
        };
    };
    let effects_possible = !matches!(asked.what, What::List { .. } | What::Show(_));
    let json = asked.json;
    match carry_out(watched, asked.what, cwd, input).await {
        Ok(shown) => Output {
            // What a line says of the issues it follows is read after the
            // change, as the list is.
            wrote: Ok(shown.render(
                json,
                &crate::delegation::app::with_store(&crate::delegation::app::root(), |store| {
                    store.numbered_local_issues()
                })
                .await
                .unwrap_or_default(),
            )),
            code: 0,
            effects_possible,
        },
        Err(error) if json => Output {
            wrote: Ok(
                json!({"ok": false, "error": {"code": error.code, "message": error.message}})
                    .to_string(),
            ),
            code: 1,
            effects_possible,
        },
        Err(error) => Output {
            wrote: Err(error.message),
            code: 1,
            effects_possible,
        },
    }
}

/// What a command shows once it is done.
enum Shown {
    Issues(Vec<(u64, LocalIssue)>),
    One(u64, LocalIssue),
    Changed(LocalIssueAction, u64, LocalIssue),
    Member(tsumugi_model::project::TaskMember),
    Synced(Vec<tsumugi_model::project::Sync>),
    /// The main checkouts that could not go back, and why.
    Unsynced(Vec<String>),
}

async fn carry_out(
    watched: &Watched,
    what: What,
    cwd: &Path,
    input: Option<String>,
) -> Result<Shown, Error> {
    use crate::delegation::app::{root, with_store};
    match what {
        What::List {
            state,
            dir,
            project,
            hidden,
        } => {
            let dir = dir.map(|dir| resolved(cwd, &dir));
            let (all, project) = with_store(&root(), move |store| {
                let project = project
                    .map(|selector| store.project_named(&selector).map(|p| p.id))
                    .transpose()?;
                Ok((store.numbered_local_issues()?, project))
            })
            .await?;
            let mut listed: Vec<_> = all
                .into_iter()
                .filter(|(_, issue)| issue.hidden == hidden)
                .filter(|(_, issue)| state.is_none_or(|state| issue.state == state))
                .filter(|(_, issue)| dir.as_ref().is_none_or(|dir| issue.dir.starts_with(dir)))
                .filter(|(_, issue)| project.is_none() || issue.project == project)
                .collect();
            // The order they are to be worked in; the sort keeps the order of
            // saving within one priority.
            listed.sort_by_key(|(_, issue)| issue.priority);
            Ok(Shown::Issues(listed))
        }
        What::Show(selector) => {
            let (number, issue) =
                with_store(&root(), move |store| store.local_issue_named(&selector)).await?;
            Ok(Shown::One(number, issue))
        }
        What::Edit {
            selector,
            title,
            body,
            priority,
            after,
        } => {
            let body = body.map(|body| {
                if body == "-" {
                    input.unwrap_or_default()
                } else {
                    body
                }
            });
            let mut kept = None;
            if title.is_some() || body.is_some() {
                kept = Some(
                    crate::local_issues::edit_named(watched, selector.clone(), title, body).await?,
                );
            }
            if priority.is_some() || after.is_some() {
                kept = Some(
                    crate::local_issues::order_named(watched, selector, priority, after).await?,
                );
            }
            let (number, issue) = kept.expect("an edit changes something");
            Ok(Shown::One(number, issue))
        }
        What::Create {
            title,
            body,
            dir,
            project,
            priority,
            after,
        } => {
            let id = tsumugi_model::SessionId::new().to_string();
            // A task's folder is the work host's to choose.
            let dir = match project {
                Some(_) => PathBuf::new(),
                None => resolved(cwd, &dir.unwrap_or_default()),
            };
            let new = NewLocalIssue {
                id,
                dir,
                title,
                body: description(body, input),
                project,
                priority: priority.unwrap_or_default(),
                after,
                bot: None,
            };
            let id = new.id.clone();
            crate::local_issues::create(watched, new)
                .await
                .map_err(|message| Error::new(Code::Invalid, message))?;
            let (number, issue) =
                with_store(&root(), move |store| store.local_issue_named(&id)).await?;
            Ok(Shown::One(number, issue))
        }
        What::Act(action, selector) => {
            let (number, issue) = crate::local_issues::act(watched, &selector, action).await?;
            Ok(Shown::Changed(action, number, issue))
        }
        What::StartTask {
            project,
            title,
            body,
            priority,
            after,
            launch,
        } => {
            let new = NewLocalIssue {
                id: tsumugi_model::SessionId::new().to_string(),
                dir: PathBuf::new(),
                title,
                body: description(body, input),
                project: Some(project),
                priority: priority.unwrap_or_default(),
                after,
                bot: launch.bot,
            };
            let (number, issue) = IssueQueue::local(watched)
                .start_task(new, launch.leader, launch.worker)
                .await?;
            Ok(Shown::Changed(LocalIssueAction::Start, number, issue))
        }
        What::StartSavedTask(selector, launch) => {
            let (number, issue) = IssueQueue::local(watched)
                .start_saved_task(selector, launch)
                .await?;
            Ok(Shown::Changed(LocalIssueAction::Start, number, issue))
        }
        What::AddRepo(selector, alias) => {
            let settings = crate::settings::current();
            let (root, daemon, program) = (
                root(),
                crate::daemon::daemon(),
                crate::work_host::tsumugi_program(),
            );
            let host = crate::starting::Host {
                daemon: &daemon,
                root: &root,
                program: &program,
            };
            let member = crate::projects::add_to_task(host, &settings, selector, alias).await;
            if let Err(error) = crate::local_issues::publish(watched).await {
                tracing::warn!("cannot publish the issues: {error}");
            }
            watched.relist();
            Ok(Shown::Member(member?))
        }
        What::Sync(selector, true) => {
            Ok(Shown::Synced(crate::syncs::start(watched, selector).await?))
        }
        What::Sync(selector, false) => Ok(Shown::Unsynced(
            crate::syncs::stop(watched, selector).await?,
        )),
        What::Try(selector, tries) => {
            let (number, issue) = crate::local_issues::try_as(watched, selector, tries)
                .await
                .map_err(|message| Error::new(Code::Refused, message))?;
            Ok(Shown::One(number, issue))
        }
    }
}

fn description(body: Option<String>, input: Option<String>) -> String {
    match body.as_deref() {
        Some("-") => input.unwrap_or_default(),
        _ => body.unwrap_or_default(),
    }
}

/// `dir` as a directory of this machine, taken from `cwd` when relative.
fn resolved(cwd: &Path, dir: &Path) -> PathBuf {
    let dir = cwd.join(dir);
    tsumugi_sys::fs::canonicalize(&dir).unwrap_or(dir)
}

impl Shown {
    fn render(&self, json: bool, all: &[(u64, LocalIssue)]) -> String {
        let view = |number: u64, issue: &LocalIssue| crate::local_issues::view(number, issue, all);
        if json {
            let result = match self {
                Self::Issues(listed) => {
                    json!({"issues": listed.iter().map(|(n, i)| view(*n, i)).collect::<Vec<_>>()})
                }
                Self::One(number, issue) => json!({"issue": view(*number, issue)}),
                Self::Changed(action, number, issue) => {
                    json!({"issue": view(*number, issue), "deleted": *action == LocalIssueAction::Delete})
                }
                Self::Member(member) => json!({"worktree": crate::projects::member_view(member)}),
                Self::Synced(syncs) => json!({"synced": syncs.iter().map(|s| json!({
                    "repository": s.repository, "alias": s.alias, "worktree": s.worktree, "error": s.error,
                })).collect::<Vec<_>>()}),
                Self::Unsynced(left) => json!({"left": left}),
            };
            return json!({"ok": true, "result": result}).to_string();
        }
        match self {
            Self::Issues(listed) if listed.is_empty() => "No local issues".into(),
            Self::Issues(listed) => listed
                .iter()
                .map(|(number, issue)| line(*number, issue, all))
                .collect::<Vec<_>>()
                .join("\n"),
            Self::One(number, issue) => detail(*number, issue, all),
            Self::Changed(LocalIssueAction::Delete, number, issue) => {
                format!("#{number} deleted  {}", issue.title)
            }
            Self::Changed(_, number, issue) => line(*number, issue, all),
            Self::Member(member) => format!(
                "{}  {}  {}",
                member.alias,
                member.branch,
                member.path.display()
            ),
            Self::Synced(syncs) => syncs
                .iter()
                .map(|s| match &s.error {
                    Some(error) => format!("{}  not synced: {error}", s.alias),
                    None => format!(
                        "{}  {} shows {}",
                        s.alias,
                        s.repository.display(),
                        s.worktree.display()
                    ),
                })
                .collect::<Vec<_>>()
                .join("\n"),
            Self::Unsynced(left) if left.is_empty() => {
                "Every main checkout is back where it was".into()
            }
            Self::Unsynced(left) => left.join("\n"),
        }
    }
}

/// The numbers of the issues `issue` follows that are not finished, as
/// `#1, #2`; none when it waits for nothing.
fn waiting_for(issue: &LocalIssue, all: &[(u64, LocalIssue)]) -> Option<String> {
    let numbers: Vec<String> = issue
        .after
        .iter()
        .filter_map(|id| all.iter().find(|(_, i)| i.id == *id))
        .filter(|(_, followed)| !followed.state.is_finished())
        .map(|(number, _)| format!("#{number}"))
        .collect();
    (!numbers.is_empty()).then(|| numbers.join(", "))
}

fn line(number: u64, issue: &LocalIssue, all: &[(u64, LocalIssue)]) -> String {
    let mut text = format!(
        "#{number}  {:<9}  {}  {}",
        issue.standing(),
        issue.dir.display(),
        issue.title
    );
    if !issue.priority.is_normal() {
        text.push_str(&format!("  [{}]", issue.priority.word()));
    }
    if let Some(waiting) = waiting_for(issue, all) {
        text.push_str(&format!("  waits on {waiting}"));
    }
    text
}

fn detail(number: u64, issue: &LocalIssue, all: &[(u64, LocalIssue)]) -> String {
    let mut text = format!(
        "#{number} {}\nstate: {}\npriority: {}\ndir: {}\nid: {}",
        issue.title,
        issue.standing(),
        issue.priority.word(),
        issue.dir.display(),
        issue.id
    );
    if let Some(waiting) = waiting_for(issue, all) {
        text.push_str(&format!("\nwaits on: {waiting}"));
    }
    if issue.hidden {
        text.push_str("\nhidden: yes");
    }
    if let Some(schedule) = &issue.schedule {
        text.push_str(&format!("\nschedule: {schedule}"));
    }
    if let Some(session) = &issue.session {
        text.push_str(&format!("\nsession: {session}"));
    }
    if let Some(error) = &issue.error {
        text.push_str(&format!("\nerror: {error}"));
    }
    for (member, why) in issue.orphaned() {
        text.push_str(&format!(
            "\nleft behind: {}  {}  ({why})",
            member.alias,
            member.path.display()
        ));
    }
    for attempt in &issue.attempts {
        text.push_str(&format!(
            "\nattempt {}: {:<9}  {}",
            attempt.number,
            attempt.state.word(),
            crate::local_issues::tried_as_word(&attempt.tried_as)
        ));
        if let Some(worktree) = &attempt.worktree {
            text.push_str(&format!("  {}", worktree.display()));
        }
        if let Some(error) = &attempt.error {
            text.push_str(&format!("  ({error})"));
        }
    }
    if !issue.body.is_empty() {
        text.push_str(&format!("\n\n{}", issue.body));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn cli_help_matches_the_parser() {
        HELP.check_examples(
            &[
                "list",
                "show 1",
                "create --title x",
                "edit 1 --title x",
                "start 1",
                "cancel 1",
                "retry 1",
                "close 1",
                "done 1",
                "reopen 1",
                "hide 1",
                "unhide 1",
                "delete 1",
                "add-repo 1 api",
                "sync 1",
                "unsync 1",
            ],
            |args| parse(args).is_some(),
        );
        for action in LocalIssueAction::ALL {
            assert!(HELP.accepts(action.word()));
        }
    }

    fn asked(words: &[&str]) -> Option<What> {
        let args: Vec<String> = words.iter().map(|w| w.to_string()).collect();
        parse(&args).map(|asked| asked.what)
    }

    #[test]
    fn the_command_line_takes_launch_choices_for_a_saved_or_a_new_task() {
        let choices = [
            "--profile",
            "codex",
            "--model",
            "gpt-5",
            "--worker-profile",
            "claude",
            "--worker-model",
            "opus",
            "--bot",
            "Reviewer",
        ];
        let saved = ["start", "7"];
        let new = [
            "start",
            "--project",
            "Shop",
            "--title",
            "Review",
            "--body",
            "-",
            "--priority",
            "high",
            "--after",
            "7",
        ];
        for target in [&saved[..], &new[..]] {
            let mut words = target.to_vec();
            words.extend(choices);
            assert!(asked(&words).is_some(), "{words:?}");
        }
        assert!(asked(&["start", "7", "--worker-model", "opus"]).is_some());
        assert_eq!(
            asked(&["start", "7", "--project", "Shop", "--title", "Review"]),
            None
        );
        assert_eq!(asked(&["start", "--title", "Review"]), None);
        assert_eq!(asked(&["start", "7", "--body", "-"]), None);
    }

    #[test]
    fn the_command_line_refuses_task_launch_options_with_attempts() {
        for option in [
            "--profile",
            "--model",
            "--worker-profile",
            "--worker-model",
            "--bot",
        ] {
            assert_eq!(
                asked(&["start", "7", "--attempt", "codex", option, "value"]),
                None
            );
        }
        assert_eq!(
            asked(&[
                "start",
                "--project",
                "Shop",
                "--title",
                "Review",
                "--attempt",
                "codex"
            ]),
            None
        );
        assert!(asked(&["start", "7", "--attempt", "codex:gpt-5"]).is_some());
    }

    #[test]
    fn edit_names_an_issue_and_requires_at_least_one_field() {
        assert_eq!(
            asked(&["edit", "3", "--title", "New", "--body", "-"]),
            Some(What::Edit {
                selector: "3".into(),
                title: Some("New".into()),
                body: Some("-".into()),
                priority: None,
                after: None,
            })
        );
        assert_eq!(asked(&["edit", "3"]), None);
    }

    #[test]
    fn an_issue_is_created_and_edited_with_a_priority_and_the_issues_it_follows() {
        assert_eq!(
            asked(&[
                "create",
                "--title",
                "Later",
                "--priority",
                "low",
                "--after",
                "2",
                "--after",
                "ab"
            ]),
            Some(What::Create {
                title: "Later".into(),
                body: None,
                dir: None,
                project: None,
                priority: Some(Priority::Low),
                after: vec!["2".into(), "ab".into()],
            })
        );
        assert_eq!(
            asked(&["edit", "3", "--priority", "high"]),
            Some(What::Edit {
                selector: "3".into(),
                title: None,
                body: None,
                priority: Some(Priority::High),
                after: None,
            })
        );
        assert_eq!(
            asked(&["edit", "3", "--after", "none"]),
            Some(What::Edit {
                selector: "3".into(),
                title: None,
                body: None,
                priority: None,
                after: Some(Vec::new()),
            })
        );
        assert_eq!(asked(&["edit", "3", "--priority", "urgent"]), None);
        assert_eq!(
            asked(&["edit", "3", "--priority", "low", "--priority", "high"]),
            None
        );
        assert_eq!(asked(&["list", "--priority", "low"]), None);
    }

    #[test]
    fn a_listing_says_which_priority_an_issue_has_and_what_it_waits_for() {
        let mut first = saved(LocalIssueState::Running);
        first.id = "first".into();
        let mut later = saved(LocalIssueState::Open);
        later.priority = Priority::Low;
        later.after = vec!["first".into(), "gone".into()];
        let all = vec![(1, first), (2, later)];

        let text = Shown::Issues(all.clone()).render(false, &all);
        assert!(
            text.ends_with("#2  open       /project  Fix it  [low]  waits on #1"),
            "{text}"
        );
        let listed: Value =
            serde_json::from_str(&Shown::Issues(all.clone()).render(true, &all)).unwrap();
        let issue = &listed["result"]["issues"][1];
        assert_eq!(
            (&issue["priority"], &issue["after"], &issue["waiting_on"]),
            (
                &Value::from("low"),
                &serde_json::json!([1]),
                &serde_json::json!([1])
            )
        );
        let shown = Shown::One(2, all[1].1.clone()).render(false, &all);
        assert!(
            shown.contains("\npriority: low\n") && shown.contains("\nwaits on: #1"),
            "{shown}"
        );
    }

    #[test]
    fn a_filtered_listing_still_names_the_issue_it_waits_for() {
        let mut first = saved(LocalIssueState::Running);
        first.id = "first".into();
        let mut later = saved(LocalIssueState::Queued);
        later.after = vec![first.id.clone()];
        let all = vec![(1, first), (2, later)];
        let text = Shown::Issues(vec![all[1].clone()]).render(false, &all);
        assert_eq!(text.lines().count(), 1);
        assert!(text.ends_with("waits on #1"), "{text}");
    }

    fn saved(state: LocalIssueState) -> LocalIssue {
        LocalIssue {
            times: Default::default(),
            hidden: false,
            number: 0,
            members: Vec::new(),
            project: None,
            id: "ab12".to_owned() + &"0".repeat(28),
            dir: "/project".into(),
            title: "Fix it".into(),
            body: "Details".into(),
            state,
            record: None,
            session: Some("0f".into()),
            error: Some("It failed".into()),
            schedule: None,
            attempts: Vec::new(),
            priority: Default::default(),
            after: Vec::new(),
            bot: None,
            requester: None,
        }
    }

    #[test]
    fn every_action_names_an_issue_and_nothing_more() {
        for action in LocalIssueAction::ALL {
            assert_eq!(
                asked(&[action.word(), "3"]),
                Some(What::Act(action, "3".into()))
            );
            assert_eq!(asked(&[action.word()]), None);
            assert_eq!(asked(&[action.word(), "3", "4"]), None);
        }
        assert_eq!(asked(&["show", "ab12"]), Some(What::Show("ab12".into())));
    }

    #[test]
    fn start_with_attempts_tries_the_issue_once_for_each_time_one_is_given() {
        let tried = |word: &str| TryAs::parse(word).unwrap();
        assert_eq!(
            asked(&[
                "start",
                "3",
                "--attempt",
                "claude:opus",
                "--attempt",
                "codex"
            ]),
            Some(What::Try(
                "3".into(),
                vec![tried("claude:opus"), tried("codex")]
            ))
        );
        assert_eq!(
            asked(&["start", "--attempt", "codex", "--attempt", "codex", "3"]),
            Some(What::Try("3".into(), vec![tried("codex"), tried("codex")]))
        );
        assert_eq!(asked(&["start", "3", "--attempt", ":opus"]), None);
        assert_eq!(asked(&["retry", "3", "--attempt", "codex"]), None);
    }

    #[test]
    fn a_listing_is_narrowed_by_state_and_directory() {
        assert_eq!(
            asked(&["list", "--state", "failed", "--dir", "api"]),
            Some(What::List {
                state: Some(LocalIssueState::Failed),
                dir: Some("api".into()),
                project: None,
                hidden: false,
            })
        );
        assert_eq!(
            asked(&["list", "--hidden"]),
            Some(What::List {
                state: None,
                dir: None,
                project: None,
                hidden: true,
            })
        );
        assert_eq!(asked(&["list", "--hidden", "--hidden"]), None);
        assert_eq!(asked(&["close", "3", "--hidden"]), None);
        assert_eq!(asked(&["list", "--state", "stuck"]), None);
        assert_eq!(asked(&["list", "extra"]), None);
    }

    #[test]
    fn an_issue_is_created_from_a_title_with_a_description_from_text_or_standard_input() {
        assert_eq!(
            asked(&["create", "--title", "Fix", "--body", "-", "--dir", "."]),
            Some(What::Create {
                title: "Fix".into(),
                body: Some("-".into()),
                dir: Some(".".into()),
                project: None,
                priority: None,
                after: Vec::new(),
            })
        );
        assert_eq!(asked(&["create", "--body", "text"]), None);
    }

    #[test]
    fn a_task_is_given_a_repository_and_synced_by_its_name() {
        assert_eq!(
            asked(&["add-repo", "3", "api"]),
            Some(What::AddRepo("3".into(), "api".into()))
        );
        assert_eq!(asked(&["add-repo", "3"]), None);
        assert_eq!(asked(&["sync", "3"]), Some(What::Sync("3".into(), true)));
        assert_eq!(asked(&["unsync", "3"]), Some(What::Sync("3".into(), false)));
        assert_eq!(asked(&["sync"]), None);
        assert_eq!(asked(&["sync", "3", "4"]), None);
    }

    #[test]
    fn a_task_is_created_in_a_project_instead_of_a_directory() {
        assert_eq!(
            asked(&["create", "--title", "Edit users", "--project", "ec"]),
            Some(What::Create {
                title: "Edit users".into(),
                body: None,
                dir: None,
                project: Some("ec".into()),
                priority: None,
                after: Vec::new(),
            })
        );
        assert_eq!(
            asked(&["create", "--title", "x", "--project", "ec", "--dir", "."]),
            None
        );
        assert_eq!(
            asked(&["list", "--project", "ec"]),
            Some(What::List {
                state: None,
                dir: None,
                project: Some("ec".into()),
                hidden: false,
            })
        );
    }

    #[test]
    fn the_output_format_and_the_instance_come_anywhere_and_an_unknown_option_is_refused() {
        let args: Vec<String> = ["--json", "list", "--instance", "work"]
            .map(String::from)
            .to_vec();
        assert_eq!(parse(&args), None, "the verb comes first");
        let args: Vec<String> = ["list", "--instance", "work", "--json"]
            .map(String::from)
            .to_vec();
        assert!(parse(&args).is_some_and(|asked| asked.json));
        assert_eq!(asked(&["list", "--instance"]), None);
        assert_eq!(asked(&["list", "--verbose"]), None);
        assert_eq!(asked(&["remove", "1"]), None);
        assert_eq!(asked(&[]), None);
    }

    #[test]
    fn issues_are_listed_one_to_a_line_and_shown_with_their_request() {
        let all = vec![(3, saved(LocalIssueState::Failed))];
        assert_eq!(
            Shown::Issues(all.clone()).render(false, &[]),
            "#3  failed     /project  Fix it"
        );
        assert_eq!(Shown::Issues(vec![]).render(false, &[]), "No local issues");
        let shown = Shown::One(3, saved(LocalIssueState::Failed)).render(false, &[]);
        assert!(
            shown
                .starts_with("#3 Fix it\nstate: failed\npriority: normal\ndir: /project\nid: ab12")
        );
        assert!(shown.contains("session: 0f") && shown.contains("error: It failed"));
        assert!(shown.ends_with("\n\nDetails"));
        assert_eq!(
            Shown::Changed(LocalIssueAction::Delete, 3, saved(LocalIssueState::Closed))
                .render(false, &[]),
            "#3 deleted  Fix it"
        );
    }

    fn left_behind(why: &str) -> LocalIssue {
        let mut task = saved(LocalIssueState::Done);
        task.members.push(tsumugi_model::project::TaskMember {
            alias: "api".into(),
            path: "/tasks/t/api".into(),
            branch: "tsumugi/t".into(),
            base: String::new(),
            ready: true,
            error: None,
            kept: Some(why.into()),
        });
        task
    }

    #[test]
    fn a_task_that_left_a_worktree_behind_is_listed_as_unmerged_with_why() {
        let task = left_behind("2 commits not in the main checkout");
        assert_eq!(
            Shown::Issues(vec![(3, task.clone())]).render(false, &[]),
            "#3  done · unmerged worktree  /project  Fix it"
        );
        let shown = Shown::One(3, task).render(false, &[]);
        assert!(shown.contains("state: done · unmerged worktree"), "{shown}");
        assert!(
            shown.contains("left behind: api  /tasks/t/api  (2 commits not in the main checkout)"),
            "{shown}"
        );
    }

    #[test]
    fn a_task_whose_worktree_stayed_for_another_reason_is_listed_as_left_not_unmerged() {
        let task = left_behind("2 changed files");
        assert_eq!(
            Shown::Issues(vec![(3, task.clone())]).render(false, &[]),
            "#3  done · worktree left  /project  Fix it"
        );
        let shown = Shown::One(3, task).render(false, &[]);
        assert!(!shown.contains("unmerged"), "{shown}");
        assert!(
            shown.contains("left behind: api  /tasks/t/api  (2 changed files)"),
            "{shown}"
        );
    }

    #[test]
    fn json_wraps_a_result_the_way_a_scripts_reads_it() {
        let all = vec![(3, saved(LocalIssueState::Waiting))];
        let listed: Value = serde_json::from_str(&Shown::Issues(all).render(true, &[])).unwrap();
        assert_eq!(listed["ok"], true);
        let issue = &listed["result"]["issues"][0];
        assert_eq!(issue["number"], 3);
        assert_eq!(issue["state"], "waiting");
        assert_eq!(issue["dir"], "/project");
        assert_eq!(issue["session"], "0f");
        assert_eq!(issue["body"], "Details");
        let deleted: Value = serde_json::from_str(
            &Shown::Changed(LocalIssueAction::Delete, 3, saved(LocalIssueState::Closed))
                .render(true, &[]),
        )
        .unwrap();
        assert_eq!(deleted["result"]["deleted"], true);
    }
}
