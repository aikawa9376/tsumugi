//! Resuming a guided review in the diff tab: where the work host says the
//! guide was last read, what changed since the review point was confirmed,
//! and what the comments' spots read like when they were made. The window
//! draws these and performs the asks; nothing here is written by reading.
//!
//! Only the user's own navigation moves the position ([`Msg::MoveReviewPosition`]);
//! opening the tab, reading an answer or following an offer to continue never
//! does. A host that did not negotiate protocol 66 is never asked, and a view
//! that was never read draws nothing, so the guide works as it did before.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use tsumugi_model::EnvironmentId;
use tsumugi_model::repository::Rev;
use tsumugi_model::review::{Freshness, GuideDraft};
use tsumugi_model::review_resume::{
    CommentHistory, ResumeState, ReviewPosition, ReviewResume, ReviewSince, SpotNow,
};
use tsumugi_protocol::REVIEW_RESUME;

use crate::diff_view::DiffMode;
use crate::effect::Effect;
use crate::host::{Hosts, Link};
use crate::state::ViewState;

/// Whether the work host answers the resume asks: it negotiated protocol 66.
/// The window advertises every version it speaks, so a host that negotiated
/// it advertised it too.
pub fn supported(hosts: &Hosts, environment: &EnvironmentId) -> bool {
    matches!(
        hosts.get(environment).map(|host| &host.link),
        Some(Link::Ready { version }) if *version >= REVIEW_RESUME
    )
}

/// What one read of the work host asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Read {
    Resume,
    Since,
    History,
}

/// What the work host answered to one of the asks, as the window read it.
#[derive(Debug, Clone, PartialEq)]
pub enum Answered {
    Resume(Box<ReviewResume>),
    Moved {
        accepted: bool,
        resume: Box<ReviewResume>,
    },
    Since(Box<ReviewSince>),
    Confirmed {
        confirmed: bool,
        since: Box<ReviewSince>,
    },
    History(Vec<CommentHistory>),
}

/// What is known of one change's review, read from the work host.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ResumeView {
    /// The position as last read; a move says which revision it is based on.
    resume: Option<ReviewResume>,
    /// The user went on from it, or followed it: it is not offered again.
    taken: bool,
    /// The position another device moved to while this one tried to move.
    elsewhere: Option<ReviewPosition>,
    /// A move is on its way; the latest navigation after it waits.
    moving: bool,
    queued: Option<ReviewPosition>,
    since: Option<ReviewSince>,
    /// The list of changes since the confirmed point is open.
    changes_open: bool,
    history: Vec<CommentHistory>,
    /// Where the guide is to be brought to, taken by the window.
    jump: Option<ReviewPosition>,
    notice: Option<String>,
}

impl ResumeView {
    pub fn resume(&self) -> Option<&ReviewResume> {
        self.resume.as_ref()
    }

    /// The position to offer to continue at, until the user goes on.
    pub fn offer(&self) -> Option<&ReviewPosition> {
        match (&self.resume, self.taken) {
            (
                Some(ReviewResume {
                    state: ResumeState::Continue { position },
                    ..
                }),
                false,
            ) => Some(position),
            _ => None,
        }
    }

    /// Where another device moved to, when this one's move was refused.
    pub fn elsewhere(&self) -> Option<&ReviewPosition> {
        self.elsewhere.as_ref()
    }

    /// The position that no longer stands, with what is to be reviewed again.
    pub fn gone(&self) -> Option<&ResumeState> {
        match self.resume.as_ref().map(|r| &r.state) {
            Some(state @ ResumeState::Gone { .. }) => Some(state),
            _ => None,
        }
    }

    pub fn since(&self) -> Option<&ReviewSince> {
        self.since.as_ref()
    }

    pub fn changes_open(&self) -> bool {
        self.changes_open
    }

    pub fn notice(&self) -> Option<&str> {
        self.notice.as_deref()
    }

