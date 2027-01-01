use super::*;
use tsumugi_model::{EnvironmentId, github::Listing};

fn hints(f: Footer<'_>) -> Vec<String> {
    let km = Keymap::defaults();
    f.hints(&km).into_iter().map(|h| h.label).collect()
}

#[test]
fn waiting_is_conditional_and_the_last_hint_opens_help() {
    for waiting in [0, 2] {
        let labels = hints(Footer {
            waiting,
            ..Footer::new()
        });
        assert_eq!(
            labels.iter().any(|l| l.contains("next waiting")),
            waiting > 0
        );
        assert!(
            !labels
                .iter()
                .any(|l| l.contains("merge") || l.contains("to new tab"))
        );
        assert_eq!(labels.last().unwrap(), "help");
    }
}

#[test]
fn the_row_decides_what_opening_it_means() {
    let e = EnvironmentId::new("here");
    for (item, label) in [
        (Item::Session(e.clone(), "s".into()), "rename"),
        (Item::Bot(e.clone(), "p".into(), "b".into()), "start chat"),
        (Item::Project(e.clone(), "p".into()), "edit project"),
        (
            Item::File {
                environment: e.clone(),
                worktree: Default::default(),
                path: Default::default(),
                dir: false,
            },
            "Neovim",
        ),
        (
            Item::GitHubItem(e, Default::default(), Listing::Issues, 1),
            "GitHub",
        ),
    ] {
        assert!(
            hints(Footer {
                item: Some(&item),
                ..Footer::new()
            })
            .contains(&label.into()),
            "{label}"
        );
    }
}

#[test]
fn prefix_shows_the_remaining_keys_and_respects_overrides() {
    let km =
        Keymap::with_user("[global]\n\"Ctrl+q h\"=\"none\"\n\"Ctrl+q z\"=\"window.left\"").unwrap();
    let pending = [Chord::parse("Ctrl+q").unwrap().key()];
    let list = Footer {
        pending: &pending,
        ..Footer::new()
    }
    .hints(&km);
    assert!(list[0].label.contains("Ctrl+q"));
    let keys = list
        .iter()
        .find(|h| h.label == "move")
        .unwrap()
        .keys
        .as_ref()
        .unwrap();
    assert!(keys.split('/').any(|k| k == "z"));
    assert!(!keys.split('/').any(|k| k == "h"));
    assert!(list.iter().any(|h| h.label == "cancel"));
}

#[test]
fn details_follow_the_visible_component_and_back_takes_priority() {
    for (component, drill, label) in [
        (Component::Changes, false, "stage"),
        (Component::Log, false, "copy hash"),
        (Component::Changes, true, "back"),
        (Component::About, false, "copy"),
    ] {
        assert!(
            hints(Footer {
                area: Area::Details,
                component: Some(component),
                drill,
                ..Footer::new()
            })
            .contains(&label.into())
        );
    }
}

#[test]
fn insert_alone_offers_completion_and_only_when_available() {
    for (insert, suggestion) in [(false, true), (true, false), (true, true)] {
        let l = hints(Footer {
            area: Area::Prompt,
            insert,
            suggestion,
            ..Footer::new()
        });
        assert_eq!(l.contains(&"accept".into()), insert && suggestion);
        assert_eq!(l.contains(&"insert".into()), !insert);
    }
}

#[test]
fn viewers_and_conversations_have_their_own_actions() {
    let e = EnvironmentId::new("here");
    for (tab, conversation, label) in [
        (Tab::Board(e.clone()), false, "move"),
        (
            Tab::Diff {
                environment: e.clone(),
                worktree: Default::default(),
                spot: Box::new(tsumugi_model::repository::Spot::Stream(
                    tsumugi_model::repository::Rev::WorkingCopy,
                )),
            },
            false,
            "hunks",
        ),
        (
            Tab::GitHub {
                environment: e.clone(),
                repository: Default::default(),
                listing: Listing::Issues,
                number: 1,
            },
            false,
            "comment",
        ),
        (Tab::Session(e, "s".into()), true, "scroll"),
    ] {
        assert!(
            hints(Footer {
                area: Area::Console,
                shown: Some(&tab),
                conversation,
                ..Footer::new()
            })
            .contains(&label.into())
        );
    }
}

