//! Account readings and shares of the change between consecutive readings.
use super::{Result, SessionId, Store};
use rusqlite::params;
use serde::Serialize;
use tsumugi_model::{
    ConversationStats,
    time::now_ms,
    usage::{Limit, Window},
};
use tsumugi_protocol::Account;

pub(super) const SCHEMA:&str="
CREATE TABLE IF NOT EXISTS usage_readings(
 agent TEXT, home TEXT, taken_ms INTEGER, session_pct REAL, session_resets_ms INTEGER,
 week_pct REAL, week_resets_ms INTEGER, PRIMARY KEY(agent,home));
CREATE TABLE IF NOT EXISTS session_usage(
 session TEXT PRIMARY KEY, profile TEXT, account_agent TEXT, account_home TEXT,
 model TEXT, effort TEXT, issue TEXT, tier TEXT, started_ms INTEGER, ended_ms INTEGER,
 base_input INTEGER, base_cached INTEGER, base_writes INTEGER, base_output INTEGER,
 base_tools INTEGER, base_turns INTEGER,
 last_failure TEXT, last_growth_ms INTEGER, sampled INTEGER DEFAULT 0,
 outcome TEXT DEFAULT 'running', input_tokens INTEGER DEFAULT 0, cached_tokens INTEGER,
 cache_write_tokens INTEGER, output_tokens INTEGER DEFAULT 0, tool_calls INTEGER, user_turns INTEGER,
 start_session_pct REAL,start_session_resets_ms INTEGER,start_week_pct REAL,start_week_resets_ms INTEGER,
 end_session_pct REAL,end_session_resets_ms INTEGER,end_week_pct REAL,end_week_resets_ms INTEGER,
 estimated_session_pct REAL,estimated_week_pct REAL, checkpoint INTEGER DEFAULT 0);
CREATE INDEX IF NOT EXISTS usage_account ON session_usage(account_agent,account_home,ended_ms);
CREATE TRIGGER IF NOT EXISTS finish_usage AFTER UPDATE OF ended ON sessions WHEN NEW.ended != OLD.ended
BEGIN
 UPDATE session_usage SET ended_ms=CASE WHEN NEW.ended THEN CAST(unixepoch('subsec')*1000 AS INTEGER) END,
 outcome=CASE WHEN NOT NEW.ended THEN 'running' WHEN last_failure IS NOT NULL THEN last_failure
              WHEN NEW.interrupted THEN 'aborted' ELSE 'done' END, last_failure=NULL
 WHERE session=NEW.id AND (outcome='running' OR NOT NEW.ended);
END;";

pub(crate) fn effective_left(measured: f64, reserved: f64) -> f64 {
    (measured - reserved).max(0.)
}

