//! What GitHub holds open of a repository, as the tree lists it.

use serde::{Deserialize, Serialize};

/// What the tree lists of a repository on GitHub.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Listing {
    Pulls,
    Issues,
}

impl Listing {
    pub const ALL: [Listing; 2] = [Listing::Pulls, Listing::Issues];

    pub fn name(self) -> &'static str {
        match self {
            Listing::Pulls => "Pull Requests",
            Listing::Issues => "Issues",
        }
    }
}

/// An open pull request or issue.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub number: u64,
    pub title: String,
    /// Its page on GitHub.
    pub url: String,
    /// The login of whoever opened it.
    pub author: String,
    /// Whether it is a pull request marked as a draft.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub draft: bool,
    /// When it was opened and last updated, as GitHub writes a time.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub created_at: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub updated_at: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<Label>,
    /// The logins it is assigned to.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assignees: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub milestone: Option<String>,
    /// What only a pull request has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pull: Option<Pull>,
}

/// The standing of a pull request independently of its checks or local task.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PullStage {
    Open,
    Draft,
    ReviewRequested,
    ChangesRequested,
    Approved,
    Merged,
    Closed,
}

impl PullStage {
    pub fn of(
        state: crate::PullState,
        draft: bool,
        review: Option<Review>,
        requested: bool,
    ) -> Self {
        match (state, draft, review, requested) {
            (crate::PullState::Merged, ..) => Self::Merged,
            (crate::PullState::Closed, ..) => Self::Closed,
            (_, true, ..) => Self::Draft,
            (_, _, Some(Review::ChangesRequested), _) => Self::ChangesRequested,
            (_, _, Some(Review::Approved), _) => Self::Approved,
            (_, _, _, true) => Self::ReviewRequested,
            _ => Self::Open,
        }
    }

    pub fn awaits_review(self) -> bool {
        matches!(self, Self::Open | Self::Draft | Self::ReviewRequested)
    }
}

/// A pull request's identity on GitHub.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PullKey {
    /// `owner/name`.
    pub repository: String,
    pub number: u64,
}

/// A pull request handed off by an agent with work on a task or local issue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkedPull {
    pub key: PullKey,
    pub title: String,
    pub url: String,
    pub stage: Option<PullStage>,
    /// The last refresh failed. The stage, if present, is the last known one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stale: bool,
}

impl Item {
    /// For a row in an open listing, pass `PullState::Open`.
    pub fn pull_stage(&self, state: crate::PullState) -> Option<PullStage> {
        let pull = self.pull.as_ref()?;
        Some(PullStage::of(
            state,
            self.draft,
            pull.review,
            !pull.requested.is_empty(),
        ))
    }
}

impl Thread {
    pub fn pull_stage(&self) -> Option<PullStage> {
        let state = match self.state.as_str() {
            "open" | "draft" => crate::PullState::Open,
            "closed" => crate::PullState::Closed,
            "merged" => crate::PullState::Merged,
            _ => return None,
        };
        self.item.pull_stage(state)
    }
}

/// A label, with its colour as GitHub gives it: six hex digits.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Label {
    pub name: String,
    #[serde(default)]
    pub color: String,
}

/// What a pull request has beside what an issue has.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pull {
    /// The branch it merges, and the one it merges into.
    pub head: String,
    pub base: String,
    /// The commit it ends at when it was read; empty when it was not.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub head_sha: String,
    pub additions: u64,
    pub deletions: u64,
    pub changed_files: u64,
    /// How its review stands, when one is required.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<Review>,
    /// Who it awaits a review from: logins, and teams by name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requested: Vec<String>,
    #[serde(default)]
    pub checks: Checks,
}

/// How a pull request's review stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Review {
    Required,
    ChangesRequested,
    Approved,
}

/// The checks run on a pull request's head, counted by how they ended.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Checks {
    pub passed: u32,
    pub failed: u32,
    pub pending: u32,
    /// The names of those that failed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub failing: Vec<String>,
}