    /// The comments whose spot is worth showing beside what they said: not
    /// current, or read differently now, or edited since.
    pub fn history(&self) -> impl Iterator<Item = &CommentHistory> {
        self.history.iter().filter(|entry| {
            entry.freshness == Freshness::Outdated
                || !matches!(entry.now, SpotNow::Same { .. })
                || entry.first_text != entry.comment.text
        })
    }

    /// Nothing was read: an old host, or a diff not read as a guide.
    pub fn is_blank(&self) -> bool {
        self.resume.is_none() && self.since.is_none() && self.history.is_empty()
    }
}

/// The reviews known, one per worktree and change.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ResumeViews {
    each: HashMap<(EnvironmentId, PathBuf, Rev), ResumeView>,
}

impl ResumeViews {
    pub fn of(
        &self,
        environment: &EnvironmentId,
        worktree: &Path,
        rev: &Rev,
    ) -> Option<&ResumeView> {
        self.each
            .get(&(environment.clone(), worktree.to_path_buf(), rev.clone()))
    }

    fn entry(
        &mut self,
        environment: &EnvironmentId,
        worktree: &Path,
        rev: &Rev,
    ) -> &mut ResumeView {
        self.each
            .entry((environment.clone(), worktree.to_path_buf(), rev.clone()))
            .or_default()
    }

    fn existing(
        &mut self,
        environment: &EnvironmentId,
        worktree: &Path,
        rev: &Rev,
    ) -> Option<&mut ResumeView> {
        self.each
            .get_mut(&(environment.clone(), worktree.to_path_buf(), rev.clone()))
    }
}

/// The reads of a change read as a guide: where it was left, what changed
/// since it was confirmed and what the comments' spots were. None for a host
/// that does not speak them, or a diff not read in guide order.
pub(crate) fn reads(
    state: &ViewState,
    environment: &EnvironmentId,
    worktree: &Path,
    rev: &Rev,
) -> Vec<Effect> {
    if !supported(&state.hosts, environment)
        || state.content.diff_views.of(environment, worktree).mode != DiffMode::Guide
    {
        return Vec::new();
    }
    [Read::Resume, Read::Since, Read::History]
        .into_iter()
        .map(|what| Effect::ReadReview {
            environment: environment.clone(),
            worktree: worktree.to_path_buf(),
            rev: rev.clone(),
            what,
        })
        .collect()
}

/// The position of section `id` of the guide, as the user navigates to it by
/// the list of sections. None for the section of what the guide leaves out,
/// which the guide does not have.
pub fn section_position(draft: &GuideDraft, id: usize) -> Option<ReviewPosition> {
    let section = draft.sections.get(id)?;
    Some(ReviewPosition {
        section: id as u32,
        title: section.title.clone(),
        item: None,
        path: None,
    })
}

/// The position of the first item of the guide that names `path`. None for a
/// file the guide leaves out.
pub fn path_position(draft: &GuideDraft, path: &str) -> Option<ReviewPosition> {
    draft.sections.iter().enumerate().find_map(|(id, section)| {
        let item = section.items.iter().position(|item| item.path == path)?;
        Some(ReviewPosition {
            section: id as u32,
            title: section.title.clone(),
            item: Some(item as u32),
            path: Some(path.to_string()),
        })
    })
}

/// The user went to `position` of the guide: the one navigation that writes.
pub(crate) fn moved(
    state: &mut ViewState,
    environment: EnvironmentId,
    worktree: PathBuf,
    rev: Rev,
    position: ReviewPosition,
) -> Vec<Effect> {
    if !supported(&state.hosts, &environment) {
        return Vec::new();
    }
    let Some(view) = state.resume.existing(&environment, &worktree, &rev) else {
        return Vec::new();
    };
    view.taken = true;
    view.elsewhere = None;
    if view.moving {
        view.queued = Some(position);
        return Vec::new();
    }
    send_move(view, environment, worktree, rev, position)
}

