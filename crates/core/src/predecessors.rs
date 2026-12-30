//! The dependency tree of an issue and the edit of what it follows: which
//! issues sit on each side, which of them hold the issue back, which issues
//! may be followed without closing a cycle, and the draft that is saved as one
//! list. The Issues details of the window show what is decided here.
use std::collections::{BTreeMap, BTreeSet};

use tsumugi_model::{EnvironmentId, LocalIssue, LocalIssueState};
use tsumugi_protocol::{Answer, Ask, ISSUE_AFTER_EDIT};

use crate::host::{Hosts, Link};
use crate::standing::Tone;

/// Which way along the follows the tree is walked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// The issues an issue follows: its predecessors.
    Before,
    /// The issues that follow an issue: its successors.
    After,
}

/// One issue of the tree, as the edge to the issue it hangs from reads.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub id: String,
    /// 0 when the work host sent none.
    pub number: u64,
    pub title: String,
    pub state: LocalIssueState,
    /// The state with how it ended, as the lists word it.
    pub standing: String,
    pub tone: Tone,
    /// Whether the edge still holds the later of the two issues back from
    /// starting: the earlier one is not done or closed.
    pub blocking: bool,
    /// How many issues hang from this one on the same side.
    pub more: usize,
    /// The issue is already above it on the path walked, so the row is shown
    /// but not opened again.
    pub repeated: bool,
}

/// The issues on `side` of the issue `of`, finished ones too, in the order
/// the work host lists them (a predecessor list in the order chosen). `path`
/// holds the ids from the issue the tree began at down to `of`. One that is
/// gone is left out.
pub fn rows(all: &[LocalIssue], of: &str, side: Side, path: &[String]) -> Vec<Row> {
    let Some(issue) = all.iter().find(|issue| issue.id == of) else {
        return Vec::new();
    };
    let reached = match side {
        Side::Before => issue.followed(all),
        Side::After => issue.followers(all),
    };
    reached
        .into_iter()
        .map(|next| Row {
            id: next.id.clone(),
            number: next.number,
            title: next.title.clone(),
            state: next.state,
            standing: next.standing().into(),
            tone: crate::tone::local_issue(next),
            blocking: match side {
                Side::Before => next.holds_back(),
                Side::After => issue.holds_back(),
            },
            more: match side {
                Side::Before => next.followed(all).len(),
                Side::After => next.followers(all).len(),
            },
            repeated: path.contains(&next.id),
        })
        .collect()
}

/// The issues of `all` that `issue` can be given to follow whose number or
/// title match `query`: not the issue itself, not one that follows it even
/// through others, which would close a cycle, and not one in `chosen`. The
/// work host takes any other, whichever directory or state, and the ones taken
/// off the lists too. `query` is a number, with or without `#`, matching the
/// start of a number, or words found anywhere in a title in any case; empty
/// offers all.
pub fn candidates<'a>(
    all: &'a [LocalIssue],
    issue: &str,
    chosen: &[String],
    query: &str,
) -> Vec<&'a LocalIssue> {
    candidates_from(
        all.iter()
            .map(|i| (i, i.id.as_str(), i.number, i.title.as_str())),
        all.iter()
            .flat_map(|i| i.after.iter().map(move |id| (id.as_str(), i.id.as_str()))),
        issue,
        chosen,
        query,
    )
}

/// Rows (value, id, number, title) in display order and edges from predecessor
/// to successor. Only the first row for each id participates in the search.
pub fn candidates_from<'a, T: 'a>(
    rows: impl IntoIterator<Item = (&'a T, &'a str, u64, &'a str)>,
    edges: impl IntoIterator<Item = (&'a str, &'a str)>,
    issue: &str,
    chosen: &[String],
    query: &str,
) -> Vec<&'a T> {
    let mut successors = BTreeMap::<_, Vec<_>>::new();
    for (before, after) in edges {
        successors.entry(before).or_default().push(after);
    }
    let mut barred = BTreeSet::from([issue]);
    let mut frontier = vec![issue];
    while let Some(id) = frontier.pop() {
        for next in successors.remove(id).into_iter().flatten() {
            if barred.insert(next) {
                frontier.push(next);
            }
        }
    }
    barred.extend(chosen.iter().map(String::as_str));
    let query = query.trim();
    let hashed = query.strip_prefix('#');
    let digits = hashed.unwrap_or(query);
    let by_number = !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit());
    let words = query.to_lowercase();
    rows.into_iter()
        .filter(|(_, id, _, _)| barred.insert(*id))
        .filter(|(_, _, number, title)| {
            query.is_empty()
                || (by_number && *number != 0 && number.to_string().starts_with(digits))
                || (hashed.is_none() && title.to_lowercase().contains(&words))
        })
        .map(|(row, ..)| row)
        .collect()
}

