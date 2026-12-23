use super::*;

/// The change of the worktree the cursor is on: a row of the changes, or a
/// file of the working copy's change opened.
pub fn selected_change(
    details: &Details,
    work: Option<Work<'_>>,
) -> Option<tsumugi_model::repository::Change> {
    let shown = list(details, work)?;
    let at = details.drill.selected(&shown)?;
    match (&shown, details.drill.spot()) {
        (Listing::Entries(entries), None) => match entries.get(at)? {
            Entry::Changed(change) => Some(change.clone()),
            _ => None,
        },
        (Listing::Files(files), Some(Spot::Files(Rev::WorkingCopy))) => files.get(at).cloned(),
        _ => None,
    }
}

/// The diff of the change the cursor is on, as the user's Neovim opens it: a
/// change of the working copy, or a file the branch committed.
pub fn selected_spot(details: &Details, work: Option<Work<'_>>) -> Option<Spot> {
    let shown = list(details, work)?;
    let at = details.drill.selected(&shown)?;
    match (&shown, details.drill.spot()) {
        (Listing::Entries(entries), None) => match entries.get(at)? {
            Entry::Changed(change) => Some(Spot::Diff(Rev::WorkingCopy, change.clone())),
            Entry::Compared(c) => Some(Spot::Diff(Rev::Branch(c.since.clone()), c.change.clone())),
            _ => None,
        },
        (Listing::Files(files), Some(Spot::Files(rev))) => {
            Some(Spot::Diff(rev, files.get(at)?.clone()))
        }
        _ => None,
    }
}

/// Where the branch of the worktree shown stands, as last read.
pub fn branch(
    details: &Details,
    work: Option<Work<'_>>,
) -> Option<tsumugi_model::repository::Branch> {
    let worktree = details.shown.worktree.as_ref()?;
    let read = work?.details.repository(worktree, &Spot::Branch)?;
    match View::of(worktree.clone(), read.clone()).listing {
        Listing::Branch(branch) => Some(*branch),
        _ => None,
    }
}

/// Where the session shown runs, as last read, on the work machine called
/// `machine`, none for this computer, its directory drawn with `home`.
pub fn shown_place(
    details: &Details,
    work: Option<Work<'_>>,
    machine: Option<String>,
    home: Option<&Path>,
) -> crate::details::Place {
    use crate::details::{Checkout, Place};
    let tree = crate::tree::listed(work.map(|w| w.work()));
    let worktree = details.shown.worktree.as_ref();
    let workspace = worktree.and_then(|w| tree.workspace_of(w));
    let node = workspace.and_then(|ws| {
        ws.worktrees
            .iter()
            .find(|n| Some(&n.worktree.path) == worktree)
    });
    let checkout = match (workspace, node) {
        (Some(ws), _) if ws.scratch => Checkout::Scratch,
        (Some(ws), _) if !ws.git => Checkout::Plain,
        (Some(ws), Some(n)) if n.worktree.is_main() => Checkout::Main {
            repo: ws.name.clone(),
        },
        (Some(ws), Some(_)) => Checkout::Worktree {
            repo: ws.name.clone(),
        },
        _ => Checkout::Unknown,
    };
    let read = branch(details, work);
    let head = read.as_ref().map(|b| b.head.clone()).or_else(|| {
        node.and_then(|n| n.worktree.branch.clone())
            .map(tsumugi_model::repository::Head::Branch)
    });
    let standing = worktree.and_then(|w| work?.tree.standings.get(w).cloned());
    let shown = shown_session(details, work.map(|w| w.work()));
    let opener = shown.and_then(|s| s.parent).and_then(|parent| {
        tree.sessions()
            .find(|(_, s)| s.delegation == Some(parent))
            .map(|(_, s)| s.name.clone())
    });
    let bot = shown.zip(work).and_then(|(s, w)| {
        tsumugi_model::bot::running_as(&w.tree.projects, &w.tree.local_issues, s)
            .map(|bot| bot.name.clone())
    });
    Place {
        checkout,
        head,
        operation: read.as_ref().and_then(|b| b.operation),
        standing,
        base: read.and_then(|b| b.comparison.base),
        directory: shown.map(|s| crate::details::directory_drawn(&s.cwd, home)),
        machine,
        opener,
        bot,
    }
}