fn send_move(
    view: &mut ResumeView,
    environment: EnvironmentId,
    worktree: PathBuf,
    rev: Rev,
    position: ReviewPosition,
) -> Vec<Effect> {
    // Without a guide, or before the position was read, there is nothing to
    // base a move on.
    let Some(ReviewResume {
        revision,
        guide: Some(guide),
        ..
    }) = view.resume.clone()
    else {
        return Vec::new();
    };
    view.moving = true;
    vec![Effect::MoveReviewPosition {
        environment,
        worktree,
        rev,
        guide,
        based_on: revision,
        position,
    }]
}

/// Bring the guide to the position the user was at; moves nothing.
pub(crate) fn continue_at(
    state: &mut ViewState,
    environment: EnvironmentId,
    worktree: PathBuf,
    rev: Rev,
) -> Vec<Effect> {
    if let Some(view) = state.resume.existing(&environment, &worktree, &rev)
        && let Some(position) = view.offer().or(view.elsewhere()).cloned()
    {
        view.taken = true;
        view.elsewhere = None;
        view.jump = Some(position);
    }
    Vec::new()
}

/// Bring the guide to a section or file the user chose from what is to be
/// reviewed again; the move that follows is the user's, sent separately.
pub(crate) fn go_to(
    state: &mut ViewState,
    environment: EnvironmentId,
    worktree: PathBuf,
    rev: Rev,
    position: ReviewPosition,
) -> Vec<Effect> {
    if let Some(view) = state.resume.existing(&environment, &worktree, &rev) {
        view.jump = Some(position.clone());
    }
    moved(state, environment, worktree, rev, position)
}

/// The window brought the guide to the position it was told to.
pub(crate) fn jumped(
    state: &mut ViewState,
    environment: EnvironmentId,
    worktree: PathBuf,
    rev: Rev,
) {
    if let Some(view) = state.resume.existing(&environment, &worktree, &rev) {
        view.jump = None;
    }
}

impl ResumeView {
    /// Where the guide is to be brought to; taken by [`jumped`].
    pub fn jump(&self) -> Option<&ReviewPosition> {
        self.jump.as_ref()
    }
}

pub(crate) fn show_changes(
    state: &mut ViewState,
    environment: EnvironmentId,
    worktree: PathBuf,
    rev: Rev,
    open: bool,
) {
    if let Some(view) = state.resume.existing(&environment, &worktree, &rev) {
        view.changes_open = open;
    }
}

/// Confirm the review point as the changes since it were shown: the token of
/// what was displayed, never another.
pub(crate) fn confirm(
    state: &mut ViewState,
    environment: EnvironmentId,
    worktree: PathBuf,
    rev: Rev,
) -> Vec<Effect> {
    if !supported(&state.hosts, &environment) {
        return Vec::new();
    }
    let Some(view) = state.resume.existing(&environment, &worktree, &rev) else {
        return Vec::new();
    };
    let Some(since) = &view.since else {
        return Vec::new();
    };
    view.notice = None;
    vec![Effect::ConfirmReviewPoint {
        token: since.token.clone(),
        environment,
        worktree,
        rev,
    }]
}

