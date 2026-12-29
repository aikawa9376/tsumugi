//! The details panel inside its frame: the tabs of what it describes, the
//! components of the tab shown or the row opened from them, and the foot.

use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use dioxus::prelude::*;
use tokio::sync::watch;
use tsumugi_core::actions::Action;
use tsumugi_core::msg::Msg;
use tsumugi_model::config::UsageSettings;
use tsumugi_model::time::now_ms;
use tsumugi_model::{Agent, Process, Session};

use super::changes::Repository;
pub(crate) use super::changes::Worktree;
pub(crate) use super::overview::LinkMenu;
use super::overview::OpenedRow;
use super::parts::RunView;
use crate::bridge::AppCtx;
use crate::details::{
    Component, Drill, Entry, Part, opened_agent, opened_task, parts, repository, runs,
    shown_session, stats, system_gauges, told_again_after,
};
use crate::icons::IconView;

/// The usage of the machine of the environment the tree is at, `shown`
/// when no row is selected, as its host last sampled it, of the meters
/// `meters` names.
pub(crate) fn machine_gauges(
    app: &AppCtx,
    shown: &tsumugi_model::EnvironmentId,
    meters: &UsageSettings,
) -> Vec<tsumugi_core::details::SystemGauge> {
    let at = app.tree.read().environment_at(shown);
    app.system_usage
        .read()
        .get(&at)
        .and_then(Option::as_ref)
        .map(|s| system_gauges(s, meters))
        .unwrap_or_default()
}

/// What a tab says when the pointer rests on it: its name, which its icon
/// alone does not tell, and the keys that show it.
pub(crate) fn tab_title(title: &str, keys: Option<&str>) -> String {
    match keys.filter(|k| !k.is_empty()) {
        Some(keys) => format!("{title} ({keys})"),
        None => title.to_string(),
    }
}

/// The action that shows the tab at `at`, counting from 0.
pub(crate) fn tab_action(at: usize) -> Action {
    Action::DetailsTab(u8::try_from(at + 1).unwrap_or(u8::MAX))
}

fn scroll_target(
    details: &tsumugi_core::details::Details,
) -> (bool, tsumugi_core::details::Drill, Option<crate::nav::Item>) {
    (
        details.shown.open,
        details.drill.clone(),
        details.shown.selected.clone(),
    )
}

fn interval(
    drill: &Drill,
    parts: &[Part],
    last_input: Option<u64>,
    opened_start: Option<u64>,
    now: u64,
) -> Option<Duration> {
    let opened = drill.shows_row();
    let listing = !opened && drill.spot().is_none();
    let visible = parts.iter().filter(|p| listing || p.foot);
    let timed = (opened && drill.process().is_none())
        || visible.clone().any(|p| p.placed.component.needs_clock());
    told_again_after(
        visible
            .flat_map(|p| p.rows.iter().filter_map(Entry::counts_from))
            .chain(last_input)
            .chain(opened_start),
        now,
        timed,
    )
}

fn set_interval(schedule: &watch::Sender<Option<Duration>>, next: Option<Duration>) -> bool {
    schedule.send_if_modified(|current| {
        if *current == next {
            return false;
        }
        *current = next;
        true
    })
}

async fn next_tick(changes: &mut watch::Receiver<Option<Duration>>) -> bool {
    loop {
        let delay = *changes.borrow_and_update();
        let changed = match delay {
            Some(delay) => tokio::select! {
                biased;
                changed = changes.changed() => changed,
                _ = tokio::time::sleep(delay) => return true,
            },
            None => changes.changed().await,
        };
        if changed.is_err() {
            return false;
        }
    }
}

