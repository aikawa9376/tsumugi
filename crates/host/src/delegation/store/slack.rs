//! Durable inbox and sender policy for the host's Slack connections.
use crate::bots::slack::{Action, MessageData, Pending, State};
use crate::delegation::{Code, Error, Result};
use rusqlite::{Connection, OptionalExtension, params};
use tsumugi_model::time::now_ms;

pub(crate) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS slack_apps(
 bot TEXT PRIMARY KEY REFERENCES bots(id) ON DELETE CASCADE,
 team TEXT NOT NULL,app TEXT NOT NULL UNIQUE,workspace TEXT NOT NULL,
 enabled INTEGER NOT NULL DEFAULT 0,automatic INTEGER NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS slack_members(
 bot TEXT REFERENCES slack_apps(bot) ON DELETE CASCADE,member TEXT,
 display_name TEXT,channel TEXT,received INTEGER,allowed INTEGER NOT NULL DEFAULT 0,
 PRIMARY KEY(bot,member));
CREATE TABLE IF NOT EXISTS slack_events(
 bot TEXT REFERENCES slack_apps(bot) ON DELETE CASCADE,id TEXT,status TEXT NOT NULL,
 member TEXT,channel TEXT,thread TEXT,body TEXT,automatic INTEGER DEFAULT 0,
 session TEXT,reference TEXT,deadline INTEGER DEFAULT 0,created INTEGER DEFAULT 0,
 PRIMARY KEY(bot,id));
CREATE INDEX IF NOT EXISTS slack_retention ON slack_events(bot,created);
CREATE INDEX IF NOT EXISTS slack_queue ON slack_events(bot,status);";

impl super::Store {
    pub(crate) fn slack(&mut self) -> &mut Connection {
        &mut self.connection
    }
}

pub(crate) fn register(db: &Connection, b: &str, team: &str, app: &str, name: &str) -> Result<()> {
    let other=db.query_row(
 "SELECT name FROM bots JOIN slack_apps ON bots.id=slack_apps.bot WHERE app=? AND bot<>?",
 [app,b],|r|r.get::<_,String>(0)).optional()?;
    if let Some(other) = other {
        return Err(Error::new(
            Code::Refused,
            format!("Slack app already belongs to {other}"),
        ));
    }
    db.execute(
        "DELETE FROM slack_apps WHERE bot=? AND (app<>? OR team<>?)",
        [b, app, team],
    )?;
    db.execute(
        "INSERT INTO slack_apps(bot,team,app,workspace) VALUES(?,?,?,?)
        ON CONFLICT(bot) DO UPDATE SET workspace=excluded.workspace",
        [b, team, app, name],
    )?;
    Ok(())
}

pub(crate) fn unnamed(db: &Connection, b: &str) -> Result<Option<String>> {
    Ok(db
        .query_row(
            "SELECT member FROM slack_members WHERE bot=? AND display_name IS NULL LIMIT 1",
            [b],
            |r| r.get(0),
        )
        .optional()?)
}

// An empty name records a failed lookup so every DM does not retry it.
pub(crate) fn save_name(db: &Connection, b: &str, member: &str, name: &str) -> Result<()> {
    db.execute(
        "UPDATE slack_members SET display_name=? WHERE bot=? AND member=?",
        [name, b, member],
    )?;
    Ok(())
}

pub(crate) fn state(db: &Connection, b: &str) -> Result<State> {
    let mut s = State::default();
    let Some((workspace, enabled, automatic)) = db
        .query_row(
            "SELECT workspace,enabled,automatic FROM slack_apps WHERE bot=?",
            [b],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?
    else {
        return Ok(s);
    };
    s.workspace = Some(workspace);
    s.enabled = enabled;
    s.automatic_replies = automatic;
    let mut stmt = db.prepare(
        "SELECT member,allowed,channel,received,display_name FROM slack_members WHERE bot=? ORDER BY member",
    )?;
    let mut rows = stmt.query([b])?;
    while let Some(r) = rows.next()? {
        let member: String = r.get(0)?;
        if let Some(name) = r.get::<_, Option<String>>(4)?.filter(|n| !n.is_empty()) {
            s.names.insert(member.clone(), name);
        }
        if r.get(1)? {
            s.allowed.push(member)
        } else {
            s.pending.push(Pending {
                member,
                channel: r.get(2)?,
                received_ms: r.get(3)?,
            })
        }
    }
    Ok(s)
}

pub(crate) fn change(db: &Connection, b: &str, a: &Action) -> Result<()> {
    if !matches!(a, Action::Remove)
        && !db.query_row(
            "SELECT EXISTS(SELECT 1 FROM slack_apps WHERE bot=?)",
            [b],
            |r| r.get::<_, bool>(0),
        )?
    {
        return Err(Error::new(Code::Refused, "Register Slack tokens first"));
    }
    match a {
        Action::Enabled(on) => {
            db.execute(
                "UPDATE slack_apps SET enabled=? WHERE bot=?",
                params![on, b],
            )?;
            if !on {
                cancel(db, b, None)?;
            }
        }
        Action::AutoReply(on) => {
            db.execute(
                "UPDATE slack_apps SET automatic=? WHERE bot=?",
                params![on, b],
            )?;
            if !on {
                db.execute("UPDATE slack_events SET automatic=0 WHERE bot=?", [b])?;
            }
        }
        Action::Allow(u) => {
            db.execute(
                "INSERT INTO slack_members(bot,member,allowed) VALUES(?,?,1)
             ON CONFLICT(bot,member) DO UPDATE SET allowed=1,channel=NULL,received=NULL",
                [b, u],
            )?;
        }
        Action::Ignore(u) => {
            db.execute(
                "DELETE FROM slack_members WHERE bot=? AND member=? AND allowed=0",
                [b, u],
            )?;
        }
        Action::Revoke(u) => {
            db.execute("DELETE FROM slack_members WHERE bot=? AND member=?", [b, u])?;
            cancel(db, b, Some(u))?;
        }
        Action::Remove => {
            db.execute("DELETE FROM slack_apps WHERE bot=?", [b])?;
        }
        _ => {}
    }
    Ok(())
}

fn cancel(db: &Connection, b: &str, u: Option<&str>) -> Result<()> {
    db.execute("UPDATE slack_events SET status='cancelled',body=NULL,automatic=0
        WHERE bot=?1 AND (?2 IS NULL OR member=?2) AND status IN ('queued','sent','dispatching','replying')",params![b,u])?;
    Ok(())
}

pub(crate) fn receive(db: &mut Connection, b: &str, m: &MessageData<'_>) -> Result<()> {
    let tx = db.transaction()?;
    let now = now_ms() as i64;
    tx.execute(
        "DELETE FROM slack_events WHERE bot=? AND created<?
         AND status NOT IN ('queued','dispatching','replying')",
        params![b, now.saturating_sub(30 * 86400000)],
    )?;
    // A retry after approval must never resurrect a pre-approval DM.
    let fresh = tx.execute(
        "INSERT OR IGNORE INTO slack_events(bot,id,status,created)
         SELECT bot,?,'ignored',? FROM slack_apps WHERE bot=? AND enabled",
        params![m.id, now, b],
    )?;
    if fresh == 0 {
        return Ok(());
    }
    let allowed: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM slack_members WHERE bot=? AND member=? AND allowed)",
        [b, m.user],
        |r| r.get(0),
    )?;
    if allowed {
        tx.execute(
            "UPDATE slack_events SET status='queued',member=?1,channel=?2,thread=?3,body=?4,
             automatic=(SELECT automatic FROM slack_apps WHERE bot=?5) WHERE bot=?5 AND id=?6",
            params![m.user, m.channel, m.thread, m.text, b, m.id],
        )?;
    } else {
        tx.execute(
            "INSERT INTO slack_members(bot,member,channel,received) VALUES(?,?,?,?)
             ON CONFLICT(bot,member) DO UPDATE SET channel=excluded.channel,received=excluded.received",
            params![b,m.user,m.channel,now],
        )?;
        tx.execute(
            "DELETE FROM slack_members WHERE rowid IN (
                SELECT rowid FROM slack_members WHERE bot=? AND NOT allowed
                ORDER BY received DESC,rowid DESC LIMIT -1 OFFSET 100)",
            [b],
        )?;
    }
    tx.commit()?;
    Ok(())
}