/// What the work host answered.
pub(crate) fn answered(
    state: &mut ViewState,
    environment: EnvironmentId,
    worktree: PathBuf,
    rev: Rev,
    result: Result<Answered, String>,
) -> Vec<Effect> {
    let view = state.resume.entry(&environment, &worktree, &rev);
    let answer = match result {
        Ok(answer) => answer,
        Err(why) => {
            view.moving = false;
            view.queued = None;
            view.notice = Some(why);
            return Vec::new();
        }
    };
    match answer {
        Answered::Resume(resume) => {
            // An answer to an earlier read never takes the place of a newer
            // position.
            if view
                .resume
                .as_ref()
                .is_none_or(|r| r.revision <= resume.revision)
            {
                view.resume = Some(*resume);
            }
            Vec::new()
        }
        Answered::Moved { accepted, resume } => {
            view.moving = false;
            view.resume = Some(*resume);
            let queued = view.queued.take();
            if accepted {
                match queued {
                    Some(position) => send_move(view, environment, worktree, rev, position),
                    None => Vec::new(),
                }
            } else {
                // Another device moved first: its position is shown, and the
                // choice to continue there is the user's.
                view.elsewhere = match view.resume.as_ref().map(|r| &r.state) {
                    Some(ResumeState::Continue { position }) => Some(position.clone()),
                    _ => None,
                };
                Vec::new()
            }
        }
        Answered::Since(since) => {
            view.since = Some(*since);
            Vec::new()
        }
        Answered::Confirmed { confirmed, since } => {
            view.since = Some(*since);
            view.notice = (!confirmed).then(|| {
                "The change moved while you looked; read what changed and confirm again".to_string()
            });
            Vec::new()
        }
        Answered::History(history) => {
            view.history = history;
            Vec::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::msg::Msg;
    use crate::scenario::Scenario;
    use crate::testing::here;
    use tsumugi_model::repository::{DiffKind, DiffLine};
    use tsumugi_model::review::{Anchor, Comment, Side};
    use tsumugi_model::review_resume::{
        GoneReason, GuideMention, SectionRef, SinceChange, SinceFile,
    };
    use tsumugi_protocol::Version;

    fn worktree() -> PathBuf {
        PathBuf::from("/work/app")
    }

    fn rev() -> Rev {
        Rev::Base("main".into())
    }

    fn at(section: u32, title: &str, path: Option<&str>) -> ReviewPosition {
        ReviewPosition {
            section,
            title: title.into(),
            item: path.map(|_| 0),
            path: path.map(Into::into),
        }
    }

    fn resume(revision: u64, state: ResumeState) -> ReviewResume {
        ReviewResume {
            revision,
            guide: Some("v1".into()),
            state,
        }
    }

    fn line(kind: DiffKind, text: &str) -> DiffLine {
        DiffLine {
            kind,
            text: text.into(),
        }
    }

    /// A guided diff tab on a host that speaks `version`.
    fn guided(version: Version) -> Scenario {
        Scenario::new().with_state(|state| {
            state.hosts.own_mut().link = Link::Ready { version };
            let environment = state.hosts.environment.clone();
            state.content.diff_views.choose(
                &environment,
                &worktree(),
                crate::diff_view::Choice::Mode,
            );
        })
    }

    fn read(run: Scenario, answered: Answered) -> Scenario {
        run.send(Msg::ReviewResumeAnswered {
            environment: here(),
            worktree: worktree(),
            rev: rev(),
            result: Ok(answered),
        })
    }

    fn view(run: &Scenario) -> &ResumeView {
        run.state()
            .resume
            .of(&here(), &worktree(), &rev())
            .expect("something was read")
    }

    fn writes(run: &Scenario) -> Vec<&Effect> {
        run.last_effects()
            .iter()
            .filter(|e| {
                matches!(
                    e,
                    Effect::MoveReviewPosition { .. } | Effect::ConfirmReviewPoint { .. }
                )
            })
            .collect()
    }

    fn since(token: &str, files: Vec<SinceFile>) -> ReviewSince {
        ReviewSince {
            confirmed_at_ms: Some(1),
            token: token.into(),
            files,
            unchanged: 0,
        }
    }

    #[test]
    fn a_guide_read_asks_where_it_was_left_and_what_changed() {
        let run = guided(REVIEW_RESUME).send(Msg::ReadReviewGuide {
            environment: here(),
            worktree: worktree(),
            rev: rev(),
        });
        let reads: Vec<_> = run
            .last_effects()
            .iter()
            .filter_map(|e| match e {
                Effect::ReadReview { what, .. } => Some(*what),
                _ => None,
            })
            .collect();
        assert_eq!(reads, [Read::Resume, Read::Since, Read::History]);
        assert!(writes(&run).is_empty());
    }

    #[test]
    fn an_old_host_is_asked_nothing_and_shows_nothing() {
        let run = guided(Version(REVIEW_RESUME.0 - 1)).send(Msg::ReadReviewGuide {
            environment: here(),
            worktree: worktree(),
            rev: rev(),
        });
        assert!(
            run.last_effects()
                .iter()
                .any(|e| matches!(e, Effect::ReviewGuide { .. })),
            "the guide is read as before"
        );
        assert!(!run.last_effects().iter().any(|e| matches!(
            e,
            Effect::ReadReview { .. }
                | Effect::MoveReviewPosition { .. }
                | Effect::ConfirmReviewPoint { .. }
        )));
        let run = run
            .send(Msg::MoveReviewPosition {
                environment: here(),
                worktree: worktree(),
                rev: rev(),
                position: at(0, "A", None),
            })
            .send(Msg::ConfirmReviewPoint {
                environment: here(),
                worktree: worktree(),
                rev: rev(),
            });
        assert!(run.last_effects().is_empty());
        assert!(
            run.state()
                .resume
                .of(&here(), &worktree(), &rev())
                .is_none()
        );
    }

    #[test]
    fn a_diff_read_in_file_order_asks_nothing_of_the_review() {
        let run = Scenario::new()
            .with_state(|state| {
                state.hosts.own_mut().link = Link::Ready {
                    version: REVIEW_RESUME,
                }
            })
            .send(Msg::ReadReviewGuide {
                environment: here(),
                worktree: worktree(),
                rev: rev(),
            });
        assert!(
            !run.last_effects()
                .iter()
                .any(|e| matches!(e, Effect::ReadReview { .. }))
        );
    }

    #[test]
    fn loading_the_position_writes_nothing_and_offers_to_continue() {
        let position = at(1, "Core", Some("src/a.rs"));
        let run = read(
            guided(REVIEW_RESUME),
            Answered::Resume(Box::new(resume(
                3,
                ResumeState::Continue {
                    position: position.clone(),
                },
            ))),
        );
        assert!(run.last_effects().is_empty());
        assert_eq!(view(&run).offer(), Some(&position));
        assert_eq!(view(&run).jump(), None);
    }

    #[test]
    fn continuing_brings_the_guide_to_the_position_without_moving_it() {
        let position = at(1, "Core", Some("src/a.rs"));
        let run = read(
            guided(REVIEW_RESUME),
            Answered::Resume(Box::new(resume(
                3,
                ResumeState::Continue {
                    position: position.clone(),
                },
            ))),
        )
        .send(Msg::ContinueReview {
            environment: here(),
            worktree: worktree(),
            rev: rev(),
        });
        assert!(run.last_effects().is_empty());
        assert_eq!(view(&run).jump(), Some(&position));
        assert_eq!(view(&run).offer(), None, "it is offered once");
        let run = run.send(Msg::ReviewJumped {
            environment: here(),
            worktree: worktree(),
            rev: rev(),
        });
        assert_eq!(view(&run).jump(), None);
    }

    #[test]
    fn a_navigation_of_the_user_moves_the_position_from_the_revision_read() {
        let run = read(
            guided(REVIEW_RESUME),
            Answered::Resume(Box::new(resume(3, ResumeState::Unread))),
        );
        let target = at(2, "Tests", None);
        let run = run.send(Msg::MoveReviewPosition {
            environment: here(),
            worktree: worktree(),
            rev: rev(),
            position: target.clone(),
        });
        assert_eq!(
            run.last_effects(),
            [Effect::MoveReviewPosition {
                environment: here(),
                worktree: worktree(),
                rev: rev(),
                guide: "v1".into(),
                based_on: 3,
                position: target,
            }]
        );
    }

    #[test]
    fn a_move_with_no_guide_or_nothing_read_sends_nothing() {
        let run = guided(REVIEW_RESUME).send(Msg::MoveReviewPosition {
            environment: here(),
            worktree: worktree(),
            rev: rev(),
            position: at(0, "A", None),
        });
        assert!(run.last_effects().is_empty());
        let run = read(
            guided(REVIEW_RESUME),
            Answered::Resume(Box::new(ReviewResume {
                revision: 0,
                guide: None,
                state: ResumeState::Unread,
            })),
        )
        .send(Msg::MoveReviewPosition {
            environment: here(),
            worktree: worktree(),
            rev: rev(),
            position: at(0, "A", None),
        });
        assert!(run.last_effects().is_empty());
    }

    #[test]
    fn a_second_navigation_waits_for_the_first_and_is_based_on_its_answer() {
        let run = read(
            guided(REVIEW_RESUME),
            Answered::Resume(Box::new(resume(3, ResumeState::Unread))),
        );
        let go = |run: Scenario, section| {
            run.send(Msg::MoveReviewPosition {
                environment: here(),
                worktree: worktree(),
                rev: rev(),
                position: at(section, "S", None),
            })
        };
        let run = go(run, 1);
        assert_eq!(writes(&run).len(), 1);
        let run = go(run, 2);
        assert!(writes(&run).is_empty(), "one move at a time");
        let run = read(
            run,
            Answered::Moved {
                accepted: true,
                resume: Box::new(resume(
                    4,
                    ResumeState::Continue {
                        position: at(1, "S", None),
                    },
                )),
            },
        );
        assert!(matches!(
            writes(&run)[..],
            [Effect::MoveReviewPosition {
                based_on: 4,
                position: ReviewPosition { section: 2, .. },
                ..
            }]
        ));
    }

    #[test]
    fn a_refused_move_shows_the_other_devices_position_and_keeps_it() {
        let theirs = at(4, "Other", Some("src/b.rs"));
        let run = read(
            guided(REVIEW_RESUME),
            Answered::Resume(Box::new(resume(3, ResumeState::Unread))),
        )
        .send(Msg::MoveReviewPosition {
            environment: here(),
            worktree: worktree(),
            rev: rev(),
            position: at(1, "Mine", None),
        });
        let run = read(
            run,
            Answered::Moved {
                accepted: false,
                resume: Box::new(resume(
                    5,
                    ResumeState::Continue {
                        position: theirs.clone(),
                    },
                )),
            },
        );
        assert!(run.last_effects().is_empty(), "nothing is written again");
        assert_eq!(view(&run).elsewhere(), Some(&theirs));
        assert_eq!(view(&run).resume().map(|r| r.revision), Some(5));
        // Going there is the user's choice, and moves nothing.
        let run = run.send(Msg::ContinueReview {
            environment: here(),
            worktree: worktree(),
            rev: rev(),
        });
        assert!(run.last_effects().is_empty());
        assert_eq!(view(&run).jump(), Some(&theirs));
        assert_eq!(view(&run).elsewhere(), None);
        // The next navigation is based on the position read back.
        let run = run.send(Msg::MoveReviewPosition {
            environment: here(),
            worktree: worktree(),
            rev: rev(),
            position: at(5, "Next", None),
        });
        assert!(matches!(
            writes(&run)[..],
            [Effect::MoveReviewPosition { based_on: 5, .. }]
        ));
    }

    #[test]
    fn a_position_that_is_gone_lists_what_is_to_be_reviewed_again() {
        let state = ResumeState::Gone {
            reason: GoneReason::GuideReplaced,
            previous: at(1, "Core", None),
            re_review: vec![SectionRef {
                index: 1,
                title: "Core".into(),
                paths: vec!["src/a.rs".into(), "src/gone.rs".into()],
            }],
            missing: vec!["src/gone.rs".into()],
        };
        let run = read(
            guided(REVIEW_RESUME),
            Answered::Resume(Box::new(resume(2, state.clone()))),
        );
        assert!(run.last_effects().is_empty());
        assert_eq!(view(&run).gone(), Some(&state));
        assert_eq!(view(&run).offer(), None);
        // Going to one of them writes the position again, in the new guide.
        let run = run.send(Msg::GoToReview {
            environment: here(),
            worktree: worktree(),
            rev: rev(),
            position: at(0, "New", Some("src/a.rs")),
        });
        assert_eq!(view(&run).jump().map(|p| p.section), Some(0));
        assert_eq!(writes(&run).len(), 1);
    }

    #[test]
    fn an_older_answer_does_not_take_the_place_of_a_newer_position() {
        let run = read(
            guided(REVIEW_RESUME),
            Answered::Resume(Box::new(resume(5, ResumeState::Unread))),
        );
        let run = read(
            run,
            Answered::Resume(Box::new(resume(4, ResumeState::Unread))),
        );
        assert_eq!(view(&run).resume().map(|r| r.revision), Some(5));
    }

    fn changed(path: &str, mention: GuideMention, expired: bool) -> SinceFile {
        SinceFile {
            path: path.into(),
            change: SinceChange::Changed,
            mention,
            history_expired: expired,
            lines: vec![line(DiffKind::Added, "+x")],
        }
    }

    #[test]
    fn the_changes_since_list_every_file_with_those_the_guide_leaves_out() {
        let files = vec![
            changed("src/a.rs", GuideMention::InGuide, false),
            changed("src/new.rs", GuideMention::NotInGuide, true),
        ];
        let run = read(
            guided(REVIEW_RESUME),
            Answered::Since(Box::new(since("t1", files.clone()))),
        )
        .send(Msg::ShowReviewChanges {
            environment: here(),
            worktree: worktree(),
            rev: rev(),
            open: true,
        });
        assert!(
            run.last_effects().is_empty(),
            "opening them confirms nothing"
        );
        let shown = view(&run);
        assert!(shown.changes_open());
        assert_eq!(shown.since().map(|s| &s.files), Some(&files));
        assert_eq!(
            shown.since().map(|s| s
                .files
                .iter()
                .filter(|f| f.mention == GuideMention::NotInGuide)
                .count()),
            Some(1)
        );
    }

    #[test]
    fn confirming_carries_the_token_of_what_was_shown_and_nothing_else() {
        let run = read(
            guided(REVIEW_RESUME),
            Answered::Since(Box::new(since("shown", vec![]))),
        )
        .send(Msg::ConfirmReviewPoint {
            environment: here(),
            worktree: worktree(),
            rev: rev(),
        });
        assert_eq!(
            run.last_effects(),
            [Effect::ConfirmReviewPoint {
                environment: here(),
                worktree: worktree(),
                rev: rev(),
                token: "shown".into(),
            }]
        );
        // Nothing shown, nothing to confirm.
        let run = guided(REVIEW_RESUME).send(Msg::ConfirmReviewPoint {
            environment: here(),
            worktree: worktree(),
            rev: rev(),
        });
        assert!(run.last_effects().is_empty());
    }

    #[test]
    fn a_refused_confirmation_shows_the_change_as_it_stands_and_says_so() {
        let run = read(
            guided(REVIEW_RESUME),
            Answered::Since(Box::new(since("old", vec![]))),
        );
        let run = read(
            run,
            Answered::Confirmed {
                confirmed: false,
                since: Box::new(since(
                    "new",
                    vec![changed("a", GuideMention::NoGuide, false)],
                )),
            },
        );
        assert_eq!(view(&run).since().map(|s| s.token.as_str()), Some("new"));
        assert!(view(&run).notice().is_some());
        // Confirming again carries the token now shown.
        let run = run.send(Msg::ConfirmReviewPoint {
            environment: here(),
            worktree: worktree(),
            rev: rev(),
        });
        assert!(matches!(
            run.last_effects(),
            [Effect::ConfirmReviewPoint { token, .. }] if token == "new"
        ));
        let run = read(
            run,
            Answered::Confirmed {
                confirmed: true,
                since: Box::new(since("new", vec![])),
            },
        );
        assert!(view(&run).notice().is_none());
        assert!(view(&run).since().is_some_and(|s| s.files.is_empty()));
    }

    #[test]
    fn viewing_a_file_is_not_confirming_it() {
        // The viewed marks are the work host's own; the resume view has no
        // ask that sets one.
        let run = read(
            guided(REVIEW_RESUME),
            Answered::Since(Box::new(since(
                "t",
                vec![changed("a", GuideMention::InGuide, false)],
            ))),
        );
        assert!(
            !run.effects()
                .iter()
                .any(|e| matches!(e, Effect::ConfirmReviewPoint { .. }))
        );
    }

    fn comment(text: &str) -> Comment {
        Comment {
            id: 1,
            rev: rev(),
            anchor: Anchor {
                path: "src/a.rs".into(),
                side: Side::New,
                start: 3,
                end: 3,
            },
            quoted: vec!["old".into()],
            text: text.into(),
            resolved: false,
            sent: false,
            author: None,
            github: None,
        }
    }

    #[test]
    fn a_comment_history_is_shown_as_kept_and_never_moves_the_comment() {
        let moved = CommentHistory {
            comment: comment("fix this"),
            freshness: Freshness::Outdated,
            first_text: "fix this".into(),
            before: vec![line(DiffKind::Context, " old")],
            now: SpotNow::Moved {
                lines: vec![line(DiffKind::Context, " old")],
            },
        };
        let same = CommentHistory {
            comment: comment("fine"),
            freshness: Freshness::Current,
            first_text: "fine".into(),
            before: vec![],
            now: SpotNow::Same { lines: vec![] },
        };
        let gone = CommentHistory {
            freshness: Freshness::Outdated,
            now: SpotNow::Gone,
            ..same.clone()
        };
        let run = read(
            guided(REVIEW_RESUME),
            Answered::History(vec![moved.clone(), same, gone.clone()]),
        );
        assert!(
            run.last_effects().is_empty(),
            "nothing is rebound or resolved"
        );
        let shown: Vec<_> = view(&run).history().cloned().collect();
        assert_eq!(shown, [moved.clone(), gone]);
        // The comment is as it was made, on the lines it was made on.
        assert_eq!(shown[0].comment.anchor.start, 3);
        assert_eq!(shown[0].freshness, Freshness::Outdated);
    }

    #[test]
    fn a_section_or_a_file_of_the_guide_is_a_position_and_one_it_leaves_out_is_not() {
        use tsumugi_model::review::{GuideItem, GuideKind, GuideSection};
        let item = |path: &str| GuideItem {
            path: path.into(),
            hunks: None,
        };
        let section = |title: &str, items: Vec<GuideItem>| GuideSection {
            title: title.into(),
            kind: GuideKind::Core,
            explanation: String::new(),
            items,
        };
        let draft = GuideDraft {
            summary: "A\nB".into(),
            sections: vec![
                section("One", vec![item("a.rs")]),
                section("Two", vec![item("b.rs"), item("c.rs")]),
            ],
        };
        assert_eq!(section_position(&draft, 1), Some(at(1, "Two", None)));
        assert_eq!(section_position(&draft, 2), None);
        assert_eq!(
            path_position(&draft, "c.rs"),
            Some(ReviewPosition {
                section: 1,
                title: "Two".into(),
                item: Some(1),
                path: Some("c.rs".into()),
            })
        );
        assert_eq!(path_position(&draft, "left-out.rs"), None);
    }

    #[test]
    fn a_failed_ask_leaves_what_was_known_and_says_why() {
        let run = read(
            guided(REVIEW_RESUME),
            Answered::Resume(Box::new(resume(3, ResumeState::Unread))),
        )
        .send(Msg::ReviewResumeAnswered {
            environment: here(),
            worktree: worktree(),
            rev: rev(),
            result: Err("the work host went away".into()),
        });
        assert_eq!(view(&run).resume().map(|r| r.revision), Some(3));
        assert_eq!(view(&run).notice(), Some("the work host went away"));
    }
}
