use super::*;

// A restart loses every in-flight launch. A slow setup keeps its claim
// until the last copy of Recorded goes away.
static STARTS: LazyLock<Mutex<std::collections::HashSet<SessionId>>> =
    LazyLock::new(Default::default);

#[derive(Debug)]
pub(crate) struct LaunchClaim(SessionId);

impl Drop for LaunchClaim {
    fn drop(&mut self) {
        STARTS.lock().unwrap().remove(&self.0);
    }
}

/// Launch attributes kept for a restart. Access is resolved again at launch.
#[derive(Default)]
pub(crate) struct LaunchAttributes {
    pub inherits_transcript: bool,
    pub home_chat: Option<String>,
    pub started_as: Option<String>,
    pub effort: Option<String>,
}

/// What the window or the work host knows of a session before its program starts.
#[derive(Debug, Clone)]
pub struct NewSession {
    pub parent: Option<SessionId>,
    pub agent: Agent,
    pub profile: ProfileId,
    pub home: Option<PathBuf>,
    pub name: String,
    pub cwd: PathBuf,
    pub launch: Settings,
    /// The model asked for, none for the profile's own.
    pub model: Option<String>,
    pub permissions: AgentPermissions,
    pub started_ms: u64,
    /// Whether a person gave its name, which its agent then never changes.
    pub name_given: bool,
    /// The code it had before, when it is brought back or resumes a
    /// conversation; none to be given a code no session has had.
    pub code: Option<SessionCode>,
}

/// A note both sessions list, which is how the user sees who ended `id`,
/// beside the tree showing it ended. It is no message to answer, so neither
/// that `id` has ended nor how much was exchanged refuses it.
fn end_with_note(
    connection: &Connection,
    opener: SessionId,
    id: SessionId,
    note: &str,
) -> Result<()> {
    let message = insert_kind(connection, opener, id, "message", note)?;
    connection.execute(
        "UPDATE messages SET delivered = 1 WHERE id = ?1",
        [message.to_string()],
    )?;
    connection.execute(
        "UPDATE sessions SET ended = 1 WHERE id = ?1",
        [id.to_string()],
    )?;
    Ok(())
}

impl Store {
    /// Records a session and returns the identity and credential it acts with.
    pub fn register(&mut self, new: NewSession) -> Result<(SessionId, String)> {
        self.register_with_limits(new, Limits::default())
    }

    pub fn register_with_limits(
        &mut self,
        new: NewSession,
        limits: Limits,
    ) -> Result<(SessionId, String)> {
        self.register_launch(new, limits, None, None, LaunchAttributes::default())
            .map(|(id, token, _)| (id, token))
    }

