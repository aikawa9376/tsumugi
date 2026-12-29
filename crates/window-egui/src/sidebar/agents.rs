use super::{
    row::{Row, Target},
    summary,
};
use crate::pictures::Portrait;
use tsumugi_core::{icons::Icon, sidebar, state::ViewState};
use tsumugi_window_shared::{
    bot_picture,
    summary::{agent_meta, row_name},
};

pub fn row(view: &ViewState, agent: &sidebar::Row) -> Row {
    let env = &agent.key.environment;
    let session = agent.session.as_ref();
    let heading = agent.heading.is_some();
    let mut row = Row::new(
        Target::Agent(agent.key.clone()),
        row_name(agent),
        agent.depth,
    );
    row.icon = if heading || agent.children > 0 {
        if agent.open {
            Icon::ChevronDown
        } else {
            Icon::ChevronRight
        }
    } else {
        Icon::Circle
    };
    row.fold = heading || agent.children > 0;
    row.heading = heading;
    row.status = agent.standing.clone();
    if row.fold {
        row.counts = summary::counts(&agent.counts);
    }
    if !heading {
        row.meta = Some(agent_meta(agent));
    }
    if let Some(s) = session {
        row.unread = view.tree.completions.on(env).unread(s);
        row.since = s.working_since_ms;
        row.agent = Some(s.agent);
        row.portrait =
            bot_picture::of_session(view.hosts.work(env), s).map(|b| Portrait::new(env, b));
    }
    row
}
