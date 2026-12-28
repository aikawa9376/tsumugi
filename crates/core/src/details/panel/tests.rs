mod changes;
mod history;
mod layout;
mod machines;
mod navigation;
mod resources;
mod sessions;

const OVERVIEW: usize = 0;
const CHANGES: usize = 1;
const LOG: usize = 2;
const AGENTS: usize = 3;
const RESOURCES: usize = 4;
const TIMELINE: usize = 5;

/// The tabs the behaviour below is told against: one sheet each, as the
/// panel had them before it was arranged, so what Tsumugi ships may
/// change without these.
const CLASSIC: &str = "[panel.session]\n\
        foot = [\"context\", \"session-limit\", \"week-limit\", \"model-limits\", \"cpu\", \"gpu\", \"memory\", \"storage\"]\n\
        [[panel.session.tabs]]\ntitle = \"Overview\"\n\
        components = [\"session\", \"change\", { component = \"timeline\", shown = 3 }, \"running\", { component = \"about\", folded = true }]\n\
        [[panel.session.tabs]]\ntitle = \"Changes\"\ncomponents = [\"changes\"]\n\
        [[panel.session.tabs]]\ntitle = \"Log\"\ncomponents = [\"log\"]\n\
        [[panel.session.tabs]]\ntitle = \"Agents\"\ncomponents = [\"sessions\", \"messages\", \"subagents\"]\n\
        [[panel.session.tabs]]\ntitle = \"Resources\"\ncomponents = [\"artifacts\", \"images\", \"links\", \"files\"]\n\
        [[panel.session.tabs]]\ntitle = \"Timeline\"\ncomponents = [\"timeline\"]\n";

fn scenario() -> Scenario {
    Scenario::new().event(crate::config::testing::configured(CLASSIC))
}

/// The panel of a window that shows something.
fn of_window() -> Details {
    let mut details = Details::default();
    details.shown.described = true;
    details
}

use crate::testing::here;
use std::collections::BTreeMap;
use std::sync::Arc;

use tsumugi_model::Agent;
use tsumugi_model::links::{Peer, Touch};
use tsumugi_model::repository::{DiffKind, DiffLine, Listing as Read, Rev};
use tsumugi_model::subagents::{Agent as Subagent, Standing};
use tsumugi_model::testing::session;
use tsumugi_model::usage::{Limit, Severity, Window};
use tsumugi_protocol::{
    AgentsWork, ContextRead, ConversationRead, DetailsChange, RepositoryRead, Request,
};

use super::*;
use crate::content::Axis;
use crate::msg::Msg;
use crate::scenario::Scenario;
use crate::testing::{ListedBuilder, SnapshotBuilder, listed, patch, snapshot};
use crate::tree::Place;

/// The sessions the host lists, every one these tests show, outside git
/// in `/w`.
fn listing() -> ListedBuilder {
    let ids = ["a", "b", "s1", "s2", "session-one", "session-two"];
    listed().outside_git().sessions(ids.map(|id| {
        session(id)
            .cwd("/w")
            .session_id(format!("{id}-conversation"))
    }))
}

/// The focused window showing the session `id`, or nothing once it closes,
/// the middle left at the worktree it was in.
fn shown(id: Option<&str>, worktree: Option<&str>) -> Msg {
    match id {
        Some(id) => Msg::Show {
            thing: Tab::Session(here(), id.into()),
            place: worktree.map(|w| Place::at(&here(), w)),
            how: None,
        },
        None => Msg::Window(crate::actions::Action::TabClose),
    }
}

/// The host's word of `agent`, whose account has usage limits or not.
fn with_usage(agent: Agent, limits: bool) -> AgentsWork {
    AgentsWork {
        agents: vec![AgentFacts {
            agent,
            program: agent.key().into(),
            usage_url: None,
            usage_limits: limits,
        }],
    }
}

fn told(told: Told) -> Msg {
    Msg::DetailsShown(Box::new(told))
}

fn link(kind: LinkKind, target: &str) -> Link {
    Link {
        kind,
        target: target.into(),
        title: None,
        line: None,
    }
}

