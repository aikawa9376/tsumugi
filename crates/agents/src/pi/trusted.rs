//! Pi's record of the project folders it was told to trust or not, in the
//! `trust.json` of its state directory, which keeps its question about a
//! folder from being asked.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::Value;

use crate::AgentContext;

/// How long Pi counts a lock on the record as held before it breaks it.
const STALE: Duration = Duration::from_secs(10);

/// Where Pi, started as `context` says, keeps its state: the login's
/// directory, else where the launch or tsumugi's own environment moves it,
/// else `.pi/agent` in `home`.
fn state(context: &AgentContext, home: &Path) -> PathBuf {
    context
        .home
        .clone()
        .or_else(|| context.variable("PI_CODING_AGENT_DIR"))
        .unwrap_or_else(|| home.join(".pi").join("agent"))
}

/// Save a decision to trust `dir` in the record of the Pi `context` starts.
/// Pi guards the record with a lock directory beside it; it is taken for the
/// change, so that Pi's own change at the same moment is not lost.
pub fn trust(context: &AgentContext, home: &Path, dir: &Path) -> std::io::Result<()> {
    let record = state(context, home).join("trust.json");
    let lock = lock_of(&record);
    // A record nothing would change is left without taking the lock.
    if let Ok(text) = std::fs::read_to_string(&record)
        && trusting(&text, dir).is_none()
    {
        return Ok(());
    }
    let _held = Lock::take(&lock)?;
    crate::trust::edit(&record, "{}", |text| trusting(text, dir))
}

fn lock_of(record: &Path) -> PathBuf {
    let mut name = record.as_os_str().to_owned();
    name.push(".lock");
    PathBuf::from(name)
}

/// The lock directory Pi's `proper-lockfile` makes, held until dropped.
struct Lock(Option<PathBuf>);

impl Lock {
    fn take(path: &Path) -> std::io::Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        for _ in 0..10 {
            match std::fs::create_dir(path) {
                Ok(()) => return Ok(Self(Some(path.to_path_buf()))),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                Err(e) => return Err(e),
            }
        }
        // One nobody keeps alive is Pi's to break; it is gone before long.
        let stale = std::fs::metadata(path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|at| at.elapsed().ok())
            .is_some_and(|age| age > STALE);
        if stale {
            return Ok(Self(None));
        }
        Err(std::io::Error::new(
            std::io::ErrorKind::WouldBlock,
            "Pi's trust record is locked",
        ))
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        if let Some(path) = &self.0 {
            let _ = std::fs::remove_dir(path);
        }
    }
}

/// Pi's record `json` with `dir` trusted; nothing when `dir` or a folder
/// above it has a decision already, whichever way it went, or when the record
/// is not an object of decisions, which is left as it is.
pub(super) fn trusting(json: &str, dir: &Path) -> Option<String> {
    let Value::Object(record) = serde_json::from_str(json).ok()? else {
        return None;
    };
    if record
        .values()
        .any(|v| !matches!(v, Value::Bool(_) | Value::Null))
    {
        return None;
    }
    let decided = crate::trust::nearest_first(dir).any(|above| {
        above
            .to_str()
            .is_some_and(|key| matches!(record.get(key), Some(Value::Bool(_))))
    });
    if decided {
        return None;
    }
    let mut kept: std::collections::BTreeMap<String, Value> = record.into_iter().collect();
    kept.insert(dir.to_str()?.to_owned(), Value::Bool(true));
    let mut text = serde_json::to_string_pretty(&kept).ok()?;
    text.push('\n');
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trusting_a_folder_saves_it_beside_the_other_decisions_in_order() {
        let dir = Path::new("/projects/p1/tasks/t1");
        let json = r#"{"/z":false,"/api":true,"/gone":null}"#;
        let trusted = trusting(json, dir).unwrap();
        assert_eq!(
            trusted,
            "{\n  \"/api\": true,\n  \"/gone\": null,\n  \"/projects/p1/tasks/t1\": true,\n  \"/z\": false\n}\n"
        );
        assert_eq!(trusting(&trusted, dir), None);
        assert!(trusting("{}", dir).is_some());
    }

    #[test]
    fn a_decision_about_the_folder_or_one_above_it_is_kept() {
        let dir = Path::new("/projects/p1/tasks/t1");
        assert_eq!(trusting(r#"{"/projects/p1/tasks/t1":false}"#, dir), None);
        assert_eq!(trusting(r#"{"/projects":true}"#, dir), None);
        assert_eq!(trusting(r#"{"/projects":false}"#, dir), None);
        assert!(trusting(r#"{"/projects":null}"#, dir).is_some());
        assert!(trusting(r#"{"/projects/p1/tasks/t2":false}"#, dir).is_some());
    }

    #[test]
    fn a_record_that_is_not_decisions_is_left_as_it_is() {
        let dir = Path::new("/a");
        assert_eq!(trusting("not json", dir), None);
        assert_eq!(trusting("[]", dir), None);
        assert_eq!(trusting(r#"{"/b":"yes"}"#, dir), None);
    }

    #[test]
    fn trusting_writes_the_record_of_the_state_directory_the_context_names_and_frees_its_lock() {
        let state = tempfile::tempdir().unwrap();
        let mut context = AgentContext::builtin(tsumugi_model::Agent::Pi);
        context.home = Some(state.path().to_path_buf());
        trust(&context, Path::new("/unused"), Path::new("/a")).unwrap();
        trust(&context, Path::new("/unused"), Path::new("/a")).unwrap();
        let written: Value = serde_json::from_str(
            &std::fs::read_to_string(state.path().join("trust.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(written, serde_json::json!({"/a": true}));
        assert!(!state.path().join("trust.json.lock").exists());
    }

    #[test]
    fn a_lock_held_by_pi_keeps_the_record_from_being_written() {
        let state = tempfile::tempdir().unwrap();
        std::fs::create_dir(state.path().join("trust.json.lock")).unwrap();
        let mut context = AgentContext::builtin(tsumugi_model::Agent::Pi);
        context.home = Some(state.path().to_path_buf());
        let failed = trust(&context, Path::new("/unused"), Path::new("/a")).unwrap_err();
        assert_eq!(failed.kind(), std::io::ErrorKind::WouldBlock);
        assert!(!state.path().join("trust.json").exists());
    }
}
