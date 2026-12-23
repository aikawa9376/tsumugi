//! A question a supervised worker, or the leader of a task a session queued,
//! puts to the session above it before it asks the user.
use rusqlite::{TransactionBehavior, params};
use tsumugi_model::SessionId;

use super::workers::{ASKING, ENDED, REPORTED, event_of, opener_of};
use super::{Code, Error, MessageId, Result, Session, Store, insert_kind};

/// What a question's message opens with, which its recipient's agent reads.
pub(super) const QUESTION: &str = "worker_question";

/// Why a caller is sent to the user: nobody is above it to ask.
const ASK_THE_USER: &str = "ask the user directly";

impl Store {
    /// The session `caller`'s question goes to, and the task it asks for when
    /// it leads one: its supervisor, or else the session holding the
    /// notices of the task it leads.
    fn question_route(&self, caller: SessionId) -> Result<(Session, Option<String>)> {
        if event_of(&self.connection, caller)?.is_some() {
            let opener = opener_of(&self.connection, caller, &mut Default::default())?;
            if opener.ended {
                return Err(Error::new(
                    Code::Refused,
                    format!(
                        "{} has ended and cannot be asked: {ASK_THE_USER}",
                        opener.name
                    ),
                ));
            }
            return Ok((opener, None));
        }
        let Some(kept) = self.requester_of_leader(caller)? else {
            return Err(Error::new(
                Code::Refused,
                format!(
                    "no session supervises this one or queued its task, so there is no one to consult: {ASK_THE_USER}"
                ),
            ));
        };
        let requester = self.describe_requester(
            &kept,
            &crate::projects::projects_root(),
            &mut Default::default(),
        )?;
        let Some(holder) = requester.holder else {
            return Err(Error::new(
                Code::Refused,
                format!(
                    "{} has ended and cannot be asked: {ASK_THE_USER}",
                    requester.name
                ),
            ));
        };
        let task = self
            .numbered_local_issues()?
            .into_iter()
            .find(|(_, issue)| issue.id == kept.issue)
            .map(|(number, issue)| format!("#{number} {}", issue.title));
        let holder = self
            .session(holder)?
            .ok_or_else(|| Error::new(Code::NotFound, "the requesting session is unknown"))?;
        Ok((holder, task))
    }

    /// The session `caller` would put a question to, to be woken when it
    /// sleeps before the question is sent.
    pub fn question_recipient(&self, caller: SessionId) -> Result<Session> {
        self.question_route(caller).map(|(session, _)| session)
    }

    /// Puts `question`, with the `options` it offers, to the session above
    /// `caller`, or to `recipient` in its place when that one was woken, and
    /// answers the message and who got it. A supervised worker is marked as
    /// asking, so that its turn ending to await the answer is not told as a
    /// stop; a leader's report to its requester stays unsettled.
    pub fn ask_opener(
        &mut self,
        caller: SessionId,
        question: &str,
        options: &[String],
        recipient: Option<SessionId>,
    ) -> Result<(MessageId, Session)> {
        let question = question.trim();
        if question.is_empty() {
            return Err(Error::new(Code::Invalid, "the question is empty"));
        }
        let (opener, task) = self.question_route(caller)?;
        let to = match recipient {
            Some(woken) => self
                .session(woken)?
                .ok_or_else(|| Error::new(Code::NotFound, "the session asked is unknown"))?,
            None => opener,
        };
        let from = self.known(caller)?;
        let body = ask(&from, task.as_deref(), question, options);
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let id = insert_kind(&transaction, caller, to.id, "worker", &body)?;
        transaction.execute(
            "UPDATE workers SET event = ?2 WHERE session = ?1 AND event NOT IN (?3, ?4)",
            params![caller.to_string(), ASKING, REPORTED, ENDED],
        )?;
        transaction.commit()?;
        Ok((id, to))
    }
}

/// What a question says, as the session it is put to reads it.
fn ask(from: &Session, task: Option<&str>, question: &str, options: &[String]) -> String {
    let mut body = format!("{QUESTION}\n");
    if let Some(task) = task {
        body.push_str(&format!("task: {task}\n"));
    }
    body.push_str(&format!(
        "from: {} ({})\nquestion: {question}\n",
        from.name, from.code
    ));
    let options: Vec<&str> = options
        .iter()
        .map(|option| option.trim())
        .filter(|option| !option.is_empty())
        .collect();
    if !options.is_empty() {
        body.push_str("options:\n");
        for option in options {
            body.push_str(&format!("- {option}\n"));
        }
    }
    body.push_str(&format!(
        "Answer with `send` to {code} when this is yours to settle. \
         When it needs the user's own decision, ask the user yourself, naming {name} ({code}) \
         and what it asked with its options, and `send` the user's answer back to {code}.\n",
        name = from.name,
        code = from.code,
    ));
    body
}
