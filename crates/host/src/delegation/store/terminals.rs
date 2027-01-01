use super::*;

/// A terminal as Tsumugi keeps it, with the terminal host that holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptTerminal {
    pub terminal: TerminalSession,
    pub generation: Option<String>,
    pub started_ms: u64,
}

impl Store {
    /// Names anew, as given by a person or not, the session running in
    /// `terminal`, if one is recorded there.
    pub fn rename_terminal(&mut self, terminal: u128, name: &str, given: bool) -> Result<()> {
        self.connection.execute(
            "UPDATE sessions SET name = ?2, name_given = ?3 WHERE terminal = ?1 AND ended = 0",
            params![crate::sessions::hex(terminal), name, given],
        )?;
        Ok(())
    }

    /// [`Store::hand_back_name`] for the session running in `terminal`, if
    /// one is recorded there.
    pub fn hand_back_name_of_terminal(&mut self, terminal: u128) -> Result<()> {
        self.connection.execute(
            "UPDATE sessions SET name_given = 0 WHERE terminal = ?1 AND ended = 0",
            params![crate::sessions::hex(terminal)],
        )?;
        Ok(())
    }

    /// Records the terminal `terminal` opened in the terminal host
    /// `generation` names.
    pub fn open_terminal(
        &mut self,
        terminal: &TerminalSession,
        generation: Option<String>,
        started_ms: u64,
    ) -> Result<()> {
        self.connection.execute(
            "INSERT OR REPLACE INTO terminals (id, generation, name, cwd, program, file, command, started_ms, resource_id, floating, name_given)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                crate::sessions::hex(terminal.id),
                generation,
                terminal.name,
                terminal.cwd.to_string_lossy(),
                serde_json::to_string(&terminal.program).map_err(Error::storage)?,
                terminal
                    .file
                    .as_ref()
                    .map(|file| file.to_string_lossy().into_owned()),
                serde_json::to_string(&terminal.command).map_err(Error::storage)?,
                started_ms as i64,
                terminal.resource_id.to_string(),
                terminal.floating,
                terminal.name_given,
            ],
        )?;
        Ok(())
    }

    /// The terminals that have not ended, in the order they were opened.
    pub fn terminals(&self) -> Result<Vec<KeptTerminal>> {
        self.kept_terminals("ended = 0")
    }

    /// The terminals interrupted and neither opened again nor let go.
    pub fn interrupted_terminals(&self) -> Result<Vec<KeptTerminal>> {
        self.kept_terminals("interrupted = 1")
    }

    pub fn set_terminal_name(&mut self, id: u128, name: Option<&str>) -> Result<()> {
        self.connection.execute(
            "UPDATE terminals SET name = COALESCE(?2, name), name_given = ?2 IS NOT NULL WHERE id = ?1 AND ended = 0",
            params![crate::sessions::hex(id), name],
        )?;
        Ok(())
    }

    pub fn set_terminal_floating(&mut self, terminal: u128, floating: bool) -> Result<()> {
        self.connection.execute(
            "UPDATE terminals SET floating = ?2 WHERE id = ?1",
            params![crate::sessions::hex(terminal), floating],
        )?;
        Ok(())
    }

    pub fn end_terminal(&mut self, terminal: u128) -> Result<()> {
        self.terminal_update(terminal, "ended = 1")
    }

    /// Records that `terminal` ended with the terminal host it ran in; one
    /// that had ended already stays as it ended.
    pub fn interrupt_terminal(&mut self, terminal: u128) -> Result<()> {
        self.terminal_update(terminal, "interrupted = 1 - ended, ended = 1")
    }

    /// Records that the interrupted `terminal` was opened again, or is not
    /// to be.
    pub fn reopened_terminal(&mut self, terminal: u128) -> Result<()> {
        self.terminal_update(terminal, "interrupted = 0")
    }

    fn terminal_update(&mut self, terminal: u128, set: &str) -> Result<()> {
        self.connection.execute(
            &format!("UPDATE terminals SET {set} WHERE id = ?1"),
            [crate::sessions::hex(terminal)],
        )?;
        Ok(())
    }

    fn kept_terminals(&self, filter: &str) -> Result<Vec<KeptTerminal>> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT id, generation, name, cwd, program, file, command, started_ms, resource_id, floating, name_given FROM terminals WHERE {filter} ORDER BY rowid"
        ))?;
        let rows = statement.query_map([], read_terminal)?;
        rows.map(|row| row.map_err(Error::from).and_then(|row| row))
            .collect()
    }
}

fn read_terminal(row: &rusqlite::Row<'_>) -> rusqlite::Result<Result<KeptTerminal>> {
    let id: String = row.get("id")?;
    let generation = row.get("generation")?;
    let name = row.get("name")?;
    let cwd: String = row.get("cwd")?;
    let program: String = row.get("program")?;
    let file: Option<String> = row.get("file")?;
    let command: String = row.get("command")?;
    let started_ms: i64 = row.get("started_ms")?;
    let resource_id: String = row.get("resource_id")?;
    let floating = row.get("floating")?;
    Ok((|| {
        Ok(KeptTerminal {
            terminal: TerminalSession {
                id: crate::sessions::id_of(&id)
                    .ok_or_else(|| Error::storage(format!("unknown terminal {id}")))?,
                name,
                cwd: PathBuf::from(cwd),
                program: serde_json::from_str(&program).map_err(Error::storage)?,
                file: file.map(PathBuf::from),
                command: serde_json::from_str(&command).map_err(Error::storage)?,
                floating,
                name_given: row.get("name_given")?,
                resource_id: resource_id.parse().map_err(Error::storage)?,
                ..Default::default()
            },
            generation,
            started_ms: started_ms as u64,
        })
    })())
}