/// What saving a draft would do, for the person to confirm.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Changes {
    /// Ids the draft holds that the issue did not follow, in the order chosen.
    pub added: Vec<String>,
    /// Ids the issue followed that the draft no longer holds.
    pub removed: Vec<String>,
    /// The issue followed some and the draft leaves it following none:
    /// saving frees it.
    pub cleared: bool,
}

impl Changes {
    /// Whether saving would change anything.
    pub fn any(&self) -> bool {
        !self.added.is_empty() || !self.removed.is_empty()
    }
}

/// The predecessors of an issue being edited: the list the person was looking
/// at, which a save is checked against, and what they have made of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Draft {
    issue: Option<String>,
    original: Vec<String>,
    current: Vec<String>,
}

impl Draft {
    /// Restore an edit whose caller handles saving the issue separately.
    pub fn from_lists(original: Vec<String>, current: Vec<String>) -> Self {
        Self {
            issue: None,
            original,
            current,
        }
    }

    pub fn original(&self) -> &[String] {
        &self.original
    }

    pub fn into_lists(self) -> (Vec<String>, Vec<String>) {
        (self.original, self.current)
    }

    /// A draft of `issue` as it stands, with no edit yet.
    pub fn of(issue: &LocalIssue) -> Self {
        Self {
            issue: Some(issue.id.clone()),
            original: issue.after.clone(),
            current: issue.after.clone(),
        }
    }

    /// The ids the draft would save, in the order chosen.
    pub fn current(&self) -> &[String] {
        &self.current
    }

    /// Add `id` at the end; one already held stays where it is.
    pub fn add(&mut self, id: &str) {
        if !self.current.iter().any(|held| held == id) {
            self.current.push(id.into());
        }
    }

    /// Take `id` out; the others stay.
    pub fn remove(&mut self, id: &str) {
        self.current.retain(|held| held != id);
    }

    /// Hold none: saving frees the issue. Not [`Draft::revert`], which gives
    /// the edits up.
    pub fn clear(&mut self) {
        self.current.clear();
    }

    /// Undo every edit.
    pub fn revert(&mut self) {
        self.current = self.original.clone();
    }

    /// What saving would change, compared as sets as the work host does.
    pub fn changes(&self) -> Changes {
        Changes {
            added: self
                .current
                .iter()
                .filter(|id| !self.original.contains(id))
                .cloned()
                .collect(),
            removed: self
                .original
                .iter()
                .filter(|id| !self.current.contains(id))
                .cloned()
                .collect(),
            cleared: self.current.is_empty() && !self.original.is_empty(),
        }
    }

    /// Whether the issue follows other issues now than the draft was begun
    /// from: it was changed elsewhere, and a save would be refused.
    pub fn is_stale(&self, latest: &LocalIssue) -> bool {
        !tsumugi_model::same_predecessor_set(self.original(), &latest.after)
    }

    /// Begin again from the latest, dropping the edits.
    pub fn reload(&mut self, latest: &LocalIssue) {
        *self = Self::of(latest);
    }

    /// The ask that saves the draft, checked against the list it began from;
    /// none for a detached draft or when nothing would change.
    pub fn ask(&self) -> Option<Ask> {
        let issue = self.issue.as_ref()?;
        self.changes().any().then(|| Ask::OrderLocalIssue {
            id: issue.clone(),
            priority: None,
            after: Some(self.current.clone()),
            expected_after: Some(self.original.clone()),
        })
    }
}

/// What the work host made of a save.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Saved,
    /// Refused or never confirmed: nothing is known to be saved. The draft is
    /// kept; `stale` says the list was changed elsewhere meanwhile, so the
    /// latest is to be loaded before trying again.
    Refused {
        text: String,
        stale: bool,
    },
}

/// Read the answer to [`Draft::ask`].
pub fn verdict(answer: Answer) -> Verdict {
    match answer {
        Answer::Done => Verdict::Saved,
        Answer::Failed { text } | Answer::Unconfirmed { text } => Verdict::Refused {
            stale: text.contains("changed elsewhere"),
            text,
        },
        _ => Verdict::Refused {
            text: "The work host did not confirm the issue change".into(),
            stale: false,
        },
    }
}

/// Whether the work host of `environment` takes a save checked against the
/// list the window saw: it speaks protocol 61.
pub fn can_edit(hosts: &Hosts, environment: &EnvironmentId) -> bool {
    matches!(
        hosts.get(environment).map(|host| &host.link),
        Some(Link::Ready { version }) if *version >= ISSUE_AFTER_EDIT
    )
}

