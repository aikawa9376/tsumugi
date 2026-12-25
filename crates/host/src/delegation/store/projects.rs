//! The projects the user names and the repositories each is made of, kept by
//! reference beside the tasks done on them.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rusqlite::{OptionalExtension, TransactionBehavior, params};
use tsumugi_model::project::{self, Member, Project, TaskMember};

use super::{Code, Error, Result, Store};

const ALL_PROJECTS: &str = "SELECT id, name, description, archived FROM projects ORDER BY seq";
const ALL_REPOSITORIES: &str =
    "SELECT alias, path, environment, project FROM project_repositories ORDER BY seq";
pub(super) const ALL_TASK_MEMBERS: &str =
    "SELECT alias, path, branch, base, ready, error, kept, issue FROM task_members ORDER BY seq";

pub(super) fn grouped<T>(
    db: &rusqlite::Connection,
    sql: &str,
    key: usize,
    read: fn(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
) -> Result<HashMap<String, Vec<T>>> {
    let mut query = db.prepare_cached(sql)?;
    let mut rows = query.query([])?;
    let mut all = HashMap::<String, Vec<T>>::new();
    while let Some(row) = rows.next()? {
        all.entry(row.get(key)?).or_default().push(read(row)?);
    }
    Ok(all)
}

impl Store {
    /// Keep a new project named `name`, with no repository yet.
    pub fn create_project(&mut self, id: &str, name: &str, description: &str) -> Result<Project> {
        refused(project::refuse_name(name))?;
        refused(project::refuse_description(description))?;
        self.connection.execute(
            "INSERT INTO projects (id, name, description) VALUES (?1, ?2, ?3)",
            params![id, name.trim(), description.trim()],
        )?;
        self.project(id)
    }

    /// Every project, archived ones too, in the order they were made.
    pub fn projects(&self) -> Result<Vec<Project>> {
        Ok(self.project_records()?.to_vec())
    }

    pub(super) fn project_records(&self) -> Result<Arc<[Project]>> {
        self.read_cached(&self.projects_cache, (), || {
            let mut query = self.connection.prepare_cached(ALL_PROJECTS)?;
            let mut projects = query
                .query_map([], read)?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let mut repositories = grouped(&self.connection, ALL_REPOSITORIES, 3, repository)?;
            let mut bots = self.bots_all()?;
            let mut triggers = self.triggers_all()?;
            for project in &mut projects {
                project.repositories = repositories.remove(&project.id).unwrap_or_default();
                project.bots = bots.remove(&project.id).unwrap_or_default();
                project.triggers = triggers.remove(&project.id).unwrap_or_default();
            }
            Ok(projects.into())
        })
    }

    /// The project of `id`.
    pub fn project(&self, id: &str) -> Result<Project> {
        let mut project = self
            .connection
            .query_row(
                "SELECT id, name, description, archived FROM projects WHERE id = ?1",
                [id],
                read,
            )
            .optional()?
            .ok_or_else(|| Error::new(Code::NotFound, format!("No project has the id {id}")))?;
        project.repositories = self.members(id)?;
        project.bots = self.bots(id)?;
        project.triggers = self.triggers(id)?;
        Ok(project)
    }

    /// The project `selector` names: its id, the start of its id, or its
    /// name, ignoring case. One that names none, or several, is refused.
    pub fn project_named(&self, selector: &str) -> Result<Project> {
        let selector = selector.trim();
        if selector.is_empty() {
            return Err(Error::new(
                Code::Invalid,
                "Name a project by its name or id",
            ));
        }
        let all = self.projects()?;
        if let Some(found) = all.iter().find(|p| p.id == selector) {
            return Ok(found.clone());
        }
        let by_name: Vec<_> = all
            .iter()
            .filter(|p| p.name.eq_ignore_ascii_case(selector))
            .collect();
        let matching: Vec<_> = if by_name.is_empty() {
            all.iter()
                .filter(|p| p.id.starts_with(&selector.to_ascii_lowercase()))
                .collect()
        } else {
            by_name
        };
        match matching.as_slice() {
            [] => Err(Error::new(
                Code::NotFound,
                format!("No project is named {selector}"),
            )),
            [one] => Ok((*one).clone()),
            _ => Err(Error::new(
                Code::Invalid,
                format!("{selector} names several projects; use its id"),
            )),
        }
    }

    /// The project of `id` called `name` and described by `description`,
    /// where they are given; what it is known by elsewhere does not change.
    pub fn describe_project(
        &mut self,
        id: &str,
        name: Option<&str>,
        description: Option<&str>,
    ) -> Result<Project> {
        if let Some(name) = name {
            refused(project::refuse_name(name))?;
        }
        if let Some(description) = description {
            refused(project::refuse_description(description))?;
        }
        let changed = self.connection.execute(
            "UPDATE projects SET name = COALESCE(?2, name), description = COALESCE(?3, description)
             WHERE id = ?1",
            params![id, name.map(str::trim), description.map(str::trim)],
        )?;
        found(changed, id)?;
        self.project(id)
    }

    /// The project of `id` archived, or brought back from its archive.
    pub fn archive_project(&mut self, id: &str, archived: bool) -> Result<Project> {
        let changed = self.connection.execute(
            "UPDATE projects SET archived = ?2 WHERE id = ?1",
            params![id, archived],
        )?;
        found(changed, id)?;
        self.project(id)
    }

    /// Add the repository whose primary checkout is at `path` to the project
    /// of `id` as `alias`. Nothing of the repository changes. A repository
    /// the project has already, or an alias it uses, is refused.
    pub fn add_project_repository(
        &mut self,
        id: &str,
        alias: &str,
        path: &Path,
        environment: Option<&str>,
    ) -> Result<Project> {
        refused(project::refuse_alias(alias))?;
        if !path.is_absolute() {
            return Err(Error::new(
                Code::Invalid,
                "A repository is an absolute directory",
            ));
        }
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let archived: bool = transaction
            .query_row("SELECT archived FROM projects WHERE id = ?1", [id], |row| {
                row.get(0)
            })
            .optional()?
            .ok_or_else(|| Error::new(Code::NotFound, format!("No project has the id {id}")))?;
        if archived {
            return Err(Error::new(Code::Refused, "This project is archived"));
        }
        let path = path.to_string_lossy();
        let environment = environment.unwrap_or_default();
        let taken: Option<(String, String)> = transaction
            .query_row(
                "SELECT path, environment FROM project_repositories
                 WHERE project = ?1 AND (alias = ?2 OR (path = ?3 AND environment = ?4))",
                params![id, alias, path, environment],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        match taken {
            Some((kept, kept_in)) if kept == path && kept_in == environment => {
                return Err(Error::new(
                    Code::Invalid,
                    "The project has this repository already",
                ));
            }
            Some(_) => {
                return Err(Error::new(
                    Code::Invalid,
                    format!("The project knows another repository as {alias}"),
                ));
            }
            None => {}
        }
        transaction.execute(
            "INSERT INTO project_repositories (project, alias, path, environment)
             VALUES (?1, ?2, ?3, ?4)",
            params![id, alias, path, environment],
        )?;
        transaction.commit()?;
        self.project(id)
    }

    /// The repository the project of `id` knows as `alias` taken out of it;
    /// the repository itself, and the worktrees made of it, stay.
    pub fn remove_project_repository(&mut self, id: &str, alias: &str) -> Result<Project> {
        let removed = self.connection.execute(
            "DELETE FROM project_repositories WHERE project = ?1 AND alias = ?2",
            params![id, alias],
        )?;
        if removed != 1 {
            self.project(id)?;
            return Err(Error::new(
                Code::NotFound,
                format!("The project has no repository {alias}"),
            ));
        }
        self.project(id)
    }

    fn members(&self, id: &str) -> Result<Vec<Member>> {
        let mut query = self.connection.prepare_cached(
            "SELECT alias, path, environment FROM project_repositories
             WHERE project = ?1 ORDER BY seq",
        )?;
        let rows = query.query_map([id], repository)?;
        rows.collect::<std::result::Result<_, _>>()
            .map_err(Into::into)
    }
}

/// What adding a repository to a task comes to before anything is made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Claim {
    /// Its worktree is made and set up already.
    Ready(TaskMember),
    /// Its worktree is to be made now, by whoever claimed it.
    Make(TaskMember),
}

impl Store {
    /// Claim the worktree of the repository `alias` for the task `issue`, at
    /// `path` on `branch`: one made already is handed back as it is, one that
    /// failed is claimed again, and one being made is refused, so the same
    /// worktree is never made twice. One made but gone since is claimed to be
    /// made anew.
    pub fn claim_task_member(
        &mut self,
        issue: &str,
        alias: &str,
        path: &Path,
        branch: &str,
    ) -> Result<Claim> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let kept = transaction
            .query_row(
                "SELECT alias, path, branch, base, ready, error, kept FROM task_members
                 WHERE issue = ?1 AND alias = ?2",
                params![issue, alias],
                member,
            )
            .optional()?;
        let claim = match kept {
            Some(kept) if kept.ready && kept.path.exists() => {
                // Its task is at work again, so it is no longer left behind.
                transaction.execute(
                    "UPDATE task_members SET kept = NULL WHERE issue = ?1 AND alias = ?2",
                    params![issue, alias],
                )?;
                Claim::Ready(TaskMember { kept: None, ..kept })
            }
            Some(kept) if kept.ready => {
                // Merged away or cleared since, while its task is still at
                // work: it is made anew, as a worktree never made is.
                transaction.execute(
                    "UPDATE task_members
                     SET ready = 0, base = '', error = NULL, kept = NULL
                     WHERE issue = ?1 AND alias = ?2",
                    params![issue, alias],
                )?;
                Claim::Make(TaskMember {
                    base: String::new(),
                    ready: false,
                    error: None,
                    kept: None,
                    ..kept
                })
            }
            Some(kept) if kept.error.is_none() => {
                return Err(Error::new(
                    Code::Refused,
                    format!("The worktree of {alias} is being made already"),
                ));
            }
            Some(kept) => {
                transaction.execute(
                    "UPDATE task_members SET error = NULL WHERE issue = ?1 AND alias = ?2",
                    params![issue, alias],
                )?;
                Claim::Make(TaskMember {
                    error: None,
                    ..kept
                })
            }
            None => {
                transaction.execute(
                    "INSERT INTO task_members (issue, alias, path, branch) VALUES (?1, ?2, ?3, ?4)",
                    params![issue, alias, path.to_string_lossy(), branch],
                )?;
                Claim::Make(TaskMember {
                    alias: alias.into(),
                    path: path.into(),
                    branch: branch.into(),
                    base: String::new(),
                    ready: false,
                    error: None,
                    kept: None,
                })
            }
        };
        transaction.commit()?;
        Ok(claim)
    }

    /// The worktree of `alias` for the task `issue` made from `base`, or not
    /// made for `error`.
    pub fn settle_task_member(
        &mut self,
        issue: &str,
        alias: &str,
        made: std::result::Result<&str, &str>,
    ) -> Result<TaskMember> {
        let (base, ready, error) = match made {
            Ok(base) => (Some(base), true, None),
            Err(error) => (None, false, Some(error)),
        };
        self.connection.execute(
            "UPDATE task_members SET base = COALESCE(?3, base), ready = ?4, error = ?5
             WHERE issue = ?1 AND alias = ?2",
            params![issue, alias, base, ready, error],
        )?;
        self.connection
            .query_row(
                "SELECT alias, path, branch, base, ready, error, kept FROM task_members
                 WHERE issue = ?1 AND alias = ?2",
                params![issue, alias],
                member,
            )
            .map_err(Into::into)
    }

    /// Forget the worktree of `alias` for the task `issue`, once it is gone,
    /// so asking for it again makes it anew.
    pub fn forget_task_member(&mut self, issue: &str, alias: &str) -> Result<()> {
        self.connection.execute(
            "DELETE FROM task_members WHERE issue = ?1 AND alias = ?2",
            params![issue, alias],
        )?;
        Ok(())
    }

    /// Say of the worktree of `alias` for the task `issue` why it stayed when
    /// the task ended, or none once nothing keeps it.
    pub fn keep_task_member(&mut self, issue: &str, alias: &str, why: Option<&str>) -> Result<()> {
        self.connection.execute(
            "UPDATE task_members SET kept = ?3 WHERE issue = ?1 AND alias = ?2",
            params![issue, alias, why],
        )?;
        Ok(())
    }

    pub(super) fn task_members_all(&self) -> Result<HashMap<String, Vec<TaskMember>>> {
        grouped(&self.connection, ALL_TASK_MEMBERS, 7, member)
    }

    /// The worktrees of the task `issue`, in the order they were claimed.
    pub fn task_members(&self, issue: &str) -> Result<Vec<TaskMember>> {
        let mut query = self.connection.prepare_cached(
            "SELECT alias, path, branch, base, ready, error, kept FROM task_members
             WHERE issue = ?1 ORDER BY seq",
        )?;
        let rows = query.query_map([issue], member)?;
        rows.collect::<std::result::Result<_, _>>()
            .map_err(Into::into)
    }
}