/// The host's first word: the sessions listed, and what was read of them.
fn work(details: DetailsWork) -> SnapshotBuilder {
    snapshot().listed(listing()).details(details)
}

fn read(id: &str, read: SessionRead) -> DetailsWork {
    DetailsWork {
        sessions: BTreeMap::from([(id.to_string(), read)]),
        ..Default::default()
    }
}

fn with_links(links: Links) -> SessionRead {
    SessionRead {
        links: Some(links),
        ..Default::default()
    }
}

fn watched(run: &Scenario) -> Vec<Sight> {
    run.effects()
        .iter()
        .filter_map(|e| match e {
            Effect::Host {
                request: Request::Watch(sight),
                ..
            } => Some((**sight).clone()),
            _ => None,
        })
        .collect()
}

fn local(run: &Scenario) -> Vec<Effect> {
    run.last_effects()
        .iter()
        .filter(|e| !matches!(e, Effect::Host { .. }))
        .cloned()
        .collect()
}

fn entries_of(run: &Scenario) -> Option<Listing> {
    entry_listing(&run.state().details, run.state().hosts.own_work())
}

fn listening(port: u16, host: &str) -> tsumugi_model::Port {
    tsumugi_model::Port {
        key: format!("\0port:{port}"),
        port,
        bind: "0.0.0.0".into(),
        host: host.into(),
        process: Process {
            key: format!("process-{port}"),
            pid: 100 + u32::from(port),
            name: "node".into(),
            ..Default::default()
        },
    }
}

const PORTS_TAB: &str =
    "[[panel.session.tabs]]\ntitle = \"Mine\"\ncomponents = [\"ports\", \"about\"]\n";

fn ports_run(ports: Vec<tsumugi_model::Port>) -> Scenario {
    let read_ports = SessionRead {
        ports: Some(ports),
        ..Default::default()
    };
    Scenario::new()
        .event(crate::config::testing::configured(PORTS_TAB))
        .event(work(read("a", read_ports)))
        .send(shown(Some("a"), None))
}

fn journal(ops: serde_json::Value) -> Vec<tsumugi_model::timeline::Entry> {
    vec![tsumugi_model::timeline::Entry {
        order: None,
        at_ms: 1,
        ops: serde_json::from_value(ops).unwrap(),
    }]
}

/// A tree `goal` whose task `a` is done, `b` in progress and `c` to do.
fn working() -> SessionRead {
    SessionRead {
        links: Some(Links::default()),
        timeline: Some(journal(serde_json::json!([
            {"op": "add", "id": "goal", "title": "Goal"},
            {"op": "add", "id": "a", "parent": "goal", "title": "A", "status": "completed"},
            {"op": "add", "id": "b", "parent": "goal", "title": "B", "status": "in_progress"},
            {"op": "add", "id": "c", "parent": "goal", "title": "C"},
        ]))),
        ..Default::default()
    }
}

fn selected_key(run: &Scenario) -> Option<String> {
    let Some(ref l @ Listing::Entries(ref entries)) = entries_of(run) else {
        return None;
    };
    let at = run.state().details.drill.selected(l)?;
    Some(match &entries[at] {
        Entry::Tree(card) => format!("tree {}", card.id),
        Entry::Task(line) => line.id.clone(),
        other => format!("{other:?}"),
    })
}

fn timeline_rows(run: &Scenario) -> usize {
    match entries_of(run) {
        Some(Listing::Entries(entries)) => entries.len(),
        _ => 0,
    }
}

fn leaf(kind: &str, id: &str, standing: &str, session: Option<&str>) -> serde_json::Value {
    serde_json::json!({
        "kind": kind, "id": id, "title": id.to_uppercase(), "standing": standing,
        "session": session,
    })
}