#[cfg(test)]
mod tests {
    use tsumugi_model::Priority;
    use tsumugi_protocol::Version;

    use super::*;

    #[test]
    fn candidates_from_board_rows_keep_the_first_match_per_id_in_order() {
        let rows = ["root", "next", "last", "chosen", "z", "a", "z"];
        let entries = rows.iter().map(|id| (id, *id, 123, "Title"));
        let edges = [("root", "next"), ("next", "last"), ("last", "next")];
        assert_eq!(
            candidates_from(entries, edges, "root", &["chosen".into()], " #12 "),
            vec![&"z", &"a"]
        );
    }

    #[test]
    fn draft_lists_round_trip_without_an_issue_to_save() {
        let original = vec!["a".into(), "b".into()];
        let current = vec!["c".into(), "a".into()];
        let draft = Draft::from_lists(original.clone(), current.clone());
        assert_eq!(draft.original(), original);
        assert_eq!(draft.current(), current);
        assert!(draft.ask().is_none());
        assert_eq!(draft.into_lists(), (original, current));
    }

    fn issue(id: &str, number: u64, state: LocalIssueState, after: &[&str]) -> LocalIssue {
        LocalIssue {
            times: Default::default(),
            hidden: false,
            number,
            members: Vec::new(),
            project: None,
            id: id.into(),
            dir: "/code".into(),
            title: format!("Title of {id}"),
            body: String::new(),
            state,
            record: None,
            session: None,
            error: None,
            schedule: None,
            attempts: Vec::new(),
            priority: Priority::Normal,
            after: after.iter().map(|id| (*id).into()).collect(),
            bot: None,
            requester: None,
        }
    }

