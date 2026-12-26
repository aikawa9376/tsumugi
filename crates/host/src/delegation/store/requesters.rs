//! The session that queued a task, kept beside the task: who to tell how it
//! ended, and what was told already.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rusqlite::{OptionalExtension, params};
use tsumugi_model::{LocalIssue, LocalIssueState, Requester, SessionId};

use super::{Code, Error, MessageId, Result, RunningSessionDirs, Session, Store};

/// The session that queues a task by a tool, and its bot when it is a bot's
/// Home Chat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asker {
    pub session: SessionId,
    pub bot: Option<String>,
}

/// A task's requester as it is kept, with what it was told.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptRequester {
    pub issue: String,
    pub asker: Asker,
    /// How the task last ended, as the requester was told: `done`, `failed`
    /// or `cancelled`; empty while it was told of no end.
    pub told: String,
    /// Whether the requester was told that the ended task left worktrees
    /// behind.
    pub told_unmerged: bool,
    /// Whether the leader reported to the requester.
    pub reported: bool,
}

const COLUMNS: &str = "r.issue, r.session, r.bot, r.told, r.told_unmerged, r.reported";

const DESCRIBED: &str = "SELECT r.issue, r.session, r.bot, r.told, r.told_unmerged, r.reported, b.name
 FROM task_requesters r JOIN local_issues i ON i.id=r.issue LEFT JOIN bots b ON b.id=r.bot ORDER BY i.seq";

fn read(row: &rusqlite::Row<'_>) -> rusqlite::Result<Result<KeptRequester>> {
    let session: String = row.get(1)?;
    let issue: String = row.get(0)?;
    let bot: Option<String> = row.get(2)?;
    let told: String = row.get(3)?;
    let told_unmerged: bool = row.get(4)?;
    let reported: bool = row.get(5)?;
    Ok(session
        .parse()
        .map_err(Error::storage)
        .map(|session| KeptRequester {
            issue,
            asker: Asker { session, bot },
            told,
            told_unmerged,
            reported,
        }))
}

/// A transaction can see a different set of running chats from the store cache.
/// Keep one directory index for the whole pass, built only on a handoff.
#[derive(Default)]
pub(super) struct Owners<'a> {
    store: Option<&'a Store>,
    projects: Option<&'a Path>,
    dirs: Option<Arc<RunningSessionDirs>>,
    homes: Option<HashMap<String, PathBuf>>,
}

impl<'a> Owners<'a> {
    pub(super) fn cached(store: &'a Store) -> Self {
        Self {
            store: Some(store),
            ..Default::default()
        }
    }

    pub(super) fn holder(
        &mut self,
        db: &rusqlite::Connection,
        original: &Session,
        requester_bot: Option<&str>,
    ) -> Result<Option<SessionId>> {
        if !original.ended {
            return Ok(Some(original.id));
        }
        let Some(home) = self.bot_home(db, original, requester_bot)? else {
            return Ok(None);
        };
        let dirs = match &mut self.dirs {
            Some(dirs) => dirs,
            slot @ None => slot.insert(match self.store {
                Some(store) => store.running_session_dirs()?,
                None => RunningSessionDirs::read(db)?,
            }),
        };
        Ok(dirs.first_at(&home))
    }

    /// Whether a later Home Chat can still take over from `original`: it was
    /// one of a bot that is still there. What nobody will ever hear need not
    /// be kept for them.
    pub(super) fn may_pass_on(
        &self,
        db: &rusqlite::Connection,
        original: &Session,
        requester_bot: Option<&str>,
    ) -> Result<bool> {
        Ok(self.bot_home(db, original, requester_bot)?.is_some())
    }

