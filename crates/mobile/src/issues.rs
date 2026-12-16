//! The issues and tasks the phone shows, grouped under what they belong to,
//! the overview of how the machine stands, and the issues the phone saves.
//! All of it is made from the work the phone already holds.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use tsumugi_core::tone;
use tsumugi_model::github::{LinkedPull, PullStage};
use tsumugi_model::project::{Project, task_title};
use tsumugi_model::{LocalIssue, LocalIssueState, NewLocalIssue, Priority, Rest, SessionId, State};
use tsumugi_protocol::WorkSnapshot;

use crate::pull_comments::PullFeedbackSummary;
use crate::tone::{MobileStatusTone, capitalized, pull_stage_word};
use crate::{PromptFile, PromptImage};

/// What a group of issues belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum GroupKind {
    /// A project, whose issues are its tasks.
    Project,
    /// A repository or a directory on the work machine.
    Directory,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct IssueEntry {
    /// The number a person names the issue by; 0 when the work host sends
    /// none.
    pub number: u64,
    pub id: String,
    pub title: String,
    pub body: String,
    /// `open`, `queued`, `running` and the others, in one word.
    pub state: String,
    /// The state with how it ended, such as `done · unmerged`.
    pub standing: String,
    /// The standing as a badge says it: `Done · unmerged`.
    pub label: String,
    /// The tone of the standing: work left unmerged calls for a look.
    pub tone: MobileStatusTone,
    /// `high`, `normal` or `low`.
    pub priority: String,
    /// The numbers of the issues it follows that are not finished.
    pub waiting_on: Vec<u64>,
    pub error: Option<String>,
    /// What the session that queued the task is called; none for a task the
    /// user started, which says nothing of the kind.
    pub requested_by: Option<String>,
    pub consumption: Option<crate::consumption::Consumption>,
    pub pull_requests: Vec<PullRequest>,
    /// The folder of a project's task, which merge readiness is asked for;
    /// none for an issue of a directory.
    pub folder: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PullRequest {
    pub repository: String,
    pub number: u64,
    pub title: String,
    pub url: String,
    /// The stage as a row says it: `Review requested`, or `Open (last known)`.
    pub stage: String,
    /// The tone of the stage; a stage the host could not read rests.
    pub tone: MobileStatusTone,
}

impl From<&LinkedPull> for PullRequest {
    fn from(link: &LinkedPull) -> Self {
        let word = link.stage.map_or("Unavailable", pull_stage_word);
        let stage = if link.stale && link.stage.is_some() {
            format!("{word} (last known)")
        } else {
            word.into()
        };
        Self {
            repository: link.key.repository.clone(),
            number: link.key.number,
            title: link.title.clone(),
            url: link.url.clone(),
            stage,
            tone: link.stage.map_or(MobileStatusTone::Idle, |stage| {
                tone::pull_stage(stage).into()
            }),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct IssueGroup {
    pub kind: GroupKind,
    /// The project's id, or the repository's or directory's path.
    pub key: String,
    pub name: String,
    pub project: Option<String>,
    pub directory: Option<String>,
    pub archived: bool,
    /// Whether an issue can be added to the group.
    pub can_add: bool,
    pub issues: Vec<IssueEntry>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct SessionCounts {
    pub starting: u32,
    pub working: u32,
    pub background: u32,
    pub waiting: u32,
    /// Idle, including a turn that ended with a report: no session counts as
    /// done, which is green only for an issue or a task.
    pub idle: u32,
    /// Failed, or its program exited.
    pub failed: u32,
    /// Asleep: hibernated.
    pub resting: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct IssueCounts {
    pub open: u32,
    pub queued: u32,
    pub running: u32,
    pub waiting: u32,
    pub done: u32,
    pub failed: u32,
    /// Closed or cancelled.
    pub closed: u32,
}

impl IssueCounts {
    fn add(&mut self, state: LocalIssueState) {
        let count = match state {
            LocalIssueState::Open => &mut self.open,
            LocalIssueState::Queued => &mut self.queued,
            LocalIssueState::Starting | LocalIssueState::Running => &mut self.running,
            LocalIssueState::Waiting => &mut self.waiting,
            LocalIssueState::Done => &mut self.done,
            LocalIssueState::Failed => &mut self.failed,
            LocalIssueState::Closed | LocalIssueState::Cancelled => &mut self.closed,
        };
        *count += 1;
    }
}

/// A session that needs the user.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct NeedsYou {
    pub session: String,
    pub name: String,
    pub workspace: String,
    pub reason: String,
    /// Attention for a dialog or a reply it waits on, error for one that failed.
    pub tone: MobileStatusTone,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ProjectStatus {
    pub id: String,
    pub name: String,
    pub archived: bool,
    pub tasks: IssueCounts,
    /// The tasks running or waiting.
    pub active: Vec<IssueEntry>,
}

/// How the machine stands, as the desktop's totals and board say it.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct Overview {
    pub sessions: SessionCounts,
    pub needs_you: Vec<NeedsYou>,
    pub projects: Vec<ProjectStatus>,
    /// The issues of directories and repositories.
    pub issues: IssueCounts,
    /// None when the host does not send linked pull requests.
    pub awaiting_review: Option<Vec<PullRequest>>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct Board {
    pub groups: Vec<IssueGroup>,
    /// Details available by reference for issues taken off the lists.
    pub hidden_groups: Vec<IssueGroup>,
    pub overview: Overview,
    /// None when the work host does not share its pull request inbox.
    pub pull_feedback: Option<Vec<PullFeedbackSummary>>,
}

/// What an issue is saved for.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum IssueTarget {
    Project { id: String },
    Directory { path: String },
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct NewIssue {
    /// Chosen once for the issue, so that asking again saves it once. See
    /// [`new_issue_id`].
    pub id: String,
    pub target: IssueTarget,
    pub title: String,
    pub body: String,
    /// Kept on the work machine before the issue is saved, and named below
    /// its request.
    pub images: Vec<PromptImage>,
    /// Kept to outlast the issue's request, and named below it after the
    /// images.
    pub files: Vec<PromptFile>,
}

/// New words for an issue that is still open.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct IssueChange {
    /// The issue's id, as the board lists it.
    pub id: String,
    pub title: String,
    pub body: String,
    /// Kept on the work machine before the words are changed, and named
    /// below them.
    pub images: Vec<PromptImage>,
    /// Kept to outlast the issue's request, and named below the words after
    /// the images.
    pub files: Vec<PromptFile>,
}

/// An id for an issue about to be saved.
#[uniffi::export]
pub fn new_issue_id() -> String {
    SessionId::new().to_string()
}

/// What the state menu of an issue can move it to. Each is the work host's own
/// action, which refuses it in a state it does not allow.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum IssueMove {
    /// Mark it done: its work was finished.
    Done,
    /// Close it: it was given up.
    Close,
    /// Make it open again.
    Reopen,
    /// Take it back from the queue.
    Cancel,
}

/// What the state menu offers for an issue in `state`, one of its words: only
/// what can be done to it as it stands, and nothing while it is at work. The
/// phone never starts an issue.
#[uniffi::export]
pub fn issue_moves(state: String) -> Vec<IssueMove> {
    match state.as_str() {
        "open" | "failed" | "cancelled" => vec![IssueMove::Done, IssueMove::Close],
        "done" | "closed" => vec![IssueMove::Reopen],
        "queued" => vec![IssueMove::Cancel],
        _ => Vec::new(),
    }
}

/// The priority an issue is given, in the work host's own three.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum IssuePriority {
    High,
    Normal,
    Low,
}

impl From<IssuePriority> for Priority {
    fn from(priority: IssuePriority) -> Self {
        match priority {
            IssuePriority::High => Self::High,
            IssuePriority::Normal => Self::Normal,
            IssuePriority::Low => Self::Low,
        }
    }
}

/// Whether an issue in `state`, one of its words, can be taken off the lists:
/// any but one at work. An unknown word cannot.
#[uniffi::export]
pub fn issue_can_hide(state: String) -> bool {
    LocalIssueState::parse(&state).is_some_and(LocalIssueState::can_hide)
}

/// The most characters a project's task title takes.
#[uniffi::export]
pub fn max_task_title_chars() -> u32 {
    tsumugi_model::project::TASK_TITLE_CHARS as u32
}

impl NewIssue {
    /// What the work host is asked to save, once the group it is for is one
    /// of `board`'s and takes it.
    pub fn request(&self, board: &Board) -> Result<NewLocalIssue, String> {
        if self.id.parse::<SessionId>().is_err() {
            return Err("The issue has no id of its own".into());
        }
        let title = self.title.trim();
        if title.is_empty() {
            return Err("The issue needs a title".into());
        }
        if title.len() > 256 || self.body.len() > 65536 {
            return Err("The title or the request is too long".into());
        }
        let (project, dir) = match &self.target {
            IssueTarget::Project { id } => {
                if task_title(title).is_none() {
                    return Err(format!(
                        "A task's title is 1–{} characters; say the rest in its request",
                        tsumugi_model::project::TASK_TITLE_CHARS
                    ));
                }
                (Some(id.clone()), PathBuf::new())
            }
            IssueTarget::Directory { path } => (None, PathBuf::from(path)),
        };
        if !board.takes(&self.target) {
            return Err("The group no longer takes an issue".into());
        }
        Ok(NewLocalIssue {
            id: self.id.clone(),
            dir,
            title: title.into(),
            body: self.body.clone(),
            project,
            priority: Priority::Normal,
            after: Vec::new(),
            bot: None,
        })
    }
}

impl IssueChange {
    /// The title the work host is asked to set, once `board` lists the issue
    /// and it is still open.
    pub fn request(&self, board: &Board) -> Result<String, String> {
        let Some((group, _)) = board.open_issue(&self.id) else {
            return Err("The issue is not open any more".into());
        };
        let title = self.title.trim();
        if title.is_empty() {
            return Err("The issue needs a title".into());
        }
        if title.len() > 256 || self.body.len() > 65536 {
            return Err("The title or the request is too long".into());
        }
        if group.kind == GroupKind::Project && task_title(title).is_none() {
            return Err(format!(
                "A task's title is 1–{} characters; say the rest in its request",
                tsumugi_model::project::TASK_TITLE_CHARS
            ));
        }
        Ok(title.into())
    }
}

impl Board {
    /// The issue `id` and its group, while it is open.
    pub(crate) fn open_issue(&self, id: &str) -> Option<(&IssueGroup, &IssueEntry)> {
        self.groups.iter().find_map(|group| {
            group
                .issues
                .iter()
                .find(|issue| issue.id == id && issue.state == "open")
                .map(|issue| (group, issue))
        })
    }

    /// The issue `id`, while it is listed and not at work, which is when it
    /// can be taken off the list.
    pub(crate) fn takeable_off(&self, id: &str) -> Option<&IssueEntry> {
        self.groups
            .iter()
            .flat_map(|group| group.issues.iter())
            .find(|issue| issue.id == id && issue_can_hide(issue.state.clone()))
    }

    /// The issue `id`, while it is listed, which is when its priority can be
    /// changed in any state.
    pub(crate) fn orderable(&self, id: &str) -> Option<&IssueEntry> {
        self.groups
            .iter()
            .flat_map(|group| group.issues.iter())
            .find(|issue| issue.id == id)
    }

    /// The issue `id`, while it is listed and its state offers `to`.
    pub(crate) fn movable(&self, id: &str, to: IssueMove) -> Option<&IssueEntry> {
        self.groups
            .iter()
            .flat_map(|group| group.issues.iter())
            .find(|issue| issue.id == id && issue_moves(issue.state.clone()).contains(&to))
    }

    /// Whether one of the groups shown takes an issue for `target`.
    pub(crate) fn takes(&self, target: &IssueTarget) -> bool {
        self.groups.iter().any(|group| {
            group.can_add
                && match target {
                    IssueTarget::Project { id } => group.project.as_ref() == Some(id),
                    IssueTarget::Directory { path } => group.directory.as_ref() == Some(path),
                }
        })
    }
}

pub fn board(work: &WorkSnapshot, reads_linked_pulls: bool, reads_pull_feedback: bool) -> Board {
    let mut overview = overview(work);
    overview.awaiting_review = reads_linked_pulls.then(|| {
        work.tree
            .local_issues
            .iter()
            .filter(|issue| !issue.hidden)
            .filter_map(|issue| work.tree.linked_pulls.get(&issue.id))
            .flatten()
            .filter(|pull| pull.stage.is_some_and(PullStage::awaits_review))
            .map(|pull| (&pull.key, PullRequest::from(pull)))
            .collect::<BTreeMap<_, _>>()
            .into_values()
            .collect()
    });
    Board {
        groups: groups(work, false),
        hidden_groups: groups(work, true),
        overview,
        pull_feedback: reads_pull_feedback.then(|| {
            work.pull_request_inbox
                .iter()
                .map(PullFeedbackSummary::from)
                .collect()
        }),
    }
}

fn entry(work: &WorkSnapshot, issue: &LocalIssue) -> IssueEntry {
    IssueEntry {
        number: issue.number,
        id: issue.id.clone(),
        title: issue.title.clone(),
        body: issue.body.clone(),
        state: issue.state.word().into(),
        standing: issue.standing().into(),
        label: capitalized(issue.standing()),
        tone: tone::local_issue(issue).into(),
        priority: issue.priority.word().into(),
        waiting_on: issue
            .waiting_on(&work.tree.local_issues)
            .into_iter()
            .map(|waited| waited.number)
            .collect(),
        error: issue.error.clone(),
        requested_by: issue.requester.as_ref().map(|r| r.name.clone()),
        consumption: work
            .details
            .task_usage
            .get(&issue.id)
            .map(crate::consumption::Consumption::task),
        pull_requests: work
            .tree
            .linked_pulls
            .get(&issue.id)
            .into_iter()
            .flatten()
            .map(PullRequest::from)
            .collect(),
        folder: issue
            .project
            .is_some()
            .then(|| issue.dir.to_string_lossy().into_owned()),
    }
}

/// The issues by how soon they are to be worked, in the order saved within
/// one priority.
fn ordered<'a>(
    work: &'a WorkSnapshot,
    mut issues: Vec<&'a LocalIssue>,
) -> impl Iterator<Item = IssueEntry> + 'a {
    issues.sort_by_key(|issue| issue.priority);
    issues.into_iter().map(|issue| entry(work, issue))
}

fn groups(work: &WorkSnapshot, hidden: bool) -> Vec<IssueGroup> {
    let issues: Vec<_> = work
        .tree
        .local_issues
        .iter()
        .filter(|issue| issue.hidden == hidden)
        .collect();
    if hidden && issues.is_empty() {
        return Vec::new();
    }
    let mut groups: Vec<IssueGroup> = Vec::new();
    for project in &work.tree.projects {
        let tasks: Vec<_> = issues
            .iter()
            .copied()
            .filter(|issue| issue.project.as_deref() == Some(&project.id))
            .collect();
        if (project.archived || hidden) && tasks.is_empty() {
            continue;
        }
        groups.push(project_group(work, project, tasks));
    }
    // Tasks of a project the host no longer lists keep a group of their own.
    let mut orphans: BTreeMap<&str, Vec<&LocalIssue>> = BTreeMap::new();
    for &issue in &issues {
        if let Some(id) = issue.project.as_deref()
            && !work.tree.projects.iter().any(|project| project.id == id)
        {
            orphans.entry(id).or_default().push(issue);
        }
    }
    for (id, tasks) in orphans {
        groups.push(IssueGroup {
            kind: GroupKind::Project,
            key: id.into(),
            name: "Removed project".into(),
            project: Some(id.into()),
            directory: None,
            archived: true,
            can_add: false,
            issues: ordered(work, tasks).collect(),
        });
    }

    let workspaces: Vec<_> = work
        .tree
        .listed
        .iter()
        .flat_map(|listed| listed.tree.workspaces.iter())
        .filter(|workspace| !workspace.scratch && !kept_by_a_project(work, &workspace.root))
        .collect();
    let mut directories: BTreeMap<PathBuf, (String, Vec<&LocalIssue>)> = workspaces
        .iter()
        .filter(|_| !hidden)
        .map(|workspace| (workspace.root.clone(), (workspace.name.clone(), Vec::new())))
        .collect();
    for issue in issues.into_iter().filter(|issue| issue.project.is_none()) {
        let home = workspaces
            .iter()
            .filter(|workspace| {
                workspace.root == issue.dir
                    || workspace
                        .worktrees
                        .iter()
                        .any(|node| issue.dir.starts_with(&node.worktree.path))
                    || issue.dir.starts_with(&workspace.root)
            })
            .max_by_key(|workspace| workspace.root.components().count())
            .map(|workspace| workspace.root.clone())
            .unwrap_or_else(|| issue.dir.clone());
        directories
            .entry(home)
            .or_insert_with_key(|dir| {
                let name = workspaces
                    .iter()
                    .find(|workspace| workspace.root == *dir)
                    .map_or_else(|| named(dir), |workspace| workspace.name.clone());
                (name, Vec::new())
            })
            .1
            .push(issue);
    }
    let mut directories: Vec<_> = directories.into_iter().collect();
    directories.sort_by(|(a, (a_name, _)), (b, (b_name, _))| (a_name, a).cmp(&(b_name, b)));
    for (dir, (name, issues)) in directories {
        let path = dir.to_string_lossy().into_owned();
        groups.push(IssueGroup {
            kind: GroupKind::Directory,
            key: path.clone(),
            name,
            project: None,
            directory: Some(path),
            archived: false,
            can_add: true,
            issues: ordered(work, issues).collect(),
        });
    }
    groups
}

/// Whether `root` lies in a folder the work host keeps for a project, as
/// its tasks' folders and its bots' homes do: listed under the project and
/// its bots, never as a repository of its own.
fn kept_by_a_project(work: &WorkSnapshot, root: &Path) -> bool {
    work.tree
        .projects
        .iter()
        .any(|project| !project.folder.as_os_str().is_empty() && root.starts_with(&project.folder))
}

fn project_group(work: &WorkSnapshot, project: &Project, tasks: Vec<&LocalIssue>) -> IssueGroup {
    IssueGroup {
        kind: GroupKind::Project,
        key: project.id.clone(),
        name: project.name.clone(),
        project: Some(project.id.clone()),
        directory: None,
        archived: project.archived,
        can_add: !project.archived,
        issues: ordered(work, tasks).collect(),
    }
}

/// A directory outside any workspace, by its last part.
fn named(dir: &Path) -> String {
    dir.file_name()
        .map_or_else(|| dir.to_string_lossy(), |name| name.to_string_lossy())
        .into_owned()
}

fn overview(work: &WorkSnapshot) -> Overview {
    let mut overview = Overview::default();
    if let Some(listed) = &work.tree.listed {
        for (workspace, session) in listed.tree.sessions() {
            let counts = &mut overview.sessions;
            match session.rest {
                Some(Rest::Hibernated) => {
                    counts.resting += 1;
                    continue;
                }
                // Its program exited: red as a failed session is, though it
                // asks nothing of the user.
                Some(Rest::Exited) => {
                    counts.failed += 1;
                    continue;
                }
                None => {}
            }
            let (reason, tone) = match &session.state {
                State::Starting => {
                    counts.starting += 1;
                    continue;
                }
                State::Working => {
                    counts.working += 1;
                    continue;
                }
                State::Background => {
                    counts.background += 1;
                    continue;
                }
                State::Waiting(wait) => {
                    counts.waiting += 1;
                    (wait.to_string(), MobileStatusTone::Attention)
                }
                State::Idle | State::Awaiting => {
                    counts.idle += 1;
                    continue;
                }
                State::Done => {
                    let judged = work.tree.replies.as_ref().map(|r| r.contains(&session.id));
                    // A turn that ended with a report waits for no reply, and
                    // a worker's is reported to the session that opened it, not
                    // to the user: the session stands idle, as its badge says.
                    let asks = crate::sessions::waits_for_reply(&session.state, judged)
                        && work.tree.waits.contains_key(&session.id)
                        && listed.tree.opener(session).is_none();
                    if !asks {
                        counts.idle += 1;
                        continue;
                    }
                    counts.waiting += 1;
                    (
                        "waits for your reply".to_owned(),
                        MobileStatusTone::Attention,
                    )
                }
                State::Failed => {
                    counts.failed += 1;
                    ("failed".into(), MobileStatusTone::Error)
                }
            };
            overview.needs_you.push(NeedsYou {
                session: session.id.clone(),
                name: session.name.clone(),
                workspace: workspace.into(),
                reason,
                tone,
            });
        }
    }
    for project in &work.tree.projects {
        let mut status = ProjectStatus {
            id: project.id.clone(),
            name: project.name.clone(),
            archived: project.archived,
            tasks: IssueCounts::default(),
            active: Vec::new(),
        };
        let tasks = work
            .tree
            .local_issues
            .iter()
            .filter(|issue| !issue.hidden && issue.project.as_deref() == Some(&project.id));
        let mut active = Vec::new();
        for task in tasks {
            status.tasks.add(task.state);
            if matches!(
                task.state,
                LocalIssueState::Starting | LocalIssueState::Running | LocalIssueState::Waiting
            ) {
                active.push(task);
            }
        }
        if project.archived && active.is_empty() {
            continue;
        }
        status.active = ordered(work, active).collect();
        overview.projects.push(status);
    }
    for issue in work
        .tree
        .local_issues
        .iter()
        .filter(|issue| !issue.hidden && issue.project.is_none())
    {
        overview.issues.add(issue.state);
    }
    overview
}

#[cfg(test)]
mod tests {
    use super::*;

    fn board(work: &WorkSnapshot) -> Board {
        super::board(work, true, true)
    }
    use tsumugi_model::Rest;
    use tsumugi_model::testing::{project, session};
    use tsumugi_model::{Tree, Wait, WorkspaceNode, Worktree, WorktreeNode};
    use tsumugi_protocol::testing::snapshot;
    use tsumugi_protocol::{Listed, WorkSnapshot};

    fn issue(
        id: &str,
        dir: &str,
        project: Option<&str>,
        state: LocalIssueState,
        priority: Priority,
    ) -> LocalIssue {
        LocalIssue {
            hidden: false,
            id: id.into(),
            number: 0,
            dir: dir.into(),
            title: format!("Title of {id}"),
            body: String::new(),
            state,
            record: None,
            session: None,
            error: None,
            schedule: None,
            attempts: Vec::new(),
            project: project.map(Into::into),
            members: Vec::new(),
            priority,
            after: Vec::new(),
            bot: None,
            requester: None,
        }
    }

    #[test]
    fn task_details_carry_only_the_consumption_the_work_host_read() {
        let task = issue(
            "t",
            "/tasks/t",
            Some("api"),
            LocalIssueState::Running,
            Priority::Normal,
        );
        let mut work = WorkSnapshot::default();
        assert!(entry(&work, &task).consumption.is_none());
        work.details.task_usage.insert(
            "t".into(),
            tsumugi_model::TaskUsage {
                tokens: None,
                estimated_cost: None,
                without_tokens: 1,
                unpriced: 0,
            },
        );
        let seen = entry(&work, &task).consumption.unwrap();
        assert_eq!(seen.without_tokens, 1);
        assert_eq!(seen.unpriced, 0);
        assert!(seen.tokens.is_none());
        assert!(seen.estimated_cost.is_none());
    }

    #[test]
    fn a_project_task_names_its_folder_for_readiness_and_a_directory_issue_has_none() {
        let work = WorkSnapshot::default();
        let task = issue(
            "t",
            "/data/projects/api/tasks/t",
            Some("api"),
            LocalIssueState::Done,
            Priority::Normal,
        );
        assert_eq!(
            entry(&work, &task).folder.as_deref(),
            Some("/data/projects/api/tasks/t")
        );
        let plain = issue(
            "d",
            "/code/api",
            None,
            LocalIssueState::Open,
            Priority::Normal,
        );
        assert_eq!(entry(&work, &plain).folder, None);
    }

    fn workspace(root: &str, name: &str, scratch: bool) -> WorkspaceNode {
        WorkspaceNode {
            root: root.into(),
            name: name.into(),
            git: true,
            scratch,
            branch: None,
            worktrees: vec![WorktreeNode {
                worktree: Worktree {
                    path: root.into(),
                    repo: root.into(),
                    branch: None,
                },
                sessions: Vec::new(),
                terminals: Vec::new(),
            }],
        }
    }

    /// The work with `issues`, each given the number `numbered` names by its id.
    fn work(mut issues: Vec<LocalIssue>, numbered: &[(&str, u64)]) -> WorkSnapshot {
        for issue in &mut issues {
            issue.number = numbered
                .iter()
                .find_map(|(id, n)| (*id == issue.id).then_some(*n))
                .unwrap_or(0);
        }
        snapshot()
            .with(|work| {
                work.tree.local_issues = issues;
                work.tree.projects = vec![
                    project("api", "API").build(),
                    project("web", "Web").build(),
                    project("old", "Old").archived().build(),
                    project("shelved", "Shelved").archived().build(),
                ];
                work.tree.listed = Some(Box::new(Listed {
                    tree: Tree {
                        workspaces: vec![
                            workspace("/code/tsumugi", "tsumugi", false),
                            workspace("/scratch", "scratch", true),
                        ],
                    },
                    ..Listed::default()
                }));
            })
            .build()
    }

    #[test]
    fn a_hidden_done_issue_keeps_its_details_for_references() {
        let mut hidden = issue("old", "/old", None, LocalIssueState::Done, Priority::Normal);
        hidden.hidden = true;
        hidden.body = "Kept for later readers".into();
        let board = board(&work(vec![hidden], &[("old", 19)]));

        assert!(board.groups.iter().all(|group| group.issues.is_empty()));
        let archived = &board.hidden_groups[0].issues[0];
        assert_eq!(archived.number, 19);
        assert_eq!(archived.state, "done");
        assert_eq!(archived.body, "Kept for later readers");
    }

    #[test]
    fn a_pull_request_is_worded_in_title_case_and_toned_by_how_far_it_got() {
        use tsumugi_model::github::{LinkedPull, PullKey, PullStage::*};
        let link = |stage, stale| LinkedPull {
            key: PullKey {
                repository: "org/repo".into(),
                number: 1,
            },
            title: "Pull".into(),
            url: "https://github.com/org/repo/pull/1".into(),
            stage,
            stale,
        };
        let shown = |stage, stale| {
            let pull = PullRequest::from(&link(stage, stale));
            (pull.stage, pull.tone)
        };
        use MobileStatusTone::*;
        assert_eq!(shown(Some(Open), false), ("Open".into(), Working));
        assert_eq!(shown(Some(Draft), false), ("Draft".into(), Idle));
        assert_eq!(
            shown(Some(ReviewRequested), false),
            ("Review requested".into(), Attention)
        );
        assert_eq!(
            shown(Some(ChangesRequested), false),
            ("Changes requested".into(), Error)
        );
        assert_eq!(shown(Some(Approved), false), ("Approved".into(), Done));
        assert_eq!(shown(Some(Merged), false), ("Merged".into(), Done));
        assert_eq!(shown(Some(Closed), false), ("Closed".into(), Idle));
        assert_eq!(
            shown(Some(Open), true),
            ("Open (last known)".into(), Working)
        );
        assert_eq!(shown(None, true), ("Unavailable".into(), Idle));
    }

    #[test]
    fn an_issue_is_toned_and_labelled_by_how_it_stands_and_unmerged_work_calls_for_a_look() {
        use LocalIssueState as S;
        use MobileStatusTone as T;
        let work = WorkSnapshot::default();
        let shown = |state| {
            let task = issue("t", "/tasks/t", Some("api"), state, Priority::Normal);
            let entry = entry(&work, &task);
            (entry.label, entry.tone)
        };
        assert_eq!(shown(S::Open), ("Open".into(), T::Idle));
        assert_eq!(shown(S::Queued), ("Queued".into(), T::Working));
        assert_eq!(shown(S::Running), ("Running".into(), T::Working));
        assert_eq!(shown(S::Waiting), ("Waiting".into(), T::Attention));
        assert_eq!(shown(S::Done), ("Done".into(), T::Done));
        assert_eq!(shown(S::Failed), ("Failed".into(), T::Error));
        assert_eq!(shown(S::Closed), ("Closed".into(), T::Idle));
        assert_eq!(shown(S::Cancelled), ("Cancelled".into(), T::Idle));

        let mut unmerged = issue("u", "/tasks/u", Some("api"), S::Done, Priority::Normal);
        unmerged.members = vec![tsumugi_model::project::TaskMember {
            alias: "r".into(),
            path: "/tasks/u/r".into(),
            branch: "tsumugi/r".into(),
            base: String::new(),
            ready: true,
            error: None,
            kept: Some("2 commits not in the main checkout".into()),
        }];
        let entry = entry(&work, &unmerged);
        assert_eq!(entry.state, "done");
        assert_eq!(entry.label, "Done · unmerged");
        assert_eq!(entry.tone, T::Attention);
        unmerged.state = S::Failed;
        assert_eq!(super::entry(&work, &unmerged).tone, T::Error);
    }

    #[test]
    fn overview_lists_each_visible_pull_awaiting_review_once_and_issues_keep_other_stages() {
        use tsumugi_model::github::{LinkedPull, PullKey, PullStage::*};
        let entry = |id| {
            issue(
                id,
                "/code/tsumugi",
                None,
                LocalIssueState::Done,
                Priority::Normal,
            )
        };
        let mut hidden = entry("hidden");
        hidden.hidden = true;
        let mut work = work(vec![entry("first"), entry("second"), hidden], &[]);
        let link = |number, stage| LinkedPull {
            key: PullKey {
                repository: "org/repo".into(),
                number,
            },
            title: format!("Pull request {number}"),
            url: format!("https://github.com/org/repo/pull/{number}"),
            stage,
            stale: false,
        };
        work.tree.linked_pulls = BTreeMap::from([
            (
                "first".into(),
                vec![
                    link(1, Some(Draft)),
                    link(2, Some(Open)),
                    link(3, Some(ReviewRequested)),
                    link(4, Some(Approved)),
                ],
            ),
            (
                "second".into(),
                vec![
                    link(1, Some(Draft)),
                    link(5, Some(ChangesRequested)),
                    link(6, Some(Merged)),
                    link(7, Some(Closed)),
                    link(8, None),
                ],
            ),
            ("hidden".into(), vec![link(9, Some(Draft))]),
        ]);
        let projected = super::board(&work, true, false);
        assert!(projected.pull_feedback.is_none());
        let overview = projected.overview.awaiting_review.unwrap();
        assert_eq!(
            overview.iter().map(|pull| pull.number).collect::<Vec<_>>(),
            [1, 2, 3]
        );
        assert_eq!(overview[0].url, work.tree.linked_pulls["first"][0].url);
        let second = projected
            .groups
            .iter()
            .flat_map(|group| &group.issues)
            .find(|issue| issue.id == "second")
            .unwrap();
        assert_eq!(
            second
                .pull_requests
                .iter()
                .map(|pull| pull.number)
                .collect::<Vec<_>>(),
            [1, 5, 6, 7, 8]
        );
        work.tree.linked_pulls.clear();
        let legacy = super::board(&work, false, false);
        assert_eq!(legacy.overview.awaiting_review, None);
        assert!(
            legacy
                .groups
                .iter()
                .flat_map(|group| &group.issues)
                .all(|issue| issue.pull_requests.is_empty())
        );
    }

    #[test]
    fn the_state_menu_offers_only_what_can_be_done_to_an_issue_as_it_stands() {
        use IssueMove::*;
        let cases: &[(&str, &[IssueMove])] = &[
            ("open", &[Done, Close]),
            ("failed", &[Done, Close]),
            ("cancelled", &[Done, Close]),
            ("done", &[Reopen]),
            ("closed", &[Reopen]),
            ("queued", &[Cancel]),
            ("starting", &[]),
            ("running", &[]),
            ("waiting", &[]),
            ("unheard-of", &[]),
        ];
        for (state, moves) in cases {
            assert_eq!(issue_moves((*state).into()), *moves, "{state}");
        }
    }

    #[test]
    fn an_issue_is_moved_only_while_it_is_listed_and_the_move_is_one_its_state_offers() {
        let work = work(
            vec![
                issue(
                    "o",
                    "/code/a",
                    None,
                    LocalIssueState::Open,
                    Priority::Normal,
                ),
                issue(
                    "r",
                    "/code/a",
                    None,
                    LocalIssueState::Running,
                    Priority::Normal,
                ),
            ],
            &[("o", 1), ("r", 2)],
        );
        let board = board(&work);
        assert!(board.movable("o", IssueMove::Done).is_some());
        assert!(board.movable("o", IssueMove::Reopen).is_none());
        assert!(board.movable("r", IssueMove::Close).is_none());
        assert!(board.movable("missing", IssueMove::Close).is_none());
    }

    #[test]
    fn an_issue_can_be_taken_off_in_every_state_but_one_at_work() {
        for state in LocalIssueState::ALL {
            assert_eq!(
                issue_can_hide(state.word().into()),
                state.can_hide(),
                "{state:?}"
            );
        }
        assert!(!issue_can_hide("unheard-of".into()));
    }

    #[test]
    fn a_priority_is_the_models_and_is_ordered_while_the_issue_is_listed_in_any_state() {
        assert_eq!(Priority::from(IssuePriority::High), Priority::High);
        assert_eq!(Priority::from(IssuePriority::Normal), Priority::Normal);
        assert_eq!(Priority::from(IssuePriority::Low), Priority::Low);
        let mut off = issue(
            "off",
            "/code/a",
            None,
            LocalIssueState::Open,
            Priority::Normal,
        );
        off.hidden = true;
        let work = work(
            vec![
                issue(
                    "r",
                    "/code/a",
                    None,
                    LocalIssueState::Running,
                    Priority::Normal,
                ),
                issue("d", "/code/a", None, LocalIssueState::Done, Priority::Low),
                off,
            ],
            &[("r", 1), ("d", 2), ("off", 3)],
        );
        let board = board(&work);
        assert!(board.orderable("r").is_some());
        assert!(board.orderable("d").is_some());
        assert!(board.orderable("off").is_none(), "hidden");
        assert!(board.orderable("missing").is_none());
    }

    #[test]
    fn an_issue_taken_off_is_listed_and_counted_nowhere_and_still_holds_back_what_follows_it() {
        let mut off = issue(
            "off",
            "/code/tsumugi",
            None,
            LocalIssueState::Open,
            Priority::Normal,
        );
        off.hidden = true;
        let mut off_task = issue(
            "off-task",
            "/t/off",
            Some("api"),
            LocalIssueState::Done,
            Priority::Normal,
        );
        off_task.hidden = true;
        let on_task = issue(
            "on-task",
            "/t/on",
            Some("api"),
            LocalIssueState::Done,
            Priority::Normal,
        );
        let mut after = issue(
            "after",
            "/code/tsumugi",
            None,
            LocalIssueState::Open,
            Priority::Normal,
        );
        after.after = vec!["off".into()];
        let work = work(
            vec![off, off_task, on_task, after],
            &[("off", 1), ("off-task", 2), ("on-task", 3), ("after", 4)],
        );
        let board = board(&work);
        let ids: Vec<&str> = board
            .groups
            .iter()
            .flat_map(|group| group.issues.iter().map(|issue| issue.id.as_str()))
            .collect();
        assert_eq!(ids, ["on-task", "after"]);
        let after = board
            .groups
            .iter()
            .flat_map(|group| &group.issues)
            .find(|issue| issue.id == "after")
            .unwrap();
        assert_eq!(after.waiting_on, [1], "the one it follows is not done");
        assert_eq!(board.overview.issues.open, 1);
        let api = board
            .overview
            .projects
            .iter()
            .find(|p| p.id == "api")
            .unwrap();
        assert_eq!(api.tasks.done, 1);
    }

    #[test]
    fn the_phone_lists_issues_and_tasks_with_their_numbers_grouped_under_their_project_or_directory()
     {
        let work = work(
            vec![
                issue(
                    "t1",
                    "/data/api/t1",
                    Some("api"),
                    LocalIssueState::Open,
                    Priority::Normal,
                ),
                issue(
                    "i1",
                    "/code/tsumugi",
                    None,
                    LocalIssueState::Open,
                    Priority::Normal,
                ),
                issue(
                    "i2",
                    "/code/tsumugi/crates/mobile",
                    None,
                    LocalIssueState::Open,
                    Priority::Normal,
                ),
                issue(
                    "i3",
                    "/scratch/notes",
                    None,
                    LocalIssueState::Open,
                    Priority::Normal,
                ),
                issue(
                    "i4",
                    "/elsewhere/docs",
                    None,
                    LocalIssueState::Done,
                    Priority::Normal,
                ),
            ],
            &[("t1", 4), ("i1", 5), ("i2", 6), ("i3", 7), ("i4", 8)],
        );

        let groups = board(&work).groups;

        let seen: Vec<_> = groups
            .iter()
            .map(|g| {
                (
                    g.kind,
                    g.name.as_str(),
                    g.issues.iter().map(|i| i.number).collect::<Vec<_>>(),
                )
            })
            .collect();
        assert_eq!(
            seen,
            [
                (GroupKind::Project, "API", vec![4]),
                (GroupKind::Project, "Web", vec![]),
                (GroupKind::Directory, "docs", vec![8]),
                (GroupKind::Directory, "notes", vec![7]),
                (GroupKind::Directory, "tsumugi", vec![5, 6]),
            ]
        );
        assert_eq!(groups[0].project.as_deref(), Some("api"));
        assert_eq!(groups[0].directory, None);
        assert_eq!(groups[4].directory.as_deref(), Some("/code/tsumugi"));
        assert_eq!(groups[4].project, None);
        assert_eq!(groups[0].issues[0].id, "t1");
        assert_eq!(groups[0].issues[0].state, "open");
    }

    #[test]
    fn the_tasks_list_says_by_whom_a_task_was_requested_and_nothing_for_one_the_user_started() {
        let mut queued = issue(
            "t1",
            "/data/api/t1",
            Some("api"),
            LocalIssueState::Open,
            Priority::Normal,
        );
        queued.requester = Some(tsumugi_model::Requester {
            session: tsumugi_model::SessionId::new(),
            bot: None,
            name: "Reviewer".into(),
            holder: None,
        });
        let started = issue(
            "t2",
            "/data/api/t2",
            Some("api"),
            LocalIssueState::Open,
            Priority::Normal,
        );
        let work = work(vec![queued, started], &[("t1", 1), ("t2", 2)]);
        let groups = board(&work).groups;
        let by = |id: &str| {
            groups[0]
                .issues
                .iter()
                .find(|i| i.id == id)
                .unwrap()
                .requested_by
                .as_deref()
        };
        assert_eq!(by("t1"), Some("Reviewer"));
        assert_eq!(by("t2"), None);
    }

    #[test]
    fn a_group_that_holds_no_issue_yet_can_take_one_and_an_archived_project_cannot() {
        let work = work(
            vec![issue(
                "t1",
                "/d",
                Some("old"),
                LocalIssueState::Done,
                Priority::Normal,
            )],
            &[],
        );

        let groups = board(&work).groups;

        let can_add = |name: &str| groups.iter().find(|g| g.name == name).map(|g| g.can_add);
        assert_eq!(can_add("Web"), Some(true));
        assert_eq!(can_add("tsumugi"), Some(true));
        assert_eq!(can_add("Old"), Some(false));
        assert_eq!(
            can_add("Shelved"),
            None,
            "an archived project with no task is not listed"
        );
    }

    #[test]
    fn the_folders_kept_in_a_project_s_folder_make_no_group_of_their_own() {
        let mut work = work(Vec::new(), &[]);
        work.tree.projects[0].folder = "/data/projects/api".into();
        let listed = work.tree.listed.as_mut().unwrap();
        listed.tree.workspaces.extend([
            workspace("/data/projects/api/tasks/t1/tsumugi", "tsumugi", false),
            workspace("/data/projects/api/bots/b1", "b1", false),
            workspace("/data/projects/api/tasks/t2", "t2", false),
        ]);

        let groups = board(&work).groups;

        let directories: Vec<_> = groups
            .iter()
            .filter(|g| g.kind == GroupKind::Directory)
            .map(|g| g.directory.as_deref().unwrap())
            .collect();
        assert_eq!(directories, ["/code/tsumugi"]);
    }

    #[test]
    fn the_tasks_of_a_project_the_host_no_longer_lists_keep_a_group_that_takes_nothing() {
        let work = work(
            vec![issue(
                "t1",
                "/d",
                Some("gone"),
                LocalIssueState::Done,
                Priority::Normal,
            )],
            &[("t1", 1)],
        );

        let groups = board(&work).groups;

        let gone = groups.iter().find(|g| g.key == "gone").unwrap();
        assert_eq!(gone.issues.len(), 1);
        assert!(!gone.can_add);
    }

    #[test]
    fn issues_sort_by_priority_and_then_by_the_order_they_were_saved_and_say_what_they_wait_on() {
        let mut waits = issue(
            "c",
            "/d",
            Some("api"),
            LocalIssueState::Open,
            Priority::Normal,
        );
        waits.after = vec!["a".into(), "b".into()];
        let work = work(
            vec![
                issue("a", "/d", Some("api"), LocalIssueState::Open, Priority::Low),
                issue(
                    "b",
                    "/d",
                    Some("api"),
                    LocalIssueState::Done,
                    Priority::High,
                ),
                waits,
                issue(
                    "d",
                    "/d",
                    Some("api"),
                    LocalIssueState::Open,
                    Priority::Normal,
                ),
            ],
            &[("a", 1), ("b", 2), ("c", 3), ("d", 4)],
        );

        let api = &board(&work).groups[0];

        let order: Vec<_> = api.issues.iter().map(|i| i.number).collect();
        assert_eq!(order, [2, 3, 4, 1]);
        assert_eq!(
            api.issues[1].waiting_on,
            [1],
            "the finished one holds nothing back"
        );
        assert_eq!(api.issues[0].priority, "high");
    }

    #[test]
    fn an_issue_a_host_sent_no_number_for_reads_as_number_0() {
        let work = work(
            vec![issue(
                "a",
                "/d",
                Some("api"),
                LocalIssueState::Open,
                Priority::Normal,
            )],
            &[],
        );

        assert_eq!(board(&work).groups[0].issues[0].number, 0);
    }

    #[test]
    fn the_overview_counts_sessions_by_state_and_names_those_waiting_on_the_user() {
        let mut work = work(Vec::new(), &[]);
        let sessions = [
            session("w1").state(State::Working),
            session("w2").state(State::Working),
            session("p")
                .name("Permission")
                .state(State::Waiting(Wait::Permission)),
            session("t").name("Turn ended").state(State::Done),
            session("d").state(State::Done),
            session("f").name("Broken").state(State::Failed),
            session("s")
                .state(State::Idle)
                .rest(tsumugi_model::Rest::Hibernated),
            session("x")
                .state(State::Working)
                .rest(tsumugi_model::Rest::Exited),
            session("i").state(State::Awaiting),
        ];
        work.tree.listed.as_mut().unwrap().tree.workspaces[0].worktrees[0].sessions =
            sessions.into_iter().map(Into::into).collect();
        work.tree.waits.insert("t".into(), 3);

        let overview = board(&work).overview;

        assert_eq!(
            overview.sessions,
            SessionCounts {
                working: 2,
                waiting: 2,
                failed: 2,
                idle: 2,
                resting: 1,
                ..SessionCounts::default()
            }
        );
        let needs: Vec<_> = overview
            .needs_you
            .iter()
            .map(|n| (n.name.as_str(), n.reason.as_str(), n.tone))
            .collect();
        assert_eq!(
            needs,
            [
                (
                    "Permission",
                    "permission prompt",
                    MobileStatusTone::Attention
                ),
                (
                    "Turn ended",
                    "waits for your reply",
                    MobileStatusTone::Attention
                ),
                ("Broken", "failed", MobileStatusTone::Error),
            ]
        );
        assert!(overview.needs_you.iter().all(|n| n.workspace == "tsumugi"));
    }

    #[test]
    fn the_overview_counts_a_session_whose_program_exited_as_failed_not_asleep() {
        let mut work = work(Vec::new(), &[]);
        let sessions = [
            session("x").state(State::Idle).rest(Rest::Exited),
            session("h").state(State::Idle).rest(Rest::Hibernated),
        ];
        work.tree.listed.as_mut().unwrap().tree.workspaces[0].worktrees[0].sessions =
            sessions.into_iter().map(Into::into).collect();

        let overview = board(&work).overview;

        assert_eq!(
            (overview.sessions.failed, overview.sessions.resting),
            (1, 1)
        );
        assert!(overview.needs_you.is_empty());
        let rows = crate::tone::session_count_rows(overview.sessions);
        let tones: Vec<_> = rows.iter().map(|r| (r.label.as_str(), r.tone)).collect();
        assert_eq!(
            tones,
            [
                ("Failed", MobileStatusTone::Error),
                ("Asleep", MobileStatusTone::Idle)
            ]
        );
    }

    #[test]
    fn the_overview_counts_a_turn_that_ended_with_a_report_as_idle_and_names_only_one_that_waits_for_a_reply()
     {
        let mut work = work(Vec::new(), &[]);
        let sessions = [
            session("asked").name("Asked").state(State::Done),
            session("reported").name("Reported").state(State::Done),
        ];
        work.tree.listed.as_mut().unwrap().tree.workspaces[0].worktrees[0].sessions =
            sessions.into_iter().map(Into::into).collect();
        work.tree.waits.insert("asked".into(), 3);
        work.tree.waits.insert("reported".into(), 4);
        work.tree.replies = Some(["asked".to_string()].into_iter().collect());

        let overview = board(&work).overview;

        assert_eq!((overview.sessions.waiting, overview.sessions.idle), (1, 1));
        let needs: Vec<_> = overview.needs_you.iter().map(|n| n.name.as_str()).collect();
        assert_eq!(needs, ["Asked"]);
    }

    #[test]
    fn the_overview_leaves_out_a_worker_whose_turn_ended_but_not_one_that_asks() {
        use tsumugi_model::SessionId;
        let lead = SessionId::new();
        let mut work = work(Vec::new(), &[]);
        let sessions = [
            session("lead").delegation(lead).state(State::Working),
            session("ended")
                .name("Ended")
                .parent(lead)
                .state(State::Done),
            session("asks")
                .name("Asks")
                .parent(lead)
                .state(State::Waiting(Wait::Permission)),
        ];
        work.tree.listed.as_mut().unwrap().tree.workspaces[0].worktrees[0].sessions =
            sessions.into_iter().map(Into::into).collect();
        work.tree.waits.insert("ended".into(), 3);

        let overview = board(&work).overview;

        assert_eq!((overview.sessions.waiting, overview.sessions.idle), (1, 1));
        let needs: Vec<_> = overview.needs_you.iter().map(|n| n.name.as_str()).collect();
        assert_eq!(needs, ["Asks"]);
    }

    #[test]
    fn the_overview_counts_each_projects_tasks_by_state_and_lists_the_running_and_waiting_ones() {
        use LocalIssueState::*;
        let task = |id: &str, state| issue(id, "/d", Some("api"), state, Priority::Normal);
        let work = work(
            vec![
                task("a", Open),
                task("b", Queued),
                task("c", Starting),
                task("d", Running),
                task("e", Waiting),
                task("f", Done),
                task("g", Failed),
                task("h", Closed),
                task("i", Cancelled),
                issue("j", "/code/tsumugi", None, Open, Priority::Normal),
                issue("k", "/code/tsumugi", None, Running, Priority::Normal),
                issue("l", "/d", Some("old"), Running, Priority::Normal),
            ],
            &[("c", 3), ("d", 4), ("e", 5), ("l", 12)],
        );

        let overview = board(&work).overview;

        let names: Vec<_> = overview.projects.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(
            names,
            ["API", "Web", "Old"],
            "an archived project shows while it works"
        );
        assert_eq!(
            overview.projects[0].tasks,
            IssueCounts {
                open: 1,
                queued: 1,
                running: 2,
                waiting: 1,
                done: 1,
                failed: 1,
                closed: 2
            }
        );
        let active: Vec<_> = overview.projects[0]
            .active
            .iter()
            .map(|t| (t.number, t.title.as_str()))
            .collect();
        assert_eq!(
            active,
            [(3, "Title of c"), (4, "Title of d"), (5, "Title of e")]
        );
        assert_eq!(overview.projects[1].tasks, IssueCounts::default());
        assert_eq!(
            overview.issues,
            IssueCounts {
                open: 1,
                running: 1,
                ..IssueCounts::default()
            }
        );
    }

    fn new(target: IssueTarget, title: &str) -> NewIssue {
        NewIssue {
            id: new_issue_id(),
            target,
            title: title.into(),
            body: "Why".into(),
            images: Vec::new(),
            files: Vec::new(),
        }
    }

    fn change(id: &str, title: &str) -> IssueChange {
        IssueChange {
            id: id.into(),
            title: title.into(),
            body: "Why".into(),
            images: Vec::new(),
            files: Vec::new(),
        }
    }

    /// An open task of `api`, an open issue of the repository, and one that is done.
    fn editable() -> Board {
        board(&work(
            vec![
                issue(
                    "t1",
                    "/data/api/t1",
                    Some("api"),
                    LocalIssueState::Open,
                    Priority::Normal,
                ),
                issue(
                    "i1",
                    "/code/tsumugi",
                    None,
                    LocalIssueState::Open,
                    Priority::Normal,
                ),
                issue(
                    "i2",
                    "/code/tsumugi",
                    None,
                    LocalIssueState::Queued,
                    Priority::Normal,
                ),
            ],
            &[],
        ))
    }

    fn api() -> IssueTarget {
        IssueTarget::Project { id: "api".into() }
    }

    fn tsumugi() -> IssueTarget {
        IssueTarget::Directory {
            path: "/code/tsumugi".into(),
        }
    }

    #[test]
    fn an_issue_is_saved_for_a_project_or_a_directory_with_the_id_the_app_chose() {
        let board = board(&work(Vec::new(), &[]));

        let task = new(api(), "  Fix login  ").request(&board).unwrap();
        let issue = new(tsumugi(), "Fix login").request(&board).unwrap();

        assert_eq!(task.project.as_deref(), Some("api"));
        assert_eq!(task.title, "Fix login");
        assert_eq!(task.body, "Why");
        assert_eq!(issue.project, None);
        assert_eq!(issue.dir, PathBuf::from("/code/tsumugi"));
        let chosen = new(tsumugi(), "Again");
        assert_eq!(
            chosen.request(&board).unwrap().id,
            chosen.request(&board).unwrap().id,
            "asking again names the same issue"
        );
    }

    #[test]
    fn a_task_title_longer_than_twenty_five_characters_is_refused_before_it_is_sent() {
        let board = board(&work(Vec::new(), &[]));

        let exact = "あ".repeat(25);
        assert!(new(api(), &exact).request(&board).is_ok());
        assert!(new(api(), &"あ".repeat(26)).request(&board).is_err());
        assert!(
            new(tsumugi(), &"a".repeat(100)).request(&board).is_ok(),
            "an issue of a directory has no such limit"
        );
    }

    #[test]
    fn an_issue_without_a_title_or_an_id_or_a_group_that_takes_it_is_refused() {
        let board = board(&work(Vec::new(), &[]));

        assert!(new(api(), "   ").request(&board).is_err());
        let mut nameless = new(api(), "Fix");
        nameless.id = "not an id".into();
        assert!(nameless.request(&board).is_err());
        assert!(
            new(IssueTarget::Project { id: "old".into() }, "Fix")
                .request(&board)
                .is_err()
        );
        assert!(
            new(IssueTarget::Project { id: "nope".into() }, "Fix")
                .request(&board)
                .is_err()
        );
        assert!(
            new(
                IssueTarget::Directory {
                    path: "/etc".into()
                },
                "Fix"
            )
            .request(&board)
            .is_err()
        );
    }

    #[test]
    fn an_open_issue_s_title_is_changed_trimmed_and_a_task_keeps_its_title_limit() {
        let board = editable();

        assert_eq!(
            change("t1", "  Fix login  ").request(&board),
            Ok("Fix login".to_string())
        );
        assert!(change("t1", &"あ".repeat(25)).request(&board).is_ok());
        assert!(change("t1", &"あ".repeat(26)).request(&board).is_err());
        assert!(
            change("i1", &"a".repeat(100)).request(&board).is_ok(),
            "an issue of a directory has no such limit"
        );
        assert!(change("t1", "   ").request(&board).is_err());
    }

    #[test]
    fn an_issue_that_is_not_open_or_not_listed_is_not_edited_by_the_phone() {
        let board = editable();

        assert!(change("i2", "Fix").request(&board).is_err());
        assert!(change("nope", "Fix").request(&board).is_err());
    }
}
