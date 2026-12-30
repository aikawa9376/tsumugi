//! A request kept locally until an agent session has worked on it.
use std::{ops::Range, path::PathBuf};

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use serde::{Deserialize, Serialize};

use crate::SessionId;

/// Candidate issue numbers in prose, with the original range of each tag.
pub fn issue_references(text: &str) -> impl Iterator<Item = (Range<usize>, u64)> {
    text.split_inclusive(char::is_whitespace)
        .scan(0, |start, word| {
            let at = *start;
            *start += word.len();
            Some((at, word))
        })
        .flat_map(|(at, word)| {
            let scheme = word.find("://");
            let url = url_prefix(word);
            word.match_indices('#').filter_map(move |(hash, _)| {
                let before = &word[..hash];
                if before.chars().next_back().is_some_and(issue_word_char)
                    || scheme.is_some_and(|scheme| hash > scheme)
                    || url
                {
                    return None;
                }
                let digits = &word[hash + 1..];
                let len = digits.bytes().take_while(u8::is_ascii_digit).count();
                if digits[len..].chars().next().is_some_and(issue_word_char) {
                    return None;
                }
                let number = digits[..len].parse::<u64>().ok().filter(|n| *n != 0)?;
                Some((at + hash..at + hash + 1 + len, number))
            })
        })
}

fn issue_word_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

pub(crate) fn url_prefix(word: &str) -> bool {
    let word = word.trim_start_matches(|c: char| !c.is_ascii_alphanumeric());
    ["www.", "mailto:"].iter().any(|prefix| {
        word.get(..prefix.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
    })
}

/// Ranges in a Markdown request that can be linked while drawing its source.
pub fn markdown_issue_references(text: &str) -> Vec<(Range<usize>, u64)> {
    let mut candidates = issue_references(text).peekable();
    let mut found = Vec::new();
    let mut links = 0;
    let mut code_block = false;
    let options =
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    for (event, source) in Parser::new_ext(text, options).into_offset_iter() {
        match event {
            Event::Start(Tag::CodeBlock(_)) => code_block = true,
            Event::End(TagEnd::CodeBlock) => code_block = false,
            Event::Start(Tag::Link { .. } | Tag::Image { .. }) => links += 1,
            Event::End(TagEnd::Link | TagEnd::Image) => links -= 1,
            Event::Text(_) | Event::Code(_) if !code_block && links == 0 => {
                while let Some((range, _)) = candidates.peek()
                    && range.start < source.end
                {
                    let (range, number) = candidates.next().unwrap();
                    if range.start >= source.start && range.end <= source.end {
                        found.push((range, number));
                    }
                }
            }
            _ => {}
        }
    }
    found
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewLocalIssue {
    pub id: String,
    pub dir: PathBuf,
    pub title: String,
    pub body: String,
    /// The project it is a task of, by id; none for an issue of its
    /// directory alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    #[serde(default, skip_serializing_if = "Priority::is_normal")]
    pub priority: Priority,
    /// The issues it follows, each by its number or the start of its id.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub after: Vec<String>,
    /// The bot of its project it is led as, by id; none for a task led by
    /// no bot, and for an issue of no project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalIssue {
    pub id: String,
    /// The short, stable number a person types to name it, never given to
    /// another issue; 0 when the host that told of it did not number it.
    #[serde(default)]
    pub number: u64,
    pub dir: PathBuf,
    pub title: String,
    pub body: String,
    pub state: LocalIssueState,
    pub record: Option<SessionId>,
    /// The terminal of its session, once one has been attached.
    pub session: Option<String>,
    pub error: Option<String>,
    /// The schedule that queued it, by id, when one did.
    pub schedule: Option<String>,
    /// The attempts it was last started as, each in a worktree of its own;
    /// none when one session works it where it is.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attempts: Vec<Attempt>,
    /// The project it is a task of, by id; none for an issue of its
    /// directory alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// The worktrees made for it as a task, one for each repository it
    /// changes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub members: Vec<crate::project::TaskMember>,
    #[serde(default, skip_serializing_if = "Priority::is_normal")]
    pub priority: Priority,
    /// The issues it follows, by id: it is to be worked once each is done
    /// or closed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub after: Vec<String>,
    /// The bot of its project that leads it, by id; none for a task led by
    /// no bot, and for an issue of no project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot: Option<String>,
    /// Whether a person took it off the lists, which changes nothing else of
    /// it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    /// The session that queued it with a tool of Tsumugi; none for a task the
    /// user started from a window, the command line or the phone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requester: Option<Requester>,
    #[serde(default, skip_serializing_if = "IssueTimes::is_unknown")]
    pub times: IssueTimes,
}

/// When what happened to an issue, in milliseconds since the Unix epoch; each
/// is none where the host kept no time of it, as of an issue from before it
/// kept any.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssueTimes {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_ms: Option<u64>,
    /// When its title or request was last changed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edited_ms: Option<u64>,
    /// When it came to the state it is in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state_ms: Option<u64>,
}

impl IssueTimes {
    pub fn is_unknown(&self) -> bool {
        *self == Self::default()
    }
}

/// The session that queued a task, and where its reports now go. The work
/// host works out the last, so that no client has to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Requester {
    /// The session that queued the task, by its record, whether it lives or
    /// has ended.
    pub session: SessionId,
    /// The bot, by id, whose Home Chat that session was; none for a session
    /// that is no bot's Home Chat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot: Option<String>,
    /// What to call the requester: its bot's name when it was a Home Chat,
    /// else the session's own name.
    #[serde(default)]
    pub name: String,
    /// The session that holds the task's reports and notices now, by its
    /// record: the requester while it lives, else the bot's current Home
    /// Chat; none when the requester ended and was no bot's, or the bot has
    /// no Home Chat running.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub holder: Option<SessionId>,
}

