//! Exact intents saved before a remote change can be written to a socket.

use serde::{Deserialize, Serialize};
use std::fs::{File, OpenOptions};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tsumugi_protocol::{MutationStamp, MutationState, Request, is_generation};
use tsumugi_sys::fs::{MetadataExt, OpenOptionsExt};

const INPUT_LIMIT: u64 = 2 * 1024 * 1024;
const TOTAL_LIMIT: usize = 16 * 1024 * 1024;
const OUTCOME_LIMIT: usize = 65536 + 128;

fn retained(record: &Record) -> Result<usize, String> {
    Ok(serde_json::to_vec(&record.intent)
        .map_err(|e| e.to_string())?
        .len()
        + OUTCOME_LIMIT
        + 128)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Intent {
    pub stamp: MutationStamp,
    pub request: Request,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<PromptContext>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PromptTarget {
    Nothing,
    Session {
        id: String,
    },
    Draft {
        worktree: PathBuf,
        id: tsumugi_model::DraftId,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PromptContext {
    pub target: PromptTarget,
    pub text: String,
    pub images: Vec<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    pub intent: Intent,
    pub outcome: Option<MutationState>,
}

impl Intent {
    pub fn new(
        info: &tsumugi_protocol::RemoteInfo,
        epoch: u64,
        request: Request,
    ) -> Result<Self, String> {
        info.validate()?;
        Ok(Self {
            stamp: MutationStamp {
                instance: info.instance.clone(),
                work: info.work.generation.clone(),
                terminal: info.terminal.generation.clone(),
                epoch,
                id: uuid::Uuid::new_v4().simple().to_string(),
            },
            request,
            prompt: None,
        })
    }

    pub fn apply(&self) -> tsumugi_protocol::Ask {
        tsumugi_protocol::Ask::Apply {
            stamp: self.stamp.clone(),
            request: Box::new(self.request.clone()),
        }
    }
    pub fn query(&self) -> tsumugi_protocol::Ask {
        tsumugi_protocol::Ask::MutationStatus {
            stamp: self.stamp.clone(),
        }
    }
}

pub struct Journal {
    root: PathBuf,
    instance: String,
    capacity: usize,
    _owner: File,
    // A reconnect can scan the directory while a previous change is finishing.
    io: tokio::sync::Mutex<()>,
    #[cfg(test)]
    reads: std::sync::Mutex<Vec<PathBuf>>,
}

fn private(metadata: &std::fs::Metadata) -> Result<(), String> {
    if metadata.uid() != tsumugi_sys::euid() || metadata.mode() & 0o077 != 0 {
        return Err("mutation journal must be private and owned by this user".into());
    }
    Ok(())
}

fn directory(path: &Path) -> Result<(), String> {
    tsumugi_sys::fs::private_dir(path).map_err(|e| e.to_string())
}

impl Journal {
    pub fn instance(&self) -> &str {
        &self.instance
    }
    pub fn open(root: &Path, instance: &str) -> Result<Self, String> {
        if !is_generation(instance) {
            return Err("invalid journal instance".into());
        }
        directory(root)?;
        let root = root.join(instance);
        directory(&root)?;
        let owner = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(tsumugi_sys::fs::O_NOFOLLOW)
            .open(root.join("owner.lock"))
            .map_err(|e| e.to_string())?;
        let metadata = owner.metadata().map_err(|e| e.to_string())?;
        private(&metadata)?;
        if !metadata.is_file() || metadata.nlink() != 1 {
            return Err("invalid journal ownership file".into());
        }
        let until = std::time::Instant::now() + std::time::Duration::from_millis(250);
        loop {
            match owner.try_lock() {
                Ok(()) => break,
                Err(std::fs::TryLockError::WouldBlock) if std::time::Instant::now() < until => {
                    // A concurrent fork may still hold the closing owner's
                    // descriptor until exec applies close-on-exec.
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                Err(_) => {
                    return Err("another client already owns this remote mutation journal".into());
                }
            }
        }
        let journal = Self {
            root,
            instance: instance.into(),
            capacity: 256,
            _owner: owner,
            io: tokio::sync::Mutex::new(()),
            #[cfg(test)]
            reads: Default::default(),
        };
        journal.pending()?;
        Ok(journal)
    }

    fn record(&self, stamp: &MutationStamp) -> Result<PathBuf, String> {
        if stamp.instance != self.instance
            || !is_generation(&stamp.work)
            || !is_generation(&stamp.terminal)
            || !is_generation(&stamp.id)
            || stamp.epoch == 0
        {
            return Err("invalid mutation journal identity".into());
        }
        Ok(self.root.join(format!("{}.json", stamp.id)))
    }

    fn read(&self, path: &Path) -> Result<Record, String> {
        #[cfg(test)]
        self.reads.lock().unwrap().push(path.to_owned());
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(tsumugi_sys::fs::O_NOFOLLOW | tsumugi_sys::fs::O_NONBLOCK)
            .open(path)
            .map_err(|e| e.to_string())?;
        let metadata = file.metadata().map_err(|e| e.to_string())?;
        private(&metadata)?;
        if !metadata.is_file() || metadata.nlink() != 1 || metadata.len() > INPUT_LIMIT {
            return Err("invalid mutation journal record".into());
        }
        let mut bytes = Vec::new();
        file.take(INPUT_LIMIT + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        if bytes.len() as u64 > INPUT_LIMIT {
            return Err("mutation journal record exceeds its limit".into());
        }
        let record: Record = serde_json::from_slice(&bytes)
            .map_err(|e| format!("cannot recover mutation journal: {e}"))?;
        let intent = &record.intent;
        let pending = self.record(&intent.stamp)?;
        if (pending != path && pending.with_extension("draft") != path) || !intent.request.mutates()
        {
            return Err("mutation journal payload does not match its identity".into());
        }
        Ok(record)
    }

    pub fn pending(&self) -> Result<Vec<Intent>, String> {
        Ok(self.records()?.into_iter().map(|r| r.intent).collect())
    }

    pub async fn on_disk<T: Send + 'static>(
        self: &Arc<Self>,
        operation: impl FnOnce(&Self) -> Result<T, String> + Send + 'static,
    ) -> Result<T, String> {
        let _io = self.io.lock().await;
        let journal = self.clone();
        tokio::task::spawn_blocking(move || operation(&journal))
            .await
            .map_err(|error| error.to_string())?
    }

    pub(crate) fn lookup(&self, stamp: &MutationStamp) -> Result<Record, String> {
        let record = self.read(&self.record(stamp)?)?;
        if record.intent.stamp != *stamp {
            return Err("mutation journal identity changed".into());
        }
        Ok(record)
    }

    pub fn records(&self) -> Result<Vec<Record>, String> {
        Ok(self.changes()?.0)
    }

    pub fn drafts(&self) -> Result<Vec<Record>, String> {
        Ok(self.changes()?.1)
    }

    pub fn changes(&self) -> Result<(Vec<Record>, Vec<Record>), String> {
        let mut pending = Vec::new();
        let mut drafts = Vec::new();
        let mut total = 0;
        for entry in std::fs::read_dir(&self.root).map_err(|e| e.to_string())? {
            let path = entry.map_err(|e| e.to_string())?.path();
            if path
                .extension()
                .is_some_and(|e| e == "json" || e == "draft")
            {
                let record = self.read(&path)?;
                total += retained(&record)?;
                if path.extension().is_some_and(|e| e == "draft") {
                    drafts.push(record);
                } else {
                    pending.push(record);
                }
                if pending.len() + drafts.len() > self.capacity || total > TOTAL_LIMIT {
                    return Err("mutation journal is full; resolve pending outcomes first".into());
                }
            }
        }
        pending.sort_by(|a, b| a.intent.stamp.id.cmp(&b.intent.stamp.id));
        drafts.sort_by(|a, b| a.intent.stamp.id.cmp(&b.intent.stamp.id));
        Ok((pending, drafts))
    }

    pub fn prepare(&self, intent: &Intent) -> Result<(), String> {
        use tsumugi_protocol::Ask;
        if matches!(&intent.request, Request::Ask { ask, .. }
            if matches!(ask.as_ref(), Ask::SendSessionText { .. } | Ask::SendTerminalText { .. }))
        {
            return Err("Console input cannot be saved for replay".into());
        }
        let path = self.record(&intent.stamp)?;
        if !intent.request.mutates() {
            return Err("only work mutations belong in the journal".into());
        }
        let record = Record {
            intent: intent.clone(),
            outcome: None,
        };
        let bytes = serde_json::to_vec(&record).map_err(|e| e.to_string())?;
        if bytes.len() + OUTCOME_LIMIT > INPUT_LIMIT as usize
            || intent.prompt.as_ref().is_some_and(|p| {
                serde_json::to_vec(p).map_or(true, |bytes| bytes.len() > 512 * 1024)
            })
        {
            return Err("pending prompt exceeds the journal limit".into());
        }
        if serde_json::to_vec(&intent.request)
            .map_err(|e| e.to_string())?
            .len()
            > 1024 * 1024
        {
            return Err("mutation journal record exceeds its limit".into());
        }
        let (mut pending, drafts) = self.changes()?;
        pending.extend(drafts);
        if let Some(previous) = pending
            .iter()
            .find(|p| p.intent.stamp.id == intent.stamp.id)
        {
            return if previous.intent == *intent && path.exists() {
                Ok(())
            } else {
                Err("mutation ID already has another identity or payload".into())
            };
        }
        let total = pending
            .iter()
            .try_fold(0, |total, record| retained(record).map(|n| total + n))?;
        if pending.len() >= self.capacity || total + retained(&record)? > TOTAL_LIMIT {
            return Err("mutation journal is full; resolve pending outcomes first".into());
        }
        tsumugi_sys::fs::create_whole(&path, bytes, 0o600).map_err(|e| e.to_string())
    }

    pub fn finish(&self, stamp: &MutationStamp, state: &MutationState) -> Result<bool, String> {
        let path = self.record(stamp)?;
        let mut record = self.read(&path)?;
        if record.intent.stamp != *stamp {
            return Err("mutation journal identity changed".into());
        }
        if !matches!(
            state,
            MutationState::Result { .. } | MutationState::Rejected { .. }
        ) {
            return Ok(false);
        }
        if let Some(previous) = &record.outcome {
            return if previous == state {
                Ok(true)
            } else {
                Err("mutation outcome changed after it was recorded".into())
            };
        }
        if serde_json::to_vec(state).map_err(|e| e.to_string())?.len() > OUTCOME_LIMIT {
            return Err("mutation outcome exceeds the journal limit".into());
        }
        record.outcome = Some(state.clone());
        let bytes = serde_json::to_vec(&record).map_err(|e| e.to_string())?;
        if bytes.len() as u64 > INPUT_LIMIT {
            return Err("mutation outcome exceeds the journal limit".into());
        }
        tsumugi_sys::fs::replace(path, bytes, 0o600).map_err(|e| e.to_string())?;
        Ok(true)
    }

    pub fn acknowledge(&self, stamp: &MutationStamp) -> Result<(), String> {
        let path = self.record(stamp)?;
        let record = self.read(&path)?;
        if record.intent.stamp != *stamp || record.outcome.is_none() {
            return Err("an uncertain mutation cannot be acknowledged as completed".into());
        }
        if matches!(&record.outcome, Some(MutationState::Result { answer }) if matches!(answer.as_ref(), tsumugi_protocol::Answer::Done | tsumugi_protocol::Answer::Session { .. }))
        {
            self.forget_matching_drafts(record.intent.prompt.as_ref())?;
        }
        std::fs::remove_file(path).map_err(|e| e.to_string())?;
        self.sync()
    }

    pub fn retain_draft(&self, stamp: &MutationStamp, checked: bool) -> Result<(), String> {
        let path = self.record(stamp)?;
        let saved = path.with_extension("draft");
        if !path.exists() && saved.exists() {
            if self.read(&saved)?.intent.stamp == *stamp {
                return Ok(());
            }
            return Err("retained draft identity changed".into());
        }
        let record = self.read(&path)?;
        if record.intent.stamp != *stamp || record.intent.prompt.is_none() {
            return Err("no matching prompt can be retained".into());
        }
        let failed = matches!(&record.outcome, Some(MutationState::Rejected { .. }))
            || matches!(&record.outcome, Some(MutationState::Result { answer }) if matches!(answer.as_ref(), tsumugi_protocol::Answer::Failed { .. }));
        if !checked && !failed {
            return Err("check the uncertain outcome before retaining its draft".into());
        }
        std::fs::rename(path, saved).map_err(|e| e.to_string())?;
        self.sync()
    }

    pub fn forget_draft(&self, stamp: &MutationStamp) -> Result<(), String> {
        let path = self.record(stamp)?.with_extension("draft");
        if self.read(&path)?.intent.stamp != *stamp {
            return Err("retained draft identity changed".into());
        }
        std::fs::remove_file(path).map_err(|e| e.to_string())?;
        self.sync()
    }

    /// Only an explicit user decision after checking the work can forget an
    /// uncertain outcome. This neither changes the work nor resends an ID.
    pub fn discard_after_check(&self, stamp: &MutationStamp) -> Result<(), String> {
        let path = self.record(stamp)?;
        let record = self.read(&path)?;
        if record.intent.stamp != *stamp {
            return Err("mutation journal identity changed".into());
        }
        self.forget_matching_drafts(record.intent.prompt.as_ref())?;
        std::fs::remove_file(path).map_err(|e| e.to_string())?;
        self.sync()
    }

    fn forget_matching_drafts(&self, prompt: Option<&PromptContext>) -> Result<(), String> {
        let Some(prompt) = prompt else {
            return Ok(());
        };
        for record in self.drafts()? {
            if record.intent.prompt.as_ref() == Some(prompt) {
                self.forget_draft(&record.intent.stamp)?;
            }
        }
        Ok(())
    }

    fn sync(&self) -> Result<(), String> {
        tsumugi_sys::fs::sync_dir(&self.root).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    /// Run in a process of its own by the test below, since the umask it
    /// narrows is the whole process's.
    #[test]
    #[ignore]
    fn narrowed_umask_fixture() {
        let Some(root) = std::env::var_os("TSUMUGI_TEST_JOURNAL_ROOT") else {
            return;
        };
        // SAFETY: umask has no preconditions; this process runs this test alone.
        unsafe { libc::umask(0o177) };
        super::Journal::open(std::path::Path::new(&root), &"a".repeat(32)).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_journal_opens_while_a_socket_bind_has_narrowed_the_umask() {
        let dir = tempfile::tempdir().unwrap();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "journal::tests::narrowed_umask_fixture",
                "--ignored",
                "--quiet",
            ])
            .env("TSUMUGI_TEST_JOURNAL_ROOT", dir.path().join("journal"))
            .stdout(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(status.success());
    }

    #[test]
    fn a_closing_owner_can_handoff_the_journal_without_admitting_two_writers() {
        let dir = tempfile::tempdir().unwrap();
        let first = super::Journal::open(&dir.path().join("journal"), &"a".repeat(32)).unwrap();
        let releasing = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(30));
            drop(first);
        });
        let second = super::Journal::open(&dir.path().join("journal"), &"a".repeat(32)).unwrap();
        releasing.join().unwrap();
        assert!(super::Journal::open(&dir.path().join("journal"), &"a".repeat(32)).is_err());
        drop(second);
    }
    use super::*;
    use tsumugi_protocol::{Answer, Request};
    #[test]
    fn console_text_never_enters_the_disk_journal() {
        use tsumugi_protocol::{Ask, Secret};
        let dir = tempfile::tempdir().unwrap();
        let journal = Journal::open(&dir.path().join("journal"), &"a".repeat(32)).unwrap();
        for ask in [
            Ask::SendSessionText {
                session: "a".into(),
                text: Secret::new("hidden-input"),
                submit: false,
            },
            Ask::SendTerminalText {
                id: 1,
                text: Secret::new("hidden-input"),
                submit: true,
            },
        ] {
            let mut change = intent(1);
            change.request = Request::Ask {
                asked: 1,
                ask: Box::new(ask),
            };
            assert!(
                !journal
                    .prepare(&change)
                    .unwrap_err()
                    .contains("hidden-input")
            );
        }
        assert!(journal.records().unwrap().is_empty());
    }

    fn intent(n: u64) -> Intent {
        Intent {
            stamp: MutationStamp {
                instance: "a".repeat(32),
                work: "b".repeat(32),
                terminal: "c".repeat(32),
                epoch: 1,
                id: format!("{n:032x}"),
            },
            request: Request::Release { id: n.into() },
            prompt: None,
        }
    }

    #[test]
    fn one_refresh_reads_each_pending_change_and_draft_once() {
        let dir = tempfile::tempdir().unwrap();
        let journal = Journal::open(&dir.path().join("journal"), &"a".repeat(32)).unwrap();
        let mut draft = intent(2);
        draft.prompt = Some(PromptContext {
            target: PromptTarget::Nothing,
            text: "saved".into(),
            images: vec![],
        });
        journal.prepare(&draft).unwrap();
        journal.retain_draft(&draft.stamp, true).unwrap();
        journal.prepare(&intent(1)).unwrap();
        journal.reads.lock().unwrap().clear();
        let (pending, drafts) = journal.changes().unwrap();
        assert_eq!(pending[0].intent, intent(1));
        assert_eq!(drafts[0].intent, draft);
        let mut reads = journal.reads.lock().unwrap();
        reads.sort();
        assert_eq!(
            *reads,
            vec![
                journal.record(&intent(1).stamp).unwrap(),
                journal
                    .record(&draft.stamp)
                    .unwrap()
                    .with_extension("draft"),
            ]
        );
    }

    #[test]
    fn a_restored_unsent_draft_keeps_its_durable_copy_after_pending_resolution() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("journal");
        let journal = Journal::open(&root, &"a".repeat(32)).unwrap();
        let mut sent = intent(1);
        sent.prompt = Some(PromptContext {
            target: PromptTarget::Nothing,
            text: "日本語\n\n".into(),
            images: vec![],
        });
        journal.prepare(&sent).unwrap();
        assert!(journal.retain_draft(&sent.stamp, false).is_err());
        journal.retain_draft(&sent.stamp, true).unwrap();
        assert!(journal.pending().unwrap().is_empty());
        drop(journal);
        let journal = Journal::open(&root, &"a".repeat(32)).unwrap();
        assert_eq!(journal.drafts().unwrap()[0].intent.prompt, sent.prompt);
        assert!(journal.prepare(&sent).is_err());
        journal.forget_draft(&sent.stamp).unwrap();
        assert!(journal.drafts().unwrap().is_empty());
    }

    #[test]
    fn an_uncertain_intent_survives_restart_with_its_exact_id_and_payload() {
        let dir = tempfile::tempdir().unwrap();
        let journal = Journal::open(&dir.path().join("journal"), &"a".repeat(32)).unwrap();
        journal.prepare(&intent(1)).unwrap();
        assert!(
            !journal
                .finish(&intent(1).stamp, &MutationState::Unknown)
                .unwrap()
        );
        drop(journal);
        let journal = Journal::open(&dir.path().join("journal"), &"a".repeat(32)).unwrap();
        assert_eq!(journal.pending().unwrap(), vec![intent(1)]);
        journal.prepare(&intent(1)).unwrap();
        let mut changed = intent(1);
        changed.request = Request::Release { id: 2 };
        assert!(journal.prepare(&changed).is_err());
        assert!(
            journal
                .finish(
                    &intent(1).stamp,
                    &MutationState::Result {
                        answer: Box::new(Answer::Done)
                    }
                )
                .unwrap()
        );
        drop(journal);
        let journal = Journal::open(&dir.path().join("journal"), &"a".repeat(32)).unwrap();
        assert!(matches!(
            journal.records().unwrap()[0].outcome,
            Some(MutationState::Result { .. })
        ));
        journal.acknowledge(&intent(1).stamp).unwrap();
        assert!(journal.pending().unwrap().is_empty());
    }

    #[test]
    fn one_owner_and_bounded_retention_prevent_unbounded_or_competing_writes() {
        let dir = tempfile::tempdir().unwrap();
        let mut journal = Journal::open(&dir.path().join("journal"), &"a".repeat(32)).unwrap();
        assert!(Journal::open(&dir.path().join("journal"), &"a".repeat(32)).is_err());
        journal.capacity = 2;
        journal.prepare(&intent(1)).unwrap();
        journal.prepare(&intent(2)).unwrap();
        assert!(journal.prepare(&intent(3)).is_err());
        assert_eq!(journal.pending().unwrap().len(), 2);
    }

    #[cfg(unix)]
    #[test]
    fn corrupt_or_redirected_records_fail_closed_without_overwriting_an_intent() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let journal = Journal::open(&dir.path().join("journal"), &"a".repeat(32)).unwrap();
        journal.prepare(&intent(1)).unwrap();
        let path = journal.record(&intent(1).stamp).unwrap();
        std::fs::write(&path, b"broken").unwrap();
        assert!(journal.pending().is_err());
        assert!(journal.prepare(&intent(2)).is_err());
        std::fs::remove_file(&path).unwrap();
        let outside = dir.path().join("outside");
        std::fs::write(&outside, b"untouched").unwrap();
        symlink(&outside, &path).unwrap();
        assert!(journal.pending().is_err());
        assert_eq!(std::fs::read(&outside).unwrap(), b"untouched");
    }

    #[test]
    fn the_original_prompt_remains_recoverable_until_the_user_resolves_its_outcome() {
        let dir = tempfile::tempdir().unwrap();
        let journal = Journal::open(&dir.path().join("journal"), &"a".repeat(32)).unwrap();
        let mut pending = intent(7);
        pending.prompt = Some(PromptContext {
            target: PromptTarget::Draft {
                worktree: "/work/project".into(),
                id: tsumugi_model::DraftId::new(),
            },
            text: "# session name\n日本語の依頼".into(),
            images: vec!["/work/image.png".into()],
        });
        journal.prepare(&pending).unwrap();
        drop(journal);
        let journal = Journal::open(&dir.path().join("journal"), &"a".repeat(32)).unwrap();
        assert_eq!(journal.pending().unwrap(), vec![pending.clone()]);
        assert!(journal.acknowledge(&pending.stamp).is_err());
        assert!(
            !journal
                .finish(&pending.stamp, &MutationState::Unknown)
                .unwrap()
        );
        assert_eq!(journal.pending().unwrap()[0].prompt, pending.prompt);
        journal.discard_after_check(&pending.stamp).unwrap();
        assert!(journal.pending().unwrap().is_empty());
    }
}
