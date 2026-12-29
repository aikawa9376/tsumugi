use super::*;
use std::collections::{HashMap, HashSet};
use tsumugi_model::State;

// Delivery and listing use different connections. A restart loses the turn,
// so a consultation must not survive in either the database or terminal tags.
static CONSULTS: LazyLock<Mutex<HashMap<SessionId, Consultation>>> =
    LazyLock::new(Default::default);

struct Consultation {
    sender: SessionId,
    delivered_ms: u64,
    started: bool,
}

pub(crate) fn clear_consult(id: SessionId) {
    CONSULTS.lock().unwrap().remove(&id);
}

pub(crate) fn follow_consults(sessions: &mut [tsumugi_model::Session]) {
    let mut consults = CONSULTS.lock().unwrap();
    if consults.is_empty() {
        for session in sessions {
            session.consulting_for = None;
        }
        return;
    }
    let live: HashSet<_> = sessions
        .iter()
        .filter(|s| s.rest.is_none())
        .filter_map(|s| s.delegation)
        .collect();
    consults.retain(|chat, turn| live.contains(chat) && live.contains(&turn.sender));
    for session in sessions.iter_mut().filter(|s| s.home_chat.is_some()) {
        session.consulting_for = None;
        let Some(id) = session.delegation else {
            continue;
        };
        let Some(turn) = consults.get_mut(&id) else {
            continue;
        };
        if session
            .last_input_ms
            .is_some_and(|at| at >= turn.delivered_ms)
        {
            consults.remove(&id);
            continue;
        }
        match session.state {
            State::Starting | State::Working | State::Background | State::Waiting(_) => {
                turn.started = true;
                session.consulting_for = Some(turn.sender);
            }
            // The first listing after a handoff can still show the previous idle prompt.
            State::Idle | State::Done | State::Awaiting
                if !turn.started && now_ms().saturating_sub(turn.delivered_ms) < 30_000 => {}
            _ => {
                consults.remove(&id);
            }
        }
    }
}

pub(super) fn consultation(db: &Connection, id: MessageId) -> Result<Option<SessionId>> {
    let sender: Option<String> = db
        .query_row(
            "SELECT sender FROM messages JOIN sessions ON sessions.id = messages.recipient
         WHERE messages.id = ?1 AND messages.kind = 'consult' AND sessions.home_chat IS NOT NULL",
            [id.to_string()],
            |row| row.get(0),
        )
        .optional()?;
    sender
        .map(|s| s.parse().map_err(Error::storage))
        .transpose()
}

pub(super) fn begin_consult(recipient: SessionId, sender: SessionId) {
    CONSULTS.lock().unwrap().insert(
        recipient,
        Consultation {
            sender,
            delivered_ms: now_ms(),
            started: false,
        },
    );
}

impl Store {
    pub fn send(&mut self, from: SessionId, to: SessionId, body: &str) -> Result<MessageId> {
        self.send_kind(from, to, "message", body)
    }

    fn send_kind(
        &mut self,
        from: SessionId,
        to: SessionId,
        kind: &str,
        body: &str,
    ) -> Result<MessageId> {
        if from == to {
            return Err(Error::new(Code::Invalid, "a session cannot message itself"));
        }
        let transaction =
            rusqlite::Transaction::new_unchecked(&self.connection, TransactionBehavior::Immediate)?;
        let recipient = session(&transaction, to)?
            .ok_or_else(|| Error::new(Code::NotFound, "no session has that id"))?;
        if recipient.ended {
            return Err(Error::new(
                Code::Refused,
                format!("{} has ended and cannot be sent to", recipient.name),
            ));
        }
        // A consult is itself a turn of the exchange it begins or goes on with.
        let turns = exchanged(&transaction, from, to, super::now_ms())?;
        if turns >= super::EXCHANGE_LIMIT {
            return Err(Error::new(
                Code::Refused,
                format!(
                    "{} and you have exchanged {turns} messages in the last hour, which is as many as a consult may take; \
                     stop here and tell the user what is still open",
                    recipient.name
                ),
            ));
        }
        let id = insert_kind(&transaction, from, to, kind, body)?;
        // Wait carries the largest of the single-message replies.
        let message = Message {
            id,
            sender: Some(from),
            recipient: to,
            body: body.to_owned(),
            sent_ms: 0,
            delivered: false,
        };
        crate::delegation::service::wait_reply(self, &message, self.session(from)?.as_ref())?;
        if kind == "message" {
            Self::renew_on_send(&transaction, from, &recipient, id)?;
        }
        transaction.commit()?;
        Ok(id)
    }

    /// Send a consult: a message that begins an exchange between two sessions,
    /// which is bounded (see [`EXCHANGE_LIMIT`]).
    pub fn consult(&mut self, from: SessionId, to: SessionId, body: &str) -> Result<MessageId> {
        self.send_kind(from, to, "consult", body)
    }