/// How soon an issue is to be worked beside the others of its machine.
/// Declared from the first to the last, so that sorting puts the first up.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Default,
    Serialize,
    Deserialize,
    schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Priority {
    High,
    #[default]
    Normal,
    Low,
}

impl Priority {
    pub const ALL: [Self; 3] = [Self::High, Self::Normal, Self::Low];

    pub fn word(self) -> &'static str {
        match self {
            Self::High => "high",
            Self::Normal => "normal",
            Self::Low => "low",
        }
    }

    pub fn parse(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.word() == word)
    }

    /// Its place in the order, the database's way of keeping it: 0 is first.
    pub fn rank(self) -> i64 {
        self as i64
    }

    pub fn from_rank(rank: i64) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.rank() == rank)
    }

    pub fn is_normal(&self) -> bool {
        *self == Self::Normal
    }
}

impl LocalIssue {
    /// Its number as it is written in a row, as `#12`; none when it has no
    /// number.
    pub fn tag(&self) -> Option<String> {
        (self.number > 0).then(|| format!("#{}", self.number))
    }

    /// The issues it follows, of `all`, finished ones too, in the order they
    /// were chosen: its direct predecessors. One that is gone is left out.
    pub fn followed<'a>(&self, all: &'a [LocalIssue]) -> Vec<&'a LocalIssue> {
        self.after
            .iter()
            .filter_map(|id| all.iter().find(|issue| issue.id == *id))
            .collect()
    }

    /// The issues of `all` that follow it, in the order of `all`: its direct
    /// followers, whatever their state.
    pub fn followers<'a>(&self, all: &'a [LocalIssue]) -> Vec<&'a LocalIssue> {
        all.iter()
            .filter(|issue| issue.after.contains(&self.id))
            .collect()
    }

    /// Whether, as an issue another follows, it still holds that one back:
    /// until it is done or closed.
    pub fn holds_back(&self) -> bool {
        self.state.holds_back()
    }

    /// The issues it follows that are not finished, of `all`: what a person
    /// or an agent has yet to wait for. An issue it follows that is gone no
    /// longer holds it back.
    pub fn waiting_on<'a>(&self, all: &'a [LocalIssue]) -> Vec<&'a LocalIssue> {
        let mut waiting = self.followed(all);
        waiting.retain(|issue| issue.holds_back());
        waiting
    }

    /// The task's own worktrees that stayed when it ended, each with why:
    /// an orphan's, which the user is to deal with. None while it works.
    pub fn orphaned(&self) -> Vec<(&crate::project::TaskMember, &str)> {
        if self.state.is_active() {
            return Vec::new();
        }
        self.members
            .iter()
            .filter_map(|m| m.kept.as_deref().map(|why| (m, why)))
            .collect()
    }

    /// Whether a session was ever started for it, as a task is listed by:
    /// an open one is saved, not started, however often it was; one done,
    /// closed or cancelled has been started only if a leader or an attempt
    /// was recorded, which closing or marking it done from the saved state
    /// never does.
    pub fn was_started(&self) -> bool {
        match self.state {
            LocalIssueState::Open => false,
            LocalIssueState::Done | LocalIssueState::Closed | LocalIssueState::Cancelled => {
                self.record.is_some() || !self.attempts.is_empty()
            }
            _ => true,
        }
    }

    /// Whether it ended with worktrees of its own left behind.
    pub fn is_orphan(&self) -> bool {
        !self.orphaned().is_empty()
    }

    /// The worktrees [`Self::orphaned`] lists that hold commits the main
    /// checkout does not: the ones that make a task unmerged. A worktree that
    /// stayed for another reason, with changes not committed or locked, is
    /// left, not unmerged.
    pub fn unmerged(&self) -> Vec<(&crate::project::TaskMember, &str)> {
        self.orphaned()
            .into_iter()
            .filter(|(_, why)| crate::project::kept_unmerged(why))
            .collect()
    }

    /// How it stands in words: its state's, followed by `unmerged worktree` once it
    /// ended with worktrees of its own left behind that hold commits the main
    /// checkout lacks, or `worktree left` for any other that stayed. Work not
    /// yet merged is how most tasks end, so it is said beside how the task
    /// ended rather than in place of it.
    pub fn standing(&self) -> &'static str {
        if !self.is_orphan() {
            return self.state.word();
        }
        let unmerged = !self.unmerged().is_empty();
        match (self.state, unmerged) {
            (LocalIssueState::Done, true) => "done · unmerged worktree",
            (LocalIssueState::Failed, true) => "failed · unmerged worktree",
            (LocalIssueState::Cancelled, true) => "cancelled · unmerged worktree",
            (LocalIssueState::Closed, true) => "closed · unmerged worktree",
            (_, true) => "unmerged worktree",
            (LocalIssueState::Done, false) => "done · worktree left",
            (LocalIssueState::Failed, false) => "failed · worktree left",
            (LocalIssueState::Cancelled, false) => "cancelled · worktree left",
            (LocalIssueState::Closed, false) => "closed · worktree left",
            (_, false) => "worktree left",
        }
    }
}

