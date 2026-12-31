//! The messages that wait in the queue of the session the prompt writes to:
//! listed on the prompt's card, sent at once, and joined by a prompt sent
//! while the work host queues for the session.

use std::collections::HashMap;

use tsumugi_model::{Agent, Session, host_queues_prompt, queue_words};
use tsumugi_protocol::ConversationRead;

use crate::content::Tab;
use crate::effect::Effect;
use crate::host::{Hosts, Readings, Work};
use crate::prompt::PromptView;
use crate::state::ViewState;

/// What the window holds of the queues besides what the hosts read.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Sends {
    pub(super) side_chat: bool,
    /// Keep the send busy even if its message leaves before the answer.
    sending: HashMap<Tab, Option<First>>,
    /// Why the last send of a session's queue failed, kept with the message
    /// that was first to wait then.
    failed: HashMap<Tab, (First, String)>,
}

#[derive(Debug, Clone, PartialEq)]
struct First {
    conversation: String,
    id: Option<u64>,
    text: String,
}

impl First {
    /// A session no window shows is not read, which says nothing of its queue.
    fn still_waits(&self, hosts: &Hosts, tab: &Tab) -> bool {
        let Tab::Session(environment, id) = tab else {
            return false;
        };
        if hosts.session(environment, id).is_none() {
            return false;
        }
        waiting(hosts, hosts.whole(environment), tab).is_none_or(|(_, read)| {
            self.conversation == read.id
                && self.id == read.queued_ids.first().copied().flatten()
                && Some(&self.text) == read.queued.first()
        })
    }
}

pub(super) fn keep_waiting(queues: &mut Sends, hosts: &Hosts) {
    for (tab, first) in &mut queues.sending {
        if first.as_ref().is_some_and(|f| !f.still_waits(hosts, tab)) {
            *first = None;
        }
    }
    queues
        .failed
        .retain(|tab, (f, _)| f.still_waits(hosts, tab));
}

/// The queue the prompt's card lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueueCard {
    pub queued: Vec<String>,
    pub take_ids: Vec<Option<u64>>,
    pub side_chats: Vec<Option<u64>>,
    pub send_now: bool,
    pub note: String,
    /// Whether it is being sent now.
    pub sending: bool,
    /// Why it could not be sent.
    pub failed: Option<String>,
}

/// The session `tab` shows and what `work`, that of its environment, reads
/// as waiting for it.
fn waiting<'a>(
    hosts: &'a Hosts,
    work: Option<Work<'a>>,
    tab: &Tab,
) -> Option<(&'a Session, &'a ConversationRead)> {
    let Tab::Session(environment, id) = tab else {
        return None;
    };
    let (_, session) = hosts.session(environment, id)?;
    let read = work?.details.sessions.get(id)?.conversation.as_ref()?;
    (read.id == session.session_id).then_some((session, read))
}

/// The queue of the session `tab` shows, while something waits in it; the
/// window holds its hosts apart from what they read, `readings`.
pub fn card(hosts: &Hosts, readings: &Readings, view: &PromptView, tab: &Tab) -> Option<QueueCard> {
    let work = hosts.joined(tab.environment(), readings);
    let (session, read) = waiting(hosts, work, tab)?;
    let queued = &read.queued;
    if queued.is_empty() || !session.lists_queue() {
        return None;
    }
    let words = queue_words(Some(session.agent));
    Some(QueueCard {
        queued: queued.to_vec(),
        take_ids: if can_take(hosts, tab, session.agent) {
            read.queued_ids.clone()
        } else {
            Vec::new()
        },
        side_chats: if offers_side_chat(hosts, tab) {
            read.queued_ids.clone()
        } else {
            Vec::new()
        },
        send_now: words.send_now,
        note: words.note,
        sending: view.queues.sending.contains_key(tab),
        failed: view.queues.failed.get(tab).map(|(_, why)| why.clone()),
    })
}

/// Whether a prompt of `agent` for the session of `tab` is asked of the work
/// host, which queues it, rather than typed into the session.
pub fn goes_to_host_queue(hosts: &Hosts, readings: &Readings, tab: &Tab, agent: Agent) -> bool {
    let Tab::Session(environment, id) = tab else {
        return false;
    };
    let Some((_, session)) = hosts.session(environment, id) else {
        return false;
    };
    // Claude Code keeps its own queue, which nothing waits behind here.
    let work = hosts.joined(environment, readings);
    let pending = agent != Agent::Claude
        && waiting(hosts, work, tab).is_some_and(|(_, read)| !read.queued.is_empty());
    // One that answers a wait is put back before it gets here.
    host_queues_prompt(agent, &session.state, false, pending)
}