    /// How many messages the two sessions sent each other since
    /// `now_ms - EXCHANGE_WINDOW_MS`, when the first of them was a consult;
    /// none when no consult began their exchange in that time.
    pub fn exchanged(&self, a: SessionId, b: SessionId, now_ms: u64) -> Result<u64> {
        exchanged(&self.connection, a, b, now_ms)
    }

    /// The oldest message waiting for `recipient` while it runs.
    pub fn next_undelivered(&self, recipient: SessionId) -> Result<Option<Message>> {
        waiting_message(&self.connection, recipient, &self.reservations)
    }

    // A bridge can disappear between Next and Delivered. After an uncertain
    // handoff (including a queue timeout), prefer a repeat to losing the message.
    pub(in crate::delegation) fn reserve(&mut self, id: MessageId) {
        self.reservations
            .insert(id, std::time::Instant::now() + Duration::from_secs(30));
    }

    pub(in crate::delegation) fn expire_reservations(&mut self) {
        let now = std::time::Instant::now();
        self.reservations.retain(|_, until| *until > now);
    }

    pub(in crate::delegation) fn finish_delivery(
        &mut self,
        id: MessageId,
        accepted: bool,
    ) -> Result<()> {
        if accepted {
            self.delivered(id)?;
        } else {
            self.reservations.remove(&id);
        }
        Ok(())
    }

    /// Make a message taken but not handed over wait again.
    pub fn requeue(&mut self, id: MessageId) -> Result<()> {
        self.connection.execute(
            "UPDATE messages SET delivered = 0 WHERE id = ?1",
            [id.to_string()],
        )?;
        Ok(())
    }

    pub fn delivered(&mut self, id: MessageId) -> Result<()> {
        self.receipt(id, None)
    }

    pub(in crate::delegation) fn delivered_to(
        &mut self,
        id: MessageId,
        recipient: SessionId,
    ) -> Result<()> {
        self.receipt(id, Some(recipient))
    }

    fn receipt(&mut self, id: MessageId, expected: Option<SessionId>) -> Result<()> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let recipient: Option<String> = transaction
            .query_row(
                "UPDATE messages SET delivered = 1 WHERE id = ?1 AND delivered = 0
             AND (?2 IS NULL OR recipient = ?2) RETURNING recipient",
                params![id.to_string(), expected.map(|id| id.to_string())],
                |row| row.get(0),
            )
            .optional()?;
        let mut consult = None;
        if let Some(recipient) = recipient {
            let recipient = recipient.parse().map_err(Error::storage)?;
            budget::note_delivery(&transaction, recipient)?;
            consult = consultation(&transaction, id)?.map(|sender| (recipient, sender));
        } else if let Some(expected) = expected
            && !transaction.query_row(
                "SELECT EXISTS(SELECT 1 FROM messages WHERE id = ?1 AND recipient = ?2)",
                params![id.to_string(), expected.to_string()],
                |row| row.get::<_, bool>(0),
            )?
        {
            return Err(Error::new(
                Code::Refused,
                "the message is not this session's",
            ));
        }
        transaction.commit()?;
        if let Some((recipient, sender)) = consult {
            begin_consult(recipient, sender);
        }
        self.reservations.remove(&id);
        Ok(())
    }

    /// What `id` sent and received, the newest first.
    pub fn messages_of(&self, id: SessionId) -> Result<Vec<Message>> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT {MESSAGE_COLUMNS} FROM messages WHERE sender = ?1 OR recipient = ?1 ORDER BY seq DESC"
        ))?;
        let rows = statement.query_map([id.to_string()], read_message)?;
        rows.map(|row| row.map_err(Error::from).and_then(|row| row))
            .collect()
    }

    /// Adds `entry` to the journal of the session with `code`.
    pub fn record_timeline(&mut self, code: &SessionCode, entry: &Entry) -> Result<()> {
        self.connection.execute(
            "INSERT INTO timeline (code, at_ms, ops, step_order) VALUES (?1, ?2, ?3, ?4)",
            params![
                code.as_str(),
                entry.at_ms as i64,
                serde_json::to_string(&entry.ops).map_err(Error::storage)?,
                entry
                    .order
                    .as_ref()
                    .map(serde_json::to_string)
                    .transpose()
                    .map_err(Error::storage)?,
            ],
        )?;
        Ok(())
    }

    /// The journal of the session with `code`, the oldest call first.
    pub fn timeline_of(&self, code: &SessionCode) -> Result<Vec<Entry>> {
        let mut statement = self
            .connection
            .prepare("SELECT at_ms, ops, step_order FROM timeline WHERE code = ?1 ORDER BY seq")?;
        let rows = statement.query_map([code.as_str()], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
            ))
        })?;
        rows.map(|row| {
            let (at_ms, ops, order) = row?;
            Ok(Entry {
                at_ms: at_ms as u64,
                ops: serde_json::from_str(&ops).map_err(Error::storage)?,
                order: order
                    .as_deref()
                    .map(serde_json::from_str)
                    .transpose()
                    .map_err(Error::storage)?,
            })
        })
        .collect()
    }
}