/// How a pull request's checks stand as a whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    Passed,
    Failed,
    Pending,
}

impl Checks {
    /// Failed once any failed, pending while any runs, passed once all
    /// passed; none when there are none.
    pub fn standing(&self) -> Option<Standing> {
        if self.failed > 0 {
            Some(Standing::Failed)
        } else if self.pending > 0 {
            Some(Standing::Pending)
        } else if self.passed > 0 {
            Some(Standing::Passed)
        } else {
            None
        }
    }
}

/// A pull request or an issue read whole: what its row tells, how it
/// stands, its body and everything said on it, oldest first, and the images
/// they show.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Thread {
    pub item: Item,
    /// `open`, `closed`, `merged` or `draft`.
    pub state: String,
    pub body: Post,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub said: Vec<Post>,
    /// The images the posts show that were fetched, each by the address a
    /// post writes it with.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<Image>,
    /// Of a pull request, the files it changes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<FileChange>,
    /// Of a pull request, the checks on its head, those that failed first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checks: Vec<Check>,
    /// Of a pull request, GitHub's id for it, which marking its files viewed
    /// is asked by; empty when it was not read.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub pull_id: String,
    /// Of a pull request, what its merging depends on; none when it could
    /// not be read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merge: Option<Merge>,
    /// Unresolved review threads, when their complete list was read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open_review_threads: Option<usize>,
}

/// Something written on a pull request or an issue: its body, a comment or
/// a review.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Post {
    pub author: String,
    pub did: Did,
    /// When, as GitHub writes a time.
    pub at: String,
    /// Its Markdown, as written.
    pub body: String,
    /// GitHub's id for it, which a reaction to it is asked by; empty when
    /// it was not read.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    /// The reactions it has, those most given first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reactions: Vec<Reaction>,
    /// The thread of a pull request's lines it is a comment of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ReviewThread>,
}

/// The reactions GitHub offers, in the order it lists them.
pub const REACTIONS: [&str; 8] = [
    "+1", "-1", "laugh", "confused", "heart", "hooray", "rocket", "eyes",
];

/// How many gave one reaction to a post.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reaction {
    /// One of [`REACTIONS`].
    pub content: String,
    pub count: u64,
}

/// A thread of comments on lines of a pull request's files.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewThread {
    /// GitHub's id for the thread, which replying to it and resolving it
    /// are asked by.
    pub id: String,
    pub resolved: bool,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u64>,
    /// GitHub says the lines it was made on are no longer as they were in
    /// the pull request's head: it was made on an older revision.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub outdated: bool,
}

/// What a review of a pull request says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Approve,
    RequestChanges,
    Comment,
}

/// Something written on a pull request or an issue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Write {
    /// A new comment on the conversation.
    Comment { body: String },
    /// A reply in the thread of lines with the id `thread`.
    Reply { thread: String, body: String },
    /// Resolve the thread `thread`, or open it again.
    Resolve { thread: String, resolved: bool },
    /// Give a reaction to what `subject` is the id of, or take it back.
    React {
        subject: String,
        content: String,
        add: bool,
    },
    /// Review the pull request.
    Review { verdict: Verdict, body: String },
    /// Mark a file of the pull request `pull` viewed, or not.
    Viewed {
        pull: String,
        path: String,
        viewed: bool,
    },
    /// Merge the pull request with `method`, but only while it still ends at
    /// the commit `head`, the one that was shown.
    Merge { method: Method, head: String },
    /// Have GitHub merge the pull request with `method` once what it waits
    /// on is met, or stop it from doing so.
    Auto { method: Method, enabled: bool },
    /// Close the pull request, or open it again.
    Close { closed: bool },
    /// Mark the pull request as a draft, or as ready for review.
    Draft { draft: bool },
    /// Ask the named users or teams to review the pull request.
    Reviewers { add: Vec<String> },
    /// Run again the jobs that failed in the Actions run `run`.
    Rerun { run: u64 },
}

