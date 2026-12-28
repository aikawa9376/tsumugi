//! The bots of each project, and the bot each task is led as. A bot's soul
//! and memory are files of its home, which the work host keeps beside this.

use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use tsumugi_model::bot::{self, Bot};
use tsumugi_model::connector;

use super::{Code, Error, Result, Store};

/// What changes of a bot: each field given replaces its own; a profile or a
/// model given as none goes back to the default.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BotChange {
    pub name: Option<String>,
    pub description: Option<String>,
    /// A role given as none takes the bot's role away.
    pub role: Option<Option<String>>,
    pub profile: Option<Option<String>>,
    pub model: Option<Option<String>>,
    pub effort: Option<Option<String>>,
    /// Whether it may read how every project stands.
    pub cross_project_read: Option<bool>,
}

/// The columns [`read`] takes a bot from, in its order.
const COLUMNS: &str =
    "id, project, name, description, profile, model, role, effort, cross_project_read, picture";

pub(super) const ALL_CONNECTORS: &str = "SELECT connector, bot FROM bot_connectors";
pub(super) const ALL_SERVERS: &str = "SELECT server, bot FROM bot_mcp_servers ORDER BY server";

pub(super) fn all_bots_sql() -> String {
    format!("SELECT {COLUMNS} FROM bots ORDER BY seq")
}

fn catalog_order(on: &mut Vec<String>) {
    on.retain(|id| connector::find(id).is_some());
    on.sort_by_key(|id| connector::CATALOG.iter().position(|c| c.id == id));
}

impl Store {
    /// Keep a new bot of `id` named `name` in the project of `project`. A
    /// name the project's bots go by already, in any case, is refused, and
    /// so is an archived project.
    pub fn create_bot(
        &mut self,
        id: &str,
        project: &str,
        name: &str,
        description: &str,
        profile: Option<&str>,
        model: Option<&str>,
    ) -> Result<Bot> {
        self.create_bot_as(id, project, name, description, None, profile, model, None)
    }