fn home(a: &Account) -> String {
    a.home
        .clone()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

pub(super) fn begin(
    tx: &rusqlite::Transaction<'_>,
    id: SessionId,
    issue: Option<&str>,
    inherits_transcript: bool,
) -> Result<()> {
    // A fresh conversation starts at zero. A resume or fork starts at the
    // first observed counters, even if a later reader replaces this one.
    let baseline = (!inherits_transcript).then_some(0);
    tx.execute("INSERT INTO session_usage(session,profile,account_agent,account_home,model,effort,issue,started_ms,
 base_input,base_cached,base_writes,base_output,base_tools,base_turns,
 start_session_pct,start_session_resets_ms,start_week_pct,start_week_resets_ms,
 end_session_pct,end_session_resets_ms,end_week_pct,end_week_resets_ms)
 SELECT s.id,s.profile,s.agent,coalesce(s.home,''),s.model,s.effort,?2,s.started_ms,?4,?4,?4,?4,?4,?4,
 r.session_pct,r.session_resets_ms,r.week_pct,r.week_resets_ms,
 r.session_pct,r.session_resets_ms,r.week_pct,r.week_resets_ms
 FROM sessions s LEFT JOIN usage_readings r ON r.agent=s.agent AND r.home=coalesce(s.home,'') AND r.taken_ms>=?3
 WHERE s.id=?1",params![id.to_string(),issue,cutoff() as i64,baseline])?;
    Ok(())
}

fn cutoff() -> u64 {
    now_ms().saturating_sub(crate::usage_guard::CURRENT.as_millis() as u64)
}

impl Store {
    pub(crate) fn save_usage(
        &mut self,
        id: SessionId,
        s: &ConversationStats,
        effort: Option<&str>,
    ) -> Result<()> {
        let t = s.tokens.unwrap_or_default();
        self.connection.execute(
            "UPDATE session_usage SET model=coalesce(?2,model),effort=?3,
                base_input=coalesce(base_input,CASE WHEN ?11 THEN ?4 END),
                base_output=coalesce(base_output,CASE WHEN ?11 THEN ?7 END),
                base_cached=coalesce(base_cached,?5),base_writes=coalesce(base_writes,?6),
                base_tools=coalesce(base_tools,?8),base_turns=coalesce(base_turns,?9),
                last_growth_ms=CASE WHEN input_tokens+output_tokens<?4+?7-base_input-base_output
                                    THEN ?10 ELSE last_growth_ms END,
                input_tokens=max(0,coalesce(?4-base_input,0)),
                cached_tokens=max(0,?5-coalesce(base_cached,?5)),
                cache_write_tokens=max(0,?6-coalesce(base_writes,?6)),
                output_tokens=max(0,coalesce(?7-base_output,0)),
                tool_calls=max(0,coalesce(?8-base_tools,0)),
                user_turns=max(0,coalesce(?9-base_turns,0))
             WHERE session=?1 AND (base_input IS NULL OR
                input_tokens+output_tokens<=?4+?7-base_input-base_output)",
            params![
                id.to_string(),
                s.model,
                effort,
                t.input as i64,
                t.cached.map(|n| n as i64),
                t.cache_write.map(|n| n as i64),
                t.output as i64,
                s.tool_calls as i64,
                s.user_turns as i64,
                now_ms() as i64,
                s.tokens.is_some()
            ],
        )?;
        Ok(())
    }

    pub(crate) fn record_tier(&mut self, id: SessionId, tier: crate::settings::Tier) -> Result<()> {
        self.connection.execute(
            "UPDATE session_usage SET tier=?2 WHERE session=?1",
            params![id.to_string(), tier.name()],
        )?;
        Ok(())
    }

    pub(crate) fn failed_usage(&mut self, id: SessionId, limited: bool) -> Result<()> {
        let outcome = if limited { "rate_limited" } else { "failed" };
        self.connection.execute(
            "UPDATE session_usage SET last_failure=?2
             WHERE session=?1 AND outcome='running'",
            params![id.to_string(), outcome],
        )?;
        Ok(())
    }

    // A late transcript flush still belongs to the failed turn. Only a
    // new prompt supersedes the failure before the terminal closes.
    pub(crate) fn usage_turn(&mut self, id: SessionId) -> Result<()> {
        self.connection.execute(
            "UPDATE session_usage SET last_failure=NULL
             WHERE session=? AND ended_ms IS NULL AND last_failure IS NOT NULL",
            [id.to_string()],
        )?;
        Ok(())
    }

    pub(crate) fn read_usage(&mut self, a: &Account, limits: &[Limit]) -> Result<()> {
        let value = |w| {
            limits
                .iter()
                .find(|l| l.window == w)
                .map_or((None, None), |l| {
                    (Some(l.percent), l.resets_ms.map(|t| t as i64))
                })
        };
        let (p, r) = value(Window::Session);
        let (w, v) = value(Window::Week);
        let tx = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let key = params![a.agent.key(), home(a)];
        let (count, total): (i64, i64) = tx.query_row(
            "SELECT count(*),coalesce(sum(input_tokens+output_tokens-checkpoint),0)
 FROM session_usage WHERE account_agent=?1 AND account_home=?2 AND ended_ms IS NULL",
            key,
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        tx.execute(
            "INSERT OR REPLACE INTO usage_readings VALUES(?,?,?,?,?,?,?)",
            params![a.agent.key(), home(a), now_ms() as i64, p, r, w, v],
        )?;
        if count > 0 {
            // Never bridge a reset or guess the split of a change with no token evidence.
            tx.execute("UPDATE session_usage SET
 estimated_session_pct=CASE WHEN start_session_resets_ms=?4 AND end_session_resets_ms=?4 AND ?3>=end_session_pct
 AND (estimated_session_pct IS NOT NULL OR end_session_pct=start_session_pct)
 THEN coalesce(estimated_session_pct,0)+(?3-end_session_pct)*CASE WHEN ?7=1 OR ?3=end_session_pct THEN 1 ELSE (input_tokens+output_tokens-checkpoint)*1.0/?8 END END,
 estimated_week_pct=CASE WHEN start_week_resets_ms=?6 AND end_week_resets_ms=?6 AND ?5>=end_week_pct
 AND (estimated_week_pct IS NOT NULL OR end_week_pct=start_week_pct)
 THEN coalesce(estimated_week_pct,0)+(?5-end_week_pct)*CASE WHEN ?7=1 OR ?5=end_week_pct THEN 1 ELSE (input_tokens+output_tokens-checkpoint)*1.0/?8 END END,
 end_session_pct=?3,end_session_resets_ms=?4,end_week_pct=?5,end_week_resets_ms=?6,sampled=1,checkpoint=input_tokens+output_tokens
 WHERE account_agent=?1 AND account_home=?2 AND ended_ms IS NULL",params![a.agent.key(),home(a),p,r,w,v,count,total])?;
        }
        tx.commit()?;
        Ok(())
    }
}

#[derive(Default, Serialize)]
pub(crate) struct Report {
    pub taken_ms: Option<i64>,
    pub session_left: Option<f64>,
    pub session_resets_ms: Option<i64>,
    pub week_left: Option<f64>,
    pub week_resets_ms: Option<i64>,
    pub running: usize,
    pub reserving: usize,
    pub reserved: f64,
    pub effective_left: Option<f64>,
    pub groups: Vec<Group>,
}

#[derive(Serialize)]
pub(crate) struct Group {
    pub profile: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub samples: usize,
    completion_rate: f64,
    rate_limited: usize,
    input_tokens: Option<f64>,
    output_tokens: Option<f64>,
    duration_ms: Option<f64>,
    pub avg_session_pct: Option<f64>,
    avg_week_pct: Option<f64>,
    pub estimated_runs_left: Option<i64>,
}

struct Run {
    limited: bool,
    input: f64,
    output: f64,
    duration: f64,
    pct: Option<f64>,
    week: Option<f64>,
}
fn median(values: impl Iterator<Item = f64>) -> Option<f64> {
    let mut values: Vec<_> = values.collect();
    values.sort_by(f64::total_cmp);
    let n = values.len();
    (n > 0).then(|| (values[(n - 1) / 2] + values[n / 2]) / 2.)
}
fn estimate(values: impl Iterator<Item = f64>) -> Option<f64> {
    let values: Vec<_> = values.collect();
    if values.len() < 3 {
        return None;
    }
    median(values.into_iter())
}

pub(crate) fn since(days: u32) -> u64 {
    now_ms().saturating_sub(u64::from(days) * 86_400_000)
}

impl Store {
    pub(crate) fn usage_report(&self, a: &Account, since: u64, keep: u8) -> Result<Report> {
        use rusqlite::OptionalExtension;
        let mut report = self
            .connection
            .query_row(
                "SELECT taken_ms,session_pct,session_resets_ms,week_pct,week_resets_ms
             FROM usage_readings WHERE agent=?1 AND home=?2 AND taken_ms>=?3",
                params![a.agent.key(), home(a), cutoff() as i64],
                |r| {
                    let left = |i: usize| -> rusqlite::Result<Option<f64>> {
                        let resets: Option<i64> = r.get(i + 1)?;
                        Ok(r.get::<_, Option<f64>>(i)?
                            .filter(|_| resets.is_none_or(|t| t > now_ms() as i64))
                            .map(|p| (100. - p).clamp(0., 100.)))
                    };
                    Ok(Report {
                        taken_ms: r.get(0)?,
                        session_left: left(1)?,
                        session_resets_ms: r.get(2)?,
                        week_left: left(3)?,
                        week_resets_ms: r.get(4)?,
                        ..Default::default()
                    })
                },
            )
            .optional()?
            .unwrap_or_default();
        let mut stmt = self.connection.prepare(
            "SELECT profile,model,effort,outcome,input_tokens,output_tokens,
                    ended_ms-started_ms,estimated_session_pct,estimated_week_pct,
                    sampled=0 AND start_session_resets_ms=?5 AND start_session_pct IS NOT NULL
             FROM session_usage WHERE account_agent=?1 AND account_home=?2
             AND ((ended_ms IS NULL AND coalesce(last_growth_ms,started_ms)>=?4)
                  OR (ended_ms>=?3 AND outcome IN ('done','rate_limited')))",
        )?;
        let recent = now_ms().saturating_sub(10 * 60_000);
        let mut rows = stmt.query(params![
            a.agent.key(),
            home(a),
            since as i64,
            recent as i64,
            report.session_resets_ms
        ])?;
        let mut groups = std::collections::BTreeMap::new();
        let mut active = Vec::new();
        while let Some(row) = rows.next()? {
            let key = (
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, Option<String>>(2)?,
            );
            let outcome: String = row.get(3)?;
            // The readings are of the Session and Week limits, so the shares of
            // a model that draws on others say nothing of what it costs.
            let counted = tsumugi_agents::adapter(a.agent)
                .usage_windows(key.1.as_deref().unwrap_or_default())
                == (Window::Session, Window::Week);
            let pct: Option<f64> = row.get::<_, Option<f64>>(7)?.filter(|_| counted);
            if outcome == "running" {
                report.running += 1;
                // Only a fresh start in this same window has a known zero
                // before its first interval. A gap or reset is unknown.
                let fresh = counted && row.get::<_, Option<bool>>(9)?.unwrap_or(false);
                if let Some(spent) = pct.or_else(|| fresh.then_some(0.)) {
                    active.push((key, spent));
                }
                continue;
            }
            groups.entry(key).or_insert_with(Vec::new).push(Run {
                limited: outcome == "rate_limited",
                input: row.get(4)?,
                output: row.get(5)?,
                duration: row.get(6)?,
                pct,
                week: row.get::<_, Option<f64>>(8)?.filter(|_| counted),
            });
        }
        for (key, runs) in groups {
            let samples = runs.len();
            let rate_limited = runs.iter().filter(|r| r.limited).count();
            let avg_session_pct = estimate(runs.iter().filter_map(|r| r.pct));
            if let Some(cost) = avg_session_pct
                && key.1.is_some()
            {
                for (_, spent) in active
                    .iter()
                    .filter(|(k, spent)| k == &key && *spent < cost)
                {
                    report.reserved += cost - spent;
                    report.reserving += 1;
                }
            }
            let (profile, model, effort) = key;
            report.groups.push(Group {
                profile,
                model,
                effort,
                samples,
                rate_limited,
                completion_rate: 1. - rate_limited as f64 / samples as f64,
                input_tokens: median(runs.iter().map(|r| r.input)),
                output_tokens: median(runs.iter().map(|r| r.output)),
                duration_ms: median(runs.iter().map(|r| r.duration)),
                avg_session_pct,
                avg_week_pct: estimate(runs.iter().filter_map(|r| r.week)),
                estimated_runs_left: None,
            });
        }
        report.effective_left = report
            .session_left
            .map(|p| effective_left(p, report.reserved));
        for group in &mut report.groups {
            group.estimated_runs_left = report
                .effective_left
                .zip(group.avg_session_pct.filter(|p| *p > 0.))
                .map(|(left, cost)| ((left - f64::from(keep)).max(0.) / cost).floor() as i64);
        }
        Ok(report)
    }
}

impl Report {
    pub(crate) fn cost(&self, profile: &str, model: &str, effort: Option<&str>) -> (f64, f64) {
        self.groups
            .iter()
            .find(|g| {
                g.profile == profile
                    && g.model.as_deref().unwrap_or_default() == model
                    && g.effort.as_deref() == effort
            })
            .map(|g| {
                (
                    g.avg_session_pct.unwrap_or_default(),
                    g.avg_week_pct.unwrap_or_default(),
                )
            })
            .unwrap_or_default()
    }

    pub(crate) fn summary(
        &self,
        profile: &tsumugi_model::profile::AgentProfile,
    ) -> Option<tsumugi_protocol::UsageEstimate> {
        self.groups
            .iter()
            .filter(|g| g.profile == profile.id.as_str() && g.estimated_runs_left.is_some())
            .max_by_key(|g| {
                (
                    g.model.as_deref() == Some(profile.options.model()),
                    g.samples,
                )
            })
            .and_then(|g| {
                Some(tsumugi_protocol::UsageEstimate {
                    model: g.model.clone()?,
                    effort: g.effort.clone(),
                    cost: g.avg_session_pct?,
                    left: g.estimated_runs_left?,
                    resets_ms: self.session_resets_ms.map(|n| n as u64),
                })
            })
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{new, store};
    use super::*;
    use tsumugi_model::Agent;
    #[test]
    fn usage_history_migrates_and_shares_each_reading_only_once() {
        let (dir, mut db) = store();
        let (old, _) = db.register(new(None, "old")).unwrap();
        db.connection
            .execute_batch("DROP TABLE session_usage; PRAGMA user_version=50")
            .unwrap();
        drop(db);
        let mut db = Store::open(&dir.path().join("delegation/state.sqlite3")).unwrap();
        db.end(old).unwrap();
        let a = tsumugi_protocol::Account {
            agent: Agent::Claude,
            home: None,
        };
        let read = |db: &mut Store, p, r| {
            db.read_usage(
                &a,
                &[tsumugi_model::usage::Limit {
                    window: tsumugi_model::usage::Window::Session,
                    percent: p,
                    resets_ms: Some(r),
                    severity: tsumugi_model::usage::Severity::Normal,
                }],
            )
            .unwrap()
        };
        read(&mut db, 0., u64::MAX / 2);
        let start = |db: &mut Store, n| {
            let (id, _) = db.register(new(None, "run")).unwrap();
            let stats = ConversationStats {
                tokens: Some(tsumugi_model::Tokens {
                    input: n,
                    ..Default::default()
                }),
                model: Some("model".into()),
                ..Default::default()
            };
            db.save_usage(id, &stats, None).unwrap();
            id
        };
        let x = start(&mut db, 1);
        let y = start(&mut db, 3);
        read(&mut db, 40., u64::MAX / 2);
        let cost = |db: &Store, id: SessionId| {
            db.connection
                .query_row(
                    "SELECT estimated_session_pct FROM session_usage WHERE session=?",
                    [id.to_string()],
                    |r| r.get::<_, Option<f64>>(0),
                )
                .unwrap()
        };
        assert_eq!(cost(&db, x), Some(10.));
        assert_eq!(cost(&db, y), Some(30.));
        db.end(x).unwrap();
        db.failed_usage(y, true).unwrap();
        db.end(y).unwrap();
        let z = start(&mut db, 1);
        let early = db.usage_report(&a, 0, 10).unwrap();
        assert_eq!(early.reserved, 0.);
        let costs = |r: &Report| {
            let g = &r.groups[0];
            r.cost(
                &g.profile,
                g.model.as_deref().unwrap_or_default(),
                g.effort.as_deref(),
            )
        };
        assert_eq!(costs(&early).0, 0.);
        assert_eq!(early.groups[0].estimated_runs_left, None);
        assert_eq!(early.groups[0].rate_limited, 1);
        read(&mut db, 60., u64::MAX / 2);
        db.end(z).unwrap();
        let w = start(&mut db, 1);
        let report = db.usage_report(&a, 0, 10).unwrap();
        assert_eq!(report.reserved, 20.);
        assert_eq!(costs(&report).0, 20.);
        let g = &report.groups[0];
        assert_eq!(report.cost(&g.profile, "unseen", None), (0., 0.));
        assert_eq!(
            report.cost(
                &g.profile,
                g.model.as_deref().unwrap_or_default(),
                Some("different")
            ),
            (0., 0.)
        );
        assert_eq!(report.groups[0].estimated_runs_left, Some(0));
        read(&mut db, 65., u64::MAX / 2);
        assert_eq!(db.usage_report(&a, 0, 10).unwrap().reserved, 15.);
        read(&mut db, 5., u64::MAX / 2 - 1);
        assert_eq!(cost(&db, w), None);
    }

    fn account() -> Account {
        Account {
            agent: Agent::Claude,
            home: None,
        }
    }
    fn read(db: &mut Store, p: f64, reset: u64) {
        db.read_usage(
            &account(),
            &[Limit {
                window: Window::Session,
                percent: p,
                resets_ms: Some(reset),
                severity: tsumugi_model::usage::Severity::Normal,
            }],
        )
        .unwrap();
    }
    fn started(db: &mut Store) -> SessionId {
        let mut session = new(None, "run");
        session.model = Some("model".into());
        session.started_ms = now_ms();
        db.register(session).unwrap().0
    }
    fn sample(db: &mut Store, id: SessionId, n: u64) {
        db.save_usage(
            id,
            &ConversationStats {
                tokens: Some(tsumugi_model::Tokens {
                    input: n,
                    ..Default::default()
                }),
                ..Default::default()
            },
            None,
        )
        .unwrap();
    }
    const RESET: u64 = i64::MAX as u64;
    fn with_history(db: &mut Store) -> SessionId {
        read(db, 0., RESET);
        for n in 1..=3 {
            let id = started(db);
            read(db, 10. * f64::from(n), RESET);
            db.end(id).unwrap();
        }
        started(db)
    }
    #[test]
    fn a_model_that_draws_on_other_limits_reserves_nothing_of_the_session_limit() {
        let (_dir, mut db) = store();
        let agy = Account {
            agent: Agent::Antigravity,
            home: None,
        };
        let read = |db: &mut Store, percent| {
            db.read_usage(
                &agy,
                &[Limit {
                    window: Window::Session,
                    percent,
                    resets_ms: Some(RESET),
                    severity: tsumugi_model::usage::Severity::Normal,
                }],
            )
            .unwrap();
        };
        let mut reserved = |model: &str| {
            let start = |db: &mut Store| {
                let mut session = new(None, "run");
                session.agent = Agent::Antigravity;
                session.model = Some(model.into());
                session.started_ms = now_ms();
                db.register(session).unwrap().0
            };
            read(&mut db, 0.);
            for n in 1..=3 {
                let id = start(&mut db);
                read(&mut db, 10. * f64::from(n));
                db.end(id).unwrap();
            }
            let running = start(&mut db);
            let reserved = db.usage_report(&agy, 0, 10).unwrap().reserved;
            db.end(running).unwrap();
            reserved
        };
        assert_eq!(reserved("claude-opus-5-5-medium"), 0.);
        assert_eq!(reserved("gemini-4-neon-high"), 10.);
    }

    #[test]
    fn a_failure_counts_only_if_the_session_ends_without_another_turn() {
        let (_dir, mut db) = store();
        let x = with_history(&mut db);
        db.failed_usage(x, true).unwrap();
        sample(&mut db, x, 3);
        let y = started(&mut db);
        sample(&mut db, y, 1);
        read(&mut db, 38., RESET);
        let report = db.usage_report(&account(), 0, 10).unwrap();
        assert_eq!(report.running, 2);
        assert_eq!(report.reserved, 12.);
        db.usage_turn(x).unwrap();
        db.failed_usage(y, true).unwrap();
        sample(&mut db, y, 2);
        db.end(x).unwrap();
        db.end(y).unwrap();
        let outcome = |id: SessionId| {
            db.connection
                .query_row(
                    "SELECT outcome FROM session_usage WHERE session=?",
                    [id.to_string()],
                    |r| r.get::<_, String>(0),
                )
                .unwrap()
        };
        assert_eq!(outcome(x), "done");
        assert_eq!(outcome(y), "rate_limited");
    }
    #[test]
    fn idle_sessions_reserve_again_only_after_token_growth() {
        let (_dir, mut db) = store();
        let id = with_history(&mut db);
        db.connection
            .execute(
                "UPDATE session_usage SET started_ms=1 WHERE session=?",
                [id.to_string()],
            )
            .unwrap();
        sample(&mut db, id, 0);
        let report = db.usage_report(&account(), 0, 10).unwrap();
        assert_eq!(report.reserved, 0.);
        assert_eq!(report.running, 0);
        sample(&mut db, id, 1);
        let report = db.usage_report(&account(), 0, 10).unwrap();
        assert_eq!(report.reserved, 10.);
        assert_eq!(report.running, 1);
    }
    #[test]
    fn a_session_with_unknown_spending_after_a_reset_does_not_reserve() {
        let (_dir, mut db) = store();
        let _id = with_history(&mut db);
        assert_eq!(db.usage_report(&account(), 0, 10).unwrap().reserved, 10.);
        read(&mut db, 1., RESET - 1);
        read(&mut db, 2., RESET - 1);
        assert_eq!(db.usage_report(&account(), 0, 10).unwrap().reserved, 0.);
    }

    #[test]
    fn a_resumed_conversation_shares_only_its_new_tokens_with_a_fresh_session() {
        let (_dir, mut db) = store();
        read(&mut db, 0., RESET);
        let (resumed, _, _claim) = db
            .register_launch(
                new(None, "resumed"),
                Default::default(),
                None,
                None,
                super::super::LaunchAttributes {
                    inherits_transcript: true,
                    ..Default::default()
                },
            )
            .unwrap();
        let fresh = started(&mut db);
        let stats = |n: u64| ConversationStats {
            tokens: Some(tsumugi_model::Tokens {
                input: 20_000_000 + 2 * n,
                output: 100_000 + n,
                cached: Some(10_000_000 + n),
                cache_write: Some(200 + n),
            }),
            user_turns: 50 + n,
            tool_calls: 200 + n,
            model: Some("model".into()),
            ..Default::default()
        };
        db.save_usage(resumed, &stats(0), Some("medium")).unwrap();
        let initial: (String, String, Option<i64>, i64, i64, i64) = db
            .connection
            .query_row(
                "SELECT model,effort,last_growth_ms,input_tokens,output_tokens,checkpoint
             FROM session_usage WHERE session=?",
                [resumed.to_string()],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                    ))
                },
            )
            .unwrap();
        assert_eq!(initial, ("model".into(), "medium".into(), None, 0, 0, 0));
        db.save_usage(resumed, &stats(1), Some("medium")).unwrap();
        sample(&mut db, fresh, 9);
        read(&mut db, 40., RESET);
        let counters = |id: SessionId| {
            db.connection
                .query_row(
                    "SELECT input_tokens,output_tokens,cached_tokens,cache_write_tokens,
                    user_turns,tool_calls,checkpoint,estimated_session_pct
             FROM session_usage WHERE session=?",
                    [id.to_string()],
                    |r| {
                        Ok((
                            r.get::<_, i64>(0)?,
                            r.get::<_, i64>(1)?,
                            r.get::<_, Option<i64>>(2)?,
                            r.get::<_, Option<i64>>(3)?,
                            r.get::<_, i64>(4)?,
                            r.get::<_, i64>(5)?,
                            r.get::<_, i64>(6)?,
                            r.get::<_, f64>(7)?,
                        ))
                    },
                )
                .unwrap()
        };
        assert_eq!(counters(resumed), (2, 1, Some(1), Some(1), 1, 1, 3, 10.));
        assert_eq!(counters(fresh), (9, 0, None, None, 0, 0, 9, 30.));
    }
}