/// How GitHub merges a pull request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    Merge,
    Squash,
    Rebase,
}

impl Method {
    /// The order a repository's methods are offered in.
    pub const ALL: [Method; 3] = [Method::Squash, Method::Merge, Method::Rebase];

    /// What it is called where it is chosen.
    pub fn label(self) -> &'static str {
        match self {
            Method::Merge => "Create merge commit",
            Method::Squash => "Squash and merge",
            Method::Rebase => "Rebase and merge",
        }
    }
}

/// The methods a repository allows, and the one it prefers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Methods {
    pub default: Method,
    /// In the order of [`Method::ALL`].
    pub allowed: Vec<Method>,
}

impl Methods {
    /// What a repository whose settings were not read is taken to allow:
    /// every method, preferring squash. GitHub still refuses what it does
    /// not allow.
    pub fn any() -> Self {
        Methods {
            default: Method::Squash,
            allowed: Method::ALL.to_vec(),
        }
    }

    /// The repository's settings as `gh repo view` tells them. The method it
    /// prefers is used only while it is allowed, else the first that is;
    /// none when it allows none.
    pub fn of(preferred: Option<Method>, merge: bool, squash: bool, rebase: bool) -> Option<Self> {
        let allowed: Vec<Method> = Method::ALL
            .into_iter()
            .filter(|m| match m {
                Method::Merge => merge,
                Method::Squash => squash,
                Method::Rebase => rebase,
            })
            .collect();
        let default = preferred
            .filter(|p| allowed.contains(p))
            .or_else(|| allowed.first().copied())?;
        Some(Methods { default, allowed })
    }
}

/// What GitHub calls how far a pull request is from being merged.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Clean,
    /// It has conflicts.
    Dirty,
    /// What the base branch requires is not met.
    Blocked,
    /// The base branch has moved on, and the branch must be updated.
    Behind,
    /// A check that is not required failed.
    Unstable,
    HasHooks,
    Draft,
    #[default]
    Unknown,
}

/// What a pull request's merging depends on, as read with it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Merge {
    pub status: Status,
    /// GitHub found it cannot be merged without resolving conflicts.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub conflicting: bool,
    /// How its review stands, when one is required.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<Review>,
    /// The method auto-merge is on with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto: Option<Method>,
    /// What the repository allows; none when it could not be read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub methods: Option<Methods>,
    /// What the login may do in the repository, as GitHub names it: `ADMIN`,
    /// `MAINTAIN`, `WRITE`, `TRIAGE` or `READ`; empty when it was not read.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub permission: String,
}

impl Merge {
    /// Whether the login may merge: unread permission is not held against it,
    /// GitHub being the authority.
    pub fn may_merge(&self) -> bool {
        self.permission.is_empty()
            || ["ADMIN", "MAINTAIN", "WRITE"].contains(&self.permission.as_str())
    }
}

impl Thread {
    /// Everything said on it, its body first: what a card is drawn for, and
    /// what the keys of its tab select among.
    pub fn posts(&self) -> impl Iterator<Item = &Post> {
        std::iter::once(&self.body).chain(&self.said)
    }
}

/// What a post did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Did {
    #[default]
    Opened,
    Commented,
    Approved,
    ChangesRequested,
    Reviewed,
    Dismissed,
}

impl Did {
    pub fn words(self) -> &'static str {
        match self {
            Did::Opened => "opened",
            Did::Commented => "commented",
            Did::Approved => "approved",
            Did::ChangesRequested => "requested changes",
            Did::Reviewed => "reviewed",
            Did::Dismissed => "reviewed, since dismissed",
        }
    }
}

/// An image a post shows, fetched: its type and its bytes in base64.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Image {
    pub address: String,
    pub mime: String,
    pub data: String,
}