/// One way to try an issue: the profile to start, its default when none is
/// named, and the model, the profile's own when none is named.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TryAs {
    /// The profile it starts from, by id (see `models`); the default profile when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    /// A model the profile lists (see `models`); its default when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// A reasoning effort the model takes (see `models`); the profile's own
    /// when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
}

impl TryAs {
    /// `<profile>[:<model>]`, the way a command line names an attempt.
    pub fn parse(word: &str) -> Option<Self> {
        let (profile, model) = match word.split_once(':') {
            Some((profile, model)) => (profile.trim(), Some(model.trim())),
            None => (word.trim(), None),
        };
        if profile.is_empty() || model.is_some_and(str::is_empty) {
            return None;
        }
        Some(Self {
            profile: Some(profile.into()),
            model: model.map(Into::into),
            effort: None,
        })
    }
}

/// An attempt at an issue: a session started for it in a worktree made from
/// the commit every attempt of the issue starts from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attempt {
    /// Its place among the issue's attempts, from 1.
    pub number: u32,
    pub tried_as: TryAs,
    /// Only `Starting`, `Running`, `Waiting`, `Done` and `Failed`.
    pub state: LocalIssueState,
    pub record: Option<SessionId>,
    /// The terminal of its session, once one has been attached.
    pub session: Option<String>,
    /// The worktree its session works in, once it has one.
    pub worktree: Option<PathBuf>,
    /// The commit every attempt of the issue was made from.
    pub base: String,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LocalIssueState {
    Open,
    Queued,
    Starting,
    Running,
    Waiting,
    Done,
    Closed,
    Failed,
    Cancelled,
}