/// Send what waits for the session of `tab` now, unless that is under way.
pub(crate) fn send_now(state: &mut ViewState, tab: Tab) -> Vec<Effect> {
    let Tab::Session(environment, id) = &tab else {
        return Vec::new();
    };
    let Some((session, read)) = waiting(&state.hosts, state.hosts.whole(environment), &tab) else {
        return Vec::new();
    };
    let Some(text) = read.queued.first() else {
        return Vec::new();
    };
    let (session_id, agent) = (id.clone(), session.agent);
    let queues = &mut state.prompt.queues;
    if queues.side_chat || queues.sending.contains_key(&tab) {
        return Vec::new();
    }
    queues.failed.remove(&tab);
    let first = First {
        conversation: read.id.clone(),
        id: read.queued_ids.first().copied().flatten(),
        text: text.clone(),
    };
    queues.sending.insert(tab.clone(), Some(first));
    vec![Effect::SendQueuedNow {
        tab,
        session: session_id,
        agent,
    }]
}

/// The host answered the send of `tab`'s queue: nothing, or why it failed.
pub(crate) fn answered(state: &mut ViewState, tab: Tab, failed: Option<String>) -> Vec<Effect> {
    let queues = &mut state.prompt.queues;
    if let (Some(Some(first)), Some(why)) = (queues.sending.remove(&tab), failed) {
        queues.failed.insert(tab, (first, why));
    }
    Vec::new()
}

fn can_take(hosts: &Hosts, tab: &Tab, agent: Agent) -> bool {
    !matches!(agent, Agent::Claude | Agent::Generic)
        && matches!(hosts.get(tab.environment()).map(|h| &h.link),
            Some(crate::host::Link::Ready { version }) if *version >= tsumugi_protocol::TAKE_QUEUED)
}

pub(super) fn take(state: &mut ViewState, tab: Tab, item: u64, edit: bool) -> Vec<Effect> {
    let hosts = &state.hosts;
    let Some((session, read)) = waiting(hosts, hosts.whole(tab.environment()), &tab) else {
        return vec![];
    };
    if !can_take(hosts, &tab, session.agent)
        || !read.queued_ids.contains(&Some(item))
        || side_chat_busy(&state.prompt, &tab)
    {
        return vec![];
    }
    state.prompt.queues.failed.remove(&tab);
    state.prompt.queues.sending.insert(tab.clone(), None);
    vec![Effect::TakeQueued(tab, item, edit)]
}

/// Text to append to a draft when the host returns a queued message.
pub fn edit_suffix(draft: &str, text: &str) -> String {
    if draft.is_empty() || text.is_empty() {
        text.to_owned()
    } else {
        format!("\n\n{text}")
    }
}

pub fn offers_side_chat(hosts: &Hosts, tab: &Tab) -> bool {
    let Tab::Session(env, id) = tab else {
        return false;
    };
    matches!(hosts.get(env).map(|h|&h.link),Some(crate::host::Link::Ready{version}) if *version>=tsumugi_protocol::BOT_SIDE_CHAT)
        && hosts.session(env, id).is_some_and(|(_, s)| {
            tsumugi_model::offers_bot_side_chat(
                &s.state,
                s.home_chat.is_some() || s.started_as.is_some(),
            )
        })
}

pub fn side_chat_busy(prompt: &PromptView, tab: &Tab) -> bool {
    prompt.is_sending() || prompt.queues.sending.contains_key(tab)
}

pub(super) fn start_side_chat(state: &mut ViewState, tab: Tab, item: Option<u64>) -> Vec<Effect> {
    if side_chat_busy(&state.prompt, &tab)
        || state.content.active() != Some(&tab)
        || !offers_side_chat(&state.hosts, &tab)
    {
        return vec![];
    }
    state.prompt.queues.side_chat = true;
    vec![Effect::SideChat(tab, item)]
}

pub(super) fn side_chat_answered(
    state: &mut ViewState,
    result: Result<Tab, String>,
) -> Vec<Effect> {
    state.prompt.queues.side_chat = false;
    let status = &mut state.chrome.status;
    match result {
        Ok(tab) => {
            let effects = crate::chrome::status_line::notice(status, "Side chat started".into());
            status.open = Some(tab);
            effects
        }
        Err(why) => crate::chrome::status_line::notice(status, why),
    }
}

#[cfg(test)]
mod tests;
