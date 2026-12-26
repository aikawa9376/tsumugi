use dioxus::prelude::spawn;

use super::{Answer, AppCtx, Ask, Effect, Msg};

impl AppCtx {
    pub(super) fn run_worktree_effect(&self, effect: Effect) {
        match effect {
            Effect::PullWorktree {
                environment,
                repository,
                number,
                prompt,
            } => {
                self.notice(format!("Making a worktree for pull request #{number}"));
                let made = self.ask_in(&environment, Ask::PullWorktree { repository, number });
                let app = *self;
                spawn(async move {
                    match made.await {
                        Answer::Worktree { path } => app.dispatch(Msg::DraftWritten {
                            environment,
                            worktree: path,
                            prompt,
                        }),
                        Answer::Failed { text } => app.status(Some(format!(
                            "cannot make a worktree for pull request #{number}: {text}"
                        ))),
                        answer => app.notice(format!("the work host answered {answer:?}")),
                    }
                });
            }
            Effect::SetCheckpoint {
                environment,
                worktree,
                status,
            } => {
                let app = *self;
                let asked = app.ask_in(
                    &environment,
                    Ask::SetCheckpoint {
                        worktree,
                        comment: tsumugi_model::Set::Keep,
                        status,
                    },
                );
                spawn(async move {
                    match asked.await {
                        Answer::Done => {}
                        Answer::Failed { text } | Answer::Unconfirmed { text } => app.notice(text),
                        answer => app.notice(format!("the work host answered {answer:?}")),
                    }
                });
            }
            Effect::Sleep { environment, ids } => {
                let asked = self.ask_in(&environment, Ask::Sleep { ids });
                let app = *self;
                spawn(async move {
                    let result = match asked.await {
                        Answer::Slept { count, left } => Ok((count, left)),
                        Answer::Failed { text } => Err(text),
                        answer => Err(format!("the work host answered {answer:?}")),
                    };
                    app.dispatch(Msg::Slept { result });
                });
            }
            Effect::CleanupScan {
                environment,
                repository,
            } => {
                let asked = self.ask_in(
                    &environment,
                    Ask::CleanupEntries {
                        repository: repository.clone(),
                    },
                );
                let app = *self;
                spawn(async move {
                    let result = match asked.await {
                        Answer::CleanupEntries { entries } => Ok(entries),
                        Answer::Failed { text } => Err(text),
                        answer => Err(format!("the work host answered {answer:?}")),
                    };
                    app.dispatch(Msg::CleanupRead {
                        environment,
                        repository,
                        result,
                    });
                });
            }
            Effect::CleanupSetPinned {
                environment,
                path,
                pinned,
            } => {
                let asked = self.ask_in(
                    &environment,
                    Ask::SetWorktreePinned {
                        path: path.clone(),
                        pinned,
                    },
                );
                let app = *self;
                spawn(async move {
                    let result = match asked.await {
                        Answer::Done => Ok(pinned),
                        Answer::Failed { text } | Answer::Unconfirmed { text } => Err(text),
                        answer => Err(format!("the work host answered {answer:?}")),
                    };
                    app.dispatch(Msg::CleanupPinned {
                        environment,
                        path,
                        result,
                    });
                });
            }
            Effect::SwitchBranch {
                environment,
                worktree,
                to,
            } => {
                let name = to.name();
                let asked = self.ask_in(&environment, Ask::SwitchBranch { worktree, to });
                let app = *self;
                spawn(async move {
                    let result = match asked.await {
                        Answer::Done => Ok(()),
                        Answer::Failed { text } => Err(text),
                        answer => Err(format!("the work host answered {answer:?}")),
                    };
                    app.dispatch(Msg::BranchSwitched { to: name, result });
                });
            }
            Effect::WorktreeStarts {
                environment,
                repository,
            } => {
                let asked = self.ask_in(
                    &environment,
                    Ask::WorktreeStarts {
                        repository: repository.clone(),
                    },
                );
                let app = *self;
                spawn(async move {
                    let result = match asked.await {
                        Answer::WorktreeStarts { starts } => Ok(starts),
                        Answer::Failed { text } => Err(text),
                        answer => Err(format!("the work host answered {answer:?}")),
                    };
                    app.dispatch(Msg::WorktreeStarts {
                        environment,
                        repository,
                        result,
                    });
                });
            }
            Effect::WorktreeCreate {
                environment,
                repository,
                id,
                new,
            } => {
                let asked = self.ask_in(&environment, Ask::CreateWorktree { repository, new });
                let app = *self;
                spawn(async move {
                    let result = match asked.await {
                        Answer::Worktree { path } => Ok(path),
                        Answer::Failed { text } => Err(text),
                        answer => Err(format!("the work host answered {answer:?}")),
                    };
                    app.dispatch(Msg::WorktreeMade { id, result });
                });
            }
            Effect::WorktreeSetup {
                environment,
                repository,
                worktree,
                id,
                choice,
            } => {
                let asked = self.ask_in(
                    &environment,
                    Ask::SetupWorktree {
                        repository,
                        worktree,
                        choice,
                    },
                );
                let app = *self;
                spawn(async move {
                    let result = match asked.await {
                        Answer::WorktreeSetup { setup } => Ok(setup),
                        Answer::Failed { text } => Err(text),
                        answer => Err(format!("the work host answered {answer:?}")),
                    };
                    app.dispatch(Msg::WorktreeSetUp { id, result });
                });
            }
            Effect::WorktreeInspect { environment, path } => {
                let asked = self.ask_in(&environment, Ask::WorktreeStanding { path: path.clone() });
                let app = *self;
                spawn(async move {
                    let result = match asked.await {
                        Answer::WorktreeStanding { standing } => Ok(standing),
                        Answer::Failed { text } => Err(text),
                        answer => Err(format!("the work host answered {answer:?}")),
                    };
                    app.dispatch(Msg::WorktreeInspected {
                        environment,
                        path,
                        result,
                    });
                });
            }
            Effect::LookForPageHome {
                environment,
                path,
                after,
            } => {
                let app = *self;
                spawn(async move {
                    tokio::time::sleep(after).await;
                    // Never another machine's word for an environment the
                    // window shows no longer.
                    let there = match app.exact_link(&environment) {
                        Some(link) => {
                            crate::browser::homes::there(&path, async |ask| link.ask(ask).await)
                                .await
                        }
                        None => None,
                    };
                    app.dispatch(Msg::PageHomeLookedFor {
                        environment: environment.clone(),
                        path,
                        there,
                    });
                });
            }
            Effect::WorktreeMergeInspect { environment, path } => {
                let asked = self.ask_in(&environment, Ask::MergeStanding { path: path.clone() });
                let app = *self;
                spawn(async move {
                    let result = match asked.await {
                        Answer::MergeStanding { standing } => Ok(standing),
                        Answer::Failed { text } => Err(text),
                        answer => Err(format!("the work host answered {answer:?}")),
                    };
                    app.dispatch(Msg::WorktreeMergeInspected {
                        environment,
                        path,
                        result,
                    });
                });
            }
            Effect::WorktreeMerge {
                environment,
                path,
                changes,
                close_issue,
            } => {
                let asked = self.ask_in(
                    &environment,
                    Ask::MergeWorktree {
                        path: path.clone(),
                        changes,
                        message: None,
                        close_issue,
                    },
                );
                let app = *self;
                spawn(async move {
                    let result = match asked.await {
                        Answer::Merged { merged } => Ok(merged),
                        Answer::Failed { text } => Err(text),
                        answer => Err(format!("the work host answered {answer:?}")),
                    };
                    app.dispatch(Msg::WorktreeMerged {
                        environment,
                        path,
                        result,
                    });
                });
            }
            Effect::WorktreeResolve { environment, path } => {
                let asked = self.ask_in(&environment, Ask::ResolveMerge { path: path.clone() });
                let app = *self;
                spawn(async move {
                    let result = match asked.await {
                        Answer::Told { text } => Ok(text),
                        Answer::Failed { text } => Err(text),
                        answer => Err(format!("the work host answered {answer:?}")),
                    };
                    app.dispatch(Msg::WorktreeResolved { path, result });
                });
            }
            Effect::WorktreeDelete {
                environment,
                path,
                force,
                branch,
            } => {
                let asked = self.ask_in(
                    &environment,
                    Ask::DeleteWorktree {
                        path: path.clone(),
                        force,
                        branch,
                    },
                );
                let app = *self;
                spawn(async move {
                    let result = match asked.await {
                        Answer::WorktreeRemoved { removed } => Ok(removed),
                        Answer::Failed { text } => Err(text),
                        answer => Err(format!("the work host answered {answer:?}")),
                    };
                    app.dispatch(Msg::WorktreeDeleted {
                        environment,
                        path,
                        result,
                    });
                });
            }
            Effect::Git {
                environment,
                worktree,
                op,
                prompt,
            } => {
                // What a commit was tried with, for Fix with AI to be made from
                // when a hook refuses it.
                let attempted = match &op {
                    tsumugi_protocol::GitOp::Commit { message, .. } => Some(message.clone()),
                    _ => None,
                };
                let made = self.ask_in(
                    &environment,
                    Ask::Git {
                        worktree: worktree.clone(),
                        op,
                    },
                );
                let app = *self;
                spawn(async move {
                    let made = made.await;
                    if let Some(message) = attempted {
                        app.dispatch(match &made {
                            Answer::Failed { text } => Msg::CommitRefused {
                                environment: environment.clone(),
                                worktree: worktree.clone(),
                                message,
                                output: text.clone(),
                            },
                            _ => Msg::CommitMade {
                                environment: environment.clone(),
                                worktree: worktree.clone(),
                            },
                        });
                    }
                    match made {
                        Answer::Done => {
                            if prompt {
                                app.dispatch(Msg::PromptWent(true));
                            }
                        }
                        Answer::PullCreated { number, url } => {
                            if prompt {
                                app.dispatch(Msg::PromptWent(true));
                            }
                            app.dispatch(Msg::PullCreated {
                                environment: environment.clone(),
                                worktree: worktree.clone(),
                                number,
                            });
                            app.notice(format!("Opened pull request #{number}: {url}"));
                        }
                        Answer::Told { text } => {
                            if prompt {
                                app.dispatch(Msg::PromptWent(true));
                            }
                            if !text.is_empty() {
                                app.notice(text);
                            }
                        }
                        // What a hook or the remote said stays on screen, and
                        // what was written for a commit goes back to the prompt.
                        Answer::Failed { text } => {
                            if prompt {
                                app.dispatch(Msg::PromptWent(false));
                            }
                            app.status(Some(text));
                        }
                        answer => {
                            if prompt {
                                app.dispatch(Msg::PromptWent(false));
                            }
                            app.notice(format!("the work host answered {answer:?}"));
                        }
                    }
                });
            }
            Effect::GitHubWrite {
                environment,
                repository,
                listing,
                number,
                write,
                prompt,
            } => {
                let made = self.ask_in(
                    &environment,
                    Ask::GitHubWrite {
                        repository: repository.clone(),
                        listing,
                        number,
                        write,
                    },
                );
                let app = *self;
                spawn(async move {
                    match made.await {
                        Answer::Told { text } => {
                            if prompt {
                                app.dispatch(Msg::PromptWent(true));
                            }
                            app.dispatch(Msg::GitHubWritten {
                                environment,
                                repository,
                                listing,
                                number,
                            });
                            app.notice(text);
                        }
                        // Nothing was written: what was typed goes back to
                        // the prompt, and GitHub's own words stay on screen.
                        Answer::Failed { text } => {
                            if prompt {
                                app.dispatch(Msg::PromptWent(false));
                            } else {
                                // A box pressed in the page shows what was not
                                // written: read the page again to undo it.
                                app.dispatch(Msg::GitHubWritten {
                                    environment,
                                    repository,
                                    listing,
                                    number,
                                });
                            }
                            app.status(Some(text));
                        }
                        answer => {
                            if prompt {
                                app.dispatch(Msg::PromptWent(false));
                            }
                            app.notice(format!("the work host answered {answer:?}"));
                        }
                    }
                });
            }
            Effect::GenerateText {
                environment,
                worktree,
                action,
                profile,
                args,
                template,
            } => {
                let asked = self.ask_in(
                    &environment,
                    Ask::GenerateText {
                        worktree: worktree.clone(),
                        action,
                        profile,
                        args,
                        template,
                    },
                );
                let app = *self;
                spawn(async move {
                    let result = match asked.await {
                        Answer::Told { text } => Ok(text),
                        Answer::Failed { text } => Err(text),
                        answer => Err(format!("the work host answered {answer:?}")),
                    };
                    app.dispatch(Msg::GeneratedText {
                        environment,
                        worktree,
                        action,
                        result,
                    });
                });
            }
            Effect::ReviewGuide {
                environment,
                worktree,
                rev,
                request,
                generation,
            } => {
                let ask = match generation {
                    Some(recipe) => Ask::GenerateReviewGuide {
                        worktree: worktree.clone(),
                        rev: rev.clone(),
                        profile: recipe.profile,
                        args: recipe.args,
                        template: recipe.template,
                    },
                    None => Ask::ReviewGuide {
                        worktree: worktree.clone(),
                        rev: rev.clone(),
                    },
                };
                let answer = self.ask_in(&environment, ask);
                let app = *self;
                spawn(async move {
                    let result = match answer.await {
                        Answer::ReviewGuide { guide } => Ok(guide),
                        Answer::Failed { text } => Err(text),
                        answer => Err(format!("The work host answered {answer:?}")),
                    };
                    app.dispatch(Msg::ReviewGuideRead {
                        environment,
                        worktree,
                        rev,
                        request,
                        result,
                    });
                });
            }
            Effect::ReadReview {
                environment,
                worktree,
                rev,
                what,
            } => {
                use tsumugi_core::review_resume::{Answered, Read};
                let scope = tsumugi_protocol::ReviewScope {
                    worktree: worktree.clone(),
                    rev: rev.clone(),
                };
                let ask = match what {
                    Read::Resume => Ask::ReadReviewResume { scope },
                    Read::Since => Ask::ReadReviewSince { scope },
                    Read::History => Ask::ReadReviewCommentHistory { scope },
                };
                let answer = self.ask_in(&environment, ask);
                let app = *self;
                spawn(async move {
                    let result = match answer.await {
                        Answer::ReviewResume { resume } => Ok(Answered::Resume(resume)),
                        Answer::ReviewSince { since } => Ok(Answered::Since(since)),
                        Answer::ReviewCommentHistory { comments } => {
                            Ok(Answered::History(comments))
                        }
                        Answer::Failed { text } => Err(text),
                        answer => Err(format!("The work host answered {answer:?}")),
                    };
                    app.dispatch(Msg::ReviewResumeAnswered {
                        environment,
                        worktree,
                        rev,
                        result,
                    });
                });
            }
            Effect::MoveReviewPosition {
                environment,
                worktree,
                rev,
                guide,
                based_on,
                position,
            } => {
                let answer = self.ask_in(
                    &environment,
                    Ask::MoveReviewPosition {
                        scope: tsumugi_protocol::ReviewScope {
                            worktree: worktree.clone(),
                            rev: rev.clone(),
                        },
                        guide,
                        based_on,
                        position,
                    },
                );
                let app = *self;
                spawn(async move {
                    let result = match answer.await {
                        Answer::ReviewPositionMoved { accepted, resume } => {
                            Ok(tsumugi_core::review_resume::Answered::Moved { accepted, resume })
                        }
                        Answer::Failed { text } => Err(text),
                        answer => Err(format!("The work host answered {answer:?}")),
                    };
                    app.dispatch(Msg::ReviewResumeAnswered {
                        environment,
                        worktree,
                        rev,
                        result,
                    });
                });
            }
            Effect::ConfirmReviewPoint {
                environment,
                worktree,
                rev,
                token,
            } => {
                let answer = self.ask_in(
                    &environment,
                    Ask::ConfirmReviewPoint {
                        scope: tsumugi_protocol::ReviewScope {
                            worktree: worktree.clone(),
                            rev: rev.clone(),
                        },
                        token,
                    },
                );
                let app = *self;
                spawn(async move {
                    let result = match answer.await {
                        Answer::ReviewConfirmed { confirmed, since } => {
                            Ok(tsumugi_core::review_resume::Answered::Confirmed {
                                confirmed,
                                since,
                            })
                        }
                        Answer::Failed { text } => Err(text),
                        answer => Err(format!("The work host answered {answer:?}")),
                    };
                    app.dispatch(Msg::ReviewResumeAnswered {
                        environment,
                        worktree,
                        rev,
                        result,
                    });
                });
            }
            Effect::GitHubFixContext {
                environment,
                repository,
                number,
                checks,
                fix,
            } => {
                let read = self.ask_in(
                    &environment,
                    Ask::GitHubFixContext {
                        repository: repository.clone(),
                        number,
                        checks,
                    },
                );
                let app = *self;
                spawn(async move {
                    let result = match read.await {
                        Answer::FixContext { context } => Ok(context),
                        Answer::Failed { text } => Err(text),
                        answer => Err(format!("the work host answered {answer:?}")),
                    };
                    app.dispatch(Msg::GitHubFixRead {
                        environment,
                        repository,
                        fix,
                        result,
                    });
                });
            }
            _ => unreachable!(),
        }
    }
}
