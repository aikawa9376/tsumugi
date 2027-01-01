//! What a work machine's journal keeps for the user to settle: what each
//! record says, what can be done about it, and the prompt it was sent with.

use std::path::PathBuf;

use tsumugi_connect::journal::{PromptContext, PromptTarget, Record};
use tsumugi_core::content::Tab;
use tsumugi_model::EnvironmentId;
use tsumugi_protocol::{Answer, Ask, MutationState, PullRequestCommentsDraftClaim, Request};

use crate::link::RemoteStatus;

/// What the user can do about a record. `checked` is whether pressing it is
/// the user's word for an outcome the work machine never confirmed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    /// Delete the saved copy of a draft.
    Delete,
    /// Ask the work machine for the outcome, which applies nothing.
    Check,
    /// Forget a change that carried no prompt.
    Done { checked: bool },
    /// The prompt went: clear its draft.
    Sent { checked: bool },
    /// The prompt did not go: put it back.
    Restore { checked: bool },
}

/// A record as it is listed.
#[derive(Debug, Clone, Copy)]
pub struct Listed<'a> {
    pub record: &'a Record,
    /// Whether it is the saved copy of a draft that was not sent.
    pub saved: bool,
}

/// What `status` has for the user to settle, in the order it is listed.
pub fn listed(status: &RemoteStatus) -> impl Iterator<Item = Listed<'_>> {
    let pending = status.pending.iter().map(|record| Listed {
        record,
        saved: false,
    });
    let drafts = status.drafts.iter().map(|record| Listed {
        record,
        saved: true,
    });
    pending.chain(drafts)
}

/// How much `status` has for the user to settle; none for nothing.
pub fn count(status: &RemoteStatus) -> Option<String> {
    let said = |n: usize, one: &str| match n {
        0 => None,
        1 => Some(format!("1 {one}")),
        n => Some(format!("{n} {one}s")),
    };
    let parts: Vec<_> = [
        said(status.pending.len(), "sent change"),
        said(status.drafts.len(), "saved draft"),
    ]
    .into_iter()
    .flatten()
    .collect();
    (!parts.is_empty()).then(|| parts.join(" · "))
}

impl Listed<'_> {
    /// Whether the work machine told the outcome.
    fn confirmed(&self) -> bool {
        self.saved
            || matches!(
                self.record.outcome,
                Some(MutationState::Result { .. } | MutationState::Rejected { .. })
            )
    }

    pub fn says(&self) -> &'static str {
        if self.saved {
            "A durable copy of this unsent draft is retained. Restoring it does not send it."
        } else if self.confirmed() {
            "The outcome was confirmed. It has not been marked as handled."
        } else {
            "The outcome is unconfirmed and may still finish. This change has not been sent again."
        }
    }

    /// The buttons it offers, in order.
    pub fn choices(&self) -> Vec<(Choice, &'static str)> {
        let confirmed = self.confirmed();
        let mut all = Vec::new();
        if self.saved {
            all.push((Choice::Delete, "Delete saved copy"));
        }
        if !confirmed {
            all.push((Choice::Check, "Check outcome"));
        }
        if self.record.intent.prompt.is_none() {
            let label = if confirmed {
                "Done"
            } else {
                "I checked the work"
            };
            let checked = !confirmed;
            all.push((Choice::Done { checked }, label));
            return all;
        }
        let went = if self.saved {
            Some(false)
        } else {
            self.record.outcome.as_ref().and_then(outcome_went)
        };
        // An outcome that tells neither is settled by the user's word alone.
        let checked = went.is_none();
        if went != Some(false) {
            let label = if checked {
                "I checked: it was sent"
            } else {
                "Clear sent draft"
            };
            all.push((Choice::Sent { checked }, label));
        }
        if went != Some(true) {
            let label = if checked {
                "I checked: restore unsent draft"
            } else {
                "Restore draft"
            };
            all.push((Choice::Restore { checked }, label));
        }
        all
    }
}

fn outcome_went(outcome: &MutationState) -> Option<bool> {
    match outcome {
        MutationState::Result { answer } => went(answer),
        MutationState::Rejected { .. } => Some(false),
        _ => None,
    }
}

/// Whether a prompt answered `answer` went; none when that is not known.
pub fn went(answer: &Answer) -> Option<bool> {
    match answer {
        Answer::Done | Answer::Session { .. } => Some(true),
        Answer::Failed { .. } => Some(false),
        _ => None,
    }
}

/// What the journal keeps of a prompt written in `tab`; none for a tab no
/// prompt is sent from.
pub fn context(tab: &Tab, text: &str, images: &[PathBuf]) -> Option<PromptContext> {
    let target = match tab {
        Tab::Session(_, id) => PromptTarget::Session { id: id.clone() },
        Tab::Draft { worktree, id, .. } => PromptTarget::Draft {
            worktree: worktree.clone(),
            id: *id,
        },
        _ => return None,
    };
    Some(PromptContext {
        target,
        text: text.into(),
        images: images.to_vec(),
    })
}

/// The tab `context` was written in, of `environment`, the one the journal
/// that kept it is of.
pub fn target(context: &PromptContext, environment: &EnvironmentId) -> Option<Tab> {
    match &context.target {
        PromptTarget::Nothing => None,
        PromptTarget::Session { id } => Some(Tab::Session(environment.clone(), id.clone())),
        PromptTarget::Draft { worktree, id } => Some(Tab::Draft {
            environment: environment.clone(),
            worktree: worktree.clone(),
            id: *id,
        }),
    }
}