/// The files of the working copy in conflict, as last read.
pub fn conflicts(details: &Details, work: Option<Work<'_>>) -> Vec<Change> {
    match working_copy(details, work).map(|v| v.listing) {
        Some(Listing::Files(files)) => files.into_iter().filter(Change::is_conflicted).collect(),
        _ => Vec::new(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckTone {
    Blocker,
    Warning,
    /// Still running or queued: not ready yet, with nothing for the user to do.
    Pending,
    Okay,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadinessAction {
    Changes,
    Gate(TerminalResourceId),
    GithubChecks(Vec<String>),
    LocalReview,
    GithubReview,
    Cleanup(PathBuf),
}

pub struct ReadinessRow {
    pub label: &'static str,
    pub text: String,
    pub tone: CheckTone,
    pub action: Option<ReadinessAction>,
}

#[derive(Default)]
pub struct Readiness {
    pub rows: Vec<ReadinessRow>,
}

#[derive(Default)]
struct ReadinessFacts<'a> {
    files: Option<&'a [Change]>,
    branch: Option<&'a Branch>,
    gate: Option<&'a GateStatus>,
    github_checks: Option<&'a Checks>,
    local_comments: Option<usize>,
    github_threads: Option<usize>,
    task: Option<&'a [UnmergedWorktree]>,
}

impl Readiness {
    pub fn summary(&self) -> Option<(CheckTone, String)> {
        self.summary_with_warnings(0)
    }

    pub fn summary_with_warnings(&self, additional: usize) -> Option<(CheckTone, String)> {
        let blockers = self
            .rows
            .iter()
            .filter(|row| row.tone == CheckTone::Blocker)
            .count();
        let warnings = additional
            + self
                .rows
                .iter()
                .filter(|row| row.tone == CheckTone::Warning)
                .count();
        let pending = self
            .rows
            .iter()
            .filter(|row| row.tone == CheckTone::Pending)
            .count();
        crate::details::readiness::summarize(
            !self.rows.is_empty() || additional > 0,
            blockers,
            warnings,
            pending,
        )
    }

    /// The rows of the checks that were read, judged by the one function the
    /// phone's report is judged by.
    fn from_facts(facts: ReadinessFacts<'_>) -> Self {
        let report = crate::details::readiness::readiness_report(facts.into());
        Self {
            rows: report
                .checks
                .into_iter()
                .filter_map(|check| {
                    Some(ReadinessRow {
                        label: check.label,
                        text: check.text,
                        tone: check.tone?,
                        action: check.action,
                    })
                })
                .collect(),
        }
    }
}

impl<'a> From<ReadinessFacts<'a>> for crate::details::readiness::ReadinessInput<'a> {
    /// A fact the window has not read yet is unread, as it never was a row.
    fn from(facts: ReadinessFacts<'a>) -> Self {
        use crate::details::readiness::Reading;
        Self {
            files: Reading::from_option(facts.files),
            branch: Reading::from_option(facts.branch),
            gate: Reading::from_option(facts.gate),
            github_checks: Reading::from_option(facts.github_checks),
            local_comments: Reading::from_option(facts.local_comments),
            github_threads: Reading::from_option(facts.github_threads),
            task: Reading::from_option(facts.task),
            overlaps: &[],
        }
    }
}

/// Join the facts read for the visible worktree with the gate and review report.
pub fn readiness(
    details: &Details,
    work: Option<Work<'_>>,
    read: &ReadinessRead,
    github_threads: Option<usize>,
) -> Readiness {
    use tsumugi_model::repository::Listing as Git;
    let (Some(work), Some(path)) = (work, details.shown.worktree.as_ref()) else {
        return Readiness::default();
    };
    let snapshot = work.work();
    let git = |spot| work.details.repository(path, &spot)?.listing.as_ref().ok();
    let working = work
        .details
        .repository(path, &Spot::Files(Rev::WorkingCopy));
    let files = match working.and_then(|working| working.listing.as_ref().ok()) {
        Some(Git::Files(files)) => Some(files.as_slice()),
        _ => None,
    };
    let branch = match git(Spot::Branch) {
        Some(Git::Branch(branch)) => Some(branch.as_ref()),
        _ => None,
    };
    let github_checks = branch_pull(details, Some(snapshot)).and_then(|(root, number)| {
        let github = crate::tree::github(Some(snapshot), &root)?;
        let item = github.item(tsumugi_model::github::Listing::Pulls, number)?;
        Some(&item.pull.as_ref()?.checks)
    });
    let head = working.and_then(|working| working.revision.as_ref());
    let gate = read
        .gate
        .as_ref()
        .filter(|gate| head.is_none_or(|head| head.id == gate.commit))
        .map(|gate| &gate.status);
    Readiness::from_facts(ReadinessFacts {
        files,
        branch,
        gate,
        github_checks,
        local_comments: read.local_review.as_ref().map(|review| review.open),
        github_threads,
        task: read.unmerged_worktrees.as_deref(),
    })
}

/// Whether merge readiness is judged of `path`: a worktree of a repository or
/// a task's folder, and no other directory, as a bot's home.
pub fn has_readiness(work: Option<&WorkSnapshot>, path: &Path) -> bool {
    crate::tree::listed(work)
        .workspace_of(path)
        .is_some_and(|workspace| workspace.git)
        || is_task_folder(work, path)
}

/// Whether the folder shown belongs to a project task.
pub fn is_task_folder(work: Option<&WorkSnapshot>, folder: &Path) -> bool {
    work.is_some_and(|work| {
        work.tree
            .local_issues
            .iter()
            .any(|issue| issue.project.is_some() && issue.dir == folder)
    })
}

/// What a key of the index or of the remote asks: the change selected
/// staged or unstaged, everything staged, a pull or a push. What loses work,
/// a discard, an amend and a force push, and what writes a message in the
/// prompt are the update's, which asks first.
pub(super) fn staged(details: &Details, work: Option<Work<'_>>, key: Key) -> Vec<Effect> {
    use tsumugi_protocol::GitOp;
    let Some(worktree) = details.shown.worktree.clone() else {
        return Vec::new();
    };
    let op = match key {
        Key::StageAll => GitOp::StageAll,
        Key::Pull => GitOp::Pull,
        Key::Resume => GitOp::Resume,
        Key::Push => GitOp::Push { lease: false },
        Key::Stage => match selected_change(details, work) {
            Some(change) if change.is_unstaged() => GitOp::Stage {
                changes: vec![change],
            },
            Some(change) => GitOp::Unstage {
                changes: vec![change],
            },
            None => return Vec::new(),
        },
        _ => return Vec::new(),
    };
    vec![Effect::Git {
        environment: details.shown.environment.clone(),
        worktree,
        op,
        prompt: false,
    }]
}

#[cfg(test)]
mod readiness_tests;
