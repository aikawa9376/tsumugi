//! The issue sheet keeps the place it was opened on while focus changes.
use tsumugi_model::LocalIssueState;

use crate::actions::Action;
use crate::content::{self, Area};
use crate::effect::Effect;
use crate::msg::Msg;
use crate::state::ViewState;
use crate::tree::{
    self, Place,
    nav::{self, Item},
};
use crate::update::step;

pub(crate) fn open(state: &mut ViewState) -> Vec<Effect> {
    show(state, false)
}

/// The sheet on its hand-over to a leader.
pub(crate) fn open_for_leader(state: &mut ViewState) -> Vec<Effect> {
    show(state, true)
}

/// Whether `action`, offered on an issue's row, does anything to one standing
/// so.
pub(crate) fn applies(action: &Action, state: LocalIssueState) -> bool {
    match action {
        Action::IssueEdit => state == LocalIssueState::Open,
        Action::IssueDone | Action::IssueClose => state.can_close(),
        Action::IssueReopen => state.can_reopen(),
        Action::TaskHide => state.can_hide(),
        _ => true,
    }
}

/// Do `action` to the issue `row` stands for, or say that it cannot be done as
/// the issue stands.
pub(crate) fn act(state: &mut ViewState, row: Option<Item>, action: Action) -> Vec<Effect> {
    use tsumugi_protocol::Ask;
    let (environment, id) = match row.as_ref().map(Item::own) {
        Some(Item::LocalIssue(environment, _, id) | Item::Task(environment, id)) => {
            (environment.clone(), id.clone())
        }
        _ => return Vec::new(),
    };
    let work = state.hosts.work(&environment);
    let Some(issue) = tree::listed_issues(work).iter().find(|i| i.id == id) else {
        return Vec::new();
    };
    if !applies(&action, issue.state) {
        let why = match action {
            Action::TaskHide => "Stop the task before hiding it",
            Action::IssueEdit => "Only an open issue can be edited",
            _ => "The issue's state does not allow this",
        };
        return step(state, Msg::Notice(why.into()));
    }
    let ask = match action {
        Action::IssueEdit => {
            let mut effects = show_issue(state, environment, id.clone());
            effects.extend(step(state, Msg::IssueEdit(Some(id))));
            return effects;
        }
        Action::IssueDone => Ask::DoneLocalIssue { id },
        Action::IssueClose => Ask::CloseLocalIssue { id },
        Action::IssueReopen => Ask::ReopenLocalIssue { id },
        Action::TaskHide => Ask::HideLocalIssue { id, hidden: true },
        _ => return Vec::new(),
    };
    vec![Effect::ChangeProject { environment, ask }]
}

pub(crate) fn show_issue(
    state: &mut ViewState,
    environment: tsumugi_model::EnvironmentId,
    id: String,
) -> Vec<Effect> {
    let Some(issue) = state
        .hosts
        .work(&environment)
        .and_then(|work| work.tree.local_issues.iter().find(|issue| issue.id == id))
    else {
        return Vec::new();
    };
    state.overlays.menu = None;
    state.overlays.local_issues = Some(crate::overlay::LocalIssues {
        place: Place::at(&environment, issue.dir.clone()),
        selected: Some(id),
        leader: false,
        attached: Vec::new(),
        editing: None,
        edit_attached: Vec::new(),
        trail: Vec::new(),
    });
    Vec::new()
}

/// Show `id` as the next of the trail: the issue the details are on stays
/// the way back. Where no issue is shown, it is shown as `show_issue` does.
pub(crate) fn visit_issue(
    state: &mut ViewState,
    environment: tsumugi_model::EnvironmentId,
    id: String,
) -> Vec<Effect> {
    let sheet = state.overlays.local_issues.as_ref();
    let from = sheet
        .and_then(|sheet| sheet.selected.clone())
        .filter(|from| *from != id);
    let mut trail = sheet.map(|sheet| sheet.trail.clone()).unwrap_or_default();
    let effects = show_issue(state, environment, id.clone());
    if let Some(sheet) = state
        .overlays
        .local_issues
        .as_mut()
        .filter(|sheet| sheet.selected.as_deref() == Some(id.as_str()))
    {
        trail.extend(from);
        sheet.trail = trail;
    }
    effects
}

/// Show the issue before the last visit again, if the work host still holds
/// it; one that is gone is skipped.
pub(crate) fn back(state: &mut ViewState) -> Vec<Effect> {
    let Some(sheet) = state.overlays.local_issues.as_ref() else {
        return Vec::new();
    };
    let environment = sheet.place.environment.clone();
    let mut trail = sheet.trail.clone();
    while let Some(id) = trail.pop() {
        let held = state
            .hosts
            .work(&environment)
            .is_some_and(|work| work.tree.local_issues.iter().any(|issue| issue.id == id));
        if held {
            let effects = show_issue(state, environment, id);
            if let Some(sheet) = state.overlays.local_issues.as_mut() {
                sheet.trail = trail;
            }
            return effects;
        }
    }
    Vec::new()
}