impl Footer<'_> {
    fn new() -> Self {
        Self {
            area: Area::Sidebar,
            program: None,
            normal: false,
            floating: false,
            shown: None,
            panel: Panel::Tree,
            item: None,
            chats: 0,
            can_end_chat: true,
            agent_selected: true,
            waiting: 0,
            component: None,
            drill: false,
            pending: &[],
            repeat: None,
            agent: None,
            conversation: false,
            insert: false,
            suggestion: false,
            side_chat: false,
            question: false,
            secrets: false,
            dialog: false,
            answering: false,
            direct: false,
            next: false,
            reading: false,
            filtering: false,
        }
    }
}

#[test]
fn the_active_session_supplies_suggestions_for_the_footer() {
    use crate::{
        msg::Msg,
        scenario::Scenario,
        testing::{here, listed, snapshot},
        tree::Place,
    };
    let run = Scenario::new()
        .event(
            snapshot().listed(
                listed()
                    .outside_git()
                    .session(tsumugi_model::testing::session("s1").cwd("/w")),
            ),
        )
        .send(Msg::Show {
            thing: Tab::Session(here(), "s1".into()),
            place: Some(Place::at(&here(), "/w")),
            how: None,
        });
    let mut state = run.state().clone();
    state.content.focus = Area::Prompt;
    state.prompt.mode = ("insert", "INSERT");
    assert!(
        crate::settle::sight(&state, &here())
            .suggestions
            .contains("s1")
    );
    state.config.settings.suggestions.generator = Some(Default::default());
    assert!(crate::settle::sight(&state, &here()).suggestions.is_empty());
}

#[test]
fn unbound_and_shadowed_keys_do_not_leak_from_later_contexts() {
    let km=Keymap::with_user("[tree]\n\"/\"=\"none\"\n\"Mod+f\"=\"none\"\n\"F1\"=\"none\"\n\"z\"=\"session.new\"\n\"n\"=\"none\"").unwrap();
    let list = Footer::new().hints(&km);
    assert!(
        !list
            .iter()
            .any(|h| matches!(h.label.as_str(), "filter" | "help"))
    );
    assert!(list.iter().any(|h| h.keys.as_deref() == Some("z")));
}

#[test]
fn repeat_and_filter_hide_unrelated_actions() {
    let repeat = Repeat {
        before: vec![Chord::parse("Ctrl+q").unwrap().key()],
        steps: crate::actions::Steps::WindowSize,
    };
    let list = Footer {
        repeat: Some(&repeat),
        ..Footer::new()
    }
    .hints(&Keymap::defaults());
    assert!(list.iter().any(|h| h.keys.as_deref() == Some(">")));
    assert!(!list.iter().any(|h| h.label == "move"));
    assert_eq!(
        hints(Footer {
            filtering: true,
            ..Footer::new()
        }),
        ["keep filter", "clear filter"]
    );
}

#[test]
fn neovim_only_gets_keys_left_to_it_by_the_window() {
    let km=Keymap::with_user("[console]\n\"j\"=\"none\"\n\"k\"=\"prompt.write\"\n[prompt]\n\"@\"=\"none\"\n\"Tab\"=\"none\"\n\"Ctrl+Enter\"=\"none\"").unwrap();
    let tab = Tab::Session(EnvironmentId::new("here"), "s".into());
    let list = Footer {
        area: Area::Console,
        shown: Some(&tab),
        ..Footer::new()
    }
    .hints(&km);
    assert!(!list.iter().any(|h| h.keys.as_deref() == Some("j/k")));
    let list = Footer {
        area: Area::Prompt,
        insert: true,
        suggestion: true,
        ..Footer::new()
    }
    .hints(&km);
    assert!(
        !list
            .iter()
            .any(|h| matches!(h.label.as_str(), "files" | "accept" | "send"))
    );
}

#[test]
fn a_session_s_console_names_i_to_type_in_it_live_and_read() {
    let km = Keymap::defaults();
    let session = Tab::Session(EnvironmentId::new("here"), "s".into());
    for reading in [false, true] {
        let hints = Footer {
            area: Area::Console,
            shown: Some(&session),
            reading,
            ..Footer::new()
        }
        .hints(&km);
        let hint = hints.iter().find(|h| h.label == "type here").unwrap();
        assert_eq!(hint.keys.as_deref(), Some("i"), "{reading}");
    }
}

#[test]
fn escape_names_the_prompt_only_when_it_is_available() {
    let session = Tab::Session(EnvironmentId::new("here"), "s".into());
    for (direct, answering, keys, label) in [
        (true, false, "Esc", "read"),
        (false, false, "q", "live"),
        (false, false, "Esc", "prompt"),
        (false, true, "q/Esc", "live"),
    ] {
        let hints = Footer {
            area: Area::Console,
            shown: Some(&session),
            reading: !direct,
            direct,
            answering,
            ..Footer::new()
        }
        .hints(&Keymap::defaults());
        assert!(
            hints
                .iter()
                .any(|h| h.label == label && h.keys.as_deref() == Some(keys))
        );
    }
}