    pub(crate) fn register_launch(
        &mut self,
        new: NewSession,
        limits: Limits,
        issue: Option<&str>,
        attempt: Option<u32>,
        attributes: LaunchAttributes,
    ) -> Result<(SessionId, String, Arc<LaunchClaim>)> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if let Some(parent) = new.parent
            && session(&transaction, parent)?
                .ok_or_else(|| Error::new(Code::NotFound, "the opening session is unknown"))?
                .ended
        {
            return Err(Error::new(Code::Refused, "the opening session has ended"));
        }
        let code = match new.code {
            Some(code) => code,
            None => draw_code(&transaction, SessionCode::random)?,
        };
        let id = SessionId::new();
        let token = format!("{}{}", SessionId::new(), SessionId::new());
        transaction.execute(
            "INSERT INTO sessions (id, token, parent, agent, profile, home, name, cwd, launch, readiness, started_ms, model, permissions, name_given, code, home_chat, started_as, effort)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)",
            params![
                id.to_string(),
                token,
                new.parent.map(|parent| parent.to_string()),
                new.agent.key(),
                new.profile.as_str(),
                new.home.as_ref().map(|home| home.to_string_lossy().into_owned()),
                new.name,
                new.cwd.to_string_lossy(),
                serde_json::to_string(&new.launch).map_err(Error::storage)?,
                Readiness::Starting.key(),
                new.started_ms as i64,
                new.model,
                serde_json::to_string(&new.permissions).map_err(Error::storage)?,
                new.name_given,
                code.as_str(),
                attributes.home_chat,
                attributes.started_as,
                attributes.effort,
            ],
        )?;
        history::begin(&transaction, id, issue, attributes.inherits_transcript)?;
        match (issue, attempt) {
            (Some(issue), Some(number)) => {
                Self::attach_attempt_in(&transaction, issue, number, id)?
            }
            (Some(issue), None) => Self::attach_local_issue_in(&transaction, issue, id)?,
            (None, _) => {}
        }
        if !limits.is_empty() {
            budget::save(&transaction, id, &Budget::new(limits))?;
        }
        // Publish the claim before another connection can see the row.
        let claim = Arc::new(LaunchClaim(id));
        STARTS.lock().unwrap().insert(id);
        transaction.commit()?;
        Ok((id, token, claim))
    }

    pub fn authenticate(&self, token: &str) -> Result<SessionId> {
        self.connection
            .query_row(
                "SELECT id FROM sessions WHERE token = ?1 AND ended = 0",
                [token],
                |row| row.get::<_, String>(0),
            )
            .optional()?
            .and_then(|id| id.parse().ok())
            .ok_or_else(|| Error::new(Code::Refused, super::protocol::UNKNOWN_CREDENTIAL))
    }

    pub fn session(&self, id: SessionId) -> Result<Option<Session>> {
        session(&self.connection, id)
    }

    /// The session recorded as `id`, refusing one that never was.
    pub fn known(&self, id: SessionId) -> Result<Session> {
        known(&self.connection, id)
    }

    /// Reap abandoned launches on the first host read and each watch tick.
    pub(in crate::delegation) fn watched_records(&mut self) -> Result<Arc<[Session]>> {
        let records = self.session_records()?;
        fn unattached(s: &Session) -> bool {
            !s.ended
                && s.terminal.is_none()
                && s.readiness == Readiness::Starting
                && !s.interrupted
                && s.rest.is_none()
        }
        let mut changed = false;
        for record in records.iter().filter(|s| unattached(s)) {
            if !STARTS.lock().unwrap().contains(&record.id) {
                // Attachment can commit and release its claim after the snapshot.
                self.end_if(record.id, unattached)?;
                changed = true;
            }
        }
        if changed {
            self.session_records()
        } else {
            Ok(records)
        }
    }

    /// Every session, ended ones included, in the order they were registered.
    pub fn sessions(&self) -> Result<Vec<Session>> {
        Ok(self.session_records()?.to_vec())
    }

    /// The shared list of records, in registration order, while they stand.
    pub(crate) fn session_records(&self) -> Result<Arc<[Session]>> {
        self.read_cached(&self.sessions_cache, (), || {
            let mut statement = self.connection.prepare_cached(&format!(
                "SELECT {SESSION_COLUMNS} FROM sessions ORDER BY rowid"
            ))?;
            let rows = statement.query_map([], read_session)?;
            rows.map(|row| row.map_err(Error::from).and_then(|row| row))
                .collect::<Result<_>>()
        })
    }

    /// A code `draw` gives that no session has had.
    pub fn draw_code(&self, draw: impl FnMut() -> SessionCode) -> Result<SessionCode> {
        draw_code(&self.connection, draw)
    }

    /// The record standing for the session with `code` now: the newest one
    /// holding it, since one brought back or resumed takes on the code.
    pub fn by_code(&self, code: &SessionCode) -> Result<Option<Session>> {
        self.connection
            .query_row(
                &format!(
                    "SELECT {SESSION_COLUMNS} FROM sessions WHERE code = ?1 ORDER BY rowid DESC LIMIT 1"
                ),
                [code.as_str()],
                read_session,
            )
            .optional()?
            .transpose()
    }

    /// The code of the session that last held `conversation`, for a session
    /// that resumes it.
    pub fn code_of_conversation(&self, conversation: &str) -> Result<Option<SessionCode>> {
        self.connection
            .query_row(
                "SELECT code FROM sessions WHERE conversation = ?1 ORDER BY rowid DESC LIMIT 1",
                [conversation],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()?
            .flatten()
            .map(|code| code.parse().map_err(Error::storage))
            .transpose()
    }

    /// The settings `id` was launched with, which its later deliveries follow.
    pub fn launch(&self, id: SessionId) -> Result<Option<Settings>> {
        self.connection
            .query_row(
                "SELECT launch FROM sessions WHERE id = ?1",
                [id.to_string()],
                |row| row.get::<_, String>(0),
            )
            .optional()?
            .map(|launch| serde_json::from_str(&launch).map_err(Error::storage))
            .transpose()
    }

    /// Records the terminal `id` runs in, and the terminal host that holds it.
    pub fn attach(
        &mut self,
        id: SessionId,
        terminal: u128,
        generation: Option<String>,
    ) -> Result<()> {
        let changed = self.connection.execute(
            "UPDATE sessions SET terminal = ?2, generation = ?3 WHERE id = ?1 AND ended = 0",
            params![id.to_string(), crate::sessions::hex(terminal), generation],
        )?;
        if changed == 0 {
            return Err(Error::new(Code::NotFound, "the session is unknown"));
        }
        Ok(())
    }

    /// Records that the agent of `id` works in `dir` now; `dir` being the
    /// directory it started in puts it back there.
    pub fn move_to(&mut self, id: SessionId, dir: &Path) -> Result<()> {
        let started: Option<String> = self
            .connection
            .query_row(
                "SELECT cwd FROM sessions WHERE id = ?1",
                [id.to_string()],
                |row| row.get(0),
            )
            .optional()?;
        let started =
            started.ok_or_else(|| Error::new(Code::NotFound, "the session is unknown"))?;
        if Path::new(&started) == dir {
            self.connection
                .execute("DELETE FROM moves WHERE session = ?1", [id.to_string()])?;
        } else {
            self.connection.execute(
                "INSERT OR REPLACE INTO moves (session, dir) VALUES (?1, ?2)",
                params![id.to_string(), dir.to_string_lossy()],
            )?;
        }
        Ok(())
    }

    /// Names `id` anew, as given by a person or not.
    pub fn rename(&mut self, id: SessionId, name: &str, given: bool) -> Result<()> {
        let changed = self.connection.execute(
            "UPDATE sessions SET name = ?2, name_given = ?3 WHERE id = ?1",
            params![id.to_string(), name, given],
        )?;
        if changed == 0 {
            return Err(Error::new(Code::NotFound, "the session is unknown"));
        }
        Ok(())
    }

    /// Lets the agent of `id` name it again: the name it has is kept, as one
    /// no person gave.
    pub fn hand_back_name(&mut self, id: SessionId) -> Result<()> {
        let changed = self.connection.execute(
            "UPDATE sessions SET name_given = 0 WHERE id = ?1",
            params![id.to_string()],
        )?;
        if changed == 0 {
            return Err(Error::new(Code::NotFound, "the session is unknown"));
        }
        Ok(())
    }

    pub fn learn_conversation(&mut self, id: SessionId, conversation: &str) -> Result<()> {
        self.update(
            id,
            "UPDATE sessions SET conversation = ?2 WHERE id = ?1",
            conversation.to_owned(),
        )
    }

    /// Records how `id` stands while it starts, and returns whether that changed.
    pub fn set_readiness(&mut self, id: SessionId, readiness: Readiness) -> Result<bool> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let current = known(&transaction, id)?;
        if current.readiness == readiness || current.ended {
            return Ok(false);
        }
        transaction.execute(
            "UPDATE sessions SET readiness = ?2 WHERE id = ?1",
            params![id.to_string(), readiness.key()],
        )?;
        transaction.commit()?;
        Ok(true)
    }

    /// A terminal attached since the opener looked must be stopped normally.
    pub fn close_before_terminal(
        &mut self,
        opener: SessionId,
        id: SessionId,
        note: &str,
    ) -> Result<Option<u128>> {
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let current = known(&tx, id)?;
        if current.terminal.is_some() || current.ended {
            return Ok(current.terminal);
        }
        end_with_note(&tx, opener, id, note)?;
        tx.commit()?;
        Ok(None)
    }

    /// Records that `opener` closed `id`, whose terminal it has stopped. The
    /// watcher may have found it ended already, even as one to be listed
    /// still, which changes nothing of what the opener is told.
    pub fn closed(&mut self, opener: SessionId, id: SessionId, note: &str) -> Result<()> {
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        known(&tx, id)?;
        end_with_note(&tx, opener, id, note)?;
        tx.execute("DELETE FROM rests WHERE session = ?1", [id.to_string()])?;
        tx.commit()?;
        Ok(())
    }

    pub fn end(&mut self, id: SessionId) -> Result<()> {
        self.end_if(id, |_| true)
    }

    fn end_if(&mut self, id: SessionId, condition: impl FnOnce(&Session) -> bool) -> Result<()> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let current = known(&transaction, id)?;
        if current.ended || !condition(&current) {
            return Ok(());
        }
        transaction.execute(
            "UPDATE sessions SET ended = 1 WHERE id = ?1",
            [id.to_string()],
        )?;
        transaction.commit()?;
        Ok(())
    }

    /// Records that `id` ended with the terminal host it ran in, to be
    /// brought back; one that had ended already stays as it ended.
    pub fn interrupt(&mut self, id: SessionId) -> Result<()> {
        known(&self.connection, id)?;
        self.connection.execute(
            "UPDATE sessions SET ended = 1, interrupted = 1 WHERE id = ?1 AND ended = 0",
            [id.to_string()],
        )?;
        Ok(())
    }

    /// The sessions interrupted and neither brought back nor let go, in the
    /// order they were registered.
    pub fn interrupted(&self) -> Result<Vec<Session>> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT {SESSION_COLUMNS} FROM sessions WHERE interrupted = 1 ORDER BY rowid"
        ))?;
        let rows = statement.query_map([], read_session)?;
        rows.map(|row| row.map_err(Error::from).and_then(|row| row))
            .collect()
    }

    /// Records that the program of `id` exited on its own, so the session
    /// is listed still, to be restarted; one that had ended already stays as
    /// it ended.
    pub fn exit(&mut self, id: SessionId, exit: Option<Exit>) -> Result<()> {
        self.rest(id, Rest::Exited, exit)
    }

    /// Records that `id` was stopped to sleep, so the session is listed
    /// still, to be woken; one that had ended already stays as it ended.
    pub fn hibernate(&mut self, id: SessionId) -> Result<()> {
        self.rest(id, Rest::Hibernated, None)
    }

    /// Records that the program of `id`, which was to be stopped to sleep,
    /// was not, so it runs on.
    pub fn stay_awake(&mut self, id: SessionId) -> Result<()> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let slept = transaction.execute(
            "DELETE FROM rests WHERE session = ?1 AND rest = ?2",
            params![id.to_string(), Rest::Hibernated.word()],
        )?;
        if slept > 0 {
            transaction.execute(
                "UPDATE sessions SET ended = 0 WHERE id = ?1",
                [id.to_string()],
            )?;
        }
        transaction.commit()?;
        Ok(())
    }

    fn rest(&mut self, id: SessionId, rest: Rest, exit: Option<Exit>) -> Result<()> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if known(&transaction, id)?.ended {
            return Ok(());
        }
        transaction.execute(
            "UPDATE sessions SET ended = 1 WHERE id = ?1",
            [id.to_string()],
        )?;
        transaction.execute(
            "INSERT OR REPLACE INTO rests (session, rest) VALUES (?1, ?2)",
            params![id.to_string(), rest.word()],
        )?;
        if let Some(exit) = exit {
            transaction.execute(
                "INSERT OR REPLACE INTO exits (session, at_ms, tail) VALUES (?1, ?2, ?3)",
                params![id.to_string(), exit.at_ms as i64, exit.tail],
            )?;
        }
        transaction.commit()?;
        Ok(())
    }

    /// The sessions listed with no program running, neither brought back nor
    /// let go, in the order they were registered.
    pub fn rested(&self) -> Result<Vec<Session>> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT {SESSION_COLUMNS} FROM sessions WHERE id IN (SELECT session FROM rests) ORDER BY rowid"
        ))?;
        let rows = statement.query_map([], read_session)?;
        rows.map(|row| row.map_err(Error::from).and_then(|row| row))
            .collect()
    }

    /// Records that the interrupted `id` was brought back as `by`.
    pub fn brought_back(&mut self, id: SessionId, by: SessionId) -> Result<()> {
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let slept = known(&tx, id)?.rest == Some(Rest::Hibernated);
        if let Some(budget) = budget::load(&tx, id)? {
            budget::save(&tx, by, &budget)?;
        }
        if slept {
            // Woken, it goes on being supervised by the session that
            // supervised it, as the same worker.
            tx.execute(
                "UPDATE OR IGNORE workers SET session = ?2 WHERE session = ?1",
                params![id.to_string(), by.to_string()],
            )?;
            tx.execute(
                "UPDATE messages SET recipient = ?2 WHERE recipient = ?1 AND delivered = 0",
                params![id.to_string(), by.to_string()],
            )?;
        }
        // Transfer active tasks before the old record can look deliberately ended.
        tx.execute(
            "UPDATE local_issues SET session = ?2 WHERE session = ?1
             AND state IN ('starting', 'running', 'waiting')
             AND id IN (SELECT issue FROM task_projects)",
            params![id.to_string(), by.to_string()],
        )?;
        tx.execute(
            "UPDATE sessions SET interrupted = 0, brought_back_by = ?2 WHERE id = ?1",
            params![id.to_string(), by.to_string()],
        )?;
        tx.execute("DELETE FROM rests WHERE session = ?1", [id.to_string()])?;
        tx.execute("DELETE FROM exits WHERE session = ?1", [id.to_string()])?;
        tx.commit()?;
        Ok(())
    }

    /// Records that the interrupted `id`, or the session that exited, is not
    /// to be brought back. How it left is kept for its summary.
    pub fn let_go(&mut self, id: SessionId) -> Result<()> {
        let record = known(&self.connection, id)?;
        if record.rest == Some(Rest::Exited) && record.exit.is_none() {
            self.follow_exit(id)?;
        }
        if record.interrupted {
            self.fail_interrupted(id)?;
        }
        self.connection.execute(
            "UPDATE sessions SET interrupted = 0 WHERE id = ?1",
            [id.to_string()],
        )?;
        self.connection
            .execute("DELETE FROM rests WHERE session = ?1", [id.to_string()])?;
        Ok(())
    }

    fn update(&mut self, id: SessionId, sql: &str, value: String) -> Result<()> {
        let changed = self
            .connection
            .execute(sql, params![id.to_string(), value])?;
        if changed == 0 {
            return Err(Error::new(Code::NotFound, "the session is unknown"));
        }
        Ok(())
    }
}

