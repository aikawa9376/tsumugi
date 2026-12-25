use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use tsumugi_model::{Agent, ConversationStats, SessionId};

use super::requesters::Owners;
use super::{Error, MessageId, Result, Session, Store, insert_kind, session};
use crate::delegation::budget::{Budget, Statuses};

pub(super) const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS usage_budgets (
    session TEXT PRIMARY KEY REFERENCES sessions(id) ON DELETE CASCADE,
    budget TEXT NOT NULL
);";

pub(super) fn load(connection: &Connection, id: SessionId) -> Result<Option<Budget>> {
    let json: Option<String> = connection
        .prepare_cached("SELECT budget FROM usage_budgets WHERE session = ?1")?
        .query_row([id.to_string()], |row| row.get(0))
        .optional()?;
    json.map(|json| serde_json::from_str(&json).map_err(Error::storage))
        .transpose()
}

pub(super) fn save(connection: &Connection, id: SessionId, budget: &Budget) -> Result<()> {
    let json = serde_json::to_string(budget).map_err(Error::storage)?;
    connection.execute(
        "INSERT INTO usage_budgets (session, budget) VALUES (?1, ?2)
         ON CONFLICT(session) DO UPDATE SET budget = excluded.budget",
        params![id.to_string(), json],
    )?;
    Ok(())
}

pub(super) fn stopped(connection: &Connection, id: SessionId) -> Result<Option<String>> {
    connection
        .prepare_cached(
            "SELECT json_extract(budget, '$.stopped') FROM usage_budgets WHERE session = ?1",
        )?
        .query_row([id.to_string()], |row| row.get(0))
        .optional()
        .map(|stop| stop.flatten())
        .map_err(Error::from)
}

/// Claude Code counts human turns in its transcript. Tsumugi's peer
/// notifications and messages carried by hooks are excluded there.
pub(super) fn note_delivery(connection: &Connection, recipient: SessionId) -> Result<()> {
    if let Some(mut budget) = load(connection, recipient)?
        && budget.limits.turns.is_some()
        && session(connection, recipient)?.is_some_and(|s| s.agent == Agent::Claude)
    {
        budget.note_peer_turn();
        save(connection, recipient, &budget)?;
    }
    Ok(())
}

impl Store {
    pub(crate) fn has_waiting_message(&self, id: SessionId) -> Result<bool> {
        let mut query = self.connection.prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM messages
                           WHERE recipient = ?1 AND delivered = 0 AND kind != 'bot_prompt'),
                    (SELECT budget FROM usage_budgets WHERE session = ?1)",
        )?;
        let (waiting, budget): (bool, Option<String>) =
            query.query_row([id.to_string()], |row| Ok((row.get(0)?, row.get(1)?)))?;
        // An unreadable budget is reported even with an empty inbox.
        if !waiting && let Some(json) = budget {
            serde_json::from_str::<Budget>(&json).map_err(Error::storage)?;
        }
        Ok(waiting)
    }

    pub(crate) fn waiting_recipients(&self) -> Result<std::collections::HashSet<SessionId>> {
        let mut query = self.connection.prepare_cached(
            "SELECT s.id FROM sessions s WHERE s.ended = 0 AND EXISTS (
                SELECT 1 FROM messages WHERE recipient = s.id AND delivered = 0 AND kind != 'bot_prompt'
             )",
        )?;
        query
            .query_map([], |row| row.get::<_, String>(0))?
            .map(|row| row?.parse().map_err(Error::storage))
            .collect()
    }

    pub(crate) fn has_budget(&self, id: SessionId) -> Result<bool> {
        Ok(self
            .connection
            .prepare_cached("SELECT EXISTS (SELECT 1 FROM usage_budgets WHERE session = ?1)")?
            .query_row([id.to_string()], |row| row.get(0))?)
    }

    pub(crate) fn guarded_sessions(&self) -> Result<Statuses> {
        let mut query = self.connection.prepare_cached(
            "SELECT b.session, json_extract(b.budget, '$.stopped')
             FROM usage_budgets b JOIN sessions s ON s.id = b.session WHERE s.ended = 0",
        )?;
        query
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
            })?
            .map(|row| {
                let (id, stopped) = row?;
                Ok((id.parse().map_err(Error::storage)?, stopped))
            })
            .collect()
    }

    pub(crate) fn budget_stop(&self, id: SessionId) -> Result<Option<String>> {
        stopped(&self.connection, id)
    }

    /// A stopped session's supervisor or task requester may renew its budget.
    /// Keep this in the same transaction as the message that authorizes it.
    pub(super) fn renew_on_send(
        connection: &Connection,
        sender: SessionId,
        recipient: &Session,
        message: MessageId,
    ) -> Result<()> {
        let Some(mut budget) = load(connection, recipient.id)?.filter(|b| b.stopped.is_some())
        else {
            return Ok(());
        };
        if let Some((original, bot)) = supervisor(connection, recipient.id)?
            && Owners::default().holder(connection, &original, bot.as_deref())? == Some(sender)
        {
            budget.renew();
            budget.continuation = Some(message);
            save(connection, recipient.id, &budget)?;
        }
        Ok(())
    }

    /// Keep the stop and its notice to another session together, so a
    /// watcher and a stop hook observing the same usage only tell it once.
    pub(crate) fn observe_budget(
        &mut self,
        id: SessionId,
        conversation: &str,
        stats: &ConversationStats,
        boundary: bool,
    ) -> Result<Option<String>> {
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let Some(mut budget) = load(&tx, id)? else {
            return Ok(None);
        };
        if session(&tx, id)?.is_none_or(|record| record.ended) {
            return Ok(None);
        };
        let before = budget.clone();
        let reached = budget
            .observe(conversation, stats, boundary)
            .map(str::to_owned);
        if let Some(reason) = &reached {
            tx.execute(
                "UPDATE workers SET event = 'turn_ended' WHERE session = ?1 AND event NOT IN ('reported', 'ended')",
                [id.to_string()],
            )?;
            budget.pending_notice = !notify(&tx, id, reason, &mut Owners::default())?;
        }
        if budget != before {
            save(&tx, id, &budget)?;
        }
        tx.commit()?;
        Ok(reached)
    }
}

