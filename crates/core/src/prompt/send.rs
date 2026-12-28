//! Sending what is written: taken from the prompt, composed by the host for
//! the agent it goes to, refused with a word to the user when it cannot go
//! where it was written for, and put back when it could not be sent.

use std::path::PathBuf;
use std::time::Duration;

use tsumugi_model::Agent;
use tsumugi_protocol::{Request, Typing};

use crate::chrome::status_line;
use crate::content::{Area, DraftOptions, Tab, fresh_name, label_from, named, shows_prompt};
use crate::effect::Effect;
use crate::msg::Msg;
use crate::state::ViewState;
use crate::tree;
use crate::update::step;

/// How long the host is given to compose a prompt before it is put back.
pub const COMPOSE_WAIT: Duration = Duration::from_secs(5);

/// A prompt on its way.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Sending {
    /// Taken from the prompt, which has not answered yet.
    Taking {
        tab: Option<Tab>,
        purpose: Purpose,
        launch: Option<Box<Launch>>,
    },
    /// Taken, and asked of the host how it is typed, by the request
    /// numbered `asked`.
    Composing {
        asked: u64,
        taken: Taken,
        launch: Option<Box<Launch>>,
    },
    /// Handed to the window to send, and put back should it fail.
    Handed(Taken),
}

// A draft can close and lose its options while the editor or host answers.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Launch {
    agent: Agent,
    profile: tsumugi_model::profile::ProfileId,
    options: DraftOptions,
    claim: Option<tsumugi_protocol::PullRequestCommentsDraftClaim>,
}

impl Launch {
    fn for_draft(state: &ViewState, tab: Option<&Tab>) -> Option<Box<Self>> {
        let drafts = &state.content.drafts;
        let options = match tab {
            Some(draft @ Tab::Draft { .. }) => drafts.options.get(draft),
            None => drafts.next.get(&state.hosts.environment),
            Some(_) => return None,
        };
        Some(Box::new(Self {
            agent: crate::content::agent_of(state, tab),
            profile: crate::content::profile_of(state, tab),
            options: options.cloned().unwrap_or_default(),
            claim: tab.and_then(|draft| drafts.claims.get(draft).cloned()),
        }))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Purpose {
    Message,
    GitHub(Option<super::github_write::Aim>),
    Pull(super::pull_request::Pulling),
    Base(super::base::Basing),
    Branch(super::branch::Branching),
    Commit(super::Committing),
}

impl super::PromptView {
    fn purpose(&self, tab: Option<&Tab>) -> Purpose {
        if matches!(tab, Some(Tab::GitHub { .. })) {
            Purpose::GitHub(self.writing.clone())
        } else if let Some(pulling) = &self.pulling {
            Purpose::Pull(pulling.clone())
        } else if let Some(basing) = &self.basing {
            Purpose::Base(basing.clone())
        } else if let Some(branching) = &self.branching {
            Purpose::Branch(branching.clone())
        } else if let Some(commit) = &self.committing {
            Purpose::Commit(commit.clone())
        } else {
            Purpose::Message
        }
    }

    pub fn taking_base(&self) -> bool {
        matches!(
            self.sending,
            Some(Sending::Taking {
                purpose: Purpose::Base(_),
                ..
            })
        )
    }

    pub fn still_taking(&self, active: Option<&Tab>) -> bool {
        matches!(&self.sending, Some(Sending::Taking { tab, purpose, .. })
            if tab.as_ref() == active && *purpose == self.purpose(active))
    }
}

/// What was taken from the prompt, as the window found it and the host
/// composed it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Taken {
    /// The tab it was written for.
    pub tab: Option<Tab>,
    pub text: String,
    pub images: Vec<PathBuf>,
    /// The agent it goes to.
    pub agent: Agent,
    /// The agent runs it as a shell command, as the host says.
    pub shell: bool,
    /// An image attached is no longer there, as the host says.
    pub image_missing: bool,
    /// How it is typed into its session, as the host composed it.
    pub typing: Vec<Typing>,
}

impl Taken {
    /// The images attached, which the agent is given as images.
    pub fn pictures(&self) -> Vec<PathBuf> {
        self.images
            .iter()
            .filter(|p| crate::attach::is_picture(p))
            .cloned()
            .collect()
    }