    /// [`Store::create_bot`] for a bot with a role, a known one.
    #[allow(clippy::too_many_arguments)]
    pub fn create_bot_as(
        &mut self,
        id: &str,
        project: &str,
        name: &str,
        description: &str,
        role: Option<&str>,
        profile: Option<&str>,
        model: Option<&str>,
        effort: Option<&str>,
    ) -> Result<Bot> {
        let role = known_role(role)?;
        let name = bot::name(name).map_err(|why| Error::new(Code::Invalid, why))?;
        if let Some(why) = bot::refuse_description(description) {
            return Err(Error::new(Code::Invalid, why));
        }
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let archived: bool = transaction
            .query_row(
                "SELECT archived FROM projects WHERE id = ?1",
                [project],
                |row| row.get(0),
            )
            .optional()?
            .ok_or_else(|| {
                Error::new(Code::NotFound, format!("No project has the id {project}"))
            })?;
        if archived {
            return Err(Error::new(
                Code::Refused,
                "This project is archived and takes no new bot",
            ));
        }
        refuse_taken(&transaction, project, name, None)?;
        transaction.execute(
            "INSERT INTO bots (id, project, name, description, profile, model, role, effort)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                id,
                project,
                name,
                description.trim(),
                said(profile),
                said(model),
                role,
                said(effort)
            ],
        )?;
        transaction.commit()?;
        self.bot(id)
    }

    pub(super) fn bots_all(&self) -> Result<std::collections::HashMap<String, Vec<Bot>>> {
        use super::projects::grouped;
        let mut bots = grouped(&self.connection, &all_bots_sql(), 1, read)?;
        let mut connectors = grouped(&self.connection, ALL_CONNECTORS, 1, |row| row.get(0))?;
        let mut servers = grouped(&self.connection, ALL_SERVERS, 1, |row| row.get(0))?;
        for bot in bots.values_mut().flatten() {
            bot.connectors = connectors.remove(&bot.id).unwrap_or_default();
            catalog_order(&mut bot.connectors);
            bot.mcp_servers = servers.remove(&bot.id).unwrap_or_default();
        }
        Ok(bots)
    }

    /// The bots of the project of `project`, in the order they were made.
    pub fn bots(&self, project: &str) -> Result<Vec<Bot>> {
        let mut query = self.connection.prepare_cached(&format!(
            "SELECT {COLUMNS} FROM bots WHERE project = ?1 ORDER BY seq"
        ))?;
        let rows = query.query_map([project], read)?;
        let mut bots: Vec<Bot> = rows.collect::<std::result::Result<_, _>>()?;
        for bot in &mut bots {
            bot.connectors = self.connectors_of(&bot.id)?;
            bot.mcp_servers = self.mcp_servers_of(&bot.id)?;
        }
        Ok(bots)
    }

    /// The bot of `id`.
    pub fn bot(&self, id: &str) -> Result<Bot> {
        let mut bot = self
            .connection
            .query_row(
                &format!("SELECT {COLUMNS} FROM bots WHERE id = ?1"),
                [id],
                read,
            )
            .optional()?
            .ok_or_else(|| Error::new(Code::NotFound, format!("No bot has the id {id}")))?;
        bot.connectors = self.connectors_of(id)?;
        bot.mcp_servers = self.mcp_servers_of(id)?;
        Ok(bot)
    }

    /// The connectors turned on for the bot of `id`, in the catalog's order.
    fn connectors_of(&self, id: &str) -> Result<Vec<String>> {
        let mut query = self
            .connection
            .prepare_cached("SELECT connector FROM bot_connectors WHERE bot = ?1")?;
        let mut on: Vec<String> = query
            .query_map([id], |row| row.get(0))?
            .collect::<std::result::Result<_, _>>()?;
        catalog_order(&mut on);
        Ok(on)
    }

    fn mcp_servers_of(&self, id: &str) -> Result<Vec<String>> {
        let mut query = self
            .connection
            .prepare_cached("SELECT server FROM bot_mcp_servers WHERE bot = ?1 ORDER BY server")?;
        let servers = query
            .query_map([id], |row| row.get(0))?
            .collect::<std::result::Result<_, _>>()?;
        Ok(servers)
    }

    pub(crate) fn clear_mcp_grants(
        &mut self,
        servers: &[&str],
        write: impl FnOnce() -> std::result::Result<(), String>,
    ) -> std::result::Result<(), String> {
        if servers.is_empty() {
            return write();
        }
        let failure = |error| format!("Could not clear bot MCP server access: {error}");
        let transaction = self.connection.transaction().map_err(failure)?;
        for server in servers {
            transaction
                .execute("DELETE FROM bot_mcp_servers WHERE server = ?1", [*server])
                .map_err(failure)?;
        }
        // Keep the deletion reversible until the definition file is replaced.
        write()?;
        transaction.commit().map_err(failure)
    }

    /// Turn the MCP server of id `server` on or off for the bot of `id`;
    /// either is a no-op when it is so already. Whether the server can be
    /// turned on is for the caller, which holds the servers, to say.
    pub fn set_bot_mcp_server(&mut self, id: &str, server: &str, on: bool) -> Result<Bot> {
        self.bot(id)?;
        let sql = if on {
            "INSERT OR IGNORE INTO bot_mcp_servers (bot, server) VALUES (?1, ?2)"
        } else {
            "DELETE FROM bot_mcp_servers WHERE bot = ?1 AND server = ?2"
        };
        self.connection.execute(sql, params![id, server])?;
        self.bot(id)
    }

    /// Turn the connector `connector` on or off for the bot of `id`; either
    /// is a no-op when it is so already.
    pub fn set_bot_connector(&mut self, id: &str, connector: &str, on: bool) -> Result<Bot> {
        if connector::find(connector).is_none() {
            return Err(Error::new(
                Code::Invalid,
                format!("No connector is called {connector}"),
            ));
        }
        self.bot(id)?;
        if on {
            self.connection.execute(
                "INSERT OR IGNORE INTO bot_connectors (bot, connector) VALUES (?1, ?2)",
                params![id, connector],
            )?;
        } else {
            self.connection.execute(
                "DELETE FROM bot_connectors WHERE bot = ?1 AND connector = ?2",
                params![id, connector],
            )?;
        }
        self.bot(id)
    }

    /// The bot `selector` names in the project `project` names.
    pub fn bot_named(&self, project: &str, selector: &str) -> Result<Bot> {
        let project = self.project_named(project)?;
        project.bot(selector).cloned().ok_or_else(|| {
            Error::new(
                Code::NotFound,
                format!("{} has no bot named {}", project.name, selector.trim()),
            )
        })
    }

    /// The bot of `id` changed as `change` says.
    pub fn change_bot(&mut self, id: &str, change: BotChange) -> Result<Bot> {
        self.change_bot_checked(id, change, None)
    }

    pub(crate) fn change_bot_checked(
        &mut self,
        id: &str,
        change: BotChange,
        was: Option<&tsumugi_protocol::BotBasics>,
    ) -> Result<Bot> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let kept = transaction
            .query_row(
                &format!("SELECT {COLUMNS} FROM bots WHERE id = ?1"),
                [id],
                read,
            )
            .optional()?
            .ok_or_else(|| Error::new(Code::NotFound, format!("No bot has the id {id}")))?;
        if let Some(was) = was {
            let archived: bool = transaction.query_row(
                "SELECT archived FROM projects WHERE id = ?1",
                [&kept.project],
                |row| row.get(0),
            )?;
            if archived {
                return Err(Error::new(Code::Refused, "This bot's project is archived"));
            }
            if *was != tsumugi_protocol::BotBasics::from(&kept) {
                return Err(Error::new(
                    Code::Refused,
                    "The bot changed while the editor was open. Reopen the editor to see its saved settings.",
                ));
            }
        }
        let name = match &change.name {
            Some(name) => Some(bot::name(name).map_err(|why| Error::new(Code::Invalid, why))?),
            None => None,
        };
        if let Some(why) = change
            .description
            .as_deref()
            .and_then(bot::refuse_description)
        {
            return Err(Error::new(Code::Invalid, why));
        }
        if let Some(name) = name {
            refuse_taken(&transaction, &kept.project, name, Some(id))?;
        }
        let role = match &change.role {
            Some(role) => known_role(role.as_deref())?,
            None => kept.role.clone(),
        };
        let profile = match &change.profile {
            Some(profile) => said(profile.as_deref()),
            None => kept.profile.clone(),
        };
        let model = match &change.model {
            Some(model) => said(model.as_deref()),
            None => kept.model.clone(),
        };
        let effort = match &change.effort {
            Some(effort) => said(effort.as_deref()),
            None => kept.effort.clone(),
        };
        transaction.execute(
            "UPDATE bots SET name = ?2, description = ?3, profile = ?4, model = ?5, role = ?6,
                 effort = ?7, cross_project_read = ?8
             WHERE id = ?1",
            params![
                id,
                name.unwrap_or(&kept.name),
                change
                    .description
                    .as_deref()
                    .map(str::trim)
                    .unwrap_or(&kept.description),
                profile,
                model,
                role,
                effort,
                change.cross_project_read.unwrap_or(kept.cross_project_read)
            ],
        )?;
        transaction.commit()?;
        self.bot(id)
    }

    pub(crate) fn set_bot_picture(&mut self, id: &str, data: Option<&str>) -> Result<()> {
        use base64::Engine;
        use std::io::Write;
        use tsumugi_sys::fs::DirBuilderExt;
        use tsumugi_term::picture::{BOT_PICTURE_LIMIT, bot_picture};
        let bytes = data
            .map(|data| {
                if data.len() > BOT_PICTURE_LIMIT.div_ceil(3) * 4 {
                    return Err(Error::new(
                        Code::Invalid,
                        "Image too large (maximum 10 MiB)",
                    ));
                }
                let raw = base64::engine::general_purpose::STANDARD
                    .decode(data)
                    .map_err(|_| Error::new(Code::Invalid, "Invalid picture encoding"))?;
                bot_picture(&raw).map_err(|why| Error::new(Code::Invalid, why))
            })
            .transpose()?;
        let next = bytes.as_deref().map(picture_hash);
        let tx = self.connection.transaction()?;
        let previous: Option<String> = tx
            .query_row("SELECT picture FROM bots WHERE id=?1", [id], |row| {
                row.get(0)
            })
            .optional()?
            .ok_or_else(|| Error::new(Code::NotFound, format!("No bot has the id {id}")))?;
        tx.execute("UPDATE bots SET picture=?2 WHERE id=?1", params![id, next])?;
        if let (Some(hash), Some(bytes)) = (&next, bytes) {
            std::fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(&self.picture_dir)
                .map_err(Error::storage)?;
            let mut file =
                tempfile::NamedTempFile::new_in(&self.picture_dir).map_err(Error::storage)?;
            file.write_all(&bytes).map_err(Error::storage)?;
            file.persist(self.picture_dir.join(hash))
                .map_err(Error::storage)?;
        }
        if let Err(error) = tx.commit() {
            self.forget_picture(next);
            return Err(error.into());
        }
        self.forget_picture(previous);
        Ok(())
    }

    pub(crate) fn bot_picture(&self, hash: &str) -> Result<Option<String>> {
        use std::io::Read;
        if !picture_used(&self.connection, hash)? {
            return Ok(None);
        }
        let mut bytes = Vec::new();
        let Ok(file) = std::fs::File::open(self.picture_dir.join(hash)) else {
            return Ok(None);
        };
        if file.take(1024 * 1024).read_to_end(&mut bytes).is_err() || picture_hash(&bytes) != hash {
            return Ok(None);
        }
        Ok(Some(
            tsumugi_term::picture::data_url("image/png", &bytes).to_string(),
        ))
    }

    fn forget_picture(&mut self, hash: Option<String>) {
        let Some(hash) = hash else { return };
        // Hold the writer until unlink so another bot cannot adopt the file
        // between the last-reference check and removal.
        let Ok(tx) = self.connection.transaction() else {
            return;
        };
        if matches!(picture_used(&tx, &hash), Ok(false))
            && valid_hash(&hash)
            && let Err(error) = std::fs::remove_file(self.picture_dir.join(hash))
            && error.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!(%error, "cannot remove unused bot picture");
        }
    }

    /// Keep the bot of `id` no more, handing back what it was. The tasks it
    /// led keep its id.
    pub fn delete_bot(&mut self, id: &str) -> Result<Bot> {
        let transaction =
            rusqlite::Transaction::new_unchecked(&self.connection, TransactionBehavior::Immediate)?;
        let kept = self.bot(id)?;
        transaction.execute(
            "DELETE FROM schedules WHERE json_extract(target, '$.bot') = ?1",
            [id],
        )?;
        // Foreign keys may be off on this connection; do not rely on a cascade.
        transaction.execute("DELETE FROM bot_connectors WHERE bot = ?1", [id])?;
        transaction.execute("DELETE FROM bot_mcp_servers WHERE bot = ?1", [id])?;
        transaction.execute("DELETE FROM event_triggers WHERE bot = ?1", [id])?;
        transaction.execute("DELETE FROM bots WHERE id = ?1", [id])?;
        transaction.commit()?;
        self.forget_picture(kept.picture.clone());
        Ok(kept)
    }
}

