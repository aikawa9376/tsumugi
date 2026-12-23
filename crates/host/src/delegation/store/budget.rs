use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use tsumugi_model::{Agent, ConversationStats, SessionId};

use super::{Error, MessageId, Result, Session, Store, insert_kind, session};
use crate::delegation::budget::{Budget, Statuses};

pub(super) const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS usage_budgets (
    session TEXT PRIMARY KEY REFERENCES sessions(id) ON DELETE CASCADE,
    budget TEXT NOT NULL
);";

pub(super) fn load(connection: &Connection, id: SessionId) -> Result<Option<Budget>> {
    let json: Option<String> = connection
        .query_row(
            "SELECT budget FROM usage_budgets WHERE session = ?1",
            [id.to_string()],
            |row| row.get(0),
        )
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
        .query_row(
            "SELECT json_extract(budget, '$.stopped') FROM usage_budgets WHERE session = ?1",
            [id.to_string()],
            |row| row.get(0),
        )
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
    pub(crate) fn has_budget(&self, id: SessionId) -> Result<bool> {
        Ok(self.connection.query_row(
            "SELECT EXISTS (SELECT 1 FROM usage_budgets WHERE session = ?1)",
            [id.to_string()],
            |row| row.get(0),
        )?)
    }

    pub(crate) fn guarded_sessions(&self) -> Result<Statuses> {
        let mut query = self.connection.prepare(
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
        if supervisor(connection, recipient)? == Some(sender) {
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
        let Some(record) = session(&tx, id)?.filter(|record| !record.ended) else {
            return Ok(None);
        };
        let before = budget.clone();
        let reached = budget
            .observe(conversation, stats, boundary)
            .map(str::to_owned);
        if budget != before {
            save(&tx, id, &budget)?;
        }
        if reached.is_some() {
            tx.execute(
                "UPDATE workers SET event = 'turn_ended' WHERE session = ?1 AND event NOT IN ('reported', 'ended')",
                [id.to_string()],
            )?;
        }
        if let Some(reason) = &reached
            && let Some(opener) = supervisor(&tx, &record)?
        {
            insert_kind(
                &tx,
                id,
                opener,
                "notice",
                &format!(
                    "worker_stopped\nevent: usage_limit\n{reason} Read the session's console, or send it a message to grant another allowance."
                ),
            )?;
        }
        tx.commit()?;
        Ok(reached)
    }
}

fn supervisor(connection: &Connection, record: &Session) -> Result<Option<SessionId>> {
    let id = record.id.to_string();
    let owner: Option<(String,Option<String>)> = connection.query_row(
        "SELECT s.parent, NULL FROM sessions s JOIN workers w ON w.session=s.id WHERE s.id=?1
         UNION ALL SELECT r.session,r.bot FROM task_requesters r JOIN local_issues i ON i.id=r.issue WHERE i.session=?1",
        [id], |row| Ok((row.get(0)?,row.get(1)?)),
    ).optional()?;
    let Some((id, bot)) = owner else {
        return Ok(None);
    };
    let original = super::known(connection, id.parse().map_err(Error::storage)?)?;
    super::requesters::Owners::default().holder(connection, &original, bot.as_deref())
}
