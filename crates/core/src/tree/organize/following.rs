//! The tree's and the Agents panel's cursors following what the focused
//! window shows: a bot's Home Chat, its start screen, and the keys coming
//! into a panel.

use crate::actions::Action;
use crate::content::{Area, Tab};
use crate::msg::Msg;
use crate::scenario::Scenario;
use crate::sidebar::{NodeKey, Panel};
use crate::testing::{here, session_tab, show};
use crate::tree::Key;
use crate::tree::nav::{Item, ProjectPart};

use super::acting::{a_bot, a_bot_chatting, bot_row, perform};

fn bots_heading() -> Item {
    Item::ProjectPart(here(), "p1".into(), ProjectPart::Bots)
}

fn start_screen() -> Tab {
    Tab::BotHome {
        environment: here(),
        project: "p1".into(),
        bot: "b1".into(),
    }
}

/// `run` with the way to the bot's row open.
fn bots_open(run: Scenario) -> Scenario {
    let fold = |row| Msg::TreeFold { row, open: true };
    run.send(fold(Item::Project(here(), "p1".into())))
        .send(fold(bots_heading()))
}

/// What the last message asked for, but the watching the panel of the bot's
/// home asks of the host alongside.
fn asked(run: &Scenario) -> Vec<&crate::effect::Effect> {
    run.last_effects()
        .iter()
        .filter(|e| !matches!(e, crate::effect::Effect::Host { .. }))
        .collect()
}

fn tabs(run: &Scenario) -> usize {
    run.state().content.windows.tabs().len()
}

#[test]
fn clicking_a_bot_opens_its_only_home_chat() {
    let run = bots_open(a_bot(true)).send(Msg::RowClicked(bot_row()));
    assert_eq!(run.state().content.active(), Some(&session_tab("chat")));
    assert_eq!(run.state().content.focus, Area::Console);
}

#[test]
fn clicking_a_bot_without_a_home_chat_asks_to_start_one() {
    let run = bots_open(a_bot(false)).send(Msg::RowClicked(bot_row()));
    assert!(matches!(
        asked(&run).as_slice(),
        [crate::effect::Effect::ChangeProject {
            ask: tsumugi_protocol::Ask::OpenBotChat { fresh: false, .. },
            ..
        }]
    ));
}

#[test]
fn clicking_a_bot_with_several_home_chats_toggles_their_rows() {
    let run = bots_open(a_bot_chatting(&["chat", "other"]));
    let shown = |run: &Scenario| {
        run.state()
            .tree
            .rows()
            .contains(&Item::Session(here(), "chat".into()))
    };
    let before = shown(&run);
    let run = run.send(Msg::RowClicked(bot_row()));
    assert_ne!(shown(&run), before);
    let run = run.send(Msg::RowClicked(bot_row()));
    assert_eq!(shown(&run), before);
}

#[test]
fn the_cursor_follows_a_bot_s_only_home_chat_to_its_bot_row() {
    let run = bots_open(a_bot(true))
        .send(Msg::TreeSelect(None))
        .send(show(session_tab("chat")));
    assert_eq!(run.state().tree.selected, Some(bot_row()));
}

#[test]
fn the_cursor_follows_one_of_a_bot_s_several_home_chats_to_its_row_under_the_bot() {
    let run = bots_open(a_bot_chatting(&["chat", "other"]))
        .send(Msg::TreeFold {
            row: bot_row(),
            open: true,
        })
        .send(Msg::TreeSelect(None))
        .send(show(session_tab("other")));
    assert_eq!(
        run.state().tree.selected,
        Some(Item::Session(here(), "other".into()))
    );
}

#[test]
fn the_cursor_on_a_bot_s_row_shows_its_home_chat_where_one_runs() {
    let run = bots_open(a_bot(true))
        .send(Msg::Focus(Area::Sidebar))
        .send(Msg::TreeSelect(Some(bots_heading())))
        .send(Msg::TreeKey(Key::Down));
    assert_eq!(run.state().tree.selected, Some(bot_row()));
    assert_eq!(run.state().content.active(), Some(&session_tab("chat")));
    assert_eq!(tabs(&run), 0);
    let run = run.send(Msg::Focus(Area::Console));
    assert_eq!(tabs(&run), 1);
}

#[test]
fn the_cursor_on_a_bot_s_row_leaves_the_current_tab_alone_where_no_home_chat_runs() {
    let run = bots_open(a_bot(false))
        .send(show(session_tab("other")))
        .send(Msg::Focus(Area::Sidebar))
        .send(Msg::TreeSelect(Some(bots_heading())))
        .send(Msg::TreeKey(Key::Down));
    assert_eq!(run.state().tree.selected, Some(bot_row()));
    assert!(!run.state().content.windows.shows_anywhere(&start_screen()));
    assert_eq!(run.state().content.active(), Some(&session_tab("other")));
    assert_eq!(
        run.state().content.focus,
        Area::Sidebar,
        "the keys stay in the tree"
    );
}

#[test]
fn details_follow_the_bot_row_the_cursor_reaches_by_what_it_previews() {
    use crate::details::Subject;
    for chatting in [false, true] {
        let run = bots_open(a_bot(chatting))
            .send(Msg::Focus(Area::Sidebar))
            .send(Msg::TreeSelect(Some(bots_heading())))
            .send(Msg::TreeKey(Key::Down));
        assert_eq!(run.state().tree.selected, Some(bot_row()));
        let windows = &run.state().content.windows;
        let shown = &run.state().details.shown;
        // A bot not started opens no start screen on the way and is the
        // subject itself; a Home Chat running is only previewed, outside
        // the tab bar, and the session previewed is the subject.
        assert_eq!(windows.tabs().len(), 0);
        assert_eq!(windows.previewing(), chatting);
        assert_eq!(
            shown.subject(),
            if chatting {
                Subject::Session
            } else {
                Subject::Bot
            }
        );
        assert_eq!(shown.session.as_deref(), chatting.then_some("chat"));
    }
}

