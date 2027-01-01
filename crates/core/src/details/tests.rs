mod entries;
mod facts;

use super::*;

const OVERVIEW: usize = 0;
const CHANGES: usize = 1;
const LOG: usize = 2;

use tsumugi_model::repository::DiffKind;

use tsumugi_model::testing::{SessionBuilder, session};
use tsumugi_model::{Session, State, Wait};

fn process(pid: u32) -> tsumugi_model::Process {
    tsumugi_model::Process {
        key: format!("process-{pid}"),
        pid,
        name: format!("command-{pid}"),
        ..Default::default()
    }
}

fn fact(label: &'static str, value: &str) -> Fact {
    Fact {
        label,
        value: value.into(),
        tone: None,
        note: None,
    }
}

fn stats() -> tsumugi_model::ConversationStats {
    tsumugi_model::ConversationStats {
        model: Some("model-name".into()),
        effort: None,
        model_changed: false,
        token_pricing: None,
        tokens: Some(tsumugi_model::Tokens {
            input: 12_345_678,
            output: 45_210,
            cached: Some(10_100_000),
            cache_write: Some(250_000),
        }),
        last_user_ms: Some(1000),
        user_turns: 12,
        tool_calls: 340,
        context: Some((218_868, 1_000_000)),
        context_used: None,
    }
}

fn labels(facts: &[Fact]) -> Vec<&'static str> {
    facts.iter().map(|f| f.label).collect()
}

fn worktree_of_demo(branch: &str) -> Place {
    Place {
        checkout: Checkout::Worktree {
            repo: "demo".into(),
        },
        head: Some(Head::Branch(branch.into())),
        ..Place::default()
    }
}

fn head(place: &Place) -> Vec<(&'static str, String)> {
    let s = session("s").state(State::Idle).build();
    head_facts(
        &s,
        &tsumugi_model::ConversationStats::default(),
        None,
        place.operation,
    )
    .into_iter()
    .chain(place_facts(&s, place, None, None, None))
    .map(|f| (f.label, f.value))
    .collect()
}

fn labels_of(facts: &[(&'static str, String)]) -> Vec<&'static str> {
    facts.iter().map(|f| f.0).collect()
}

fn limit(window: Window, percent: f64, resets_ms: Option<u64>) -> Limit {
    Limit {
        window,
        percent,
        resets_ms,
        severity: Severity::Normal,
    }
}

const MIN: u64 = 60_000;

fn change(status: &str, path: &str) -> Change {
    Change {
        status: status.into(),
        path: path.into(),
        from: None,
    }
}

fn files(paths: &[&str]) -> Listing {
    Listing::Files(paths.iter().map(|p| change("M", p)).collect())
}

fn commit(id: &str, subject: &str) -> Commit {
    Commit {
        id: format!("{id}-full"),
        short: id.into(),
        subject: subject.into(),
        ..Default::default()
    }
}

fn log(ids: &[&str]) -> Listing {
    Listing::Log(ids.iter().map(|id| commit(id, "")).collect())
}

fn diff() -> Listing {
    Listing::Diff(vec![DiffLine {
        kind: DiffKind::Added,
        text: "+x".into(),
    }])
}

fn link(kind: LinkKind, target: &str, title: Option<&str>, line: Option<u32>) -> Link {
    Link {
        kind,
        target: target.into(),
        title: title.map(str::to_string),
        line,
    }
}

fn links(targets: &[&str]) -> Listing {
    Listing::Entries(
        targets
            .iter()
            .map(|t| Entry::Link(link(LinkKind::Url, t, None, None)))
            .collect(),
    )
}

fn heading(group: Group, count: usize, folded: bool) -> Entry {
    Entry::Heading {
        group,
        count,
        folded,
    }
}

/// The record a label stands for, the same each time it is asked for.
fn record(label: &str) -> Option<tsumugi_model::SessionId> {
    use std::hash::{Hash, Hasher};
    if label.is_empty() {
        return None;
    }
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    label.hash(&mut hasher);
    let hash = hasher.finish() & 0xffff_ffff_ffff;
    format!("00000000-0000-4000-8000-{hash:012x}").parse().ok()
}

/// A session `id` whose record is `own`, started by the one whose record is `from`.
fn live(id: &str, name: &str, own: &str, from: &str) -> Session {
    let s = session(id).name(name);
    let s = record(own).into_iter().fold(s, SessionBuilder::delegation);
    record(from)
        .into_iter()
        .fold(s, SessionBuilder::parent)
        .build()
}

fn peer(name: &str, sent: bool, received: bool) -> Peer {
    Peer {
        name: name.into(),
        sent,
        received,
    }
}

fn tied(name: &str, id: Option<&str>, ties: &[Tie]) -> Related {
    Related {
        name: name.into(),
        id: id.map(str::to_string),
        ties: ties.to_vec(),
        ..Default::default()
    }
}

fn standing(mut related: Related, state: &str, message: Option<&str>) -> Related {
    related.state = Some(state.into());
    related.message = message.map(str::to_string);
    related
}

fn agent(call: &str, description: &str, standing: Standing) -> Agent {
    Agent {
        call: call.into(),
        id: Some(format!("a-{call}")),
        description: description.into(),
        title: None,
        kind: Some("Explore".into()),
        prompt: "Look around.".into(),
        standing,
        started_ms: Some(1_000_000),
        ended_ms: None,
        steps: Vec::new(),
    }
}

fn drawn(id: u64, at_ms: u64) -> Shot {
    Shot::console(id, 64, 32, at_ms, None)
}

fn image_file(path: &str, at_ms: Option<u64>) -> Shot {
    Shot::file(path, Touch::Read, at_ms, None)
}
