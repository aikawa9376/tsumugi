use super::facts::plural;
use super::{Entry, Group};
use crate::{content::Tab, icons::Icon};
use tsumugi_model::time::{ago, now_ms};
use tsumugi_model::{
    EnvironmentId, Session, TerminalSession,
    project::Project,
    repository::{Rev, Spot},
};
use tsumugi_protocol::TreeWork;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OverviewRow {
    pub key: String,
    pub label: String,
    pub tag: String,
    pub tone: &'static str,
    pub icon: Icon,
    pub group: Group,
    pub target: Option<Tab>,
    pub task: Option<String>,
    /// The report of a scheduled run it opens.
    pub report: Option<u64>,
    counts: Vec<(&'static str, usize)>,
}

/// Whether `s` runs in what `p` holds: a bot's home, a task's folder or a
/// repository of it.
pub fn belongs(p: &Project, w: &TreeWork, s: &Session) -> bool {
    p.bots
        .iter()
        .any(|b| b.is_home(s.started_dir()) || s.cwd.starts_with(&b.home))
        || w.local_issues.iter().any(|t| {
            t.project.as_ref() == Some(&p.id)
                && (t.session.as_ref() == Some(&s.id) || s.cwd.starts_with(&t.dir))
        })
        || w.tree()
            .workspace_of(&s.cwd)
            .is_some_and(|ws| p.includes_workspace(&ws.root))
        || p.repositories.iter().any(|m| s.cwd.starts_with(&m.path))
}

/// Whether `t` runs in what `p` holds, or was started by a session of it.
pub(super) fn terminal_belongs(p: &Project, w: &TreeWork, t: &TerminalSession) -> bool {
    p.bots.iter().any(|b| t.cwd.starts_with(&b.home))
        || w.local_issues
            .iter()
            .any(|i| i.project.as_ref() == Some(&p.id) && t.cwd.starts_with(&i.dir))
        || w.tree()
            .terminal(t.id)
            .is_some_and(|(ws, ..)| p.includes_workspace(&ws.root))
        || p.repositories.iter().any(|m| t.cwd.starts_with(&m.path))
        || t.opener.is_some_and(|opener| {
            w.sessions()
                .iter()
                .any(|s| s.delegation == Some(opener) && belongs(p, w, s))
        })
}

pub(super) fn checkout_rows(node: &tsumugi_model::WorktreeNode, env: &EnvironmentId) -> Vec<Entry> {
    let row = |key, label, tag, icon, target| {
        Entry::Overview(Box::new(OverviewRow {
            key,
            label,
            tag,
            icon,
            target: Some(target),
            group: Group::Running,
            tone: "",
            task: None,
            report: None,
            counts: vec![],
        }))
    };
    let sessions = node.sessions.iter().filter(|s| s.rest.is_none()).map(|s| {
        row(
            s.id.clone(),
            s.name.clone(),
            s.state.word().into(),
            Icon::Message,
            Tab::Session(env.clone(), s.id.clone()),
        )
    });
    let terminals = node.terminals.iter().filter(|t| t.running()).map(|t| {
        row(
            format!("terminal-{}", t.id),
            t.name.clone(),
            "terminal".into(),
            Icon::Terminal2,
            Tab::Terminal(env.clone(), t.id),
        )
    });
    sessions.chain(terminals).collect()
}

pub(super) fn project_rows(
    p: &Project,
    work: &tsumugi_protocol::WorkSnapshot,
    group: Group,
    e: &EnvironmentId,
) -> Vec<Entry> {
    let w = &work.tree;
    let mut rows = vec![];
    let session = |id: &str| Tab::Session(e.clone(), id.into());
    let mut add = |key: String,
                   label: String,
                   tag: String,
                   icon: Icon,
                   target: Option<Tab>,
                   task: Option<String>,
                   counts: Vec<(&'static str, usize)>| {
        let tone = match counts.first().map(|x| x.0) {
            Some("running" | "chatting") => "state-glyph run",
            Some("background") => "state-glyph behind",
            Some("waiting" | "dirty") => "state-glyph wait",
            Some("failed") => "state-glyph fail",
            Some("done" | "synced") => "state-glyph done",
            _ => "state-glyph idle",
        };
        rows.push(Entry::Overview(Box::new(OverviewRow {
            key,
            label,
            tag,
            icon,
            group,
            tone,
            target,
            task,
            report: None,
            counts,
        })));
    };
    match group {
        Group::ProjectSessions => {
            for s in w.sessions().iter().filter(|s| belongs(p, w, s)) {
                let state = match s.state.word() {
                    "working" => "running",
                    other => other,
                };
                add(
                    s.id.clone(),
                    s.name.clone(),
                    state.into(),
                    Icon::Message,
                    Some(session(&s.id)),
                    None,
                    vec![(state, 1)],
                );
            }
        }
        Group::ProjectTasks => {
            let mut tasks: Vec<_> = w
                .local_issues
                .iter()
                .filter(|t| {
                    t.project.as_ref() == Some(&p.id) && !t.hidden && !t.state.is_finished()
                })
                .collect();
            tasks.sort_by_key(|t| match t.state.word() {
                "running" | "starting" => 0,
                "waiting" => 1,
                "queued" => 2,
                _ => 3,
            });
            for t in tasks {
                let status = crate::tone::issue_status(t, Some(work));
                let target = t
                    .session
                    .as_deref()
                    .filter(|id| w.sessions().iter().any(|s| s.id == *id))
                    .map(session);
                add(
                    t.id.clone(),
                    format!("#{} {}", t.number, t.title),
                    status.display(),
                    Icon::ListTree,
                    target,
                    Some(t.id.clone()),
                    vec![(status.count_word(), 1)],
                );
            }
        }
        Group::ProjectRepositories => {
            for m in &p.repositories {
                let path = &m.path;
                let mut tags = vec![];
                let mut counts = vec![];
                if let Some(branch) = w.tree().workspace_of(path).and_then(|ws| ws.branch.clone()) {
                    tags.push(branch);
                }
                if w.marks
                    .get(path)
                    .is_some_and(|marks| marks.of(path, true).is_some())
                {
                    tags.push("dirty".into());
                    counts.push(("dirty", 1));
                }
                if let Some(st) = w.standings.get(path) {
                    tags.push(format!("↑{} ↓{}", st.ahead, st.behind));
                }
                if let Some(sync) = w.syncs.iter().find(|s| s.repository == *path) {
                    let state = if sync.error.is_some() {
                        "failed"
                    } else {
                        "synced"
                    };
                    tags.push(state.into());
                    counts.push((state, 1));
                }
                let unmerged = w
                    .local_issues
                    .iter()
                    .filter(|t| t.project.as_ref() == Some(&p.id))
                    .flat_map(|t| t.unmerged())
                    .filter(|(member, _)| member.alias == m.alias)
                    .count();
                if unmerged > 0 {
                    tags.push(format!("{unmerged} unmerged"));
                }
                add(
                    path.display().to_string(),
                    m.alias.clone(),
                    tags.join(" · "),
                    Icon::GitBranch,
                    Some(Tab::Diff {
                        environment: e.clone(),
                        worktree: path.clone(),
                        spot: Box::new(Spot::Files(Rev::WorkingCopy)),
                    }),
                    None,
                    counts,
                );
            }
        }
        Group::ProjectBots => {
            for b in &p.bots {
                let chat = w.sessions().iter().find(|s| b.is_home(s.started_dir()));
                let schedules = w
                    .schedules
                    .iter()
                    .filter(|s| s.enabled && s.target.bot_mode(&b.id).is_some())
                    .count();
                let state = if chat.is_some() {
                    "chatting"
                } else {
                    "offline"
                };
                let target = chat
                    .map(|s| session(&s.id))
                    .unwrap_or_else(|| Tab::BotHome {
                        environment: e.clone(),
                        project: p.id.clone(),
                        bot: b.id.clone(),
                    });
                add(
                    b.id.clone(),
                    b.name.clone(),
                    format!(
                        "{} · {state} · {}",
                        b.role.as_ref().unwrap_or(&b.description),
                        plural(schedules as u64, "schedule", "schedules")
                    ),
                    Icon::UsersGroup,
                    Some(target),
                    None,
                    vec![(state, 1), ("schedules", schedules)],
                );
            }
        }
        Group::ProjectReports => {
            let now = now_ms();
            rows.extend(
                w.reports
                    .iter()
                    .filter(|r| r.project.as_ref() == Some(&p.id))
                    .map(|report| {
                        let mut tags = vec![];
                        if report.unread {
                            tags.push("unread".to_owned());
                        }
                        tags.extend(report.bot.clone());
                        tags.push(ago(now.saturating_sub(report.at_ms)));
                        Entry::Overview(Box::new(OverviewRow {
                            key: format!("report {}", report.id),
                            label: report.title.clone(),
                            tag: tags.join(" · "),
                            tone: "",
                            icon: Icon::FileText,
                            group,
                            target: None,
                            task: None,
                            report: Some(report.id),
                            counts: vec![("unread", usize::from(report.unread))],
                        }))
                    }),
            );
        }
        _ => {}
    }
    rows
}

/// How many reports there are, how many unread, and the newest by name.
pub(super) fn reports_summary(rows: &[Entry]) -> String {
    let rows: Vec<_> = rows
        .iter()
        .filter_map(|row| match row {
            Entry::Overview(row) => Some(row),
            _ => None,
        })
        .collect();
    let Some(newest) = rows.first() else {
        return String::new();
    };
    let mut parts = vec![plural(rows.len() as u64, "report", "reports")];
    let unread: usize = rows.iter().flat_map(|r| &r.counts).map(|(_, n)| n).sum();
    if unread > 0 {
        parts.push(format!("{unread} unread"));
    }
    let when = newest.tag.rsplit(" · ").next().unwrap_or_default();
    parts.push(format!("{} ({when})", newest.label));
    parts.join(" · ")
}

pub(super) fn summary(group: Group, rows: &[Entry]) -> String {
    let mut counts = std::collections::BTreeMap::new();
    let mut n: u64 = 0;
    for row in rows {
        if let Entry::Overview(row) = row {
            n += 1;
            for (state, num) in &row.counts {
                *counts.entry(*state).or_insert(0) += *num;
            }
        }
    }
    let (one, many) = match group {
        Group::ProjectSessions => ("session", "sessions"),
        Group::ProjectTasks => ("task", "tasks"),
        Group::ProjectRepositories => ("repository", "repositories"),
        _ => ("bot", "bots"),
    };
    let mut parts = vec![plural(n, one, many)];
    parts.extend(
        counts
            .into_iter()
            .filter(|(_, n)| *n > 0)
            .map(|(state, n)| match state {
                "schedules" => plural(n as u64, "schedule", "schedules"),
                state => format!("{n} {state}"),
            }),
    );
    parts.join(" · ")
}

pub(super) fn bot_rows(
    bot: &tsumugi_model::bot::Bot,
    w: &TreeWork,
    group: Group,
    e: &EnvironmentId,
) -> Vec<Entry> {
    let mut rows = vec![];
    let mut add = |label: String, tag: String, icon: Icon, path: Option<std::path::PathBuf>| {
        let key = path
            .as_ref()
            .map_or_else(|| label.clone(), |p| p.display().to_string());
        rows.push(Entry::Overview(Box::new(OverviewRow {
            group,
            label,
            key,
            tag,
            icon,
            tone: "",
            target: path.map(|p| Tab::Viewer(e.clone(), p)),
            task: None,
            report: None,
            counts: vec![],
        })));
    };
    match group {
        Group::BotSetup => {
            for (name, value) in [
                (
                    "Profile",
                    bot.profile.as_deref().unwrap_or("default profile"),
                ),
                ("Model", bot.model.as_deref().unwrap_or("default")),
                ("Reasoning", bot.effort.as_deref().unwrap_or("default")),
                ("Home", &bot.home.display().to_string()),
            ] {
                add(name.into(), value.into(), Icon::Settings, None);
            }
        }
        Group::BotFiles => {
            for path in [bot.soul(), bot.memory()] {
                add(
                    path.file_name().unwrap().to_string_lossy().into_owned(),
                    String::new(),
                    Icon::FileText,
                    Some(path),
                );
            }
            for dir in w
                .entries
                .get(&bot.skills())
                .into_iter()
                .flatten()
                .filter(|f| f.dir)
            {
                let path = dir.path.join("SKILL.md");
                if w.entries
                    .get(&dir.path)
                    .is_some_and(|files| files.iter().any(|f| !f.dir && f.path == path))
                {
                    add(
                        dir.path
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned(),
                        "SKILL.md".into(),
                        Icon::Book,
                        Some(path),
                    );
                }
            }
        }
        Group::BotConnectors => {
            for name in &bot.connectors {
                add(name.clone(), "enabled".into(), Icon::World, None);
            }
        }
        Group::BotSchedules => {
            let mut tasks:Vec<_>=w.schedules.iter().filter(|s|s.target.bot_mode(&bot.id).is_some()||matches!(&s.target,tsumugi_model::ScheduleTarget::Tidy{bot:id} if id==&bot.id)).collect();
            tasks.sort_by_key(|s| s.next_ms.unwrap_or(u64::MAX));
            for schedule in tasks {
                let tag = if !schedule.enabled {
                    "disabled".into()
                } else if let Some(next) = schedule.next_ms {
                    format!(
                        "next {}",
                        tsumugi_model::time::until(
                            next.saturating_sub(tsumugi_model::time::now_ms())
                        )
                    )
                } else {
                    "enabled".into()
                };
                add(schedule.name.clone(), tag, Icon::BellUp, None);
            }
        }
        _ => {}
    }
    rows
}
pub(super) fn bot_summary(group: Group, rows: &[Entry]) -> String {
    let rows: Vec<_> = rows
        .iter()
        .filter_map(|e| {
            if let Entry::Overview(row) = e {
                Some(row)
            } else {
                None
            }
        })
        .collect();
    let n = rows.len();
    match group {
        Group::BotSetup => rows
            .iter()
            .take(3)
            .map(|r| r.tag.as_str())
            .filter(|t| *t != "default")
            .collect::<Vec<_>>()
            .join(" · "),
        Group::BotFiles => format!(
            "SOUL.md, MEMORY.md · {}",
            plural(n.saturating_sub(2) as u64, "skill", "skills")
        ),
        Group::BotConnectors => format!(
            "{} · {}",
            plural(n as u64, "connector", "connectors"),
            rows.iter()
                .take(3)
                .map(|r| r.label.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Group::BotSchedules => format!(
            "{} · {}",
            plural(n as u64, "schedule", "schedules"),
            rows.first().map_or("", |r| &r.tag)
        ),
        _ => String::new(),
    }
}

#[test]
fn bot_files_include_only_skills_with_an_entry_point() {
    let p = tsumugi_model::testing::project("p", "Shop")
        .bot("b", "Planner", "/bot")
        .build();
    let bot = &p.bots[0];
    let mut work = TreeWork::default();
    let skills = bot.skills();
    let dir = skills.join("review");
    let skill = dir.join("SKILL.md");
    work.entries.insert(
        skills.clone(),
        vec![
            tsumugi_model::files::Entry {
                path: dir.clone(),
                dir: true,
            },
            tsumugi_model::files::Entry {
                path: skills.join("empty"),
                dir: true,
            },
        ],
    );
    work.entries.insert(
        dir,
        vec![tsumugi_model::files::Entry {
            path: skill.clone(),
            dir: false,
        }],
    );
    let rows = bot_rows(bot, &work, Group::BotFiles, &crate::testing::here());
    assert_eq!(rows.len(), 3);
    assert!(
        matches!(&rows[2],Entry::Overview(r) if r.target == Some(Tab::Viewer(crate::testing::here(),skill)))
    );
}

#[test]
fn a_summary_counts_one_of_a_kind_in_the_singular() {
    let row = |group, counts| {
        Entry::Overview(Box::new(OverviewRow {
            key: "r".into(),
            label: "r".into(),
            tag: String::new(),
            tone: "",
            icon: Icon::Folder,
            group,
            target: None,
            task: None,
            report: None,
            counts,
        }))
    };
    let repository = row(Group::ProjectRepositories, vec![("dirty", 1)]);
    assert_eq!(
        summary(
            Group::ProjectRepositories,
            std::slice::from_ref(&repository)
        ),
        "1 repository · 1 dirty"
    );
    assert_eq!(
        summary(
            Group::ProjectRepositories,
            &[repository.clone(), repository]
        ),
        "2 repositories · 2 dirty"
    );
    let bot = row(Group::ProjectBots, vec![("chatting", 1), ("schedules", 1)]);
    assert_eq!(
        summary(Group::ProjectBots, &[bot]),
        "1 bot · 1 chatting · 1 schedule"
    );
    let session = row(Group::ProjectSessions, vec![("done", 1)]);
    assert_eq!(
        summary(Group::ProjectSessions, &[session]),
        "1 session · 1 done"
    );
    let task = row(Group::ProjectTasks, vec![]);
    assert_eq!(summary(Group::ProjectTasks, &[task]), "1 task");
}

#[test]
fn a_bot_summary_counts_one_of_a_kind_in_the_singular() {
    let row = |group, label: &str, tag: &str| {
        Entry::Overview(Box::new(OverviewRow {
            key: label.into(),
            label: label.into(),
            tag: tag.into(),
            tone: "",
            icon: Icon::Folder,
            group,
            target: None,
            task: None,
            report: None,
            counts: vec![],
        }))
    };
    let files = [
        row(Group::BotFiles, "SOUL.md", ""),
        row(Group::BotFiles, "MEMORY.md", ""),
        row(Group::BotFiles, "review", "SKILL.md"),
    ];
    assert_eq!(
        bot_summary(Group::BotFiles, &files),
        "SOUL.md, MEMORY.md · 1 skill"
    );
    let connector = [row(Group::BotConnectors, "Slack", "enabled")];
    assert_eq!(
        bot_summary(Group::BotConnectors, &connector),
        "1 connector · Slack"
    );
    let schedule = [row(Group::BotSchedules, "Review", "enabled")];
    assert_eq!(
        bot_summary(Group::BotSchedules, &schedule),
        "1 schedule · enabled"
    );
}

#[cfg(test)]
fn report(id: u64, project: &str, unread: bool) -> tsumugi_model::Report {
    tsumugi_model::Report {
        id,
        title: format!("Brief {id}"),
        at_ms: now_ms() - 2 * 60 * 60 * 1000,
        project: Some(project.into()),
        bot: Some("Planner".into()),
        issue: None,
        session: None,
        sequence: id,
        unread,
    }
}

#[test]
fn a_project_lists_its_own_reports_newest_first_and_none_when_it_has_none() {
    let project = tsumugi_model::testing::project("p", "Shop").build();
    let mut work = tsumugi_protocol::WorkSnapshot::default();
    work.tree.reports = vec![
        report(3, "p", true),
        report(2, "other", true),
        report(1, "p", false),
    ];
    let here = crate::testing::here();
    let rows = project_rows(&project, &work, Group::ProjectReports, &here);
    let shown: Vec<_> = rows
        .iter()
        .map(|row| match row {
            Entry::Overview(row) => (row.report, row.tag.starts_with("unread · Planner · ")),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(shown, [(Some(3), true), (Some(1), false)]);
    work.tree.reports.clear();
    assert!(project_rows(&project, &work, Group::ProjectReports, &here).is_empty());
}

#[test]
fn folded_reports_name_the_newest_and_say_how_many_are_unread() {
    let project = tsumugi_model::testing::project("p", "Shop").build();
    let mut work = tsumugi_protocol::WorkSnapshot::default();
    work.tree.reports = vec![report(2, "p", true), report(1, "p", false)];
    let here = crate::testing::here();
    let when = ago(2 * 60 * 60 * 1000);
    let rows = project_rows(&project, &work, Group::ProjectReports, &here);
    assert_eq!(
        reports_summary(&rows),
        format!("2 reports · 1 unread · Brief 2 ({when})")
    );
    work.tree.reports[0].unread = false;
    let rows = project_rows(&project, &work, Group::ProjectReports, &here);
    assert_eq!(
        reports_summary(&rows[..1]),
        format!("1 report · Brief 2 ({when})")
    );
}