fn picture_hash(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    crate::mcp_servers::hex(&Sha256::digest(bytes))
}

fn valid_hash(hash: &str) -> bool {
    hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit())
}

fn picture_used(db: &Connection, hash: &str) -> Result<bool> {
    Ok(valid_hash(hash)
        && db.query_row(
            "SELECT EXISTS(SELECT 1 FROM bots WHERE picture=?1)",
            [hash],
            |row| row.get::<_, bool>(0),
        )?)
}

pub(super) fn set_task_bot(
    connection: &Connection,
    issue: &str,
    project: &str,
    bot: tsumugi_model::Set<&str>,
) -> Result<()> {
    use tsumugi_model::Set;
    match bot {
        Set::Keep => {}
        Set::Clear => {
            connection.execute("DELETE FROM task_bots WHERE issue = ?1", [issue])?;
        }
        Set::To(bot) => {
            let changed = connection.execute(
                "INSERT INTO task_bots (issue, bot)
                 SELECT ?1, id FROM bots WHERE id = ?2 AND project = ?3
                 ON CONFLICT(issue) DO UPDATE SET bot = excluded.bot",
                params![issue, bot, project],
            )?;
            if changed != 1 {
                return Err(Error::new(
                    Code::Invalid,
                    "A task is led only by a bot of its own project",
                ));
            }
        }
    }
    Ok(())
}