fn repository(row: &rusqlite::Row<'_>) -> rusqlite::Result<Member> {
    let environment: String = row.get(2)?;
    Ok(Member {
        alias: row.get(0)?,
        path: PathBuf::from(row.get::<_, String>(1)?),
        environment: (!environment.is_empty()).then_some(environment),
    })
}

fn member(row: &rusqlite::Row<'_>) -> rusqlite::Result<TaskMember> {
    Ok(TaskMember {
        alias: row.get(0)?,
        path: PathBuf::from(row.get::<_, String>(1)?),
        branch: row.get(2)?,
        base: row.get(3)?,
        ready: row.get(4)?,
        error: row.get(5)?,
        kept: row.get(6)?,
    })
}

fn read(row: &rusqlite::Row<'_>) -> rusqlite::Result<Project> {
    Ok(Project {
        id: row.get(0)?,
        name: row.get(1)?,
        description: row.get(2)?,
        repositories: Vec::new(),
        archived: row.get(3)?,
        folder: PathBuf::new(),
        bots: Vec::new(),
        triggers: Vec::new(),
    })
}

fn refused(refusal: Option<&'static str>) -> Result<()> {
    refusal.map_or(Ok(()), |why| Err(Error::new(Code::Invalid, why)))
}

fn found(changed: usize, id: &str) -> Result<()> {
    if changed == 1 {
        Ok(())
    } else {
        Err(Error::new(
            Code::NotFound,
            format!("No project has the id {id}"),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use super::{ALL_PROJECTS, ALL_REPOSITORIES};

    fn store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("state.sqlite3")).unwrap();
        (dir, store)
    }

    fn task(store: &mut Store) -> String {
        store.create_project("p1", "EC", "").unwrap();
        let new = tsumugi_model::NewLocalIssue {
            id: SessionId::new().to_string(),
            dir: "/tasks/t1".into(),
            title: "Edit users".into(),
            body: String::new(),
            project: Some("p1".into()),
            priority: Default::default(),
            after: Vec::new(),
            bot: None,
        };
        let id = new.id.clone();
        store.add_local_issue(new).unwrap();
        id
    }

    #[test]
    fn project_batches_keep_order_and_follow_both_writers() {
        use tsumugi_model::{Trigger, TriggerSource, connector};
        for count in [5, 40] {
            let (dir, mut store) = store();
            let mut expected = Vec::new();
            for n in (0..count).rev() {
                let id = format!("p{n}");
                store.create_project(&id, &id, "").unwrap();
                store
                    .add_project_repository(&id, "api", dir.path(), None)
                    .unwrap();
                for suffix in ["z", "a"] {
                    let bot = format!("b{n}{suffix}");
                    store.create_bot(&bot, &id, &bot, "", None, None).unwrap();
                    store
                        .set_bot_connector(&bot, connector::CATALOG[0].id, true)
                        .unwrap();
                    for server in ["z", "a"] {
                        store.set_bot_mcp_server(&bot, server, true).unwrap();
                    }
                }
                store
                    .set_trigger(&Trigger::new(
                        &id,
                        TriggerSource::GithubCheckFailed,
                        format!("b{n}z"),
                    ))
                    .unwrap();
                expected.push(store.project(&id).unwrap());
            }
            store.connection.flush_prepared_statement_cache();
            assert_eq!(store.projects().unwrap(), expected);
            let bots = super::super::bots::all_bots_sql();
            for sql in [
                ALL_PROJECTS,
                bots.as_str(),
                ALL_REPOSITORIES,
                super::super::bots::ALL_CONNECTORS,
                super::super::bots::ALL_SERVERS,
                super::super::triggers::ALL_TRIGGERS,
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
            let first = store.project_records().unwrap();
            assert!(Arc::ptr_eq(&first, &store.project_records().unwrap()));
            store.archive_project("p0", true).unwrap();
            let second = store.project_records().unwrap();
            assert!(!Arc::ptr_eq(&first, &second));
            assert!(second.last().unwrap().archived);
            let mut other = Store::open(&dir.path().join("state.sqlite3")).unwrap();
            other.archive_project("p0", false).unwrap();
            assert_eq!(store.projects().unwrap(), expected);
        }
    }

    #[test]
    fn a_task_s_worktree_is_made_once_and_handed_back_once_it_is() {
        let (dir, mut store) = store();
        let id = task(&mut store);
        let at = dir.path();
        let Claim::Make(claimed) = store
            .claim_task_member(&id, "api", at, "tsumugi/x")
            .unwrap()
        else {
            panic!("the first claim makes it");
        };
        assert!(!claimed.ready);
        let busy = store.claim_task_member(&id, "api", at, "tsumugi/x");
        assert_eq!(busy.unwrap_err().code, Code::Refused);
        let made = store.settle_task_member(&id, "api", Ok("abc")).unwrap();
        assert!(made.ready);
        assert_eq!(made.base, "abc");
        assert_eq!(
            store
                .claim_task_member(&id, "api", at, "tsumugi/x")
                .unwrap(),
            Claim::Ready(made.clone())
        );
        let (_, issue) = store.local_issue_named(&id).unwrap();
        assert_eq!(issue.members, [made]);
    }

    #[test]
    fn a_task_s_worktree_gone_while_its_task_is_at_work_is_made_anew() {
        let (dir, mut store) = store();
        let id = task(&mut store);
        let at = dir.path().join("api");
        std::fs::create_dir(&at).unwrap();
        store
            .claim_task_member(&id, "api", &at, "tsumugi/x")
            .unwrap();
        store.settle_task_member(&id, "api", Ok("abc")).unwrap();
        assert!(matches!(
            store
                .claim_task_member(&id, "api", &at, "tsumugi/x")
                .unwrap(),
            Claim::Ready(_)
        ));

        std::fs::remove_dir(&at).unwrap();

        let Claim::Make(claimed) = store
            .claim_task_member(&id, "api", &at, "tsumugi/x")
            .unwrap()
        else {
            panic!("a worktree that is gone is made anew");
        };
        assert!(!claimed.ready);
        assert_eq!(claimed.path, at);
        // Being made again, it is not made twice.
        let busy = store.claim_task_member(&id, "api", &at, "tsumugi/x");
        assert_eq!(busy.unwrap_err().code, Code::Refused);
        let made = store.settle_task_member(&id, "api", Ok("def")).unwrap();
        assert_eq!(made.base, "def");
    }

    #[test]
    fn a_task_s_worktree_forgotten_once_it_is_gone_is_made_anew() {
        let (_dir, mut store) = store();
        let id = task(&mut store);
        let at = Path::new("/tasks/t1/api");
        store
            .claim_task_member(&id, "api", at, "tsumugi/x")
            .unwrap();
        store.settle_task_member(&id, "api", Ok("abc")).unwrap();

        store.forget_task_member(&id, "api").unwrap();

        assert!(store.task_members(&id).unwrap().is_empty());
        assert!(matches!(
            store
                .claim_task_member(&id, "api", at, "tsumugi/x")
                .unwrap(),
            Claim::Make(_)
        ));
    }

    #[test]
    fn a_task_s_worktree_left_behind_says_why_until_its_task_works_again() {
        let (dir, mut store) = store();
        let id = task(&mut store);
        let at = dir.path();
        store
            .claim_task_member(&id, "api", at, "tsumugi/x")
            .unwrap();
        store.settle_task_member(&id, "api", Ok("abc")).unwrap();

        store
            .keep_task_member(&id, "api", Some("2 changed files"))
            .unwrap();
        assert_eq!(
            store.task_members(&id).unwrap()[0].kept.as_deref(),
            Some("2 changed files")
        );

        let Claim::Ready(again) = store
            .claim_task_member(&id, "api", at, "tsumugi/x")
            .unwrap()
        else {
            panic!("a worktree made is handed back");
        };
        assert_eq!(again.kept, None);
        assert_eq!(store.task_members(&id).unwrap()[0].kept, None);
    }

    #[test]
    fn a_task_s_worktree_that_failed_is_claimed_again_without_its_error() {
        let (_dir, mut store) = store();
        let id = task(&mut store);
        let at = Path::new("/tasks/t1/api");
        store
            .claim_task_member(&id, "api", at, "tsumugi/x")
            .unwrap();
        let failed = store
            .settle_task_member(&id, "api", Err("no disk"))
            .unwrap();
        assert_eq!(failed.error.as_deref(), Some("no disk"));
        let Claim::Make(again) = store
            .claim_task_member(&id, "api", at, "tsumugi/x")
            .unwrap()
        else {
            panic!("a failed worktree is made again");
        };
        assert_eq!(again.error, None);
        assert_eq!(store.task_members(&id).unwrap().len(), 1);
    }

    #[test]
    fn a_project_keeps_its_repositories_in_the_order_they_were_added() {
        let (_dir, mut store) = store();
        store.create_project("p1", " EC Platform ", "Shop").unwrap();
        store
            .add_project_repository("p1", "web", Path::new("/src/web"), None)
            .unwrap();
        let project = store
            .add_project_repository("p1", "api", Path::new("/src/api"), None)
            .unwrap();
        assert_eq!(project.name, "EC Platform");
        assert_eq!(project.description, "Shop");
        let aliases: Vec<_> = project
            .repositories
            .iter()
            .map(|m| m.alias.as_str())
            .collect();
        assert_eq!(aliases, ["web", "api"]);
        assert_eq!(store.projects().unwrap(), vec![project]);
    }

    #[test]
    fn a_project_refuses_a_repository_or_an_alias_it_has_already() {
        let (_dir, mut store) = store();
        store.create_project("p1", "EC", "").unwrap();
        store
            .add_project_repository("p1", "api", Path::new("/src/api"), None)
            .unwrap();
        let again = store.add_project_repository("p1", "backend", Path::new("/src/api"), None);
        assert_eq!(again.unwrap_err().code, Code::Invalid);
        let alias = store.add_project_repository("p1", "api", Path::new("/src/other"), None);
        assert_eq!(alias.unwrap_err().code, Code::Invalid);
        let bad = store.add_project_repository("p1", "../x", Path::new("/src/x"), None);
        assert_eq!(bad.unwrap_err().code, Code::Invalid);
        let relative = store.add_project_repository("p1", "x", Path::new("src/x"), None);
        assert_eq!(relative.unwrap_err().code, Code::Invalid);
        assert_eq!(store.project("p1").unwrap().repositories.len(), 1);
    }

    #[test]
    fn a_project_keeps_the_same_path_in_two_environments_as_two_repositories() {
        let (_dir, mut store) = store();
        store.create_project("p1", "EC", "").unwrap();
        store
            .add_project_repository("p1", "api", Path::new("/src/api"), None)
            .unwrap();
        let there = store
            .add_project_repository("p1", "api-there", Path::new("/src/api"), Some("work-mac"))
            .unwrap();
        assert_eq!(there.repositories[0].environment, None);
        assert_eq!(
            there.repositories[1].environment.as_deref(),
            Some("work-mac")
        );
        let again =
            store.add_project_repository("p1", "other", Path::new("/src/api"), Some("work-mac"));
        assert_eq!(again.unwrap_err().code, Code::Invalid);
    }

    #[test]
    fn one_repository_can_belong_to_several_projects() {
        let (_dir, mut store) = store();
        store.create_project("p1", "EC", "").unwrap();
        store.create_project("p2", "Admin", "").unwrap();
        for id in ["p1", "p2"] {
            store
                .add_project_repository(id, "api", Path::new("/src/api"), None)
                .unwrap();
        }
        assert!(
            store
                .projects()
                .unwrap()
                .iter()
                .all(|p| p.member("api").is_some())
        );
    }

    #[test]
    fn renaming_a_project_keeps_its_id_and_repositories() {
        let (_dir, mut store) = store();
        store.create_project("p1", "EC", "").unwrap();
        store
            .add_project_repository("p1", "api", Path::new("/src/api"), None)
            .unwrap();
        let renamed = store
            .describe_project("p1", Some("EC Platform"), None)
            .unwrap();
        assert_eq!(renamed.id, "p1");
        assert_eq!(renamed.name, "EC Platform");
        assert_eq!(renamed.repositories.len(), 1);
        assert!(store.describe_project("p1", Some(" "), None).is_err());
        assert_eq!(
            store
                .describe_project("nope", Some("x"), None)
                .unwrap_err()
                .code,
            Code::NotFound
        );
    }

    #[test]
    fn removing_a_repository_takes_out_only_its_reference() {
        let (_dir, mut store) = store();
        store.create_project("p1", "EC", "").unwrap();
        store
            .add_project_repository("p1", "api", Path::new("/src/api"), None)
            .unwrap();
        let project = store.remove_project_repository("p1", "api").unwrap();
        assert!(project.repositories.is_empty());
        assert_eq!(
            store
                .remove_project_repository("p1", "api")
                .unwrap_err()
                .code,
            Code::NotFound
        );
    }

    #[test]
    fn an_archived_project_is_kept_and_takes_no_new_repository() {
        let (_dir, mut store) = store();
        store.create_project("p1", "EC", "").unwrap();
        assert!(store.archive_project("p1", true).unwrap().archived);
        let added = store.add_project_repository("p1", "api", Path::new("/src/api"), None);
        assert_eq!(added.unwrap_err().code, Code::Refused);
        assert_eq!(store.projects().unwrap().len(), 1);
        assert!(!store.archive_project("p1", false).unwrap().archived);
    }

    #[test]
    fn a_project_is_named_by_its_id_its_name_or_the_start_of_its_id() {
        let (_dir, mut store) = store();
        store.create_project("ab12", "EC Platform", "").unwrap();
        store.create_project("ab34", "Admin", "").unwrap();
        assert_eq!(store.project_named("ab12").unwrap().id, "ab12");
        assert_eq!(store.project_named("ec platform").unwrap().id, "ab12");
        assert_eq!(store.project_named("ab3").unwrap().id, "ab34");
        assert_eq!(store.project_named("ab").unwrap_err().code, Code::Invalid);
        assert_eq!(store.project_named("zz").unwrap_err().code, Code::NotFound);
    }

    #[test]
    fn projects_outlive_the_store_that_kept_them() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.sqlite3");
        {
            let mut store = Store::open(&path).unwrap();
            store.create_project("p1", "EC", "").unwrap();
            store
                .add_project_repository("p1", "api", Path::new("/src/api"), None)
                .unwrap();
        }
        let store = Store::open(&path).unwrap();
        assert_eq!(store.project("p1").unwrap().repositories.len(), 1);
    }
}