#[component]
pub(crate) fn DetailsPanel(
    /// The worktree the details describe, while a window shows something.
    worktree: Option<PathBuf>,
    /// What the worktree is, for the changes and the log.
    kind: Worktree,
    /// When the shown session last took input through its console.
    live_input_ms: Option<u64>,
    /// The agent of what is shown, whose usage page its usage links.
    agent: Agent,
    /// The keys of each tab, by its place, as its title.
    tab_keys: Vec<String>,
    back_keys: String,
    on_kill: EventHandler<(Session, Process)>,
    on_menu: EventHandler<LinkMenu>,
) -> Element {
    let app = use_context::<AppCtx>();
    let mut clock = use_hook(|| CopyValue::new(now_ms()));
    let schedule = use_hook(|| watch::channel(None).0);
    use_future({
        let schedule = schedule.clone();
        let redraw = dioxus::core::schedule_update();
        move || {
            let mut changes = schedule.subscribe();
            let redraw = redraw.clone();
            async move {
                while next_tick(&mut changes).await {
                    clock.set(now_ms());
                    redraw();
                }
            }
        }
    });
    // Keep the row selected, and the tab shown, in view after they are drawn.
    let target = use_memo(move || scroll_target(&app.details.read()));
    use_effect(move || {
        if !target.read().0 {
            return;
        }
        document::eval(
            "requestAnimationFrame(() => {
               document.querySelectorAll('.details-scroll .selected')
                 .forEach((r) => r.scrollIntoView({ block: 'nearest' }));
               document.querySelectorAll('.app-panel.details .panel-tab.active')
                 .forEach((t) => t.scrollIntoView({ block: 'nearest', inline: 'nearest' }));
             });",
        );
    });
    // Removing the hidden subtree would discard local folds and snapshot selections.
    let last = use_hook(|| Rc::new(std::cell::RefCell::new(None::<Element>)));
    if !target.read().0 {
        set_interval(&schedule, None);
        return last.borrow().clone().unwrap_or_else(|| rsx! {});
    }
    let details = app.details.read().clone();
    let environment = details.shown.environment.clone();
    let hosts = app.hosts.read();
    let readings = app.readings.read();
    let work = details.shown.joined(&hosts, &readings);
    let tabs = details.shown.surface().tabs;
    let now = details.drill.tab().min(tabs.len().saturating_sub(1));
    let opened_repository = details.drill.spot().is_some();
    let view = repository(&details, work).filter(|v| worktree.as_ref() == Some(&v.worktree));
    let shown_kind = if worktree.is_none() {
        Worktree::None
    } else {
        kind
    };
    let listed = parts(&details, work);
    let opened_row = details.drill.shows_row();
    let last_input = listed
        .iter()
        .any(|p| {
            (p.foot || (!opened_row && !opened_repository))
                && p.placed.component == Component::Session
        })
        .then(|| {
            let session = shown_session(&details, work.map(|w| w.work()));
            session
                .and_then(|s| s.last_input_ms)
                .max(live_input_ms)
                .max(stats(&details, work).and_then(|s| s.last_user_ms))
        })
        .flatten();
    let opened_start = opened_agent(&details, work)
        .and_then(|agent| Entry::Agent(agent).counts_from())
        .or_else(|| opened_task(&details, work).and_then(|task| task.counts_from()));
    let at = now_ms();
    let next = interval(&details.drill, &listed, last_input, opened_start, at);
    // Refresh before the first frame after a sleep, but keep time props stable
    // when unrelated host updates reach the panel between ticks.
    if set_interval(&schedule, next) && next.is_some() {
        clock.set(at);
    }
    let (body, foot): (Vec<_>, Vec<_>) = runs(listed)
        .into_iter()
        .partition(|r| !r.first().and_then(|l| l.first()).is_some_and(|p| p.foot));
    let review = tabs.get(now).is_some_and(|tab| {
        tab.components
            .iter()
            .any(|p| matches!(p.component, Component::Changes | Component::Log))
    }) && shown_kind == Worktree::Repository;
    let issue = work
        .filter(|_| now == 0)
        .and_then(|w| details.shown.issue(w.work()));
    let panel = rsx! {
        if tabs.len() > 1 {
            div { class: "panel-tabs",
                for (at , tab) in tabs.into_iter().enumerate() {
                    button {
                        key: "{at}-{tab.title}",
                        class: match (at == now, tab.icon().is_some()) {
                            (true, true) => "panel-tab active",
                            (true, false) => "panel-tab active no-icon",
                            (false, true) => "panel-tab",
                            (false, false) => "panel-tab no-icon",
                        },
                        "aria-pressed": at == now,
                        title: tab_title(&tab.title, tab_keys.get(at).map(String::as_str)),
                        "aria-label": "{tab.title}",
                        onclick: move |_| app.dispatch(Msg::DetailsTab(at)),
                        if let Some(icon) = tab.icon() {
                            IconView { icon, size: 13 }
                        }
                        span { class: "panel-tab-label", "{tab.title}" }
                    }
                }
            }
        }
        div { class: "details-scroll",
            oncontextmenu: move |e: Event<MouseData>| {
                e.prevent_default();
                let p = e.client_coordinates();
                app.dispatch(Msg::MenuOpen {
                    x: p.x,
                    y: p.y,
                    target: if review {
                        tsumugi_core::overlay::context_menu::Target::Code
                    } else {
                        tsumugi_core::overlay::context_menu::Target::Panel
                    },
                    reach: tsumugi_core::overlay::context_menu::Reach::Here,
                });
            },
            if opened_repository {
                Repository { drill: details.drill.clone(), view, worktree: shown_kind, back_keys: back_keys.clone() }
            } else if opened_row {
                OpenedRow { now_ms: clock(), back_keys: back_keys.clone(), on_kill }
            } else {
                if let Some(issue) = issue {
                    strong { "{issue.record.title}" }
                    div { "{issue.record.body}" }
                } else if now == 0 && details.shown.project.is_none() {
                    crate::pull_comments::FailedChecks { environment:environment.clone() }
                }
                for run in body {
                    RunView {
                        key: "{run[0][0].place}-{run[0][0].placed.component.name()}",
                        run,
                        worktree: worktree.clone(),
                        kind: shown_kind,
                        live_input_ms,
                        agent,
                        now_ms: clock(),
                        on_kill,
                        on_menu,
                    }
                }
            }
        }
        if !foot.is_empty() {
            div { class: "details-foot",
                for run in foot {
                    RunView {
                        key: "foot-{run[0][0].place}-{run[0][0].placed.component.name()}",
                        run,
                        worktree: worktree.clone(),
                        kind: shown_kind,
                        live_input_ms,
                        agent,
                        now_ms: clock(),
                        on_kill,
                        on_menu,
                    }
                }
            }
        }
    };
    *last.borrow_mut() = Some(panel.clone());
    panel
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::details::{Listing, Placed};

    fn part(component: Component) -> Part {
        Part {
            placed: Placed::new(component),
            place: 0,
            at: 0,
            rows: vec![],
            foot: false,
            said: None,
        }
    }

    #[test]
    fn an_open_repository_keeps_only_the_visible_footer_clock_running() {
        let mut drill = Drill::new(0);
        let parts = [part(Component::Changes), part(Component::Log)];
        assert_eq!(interval(&drill, &parts, None, None, 0), None);
        let timed = [part(Component::Messages)];
        assert_eq!(
            interval(&drill, &timed, None, None, 0),
            Some(Duration::from_secs(30))
        );
        assert!(
            drill.open(&Listing::Files(vec![tsumugi_model::repository::Change {
                status: "M".into(),
                path: "a".into(),
                from: None,
            }]))
        );
        assert_eq!(interval(&drill, &timed, None, None, 0), None);
        let mut limit = part(Component::SessionLimit);
        limit.foot = true;
        assert_eq!(
            interval(&drill, &[part(Component::Changes), limit], None, None, 0),
            Some(Duration::from_secs(30))
        );
    }

    #[test]
    fn an_open_agent_counts_even_when_its_list_is_hidden() {
        let mut drill = Drill::new(0);
        let agent = tsumugi_model::subagents::Agent {
            call: "work".into(),
            id: None,
            description: "Work".into(),
            title: None,
            kind: None,
            prompt: String::new(),
            standing: tsumugi_model::subagents::Standing::Running,
            started_ms: Some(10),
            ended_ms: None,
            steps: vec![],
        };
        let start = Entry::Agent(agent.clone()).counts_from();
        assert!(drill.open(&Listing::Entries(vec![Entry::Agent(agent)])));
        assert_eq!(
            interval(&drill, &[], None, start, 60_009),
            Some(Duration::from_secs(2))
        );
        assert_eq!(
            interval(&drill, &[], None, start, 60_010),
            Some(Duration::from_secs(30))
        );
    }

    #[tokio::test(start_paused = true)]
    async fn starting_work_interrupts_a_long_sleep_and_closing_cancels_it() {
        use tokio::time::{sleep, timeout};
        let (schedule, mut changes) = watch::channel(None);
        let seconds = Duration::from_secs;
        assert!(timeout(seconds(60), next_tick(&mut changes)).await.is_err());
        let drill = Drill::new(0);
        let parts = [part(Component::Session)];
        set_interval(&schedule, interval(&drill, &parts, None, None, 100_000));
        let change = async {
            sleep(seconds(5)).await;
            set_interval(
                &schedule,
                interval(&drill, &parts, Some(105_000), None, 105_000),
            );
        };
        let before = tokio::time::Instant::now();
        let (tick, ()) = tokio::join!(next_tick(&mut changes), change);
        assert!(tick);
        assert!((seconds(7)..seconds(8)).contains(&before.elapsed()));
        let close = async {
            sleep(seconds(1)).await;
            set_interval(&schedule, None);
        };
        let (tick, ()) = tokio::join!(timeout(seconds(60), next_tick(&mut changes)), close);
        assert!(tick.is_err());
    }

    #[test]
    fn scroll_target_follows_the_tab_without_host_or_reading_dependencies() {
        let mut details = tsumugi_core::details::Details::default();
        let before = super::scroll_target(&details);
        details.drill = tsumugi_core::details::Drill::new(1);
        assert_ne!(before, super::scroll_target(&details));
    }

    #[test]
    fn a_tab_is_named_on_hover_with_the_keys_that_show_it() {
        assert_eq!(tab_title("History", Some("Mod+5")), "History (Mod+5)");
        assert_eq!(tab_title("History", Some("")), "History");
        assert_eq!(tab_title("History", None), "History");
    }
}