    /// What else is attached: files and links, named in the text sent.
    pub fn references(&self) -> Vec<PathBuf> {
        self.images
            .iter()
            .filter(|p| !crate::attach::is_picture(p))
            .cloned()
            .collect()
    }

    /// `text` as it is sent, with the files and links attached named below
    /// it. The text written is kept as it is, so a prompt put back holds
    /// them as attachments again rather than in what is written.
    pub fn sent_text(&self) -> String {
        crate::attach::with_references(&self.text, &self.references())
    }
}

/// Send what is written, unless a prompt is on its way already or the
/// focused window shows no prompt.
pub(crate) fn send(state: &mut ViewState) -> Vec<Effect> {
    if state.prompt.is_sending() || !shows_prompt(state.content.active()) {
        return Vec::new();
    }
    let tab = state.content.active().cloned();
    let purpose = state.prompt.purpose(tab.as_ref());
    let launch = Launch::for_draft(state, tab.as_ref());
    state.prompt.sending = Some(Sending::Taking {
        tab,
        purpose,
        launch,
    });
    vec![Effect::TakePrompt]
}

/// The prompt held nothing to send.
pub(crate) fn nothing_taken(state: &mut ViewState) -> Vec<Effect> {
    state.prompt.sending = None;
    Vec::new()
}

/// What was taken goes where it was written for once the host has composed
/// it. One for a session waiting on an answer is put back at once, with a
/// word to the user why: the Enter that ends a prompt would pick the choice
/// in front, usually Yes. The prompt waits for it to be answered, and the
/// keys go where the answer is given.
pub(crate) fn taken(state: &mut ViewState, mut taken: Taken) -> Vec<Effect> {
    let purpose = state.prompt.purpose(taken.tab.as_ref());
    let launch = if let Some(Sending::Taking {
        tab,
        purpose: original,
        launch,
    }) = state.prompt.sending.take()
    {
        // Sending with nothing open creates a scratch draft before delivery.
        let scratch = tab.is_none() && matches!(taken.tab, Some(Tab::Draft { .. }));
        // A message goes to the tab it was written for, though another be
        // shown by now; what is asked of the prompt is for the tab shown.
        let left = purpose != Purpose::Message && state.content.active() != taken.tab.as_ref();
        if (!scratch && tab != taken.tab) || left || original != purpose {
            return vec![restore(taken)];
        }
        launch
    } else {
        Launch::for_draft(state, taken.tab.as_ref())
    };
    match purpose {
        Purpose::GitHub(_) => return super::github_write::taken(state, taken),
        Purpose::Pull(pulling) => return super::pull_request::taken(state, pulling, taken),
        Purpose::Base(basing) => return super::base::taken(state, basing, taken),
        Purpose::Branch(branching) => return super::branch::taken(state, branching, taken),
        Purpose::Message => {}
        Purpose::Commit(commit) => {
            state.prompt.sending = Some(Sending::Handed(taken.clone()));
            return vec![Effect::Git {
                environment: commit.environment,
                worktree: commit.worktree,
                op: tsumugi_protocol::GitOp::Commit {
                    message: taken.text,
                    amend: commit.amend,
                },
                prompt: true,
            }];
        }
    }
    if waits(&state.hosts, taken.tab.as_ref()) {
        let mut effects = step(state, Msg::Focus(Area::Console));
        effects.extend(refuse(
            state,
            "Answer the session above first; your message waits here",
            taken,
        ));
        return effects;
    }
    state.prompt.asked += 1;
    let asked = state.prompt.asked;
    if let Some(launch) = &launch {
        taken.agent = launch.agent;
    }
    let request = Request::Compose {
        asked,
        agent: taken.agent,
        text: taken.sent_text(),
        images: taken.pictures(),
    };
    let environment = state.hosts.environment_of(taken.tab.as_ref()).clone();
    state.prompt.sending = Some(Sending::Composing {
        asked,
        taken,
        launch,
    });
    vec![
        Effect::Host {
            environment,
            request,
        },
        Effect::LapseCompose {
            asked,
            after: COMPOSE_WAIT,
        },
    ]
}

/// The host composed the prompt on its way: it goes where it was written
/// for, a session's input or a new session from its draft. What cannot go
/// is put back, with a word to the user why.
pub(crate) fn composed(state: &mut ViewState) -> Vec<Effect> {
    let Some(Sending::Composing { asked, taken, .. }) = &state.prompt.sending else {
        return Vec::new();
    };
    let Some(composed) = state
        .hosts
        .work(state.hosts.environment_of(taken.tab.as_ref()))
        .and_then(|w| w.prompt.composed.as_ref())
        .filter(|c| c.asked == *asked)
        .cloned()
    else {
        return Vec::new();
    };
    let Some(Sending::Composing { taken, launch, .. }) = state.prompt.sending.take() else {
        return Vec::new();
    };
    go(
        state,
        Taken {
            shell: composed.shell,
            image_missing: composed.image_missing,
            typing: composed.typing,
            ..taken
        },
        launch,
    )
}

/// The host has not composed the prompt numbered `asked`, if it is still on
/// its way: it is put back, with a word why.
pub(crate) fn lapsed(state: &mut ViewState, asked: u64) -> Vec<Effect> {
    match state.prompt.sending.take() {
        Some(Sending::Composing {
            asked: was, taken, ..
        }) if was == asked => refuse(
            state,
            "The work host did not answer; your message waits here",
            taken,
        ),
        sending => {
            state.prompt.sending = sending;
            Vec::new()
        }
    }
}

/// `notice` said, and `taken` put back.
fn refuse(state: &mut ViewState, notice: &str, taken: Taken) -> Vec<Effect> {
    state.prompt.sending = None;
    let mut effects = status_line::notice(&mut state.chrome.status, notice.into());
    effects.push(restore(taken));
    effects
}

/// Whether the destination currently takes prompt keys as an answer.
pub fn waits(hosts: &crate::host::Hosts, tab: Option<&Tab>) -> bool {
    match tab {
        Some(Tab::Session(environment, id)) => hosts
            .session(environment, id)
            .is_some_and(|(_, s)| s.state.takes_every_key()),
        _ => false,
    }
}

fn go(state: &mut ViewState, taken: Taken, launch: Option<Box<Launch>>) -> Vec<Effect> {
    let has_images = !taken.images.is_empty();
    match taken.tab.clone() {
        _ if has_images && taken.shell => {
            refuse(state, "Images cannot be sent with a shell command", taken)
        }
        _ if taken.image_missing => refuse(
            state,
            "An attached image is unavailable; remove it or paste it again",
            taken,
        ),
        // A dialog may have opened while the host composed the prompt.
        _ if waits(&state.hosts, taken.tab.as_ref()) => refuse(
            state,
            "Answer the session first; your message waits with it",
            taken,
        ),
        Some(Tab::Session(_, _)) => {
            state.prompt.sending = Some(Sending::Handed(taken.clone()));
            vec![Effect::SendPrompt(Box::new(taken))]
        }
        Some(Tab::Draft { .. })
            if named(&taken.text).0.is_some()
                && named(&taken.text).1.trim().is_empty()
                && !has_images =>
        {
            refuse(
                state,
                "Write what the session is to do below its name",
                taken,
            )
        }
        // Given as the first prompt, a shell line is not known to run as a
        // command; it could reach the model as a message.
        Some(Tab::Draft { .. }) if taken.shell => refuse(
            state,
            "A shell line runs in a session: start it with a message first",
            taken,
        ),
        Some(draft @ Tab::Draft { .. }) => {
            let (given, text) = named(&taken.text);
            let text = crate::attach::with_references(&text, &taken.references());
            let name_given = given.is_some();
            let label = given.unwrap_or_else(|| label_from(&text));
            let listed = tree::listed(state.hosts.work(draft.environment()));
            let names: Vec<&str> = listed.sessions().map(|(_, s)| s.name.as_str()).collect();
            let name = fresh_name(&label, &names);
            let Launch {
                options,
                profile,
                claim,
                ..
            } = *launch.expect("a draft carries its launch options");
            state.prompt.sending = Some(Sending::Handed(taken.clone()));
            vec![Effect::StartDraft(Box::new(Start {
                draft,
                profile,
                name,
                name_given,
                text,
                options,
                taken,
                claim,
            }))]
        }
        Some(
            Tab::Terminal(_, _)
            | Tab::Viewer(_, _)
            | Tab::Drawn { .. }
            | Tab::GitHub { .. }
            | Tab::CheckLog { .. }
            | Tab::Board(_)
            | Tab::BotHome { .. }
            | Tab::Diff { .. }
            | Tab::Browser { .. },
        )
        | None => {
            state.prompt.sending = None;
            vec![restore(taken)]
        }
    }
}

/// A new session to start from a draft with its first prompt.
#[derive(Debug, Clone, PartialEq)]
pub struct Start {
    pub draft: Tab,
    /// The profile it starts from.
    pub profile: tsumugi_model::profile::ProfileId,
    /// Its name: the one given above the prompt, or one made from it.
    pub name: String,
    /// Whether the name was given above the prompt.
    pub name_given: bool,
    /// The prompt, without the name given above it.
    pub text: String,
    pub options: DraftOptions,
    pub taken: Taken,
    pub claim: Option<tsumugi_protocol::PullRequestCommentsDraftClaim>,
}

/// The prompt handed to the window went, or did not: one that did not is
/// put back where it was written for.
pub(crate) fn sent(state: &mut ViewState, ok: bool) -> Vec<Effect> {
    let Some(Sending::Handed(taken)) = state.prompt.sending.take() else {
        return Vec::new();
    };
    if ok {
        state.prompt.committing = None;
        state.prompt.pulling = None;
        state.prompt.basing = None;
        state.prompt.branching = None;
        state.prompt.writing = None;
        vec![Effect::PromptSent]
    } else {
        vec![restore(taken)]
    }
}

pub(crate) fn retained(state: &mut ViewState) -> Vec<Effect> {
    state.prompt.sending = None;
    Vec::new()
}

fn restore(taken: Taken) -> Effect {
    Effect::PromptRestore {
        tab: taken.tab,
        text: taken.text,
        images: taken.images,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenario::Scenario;
    use crate::testing::{listing, session, session_tab, show};
    use tsumugi_model::{State, Wait};
    use tsumugi_protocol::{Composed, PromptChange};

    #[test]
    fn leaving_a_commit_while_taking_its_message_never_composes_it_for_the_session() {
        let mut state = ViewState::default();
        let tab = session_tab("a");
        step(&mut state, show(tab.clone()));
        crate::prompt::begin_commit(&mut state, tab.environment().clone(), "/w".into(), false);
        assert!(step(&mut state, Msg::PromptSend).contains(&Effect::TakePrompt));
        step(&mut state, Msg::Focus(Area::Sidebar));
        let message = Taken {
            tab: Some(tab),
            text: "private commit".into(),
            images: vec!["a.png".into()],
            ..Default::default()
        };
        let effects = step(&mut state, Msg::PromptTaken(Box::new(message.clone())));
        assert!(effects.contains(&restore(message)));
        assert!(!state.prompt.is_sending());
    }

    #[test]
    fn splitting_away_from_a_commit_does_not_commit_the_new_drafts_prompt() {
        let mut state = ViewState::default();
        step(&mut state, show(session_tab("a")));
        crate::prompt::begin_commit(&mut state, crate::testing::here(), "/w".into(), false);
        step(&mut state, Msg::Window(crate::actions::Action::WindowSplit));
        assert!(matches!(state.content.active(), Some(Tab::Draft { .. })));
        assert_eq!(state.content.focus, Area::Prompt);
        assert!(state.prompt.committing.is_none());
    }

    #[test]
    fn creating_the_scratch_draft_during_send_keeps_the_commit() {
        let mut state = ViewState::default();
        crate::prompt::begin_commit(&mut state, crate::testing::here(), "/w".into(), false);
        step(&mut state, Msg::PromptSend);
        step(
            &mut state,
            Msg::Draft {
                worktree: "/scratch".into(),
                write: false,
            },
        );
        let message = Taken {
            tab: state.content.active().cloned(),
            text: "fix".into(),
            ..Default::default()
        };
        let effects = step(&mut state, Msg::PromptTaken(Box::new(message)));
        assert!(effects.iter().any(|effect| matches!(
            effect,
            Effect::Git {
                op: tsumugi_protocol::GitOp::Commit { .. },
                ..
            }
        )));
    }

    #[test]
    fn a_message_goes_to_its_tab_though_another_is_shown_before_it_is_taken() {
        let tab = session_tab("a");
        let message = Taken {
            tab: Some(tab.clone()),
            text: "hello".into(),
            ..Default::default()
        };
        let run = Scenario::new()
            .event(listing([session("a"), session("b")]))
            .send(show(tab))
            .send(Msg::PromptSend)
            .send(show(session_tab("b")))
            .send(Msg::PromptTaken(Box::new(message.clone())));
        assert!(run.state().prompt.is_sending());
        assert!(!run.last_effects().contains(&restore(message)));
    }

    #[test]
    fn closing_a_draft_during_send_cannot_reset_its_permissions() {
        use crate::actions::Action;
        use tsumugi_model::AgentPermissions;

        for close_before_take in [true, false] {
            let draft = Tab::draft(crate::testing::here(), "/r");
            let mut run = Scenario::new()
                .event(listing([session("a")]))
                .send(show(draft.clone()))
                .send(Msg::DraftOptions {
                    tab: Some(draft.clone()),
                    options: DraftOptions {
                        permissions: AgentPermissions::ReadOnly,
                        ..Default::default()
                    },
                })
                .send(Msg::PromptSend);
            if close_before_take {
                run = run.send(Msg::Window(Action::TabClose));
            }
            run = run.send(Msg::PromptTaken(Box::new(Taken {
                tab: Some(draft),
                text: "review".into(),
                ..Default::default()
            })));
            if !close_before_take {
                run = run.send(Msg::Window(Action::TabClose));
            }
            assert!(run.state().content.drafts.options.is_empty());
            let run = run.tell(PromptChange::Composed {
                composed: Composed {
                    asked: 1,
                    shell: false,
                    image_missing: false,
                    typing: Vec::new(),
                },
            });
            assert!(run.last_effects().iter().any(|effect| matches!(
                effect, Effect::StartDraft(start)
                    if start.options.permissions == AgentPermissions::ReadOnly
            )));
        }
    }

    #[test]
    fn a_permission_request_during_composition_does_not_receive_enter() {
        let tab = session_tab("a");
        let run = Scenario::new()
            .event(listing([session("a").state(State::Working)]))
            .send(show(tab.clone()))
            .send(Msg::PromptSend)
            .send(Msg::PromptTaken(Box::new(Taken {
                tab: Some(tab.clone()),
                text: "go".into(),
                agent: Agent::Claude,
                ..Default::default()
            })))
            .event(listing([
                session("a").state(State::Waiting(Wait::Permission))
            ]))
            .tell(PromptChange::Composed {
                composed: Composed {
                    asked: 1,
                    shell: false,
                    image_missing: false,
                    typing: vec![Typing::Key {
                        name: "Enter".into(),
                    }],
                },
            });
        assert!(!run.state().prompt.is_sending());
        assert!(run.last_effects().iter().any(|effect| matches!(
            effect, Effect::PromptRestore { tab: Some(t), text, .. } if t == &tab && text == "go"
        )));
        assert!(
            !run.effects()
                .iter()
                .any(|effect| matches!(effect, Effect::SendPrompt(_)))
        );
    }

    #[test]
    fn a_prompt_kept_in_place_is_not_appended_again_when_its_send_is_retained() {
        let mut state = ViewState::default();
        state.prompt.sending = Some(Sending::Handed(Taken {
            text: "original".into(),
            ..Default::default()
        }));
        let effects = step(&mut state, Msg::PromptRetained);
        assert!(state.prompt.sending.is_none());
        assert!(
            effects.is_empty(),
            "retaining must not restore a duplicate: {effects:?}"
        );
    }
}