    /// The home of the bot whose Home Chat `original` was.
    fn bot_home(
        &self,
        db: &rusqlite::Connection,
        original: &Session,
        requester_bot: Option<&str>,
    ) -> Result<Option<PathBuf>> {
        if original.started_as.is_some() {
            return Ok(None);
        }
        let root;
        let projects = match self.projects {
            Some(p) => p,
            None => {
                root = crate::projects::projects_root();
                &root
            }
        };
        let tagged = requester_bot.or(original.home_chat.as_deref());
        if let Some(homes) = &self.homes {
            return Ok(match tagged {
                Some(id) => homes.get(id).cloned(),
                None => homes
                    .values()
                    .find(|home| home.as_path() == original.started_dir())
                    .cloned(),
            });
        }
        let mut bots =
            db.prepare_cached("SELECT id, project FROM bots WHERE ?1 IS NULL OR id = ?1")?;
        let mut rows = bots.query([tagged])?;
        while let Some(row) = rows.next()? {
            let home = tsumugi_model::bot::home(
                projects,
                &row.get::<_, String>(1)?,
                &row.get::<_, String>(0)?,
            );
            if tagged.is_some() || home == original.started_dir() {
                return Ok(Some(home));
            }
        }
        Ok(None)
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Owner {
    Opener,
    Successor,
    Requester,
}

impl Store {
    pub(crate) fn owner_role(&self, target: &Session, caller: SessionId) -> Result<Option<Owner>> {
        let mut owners = Owners::cached(self);
        if let Some(parent) = target.parent
            && owners.holder(&self.connection, &self.known(parent)?, None)? == Some(caller)
        {
            return Ok(Some(if parent == caller {
                Owner::Opener
            } else {
                Owner::Successor
            }));
        }
        if let Some(kept) = self.requester_of_leader(target.id)?
            && self.describe_requester(&kept, &mut owners)?.holder == Some(caller)
        {
            return Ok(Some(Owner::Requester));
        }
        Ok(None)
    }

    /// Project inherited edges onto the rollup only. The recorded tree keeps
    /// the session that actually opened each child.
    pub(crate) fn rollup_records(&self) -> Result<Arc<[Session]>> {
        let mut records = self.session_records()?;
        let parents: HashSet<_> = records
            .iter()
            .filter(|s| !s.ended)
            .filter_map(|s| s.parent)
            .collect();
        let mut owners = Owners::cached(self);
        let mut inherited = HashMap::new();
        for original in records
            .iter()
            .filter(|s| s.ended && parents.contains(&s.id))
        {
            if let Some(holder) = owners.holder(&self.connection, original, None)? {
                inherited.insert(original.id, holder);
            }
        }
        if !inherited.is_empty() {
            for child in Arc::make_mut(&mut records).iter_mut().filter(|s| !s.ended) {
                if let Some(&holder) = child.parent.and_then(|id| inherited.get(&id))
                    && holder != child.id
                {
                    child.parent = Some(holder);
                }
            }
        }
        Ok(records)
    }
}

impl Store {
    /// Keep `asker` as the requester of the task `issue`, told of nothing yet.
    pub(super) fn keep_requester(
        connection: &rusqlite::Connection,
        issue: &str,
        asker: &Asker,
    ) -> Result<()> {
        connection.execute(
            "INSERT INTO task_requesters (issue, session, bot) VALUES (?1, ?2, ?3)
             ON CONFLICT(issue) DO UPDATE SET session = excluded.session, bot = excluded.bot,
                 told = '', told_unmerged = 0, reported = 0",
            params![issue, asker.session.to_string(), asker.bot],
        )?;
        Ok(())
    }

    /// Forget the requester of the task `issue`: it was started again by
    /// someone who is no session's tool.
    pub(super) fn drop_requester(connection: &rusqlite::Connection, issue: &str) -> Result<()> {
        connection.execute("DELETE FROM task_requesters WHERE issue = ?1", [issue])?;
        Ok(())
    }

    /// Every task's requester, by the task's creation.
    pub fn requesters(&self) -> Result<Vec<KeptRequester>> {
        let mut query = self.connection.prepare_cached(&format!(
            "SELECT {COLUMNS} FROM task_requesters r JOIN local_issues i ON i.id = r.issue ORDER BY i.seq"
        ))?;
        query
            .query_map([], read)?
            .map(|row| row?)
            .collect::<Result<Vec<_>>>()
    }

    /// The requester of the task `issue`.
    pub fn requester_of(&self, issue: &str) -> Result<Option<KeptRequester>> {
        self.connection
            .query_row(
                &format!("SELECT {COLUMNS} FROM task_requesters r WHERE r.issue = ?1"),
                [issue],
                read,
            )
            .optional()?
            .transpose()
    }

    /// The requester of the task whose leader is the session `leader`.
    pub fn requester_of_leader(&self, leader: SessionId) -> Result<Option<KeptRequester>> {
        self.connection
            .query_row(
                &format!(
                    "SELECT {COLUMNS} FROM task_requesters r JOIN local_issues i ON i.id = r.issue
                     WHERE i.session = ?1"
                ),
                [leader.to_string()],
                read,
            )
            .optional()?
            .transpose()
    }

    /// Records what the requester of `issue` was told of the task's end.
    pub fn record_told(&mut self, issue: &str, told: &str, unmerged: bool) -> Result<()> {
        self.connection.execute(
            "UPDATE task_requesters SET told = ?2, told_unmerged = ?3 WHERE issue = ?1",
            params![issue, told, unmerged],
        )?;
        Ok(())
    }

    /// Records, once, that the leader of `issue` reported to its requester.
    /// False when it had reported already, or the task has no requester.
    pub fn record_reported(&mut self, issue: &str) -> Result<bool> {
        Ok(self.connection.execute(
            "UPDATE task_requesters SET reported = 1 WHERE issue = ?1 AND reported = 0",
            [issue],
        )? == 1)
    }

    /// Hands `recipient` a notice of the work host's own, sent by no session.
    pub fn notice(&mut self, recipient: SessionId, body: &str) -> Result<MessageId> {
        super::insert_notice(&self.connection, recipient, body)
    }
}

impl Store {
    /// `kept` as clients read it: its name, and the session holding what
    /// reaches it now. The directory index is read once, only for a handoff.
    pub(super) fn describe_requester(
        &self,
        kept: &KeptRequester,
        owners: &mut Owners,
    ) -> Result<Requester> {
        let session = self.session(kept.asker.session)?;
        let bot = kept.asker.bot.as_deref().and_then(|id| self.bot(id).ok());
        let name = match (&bot, &session) {
            (Some(bot), _) => bot.name.clone(),
            (None, Some(session)) => session.name.clone(),
            (None, None) => String::new(),
        };
        let holder = match session {
            Some(original) => {
                owners.holder(&self.connection, &original, kept.asker.bot.as_deref())?
            }
            None => None,
        };
        Ok(Requester {
            session: kept.asker.session,
            bot: kept.asker.bot.clone(),
            name,
            holder,
        })
    }

    /// The requester of every task that has one, by the task's id.
    pub(super) fn described_requesters(
        &self,
        projects: &Path,
    ) -> Result<std::collections::HashMap<String, Requester>> {
        let mut owners = Owners::cached(self);
        owners.projects = Some(projects);
        let mut query = self.connection.prepare_cached(DESCRIBED)?;
        let kept = query
            .query_map([], |row| Ok((read(row)?, row.get::<_, Option<String>>(6)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut result = HashMap::new();
        if kept.is_empty() {
            return Ok(result);
        }
        let records = self.session_records().or_else(|_| {
            // An unrelated damaged session must not make the task list unreadable.
            let mut query = self.connection.prepare_cached(&format!(
                "SELECT {} FROM sessions WHERE id IN (SELECT session FROM task_requesters)",
                super::SESSION_COLUMNS
            ))?;
            query
                .query_map([], super::read_session)?
                .map(|row| row?)
                .collect::<Result<Arc<[Session]>>>()
        })?;
        let sessions: HashMap<_, _> = records.iter().map(|s| (s.id, s)).collect();
        let mut bots = self
            .connection
            .prepare_cached("SELECT id, project FROM bots")?;
        owners.homes = Some(
            bots.query_map([], |row| {
                let id: String = row.get(0)?;
                let project: String = row.get(1)?;
                let home = tsumugi_model::bot::home(projects, &project, &id);
                Ok((id, home))
            })?
            .collect::<rusqlite::Result<_>>()?,
        );
        for (kept, name) in kept {
            let kept = kept?;
            let original = sessions.get(&kept.asker.session).copied();
            let name = name
                .or_else(|| original.map(|s| s.name.clone()))
                .unwrap_or_default();
            let holder = match original {
                Some(s) => owners.holder(&self.connection, s, kept.asker.bot.as_deref())?,
                None => None,
            };
            result.insert(
                kept.issue,
                Requester {
                    session: kept.asker.session,
                    bot: kept.asker.bot,
                    name,
                    holder,
                },
            );
        }
        Ok(result)
    }

    /// The bot whose Home Chat the session `caller` is, with its home filled
    /// in; none for a session that is no bot's Home Chat.
    pub fn bot_of_home_chat(&self, caller: &Session) -> Result<Option<tsumugi_model::bot::Bot>> {
        let projects = crate::projects::projects_root();
        let records = self.sessions()?;
        let cwd = caller.started_in.as_ref().unwrap_or(&caller.cwd);
        for mut project in self.projects()? {
            crate::bots::homed(&mut project, &projects);
            if let Some(bot) = project.bots.into_iter().find(|bot| bot.is_home(cwd))
                && crate::bots::chat::is_home_chat(&bot, &records, caller.id)
            {
                return Ok(Some(bot));
            }
        }
        Ok(None)
    }

    /// The bot the session `caller` runs as: the one it was started as, else
    /// the one that leads the task it is the leader of, else the one whose
    /// Home Chat it is. A bot of an archived project is none.
    pub fn bot_running(&self, caller: &Session) -> Result<Option<tsumugi_model::bot::Bot>> {
        let bot = |id: &str| -> Result<Option<tsumugi_model::bot::Bot>> {
            Ok(self
                .projects()?
                .into_iter()
                .filter(|project| !project.archived)
                .flat_map(|project| project.bots)
                .find(|bot| bot.id == id))
        };
        if let Some(id) = &caller.started_as {
            return bot(id);
        }
        // A leader brought back keeps its code, and its task names the record
        // it was brought back from until after its program has started, or
        // for good once the task is over.
        let same: Vec<SessionId> = self
            .sessions()?
            .iter()
            .filter(|record| record.code == caller.code)
            .map(|record| record.id)
            .chain(std::iter::once(caller.id))
            .collect();
        let led = self
            .local_issue_records()?
            .iter()
            .find(|issue| issue.record.is_some_and(|id| same.contains(&id)))
            .and_then(|issue| issue.bot.clone());
        match led {
            Some(id) => bot(&id),
            None => self.bot_of_home_chat(caller),
        }
    }

    /// Tells the requester of each task that ended, once for each end: that
    /// it is done, failed or cancelled, and that it left worktrees behind.
    /// A requester that has ended is replaced by its bot's current Home
    /// Chat; one that is no bot's is told nothing, and a bot with no Home
    /// Chat running is told when it has one. Returns how many were told.
    pub fn tell_requesters(&mut self) -> Result<usize> {
        let mut told = 0;
        let issues = self.local_issue_records()?;
        let kept = self.requesters()?;
        let by_issue: HashMap<_, _> = kept.iter().map(|r| (&r.issue, r)).collect();
        for issue in issues.iter() {
            let Some(requester) = &issue.requester else {
                continue;
            };
            let Some(kept) = by_issue.get(&issue.id) else {
                continue;
            };
            let end = match issue.state {
                LocalIssueState::Done => "done",
                LocalIssueState::Failed => "failed",
                LocalIssueState::Cancelled => "cancelled",
                _ => {
                    if !kept.told.is_empty() || kept.told_unmerged {
                        self.record_told(&issue.id, "", false)?;
                    }
                    continue;
                }
            };
            let unmerged = issue.is_orphan();
            let ended = kept.told != end;
            let left = unmerged && !kept.told_unmerged;
            if !ended && !left {
                continue;
            }
            let reachable = match requester.holder {
                Some(holder) => Some(holder),
                None if requester.bot.is_none() => {
                    // Nobody to tell, now or later: the task's record holds
                    // what became of it.
                    self.record_told(&issue.id, end, unmerged)?;
                    continue;
                }
                None => None,
            };
            let Some(holder) = reachable else {
                continue;
            };
            if ended {
                self.notice(holder, &ended_notice(issue.number, issue, end))?;
                told += 1;
            }
            if left {
                self.notice(holder, &unmerged_notice(issue.number, issue, end))?;
                told += 1;
            }
            self.record_told(&issue.id, end, unmerged)?;
        }
        Ok(told)
    }

    /// Tells the requester of the task the session `leader` leads how its
    /// work ended, as the leader's own report, once. `holder` is the session
    /// that holds the task's reports.
    pub fn report_for_leader(
        &mut self,
        leader: SessionId,
        outcome: &str,
        summary: &str,
        files: &[String],
    ) -> Result<MessageId> {
        if !matches!(outcome, "succeeded" | "failed") {
            return Err(Error::new(
                Code::Invalid,
                "the outcome is succeeded or failed",
            ));
        }
        let summary = summary.trim();
        if summary.is_empty() {
            return Err(Error::new(Code::Invalid, "the summary is empty"));
        }
        let Some(kept) = self.requester_of_leader(leader)? else {
            return Err(Error::new(
                Code::Refused,
                "no session supervises this one, so there is no one to report to",
            ));
        };
        if kept.reported {
            return Err(Error::new(Code::Refused, "this session already reported"));
        }
        let requester = self.describe_requester(&kept, &mut Owners::cached(self))?;
        let Some(holder) = requester.holder else {
            return Err(Error::new(
                Code::Refused,
                format!("{} has ended and cannot be told", requester.name),
            ));
        };
        let id = super::insert_kind(
            &self.connection,
            leader,
            holder,
            "worker",
            &super::workers::report(outcome, summary, files),
        )?;
        self.record_reported(&kept.issue)?;
        Ok(id)
    }
}

fn title_of(number: u64, issue: &LocalIssue) -> String {
    format!("#{number} {}", issue.title)
}

fn ended_notice(number: u64, issue: &LocalIssue, end: &str) -> String {
    let mut body = format!(
        "task_ended\ntask: {}\nended: {end}\n",
        title_of(number, issue)
    );
    match (end, issue.error.as_deref()) {
        ("failed", Some(why)) => body.push_str(&format!("why: {why}\n")),
        ("failed", None) => body.push_str("why: its leader's session ended without finishing\n"),
        _ => {}
    }
    body.push_str(
        "This notice is the work host's, sent whether or not the task's leader reported. \
         Read the task with `local_issue` for more.\n",
    );
    body
}

fn unmerged_notice(number: u64, issue: &LocalIssue, end: &str) -> String {
    let mut body = format!(
        "task_unmerged\ntask: {}\nended: {end}\nworktrees left behind, whose work would be lost:\n",
        title_of(number, issue)
    );
    for (member, why) in issue.orphaned() {
        body.push_str(&format!(
            "- {} ({}): {why}\n",
            member.alias,
            member.path.display()
        ));
    }
    body.push_str("The task stands as unmerged until the user deals with them.\n");
    body
}

#[cfg(test)]
pub(super) mod tests {
    use std::path::PathBuf;

    use tsumugi_model::{Agent, AgentPermissions, NewLocalIssue, Set, TryAs, profile::ProfileId};

    use super::*;
    use crate::delegation::store::schema::SCHEMA;
    use crate::delegation::store::{NewSession, SCHEMA_VERSION, migrate, schema};
    use crate::settings::Settings;

    fn store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(&dir.path().join("state.sqlite3")).unwrap();
        store.create_project("p1", "EC", "").unwrap();
        store
            .create_bot("b1", "p1", "Reviewer", "", None, None)
            .unwrap();
        (dir, store)
    }

    fn register(store: &mut Store, name: &str, cwd: PathBuf) -> SessionId {
        store
            .register(NewSession {
                parent: None,
                agent: Agent::Claude,
                profile: ProfileId::builtin(Agent::Claude),
                home: None,
                name: name.into(),
                cwd,
                launch: Settings::default(),
                model: None,
                permissions: AgentPermissions::Default,
                started_ms: 1,
                name_given: false,
                code: None,
            })
            .unwrap()
            .0
    }

    /// A session that is no bot's Home Chat.
    fn plain(store: &mut Store, name: &str) -> SessionId {
        register(store, name, "/repo".into())
    }

    /// A Home Chat of the bot `b1`.
    fn home_chat(store: &mut Store, name: &str) -> SessionId {
        let home = tsumugi_model::bot::home(&crate::projects::projects_root(), "p1", "b1");
        register(store, name, home)
    }

    fn asker(session: SessionId, bot: Option<&str>) -> Asker {
        Asker {
            session,
            bot: bot.map(Into::into),
        }
    }

    /// Saves and queues a task of `p1`, and returns its id.
    pub(in crate::delegation::store) fn queue(
        dir: &tempfile::TempDir,
        store: &mut Store,
        asker: Option<&Asker>,
    ) -> String {
        let id = SessionId::new().to_string();
        store
            .add_project_task(
                NewLocalIssue {
                    id: id.clone(),
                    dir: dir.path().to_path_buf(),
                    title: "Review the cart".into(),
                    body: "Check the total".into(),
                    project: Some("p1".into()),
                    priority: Default::default(),
                    after: Vec::new(),
                    bot: None,
                },
                TryAs::default(),
                TryAs::default(),
                asker,
            )
            .unwrap();
        id
    }

    fn end(store: &Store, id: &str, state: &str) {
        store
            .connection
            .execute(
                "UPDATE local_issues SET state = ?2 WHERE id = ?1",
                params![id, state],
            )
            .unwrap();
    }

    fn leave_worktree(store: &Store, id: &str) {
        store
            .connection
            .execute(
                "INSERT INTO task_members (issue, alias, path, branch, ready, kept)
                 VALUES (?1, 'api', '/task/api', 'tsumugi/task', 1, '2 changed files')",
                [id],
            )
            .unwrap();
    }

    fn inbox(store: &mut Store, session: SessionId) -> Vec<String> {
        let mut bodies = Vec::new();
        while let Some(message) = store.next_undelivered(session).unwrap() {
            store.delivered(message.id).unwrap();
            bodies.push(message.body);
        }
        bodies
    }

    fn requester(store: &Store, id: &str) -> Option<Requester> {
        store.local_issue_named(id).unwrap().1.requester
    }

    #[test]
    fn only_an_unreadable_requester_blocks_the_issue_list() {
        let (dir, mut store) = store();
        let owner = plain(&mut store, "owner");
        let other = plain(&mut store, "other");
        let id = queue(&dir, &mut store, Some(&asker(owner, None)));
        let damage = |session: SessionId| {
            store
                .connection
                .execute(
                    "UPDATE sessions SET agent = 'unknown' WHERE id = ?1",
                    [session.to_string()],
                )
                .unwrap();
        };
        damage(other);
        assert_eq!(requester(&store, &id).unwrap().name, "owner");
        damage(owner);
        assert!(store.local_issues().is_err());
    }

    #[test]
    fn issue_batches_keep_task_and_notice_order() {
        use super::super::{attempts, issues, projects};
        for count in [5, 40] {
            let (dir, mut store) = store();
            let owner = home_chat(&mut store, "owner");
            let mut ids = Vec::new();
            for _ in 0..count {
                let id = queue(&dir, &mut store, Some(&asker(owner, Some("b1"))));
                store
                    .begin_attempts(&id, &[TryAs::default(), TryAs::default()], "main")
                    .unwrap();
                store
                    .claim_task_member(&id, "api", dir.path(), "branch")
                    .unwrap();
                end(&store, &id, "done");
                ids.push(id);
            }
            store.connection.flush_prepared_statement_cache();
            let issues = store.local_issues().unwrap();
            assert_eq!(issues.len(), count);
            let sessions = format!(
                "SELECT {} FROM sessions ORDER BY rowid",
                super::super::SESSION_COLUMNS
            );
            for sql in [
                issues::ALL_ISSUES,
                sessions.as_str(),
                "SELECT id, project FROM bots",
                attempts::ALL_ATTEMPTS,
                projects::ALL_TASK_MEMBERS,
                DESCRIBED,
            ] {
                assert_eq!(
                    store
                        .connection
                        .prepare_cached(sql)
                        .unwrap()
                        .get_status(rusqlite::StatementStatus::Run),
                    1
                );
            }
            for (issue, id) in issues.iter().zip(ids) {
                assert_eq!(issue.id, id);
                assert_eq!(issue.members, store.task_members(&id).unwrap());
                assert_eq!(issue.attempts, store.attempts_of(&id).unwrap());
                assert_eq!(issue.requester.as_ref().unwrap().name, "Reviewer");
            }
            assert_eq!(store.tell_requesters().unwrap(), count);
            assert_eq!(store.tell_requesters().unwrap(), 0);
            let messages = inbox(&mut store, owner);
            assert_eq!(messages.len(), count);
            for (message, issue) in messages.iter().zip(issues) {
                assert_eq!(*message, ended_notice(issue.number, &issue, "done"));
            }
        }
    }

    #[test]
    fn a_leader_brought_back_runs_as_its_tasks_bot_before_the_task_names_it() {
        let (_dir, mut store) = store();
        let old = plain(&mut store, "leader");
        let code = store.known(old).unwrap().code;
        let task = SessionId::new().to_string();
        store
            .add_project_task(
                NewLocalIssue {
                    dir: "/repo".into(),
                    id: task.clone(),
                    title: "T".into(),
                    body: "B".into(),
                    project: Some("p1".into()),
                    priority: Default::default(),
                    after: Vec::new(),
                    bot: Some("b1".into()),
                },
                TryAs::default(),
                TryAs::default(),
                None,
            )
            .unwrap();
        store
            .connection
            .execute(
                "UPDATE local_issues SET state = 'running', session = ?1 WHERE id = ?2",
                [old.to_string(), task],
            )
            .unwrap();
        let runs = |store: &Store, id| {
            let caller = store.known(id).unwrap();
            store.bot_running(&caller).unwrap().map(|bot| bot.id)
        };
        assert_eq!(runs(&store, old), Some("b1".into()));

        let back = store
            .register(NewSession {
                code: Some(code),
                ..crate::delegation::store::tests::new(None, "leader")
            })
            .unwrap()
            .0;
        assert_eq!(runs(&store, back), Some("b1".into()));
        let other = plain(&mut store, "other");
        assert_eq!(runs(&store, other), None);
    }

    #[test]
    fn home_handoff_follows_the_ended_flag_for_tagged_chats_at_rest() {
        for sleeping in [true, false] {
            let (_dir, mut store) = store();
            let old = plain(&mut store, "tagged");
            store
                .connection
                .execute(
                    "UPDATE sessions SET home_chat='b1' WHERE id=?1",
                    [old.to_string()],
                )
                .unwrap();
            let child = store
                .register(crate::delegation::store::tests::new(Some(old), "child"))
                .unwrap()
                .0;
            store.supervise(child).unwrap();
            if sleeping {
                store.hibernate(old).unwrap();
            } else {
                store.exit(old, None).unwrap();
            }
            let worker = home_chat(&mut store, "worker at home");
            store
                .connection
                .execute(
                    "UPDATE sessions SET started_as='b1' WHERE id=?1",
                    [worker.to_string()],
                )
                .unwrap();
            assert!(store.question_recipient(child).is_err());
            let current = home_chat(&mut store, "current");
            assert_eq!(store.question_recipient(child).unwrap().id, current);
        }
    }

    #[test]
    fn home_handoff_retries_a_stop_then_routes_questions_and_reports() {
        use tsumugi_model::State;
        let (_dir, mut store) = store();
        let old = home_chat(&mut store, "old");
        let child = store
            .register(crate::delegation::store::tests::new(Some(old), "child"))
            .unwrap()
            .0;
        store.supervise(child).unwrap();
        let follow = |store: &mut Store, state| {
            let mut shown = tsumugi_model::testing::session("child")
                .state(state)
                .build();
            shown.delegation = Some(child);
            store.follow_workers(&[shown], &Default::default()).unwrap();
        };
        follow(&mut store, State::Working);
        store.end(old).unwrap();
        follow(&mut store, State::Idle);
        assert!(store.question_recipient(child).is_err());
        assert!(store.report_done(child, "succeeded", "done", &[]).is_err());
        let current = home_chat(&mut store, "current");
        assert!(store.has_working_workers(current).unwrap());
        follow(&mut store, State::Idle);
        follow(&mut store, State::Idle);
        assert_eq!(inbox(&mut store, current).len(), 1);
        store.ask_opener(child, "Ready?", &[], None).unwrap();
        store.report_done(child, "succeeded", "done", &[]).unwrap();
        let messages = inbox(&mut store, current);
        assert!(messages[0].contains("Ready?"));
        assert!(messages[1].contains("worker_done"));
        assert!(!store.has_working_workers(current).unwrap());
    }

    #[test]
    fn a_stop_nobody_can_take_over_is_settled_and_not_tried_for_ever() {
        let (_dir, mut store) = store();
        for (opener, kept) in [
            (plain(&mut store, "no bot's"), false),
            (home_chat(&mut store, "a bot's"), true),
        ] {
            let child = store
                .register(crate::delegation::store::tests::new(Some(opener), "child"))
                .unwrap()
                .0;
            store.supervise(child).unwrap();
            store.end(opener).unwrap();
            store.end(child).unwrap();
            store.follow_workers(&[], &Default::default()).unwrap();
            let event = crate::delegation::store::workers::event_of(&store.connection, child);
            assert_eq!(event.unwrap().as_deref() != Some("ended"), kept);
        }
    }

    #[test]
    fn home_handoff_requires_an_ended_chat_and_excludes_workers_started_as_a_bot() {
        let (_dir, mut store) = store();
        let old = home_chat(&mut store, "old");
        let current = home_chat(&mut store, "current");
        let child = store
            .register(crate::delegation::store::tests::new(Some(old), "child"))
            .unwrap()
            .0;
        store.supervise(child).unwrap();
        assert_eq!(store.question_recipient(child).unwrap().id, old);
        assert!(!store.has_working_workers(current).unwrap());
        store
            .connection
            .execute(
                "UPDATE sessions SET started_as='b1' WHERE id=?1",
                [old.to_string()],
            )
            .unwrap();
        store.end(old).unwrap();
        assert!(store.question_recipient(child).is_err());
        assert!(!store.has_working_workers(current).unwrap());
    }

    #[test]
    fn a_task_an_agent_queues_remembers_the_session_and_its_bot_and_is_listed_with_them() {
        let (dir, mut store) = store();
        let chat = home_chat(&mut store, "Home Chat");
        let other = plain(&mut store, "Other");

        let by_bot = queue(&dir, &mut store, Some(&asker(chat, Some("b1"))));
        let by_session = queue(&dir, &mut store, Some(&asker(other, None)));

        assert_eq!(
            requester(&store, &by_bot),
            Some(Requester {
                session: chat,
                bot: Some("b1".into()),
                name: "Reviewer".into(),
                holder: Some(chat),
            })
        );
        assert_eq!(
            requester(&store, &by_session),
            Some(Requester {
                session: other,
                bot: None,
                name: "Other".into(),
                holder: Some(other),
            })
        );
        let listed = store.local_issues().unwrap();
        assert_eq!(listed.iter().filter(|i| i.requester.is_some()).count(), 2);
    }

    #[test]
    fn a_task_the_user_starts_or_starts_again_has_no_requester_and_sends_nothing() {
        let (dir, mut store) = store();
        let chat = plain(&mut store, "Asker");
        let by_user = queue(&dir, &mut store, None);
        end(&store, &by_user, "done");
        assert_eq!(requester(&store, &by_user), None);
        assert_eq!(store.tell_requesters().unwrap(), 0);

        let asked = queue(&dir, &mut store, Some(&asker(chat, None)));
        end(&store, &asked, "failed");
        assert!(requester(&store, &asked).is_some());
        // The user retries it from a window.
        store
            .start_local_issue_as(
                &asked,
                true,
                TryAs::default(),
                TryAs::default(),
                Set::Keep,
                None,
            )
            .unwrap();
        assert_eq!(requester(&store, &asked), None);
        end(&store, &asked, "done");
        assert_eq!(store.tell_requesters().unwrap(), 0);
        assert!(inbox(&mut store, chat).is_empty());
    }

    #[test]
    fn a_requester_is_told_once_of_each_way_a_task_ends() {
        for (state, word) in [
            ("done", "done"),
            ("failed", "failed"),
            ("cancelled", "cancelled"),
        ] {
            let (dir, mut store) = store();
            let chat = plain(&mut store, "Asker");
            let id = queue(&dir, &mut store, Some(&asker(chat, None)));

            assert_eq!(store.tell_requesters().unwrap(), 0, "{state}");
            assert!(inbox(&mut store, chat).is_empty());
            end(&store, &id, "running");
            assert_eq!(store.tell_requesters().unwrap(), 0);
            end(&store, &id, state);
            assert_eq!(store.tell_requesters().unwrap(), 1, "{state}");
            assert_eq!(store.tell_requesters().unwrap(), 0, "once, {state}");

            let told = inbox(&mut store, chat);
            assert_eq!(told.len(), 1);
            assert!(told[0].starts_with("task_ended\n"), "{told:?}");
            assert!(told[0].contains("#1 Review the cart"), "{told:?}");
            assert!(told[0].contains(&format!("ended: {word}\n")), "{told:?}");
        }
    }

    #[test]
    fn a_task_that_failed_says_why_to_its_requester() {
        let (dir, mut store) = store();
        let chat = plain(&mut store, "Asker");
        let id = queue(&dir, &mut store, Some(&asker(chat, None)));
        store.begin_local_issue(&id).unwrap();
        store.fail_local_issue(&id, "the leader crashed").unwrap();

        store.tell_requesters().unwrap();

        let told = inbox(&mut store, chat);
        assert!(told[0].contains("why: the leader crashed"), "{told:?}");
    }

    #[test]
    fn a_task_started_again_and_ended_again_is_told_again() {
        let (dir, mut store) = store();
        let chat = plain(&mut store, "Asker");
        let id = queue(&dir, &mut store, Some(&asker(chat, None)));
        end(&store, &id, "failed");
        store.tell_requesters().unwrap();
        // It is queued again by the same session, which is told again.
        store
            .start_local_issue_as(
                &id,
                true,
                TryAs::default(),
                TryAs::default(),
                Set::Keep,
                Some(&asker(chat, None)),
            )
            .unwrap();
        assert_eq!(store.tell_requesters().unwrap(), 0);
        end(&store, &id, "failed");

        assert_eq!(store.tell_requesters().unwrap(), 1);
        assert_eq!(inbox(&mut store, chat).len(), 2);
    }

    #[test]
    fn a_task_that_ends_with_a_worktree_left_behind_is_told_as_unmerged_once_more() {
        let (dir, mut store) = store();
        let chat = plain(&mut store, "Asker");
        let id = queue(&dir, &mut store, Some(&asker(chat, None)));
        leave_worktree(&store, &id);
        end(&store, &id, "done");

        assert_eq!(store.tell_requesters().unwrap(), 2);
        assert_eq!(store.tell_requesters().unwrap(), 0);

        let told = inbox(&mut store, chat);
        assert!(told[0].starts_with("task_ended\n"), "{told:?}");
        assert!(told[1].starts_with("task_unmerged\n"), "{told:?}");
        assert!(
            told[1].contains("api (/task/api): 2 changed files"),
            "{told:?}"
        );
    }

    #[test]
    fn a_requester_that_ended_is_replaced_by_the_current_home_chat_of_its_bot() {
        let (dir, mut store) = store();
        let old = home_chat(&mut store, "Old Home Chat");
        let id = queue(&dir, &mut store, Some(&asker(old, Some("b1"))));
        store.end(old).unwrap();
        let new = home_chat(&mut store, "New Home Chat");

        assert_eq!(requester(&store, &id).unwrap().holder, Some(new));
        end(&store, &id, "done");
        assert_eq!(store.tell_requesters().unwrap(), 1);

        assert!(inbox(&mut store, old).is_empty());
        assert_eq!(inbox(&mut store, new).len(), 1);
    }

    #[test]
    fn a_bot_with_no_home_chat_running_is_told_when_it_has_one() {
        let (dir, mut store) = store();
        let old = home_chat(&mut store, "Old Home Chat");
        let id = queue(&dir, &mut store, Some(&asker(old, Some("b1"))));
        store.end(old).unwrap();
        end(&store, &id, "failed");

        assert_eq!(requester(&store, &id).unwrap().holder, None);
        assert_eq!(store.tell_requesters().unwrap(), 0);
        let new = home_chat(&mut store, "New Home Chat");
        assert_eq!(store.tell_requesters().unwrap(), 1);
        assert_eq!(inbox(&mut store, new).len(), 1);
    }

    #[test]
    fn a_requester_that_ended_and_is_no_bots_is_told_nothing_and_stays_named_by_the_task() {
        let (dir, mut store) = store();
        let session = plain(&mut store, "Asker");
        let id = queue(&dir, &mut store, Some(&asker(session, None)));
        store.end(session).unwrap();
        end(&store, &id, "done");

        assert_eq!(store.tell_requesters().unwrap(), 0);

        assert!(inbox(&mut store, session).is_empty());
        let kept = requester(&store, &id).unwrap();
        assert_eq!(
            (kept.session, kept.name.as_str(), kept.holder),
            (session, "Asker", None)
        );
    }

    #[test]
    fn the_leader_reports_to_the_requester_once() {
        let (dir, mut store) = store();
        let chat = plain(&mut store, "Asker");
        let leader = plain(&mut store, "Leader");
        let id = queue(&dir, &mut store, Some(&asker(chat, None)));
        store.begin_local_issue(&id).unwrap();
        store.attach_local_issue(&id, leader).unwrap();

        store
            .report_done(leader, "succeeded", "Merged", &["a.rs".into()])
            .unwrap();
        let again = store.report_done(leader, "succeeded", "Merged", &[]);

        assert_eq!(again.unwrap_err().code, Code::Refused);
        let told = inbox(&mut store, chat);
        assert_eq!(told.len(), 1);
        assert!(
            told[0].starts_with("worker_done\noutcome: succeeded\n"),
            "{told:?}"
        );
        assert!(told[0].contains("- a.rs"), "{told:?}");
    }

    #[test]
    fn the_leader_of_a_task_nobody_requested_has_no_one_to_report_to() {
        let (dir, mut store) = store();
        let leader = plain(&mut store, "Leader");
        let id = queue(&dir, &mut store, None);
        store.begin_local_issue(&id).unwrap();
        store.attach_local_issue(&id, leader).unwrap();

        let refused = store.report_done(leader, "succeeded", "Merged", &[]);

        assert_eq!(refused.unwrap_err().code, Code::Refused);
    }

    #[test]
    fn the_leader_reports_to_the_bots_current_home_chat_when_the_requester_ended() {
        let (dir, mut store) = store();
        let old = home_chat(&mut store, "Old Home Chat");
        let leader = plain(&mut store, "Leader");
        let id = queue(&dir, &mut store, Some(&asker(old, Some("b1"))));
        store.begin_local_issue(&id).unwrap();
        store.attach_local_issue(&id, leader).unwrap();
        store.end(old).unwrap();
        let new = home_chat(&mut store, "New Home Chat");

        store.report_done(leader, "failed", "Gave up", &[]).unwrap();

        assert_eq!(inbox(&mut store, new).len(), 1);
    }

    #[test]
    fn a_requester_that_ended_and_is_no_bots_cannot_be_reported_to() {
        let (dir, mut store) = store();
        let session = plain(&mut store, "Asker");
        let leader = plain(&mut store, "Leader");
        let id = queue(&dir, &mut store, Some(&asker(session, None)));
        store.begin_local_issue(&id).unwrap();
        store.attach_local_issue(&id, leader).unwrap();
        store.end(session).unwrap();

        let refused = store.report_done(leader, "succeeded", "Done", &[]);

        assert!(refused.unwrap_err().message.contains("has ended"));
    }

    /// A task queued by `asker`, begun and led by a new session.
    fn led(dir: &tempfile::TempDir, store: &mut Store, asker: Option<&Asker>) -> SessionId {
        let leader = plain(store, "Leader");
        let id = queue(dir, store, asker);
        store.begin_local_issue(&id).unwrap();
        store.attach_local_issue(&id, leader).unwrap();
        leader
    }

    #[test]
    fn the_leader_asks_the_requester_with_the_task_and_may_still_report_afterwards() {
        let (dir, mut store) = store();
        let chat = plain(&mut store, "Asker");
        let leader = led(&dir, &mut store, Some(&asker(chat, None)));
        let code = store.known(leader).unwrap().code;

        store
            .ask_opener(leader, "Merge now?", &["yes".into(), "no".into()], None)
            .unwrap();
        store
            .ask_opener(leader, "And the docs?", &[], None)
            .unwrap();
        store
            .report_done(leader, "succeeded", "Merged", &[])
            .unwrap();

        let told = inbox(&mut store, chat);
        assert_eq!(told.len(), 3);
        assert!(told[0].starts_with("worker_question\n"), "{told:?}");
        assert!(told[0].contains("task: #1 Review the cart"), "{}", told[0]);
        assert!(
            told[0].contains(&format!("from: Leader ({code})")),
            "{}",
            told[0]
        );
        assert!(told[0].contains("question: Merge now?"), "{}", told[0]);
        assert!(told[0].contains("- yes\n- no"), "{}", told[0]);
        assert!(told[2].starts_with("worker_done\n"), "{told:?}");
    }

    #[test]
    fn the_leader_s_question_follows_the_requester_bot_to_its_current_home_chat() {
        let (dir, mut store) = store();
        let old = home_chat(&mut store, "Old Home Chat");
        let leader = led(&dir, &mut store, Some(&asker(old, Some("b1"))));
        store.end(old).unwrap();
        let new = home_chat(&mut store, "New Home Chat");

        let (_, to) = store.ask_opener(leader, "Which?", &[], None).unwrap();

        assert_eq!(to.id, new);
        assert_eq!(inbox(&mut store, new).len(), 1);
        assert!(inbox(&mut store, old).is_empty());
    }

    #[test]
    fn the_leader_asks_the_session_it_is_given_in_place_of_the_one_that_sleeps() {
        let (dir, mut store) = store();
        let chat = plain(&mut store, "Asker");
        let woken = plain(&mut store, "Woken");
        let leader = led(&dir, &mut store, Some(&asker(chat, None)));

        store
            .ask_opener(leader, "Which?", &[], Some(woken))
            .unwrap();

        assert_eq!(inbox(&mut store, woken).len(), 1);
        assert!(inbox(&mut store, chat).is_empty());
    }

    #[test]
    fn a_leader_whose_requester_ended_with_no_home_chat_or_who_has_none_is_told_to_ask_the_user() {
        let (dir, mut store) = store();
        let ended = plain(&mut store, "Asker");
        let by_session = led(&dir, &mut store, Some(&asker(ended, None)));
        store.end(ended).unwrap();
        let bot = home_chat(&mut store, "Home Chat");
        let by_bot = led(&dir, &mut store, Some(&asker(bot, Some("b1"))));
        store.end(bot).unwrap();
        let nobody = led(&dir, &mut store, None);

        for leader in [by_session, by_bot, nobody] {
            let refused = store.ask_opener(leader, "Which?", &[], None).unwrap_err();
            assert_eq!(refused.code, Code::Refused);
            assert!(
                refused.message.contains("ask the user"),
                "{}",
                refused.message
            );
        }
    }

    #[test]
    fn a_database_of_version_34_gains_requesters_and_keeps_its_tasks() {
        let mut db = rusqlite::Connection::open_in_memory().unwrap();
        db.pragma_update(None, "foreign_keys", true).unwrap();
        db.execute_batch(SCHEMA).unwrap();
        db.pragma_update(None, "user_version", 1).unwrap();
        migrate(&mut db).unwrap();
        // What a database made before requesters holds.
        db.execute_batch("DROP TABLE task_requesters;").unwrap();
        db.pragma_update(None, "user_version", 34).unwrap();
        db.execute_batch(
            "INSERT INTO local_issues (id, dir, title, body, state)
                 VALUES ('task', '/repo', 'Task', '', 'done');",
        )
        .unwrap();

        migrate(&mut db).unwrap();

        assert_eq!(schema(&db).unwrap(), SCHEMA_VERSION);
        assert!(
            db.prepare(
                "SELECT issue, session, bot, told, told_unmerged, reported FROM task_requesters"
            )
            .is_ok()
        );
        let title: String = db
            .query_row(
                "SELECT title FROM local_issues WHERE id = 'task'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(title, "Task");
        // Replayed over a database that has the table, it changes nothing.
        db.pragma_update(None, "user_version", 34).unwrap();
        migrate(&mut db).unwrap();
        assert_eq!(schema(&db).unwrap(), SCHEMA_VERSION);
    }
    #[test]
    fn the_leader_of_a_task_and_a_session_working_an_issue_answer_with_their_timeline() {
        let (dir, mut store) = store();
        let chat = plain(&mut store, "Asker");
        let leader = plain(&mut store, "Leader");
        let id = queue(&dir, &mut store, Some(&asker(chat, None)));
        assert!(!store.answers_with_timeline(leader).unwrap(), "not started");
        store.begin_local_issue(&id).unwrap();
        store.attach_local_issue(&id, leader).unwrap();
        assert!(store.answers_with_timeline(leader).unwrap());
        assert!(!store.answers_with_timeline(chat).unwrap(), "the requester");

        store
            .report_done(leader, "succeeded", "Merged", &[])
            .unwrap();

        assert!(!store.answers_with_timeline(leader).unwrap(), "it reported");
    }

    #[test]
    fn the_session_of_an_issue_nobody_requested_answers_with_its_timeline_while_it_works() {
        let (dir, mut store) = store();
        let session = plain(&mut store, "Worker");
        let id = queue(&dir, &mut store, None);
        store.begin_local_issue(&id).unwrap();
        store.attach_local_issue(&id, session).unwrap();
        assert!(store.answers_with_timeline(session).unwrap());

        end(&store, &id, "done");

        assert!(!store.answers_with_timeline(session).unwrap());
    }
}