/// A session with a running node holding a finished one, a task not led
/// yet with a finished node left out, and the plan `working()` has.
fn rolled() -> SessionRead {
    let mut run = leaf("session", "run", "running", Some("s-run"));
    run["children"] = serde_json::json!([leaf("session", "old", "done", Some("s-old"))]);
    let mut waiting = leaf("task", "wait", "waiting", None);
    waiting["cut"] = serde_json::json!(2);
    SessionRead {
        rollup: Some(
            serde_json::from_value(serde_json::json!({
                "summary": {"running": 1, "waiting": 1, "done": 3},
                "nodes": [run, waiting],
            }))
            .unwrap(),
        ),
        ..working()
    }
}

fn below_rows(run: &Scenario) -> Vec<String> {
    let Some(Listing::Entries(entries)) = entries_of(run) else {
        return Vec::new();
    };
    entries
        .iter()
        .map(|e| match e {
            Entry::Below(Below::Summary(_)) => "summary".to_owned(),
            Entry::Below(Below::Node(card)) => {
                format!("{}{}", card.title, if card.folded { " +" } else { "" })
            }
            Entry::Below(Below::Cut(cut)) => cut.text(),
            Entry::Below(Below::Step(step)) => format!("step {}", step.line.id),
            Entry::Tree(card) => format!("tree {}", card.id),
            Entry::Task(line) => line.id.clone(),
            other => format!("{other:?}"),
        })
        .collect()
}

fn rollup_shown() -> Scenario {
    scenario()
        .event(work(read("a", rolled())))
        .send_all([shown(Some("a"), None), Msg::DetailsTab(TIMELINE)])
}

/// Trees `t1` to `t4`, each with a task to do, the newest last.
fn planned() -> SessionRead {
    let ops: Vec<serde_json::Value> = (1..=4)
            .flat_map(|n| {
                [
                    serde_json::json!({"op": "add", "id": format!("t{n}"), "title": format!("T{n}")}),
                    serde_json::json!({"op": "add", "id": format!("t{n}a"), "parent": format!("t{n}"), "title": "A"}),
                ]
            })
            .collect();
    SessionRead {
        links: Some(Links::default()),
        timeline: Some(journal(serde_json::Value::Array(ops))),
        ..Default::default()
    }
}

fn timeline_keys(run: &Scenario) -> Vec<String> {
    let Some(Listing::Entries(entries)) = entries_of(run) else {
        return Vec::new();
    };
    entries
        .iter()
        .filter_map(|e| match e {
            Entry::Tree(card) => Some(format!("tree {}", card.id)),
            Entry::Task(line) => Some(line.id.clone()),
            Entry::More {
                group: Group::Timeline,
                hidden,
            } => Some(format!("more {hidden}")),
            _ => None,
        })
        .collect()
}

/// Resources of `a` listing an image its console drew and, older, an
/// image file: rows Images heading, the drawn one, the file.
pub(crate) fn with_images() -> Scenario {
    let read_now = SessionRead {
        links: Some(Links {
            images: vec![tsumugi_model::links::ImageFile {
                path: "/w/plot.png".into(),
                touch: Touch::Edited,
                at_ms: Some(1),
            }],
            ..Default::default()
        }),
        thumbs: BTreeMap::from([("/w/plot.png".to_string(), None)]),
        ..Default::default()
    };
    scenario().event(work(read("a", read_now))).send_all([
        shown(Some("a"), Some("/w")),
        Msg::DetailsTab(RESOURCES),
        told(Told {
            drawn: vec![Shot::console(7, 64, 32, 5, None)],
        }),
    ])
}

pub(crate) fn drawn_tab() -> Tab {
    Tab::Drawn {
        environment: here(),
        session: "a".into(),
        id: 7,
        width: 64,
        height: 32,
    }
}

/// A file and an address the session `a` came across.
fn file_and_url() -> SessionRead {
    with_links(Links {
        urls: vec![link(LinkKind::Url, "https://a.dev")],
        files: vec![link(LinkKind::File(Touch::Read), "/w/a.rs")],
        ..Default::default()
    })
}

/// The session `a` shown with the panel made of the settings `panel`.
fn laid_out(panel: &str) -> Scenario {
    Scenario::new()
        .event(crate::config::testing::configured(panel))
        .event(work(read("a", file_and_url())))
        .send(shown(Some("a"), Some("/w")))
}