fn show(state: &mut ViewState, leader: bool) -> Vec<Effect> {
    let place = chosen_place(state);
    crate::form_drafts::show_issues(
        state,
        crate::overlay::LocalIssues {
            place,
            selected: None,
            leader,
            attached: Vec::new(),
            editing: None,
            edit_attached: Vec::new(),
            trail: Vec::new(),
        },
    )
}

/// Where the keys are asking for something to be done: the worktree
/// selected in the tree while it has the keys, or else the one the focused
/// window shows, or else the environment's home.
pub(crate) fn chosen_place(state: &ViewState) -> Place {
    let environment = content::focused_environment(state);
    let work = state.hosts.work(&environment);
    let selected_row = crate::sidebar::selected(state);
    let selected = selected_row
        .as_ref()
        .filter(|_| state.content.focus == Area::Sidebar)
        .and_then(|item| nav::place_of(tree::listed(work), item));
    selected
        .or_else(|| {
            state
                .content
                .place
                .clone()
                .filter(|p| p.environment == environment)
        })
        .unwrap_or_else(|| {
            let home = work
                .and_then(|w| w.config.configured.as_ref())
                .map(|c| c.home.clone())
                .unwrap_or_default();
            Place::at(&environment, home)
        })
}

#[cfg(test)]
pub(crate) mod tests {
    use tsumugi_model::{LocalIssue, LocalIssueState, Priority};

    use crate::msg::Msg;
    use crate::scenario::Scenario;
    use crate::testing::{here, listing};

    pub(crate) fn issue(id: &str) -> LocalIssue {
        LocalIssue {
            times: Default::default(),
            hidden: false,
            number: 0,
            members: Vec::new(),
            project: None,
            id: id.into(),
            dir: "/code".into(),
            title: id.into(),
            body: String::new(),
            state: LocalIssueState::Open,
            record: None,
            session: None,
            error: None,
            schedule: None,
            attempts: Vec::new(),
            priority: Priority::Normal,
            after: Vec::new(),
            bot: None,
            requester: None,
        }
    }

    fn run() -> Scenario {
        Scenario::new().event(
            listing(Vec::<tsumugi_model::Session>::new())
                .with(|work| work.tree.local_issues = vec![issue("a"), issue("b"), issue("c")]),
        )
    }

    fn shown(run: &Scenario) -> (Option<String>, Vec<String>) {
        let sheet = run.state().overlays.local_issues.as_ref().unwrap();
        (sheet.selected.clone(), sheet.trail.clone())
    }

    fn ids(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).into()).collect()
    }

    #[test]
    fn following_rows_of_the_tree_keeps_the_way_back_and_going_back_walks_it() {
        let run = run().send(Msg::LocalIssueShow(here(), "a".into()));
        assert_eq!(shown(&run), (Some("a".into()), Vec::new()));
        let run = run.send(Msg::LocalIssueVisit(here(), "b".into()));
        let run = run.send(Msg::LocalIssueVisit(here(), "c".into()));
        assert_eq!(shown(&run), (Some("c".into()), ids(&["a", "b"])));
        let run = run.send(Msg::LocalIssueBack);
        assert_eq!(shown(&run), (Some("b".into()), ids(&["a"])));
        let run = run.send(Msg::LocalIssueBack);
        assert_eq!(shown(&run), (Some("a".into()), Vec::new()));
        // Nowhere further back to go.
        assert_eq!(shown(&run.send(Msg::LocalIssueBack)).0, Some("a".into()));
    }

    #[test]
    fn showing_an_issue_from_elsewhere_starts_a_new_trail_and_a_visit_to_the_same_one_adds_nothing()
    {
        let run = run()
            .send(Msg::LocalIssueShow(here(), "a".into()))
            .send(Msg::LocalIssueVisit(here(), "a".into()));
        assert_eq!(shown(&run), (Some("a".into()), Vec::new()));
        let run = run
            .send(Msg::LocalIssueVisit(here(), "b".into()))
            .send(Msg::LocalIssueShow(here(), "c".into()));
        assert_eq!(shown(&run), (Some("c".into()), Vec::new()));
    }

    #[test]
    fn the_way_back_skips_an_issue_that_is_gone_and_a_visit_to_one_that_is_gone_stays() {
        let run = run()
            .send(Msg::LocalIssueShow(here(), "a".into()))
            .send(Msg::LocalIssueVisit(here(), "b".into()))
            .send(Msg::LocalIssueVisit(here(), "c".into()));
        let run = run.send(Msg::LocalIssueVisit(here(), "gone".into()));
        assert_eq!(shown(&run), (Some("c".into()), ids(&["a", "b"])));
        let run = run.with_state(|state| {
            let work = state.hosts.own_mut().work.as_mut().unwrap();
            work.tree.local_issues.retain(|issue| issue.id != "b");
        });
        let run = run.send(Msg::LocalIssueBack);
        assert_eq!(shown(&run), (Some("a".into()), Vec::new()));
    }
}