/// The change `status` keeps that sent the prompt `context`.
pub fn pending_prompt<'a>(status: &'a RemoteStatus, context: &PromptContext) -> Option<&'a Record> {
    let sent = |r: &&Record| r.intent.prompt.as_ref() == Some(context);
    status.pending.iter().find(sent)
}

/// The pull request comments the session `record` was to start would have
/// taken.
pub fn claim(record: &Record) -> Option<&PullRequestCommentsDraftClaim> {
    let Request::Ask { ask, .. } = &record.intent.request else {
        return None;
    };
    let Ask::StartSession(start) = ask.as_ref() else {
        return None;
    };
    start.pull_request_comments_draft.as_ref()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use tsumugi_connect::journal::Intent;
    use tsumugi_protocol::MutationStamp;

    use super::*;

    fn record(prompt: bool, outcome: Option<MutationState>) -> Record {
        Record {
            intent: Intent {
                stamp: MutationStamp {
                    instance: "i".into(),
                    work: "w".into(),
                    terminal: "t".into(),
                    epoch: 1,
                    id: "1".into(),
                },
                request: Request::Release { id: 7 },
                prompt: prompt.then(|| PromptContext {
                    target: PromptTarget::Session { id: "a".into() },
                    text: "hello".into(),
                    images: Vec::new(),
                }),
            },
            outcome,
        }
    }

    fn result(answer: Answer) -> Option<MutationState> {
        Some(MutationState::Result {
            answer: Box::new(answer),
        })
    }

    fn failed() -> Answer {
        Answer::Failed {
            text: "refused".into(),
        }
    }

    #[test]
    fn a_record_offers_what_its_outcome_leaves_to_the_user() {
        use Choice::*;
        let rejected = || {
            Some(MutationState::Rejected {
                text: "denied".into(),
            })
        };
        let odd = Answer::DraftConsumed { cleared: true };
        let uncertain = vec![
            (Check, "Check outcome"),
            (Sent { checked: true }, "I checked: it was sent"),
            (Restore { checked: true }, "I checked: restore unsent draft"),
        ];
        let restore = (Restore { checked: false }, "Restore draft");
        // (carries a prompt, its outcome, a saved copy, what is offered)
        let cases = [
            (true, None, false, uncertain.clone()),
            (true, Some(MutationState::Unknown), false, uncertain),
            (
                false,
                None,
                false,
                vec![
                    (Check, "Check outcome"),
                    (Done { checked: true }, "I checked the work"),
                ],
            ),
            (
                false,
                result(Answer::Done),
                false,
                vec![(Done { checked: false }, "Done")],
            ),
            (
                true,
                result(Answer::Done),
                false,
                vec![(Sent { checked: false }, "Clear sent draft")],
            ),
            (true, result(failed()), false, vec![restore]),
            (true, rejected(), false, vec![restore]),
            (
                true,
                result(odd),
                false,
                vec![
                    (Sent { checked: true }, "I checked: it was sent"),
                    (Restore { checked: true }, "I checked: restore unsent draft"),
                ],
            ),
            (
                true,
                None,
                true,
                vec![(Delete, "Delete saved copy"), restore],
            ),
        ];
        for (prompt, outcome, saved, offered) in cases {
            let record = record(prompt, outcome);
            let listed = Listed {
                record: &record,
                saved,
            };
            assert_eq!(listed.choices(), offered, "{record:?} saved: {saved}");
        }
    }

    #[test]
    fn a_record_says_whether_its_outcome_is_known() {
        let (unknown, known) = (record(true, None), record(true, result(Answer::Done)));
        let says = |record, saved| Listed { record, saved }.says();
        assert!(says(&unknown, false).starts_with("The outcome is unconfirmed"));
        assert!(says(&known, false).starts_with("The outcome was confirmed"));
        assert!(says(&unknown, true).starts_with("A durable copy"));
    }

    #[test]
    fn nothing_is_counted_until_something_waits() {
        let mut status = RemoteStatus::connected("box");
        assert_eq!(count(&status), None);
        assert_eq!(listed(&status).count(), 0);
        status.drafts = Arc::new(vec![record(true, None); 2]);
        assert_eq!(count(&status).as_deref(), Some("2 saved drafts"));
        status.pending = Arc::new(vec![record(false, None)]);
        assert_eq!(
            count(&status).as_deref(),
            Some("1 sent change · 2 saved drafts")
        );
        let saved: Vec<_> = listed(&status).map(|l| l.saved).collect();
        assert_eq!(saved, [false, true, true]);
    }

    #[test]
    fn a_prompt_kept_names_its_tab_and_its_full_text() {
        let there = EnvironmentId::new("there");
        let images = [PathBuf::from("/one.png")];
        for tab in [
            Tab::draft(there.clone(), "/remote/work"),
            Tab::Session(there.clone(), "a".into()),
        ] {
            let kept = context(&tab, "# Name\n日本語の本文", &images).unwrap();
            assert_eq!(kept.text, "# Name\n日本語の本文");
            assert_eq!(kept.images, images);
            assert_eq!(target(&kept, &there), Some(tab));
        }
        assert_eq!(context(&Tab::Terminal(there, 1), "ls", &[]), None);
    }

    #[test]
    fn a_prompt_is_found_by_exactly_what_was_written() {
        let mut status = RemoteStatus::connected("box");
        let sent = record(true, None);
        let context = sent.intent.prompt.clone().unwrap();
        status.pending = Arc::new(vec![record(false, None), sent.clone()]);
        assert_eq!(pending_prompt(&status, &context), Some(&sent));
        let other = PromptContext {
            text: "hello again".into(),
            ..context
        };
        assert_eq!(pending_prompt(&status, &other), None);
    }
}
