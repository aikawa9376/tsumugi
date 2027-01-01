use super::*;

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ProjectDetail {
    pub description: String,
    pub status: String,
    pub sessions: ProjectSection,
    pub tasks: ProjectSection,
    /// What its scheduled runs reported, the newest first.
    pub reports: Vec<crate::reports::ReportEntry>,
    pub repositories: ProjectSection,
    pub bots: ProjectSection,
    pub resources: ProjectSection,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ProjectSection {
    pub summary: String,
    pub rows: Vec<ProjectRow>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ProjectRow {
    pub id: String,
    pub title: String,
    pub detail: String,
    pub tone: MobileStatusTone,
}

#[derive(Default)]
struct Section {
    rows: Vec<ProjectRow>,
    counts: BTreeMap<&'static str, usize>,
}

impl Section {
    fn count(&mut self, state: &'static str, n: usize) {
        if n > 0 {
            *self.counts.entry(state).or_default() += n;
        }
    }
    fn finish(self, singular: &str, plural: &str) -> ProjectSection {
        let n = self.rows.len();
        let mut parts = vec![format!("{n} {}", if n == 1 { singular } else { plural })];
        parts.extend(
            self.counts
                .into_iter()
                .map(|(state, n)| format!("{n} {state}")),
        );
        ProjectSection {
            summary: parts.join(" · "),
            rows: self.rows,
        }
    }
}

impl ProjectDetail {
    pub(super) fn waiting_sessions(&self, attention: &std::collections::HashSet<&str>) -> u32 {
        self.sessions
            .rows
            .iter()
            .filter(|row| attention.contains(row.id.as_str()))
            .count() as u32
    }
}

pub(crate) struct Membership<'a> {
    project: &'a Project,
    issues: Vec<&'a LocalIssue>,
}

impl<'a> Membership<'a> {
    pub(crate) fn new(work: &'a WorkSnapshot, project: &'a Project) -> Self {
        let issues = work
            .tree
            .local_issues
            .iter()
            .filter(|issue| issue.project.as_ref() == Some(&project.id))
            .collect();
        Self { project, issues }
    }

    pub(crate) fn contains(
        &self,
        cwd: &Path,
        root: Option<&Path>,
        session: Option<&tsumugi_model::Session>,
    ) -> bool {
        let p = self.project;
        p.includes_workspace(cwd)
            || root.is_some_and(|path| p.includes_workspace(path))
            || p.repositories.iter().any(|m| cwd.starts_with(&m.path))
            || p.bots.iter().any(|bot| {
                (!bot.home.as_os_str().is_empty() && cwd.starts_with(&bot.home))
                    || session.is_some_and(|s| bot.is_home(s.started_dir()))
            })
            || self.issues.iter().any(|issue| {
                (!issue.dir.as_os_str().is_empty() && cwd.starts_with(&issue.dir))
                    || session.is_some_and(|s| issue.session.as_ref() == Some(&s.id))
            })
    }

    pub(crate) fn session(&self, work: &WorkSnapshot, session: &tsumugi_model::Session) -> bool {
        let root = work.tree.tree().workspace_of(&session.cwd);
        self.contains(
            &session.cwd,
            root.map(|ws| ws.root.as_path()),
            Some(session),
        )
    }
}

pub(super) fn detail(work: &WorkSnapshot, p: &Project) -> ProjectDetail {
    let w = &work.tree;
    let mut sessions = Section::default();
    let mut tasks = Section::default();
    let mut repositories = Section::default();
    let mut bots = Section::default();
    let mut resources = Section::default();
    let membership = Membership::new(work, p);
    let live = || w.sessions().iter().filter(|s| s.rest.is_none());
    for s in live().filter(|s| membership.session(work, s)) {
        let (label, tone) = crate::tone::session_state(&s.state);
        sessions.count(label, 1);
        sessions.rows.push(ProjectRow {
            id: s.id.clone(),
            title: s.name.clone(),
            detail: capitalized(label),
            tone,
        });
    }
    let mut issues = membership.issues;
    issues.retain(|t| !t.hidden && !t.state.is_finished());
    issues.sort_by_key(|t| match t.state {
        LocalIssueState::Running | LocalIssueState::Starting => 0,
        LocalIssueState::Waiting => 1,
        LocalIssueState::Queued => 2,
        _ => 3,
    });
    for t in issues {
        let status = tone::issue_status(t, Some(work));
        tasks.count(status.count_word(), 1);
        tasks.rows.push(ProjectRow {
            id: t.id.clone(),
            title: format!("#{} {}", t.number, t.title),
            detail: capitalized(&status.display()),
            tone: status.tone.into(),
        });
    }
    for m in &p.repositories {
        let path = &m.path;
        let mut tags = Vec::new();
        let mut tone = MobileStatusTone::Idle;
        if let Some(branch) = w.tree().workspace_of(path).and_then(|ws| ws.branch.clone()) {
            tags.push(branch);
        }
        if w.marks
            .get(path)
            .is_some_and(|marks| marks.of(path, true).is_some())
        {
            tags.push("dirty".into());
            repositories.count("dirty", 1);
            tone = MobileStatusTone::Attention;
        }
        if let Some(st) = w.standings.get(path) {
            tags.push(format!("↑{} ↓{}", st.ahead, st.behind));
        }
        if let Some(sync) = w.syncs.iter().find(|s| s.repository == *path) {
            let state = if sync.error.is_some() {
                tone = MobileStatusTone::Error;
                "failed"
            } else {
                "synced"
            };
            tags.push(state.into());
            repositories.count(state, 1);
        }
        repositories.rows.push(ProjectRow {
            id: path.display().to_string(),
            title: m.alias.clone(),
            detail: tags.join(" · "),
            tone,
        });
    }
    for b in &p.bots {
        let chatting = live().any(|s| b.is_home(s.started_dir()));
        let n = w
            .schedules
            .iter()
            .filter(|s| s.enabled && s.target.bot_mode(&b.id).is_some())
            .count();
        let state = if chatting { "chatting" } else { "offline" };
        bots.count(state, 1);
        bots.count("schedules", n);
        let role = b.role.as_ref().unwrap_or(&b.description);
        bots.rows.push(ProjectRow {
            id: b.id.clone(),
            title: b.name.clone(),
            detail: [role, state, &format!("{n} schedules")]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<&str>>()
                .join(" · "),
            tone: if chatting {
                MobileStatusTone::Working
            } else {
                MobileStatusTone::Idle
            },
        });
    }
    for r in w.resources.iter().filter(|r| r.project == p.folder) {
        resources.rows.push(ProjectRow {
            id: r.id.clone(),
            title: r.title(),
            detail: r
                .note
                .iter()
                .chain([&r.target])
                .cloned()
                .collect::<Vec<_>>()
                .join("\n"),
            tone: MobileStatusTone::Idle,
        });
    }
    ProjectDetail {
        description: p.description.clone(),
        status: if p.archived { "Archived" } else { "Active" }.into(),
        sessions: sessions.finish("session", "sessions"),
        tasks: tasks.finish("task", "tasks"),
        reports: w
            .reports
            .iter()
            .filter(|r| r.project.as_ref() == Some(&p.id))
            .cloned()
            .map(Into::into)
            .collect(),
        repositories: repositories.finish("repository", "repositories"),
        bots: bots.finish("bot", "bots"),
        resources: resources.finish("pinned", "pinned"),
    }
}