/// How many messages two sessions may send each other, in either direction,
/// within [`EXCHANGE_WINDOW_MS`] of an exchange that a consult began.
pub(crate) const EXCHANGE_LIMIT: u64 = 12;
/// How long an exchange between two sessions is counted.
pub(crate) const EXCHANGE_WINDOW_MS: u64 = 60 * 60 * 1000;

/// The messages `a` and `b` sent each other within the window ending at
/// `now_ms`, counted only when a consult is among them.
fn exchanged(connection: &Connection, a: SessionId, b: SessionId, now_ms: u64) -> Result<u64> {
    let since = now_ms.saturating_sub(super::EXCHANGE_WINDOW_MS) as i64;
    let (turns, consults): (i64, i64) = connection.query_row(
        "SELECT COUNT(*), COALESCE(SUM(kind = 'consult'), 0) FROM messages
         WHERE sent_ms >= ?3 AND ((sender = ?1 AND recipient = ?2) OR (sender = ?2 AND recipient = ?1))",
        params![a.to_string(), b.to_string(), since],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    Ok(if consults > 0 {
        turns.unsigned_abs()
    } else {
        0
    })
}

pub(super) const MESSAGE_COLUMNS: &str = "id, sender, recipient, body, sent_ms, delivered";

pub(super) fn read_message(row: &rusqlite::Row<'_>) -> rusqlite::Result<Result<Message>> {
    let id: String = row.get("id")?;
    let sender: Option<String> = row.get("sender")?;
    let recipient: String = row.get("recipient")?;
    let sent_ms: i64 = row.get("sent_ms")?;
    let body = row.get("body")?;
    let delivered = row.get("delivered")?;
    Ok((|| {
        Ok(Message {
            id: id.parse().map_err(Error::storage)?,
            sender: sender
                .map(|sender| sender.parse().map_err(Error::storage))
                .transpose()?,
            recipient: recipient.parse().map_err(Error::storage)?,
            body,
            sent_ms: sent_ms as u64,
            delivered,
        })
    })())
}

/// A continuation authorized by the supervisor is handed over before the
/// messages that were already held when the budget stopped.
pub(super) fn waiting_message(
    connection: &Connection,
    recipient: SessionId,
    reservations: &std::collections::HashMap<MessageId, std::time::Instant>,
) -> Result<Option<Message>> {
    if session(connection, recipient)?.is_none_or(|session| session.ended) {
        return Ok(None);
    }
    let budget = budget::load(connection, recipient)?;
    if budget
        .as_ref()
        .is_some_and(|budget| !budget.permits_delivery())
    {
        return Ok(None);
    }
    let first = budget
        .and_then(|budget| budget.continuation)
        .map(|id| id.to_string());
    // A second consult waits for its own turn. Replies must still get through
    // while the current consultant waits on another session.
    let consulting = CONSULTS.lock().unwrap().contains_key(&recipient);
    let next = connection
        .query_row(
            &format!(
                "SELECT {MESSAGE_COLUMNS} FROM messages WHERE recipient = ?1 AND delivered = 0
                 AND kind != 'bot_prompt' AND (NOT ?3 OR kind != 'consult')
                 ORDER BY (id IS ?2) DESC, seq LIMIT 1"
            ),
            params![recipient.to_string(), first, consulting],
            read_message,
        )
        .optional()?
        .transpose()?;
    Ok(next.filter(|message| !reservations.contains_key(&message.id)))
}

/// A tick of a schedule, sent by no session.
pub(super) fn insert_tick(
    connection: &Connection,
    recipient: SessionId,
    body: &str,
    terminal_prompt: bool,
) -> Result<MessageId> {
    let id = MessageId::new();
    let kind = if terminal_prompt {
        "bot_prompt"
    } else {
        "tick"
    };
    connection.execute(
        "INSERT INTO messages (id, sender, recipient, kind, body, sent_ms) VALUES (?1, NULL, ?2, ?3, ?4, ?5)",
        params![id.to_string(), recipient.to_string(), kind, body, super::now_ms() as i64],
    )?;
    Ok(id)
}

/// A notice of the work host's own, sent by no session.
pub(super) fn insert_notice(
    connection: &Connection,
    recipient: SessionId,
    body: &str,
) -> Result<MessageId> {
    let id = MessageId::new();
    connection.execute(
        "INSERT INTO messages (id, sender, recipient, kind, body, sent_ms) VALUES (?1, NULL, ?2, 'notice', ?3, ?4)",
        params![id.to_string(), recipient.to_string(), body, super::now_ms() as i64],
    )?;
    Ok(id)
}

pub(super) fn insert_kind(
    connection: &Connection,
    sender: SessionId,
    recipient: SessionId,
    kind: &str,
    body: &str,
) -> Result<MessageId> {
    if body.trim().is_empty() {
        return Err(Error::new(Code::Invalid, "a message needs a body"));
    }
    let id = MessageId::new();
    connection.execute(
        "INSERT INTO messages (id, sender, recipient, kind, body, sent_ms) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            id.to_string(),
            sender.to_string(),
            recipient.to_string(),
            kind,
            body,
            super::now_ms() as i64,
        ],
    )?;
    Ok(id)
}