/// What can be done to a saved issue, by its own word.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalIssueAction {
    Start,
    Cancel,
    Retry,
    Close,
    Done,
    Reopen,
    Hide,
    Unhide,
    Delete,
}

impl LocalIssueAction {
    pub const ALL: [Self; 9] = [
        Self::Start,
        Self::Cancel,
        Self::Retry,
        Self::Close,
        Self::Done,
        Self::Reopen,
        Self::Hide,
        Self::Unhide,
        Self::Delete,
    ];

    pub fn word(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Cancel => "cancel",
            Self::Retry => "retry",
            Self::Close => "close",
            Self::Done => "done",
            Self::Reopen => "reopen",
            Self::Hide => "hide",
            Self::Unhide => "unhide",
            Self::Delete => "delete",
        }
    }

    pub fn parse(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|action| action.word() == word)
    }
}

impl LocalIssueState {
    pub const ALL: [Self; 9] = [
        Self::Open,
        Self::Queued,
        Self::Starting,
        Self::Running,
        Self::Waiting,
        Self::Done,
        Self::Closed,
        Self::Failed,
        Self::Cancelled,
    ];

    pub fn parse(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|state| state.word() == word)
    }

    pub fn word(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Queued => "queued",
            Self::Starting => "starting",
            Self::Running => "running",
            Self::Waiting => "waiting",
            Self::Done => "done",
            Self::Closed => "closed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }

    /// Whether an issue standing so can be closed, as given up, or marked
    /// done, as finished by hand: the same states for both.
    pub fn can_close(self) -> bool {
        matches!(
            self,
            Self::Open | Self::Queued | Self::Failed | Self::Cancelled
        )
    }

    pub fn can_reopen(self) -> bool {
        matches!(
            self,
            Self::Done | Self::Closed | Self::Failed | Self::Cancelled
        )
    }

    pub fn can_delete(self) -> bool {
        !self.is_active()
    }

    /// Whether an issue standing so can be taken off the lists: any but one
    /// at work, as with deleting.
    pub fn can_hide(self) -> bool {
        !self.is_active()
    }

    /// Whether its work is over for those that follow it: done by its
    /// agent or closed by a person.
    pub fn is_finished(self) -> bool {
        matches!(self, Self::Done | Self::Closed)
    }

    /// Whether this state prevents a following issue from starting.
    pub fn holds_back(self) -> bool {
        !self.is_finished()
    }

    /// Whether a session is at work on it, or about to be.
    pub fn is_active(self) -> bool {
        matches!(self, Self::Starting | Self::Running | Self::Waiting)
    }

    /// How an issue stands that its attempts, standing as `attempts`, work:
    /// worked while any works, waiting on the user while one waits and none
    /// works, done once every one has ended, and failed only when all have.
    pub fn of_attempts(attempts: &[Self]) -> Self {
        let any = |state: Self| attempts.contains(&state);
        if attempts.is_empty() || attempts.iter().all(|s| *s == Self::Failed) {
            Self::Failed
        } else if any(Self::Running) {
            Self::Running
        } else if any(Self::Waiting) {
            Self::Waiting
        } else if any(Self::Starting) {
            Self::Starting
        } else {
            Self::Done
        }
    }
}