fn keys(listing: Option<Listing>) -> Vec<String> {
    match listing {
        Some(Listing::Entries(entries)) => entries
            .iter()
            .map(|e| match e {
                Entry::Heading { group, folded, .. } => {
                    format!(
                        "{}{}",
                        group.title(),
                        if *folded { " (folded)" } else { "" }
                    )
                }
                Entry::Link(l) => l.target.clone(),
                Entry::Pinned(r) => format!("pinned {}", r.target),
                other => format!("{other:?}"),
            })
            .collect(),
        _ => Vec::new(),
    }
}

fn kept(id: &str, title: &str, at_ms: u64) -> tsumugi_model::Past {
    tsumugi_model::Past {
        agent: Agent::Claude,
        id: id.into(),
        cwd: "/w".into(),
        title: title.into(),
        at_ms,
        command: format!("claude --resume {id}"),
        ..Default::default()
    }
}

const HISTORY_TAB: &str = "[[panel.session.tabs]]\ntitle = \"Mine\"\ncomponents = [\"history\", \"files\"]\n\
         [[panel.session.tabs]]\ntitle = \"Other\"\ncomponents = [\"files\"]\n";

/// The session `a` shown in `/w` with History in the panel, where the
/// host listed `pasts` for the worktree.
fn history_in(pasts: Vec<tsumugi_model::Past>) -> Scenario {
    let sight = tsumugi_protocol::PastSight {
        dir: Some("/w".into()),
    };
    Scenario::new()
        .event(crate::config::testing::configured(HISTORY_TAB))
        .event(work(read("a", file_and_url())).with(|w| w.past.listed = Some((sight, pasts))))
        .send(shown(Some("a"), Some("/w")))
}