const PENDING_NOTICES: &str =
    "SELECT b.session FROM usage_budgets b JOIN sessions s ON s.id=b.session
         WHERE json_extract(b.budget,'$.pending_notice') AND s.ended=0";

pub(super) fn notices_pending(db: &Connection) -> Result<bool> {
    Ok(db.prepare_cached(PENDING_NOTICES)?.exists([])?)
}

/// A limit can be reached between Home Chats. Retry without interrupting
/// the program again or announcing the limit to the window twice.
pub(super) fn retry_notices(db: &Connection, owners: &mut Owners) -> Result<()> {
    let mut query = db.prepare_cached(PENDING_NOTICES)?;
    let pending = query
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for id in pending {
        let id = id.parse().map_err(Error::storage)?;
        if let Some(mut budget) = load(db, id)?
            && let Some(reason) = &budget.stopped
            && notify(db, id, reason, owners)?
        {
            budget.pending_notice = false;
            save(db, id, &budget)?;
        }
    }
    Ok(())
}

fn notify(db: &Connection, id: SessionId, reason: &str, owners: &mut Owners) -> Result<bool> {
    let Some((original, bot)) = supervisor(db, id)? else {
        return Ok(true);
    };
    let Some(opener) = owners.holder(db, &original, bot.as_deref())? else {
        return Ok(!owners.may_pass_on(db, &original, bot.as_deref())?);
    };
    insert_kind(
        db,
        id,
        opener,
        "notice",
        &format!(
            "worker_stopped\nevent: usage_limit\n{reason} Read the session's console, or send it a message to grant another allowance."
        ),
    )?;
    Ok(true)
}

fn supervisor(connection: &Connection, id: SessionId) -> Result<Option<(Session, Option<String>)>> {
    let owner: Option<(String, Option<String>)> = connection.query_row(
        "SELECT s.parent, NULL FROM sessions s JOIN workers w ON w.session=s.id WHERE s.id=?1
         UNION ALL SELECT r.session,r.bot FROM task_requesters r JOIN local_issues i ON i.id=r.issue WHERE i.session=?1",
        [id.to_string()], |row| Ok((row.get(0)?,row.get(1)?)),
    ).optional()?;
    let Some((id, bot)) = owner else {
        return Ok(None);
    };
    let original = super::known(connection, id.parse().map_err(Error::storage)?)?;
    Ok(Some((original, bot)))
}

#[cfg(test)]
impl Store {
    pub(crate) fn poll_reads(&self) -> [i32; 2] {
        [
            format!(
                "SELECT {} FROM sessions WHERE id = ?1",
                super::SESSION_COLUMNS
            ),
            "SELECT r.issue, r.mode FROM trigger_sessions t
                 JOIN trigger_runs r ON r.issue = t.issue WHERE t.session = ?1"
                .to_owned(),
        ]
        .map(|sql| {
            self.connection
                .prepare_cached(&sql)
                .unwrap()
                .get_status(rusqlite::StatementStatus::Run)
        })
    }
}