pub(super) const SESSION_COLUMNS: &str = "id, parent, agent, name, cwd, terminal, conversation, readiness, started_ms, ended, profile, home, model, permissions, generation, interrupted, brought_back_by, name_given, code, (SELECT rest FROM rests WHERE session = sessions.id) AS rest, (SELECT at_ms FROM exits WHERE session = sessions.id) AS exit_ms, (SELECT tail FROM exits WHERE session = sessions.id) AS exit_tail, (SELECT dir FROM moves WHERE session = sessions.id) AS moved, home_chat, started_as, effort";

pub(super) fn read_session(row: &rusqlite::Row<'_>) -> rusqlite::Result<Result<Session>> {
    let id: String = row.get(0)?;
    let parent: Option<String> = row.get(1)?;
    let agent: String = row.get(2)?;
    let name = row.get(3)?;
    let cwd: String = row.get(4)?;
    let terminal: Option<String> = row.get(5)?;
    let conversation = row.get(6)?;
    let readiness: String = row.get(7)?;
    let started_ms: i64 = row.get(8)?;
    let ended = row.get(9)?;
    let profile: String = row.get(10)?;
    let home: Option<String> = row.get(11)?;
    let model = row.get(12)?;
    let permissions: Option<String> = row.get(13)?;
    let generation = row.get(14)?;
    let interrupted = row.get(15)?;
    let brought_back_by: Option<String> = row.get(16)?;
    let name_given = row.get(17)?;
    let code: Option<String> = row.get(18)?;
    let rest: Option<String> = row.get(19)?;
    let exit_ms: Option<i64> = row.get(20)?;
    let exit_tail: Option<String> = row.get(21)?;
    let moved: Option<String> = row.get(22)?;
    let home_chat = row.get(23)?;
    let started_as = row.get(24)?;
    let effort = row.get(25)?;
    Ok((|| {
        Ok(Session {
            id: id.parse().map_err(Error::storage)?,
            parent: parent
                .map(|parent| parent.parse())
                .transpose()
                .map_err(Error::storage)?,
            agent: Agent::ALL
                .into_iter()
                .find(|known| known.key() == agent)
                .ok_or_else(|| Error::storage(format!("unknown agent {agent}")))?,
            profile: profile.parse().map_err(Error::storage)?,
            home: home.map(PathBuf::from),
            home_chat,
            started_as,
            effort,
            name,
            started_in: moved.as_ref().map(|_| PathBuf::from(&cwd)),
            cwd: PathBuf::from(moved.unwrap_or(cwd)),
            terminal: terminal.as_deref().and_then(crate::sessions::id_of),
            conversation,
            readiness: Readiness::from_key(&readiness)
                .ok_or_else(|| Error::storage(format!("unknown readiness {readiness}")))?,
            started_ms: started_ms as u64,
            ended,
            model,
            permissions: permissions
                .map(|permissions| serde_json::from_str(&permissions))
                .transpose()
                .map_err(Error::storage)?
                .unwrap_or_default(),
            generation,
            interrupted,
            brought_back_by: brought_back_by
                .map(|by| by.parse())
                .transpose()
                .map_err(Error::storage)?,
            name_given,
            rest: rest.as_deref().and_then(Rest::parse),
            exit: exit_ms.zip(exit_tail).map(|(at_ms, tail)| Exit {
                at_ms: at_ms as u64,
                tail,
            }),
            code: code
                .ok_or_else(|| Error::storage("a session has no code"))?
                .parse()
                .map_err(Error::storage)?,
        })
    })())
}