fn past_rows(run: &Scenario) -> Vec<(String, Option<String>)> {
    match entries_of(run) {
        Some(Listing::Entries(entries)) => entries
            .iter()
            .filter_map(|e| match e {
                Entry::Past(p) => Some((p.past.id.clone(), p.session.clone())),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

fn issue_in(id: &str, dir: &str) -> tsumugi_model::LocalIssue {
    tsumugi_model::LocalIssue {
        state: tsumugi_model::LocalIssueState::Done,
        project: Some("p".into()),
        ..crate::testing::open_issue(id, dir)
    }
}

pub(crate) fn resource(project: &str, target: &str) -> tsumugi_model::Resource {
    tsumugi_model::Resource {
        id: format!("{project}{target}"),
        project: project.into(),
        target: target.into(),
        label: None,
        note: None,
    }
}

/// The session `a` shown in `/w` with the panel made of the settings
/// `panel`, where the projects keep `resources`.
pub(crate) fn pinned_in(panel: &str, resources: Vec<tsumugi_model::Resource>) -> Scenario {
    Scenario::new()
        .event(crate::config::testing::configured(panel))
        .event(work(read("a", file_and_url())).with(|w| w.tree.resources = resources))
        .send(shown(Some("a"), Some("/w")))
}

pub(crate) const PINNED_TAB: &str =
    "[[panel.session.tabs]]\ntitle = \"Mine\"\ncomponents = [\"pinned\", \"files\"]\n";

/// The Changes tab of `/w`, listing files git says have these statuses.
fn changing(files: &[(&str, &str)]) -> Scenario {
    let listed = files
        .iter()
        .map(|&(status, path)| change_of(status, path))
        .collect();
    scenario()
        .event(work(DetailsWork::default()))
        .send_all([shown(Some("a"), Some("/w")), Msg::DetailsTab(CHANGES)])
        .event(patch(2).change(DetailsChange::Repository {
            worktree: "/w".into(),
            read: RepositoryRead {
                spot: Spot::Files(Rev::WorkingCopy),
                listing: Ok(Read::Files(listed)),
                revision: None,
            },
        }))
}

fn change_of(status: &str, path: &str) -> tsumugi_model::repository::Change {
    tsumugi_model::repository::Change {
        status: status.into(),
        path: path.into(),
        from: None,
    }
}

fn git_effects(run: &Scenario) -> Vec<Effect> {
    run.last_effects()
        .iter()
        .filter(|e| matches!(e, Effect::Git { .. }))
        .cloned()
        .collect()
}

fn git(op: tsumugi_protocol::GitOp) -> Effect {
    Effect::Git {
        environment: here(),
        worktree: "/w".into(),
        op,
        prompt: false,
    }
}

/// The prompt's text taken, written for the session shown.
fn taken(text: &str) -> Msg {
    Msg::PromptTaken(Box::new(crate::prompt::send::Taken {
        tab: Some(Tab::Session(here(), "a".into())),
        text: text.into(),
        ..Default::default()
    }))
}

/// `changing` with the last commit's message read as `description`.
fn committed(description: &str) -> Scenario {
    changing(&[]).event(patch(3).change(DetailsChange::Repository {
        worktree: "/w".into(),
        read: RepositoryRead {
            spot: Spot::Files(Rev::WorkingCopy),
            listing: Ok(Read::Files(Vec::new())),
            revision: Some(tsumugi_model::repository::Revision {
                id: "x-full".into(),
                short: "x".into(),
                description: description.into(),
            }),
        },
    }))
}

fn with_pulls(pulls: &[(u64, &str)]) -> Scenario {
    let pull = |number: u64, head: &str| tsumugi_model::github::Item {
        number,
        pull: Some(tsumugi_model::github::Pull {
            head: head.into(),
            base: "trunk".into(),
            head_sha: String::new(),
            additions: 0,
            deletions: 0,
            changed_files: 0,
            review: None,
            requested: Vec::new(),
            checks: Default::default(),
        }),
        ..Default::default()
    };
    let mut repository = tsumugi_model::github::Repository::new("o/r");
    repository.pulls = Some(Ok(pulls
        .iter()
        .map(|&(number, head)| pull(number, head))
        .collect()));
    scenario()
        .event(snapshot().listed(listed().session(session("a").cwd("/r"))))
        .event(patch(2).change(tsumugi_protocol::TreeChange::GitHub {
            repository: "/r".into(),
            github: Some(Box::new(repository)),
        }))
        .send(shown(Some("a"), Some("/r")))
}

fn pull_op(base: Option<&str>, title: &str, body: &str, draft: bool) -> Effect {
    Effect::Git {
        environment: here(),
        worktree: "/w".into(),
        op: tsumugi_protocol::GitOp::CreatePull {
            base: base.map(Into::into),
            title: title.into(),
            body: body.into(),
            draft,
        },
        prompt: true,
    }
}

fn generating(run: &Scenario) -> Vec<Effect> {
    run.last_effects()
        .iter()
        .filter(|e| matches!(e, Effect::GenerateText { .. }))
        .cloned()
        .collect()
}

fn with_recipes(text: &str) -> impl FnOnce(&mut crate::state::ViewState) + '_ {
    move |state| state.config.settings = crate::settings::Settings::parse(text).unwrap()
}

fn written(run: &Scenario) -> Option<String> {
    run.last_effects().iter().find_map(|e| match e {
        Effect::PromptRestore { text, .. } => Some(text.clone()),
        _ => None,
    })
}

/// The Changes tab of `/w` once the host read where the branch stands.
fn branching(
    files: &[(&str, &str)],
    operation: Option<tsumugi_model::repository::Operation>,
    compared: Vec<tsumugi_model::repository::Change>,
) -> Scenario {
    use tsumugi_model::repository::{Branch, Compared as Status, Comparison, Head};
    let branch = Branch {
        head: Head::Branch("feature".into()),
        operation,
        chosen: None,
        comparison: Comparison {
            status: Status::Ready,
            base: Some("origin/main".into()),
            merge_base: Some("abc123".into()),
            ahead: 2,
            behind: 1,
            added: 7,
            removed: 3,
            files: compared,
        },
    };
    changing(files).event(patch(3).change(DetailsChange::Repository {
        worktree: "/w".into(),
        read: RepositoryRead {
            spot: Spot::Branch,
            listing: Ok(Read::Branch(Box::new(branch))),
            revision: None,
        },
    }))
}

fn rows(run: &Scenario) -> Vec<Entry> {
    match entries_of(run) {
        Some(Listing::Entries(rows)) => rows,
        other => panic!("no rows: {other:?}"),
    }
}

fn diff_opened(run: &Scenario) -> Option<Spot> {
    run.last_effects().iter().find_map(|e| match e {
        Effect::StartDiffEditor {
            spot, line: None, ..
        } => Some(spot.clone()),
        _ => None,
    })
}

fn commit_of(id: &str, subject: &str, parents: &[&str]) -> tsumugi_model::repository::Commit {
    tsumugi_model::repository::Commit {
        id: format!("{id}{}", "0".repeat(40 - id.len())),
        short: id.into(),
        subject: subject.into(),
        node: format!("{id}{}", "0".repeat(40 - id.len())),
        parents: parents.iter().map(|p| (*p).to_string()).collect(),
        ..Default::default()
    }
}

/// The Log tab of the worktree `/r/a` of the repository `/r`, which is
/// `o/r` on GitHub when `on_github`, listing `commits` with what git
/// has unfinished in the worktree.
fn logged(
    commits: Vec<tsumugi_model::repository::Commit>,
    operation: Option<tsumugi_model::repository::Operation>,
    on_github: bool,
) -> Scenario {
    use crate::testing::worktree;
    use tsumugi_model::repository::{Branch, Compared as Status, Comparison, Head};
    let branch = Branch {
        head: Head::Branch("a".into()),
        operation,
        chosen: None,
        comparison: Comparison {
            status: Status::Ready,
            base: None,
            merge_base: None,
            ahead: 0,
            behind: 0,
            added: 0,
            removed: 0,
            files: Vec::new(),
        },
    };
    let run = scenario().event(
        snapshot()
            .listed(
                listed()
                    .session(session("a").cwd("/r/a"))
                    .worktree(worktree("/r", "/r", "main"))
                    .worktree(worktree("/r/a", "/r", "a")),
            )
            .details(DetailsWork::default()),
    );
    let github = on_github.then(|| Box::new(tsumugi_model::github::Repository::new("o/r")));
    run.event(patch(2).change(tsumugi_protocol::TreeChange::GitHub {
        repository: "/r".into(),
        github,
    }))
    .send_all([shown(Some("a"), Some("/r/a")), Msg::DetailsTab(LOG)])
    .event(patch(3).change(DetailsChange::Repository {
        worktree: "/r/a".into(),
        read: RepositoryRead {
            spot: Spot::Log,
            listing: Ok(Read::Log(commits)),
            revision: None,
        },
    }))
    .event(patch(4).change(DetailsChange::Repository {
        worktree: "/r/a".into(),
        read: RepositoryRead {
            spot: Spot::Branch,
            listing: Ok(Read::Branch(Box::new(branch))),
            revision: None,
        },
    }))
}

fn three_commits() -> Vec<tsumugi_model::repository::Commit> {
    vec![
        commit_of("c3", "third", &["c2"]),
        commit_of("c2", "second \"quoted\"", &["c1"]),
        commit_of("c1", "first", &[]),
    ]
}

/// The cursor moved to the log's commit `n`.
fn on_commit(run: Scenario, n: usize) -> Scenario {
    let at = rows(&run)
        .iter()
        .position(|e| matches!(e, Entry::Commit(_)))
        .expect("the log lists commits");
    let mut run = run;
    for _ in 0..at + n {
        run = run.send(Msg::DetailsKey(Key::Down));
    }
    run
}

fn notice_of(run: &Scenario) -> Option<String> {
    run.last_effects().iter().find_map(|e| match e {
        Effect::Notice(text) => Some(text.clone()),
        _ => None,
    })
}

fn full(id: &str) -> String {
    commit_of(id, "", &[]).id
}

fn git_at(op: tsumugi_protocol::GitOp) -> Effect {
    Effect::Git {
        environment: here(),
        worktree: "/r/a".into(),
        op,
        prompt: false,
    }
}
