use crate::delegation::app::{root, with_store};
use std::sync::{
    Mutex, PoisonError,
    atomic::{AtomicBool, Ordering},
};
use tsumugi_model::{AutoNudge, Session, State, timeline::Status};

/// How long what was read of the sessions stands: the watch looks every
/// other second, and an idle time is counted in minutes.
const LOOK_EVERY_MS: u64 = 30_000;

type Shown = Vec<(String, Option<AutoNudge>)>;
/// When the sessions were last looked at, and what was shown of them.
static LOOKED: Mutex<Option<(u64, Shown)>> = Mutex::new(None);

fn standing(now: u64) -> Option<Shown> {
    let looked = LOOKED.lock().unwrap_or_else(PoisonError::into_inner);
    let (at, shown) = looked.as_ref()?;
    (now.saturating_sub(*at) < LOOK_EVERY_MS).then(|| shown.clone())
}

fn keep(looked: Option<(u64, Shown)>) {
    *LOOKED.lock().unwrap_or_else(PoisonError::into_inner) = looked;
}

#[derive(Default, Clone, Copy)]
pub(crate) struct Guards {
    pub asleep: bool,
    pub reply: bool,
    pub running: bool,
    pub queued: bool,
    pub scheduled: bool,
}
impl Guards {
    pub fn allows(self, state: &State, work: impl IntoIterator<Item = Status>) -> bool {
        // A turn that ended out of the user's sight stays done, not idle.
        matches!(state, State::Idle | State::Done)
            && !self.asleep
            && !self.reply
            && !self.running
            && !self.queued
            && !self.scheduled
            && work
                .into_iter()
                .any(|s| matches!(s, Status::Pending | Status::InProgress))
    }
}

#[derive(Clone, PartialEq)]
pub(crate) struct Counter {
    pub count: u32,
    pub since: Option<u64>,
    pub stamp: String,
}
#[derive(Debug, PartialEq)]
pub(crate) enum Action {
    Wait,
    Tick,
    Attention,
}
impl Counter {
    pub fn observe(
        &mut self,
        stamp: String,
        eligible: bool,
        now: u64,
        minutes: u32,
        max: u32,
    ) -> Action {
        if self.stamp != stamp {
            self.stamp = stamp;
            self.count = 0;
            self.since = None;
        }
        if !eligible {
            self.since = None;
            return Action::Wait;
        }
        if now.saturating_sub(*self.since.get_or_insert(now)) < u64::from(minutes) * 60000 {
            return Action::Wait;
        }
        self.since = None;
        if self.count >= max {
            return Action::Attention;
        }
        self.count += 1;
        Action::Tick
    }
}

// Check once at host startup, then only while enabled or after a change.
static CHECK: AtomicBool = AtomicBool::new(true);

pub(crate) async fn set(
    session: &str,
    enabled: bool,
    idle_minutes: u32,
    max_nudges: u32,
) -> Result<(), String> {
    if enabled && (idle_minutes == 0 || max_nudges == 0) {
        return Err("Auto-nudge needs positive minutes and limit".into());
    }
    let listed = crate::daemon::daemon()
        .sessions()
        .await
        .map_err(|e| e.to_string())?;
    let native = crate::explain::named(&listed, session)?;
    let Some(crate::sessions::Kept::Agent(s)) = crate::sessions::read(native) else {
        return Err("Expected an agent session".into());
    };
    let id = s.delegation.ok_or("This session has no Timeline")?;
    with_store(&root(), move |db| {
        db.set_auto_nudge(id, enabled, idle_minutes, max_nudges)
    })
    .await
    .map_err(|e| e.message)?;
    keep(None);
    CHECK.store(true, Ordering::Release);
    Ok(())
}

pub(super) async fn tick(sessions: &mut [Session], now: u64) -> Vec<String> {
    if !CHECK.swap(false, Ordering::AcqRel) {
        return Vec::new();
    }
    if let Some(shown) = standing(now) {
        CHECK.store(true, Ordering::Release);
        for (id, display) in shown {
            if let Some(session) = sessions.iter_mut().find(|s| s.id == id) {
                session.auto_nudge = display;
            }
        }
        return Vec::new();
    }
    let listed = sessions.to_vec();
    let result = with_store(&root(), move |db| {
        let updates = db.auto_nudges(&listed, now)?;
        if db.has_auto_nudge()? {
            CHECK.store(true, Ordering::Release);
        }
        Ok(updates)
    })
    .await;
    let changes = match result {
        Ok(changes) => changes,
        Err(error) => {
            CHECK.store(true, Ordering::Release);
            tracing::warn!(%error,"cannot check auto-nudge");
            return Vec::new();
        }
    };
    let shown = changes.iter().filter(|(_, d)| d.is_some()).cloned();
    keep(Some((now, shown.collect())));
    let mut attention = Vec::new();
    for (id, display) in changes {
        if let Some(session) = sessions.iter_mut().find(|s| s.id == id) {
            session.auto_nudge = display;
            if display.is_none() {
                attention.push(id);
            }
        }
    }
    attention
}

#[cfg(test)]
mod tests;