/// Refuse `name` when another bot of `project` than `except` goes by it.
fn refuse_taken(
    connection: &rusqlite::Connection,
    project: &str,
    name: &str,
    except: Option<&str>,
) -> Result<()> {
    let taken: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM bots WHERE project = ?1 AND name = ?2 COLLATE NOCASE
         AND id IS NOT ?3)",
        params![project, name, except],
        |row| row.get(0),
    )?;
    if taken {
        return Err(Error::new(
            Code::Invalid,
            format!("The project has a bot named {name} already"),
        ));
    }
    Ok(())
}

/// The id of the role `given` names, or why it names none; no role is none.
fn known_role(given: Option<&str>) -> Result<Option<String>> {
    let Some(given) = said(given) else {
        return Ok(None);
    };
    match bot::role(&given) {
        Some(role) => Ok(Some(role.id.to_owned())),
        None => Err(Error::new(
            Code::Invalid,
            bot::refuse_role(&given).unwrap_or_default(),
        )),
    }
}

fn said(text: Option<&str>) -> Option<String> {
    text.map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
}

fn read(row: &rusqlite::Row<'_>) -> rusqlite::Result<Bot> {
    Ok(Bot {
        id: row.get(0)?,
        project: row.get(1)?,
        name: row.get(2)?,
        description: row.get(3)?,
        profile: row.get(4)?,
        model: row.get(5)?,
        role: row.get(6)?,
        effort: row.get(7)?,
        connectors: Vec::new(),
        mcp_servers: Vec::new(),
        picture: row.get(9)?,
        cross_project_read: row.get(8)?,
        home: Default::default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, Store) {
        crate::delegation::store::tests::prepared("delegation.db")
    }

    fn project(store: &mut Store, id: &str) {
        store.create_project(id, id, "").unwrap();
    }

    #[test]
    fn bot_picture_migrates_on_a_copy_of_schema_56() {
        let (dir, mut store) = store();
        project(&mut store, "p");
        let old = store.create_bot("b", "p", "山田", "", None, None).unwrap();
        store
            .connection
            .execute_batch("ALTER TABLE bots DROP COLUMN picture; PRAGMA user_version=56;")
            .unwrap();
        let copy = dir.path().join("copy.db");
        store
            .connection
            .execute("VACUUM INTO ?1", [copy.to_str().unwrap()])
            .unwrap();
        let migrated = Store::open(&copy).unwrap();
        assert_eq!(migrated.bot("b").unwrap(), old);
        assert_eq!(super::super::schema(&store.connection).unwrap(), 56);
        assert_eq!(super::super::schema(&migrated.connection).unwrap(), 57);
    }

    #[test]
    fn bot_picture_survives_edits_and_is_removed_with_its_last_owner() {
        use base64::Engine;
        let (_dir, mut store) = store();
        project(&mut store, "p");
        let bytes = tsumugi_term::picture::png(&image::DynamicImage::new_rgb8(10, 20)).unwrap();
        let data = base64::engine::general_purpose::STANDARD.encode(bytes);
        for id in ["a", "b"] {
            store.create_bot(id, "p", id, "", None, None).unwrap();
            store.set_bot_picture(id, Some(&data)).unwrap();
        }
        let hash = store.bot("a").unwrap().picture.unwrap();
        let file = store.picture_dir.join(&hash);
        assert!(file.is_file());
        assert!(store.bot_picture(&hash).unwrap().is_some());
        assert!(store.bot_picture("../state.sqlite3").unwrap().is_none());
        assert!(store.set_bot_picture("a", Some("bad!")).is_err());
        store
            .change_bot(
                "a",
                BotChange {
                    name: Some("new".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(store.bot("a").unwrap().picture.as_ref(), Some(&hash));
        store.set_bot_picture("a", None).unwrap();
        assert!(store.bot("a").unwrap().picture.is_none());
        assert!(file.exists());
        std::fs::write(&file, b"corrupted").unwrap();
        assert!(store.bot_picture(&hash).unwrap().is_none());
        store.set_bot_picture("b", Some(&data)).unwrap();
        assert!(store.bot_picture(&hash).unwrap().is_some());
        store.delete_bot("b").unwrap();
        assert!(!file.exists());
        assert!(store.bot_picture(&hash).unwrap().is_none());
        assert!(store.set_bot_picture("b", Some(&data)).is_err());
        assert!(!file.exists());
    }

    #[test]
    fn a_bot_is_kept_in_its_project_with_its_launch() {
        let (_dir, mut store) = store();
        project(&mut store, "p1");
        let made = store
            .create_bot(
                "b1",
                "p1",
                " Reviewer ",
                "Reviews",
                Some("claude"),
                Some(" "),
            )
            .unwrap();
        assert_eq!(made.name, "Reviewer");
        assert_eq!(made.profile.as_deref(), Some("claude"));
        assert_eq!(made.model, None, "a blank model is the profile's own");
        assert_eq!(store.bots("p1").unwrap(), std::slice::from_ref(&made));
        assert_eq!(store.project("p1").unwrap().bots, [made]);
    }

    #[test]
    fn a_project_refuses_a_second_bot_of_the_same_name_in_any_case() {
        let (_dir, mut store) = store();
        project(&mut store, "p1");
        project(&mut store, "p2");
        store
            .create_bot("b1", "p1", "Reviewer", "", None, None)
            .unwrap();
        let refused = store
            .create_bot("b2", "p1", "reviewer", "", None, None)
            .unwrap_err();
        assert_eq!(refused.code, Code::Invalid);
        store
            .create_bot("b3", "p2", "Reviewer", "", None, None)
            .unwrap();
        store
            .create_bot("b4", "p1", "Other", "", None, None)
            .unwrap();
        assert!(
            store
                .change_bot(
                    "b4",
                    BotChange {
                        name: Some("REVIEWER".into()),
                        ..Default::default()
                    }
                )
                .is_err()
        );
        let renamed = store
            .change_bot(
                "b1",
                BotChange {
                    name: Some("reviewer".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(renamed.name, "reviewer", "a bot keeps its own name");
    }

    #[test]
    fn an_archived_project_takes_no_new_bot_and_keeps_its_bots() {
        let (_dir, mut store) = store();
        project(&mut store, "p1");
        store
            .create_bot("b1", "p1", "Kept", "", None, None)
            .unwrap();
        store.archive_project("p1", true).unwrap();
        assert_eq!(
            store
                .create_bot("b2", "p1", "New", "", None, None)
                .unwrap_err()
                .code,
            Code::Refused
        );
        assert_eq!(store.bots("p1").unwrap().len(), 1);
    }

    #[test]
    fn a_checked_edit_refuses_changed_archived_or_deleted_bots() {
        let (_dir, mut store) = store();
        project(&mut store, "p1");
        let bot = store
            .create_bot("b1", "p1", "Bot", "", Some("retired"), None)
            .unwrap();
        let before = tsumugi_protocol::BotBasics::from(&bot);
        let rename = |name: &str| BotChange {
            name: Some(name.into()),
            ..Default::default()
        };
        let saved = store
            .change_bot_checked("b1", rename("Changed"), Some(&before))
            .unwrap();
        assert_eq!(saved.profile, bot.profile);
        assert_eq!(
            store
                .change_bot_checked("b1", rename("Stale"), Some(&before))
                .unwrap_err()
                .code,
            Code::Refused,
        );
        assert_eq!(store.bot("b1").unwrap().name, "Changed");
        let current = tsumugi_protocol::BotBasics::from(&saved);
        store.archive_project("p1", true).unwrap();
        assert_eq!(
            store
                .change_bot_checked("b1", rename("Archived"), Some(&current))
                .unwrap_err()
                .code,
            Code::Refused,
        );
        assert_eq!(store.bot("b1").unwrap().name, "Changed");
        store.delete_bot("b1").unwrap();
        assert_eq!(
            store
                .change_bot_checked("b1", rename("Missing"), Some(&current))
                .unwrap_err()
                .code,
            Code::NotFound,
        );
    }

    #[test]
    fn changing_a_bot_changes_what_is_given_and_a_profile_goes_back_to_the_default() {
        let (_dir, mut store) = store();
        project(&mut store, "p1");
        store
            .create_bot("b1", "p1", "R", "d", Some("claude"), Some("opus"))
            .unwrap();
        let changed = store
            .change_bot(
                "b1",
                BotChange {
                    description: Some("new".into()),
                    profile: Some(None),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(changed.name, "R");
        assert_eq!(changed.description, "new");
        assert_eq!(changed.profile, None);
        assert_eq!(changed.model.as_deref(), Some("opus"));
    }

    #[test]
    fn a_bot_reads_no_other_project_until_told_and_another_edit_leaves_that_as_it_is() {
        let (_dir, mut store) = store();
        project(&mut store, "p1");
        let made = store.create_bot("b1", "p1", "R", "", None, None).unwrap();
        assert!(!made.cross_project_read);
        let allowed = store
            .change_bot(
                "b1",
                BotChange {
                    cross_project_read: Some(true),
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(allowed.cross_project_read);
        let renamed = BotChange {
            name: Some("Desk".into()),
            ..Default::default()
        };
        assert!(store.change_bot("b1", renamed).unwrap().cross_project_read);
        assert!(store.bots("p1").unwrap()[0].cross_project_read);
        let stopped = BotChange {
            cross_project_read: Some(false),
            ..Default::default()
        };
        assert!(!store.change_bot("b1", stopped).unwrap().cross_project_read);
    }

    #[test]
    fn a_bot_is_named_by_its_name_its_id_or_the_start_of_its_id() {
        let (_dir, mut store) = store();
        project(&mut store, "p1");
        store
            .create_bot("abc1", "p1", "Reviewer", "", None, None)
            .unwrap();
        store
            .create_bot("abd2", "p1", "Writer", "", None, None)
            .unwrap();
        assert_eq!(store.bot_named("p1", "reviewer").unwrap().id, "abc1");
        assert_eq!(store.bot_named("p1", "abd2").unwrap().name, "Writer");
        assert_eq!(store.bot_named("p1", "abc").unwrap().id, "abc1");
        assert!(store.bot_named("p1", "ab").is_err(), "two ids start so");
        assert!(store.bot_named("p1", "nobody").is_err());
    }

    #[test]
    fn a_bot_is_kept_with_its_role_and_a_bot_from_before_has_none() {
        let (_dir, mut store) = store();
        project(&mut store, "p1");
        let before = store.create_bot("b1", "p1", "Old", "", None, None).unwrap();
        assert_eq!(before.role, None);
        let made = store
            .create_bot_as("b2", "p1", "Rev", "", Some(" Reviewer "), None, None, None)
            .unwrap();
        assert_eq!(made.role.as_deref(), Some("reviewer"));
        assert_eq!(store.bot("b2").unwrap().role.as_deref(), Some("reviewer"));
        let refused = store
            .create_bot_as("b3", "p1", "Odd", "", Some("janitor"), None, None, None)
            .unwrap_err();
        assert_eq!(refused.code, Code::Invalid);
        assert_eq!(store.bots("p1").unwrap().len(), 2);
        let effortful = store
            .create_bot_as("b4", "p1", "Deep", "", None, None, None, Some(" max "))
            .unwrap();
        assert_eq!(effortful.effort.as_deref(), Some("max"));
        let kept = store
            .change_bot(
                "b4",
                BotChange {
                    name: Some("Deeper".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(
            kept.effort.as_deref(),
            Some("max"),
            "an omitted effort stays"
        );
        let cleared = store
            .change_bot(
                "b4",
                BotChange {
                    effort: Some(None),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(cleared.effort, None);
        store.delete_bot("b4").unwrap();
        let changed = store
            .change_bot(
                "b2",
                BotChange {
                    role: Some(Some("ops".into())),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(changed.role.as_deref(), Some("ops"));
        let kept = store
            .change_bot(
                "b2",
                BotChange {
                    name: Some("Renamed".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(
            kept.role.as_deref(),
            Some("ops"),
            "a change that omits it keeps it"
        );
        assert!(
            store
                .change_bot(
                    "b2",
                    BotChange {
                        role: Some(Some("janitor".into())),
                        ..Default::default()
                    }
                )
                .is_err()
        );
        let cleared = store
            .change_bot(
                "b2",
                BotChange {
                    role: Some(None),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(cleared.role, None);
    }

    #[test]
    fn a_failed_mcp_write_rolls_back_grants_and_a_failed_cleanup_blocks_the_write() {
        let (_dir, mut store) = store();
        project(&mut store, "p1");
        store.create_bot("b1", "p1", "R", "", None, None).unwrap();
        store.set_bot_mcp_server("b1", "s1", true).unwrap();
        let error = store
            .clear_mcp_grants(&["s1"], || Err("write failed".into()))
            .unwrap_err();
        assert!(error.contains("write failed"));
        assert_eq!(store.bot("b1").unwrap().mcp_servers, ["s1"]);
        store.connection.execute_batch("CREATE TRIGGER refuse BEFORE DELETE ON bot_mcp_servers BEGIN SELECT RAISE(ABORT, 'cleanup failed'); END;").unwrap();
        let error = store
            .clear_mcp_grants(&["s1"], || panic!("must not write"))
            .unwrap_err();
        assert!(error.contains("cleanup failed"));
        assert_eq!(store.bot("b1").unwrap().mcp_servers, ["s1"]);
    }

    #[test]
    fn a_bot_has_no_mcp_server_until_one_is_turned_on_and_deleting_it_forgets_them() {
        let (_dir, mut store) = store();
        project(&mut store, "p1");
        let made = store.create_bot("b1", "p1", "R", "", None, None).unwrap();
        assert!(made.mcp_servers.is_empty());
        store.set_bot_mcp_server("b1", "s2", true).unwrap();
        store.set_bot_mcp_server("b1", "s1", true).unwrap();
        let on = store.set_bot_mcp_server("b1", "s1", true).unwrap();
        assert_eq!(on.mcp_servers, ["s1", "s2"]);
        assert_eq!(store.bots("p1").unwrap()[0].mcp_servers, ["s1", "s2"]);
        store.set_bot_mcp_server("b1", "s1", false).unwrap();
        let off = store.set_bot_mcp_server("b1", "s1", false).unwrap();
        assert_eq!(off.mcp_servers, ["s2"]);
        assert_eq!(
            store.set_bot_mcp_server("no", "s1", true).unwrap_err().code,
            Code::NotFound
        );
        store.delete_bot("b1").unwrap();
        let left: i64 = store
            .connection
            .query_row("SELECT COUNT(*) FROM bot_mcp_servers", [], |row| row.get(0))
            .unwrap();
        assert_eq!(left, 0);
    }

    #[test]
    fn deleting_a_bot_forgets_it() {
        let (_dir, mut store) = store();
        project(&mut store, "p1");
        store.create_bot("b1", "p1", "R", "", None, None).unwrap();
        assert_eq!(store.delete_bot("b1").unwrap().name, "R");
        assert!(store.bots("p1").unwrap().is_empty());
        assert_eq!(store.delete_bot("b1").unwrap_err().code, Code::NotFound);
    }

    #[test]
    fn deleting_a_bot_removes_the_schedule_that_tidies_it() {
        let (dir, mut store) = store();
        project(&mut store, "p1");
        store.create_bot("b1", "p1", "R", "", None, None).unwrap();
        let home = dir.path().to_path_buf();
        let bot = store.bot("b1").unwrap();
        let bot = tsumugi_model::bot::Bot { home, ..bot };
        assert!(crate::bots::tidy::schedule_nightly(&mut store, &bot, 1).unwrap());
        assert_eq!(store.tidy_schedules("b1").unwrap().len(), 1);
        store.delete_bot("b1").unwrap();
        assert!(store.tidy_schedules("b1").unwrap().is_empty());
    }

    #[test]
    fn a_task_is_led_only_by_a_bot_of_its_own_project() {
        let (dir, mut store) = store();
        project(&mut store, "p1");
        project(&mut store, "p2");
        store.create_bot("b1", "p1", "R", "", None, None).unwrap();
        store.create_bot("b2", "p2", "R", "", None, None).unwrap();
        let task = tsumugi_model::NewLocalIssue {
            id: tsumugi_model::SessionId::new().to_string(),
            dir: dir.path().to_path_buf(),
            title: "Task".into(),
            body: String::new(),
            project: Some("p1".into()),
            priority: Default::default(),
            after: Vec::new(),
            bot: Some("b1".into()),
        };
        let id = task.id.clone();
        store
            .add_project_task(task, Default::default(), Default::default(), None)
            .unwrap();
        let led = |store: &Store| store.local_issue_named(&id).unwrap().1.bot;
        assert_eq!(led(&store).as_deref(), Some("b1"));
        assert!(set_task_bot(&store.connection, &id, "p1", tsumugi_model::Set::To("b2")).is_err());
        set_task_bot(&store.connection, &id, "p1", tsumugi_model::Set::Clear).unwrap();
        assert_eq!(led(&store), None);
    }

    #[test]
    fn a_bot_has_no_connector_until_it_is_enabled_and_enabling_twice_changes_nothing() {
        let (_dir, mut store) = store();
        project(&mut store, "p1");
        store.create_bot("b1", "p1", "R", "", None, None).unwrap();
        assert!(store.bot("b1").unwrap().connectors.is_empty());
        store.set_bot_connector("b1", "google", true).unwrap();
        store.set_bot_connector("b1", "slack", true).unwrap();
        let again = store.set_bot_connector("b1", "slack", true).unwrap();
        // The catalog's order, not the order they were turned on in.
        assert_eq!(again.connectors, ["slack", "google"]);
        assert_eq!(store.bots("p1").unwrap()[0].connectors, ["slack", "google"]);
        let off = store.set_bot_connector("b1", "slack", false).unwrap();
        assert_eq!(off.connectors, ["google"]);
        assert_eq!(
            store
                .set_bot_connector("b1", "slack", false)
                .unwrap()
                .connectors,
            ["google"]
        );
    }

    #[test]
    fn an_unknown_connector_is_refused() {
        let (_dir, mut store) = store();
        project(&mut store, "p1");
        store.create_bot("b1", "p1", "R", "", None, None).unwrap();
        let error = store.set_bot_connector("b1", "jira", true).unwrap_err();
        assert_eq!(error.code, Code::Invalid);
        assert!(store.set_bot_connector("nobody", "slack", true).is_err());
    }

    #[test]
    fn deleting_a_bot_forgets_its_connectors() {
        let (_dir, mut store) = store();
        project(&mut store, "p1");
        store.create_bot("b1", "p1", "R", "", None, None).unwrap();
        store.set_bot_connector("b1", "slack", true).unwrap();
        store.delete_bot("b1").unwrap();
        let left: i64 = store
            .connection
            .query_row("SELECT COUNT(*) FROM bot_connectors", [], |row| row.get(0))
            .unwrap();
        assert_eq!(left, 0);
    }
}
