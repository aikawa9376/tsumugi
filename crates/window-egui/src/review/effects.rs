use super::*;
use tsumugi_core::{
    effect::Effect,
    review_resume::{Answered, Read},
};
use tsumugi_protocol::ReviewScope;
#[derive(Default)]
pub(super) struct Stage(pub(super) Actions);

#[derive(Default)]
pub(crate) struct Actions(Vec<(WindowId, Tab, V)>);
impl Actions {
    pub(crate) fn push(&mut self, id: WindowId, tab: &Tab, action: V) {
        self.0.push((id, tab.clone(), action))
    }
    pub(crate) fn publish(&mut self, ui: &Ui) {
        for (id, tab, action) in self.0.drain(..) {
            ui.ctx().data_mut(|data| {
                data.get_temp_mut_or_default::<Vec<V>>(egui::Id::unique((
                    "viewer-actions",
                    id,
                    tab,
                )))
                .push(action)
            });
        }
    }
    pub(crate) fn take(ui: &Ui, id: WindowId, tab: &Tab) -> Vec<V> {
        ui.ctx().data_mut(|data| {
            data.remove_temp(egui::Id::unique(("viewer-actions", id, tab)))
                .unwrap_or_default()
        })
    }
}
impl Part for Stage {
    fn side(&mut self, ui: &mut Ui, draw: &mut Draw<'_>) {
        pictures::retain(ui, draw.state);
        self.0.publish(ui)
    }
    fn effect(&mut self, state: &State, e: Effect, _: &mut Vec<Msg>) -> Option<Effect> {
        let (environment, worktree, rev, ask) = match e {
            Effect::Viewer { window, action, .. }
                if matches!(
                    state.view.content.windows.shows(window),
                    Some(Tab::Diff { .. })
                ) =>
            {
                self.0
                    .push(window, state.view.content.windows.shows(window)?, action);
                return None;
            }
            Effect::ReviewGuide {
                environment,
                worktree,
                rev,
                request,
                generation,
            } if state.reaches(&environment) => {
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
                let env = environment.clone();
                state.ask_in(&env, ask, move |answer| {
                    vec![Msg::ReviewGuideRead {
                        environment,
                        worktree,
                        rev,
                        request,
                        result: match answer {
                            Answer::ReviewGuide { guide } => Ok(guide),
                            Answer::Failed { text } => Err(text),
                            _ => Err("Could not read the guide".into()),
                        },
                    }]
                });
                return None;
            }
            Effect::ReadReview {
                environment,
                worktree,
                rev,
                what,
            } if state.reaches(&environment) => {
                let scope = ReviewScope {
                    worktree: worktree.clone(),
                    rev: rev.clone(),
                };
                let ask = match what {
                    Read::Resume => Ask::ReadReviewResume { scope },
                    Read::History => Ask::ReadReviewCommentHistory { scope },
                    Read::Since => Ask::ReadReviewSince { scope },
                };
                (environment, worktree, rev, ask)
            }
            Effect::MoveReviewPosition {
                environment,
                worktree,
                rev,
                guide,
                based_on,
                position,
            } if state.reaches(&environment) => {
                let scope = ReviewScope {
                    worktree: worktree.clone(),
                    rev: rev.clone(),
                };
                (
                    environment,
                    worktree,
                    rev,
                    Ask::MoveReviewPosition {
                        scope,
                        guide,
                        based_on,
                        position,
                    },
                )
            }
            Effect::ConfirmReviewPoint {
                environment,
                worktree,
                rev,
                token,
            } if state.reaches(&environment) => {
                let scope = ReviewScope {
                    worktree: worktree.clone(),
                    rev: rev.clone(),
                };
                (
                    environment,
                    worktree,
                    rev,
                    Ask::ConfirmReviewPoint { scope, token },
                )
            }
            other => return Some(other),
        };
        let env = environment.clone();
        state.ask_in(&env, ask, move |a| {
            vec![Msg::ReviewResumeAnswered {
                environment,
                worktree,
                rev,
                result: match a {
                    Answer::ReviewResume { resume } => Ok(Answered::Resume(resume)),
                    Answer::ReviewSince { since } => Ok(Answered::Since(since)),
                    Answer::ReviewCommentHistory { comments } => Ok(Answered::History(comments)),
                    Answer::ReviewPositionMoved { accepted, resume } => {
                        Ok(Answered::Moved { accepted, resume })
                    }
                    Answer::ReviewConfirmed { confirmed, since } => {
                        Ok(Answered::Confirmed { confirmed, since })
                    }
                    Answer::Failed { text } => Err(text),
                    _ => Err("Could not read the review position".into()),
                },
            }]
        });
        None
    }
}