    fn ids(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).into()).collect()
    }

    fn numbers(rows: &[Row]) -> Vec<(u64, bool)> {
        rows.iter().map(|row| (row.number, row.blocking)).collect()
    }

    /// 1 <- 2 <- 3 <- 4, an unrelated 5, and 6 which follows 2.
    fn all() -> Vec<LocalIssue> {
        use LocalIssueState::*;
        vec![
            issue("a", 1, Done, &[]),
            issue("b", 2, Open, &["a"]),
            issue("c", 3, Open, &["b"]),
            issue("d", 4, Open, &["c"]),
            issue("e", 5, Open, &[]),
            issue("f", 6, Open, &["b"]),
        ]
    }

    #[test]
    fn a_chain_is_walked_one_level_at_a_time_both_ways() {
        let all = all();
        let before = rows(&all, "c", Side::Before, &ids(&["c"]));
        assert_eq!(numbers(&before), [(2, true)], "b is not finished");
        assert_eq!(before[0].more, 1, "and follows a");
        let deeper = rows(&all, "b", Side::Before, &ids(&["c", "b"]));
        assert_eq!(numbers(&deeper), [(1, false)], "a is done");
        assert_eq!(deeper[0].more, 0);
        assert_eq!(deeper[0].state, LocalIssueState::Done);

        let after = rows(&all, "b", Side::After, &ids(&["b"]));
        assert_eq!(numbers(&after), [(3, true), (6, true)], "b holds both back");
        assert_eq!(after[0].more, 1, "d follows c");
        // What a done issue's followers wait for is nothing.
        let after_done = rows(&all, "a", Side::After, &ids(&["a"]));
        assert_eq!(numbers(&after_done), [(2, false)]);
    }

    #[test]
    fn predecessors_keep_the_order_chosen_finished_ones_stay_and_a_gone_one_is_left_out() {
        use LocalIssueState::*;
        let all = vec![
            issue("a", 1, Done, &[]),
            issue("b", 2, Open, &[]),
            issue("c", 3, Closed, &[]),
            issue("d", 4, Failed, &[]),
            issue("e", 5, Open, &["gone", "d", "a", "c", "b"]),
        ];
        let before = rows(&all, "e", Side::Before, &ids(&["e"]));
        assert_eq!(
            numbers(&before),
            [(4, true), (1, false), (3, false), (2, true)],
            "a failed one still holds it back; done and closed ones do not"
        );
        assert!(rows(&all, "nothing", Side::Before, &[]).is_empty());
    }

    #[test]
    fn the_same_issue_can_hang_under_two_paths_but_is_not_opened_again_below_itself() {
        let all = all();
        // f and c both follow b, so b is a row under each.
        assert_eq!(rows(&all, "f", Side::Before, &ids(&["f"]))[0].id, "b");
        assert_eq!(rows(&all, "c", Side::Before, &ids(&["c"]))[0].id, "b");
        let repeated = rows(&all, "c", Side::Before, &ids(&["b", "c"]));
        assert!(repeated[0].repeated, "b is already on the path");
        assert!(!rows(&all, "c", Side::Before, &ids(&["c"]))[0].repeated);
    }

    #[test]
    fn a_row_is_drawn_in_the_tone_of_its_state() {
        let all = all();
        let rows = rows(&all, "b", Side::Before, &ids(&["b"]));
        assert_eq!(rows[0].tone, Tone::Done);
        assert_eq!(rows[0].standing, all[0].standing());
    }

    fn found(all: &[LocalIssue], issue: &str, chosen: &[&str], query: &str) -> Vec<u64> {
        candidates(all, issue, &ids(chosen), query)
            .iter()
            .map(|issue| issue.number)
            .collect()
    }

    #[test]
    fn candidates_leave_out_the_issue_itself_what_follows_it_even_through_others_and_what_is_chosen()
     {
        let all = all();
        // b is followed by c and f, and through c by d.
        assert_eq!(found(&all, "b", &[], ""), [1, 5]);
        assert_eq!(found(&all, "a", &[], ""), [5]);
        assert_eq!(found(&all, "e", &[], ""), [1, 2, 3, 4, 6]);
        assert_eq!(found(&all, "d", &["a", "f"], ""), [2, 3, 5]);
        assert_eq!(found(&all, "unknown", &[], ""), [1, 2, 3, 4, 5, 6]);
    }

    #[test]
    fn candidates_are_found_by_number_with_or_without_the_hash_or_by_words_of_the_title() {
        let all = all();
        assert_eq!(found(&all, "d", &[], "#2"), [2]);
        assert_eq!(found(&all, "d", &[], "2"), [2]);
        assert_eq!(found(&all, "d", &[], " #5 "), [5]);
        assert!(found(&all, "d", &[], "#9").is_empty());
        assert_eq!(found(&all, "d", &[], "title of B"), [2]);
        assert_eq!(found(&all, "d", &[], "OF"), [1, 2, 3, 5, 6]);
        assert!(found(&all, "d", &[], "#title").is_empty());
        assert!(found(&all, "d", &[], "nothing like it").is_empty());
    }

    #[test]
    fn a_number_matches_the_start_of_a_number_and_a_digit_also_matches_a_title() {
        use LocalIssueState::Open;
        let mut all = vec![issue("a", 12, Open, &[]), issue("b", 120, Open, &[])];
        all[1].title = "Retry 3 times".into();
        assert_eq!(found(&all, "x", &[], "12"), [12, 120]);
        assert_eq!(found(&all, "x", &[], "#120"), [120]);
        assert_eq!(found(&all, "x", &[], "3"), [120]);
    }

    #[test]
    fn issues_taken_off_the_lists_are_offered_too() {
        let mut all = all();
        all[4].hidden = true;
        assert_eq!(found(&all, "a", &[], ""), [5]);
    }

    #[test]
    fn a_draft_adds_and_removes_one_predecessor_at_a_time() {
        let mut draft = Draft::of(&issue("x", 9, LocalIssueState::Open, &["a", "b", "c"]));
        assert!(!draft.changes().any());
        assert_eq!(draft.ask(), None, "nothing to save");

        draft.add("d");
        draft.add("d");
        draft.add("a");
        assert_eq!(draft.current(), ids(&["a", "b", "c", "d"]));
        draft.remove("b");
        draft.remove("nothing");
        assert_eq!(draft.current(), ids(&["a", "c", "d"]));
        assert_eq!(
            draft.changes(),
            Changes {
                added: ids(&["d"]),
                removed: ids(&["b"]),
                cleared: false,
            }
        );
        // Saving sends the whole list, checked against the one begun from.
        assert_eq!(
            draft.ask(),
            Some(Ask::OrderLocalIssue {
                id: "x".into(),
                priority: None,
                after: Some(ids(&["a", "c", "d"])),
                expected_after: Some(ids(&["a", "b", "c"])),
            })
        );
    }

    #[test]
    fn removing_what_was_added_or_adding_back_what_was_removed_changes_nothing() {
        let mut draft = Draft::of(&issue("x", 9, LocalIssueState::Open, &["a", "b"]));
        draft.add("c");
        draft.remove("c");
        assert!(!draft.changes().any());
        draft.remove("a");
        draft.add("a");
        assert_eq!(draft.current(), ids(&["b", "a"]));
        assert!(!draft.changes().any(), "the order alone is no change");
        assert_eq!(draft.ask(), None);
    }

    #[test]
    fn clearing_all_frees_the_issue_and_reverting_gives_up_the_edits_which_are_not_the_same() {
        let mut draft = Draft::of(&issue("x", 9, LocalIssueState::Open, &["a", "b"]));
        draft.add("c");
        let mut cleared = draft.clone();
        cleared.clear();
        assert_eq!(
            cleared.changes(),
            Changes {
                added: Vec::new(),
                removed: ids(&["a", "b"]),
                cleared: true,
            }
        );
        // An empty list is saved, which frees the issue.
        assert_eq!(
            cleared.ask(),
            Some(Ask::OrderLocalIssue {
                id: "x".into(),
                priority: None,
                after: Some(Vec::new()),
                expected_after: Some(ids(&["a", "b"])),
            })
        );
        draft.revert();
        assert_eq!(draft.current(), ids(&["a", "b"]));
        assert_eq!(draft.ask(), None);
        cleared.revert();
        assert_eq!(cleared.current(), ids(&["a", "b"]));
    }

    #[test]
    fn clearing_an_issue_that_followed_nothing_is_no_change() {
        let mut draft = Draft::of(&issue("x", 9, LocalIssueState::Open, &[]));
        draft.clear();
        assert_eq!(draft.changes(), Changes::default());
        assert_eq!(draft.ask(), None);
        draft.add("a");
        assert_eq!(draft.changes().added, ids(&["a"]));
        assert!(!draft.changes().cleared);
    }

    #[test]
    fn a_draft_is_stale_when_the_issue_follows_other_issues_now_and_a_reload_drops_the_edits() {
        let mut draft = Draft::of(&issue("x", 9, LocalIssueState::Open, &["a", "b"]));
        draft.add("c");
        // The same ones in another order is no change elsewhere.
        assert!(!draft.is_stale(&issue("x", 9, LocalIssueState::Open, &["b", "a"])));
        let latest = issue("x", 9, LocalIssueState::Open, &["a", "d"]);
        assert!(draft.is_stale(&latest));
        assert_eq!(
            draft.current(),
            ids(&["a", "b", "c"]),
            "kept until reloaded"
        );
        draft.reload(&latest);
        assert_eq!(draft.current(), ids(&["a", "d"]));
        assert!(!draft.is_stale(&latest));
        assert_eq!(draft.ask(), None);
    }

    #[test]
    fn a_refused_or_unanswered_save_is_not_saved_and_says_whether_the_list_was_stale() {
        assert_eq!(verdict(Answer::Done), Verdict::Saved);
        let cycle = "Issue #1 cannot follow #3: #3 already follows #1 (via #2)".to_string();
        assert_eq!(
            verdict(Answer::Failed {
                text: cycle.clone()
            }),
            Verdict::Refused {
                text: cycle,
                stale: false
            }
        );
        let stale = "Issue #1's predecessors were changed elsewhere; reload and try again";
        assert_eq!(
            verdict(Answer::Failed { text: stale.into() }),
            Verdict::Refused {
                text: stale.into(),
                stale: true
            }
        );
        assert!(matches!(
            verdict(Answer::Unconfirmed {
                text: "gone".into()
            }),
            Verdict::Refused { stale: false, .. }
        ));
        assert!(matches!(
            verdict(Answer::DraftConsumed { cleared: true }),
            Verdict::Refused { .. }
        ));
    }

    #[test]
    fn the_draft_is_kept_across_a_refusal_for_another_try() {
        let mut draft = Draft::of(&issue("x", 9, LocalIssueState::Open, &["a"]));
        draft.add("b");
        let before = draft.clone();
        let refused = verdict(Answer::Failed { text: "no".into() });
        assert!(matches!(refused, Verdict::Refused { .. }));
        // Nothing of the answer reaches the draft: it still saves what it did.
        assert_eq!(draft, before);
        assert!(draft.ask().is_some());
    }

    #[test]
    fn only_a_work_host_of_protocol_61_takes_an_edit() {
        use crate::host::Hosts;
        let mut hosts = Hosts::default();
        let environment = hosts.environment.clone();
        assert!(!can_edit(&hosts, &environment), "still opening");
        for (version, takes) in [(ISSUE_AFTER_EDIT.0 - 1, false), (ISSUE_AFTER_EDIT.0, true)] {
            hosts.own_mut().link = Link::Ready {
                version: Version(version),
            };
            assert_eq!(can_edit(&hosts, &environment), takes, "version {version}");
        }
        hosts.own_mut().link = Link::Refused {
            versions: Vec::new(),
        };
        assert!(!can_edit(&hosts, &environment));
        assert!(!can_edit(&hosts, &EnvironmentId::new("elsewhere")));
    }
}
