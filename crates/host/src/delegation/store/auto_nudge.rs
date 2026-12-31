use super::{Result, Store, insert_tick};
use crate::rollup;
use crate::watch::auto_nudge::{Action, Counter, Guards};
use rusqlite::params;
use tsumugi_model::{AutoNudge, ScheduleTarget, Session, SessionId, timeline::Timeline};

pub(super) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS auto_nudge (
 session TEXT PRIMARY KEY REFERENCES sessions(id) ON DELETE CASCADE,
 enabled INTEGER NOT NULL DEFAULT 1,
 idle_minutes INTEGER NOT NULL,
 max_nudges INTEGER NOT NULL,
 consecutive_nudges INTEGER NOT NULL DEFAULT 0,
 idle_since_ms INTEGER,
 last_progress_stamp TEXT NOT NULL DEFAULT ''
);
CREATE TRIGGER IF NOT EXISTS end_auto_nudge AFTER UPDATE OF ended ON sessions
 WHEN NEW.ended=1 BEGIN DELETE FROM auto_nudge WHERE session=NEW.id; END;";

impl Store {
    pub(crate) fn has_auto_nudge(&self) -> Result<bool> {
        Ok(self.connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM auto_nudge WHERE enabled=1)",
            [],
            |r| r.get(0),
        )?)
    }

    pub(crate) fn set_auto_nudge(
        &mut self,
        id: SessionId,
        enabled: bool,
        minutes: u32,
        max: u32,
    ) -> Result<()> {
        if enabled {
            self.connection.execute(
                "INSERT INTO auto_nudge(session,idle_minutes,max_nudges)
             SELECT id,?2,?3 FROM sessions WHERE id=?1 AND ended=0
             ON CONFLICT(session) DO UPDATE SET idle_minutes=?2,max_nudges=?3,idle_since_ms=NULL",
                params![id.to_string(), minutes, max],
            )?;
        } else {
            self.connection
                .execute("DELETE FROM auto_nudge WHERE session=?1", [id.to_string()])?;
        }
        Ok(())
    }

    pub(crate) fn auto_nudges(
        &self,
        sessions: &[Session],
        now: u64,
    ) -> Result<Vec<(String, Option<AutoNudge>)>> {
        let tx = self.connection.unchecked_transaction()?;
        let mut query=tx.prepare("SELECT session,idle_minutes,max_nudges,consecutive_nudges,idle_since_ms,last_progress_stamp FROM auto_nudge WHERE enabled=1")?;
        let enabled = query
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, u32>(1)?,
                    r.get::<_, u32>(2)?,
                    Counter {
                        count: r.get(3)?,
                        since: r.get::<_, Option<i64>>(4)?.map(|at| at.max(0) as u64),
                        stamp: r.get(5)?,
                    },
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        drop(query);
        if enabled.is_empty() {
            return Ok(Vec::new());
        }
        let records = self.rollup_records()?;
        let issues = self.local_issue_records()?;
        let live = sessions
            .iter()
            .filter_map(|s| {
                Some((
                    s.delegation?,
                    rollup::Live {
                        state: s.state.clone(),
                        awaiting_reply: crate::replies::awaits(&s.id),
                        listed: s.id.clone(),
                    },
                ))
            })
            .collect();
        let facts = rollup::Facts {
            sessions: &records,
            issues: &issues,
            live: &live,
        };
        let schedules = crate::schedules::listed(self, now)?;
        let mut updates = Vec::new();
        for (key, minutes, max, mut counter) in enabled {
            let Some(s) = sessions
                .iter()
                .find(|s| s.delegation.is_some_and(|id| id.to_string() == key))
            else {
                tx.execute("UPDATE auto_nudge SET idle_since_ms=NULL WHERE session=?1 AND idle_since_ms IS NOT NULL",[key])?;
                continue;
            };
            let (Some(id), Some(code)) = (s.delegation, s.code.as_ref()) else {
                continue;
            };
            let entries = self.timeline_of(code)?;
            let timeline = Timeline::replay(&entries);
            let workers = records.iter().filter(|r| r.parent == Some(id)).count();
            let stamp = format!("{:?}:{}:{}", s.last_input_ms, entries.len(), workers);
            let before = counter.clone();
            let guards=Guards{
                asleep:s.rest.is_some(),
                reply:crate::replies::awaits(&s.id),
                running:self.has_working_workers(id)? || rollup::build(id,&facts,&mut |_|Vec::new()).is_some_and(|r|r.summary.running>0),
                queued:crate::queue::pending(&s.id) || tx.query_row("SELECT EXISTS(SELECT 1 FROM messages WHERE recipient=?1 AND delivered=0)",[&key],|r|r.get::<_,bool>(0))?,
                scheduled:schedules.iter().any(|schedule|{
                    matches!(&schedule.target,ScheduleTarget::Session{code:target} if target==code.as_str())
                    && (schedule.held_ms.is_some() || schedule.next_ms.is_some_and(|due|due<=now.saturating_add(u64::from(minutes)*60000)))
                }),
            };
            let eligible = guards.allows(&s.state, timeline.tasks().iter().map(|t| t.status));
            match counter.observe(stamp, eligible, now, minutes, max) {
                Action::Attention => {
                    tx.execute("DELETE FROM auto_nudge WHERE session=?1", [key])?;
                    updates.push((s.id.clone(), None));
                    continue;
                }
                Action::Tick => {
                    let text = format!(
                        "Auto-nudge {}/{max}: Continue the remaining Timeline work.\nIf finished, update the Timeline. If you need a decision, ask the user.",
                        counter.count
                    );
                    insert_tick(&tx, id, &text, false)?;
                }
                Action::Wait => {}
            }
            if counter != before {
                tx.execute("UPDATE auto_nudge SET consecutive_nudges=?2,idle_since_ms=?3,last_progress_stamp=?4 WHERE session=?1",params![key,counter.count,counter.since.map(|at|at as i64),counter.stamp])?;
            }
            updates.push((
                s.id.clone(),
                Some(AutoNudge {
                    consecutive_nudges: counter.count,
                    max_nudges: max,
                }),
            ));
        }
        tx.commit()?;
        Ok(updates)
    }
}
