//! Pending feedback on the pull request, for an agent in its worktree.
use super::*;
use std::collections::BTreeMap;
use tsumugi_model::{EnvironmentId, github::PullKey};
use tsumugi_protocol::{PullRequestComment, PullRequestCommentSide};
use tsumugi_window_shared::pull_comments::{Inbox, kind};

pub(crate) struct Feedback {
    pull: PullKey,
    inbox: Option<Inbox>,
    chosen: BTreeMap<String, String>,
    pending: Option<mpsc::Receiver<Answer>>,
    sending: bool,
    delivery: Option<String>,
    problem: Option<String>,
    uncertain: bool,
}

impl Feedback {
    pub(crate) fn open(
        state: &State,
        environment: &EnvironmentId,
        slug: &str,
        number: u64,
    ) -> Self {
        let mut page = Self {
            pull: PullKey {
                repository: slug.to_ascii_lowercase(),
                number,
            },
            inbox: None,
            chosen: BTreeMap::new(),
            pending: None,
            sending: false,
            delivery: None,
            problem: None,
            uncertain: false,
        };
        page.refresh(state, environment);
        page
    }

    fn refresh(&mut self, state: &State, environment: &EnvironmentId) {
        self.problem = None;
        self.pending = Some(ask(
            state,
            environment,
            Ask::ReadPullRequestComments {
                pull: self.pull.clone(),
            },
        ));
    }

    fn receive(&mut self, state: &State, environment: &EnvironmentId) {
        let Some(rx) = self.pending.as_ref() else {
            return;
        };
        let answer = match rx.try_recv() {
            Ok(answer) => answer,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(_) => Answer::Unconfirmed {
                text: "The work host did not answer.".into(),
            },
        };
        self.pending = None;
        if self.sending {
            self.sending = false;
            let (message, refresh) = Inbox::delivered(answer, &mut self.chosen);
            self.delivery = Some(message);
            self.uncertain = !refresh;
            if refresh {
                self.refresh(state, environment);
            }
        } else {
            match Inbox::read(answer, &mut self.chosen) {
                Ok(inbox) => {
                    self.inbox = Some(inbox);
                    self.uncertain = false;
                }
                Err(why) => self.problem = Some(why),
            }
        }
    }

    pub(crate) fn show(
        &mut self,
        ctx: &egui::Context,
        draw: &mut Draw<'_>,
        environment: &EnvironmentId,
        escape: bool,
    ) -> bool {
        self.receive(draw.state, environment);
        let busy = self.pending.is_some();
        let ready = !busy && self.problem.is_none();
        let draft = self.inbox.as_ref().and_then(|i| i.draft.as_ref());
        let can_send = ready
            && !self.uncertain
            && !self.chosen.is_empty()
            && self
                .inbox
                .as_ref()
                .is_some_and(|i| !i.stale && i.send_unavailable.is_none());
        let (mut reload, mut close, mut open, mut send) = (false, false, false, false);
        let dismissed = parts::Sheet::new("pull-comments", "Pull request feedback").show(
            ctx,
            draw,
            |ui, draw| {
                if let Some(text) = &self.delivery {
                    ui.label(text);
                }
                if let Some(text) = &self.problem {
                    parts::failed(ui, draw.theme, text);
                }
                if let Some(inbox) = &self.inbox {
                    if inbox.stale {
                        ui.label("Comments could not be refreshed. Showing the last reading.");
                    }
                    if let Some(text) = &inbox.send_unavailable {
                        ui.label(text);
                    }
                    if inbox.pending.is_empty() {
                        ui.label("No pending comments.");
                    }
                    for comment in &inbox.pending {
                        let mut checked = self.chosen.get(&comment.id) == Some(&comment.revision);
                        parts::boxed(draw.theme).show(ui, |ui| {
                            card(ui, draw, environment, comment, &mut checked, busy);
                        });
                        if checked {
                            self.chosen
                                .entry(comment.id.clone())
                                .or_insert_with(|| comment.revision.clone());
                        } else {
                            self.chosen.remove(&comment.id);
                        }
                    }
                } else if busy {
                    ui.label("Reading comments…");
                }
            },
            |ui, draw| {
                let plain = parts::Weight::Plain;
                reload = parts::button(ui, draw.theme, plain, "Refresh", !busy);
                close = parts::button(ui, draw.theme, parts::Weight::Plain, "Close", !busy);
                if draft.is_some() {
                    open = parts::button(ui, draw.theme, parts::Weight::Plain, "Open draft", ready);
                }
                send = parts::button(ui, draw.theme, parts::Weight::Primary, "Send", can_send);
            },
        );
        if busy {
            return false;
        }
        if close || dismissed || escape {
            return true;
        }
        if open && let Some(draft) = draft {
            draw.out.push(Msg::OpenPullRequestDraft {
                environment: environment.clone(),
                pull: self.pull.clone(),
                draft: draft.clone(),
            });
            return true;
        }
        if reload {
            self.refresh(draw.state, environment);
        } else if send
            && can_send
            && let Some(request) = self
                .inbox
                .as_ref()
                .and_then(|i| i.send(&self.pull, &self.chosen))
        {
            self.pending = Some(ask(draw.state, environment, request));
            self.sending = true;
            self.delivery = None;
        }
        false
    }
}

fn card(
    ui: &mut Ui,
    draw: &mut Draw<'_>,
    environment: &EnvironmentId,
    comment: &PullRequestComment,
    checked: &mut bool,
    busy: bool,
) {
    ui.horizontal_wrapped(|ui| {
        let author = comment.author.as_deref().unwrap_or("Unknown author");
        let mut heading = format!("{author} · {}", kind(comment));
        if let Some(state) = &comment.review_state {
            heading.push_str(&format!(" · {state}"));
        }
        ui.add_enabled_ui(!busy, |ui| {
            parts::check(ui, checked, heading);
        });
        if !comment.url.is_empty()
            && parts::compact(ui, draw.theme, "Open on GitHub", true).clicked()
        {
            draw.out.push(Msg::OpenLink {
                environment: environment.clone(),
                url: comment.url.clone(),
                modifier: false,
            });
        }
    });
    if let Some(location) = &comment.location {
        let mut text = location.path.clone();
        if let Some(side) = location.side {
            text.push_str(if side == PullRequestCommentSide::Old {
                " · old side"
            } else {
                " · new side"
            });
        }
        if let Some(start) = location.start_line.or(location.end_line) {
            text.push_str(&format!(" · line {start}"));
            if let Some(end) = location.end_line.filter(|line| *line != start) {
                text.push_str(&format!("–{end}"));
            }
        }
        if location.outdated {
            text.push_str(" · outdated");
        }
        if location.resolved {
            text.push_str(" · resolved");
        }
        ui.monospace(text);
        if let Some(quote) = &location.quote {
            ui.monospace(quote.as_str());
        }
    }
    if !comment.body.is_empty() {
        ui.label(&comment.body);
    }
}