#[test]
fn questions_reading_and_passing_replace_the_normal_hints() {
    for (question, reading, direct, first) in [
        (true, false, false, "choose"),
        (false, true, false, "live"),
        (false, false, true, "read"),
    ] {
        let labels = hints(Footer {
            area: Area::Console,
            question,
            reading,
            direct,
            waiting: 3,
            ..Footer::new()
        });
        assert_eq!(labels[0], first);
        assert!(!labels.iter().any(|l| l.contains("waiting")));
    }
}

#[test]
fn a_question_for_secrets_offers_no_number_to_choose() {
    let labels = hints(Footer {
        area: Area::Console,
        question: true,
        secrets: true,
        ..Footer::new()
    });
    assert_eq!(labels, ["answer", "keys back"]);
}

#[test]
fn g_shows_tree_continuations_and_no_window_commands() {
    let pending = [Key::new("g")];
    let list = Footer {
        pending: &pending,
        ..Footer::new()
    }
    .hints(&Keymap::defaults());
    assert!(list.iter().any(|h| h.keys.as_deref() == Some("g")));
    assert!(!list.iter().any(|h| h.label == "move"));
}

#[test]
fn the_bot_row_opens_one_chat_and_expands_several() {
    let item = Item::Bot(EnvironmentId::new("here"), "p".into(), "b".into());
    for (chats, label) in [(1, "open chat"), (2, "toggle chats")] {
        let labels = hints(Footer {
            item: Some(&item),
            chats,
            ..Footer::new()
        });
        assert!(labels.contains(&label.into()));
        assert_eq!(labels.contains(&"end".into()), chats == 1);
    }
}

#[test]
fn row_hints_distinguish_closing_a_tab_from_ending_a_group() {
    let e = EnvironmentId::new("here");
    for (item, expected) in [
        (
            Item::Session(e.clone(), "s".into()),
            vec!["close tab", "end"],
        ),
        (Item::Terminal(e.clone(), 1), vec!["close tab", "end"]),
        (
            Item::Heading(e.clone(), "/r".into(), crate::tree::nav::Heading::Sessions),
            vec!["end all"],
        ),
        (
            Item::Across(e, "/r".into(), crate::tree::nav::Heading::Browser),
            vec!["close all"],
        ),
    ] {
        let labels = hints(Footer {
            item: Some(&item),
            ..Footer::new()
        });
        for label in ["close tab", "end", "end all", "close all"] {
            assert_eq!(
                labels.contains(&label.to_owned()),
                expected.contains(&label),
                "{item:?} {labels:?}"
            );
        }
    }
}

#[test]
fn the_agent_hint_only_lists_arrows_still_sent_to_the_agent() {
    let km = Keymap::with_user("[console]\n\"ArrowUp\"=\"prompt.write\"").unwrap();
    let tab = Tab::Session(EnvironmentId::new("here"), "s".into());
    let list = Footer {
        area: Area::Console,
        shown: Some(&tab),
        ..Footer::new()
    }
    .hints(&km);
    assert!(
        list.iter()
            .any(|h| h.label == "agent" && h.keys.as_deref() == Some("↓←→"))
    );
}

#[test]
fn side_chat_hint_follows_the_offer_in_both_prompt_modes() {
    for insert in [true, false] {
        for side_chat in [true, false] {
            let labels = hints(Footer {
                area: Area::Prompt,
                insert,
                side_chat,
                ..Footer::new()
            });
            assert_eq!(labels.contains(&"side chat".into()), side_chat);
        }
    }
}

#[test]
fn terminal_hints_show_moves_only_where_they_work() {
    let map = Keymap::with_user("[terminal]\nArrowLeft = 'window.left'\n[terminal.br]\nArrowLeft = 'console.send ArrowLeft'").unwrap();
    let tab = Tab::Terminal(EnvironmentId::default(), 1);
    for program in [None, Some("br")] {
        let list = Footer {
            area: Area::Console,
            shown: Some(&tab),
            program,
            ..Footer::new()
        }
        .hints(&map);
        assert_eq!(
            list.iter().any(|hint| hint.label == "move"),
            program.is_none()
        );
    }
}