#[test]
fn the_start_screen_gives_way_to_the_home_chat_in_place_once_it_runs() {
    let run = bots_open(a_bot(false))
        .send(Msg::Focus(Area::Sidebar))
        .send(Msg::TreeSelect(Some(bots_heading())))
        .send(Msg::TreeKey(Key::Down))
        .send(show(start_screen()))
        .event(super::acting::bot_listing(&["chat"]));
    assert_eq!(run.state().content.active(), Some(&session_tab("chat")));
    assert_eq!(tabs(&run), 1);
    assert_eq!(run.state().tree.selected, Some(bot_row()));
}

#[test]
fn starting_from_the_start_screen_asks_the_work_host_as_opening_the_row_does() {
    let run = bots_open(a_bot(false))
        .send(show(start_screen()))
        .send(Msg::OpenRow {
            item: bot_row(),
            how: None,
            take_keys: true,
        });
    assert_eq!(
        asked(&run),
        [&crate::effect::Effect::ChangeProject {
            environment: here(),
            ask: tsumugi_protocol::Ask::OpenBotChat {
                id: "b1".into(),
                fresh: false,
                force: false
            },
        }]
    );
}

#[test]
fn choosing_a_session_or_a_bot_again_opens_no_second_window() {
    let open = |item| Msg::OpenRow {
        item,
        how: None,
        take_keys: true,
    };
    let run = bots_open(a_bot_chatting(&["chat"]))
        .send(open(bot_row()))
        .send(open(bot_row()))
        .send(Msg::TreeSelect(Some(bots_heading())))
        .send(Msg::TreeKey(Key::Down));
    assert_eq!(tabs(&run), 1);
    let run = a_bot_chatting(&["chat", "other"])
        .send(open(Item::Session(here(), "chat".into())))
        .send(open(Item::Session(here(), "other".into())))
        .send(open(Item::Session(here(), "chat".into())))
        .send(open(Item::Session(here(), "other".into())));
    assert_eq!(tabs(&run), 2);
}

#[test]
fn the_keys_coming_into_the_tree_put_its_cursor_on_the_session_shown() {
    let run = bots_open(a_bot(true))
        .send(show(session_tab("chat")))
        .send(Msg::Focus(Area::Console))
        .send(Msg::TreeSelect(Some(Item::Project(here(), "p1".into()))))
        .send(perform(Action::TreeFocus));
    assert_eq!(run.state().tree.selected, Some(bot_row()));
}

#[test]
fn the_keys_coming_into_the_tree_unfold_the_way_to_the_session_shown() {
    let run = a_bot(true)
        .send(show(session_tab("chat")))
        .send(Msg::Focus(Area::Console))
        .send(Msg::TreeFold {
            row: Item::Project(here(), "p1".into()),
            open: false,
        })
        .send(perform(Action::WindowPrev));
    assert_eq!(run.state().tree.selected, Some(bot_row()));
    assert!(run.state().tree.rows().contains(&bot_row()));
}

#[test]
fn the_keys_coming_into_the_tree_do_not_clear_its_filter() {
    let run = bots_open(a_bot(true))
        .send(show(session_tab("chat")))
        .send(Msg::Focus(Area::Console))
        .send(Msg::TreeFilter("nothing-is-called-this".into()))
        .send(Msg::TreeSelect(None))
        .send(perform(Action::WindowPrev));
    assert_eq!(run.state().tree.filter.as_str(), "nothing-is-called-this");
}

#[test]
fn the_keys_coming_into_the_tree_with_nothing_shown_leave_the_cursor() {
    let run = bots_open(a_bot(true))
        .send(Msg::Focus(Area::Console))
        .send(Msg::TreeSelect(Some(Item::Project(here(), "p1".into()))))
        .send(perform(Action::WindowPrev));
    assert_eq!(
        run.state().tree.selected,
        Some(Item::Project(here(), "p1".into()))
    );
}

#[test]
fn the_keys_coming_into_agents_put_its_cursor_on_the_session_shown() {
    let run = a_bot_chatting(&["chat", "other"])
        .send(Msg::SidebarPanel(Panel::Agents))
        .send(show(session_tab("chat")))
        .send(Msg::Focus(Area::Console))
        .send(Msg::SidebarSelect(NodeKey::session(here(), "other")))
        .send(perform(Action::WindowPrev));
    assert_eq!(
        run.state().sidebar.selected,
        Some(NodeKey::session(here(), "chat"))
    );
}

#[test]
fn switching_from_the_tree_to_agents_puts_its_cursor_on_the_session_opened_from_the_tree() {
    let run = a_bot_chatting(&["chat", "other"])
        .send(Msg::SidebarPanel(Panel::Agents))
        .send(Msg::SidebarSelect(NodeKey::session(here(), "other")))
        .send(Msg::SidebarPanel(Panel::Tree))
        .send(show(session_tab("chat")))
        .send(Msg::SidebarPanel(Panel::Agents));
    assert_eq!(
        run.state().sidebar.selected,
        Some(NodeKey::session(here(), "chat"))
    );
}

#[test]
fn the_keys_coming_into_agents_with_no_session_shown_leave_the_cursor() {
    let run = a_bot_chatting(&["chat", "other"])
        .send(Msg::SidebarPanel(Panel::Agents))
        .send(Msg::Focus(Area::Console))
        .send(Msg::SidebarSelect(NodeKey::session(here(), "other")))
        .send(perform(Action::WindowPrev));
    assert_eq!(
        run.state().sidebar.selected,
        Some(NodeKey::session(here(), "other"))
    );
}