/// A file a pull request changes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileChange {
    pub path: String,
    /// `added`, `removed`, `modified`, `renamed` or another word GitHub uses.
    pub status: String,
    /// The path it had, when it was renamed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous: Option<String>,
    pub additions: u64,
    pub deletions: u64,
    /// Its unified diff's hunks, none when GitHub gives none: a binary file,
    /// or one too large.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub patch: Option<String>,
    /// The login has marked it viewed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub viewed: bool,
}

/// A check run on a pull request's head, or a status set on it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Check {
    pub name: String,
    /// What ran it: an app's name, or empty for a status.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub by: String,
    pub outcome: Outcome,
    /// Where it tells more, on GitHub or elsewhere.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub link: String,
    /// What it said of itself, in a line.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub said: String,
}

impl Check {
    /// The id of the Actions job the check is, from the address it tells
    /// more at; none for a status, another app's check, or an address that
    /// names a whole run, whose jobs are not known.
    pub fn job(&self) -> Option<u64> {
        if self.by != "GitHub Actions" {
            return None;
        }
        // `/actions/runs/<run>/job/<job>` names the job; a check run's own
        // page, `/runs/<id>`, is the job's id too.
        number_after(&self.link, "/job/").or_else(|| {
            let before = self.link.split_once("/runs/")?.0;
            (!before.ends_with("/actions")).then(|| number_after(&self.link, "/runs/"))?
        })
    }

    /// The id of the Actions run the check belongs to, where its address
    /// says: `/actions/runs/<run>`, with or without the job after it.
    pub fn run(&self) -> Option<u64> {
        if self.by != "GitHub Actions" {
            return None;
        }
        number_after(&self.link, "/actions/runs/")
    }
}

/// The number that follows the first `marker` in `text`.
fn number_after(text: &str, marker: &str) -> Option<u64> {
    let rest = text.split_once(marker)?.1;
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

/// What a check's job log came to when it was opened.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckLog {
    pub log: Log,
    /// The line of the log's text at which the first error shows, which the
    /// window scrolls to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_error: Option<usize>,
}

/// How a check ended, or that it has not.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Failed,
    #[default]
    Pending,
    Passed,
    Skipped,
}

/// What a pull request's head and its failed checks were when a request to
/// fix them was made: read afresh, not taken from what the tab showed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FixContext {
    /// The commit the pull request ends at now.
    pub head: String,
    /// The checks on that commit that did not pass, with what could be read
    /// of why; those still running are listed after them, with no log.
    pub checks: Vec<FixCheck>,
}

/// A check that failed or is still running, with what its log said.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FixCheck {
    pub check: Check,
    pub log: Log,
}

/// What could be read of a check's log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Log {
    /// The end of the log, and whether earlier lines were left out of it.
    Excerpt { text: String, cut: bool },
    /// Why it could not be read: not run by GitHub Actions, no permission,
    /// the network, still running.
    Unread { why: String },
}

/// What came of reading one listing: what is open, or why `gh` could not
/// say.
pub type Read = Result<Vec<Item>, String>;

/// A repository on GitHub and what was last read of it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Repository {
    /// `owner/name`.
    pub slug: String,
    /// None until it is first read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pulls: Option<Read>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issues: Option<Read>,
    /// How many are open, as GitHub counted them; read whether or not a
    /// listing is, and none until first read or while GitHub cannot say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open: Option<Counts>,
}

/// How many pull requests and issues a repository has open.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counts {
    pub pulls: u64,
    pub issues: u64,
}

impl Counts {
    pub fn of(self, listing: Listing) -> u64 {
        match listing {
            Listing::Pulls => self.pulls,
            Listing::Issues => self.issues,
        }
    }
}

impl Repository {
    /// How many of `listing` are open: as GitHub counted them, which goes
    /// past what a listing reads, or else as many as it read.
    pub fn count(&self, listing: Listing) -> Option<u64> {
        self.open.map(|open| open.of(listing)).or_else(|| {
            let read = self.read(listing)?.as_ref().ok()?;
            Some(read.len() as u64)
        })
    }

