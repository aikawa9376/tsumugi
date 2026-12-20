use super::{Entry, Group};
use crate::{content::Tab, icons::Icon};
use tsumugi_model::{
    EnvironmentId, Session,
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
    counts: Vec<(&'static str, usize)>,
}

pub(super) fn belongs(p: &Project, w: &TreeWork, s: &Session) -> bool {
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

pub(super) fn project_rows(
    p: &Project,
    w: &TreeWork,
    group: Group,
    e: &EnvironmentId,
) -> Vec<Entry> {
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
            counts,
        })));
    };
    match group {
        Group::ProjectSessions => {
            for s in w.sessions().iter().filter(|s| belongs(p, w, s)) {
                let state = match s.state.word() {
                    "working" | "background" => "running",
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
                let target = t
                    .session
                    .as_deref()
                    .filter(|id| w.sessions().iter().any(|s| s.id == *id))
                    .map(session);
                add(
                    t.id.clone(),
                    format!("#{} {}", t.number, t.title),
                    t.state.word().into(),
                    Icon::ListTree,
                    target,
                    Some(t.id.clone()),
                    vec![(t.state.word(), 1)],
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
                        "{} · {state} · {schedules} schedules",
                        b.role.as_ref().unwrap_or(&b.description)
                    ),
                    Icon::UsersGroup,
                    Some(target),
                    None,
                    vec![(state, 1), ("schedules", schedules)],
                );
            }
        }
        _ => {}
    }
    rows
}

pub(super) fn summary(group: Group, rows: &[Entry]) -> String {
    let mut counts = std::collections::BTreeMap::new();
    let mut n = 0;
    for row in rows {
        if let Entry::Overview(row) = row {
            n += 1;
            for (state, num) in &row.counts {
                *counts.entry(*state).or_insert(0) += *num;
            }
        }
    }
    let mut parts = vec![format!("{n} {}", group.title().to_lowercase())];
    parts.extend(
        counts
            .into_iter()
            .filter(|(_, n)| *n > 0)
            .map(|(state, n)| format!("{n} {state}")),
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
        Group::BotFiles => format!("SOUL.md, MEMORY.md · {} skills", n.saturating_sub(2)),
        Group::BotConnectors => format!(
            "{n} connectors · {}",
            rows.iter()
                .take(3)
                .map(|r| r.label.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Group::BotSchedules => format!("{n} schedules · {}", rows.first().map_or("", |r| &r.tag)),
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