/// Whether two predecessor lists name the same issues, regardless of order.
pub fn same_predecessor_set(a: &[String], b: &[String]) -> bool {
    a.iter().all(|id| b.contains(id)) && b.iter().all(|id| a.contains(id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn predecessor_sets_ignore_order_and_duplicates() {
        let ids = ["a".into(), "b".into()];
        assert!(same_predecessor_set(
            &ids,
            &["b".into(), "a".into(), "a".into()]
        ));
        assert!(!same_predecessor_set(&ids, &ids[..1]));
        assert!(!same_predecessor_set(&ids[..1], &ids));
    }

    #[test]
    fn every_state_and_action_is_read_back_from_its_word() {
        for state in LocalIssueState::ALL {
            assert_eq!(LocalIssueState::parse(state.word()), Some(state));
        }
        for action in LocalIssueAction::ALL {
            assert_eq!(LocalIssueAction::parse(action.word()), Some(action));
        }
        assert_eq!(LocalIssueState::parse("Open"), None);
        assert_eq!(LocalIssueAction::parse("remove"), None);
    }

    #[test]
    fn an_issue_stands_by_all_its_attempts_together() {
        use LocalIssueState::*;
        let cases: &[(&[LocalIssueState], LocalIssueState)] = &[
            (&[Running, Done], Running),
            (&[Waiting, Running], Running),
            (&[Waiting, Done], Waiting),
            (&[Starting, Done], Starting),
            (&[Starting, Waiting], Waiting),
            (&[Done, Failed], Done),
            (&[Done, Done], Done),
            (&[Failed, Failed], Failed),
            (&[Failed, Running], Running),
        ];
        for (attempts, want) in cases {
            assert_eq!(
                LocalIssueState::of_attempts(attempts),
                *want,
                "{attempts:?}"
            );
        }
    }

    #[test]
    fn a_task_done_closed_or_cancelled_was_started_only_if_a_leader_was_recorded() {
        use LocalIssueState::*;
        let leader = || Some(SessionId::new());
        for state in LocalIssueState::ALL {
            let saved = task(state, &[]);
            let with_leader = LocalIssue {
                record: leader(),
                ..task(state, &[])
            };
            let (unstarted, started) = match state {
                Open => (false, false),
                Done | Closed | Cancelled => (false, true),
                _ => (true, true),
            };
            assert_eq!(saved.was_started(), unstarted, "{state:?}");
            assert_eq!(with_leader.was_started(), started, "{state:?}");
        }
    }

    fn issue(id: &str, state: LocalIssueState, after: &[&str]) -> LocalIssue {
        LocalIssue {
            id: id.into(),
            number: 0,
            after: after.iter().map(|id| (*id).into()).collect(),
            project: None,
            members: Vec::new(),
            ..task(state, &[])
        }
    }

    #[test]
    fn an_issue_s_number_reads_as_a_hash_and_an_unnumbered_one_shows_none() {
        let numbered = LocalIssue {
            number: 12,
            ..issue("a", LocalIssueState::Open, &[])
        };
        assert_eq!(numbered.tag().as_deref(), Some("#12"));
        assert_eq!(issue("b", LocalIssueState::Open, &[]).tag(), None);
    }

    #[test]
    fn a_stored_issue_from_before_numbers_reads_as_unnumbered() {
        let mut json = serde_json::to_value(issue("a", LocalIssueState::Open, &[])).unwrap();
        json.as_object_mut().unwrap().remove("number");
        let read: LocalIssue = serde_json::from_value(json).unwrap();
        assert_eq!(read.number, 0);
    }

    #[test]
    fn a_priority_is_read_back_from_its_word_and_sorts_high_first() {
        for priority in Priority::ALL {
            assert_eq!(Priority::parse(priority.word()), Some(priority));
            assert_eq!(Priority::from_rank(priority.rank()), Some(priority));
        }
        assert_eq!(Priority::parse("High"), None);
        assert_eq!(Priority::default(), Priority::Normal);
        let mut all = [Priority::Low, Priority::High, Priority::Normal];
        all.sort();
        assert_eq!(all, Priority::ALL);
        assert_eq!(Priority::High.rank(), 0);
    }

    #[test]
    fn an_issue_waits_on_the_issues_it_follows_that_are_not_finished() {
        use LocalIssueState::*;
        let all = [
            issue("a", Done, &[]),
            issue("b", Closed, &[]),
            issue("c", Running, &[]),
            issue("d", Failed, &[]),
            issue("e", Open, &["a", "b", "c", "d", "gone"]),
        ];
        let waiting: Vec<_> = all[4]
            .waiting_on(&all)
            .iter()
            .map(|i| i.id.as_str())
            .collect();
        assert_eq!(waiting, ["c", "d"]);
        assert!(all[0].waiting_on(&all).is_empty());
    }

    #[test]
    fn an_issue_lists_the_issues_it_follows_and_the_issues_that_follow_it() {
        use LocalIssueState::*;
        // a <- b <- c, and d follows a and c, but names a ghost first.
        let all = [
            issue("a", Done, &[]),
            issue("b", Running, &["a"]),
            issue("c", Open, &["b"]),
            issue("d", Open, &["gone", "c", "a"]),
        ];
        let ids = |issues: Vec<&LocalIssue>| -> Vec<String> {
            issues.iter().map(|i| i.id.clone()).collect()
        };
        assert!(ids(all[0].followed(&all)).is_empty());
        assert_eq!(ids(all[1].followed(&all)), ["a"]);
        assert_eq!(ids(all[2].followed(&all)), ["b"]);
        // In the order chosen, finished ones kept, the gone one skipped.
        assert_eq!(ids(all[3].followed(&all)), ["c", "a"]);
        assert_eq!(ids(all[0].followers(&all)), ["b", "d"]);
        assert_eq!(ids(all[1].followers(&all)), ["c"]);
        assert_eq!(ids(all[2].followers(&all)), ["d"]);
        assert!(all[3].followers(&all).is_empty());
    }

    #[test]
    fn a_predecessor_holds_back_what_follows_it_until_it_is_finished() {
        use LocalIssueState::*;
        for (state, held) in [
            (Open, true),
            (Queued, true),
            (Running, true),
            (Failed, true),
            (Cancelled, true),
            (Done, false),
            (Closed, false),
        ] {
            assert_eq!(state.holds_back(), held);
            assert_eq!(issue("a", state, &[]).holds_back(), held, "{state:?}");
        }
        let all = [
            issue("a", Done, &[]),
            issue("b", Running, &[]),
            issue("c", Open, &["a", "b"]),
        ];
        assert_eq!(all[2].followed(&all).len(), 2);
        assert_eq!(all[2].waiting_on(&all).len(), 1);
    }

    #[test]
    fn an_issue_without_priority_or_followed_issues_is_read_as_normal_and_free() {
        let mut json = serde_json::to_value(issue("a", LocalIssueState::Open, &[])).unwrap();
        assert!(json.get("priority").is_none() && json.get("after").is_none());
        json["priority"] = "low".into();
        let read: LocalIssue = serde_json::from_value(json).unwrap();
        assert_eq!(read.priority, Priority::Low);
    }

    #[test]
    fn a_requester_is_left_out_when_none_and_read_back_when_named() {
        let mut issue = issue("a", LocalIssueState::Open, &[]);
        let json = serde_json::to_value(&issue).unwrap();
        assert!(json.get("requester").is_none());
        let requester = Requester {
            session: SessionId::new(),
            bot: Some("bot-1".into()),
            name: "Reviewer".into(),
            holder: None,
        };
        issue.requester = Some(requester.clone());
        let json = serde_json::to_value(&issue).unwrap();
        // The holder is left out too, as a host that tells none sends it.
        assert!(json["requester"].get("holder").is_none());
        let read: LocalIssue = serde_json::from_value(json).unwrap();
        assert_eq!(read.requester, Some(requester));
    }

    fn task(state: LocalIssueState, kept: &[Option<&str>]) -> LocalIssue {
        LocalIssue {
            times: Default::default(),
            hidden: false,
            id: "t".into(),
            number: 0,
            dir: "/tasks/t".into(),
            title: "t".into(),
            body: String::new(),
            state,
            record: None,
            session: None,
            error: None,
            schedule: None,
            attempts: Vec::new(),
            project: Some("p".into()),
            priority: Priority::Normal,
            after: Vec::new(),
            members: kept
                .iter()
                .enumerate()
                .map(|(n, why)| crate::project::TaskMember {
                    alias: format!("r{n}"),
                    path: format!("/tasks/t/r{n}").into(),
                    branch: format!("tsumugi/r{n}"),
                    base: String::new(),
                    ready: true,
                    error: None,
                    kept: why.map(Into::into),
                })
                .collect(),
            bot: None,
            requester: None,
        }
    }

    #[test]
    fn an_ended_task_with_a_worktree_left_behind_is_unmerged() {
        use LocalIssueState::*;
        let cases: &[(LocalIssueState, &[Option<&str>], &str)] = &[
            (
                Done,
                &[None, Some("2 commits not in the main checkout")],
                "done · unmerged worktree",
            ),
            (
                Failed,
                &[Some("1 commits not in the main checkout")],
                "failed · unmerged worktree",
            ),
            (
                Cancelled,
                &[Some("1 commits not in the main checkout")],
                "cancelled · unmerged worktree",
            ),
            (
                Done,
                &[Some("2 changed files, 1 commits not in the main checkout")],
                "done · unmerged worktree",
            ),
            (Done, &[None, None], "done"),
            (Done, &[], "done"),
            (Running, &[Some("2 changed files")], "running"),
            (Waiting, &[Some("2 changed files")], "waiting"),
        ];
        for (state, kept, want) in cases {
            assert_eq!(task(*state, kept).standing(), *want, "{state:?} {kept:?}");
        }
        let orphan = task(Done, &[None, Some("2 changed files")]);
        let left: Vec<_> = orphan
            .orphaned()
            .into_iter()
            .map(|(m, why)| (m.alias.as_str(), why))
            .collect();
        assert_eq!(left, [("r1", "2 changed files")]);
    }

    #[test]
    fn a_worktree_that_stayed_for_another_reason_than_commits_not_merged_is_left_not_unmerged() {
        use LocalIssueState::*;
        for why in ["2 changed files", "locked", "no branch is checked out"] {
            let task = task(Done, &[Some(why)]);
            assert!(task.is_orphan(), "{why}");
            assert!(task.unmerged().is_empty(), "{why}");
            assert_eq!(task.standing(), "done · worktree left", "{why}");
        }
        assert_eq!(
            task(Failed, &[Some("1 commits no remote has")]).standing(),
            "failed · worktree left"
        );
        assert_eq!(
            task(Waiting, &[Some("locked")]).standing(),
            "waiting",
            "a task at work is none"
        );
    }

    #[test]
    fn an_attempt_is_named_by_its_profile_and_maybe_a_model() {
        let named = |profile: &str, model: Option<&str>| TryAs {
            profile: Some(profile.into()),
            model: model.map(Into::into),
            effort: None,
        };
        assert_eq!(TryAs::parse("codex"), Some(named("codex", None)));
        assert_eq!(
            TryAs::parse("claude:opus"),
            Some(named("claude", Some("opus")))
        );
        assert_eq!(
            TryAs::parse("opencode:openai/gpt-5:high"),
            Some(named("opencode", Some("openai/gpt-5:high")))
        );
        assert_eq!(TryAs::parse(""), None);
        assert_eq!(TryAs::parse(":opus"), None);
        assert_eq!(TryAs::parse("codex:"), None);
    }
}

#[cfg(test)]
mod reference_tests {
    use super::*;

    #[test]
    fn references_require_word_boundaries_and_stay_out_of_urls() {
        let text = "See (#12), #012, issueは#12を, #19; foo#12 #12foo _#12 #12_ https://x/#12 www.x/#12 mailto:x#12 #18446744073709551616";
        let found: Vec<_> = issue_references(text)
            .map(|(range, number)| (&text[range], number))
            .collect();
        assert_eq!(found, [("#12", 12), ("#012", 12), ("#12", 12), ("#19", 19)]);
    }

    #[test]
    fn markdown_references_include_inline_code_but_skip_code_blocks_and_links() {
        let text = "See #12, `#19`, [#12](https://x/#12).\n\n> ~~~\n> #12\n> ~~~\n\n    #19\n";
        let found: Vec<_> = markdown_issue_references(text)
            .into_iter()
            .map(|(range, number)| (&text[range], number))
            .collect();
        assert_eq!(found, [("#12", 12), ("#19", 19)]);
    }
}