/// A DM that still has its body was claimed but not yet being typed.
pub(crate) fn recover(db: &Connection, b: &str) -> Result<()> {
    db.execute(
        "UPDATE slack_events SET status='queued'
         WHERE bot=? AND status='dispatching' AND body IS NOT NULL",
        [b],
    )?;
    db.execute("UPDATE slack_events SET status='uncertain',body=NULL WHERE bot=? AND status IN ('dispatching','replying')",[b])?;
    Ok(())
}

pub(crate) struct Job {
    pub id: String,
    pub user: String,
    pub channel: String,
    pub thread: String,
    pub body: Option<String>,
    pub session: Option<String>,
    pub reference: Option<String>,
    pub created: i64,
}

pub(crate) fn jobs(db: &Connection, b: &str) -> Result<Vec<Job>> {
    let mut statement = db.prepare(
        "SELECT id,member,channel,thread,body,session,reference,created FROM slack_events
         WHERE bot=? AND (status='queued' OR (status='sent' AND automatic AND deadline>?))
         ORDER BY rowid",
    )?;
    Ok(statement
        .query_map(params![b, now_ms() as i64], |r| {
            Ok(Job {
                id: r.get(0)?,
                user: r.get(1)?,
                channel: r.get(2)?,
                thread: r.get(3)?,
                body: r.get(4)?,
                session: r.get(5)?,
                reference: r.get(6)?,
                created: r.get(7)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn claim(db: &Connection, b: &str, id: &str, reply: bool) -> Result<Option<bool>> {
    let (from, to) = if reply {
        ("sent", "replying")
    } else {
        ("queued", "dispatching")
    };
    Ok(db
        .query_row(
            "UPDATE slack_events SET status=?1 WHERE bot=?2 AND id=?3 AND status=?4
 AND EXISTS(SELECT 1 FROM slack_members m JOIN slack_apps a USING(bot)
 WHERE m.bot=?2 AND m.member=slack_events.member AND m.allowed AND a.enabled
 AND (NOT ?5 OR (a.automatic AND slack_events.automatic AND deadline>?6)))
 RETURNING automatic",
            params![to, b, id, from, reply, now_ms() as i64],
            |r| r.get(0),
        )
        .optional()?)
}

/// Lets go of the body as the DM is about to be typed, after which a work host
/// that stops cannot know whether it was. False once it was withdrawn.
pub(crate) fn typing(db: &Connection, b: &str, id: &str) -> Result<bool> {
    Ok(db.execute(
        "UPDATE slack_events SET body=NULL WHERE bot=? AND id=? AND status='dispatching'",
        [b, id],
    )? == 1)
}

/// Puts back a DM known not to have reached the Home Chat.
pub(crate) fn requeue(db: &Connection, b: &str, id: &str, body: &str) -> Result<()> {
    db.execute(
        "UPDATE slack_events SET status='queued',body=?3
         WHERE bot=?1 AND id=?2 AND status='dispatching'",
        [b, id, body],
    )?;
    Ok(())
}

pub(crate) fn finish(
    db: &Connection,
    b: &str,
    id: &str,
    result: Option<(String, String)>,
) -> Result<bool> {
    let (session, reference) = result.unzip();
    Ok(db.execute(
        "UPDATE slack_events SET status=CASE WHEN ?1 IS NULL THEN 'uncertain' ELSE 'sent' END,
 body=NULL,session=?1,reference=?2,deadline=?3 WHERE bot=?4 AND id=?5 AND status='dispatching'
 AND EXISTS(SELECT 1 FROM slack_members m JOIN slack_apps a USING(bot)
 WHERE m.bot=?4 AND m.member=slack_events.member AND m.allowed AND a.enabled)",
        params![session, reference, now_ms() as i64 + 600000, b, id],
    )? == 1)
}

pub(crate) fn still_replying(db: &Connection, b: &str, id: &str) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM slack_events WHERE bot=? AND id=? AND status='replying' AND automatic)",
        [b, id],
        |row| row.get(0),
    )?)
}

pub(crate) fn settle(db: &Connection, b: &str, id: &str) -> Result<()> {
    db.execute(
        "UPDATE slack_events SET automatic=0 WHERE bot=? AND id=? AND status='sent'",
        [b, id],
    )?;
    Ok(())
}

pub(crate) fn posted(db: &Connection, b: &str, id: &str, ok: bool) -> Result<()> {
    db.execute(
        "UPDATE slack_events SET status=? WHERE bot=? AND id=? AND status='replying'",
        [if ok { "replied" } else { "uncertain" }, b, id],
    )?;
    Ok(())
}