pub(super) fn session(connection: &Connection, id: SessionId) -> Result<Option<Session>> {
    connection
        .prepare_cached(&format!(
            "SELECT {SESSION_COLUMNS} FROM sessions WHERE id = ?1"
        ))?
        .query_row([id.to_string()], read_session)
        .optional()?
        .transpose()
}

pub(super) fn known(connection: &Connection, id: SessionId) -> Result<Session> {
    session(connection, id)?.ok_or_else(|| Error::new(Code::NotFound, "the session is unknown"))
}

/// How many codes are drawn before giving up: with few of the codes there
/// are given, a draw that hits one given before is rare.
const DRAWS: usize = 64;

pub(super) fn draw_code(
    connection: &Connection,
    mut draw: impl FnMut() -> SessionCode,
) -> Result<SessionCode> {
    let mut given = connection.prepare_cached("SELECT 1 FROM sessions WHERE code = ?1")?;
    for _ in 0..DRAWS {
        let code = draw();
        if !given.exists([code.as_str()])? {
            return Ok(code);
        }
    }
    Err(Error::storage("no session code is left to give"))
}

impl Store {
    pub(crate) fn dismiss_reply_wait(
        &mut self,
        session: &str,
        conversation: &str,
        key: &str,
    ) -> Result<()> {
        self.connection.execute(
            "INSERT OR REPLACE INTO dismissed_reply_waits (session, conversation, turn_key) VALUES (?1, ?2, ?3)",
            params![session, conversation, key],
        )?;
        Ok(())
    }

    pub(crate) fn dismissed_reply_wait(
        &self,
        session: &str,
        conversation: &str,
    ) -> Result<Option<String>> {
        Ok(self.connection.query_row(
            "SELECT turn_key FROM dismissed_reply_waits WHERE session = ?1 AND conversation = ?2",
            params![session, conversation], |row| row.get(0),
        ).optional()?)
    }

    pub(crate) fn forget_reply_wait(&mut self, session: &str) -> Result<()> {
        self.connection.execute(
            "DELETE FROM dismissed_reply_waits WHERE session = ?1",
            [session],
        )?;
        Ok(())
    }

    pub(crate) fn retain_reply_waits(
        &mut self,
        live: &std::collections::BTreeSet<String>,
    ) -> Result<()> {
        let stale = self
            .connection
            .prepare("SELECT session FROM dismissed_reply_waits")?
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for id in stale {
            if !live.contains(&id) {
                self.forget_reply_wait(&id)?;
            }
        }
        Ok(())
    }
}