    pub fn new(slug: impl Into<String>) -> Self {
        Repository {
            slug: slug.into(),
            ..Default::default()
        }
    }

    /// What was last read of `listing`.
    pub fn read(&self, listing: Listing) -> Option<&Read> {
        match listing {
            Listing::Pulls => self.pulls.as_ref(),
            Listing::Issues => self.issues.as_ref(),
        }
    }

    pub fn read_mut(&mut self, listing: Listing) -> &mut Option<Read> {
        match listing {
            Listing::Pulls => &mut self.pulls,
            Listing::Issues => &mut self.issues,
        }
    }

    /// The item numbered `number` in `listing`, as last read.
    pub fn item(&self, listing: Listing, number: u64) -> Option<&Item> {
        self.read(listing)?
            .as_ref()
            .ok()?
            .iter()
            .find(|i| i.number == number)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pull_request_stage_gives_terminal_states_and_draft_precedence() {
        use crate::PullState;
        use PullStage::*;
        let mut item = Item {
            draft: true,
            pull: Some(Pull {
                review: Some(Review::ChangesRequested),
                requested: vec!["team".into()],
                ..Default::default()
            }),
            ..Default::default()
        };
        assert_eq!(item.pull_stage(PullState::Merged), Some(Merged));
        assert_eq!(item.pull_stage(PullState::Closed), Some(Closed));
        assert_eq!(item.pull_stage(PullState::Open), Some(Draft));
        item.draft = false;
        assert_eq!(item.pull_stage(PullState::Open), Some(ChangesRequested));
        let pull = item.pull.as_mut().unwrap();
        pull.review = Some(Review::Approved);
        assert_eq!(item.pull_stage(PullState::Open), Some(Approved));
        item.pull.as_mut().unwrap().review = Some(Review::Required);
        assert_eq!(item.pull_stage(PullState::Open), Some(ReviewRequested));
        item.pull.as_mut().unwrap().requested.clear();
        assert_eq!(item.pull_stage(PullState::Open), Some(Open));
        assert_eq!(Item::default().pull_stage(PullState::Open), None);
        assert_eq!(
            Thread {
                item,
                state: "merged".into(),
                ..Default::default()
            }
            .pull_stage(),
            Some(Merged)
        );
    }

    fn item(number: u64) -> Item {
        Item {
            number,
            title: format!("#{number}"),
            url: format!("https://github.com/o/r/issues/{number}"),
            author: "someone".into(),
            draft: false,
            ..Default::default()
        }
    }

    #[test]
    fn an_item_is_found_by_its_number_in_its_own_listing() {
        let mut repository = Repository::new("o/r");
        repository.issues = Some(Ok(vec![item(1), item(2)]));
        assert_eq!(repository.item(Listing::Issues, 2), Some(&item(2)));
        assert_eq!(repository.item(Listing::Pulls, 2), None);
        assert_eq!(repository.item(Listing::Issues, 3), None);
    }

    #[test]
    fn checks_stand_failed_once_any_failed_pending_while_any_runs_else_passed() {
        let checks = |passed, failed, pending| Checks {
            passed,
            failed,
            pending,
            failing: Vec::new(),
        };
        assert_eq!(checks(3, 1, 1).standing(), Some(Standing::Failed));
        assert_eq!(checks(3, 0, 1).standing(), Some(Standing::Pending));
        assert_eq!(checks(3, 0, 0).standing(), Some(Standing::Passed));
        assert_eq!(checks(0, 0, 0).standing(), None);
    }

    #[test]
    fn a_listing_counts_as_github_counted_it_else_as_many_as_were_read() {
        let mut repository = Repository::new("o/r");
        assert_eq!(repository.count(Listing::Pulls), None, "nothing read");
        repository.issues = Some(Ok(vec![item(1), item(2)]));
        assert_eq!(repository.count(Listing::Issues), Some(2));
        repository.pulls = Some(Err("gh is not logged in".into()));
        assert_eq!(repository.count(Listing::Pulls), None, "failed");
        repository.open = Some(Counts {
            pulls: 0,
            issues: 41,
        });
        assert_eq!(repository.count(Listing::Issues), Some(41));
        assert_eq!(repository.count(Listing::Pulls), Some(0));
    }

    #[test]
    fn the_methods_a_repository_allows_are_offered_in_order_with_its_preferred_first_choice() {
        let methods = Methods::of(Some(Method::Rebase), true, true, true).unwrap();
        assert_eq!(methods.default, Method::Rebase);
        assert_eq!(
            methods.allowed,
            [Method::Squash, Method::Merge, Method::Rebase]
        );
        // A preferred method the repository does not allow gives way to the
        // first it does.
        let methods = Methods::of(Some(Method::Merge), false, false, true).unwrap();
        assert_eq!(methods.default, Method::Rebase);
        assert_eq!(methods.allowed, [Method::Rebase]);
        let methods = Methods::of(None, true, true, false).unwrap();
        assert_eq!(methods.default, Method::Squash);
        assert_eq!(Methods::of(Some(Method::Squash), false, false, false), None);
    }

    #[test]
    fn a_login_that_can_only_read_or_triage_may_not_merge() {
        let merge = |permission: &str| Merge {
            permission: permission.into(),
            ..Default::default()
        };
        for ok in ["ADMIN", "MAINTAIN", "WRITE", ""] {
            assert!(merge(ok).may_merge(), "{ok}");
        }
        for no in ["TRIAGE", "READ"] {
            assert!(!merge(no).may_merge(), "{no}");
        }
    }

    fn run_check(by: &str, link: &str) -> Check {
        Check {
            name: "a".into(),
            by: by.into(),
            outcome: Outcome::Failed,
            link: link.into(),
            said: String::new(),
        }
    }

    #[test]
    fn the_job_and_run_of_an_actions_check_come_from_its_address() {
        let job = run_check(
            "GitHub Actions",
            "https://github.com/o/r/actions/runs/9/job/42",
        );
        assert_eq!((job.run(), job.job()), (Some(9), Some(42)));
        // A check run's own page names its job and not its run.
        let page = run_check(
            "GitHub Actions",
            "https://github.com/o/r/runs/77?check_suite_focus=true",
        );
        assert_eq!((page.run(), page.job()), (None, Some(77)));
    }

    #[test]
    fn no_job_is_named_by_a_whole_run_a_status_or_another_app() {
        let whole = run_check("GitHub Actions", "https://github.com/o/r/actions/runs/9");
        let other = run_check("Buildkite", "https://x/runs/3");
        let status = run_check("", "https://y/job/4");
        assert_eq!(whole.job(), None);
        assert_eq!(whole.run(), Some(9));
        assert_eq!((other.job(), other.run()), (None, None));
        assert_eq!((status.job(), status.run()), (None, None));
    }

    #[test]
    fn a_listing_that_failed_holds_no_item() {
        let mut repository = Repository::new("o/r");
        repository.pulls = Some(Err("gh is not logged in".into()));
        assert_eq!(repository.item(Listing::Pulls, 1), None);
    }
}

/// A review thread on lines of a pull request, as a diff of its branch
/// draws it: pinned to the lines GitHub quoted of the pull request's diff.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LineThread {
    /// Where it is seen on GitHub.
    pub url: String,
    pub anchor: crate::review::Anchor,
    /// The lines it is on, as GitHub quoted them, one entry each.
    pub quoted: Vec<String>,
    pub resolved: bool,
    /// GitHub says it was made on an older revision of the file.
    pub outdated: bool,
    /// What was said in it, oldest first.
    pub remarks: Vec<LineRemark>,
}

/// One remark of a [`LineThread`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LineRemark {
    pub author: String,
    pub body: String,
}
