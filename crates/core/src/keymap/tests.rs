use super::*;

const WINDOW_AREAS: [Context; 4] = [
    Context::Tree,
    Context::Details,
    Context::Console,
    Context::Prompt,
];

fn press(chord: &str) -> Key {
    Chord::parse(chord).unwrap().key()
}

fn step(map: &Keymap, contexts: &[Context], pending: &[&str], key: &str) -> Step {
    let pending: Vec<Key> = pending.iter().map(|k| press(k)).collect();
    map.resolve(contexts, &pending, &press(key))
}

#[test]
fn the_bindings_are_listed_by_area_with_the_user_s_in_place_of_the_defaults() {
    let map = Keymap::with_user("[tree]\n\"j\" = \"none\"\n\"J\" = \"cursor.down\"\n").unwrap();
    let listed = map.listed();
    assert!(listed.contains(&("tree", "J".into(), "cursor.down".into())));
    assert!(!listed.iter().any(|(a, k, _)| *a == "tree" && k == "j"));
    let areas: Vec<&str> = listed.iter().map(|(a, _, _)| *a).collect();
    let first_sidebar = areas.iter().position(|a| *a == "tree").unwrap();
    assert!(areas[..first_sidebar].iter().all(|a| *a == "global"));
}

#[test]
fn keys_already_bound_in_the_area_or_starting_a_longer_binding_are_told() {
    let map = Keymap::defaults();
    // `j` is cursor.down in the sidebar.
    assert_eq!(
        map.clashes(Context::Tree, "j", None),
        vec!["j is cursor.down".to_string()]
    );
    // Editing that binding itself is no clash.
    assert!(map.clashes(Context::Tree, "j", Some("j")).is_empty());
    // `g` alone would cut `g g` and `g t` short.
    let g = map.clashes(Context::Tree, "g", None);
    assert!(g.iter().any(|c| c == "g g is cursor.first"), "{g:?}");
    // Over a global binding, the area's wins there.
    let w = map.clashes(Context::Tree, "Ctrl+q h", None);
    assert_eq!(
        w,
        vec!["Ctrl+q h is window.left everywhere; this one wins in tree".to_string()]
    );
    assert!(map.clashes(Context::Tree, "Ctrl+w", None).is_empty());
}

#[test]
fn the_window_s_own_mod_keys_are_global_bindings() {
    let map = Keymap::defaults();
    for (key, action) in [
        ("Mod+w", Action::TabClose),
        ("Mod+p", Action::SessionPick),
        ("Mod+t", Action::SessionNew),
        ("Mod+Alt+t", Action::BrowserReopen),
        ("Mod+n", Action::WindowOpen),
        ("Mod+o", Action::SessionResume),
        ("Mod+j", Action::WaitingNext),
        ("Mod+k", Action::WaitingPrev),
        ("Mod+s", Action::ShellOpen),
        ("Mod+e", Action::NeovimOpen),
        ("Mod+Backspace", Action::SessionStop),
        ("Mod+f", Action::Filter),
        ("Mod+r", Action::Refresh),
        ("Mod+,", Action::SettingsOpen),
        ("Mod+=", Action::ZoomIn),
        ("Mod+Plus", Action::ZoomIn),
        ("Mod+-", Action::ZoomOut),
        ("Mod+0", Action::ZoomReset),
        ("Mod+b", Action::TreeToggle),
        ("Mod+d", Action::DetailsToggle),
    ] {
        assert_eq!(
            step(&map, &[Context::Tree], &[], key),
            Step::Run(action),
            "{key}"
        );
    }
    assert_eq!(
        step(&map, &[Context::Tree], &[], "Cmd+W"),
        Step::Run(Action::WindowClose)
    );
}

#[test]
fn a_mod_key_resolves_among_the_global_bindings_wherever_the_keys_are() {
    let map = Keymap::defaults();
    // In the prompt's insert mode the window reads the prompt's alone.
    assert_eq!(
        step(&map, &[Context::Prompt], &[], "Mod+s"),
        Step::Run(Action::ShellOpen)
    );
}

#[test]
fn the_keys_the_menu_alone_offers_now_have_no_default() {
    let map = Keymap::defaults();
    for areas in [&[Context::Tree, Context::Global][..], &[Context::Global]] {
        for key in [
            "Cmd+Alt+n",
            "Cmd+N",
            "Mod+]",
            "Mod+[",
            "Cmd+Alt+e",
            "Cmd+Alt+b",
        ] {
            assert_eq!(step(&map, areas, &[], key), Step::Nothing, "{key}");
        }
    }
    for action in [Action::SessionScratch, Action::WorktreesToggle] {
        assert_eq!(map.keys_for(Context::Global, &action), None, "{action}");
    }
    // The sidebar keeps its own key for every worktree.
    assert_eq!(
        map.keys_for(Context::Tree, &Action::WorktreesToggle),
        Some("!".into())
    );
}

#[test]
fn a_bound_key_runs_its_action() {
    let map = Keymap::defaults();
    assert_eq!(
        step(&map, &[Context::Tree], &[], "j"),
        Step::Run(Action::CursorDown)
    );
}

#[test]
fn the_start_of_a_sequence_waits_for_the_rest() {
    let map = Keymap::defaults();
    assert_eq!(step(&map, &[Context::Tree], &[], "g"), Step::Wait);
    assert_eq!(
        step(&map, &[Context::Tree], &["g"], "g"),
        Step::Run(Action::CursorFirst)
    );
    assert_eq!(step(&map, &[Context::Tree], &["g"], "z"), Step::Nothing);
}

#[test]
fn a_key_bound_nowhere_in_the_areas_does_nothing() {
    let map = Keymap::defaults();
    assert_eq!(step(&map, &[Context::Tree], &[], "~"), Step::Nothing);
}

#[test]
fn an_earlier_area_wins_over_a_later_one() {
    let map = Keymap::with_user("[details]\n\"n\" = \"refresh\"\n").unwrap();
    let both = [Context::Details, Context::Tree];
    assert_eq!(step(&map, &both, &[], "n"), Step::Run(Action::Refresh));
    assert_eq!(
        step(&map, &[Context::Tree], &[], "n"),
        Step::Run(Action::SessionNew)
    );
    // A key the details panel leaves alone falls through to the sidebar's.
    assert_eq!(step(&map, &both, &[], "N"), Step::Run(Action::FileNew));
}

#[test]
fn the_details_panel_moves_opens_and_goes_back_with_the_cursor_and_scrolls_by_half() {
    let map = Keymap::defaults();
    let areas = [Context::Details, Context::Tree];
    for (key, action) in [
        ("j", Action::CursorDown),
        ("ArrowDown", Action::CursorDown),
        ("k", Action::CursorUp),
        ("ArrowUp", Action::CursorUp),
        ("G", Action::CursorLast),
        ("Enter", Action::CursorGo),
        ("l", Action::CursorGo),
        ("Shift+Enter", Action::CursorGo),
        ("h", Action::CursorFold),
        ("Escape", Action::CursorFold),
        ("Backspace", Action::CursorFold),
        ("Ctrl+d", Action::ScrollHalfDown),
        ("Ctrl+u", Action::ScrollHalfUp),
    ] {
        assert_eq!(step(&map, &areas, &[], key), Step::Run(action), "{key}");
    }
    assert_eq!(
        step(&map, &areas, &["g"], "g"),
        Step::Run(Action::CursorFirst)
    );
}

#[test]
fn the_tabs_are_switched_by_the_keys_each_platform_and_vim_switch_tabs_with() {
    let map = Keymap::defaults();
    for ctx in WINDOW_AREAS {
        let areas = [ctx, Context::Global];
        for (pending, key, action) in [
            (&[][..], "Ctrl+Tab", Action::TabRecent),
            (&[], "Ctrl+Shift+Tab", Action::TabRecentPrev),
            (&[], "Mod+Alt+]", Action::TabNextSame),
            (&[], "Mod+Alt+[", Action::TabPrevSame),
            (&[], "Mod+Alt+w", Action::TabCloseFiles),
            (&[], "Ctrl+PageDown", Action::TabNext),
            (&[], "Ctrl+PageUp", Action::TabPrev),
            (&[], "Cmd+}", Action::TabNext),
            (&[], "Cmd+{", Action::TabPrev),
            (&["Ctrl+q", "g"], "t", Action::TabNext),
            (&["Ctrl+q", "g"], "T", Action::TabPrev),
        ] {
            assert_eq!(
                step(&map, &areas, pending, key),
                Step::Run(action),
                "{} {pending:?} {key}",
                ctx.name()
            );
        }
    }
}

#[test]
fn double_brackets_go_round_the_sidebar_the_windows_and_the_details() {
    let map = Keymap::defaults();
    for ctx in [
        Context::Tree,
        Context::Agents,
        Context::Details,
        Context::Console,
        Context::Viewer,
    ] {
        let (next, prev) = (Action::WindowNext, Action::WindowPrev);
        let areas = [ctx, Context::Global];
        for (first, key, action) in [("]", "]", next.clone()), ("[", "[", prev.clone())] {
            assert_eq!(
                step(&map, &areas, &[], first),
                Step::Wait,
                "{} {first}",
                ctx.name()
            );
            assert_eq!(
                step(&map, &areas, &[first], key),
                Step::Run(action),
                "{} {first}{key}",
                ctx.name()
            );
        }
    }
}

#[test]
fn a_ctrl_key_bound_alone_everywhere_reaches_the_window_from_the_prompt_s_insert_mode() {
    let map = Keymap::defaults();
    let inserting = [Context::Prompt];
    assert_eq!(
        step(&map, &inserting, &[], "Ctrl+Tab"),
        Step::Run(Action::TabRecent)
    );
    assert_eq!(
        step(&map, &inserting, &[], "Ctrl+PageUp"),
        Step::Run(Action::TabPrev)
    );
    // Other Ctrl keys stay Neovim's.
    assert_eq!(step(&map, &inserting, &[], "Ctrl+w"), Step::Nothing);
}

#[test]
fn any_session_is_a_key_away_from_every_area() {
    let map = Keymap::defaults();
    for ctx in WINDOW_AREAS {
        let areas = [ctx, Context::Global];
        assert_eq!(
            step(&map, &areas, &[], "Mod+p"),
            Step::Run(Action::SessionPick)
        );
    }
    // Stepping through every session one by one is left to be bound.
    for action in [Action::SessionNext, Action::SessionPrev] {
        assert!(
            Context::ALL
                .iter()
                .all(|&c| map.keys_for(c, &action).is_none()),
            "{action}"
        );
    }
    // Command with Shift and a bracket arrives as the brace it types.
    assert_eq!(
        Chord::pressed("}", false, false, true, true),
        Some("Cmd+}".into())
    );
    // Option changes the letter typed; the window reports the key's own.
    assert_eq!(
        Chord::pressed("n", false, true, false, true),
        Some("Cmd+Alt+n".into())
    );
}

#[test]
fn another_workspace_is_a_key_away_from_every_area() {
    let map = Keymap::defaults();
    for ctx in WINDOW_AREAS {
        let areas = [ctx, Context::Global];
        assert_eq!(
            step(&map, &areas, &["Ctrl+q"], "}"),
            Step::Run(Action::WorkspaceNext)
        );
        assert_eq!(
            step(&map, &areas, &["Ctrl+q"], "{"),
            Step::Run(Action::WorkspacePrev)
        );
    }
    let tree = [Context::Tree, Context::Global];
    assert_eq!(
        step(&map, &tree, &[], "}"),
        Step::Run(Action::WorkspaceNext)
    );
    assert_eq!(
        step(&map, &tree, &[], "{"),
        Step::Run(Action::WorkspacePrev)
    );
}

#[test]
fn each_tab_of_the_details_panel_has_a_digit_of_its_own_there() {
    let map = Keymap::defaults();
    let details = [Context::Details, Context::Tree, Context::Global];
    for (digit, action) in (1..=9).map(|n| (n.to_string(), Action::DetailsTab(n))) {
        let digit = digit.as_str();
        assert_eq!(
            step(&map, &details, &[], digit),
            Step::Run(action),
            "{digit}"
        );
    }
}

#[test]
fn mod_and_a_digit_shows_the_tab_of_that_number_as_browsers_do() {
    let map = Keymap::defaults();
    for ctx in WINDOW_AREAS {
        for n in 1..=9 {
            assert_eq!(
                map.resolve(&[ctx], &[], &press(&format!("Mod+{n}"))),
                Step::Run(Action::TabGo(n)),
                "{} {n}",
                ctx.name()
            );
        }
    }
}

#[test]
fn the_user_s_binding_replaces_the_default_for_the_same_keys() {
    let map = Keymap::with_user("[tree]\n\"j\" = \"cursor.up\"\n").unwrap();
    assert_eq!(
        step(&map, &[Context::Tree], &[], "j"),
        Step::Run(Action::CursorUp)
    );
    assert_eq!(
        step(&map, &[Context::Tree], &[], "k"),
        Step::Run(Action::CursorUp)
    );
}

#[test]
fn the_user_can_add_keys_to_an_action() {
    let map = Keymap::with_user("[tree]\n\"Ctrl+n\" = \"cursor.down\"\n").unwrap();
    assert_eq!(
        step(&map, &[Context::Tree], &[], "Ctrl+n"),
        Step::Run(Action::CursorDown)
    );
    assert_eq!(
        step(&map, &[Context::Tree], &[], "j"),
        Step::Run(Action::CursorDown)
    );
}

#[test]
fn none_takes_a_key_away_even_from_later_areas() {
    let map = Keymap::with_user("[console]\n\"Ctrl+q\" = \"none\"\n").unwrap();
    assert_eq!(
        step(&map, &[Context::Console, Context::Global], &[], "Ctrl+q"),
        Step::Run(Action::None)
    );
}

#[test]
fn a_diff_tab_moves_over_changes_and_files_and_chooses_how_it_is_drawn_by_keys_of_vim_s_kind() {
    let map = Keymap::defaults();
    let viewer = [Context::Viewer, Context::Global];
    for (before, key, action) in [
        ("g", "r", Action::DiffGuide),
        ("g", "G", Action::ReviewGuide),
        ("]", "c", Action::DiffNextHunk),
        ("[", "c", Action::DiffPrevHunk),
        ("]", "f", Action::DiffNextFile),
        ("[", "f", Action::DiffPrevFile),
    ] {
        assert_eq!(step(&map, &viewer, &[before], key), Step::Run(action));
    }
    for (key, action) in [
        ("w", Action::DiffWrap),
        ("f", Action::DiffFiles),
        ("m", Action::DiffPictures),
        ("A", Action::DiffAligned),
    ] {
        assert_eq!(step(&map, &viewer, &[], key), Step::Run(action), "{key}");
    }
    // The keys that move between windows are still two of the same key.
    assert_eq!(
        step(&map, &viewer, &["]"], "]"),
        Step::Run(Action::WindowNext)
    );
}

#[test]
fn a_viewer_scrolls_zooms_turns_pages_plays_and_closes_by_its_own_keys() {
    let map = Keymap::defaults();
    let viewer = [Context::Viewer, Context::Global];
    for (keys, action) in [
        ("j", Action::ScrollDown),
        ("Ctrl+u", Action::ScrollHalfUp),
        ("G", Action::ScrollBottom),
        ("Plus", Action::ViewerZoomIn),
        ("=", Action::ViewerZoomIn),
        ("-", Action::ViewerZoomOut),
        ("0", Action::ViewerZoomFit),
        ("J", Action::ViewerPageNext),
        ("K", Action::ViewerPagePrev),
        ("Space", Action::ViewerPlay),
        ("h", Action::ViewerBack),
        ("l", Action::ViewerForward),
        ("y", Action::ViewerCopyPath),
        ("e", Action::WindowEdit),
        ("q", Action::WindowQuit),
    ] {
        assert_eq!(step(&map, &viewer, &[], keys), Step::Run(action), "{keys}");
    }
    assert_eq!(
        step(&map, &viewer, &["g"], "g"),
        Step::Run(Action::ScrollTop)
    );
}

#[test]
fn what_is_over_the_window_closes_moves_and_chooses_by_one_set_of_keys() {
    let map = Keymap::defaults();
    let over = [Context::Overlay];
    for (keys, action) in [
        ("Escape", Action::OverlayClose),
        ("Ctrl+c", Action::OverlayClose),
        ("q", Action::OverlayClose),
        ("Ctrl+n", Action::OverlayDown),
        ("Ctrl+j", Action::OverlayDown),
        ("ArrowDown", Action::OverlayDown),
        ("Tab", Action::OverlayDown),
        ("j", Action::OverlayDown),
        ("Ctrl+p", Action::OverlayUp),
        ("Ctrl+k", Action::OverlayUp),
        ("ArrowUp", Action::OverlayUp),
        ("Shift+Tab", Action::OverlayUp),
        ("k", Action::OverlayUp),
        ("Enter", Action::OverlayChoose),
        ("Ctrl+d", Action::ScrollHalfDown),
        ("Ctrl+u", Action::ScrollHalfUp),
    ] {
        assert_eq!(step(&map, &over, &[], keys), Step::Run(action), "{keys}");
    }
    let question = [Context::Confirm, Context::Overlay];
    for (keys, action) in [
        ("y", Action::OverlayChoose),
        ("Enter", Action::OverlayChoose),
        ("n", Action::OverlayClose),
        ("Escape", Action::OverlayClose),
    ] {
        assert_eq!(
            step(&map, &question, &[], keys),
            Step::Run(action),
            "{keys}"
        );
    }
    assert_eq!(step(&map, &over, &[], "y"), Step::Nothing);
}

#[test]
fn w_in_the_sidebar_opens_the_one_picker_and_cmd_o_opens_a_past_conversation() {
    let map = Keymap::defaults();
    assert_eq!(
        step(&map, &[Context::Tree, Context::Global], &[], "w"),
        Step::Run(Action::SessionPick)
    );
    let o = press("Mod+o");
    assert_eq!(
        map.resolve(&[Context::Global], &[], &o),
        Step::Run(Action::SessionResume)
    );
}

#[test]
fn an_unknown_area_key_or_action_in_the_user_s_file_is_reported() {
    for bad in [
        "[side]\n\"j\" = \"cursor.down\"\n",
        "[tree]\n\"Hyper+j\" = \"cursor.down\"\n",
        "[tree]\n\"j\" = \"cursor.sideways\"\n",
        "[tree]\n\"j\" = 1\n",
        "[sidebar]\n\"j\" = \"cursor.down\"\n",
        "[global]\n\"Mod+y\" = \"sidebar.toggle\"\n",
        "[tree]\n\"l\" = \"cursor.show\"\n",
        "[tree]\n\"P\" = \"environment.add\"\n",
    ] {
        assert!(Keymap::with_user(bad).is_err(), "{bad}");
    }
}

#[test]
fn the_keys_of_an_action_read_as_written_for_the_window_to_show() {
    let map = Keymap::defaults();
    assert_eq!(
        map.keys_for(Context::Tree, &Action::CursorFirst),
        Some("g g".into())
    );
    assert_eq!(
        map.keys_for(Context::Tree, &Action::SessionStop),
        Some("X".into())
    );
    let map =
        Keymap::with_user("[tree]\n\"X\" = \"none\"\n\"Ctrl+x\" = \"session.stop\"\n").unwrap();
    assert_eq!(
        map.keys_for(Context::Tree, &Action::SessionStop),
        Some("Ctrl+x".into())
    );
}

#[test]
fn an_action_s_keys_are_found_only_in_the_areas_they_work_in() {
    let map = Keymap::defaults();
    let sidebar = [Context::Tree, Context::Global];
    let console = [Context::Console, Context::Global];
    assert_eq!(
        map.keys_in(&sidebar, &Action::WorkspaceNext),
        Some("}".into())
    );
    assert_eq!(
        map.keys_in(&console, &Action::WorkspaceNext),
        Some("Ctrl+q }".into())
    );
    assert_eq!(map.keys_in(&console, &Action::CursorDown), None);
    let map = Keymap::with_user("[global]\n\"Ctrl+q j\" = \"cursor.down\"\n").unwrap();
    assert_eq!(
        map.keys_in(&console, &Action::CursorDown),
        Some("Ctrl+q j".into())
    );
}

fn console(pending: &[&str], key: &str) -> Step {
    static MAP: std::sync::LazyLock<Keymap> = std::sync::LazyLock::new(Keymap::defaults);
    step(&MAP, &[Context::Console, Context::Global], pending, key)
}

#[test]
fn prompt_attachments_have_a_named_selection_action() {
    assert_eq!(
        step(&Keymap::defaults(), &[Context::Prompt], &[], "Mod+i"),
        Step::Run(Action::PromptImages)
    );
}

#[test]
fn the_prompt_leaves_the_keys_of_its_own_actions_to_its_neovim() {
    let map = Keymap::defaults();
    for areas in [&[Context::Prompt][..], &[Context::Prompt, Context::Global]] {
        let prompt = |key| step(&map, areas, &[], key);
        for key in [
            "Tab",
            "Shift+Tab",
            "Ctrl+c",
            "Ctrl+Enter",
            "Ctrl+p",
            "Ctrl+n",
            "ArrowUp",
        ] {
            assert_eq!(prompt(key), Step::Nothing, "{areas:?} {key}");
        }
    }
    assert_eq!(
        "prompt.take_suggestion".parse(),
        Ok(Action::PromptTakeSuggestion)
    );
    assert_eq!(
        "console.send Shift+Tab".parse(),
        Ok(Action::ConsoleSend(Chord::parse("Shift+Tab").ok()))
    );
}

#[test]
fn in_the_console_i_and_a_type_in_it_and_o_writes_in_the_prompt() {
    for k in ["i", "a", "I", "A"] {
        assert_eq!(
            console(&[], k),
            Step::Run(Action::ConsolePassEveryKey),
            "{k}"
        );
    }
    for k in ["o", "O"] {
        assert_eq!(console(&[], k), Step::Run(Action::PromptWrite), "{k}");
    }
}

#[test]
fn a_slash_in_the_sidebar_starts_a_filter() {
    let sidebar = [Context::Tree, Context::Global];
    assert_eq!(
        step(&Keymap::defaults(), &sidebar, &[], "/"),
        Step::Run(Action::Filter)
    );
}

#[test]
fn in_the_sidebar_l_and_enter_with_shift_or_ctrl_open_the_row_as_enter_does() {
    let map = Keymap::defaults();
    let sidebar = [Context::Tree, Context::Global];
    for k in ["l", "L", "Shift+Enter", "Ctrl+Enter"] {
        assert_eq!(
            step(&map, &sidebar, &[], k),
            Step::Run(Action::CursorGo),
            "{k}"
        );
    }
    // As the window reports them.
    assert_eq!(
        Chord::pressed("Enter", false, false, true, false),
        Some("Shift+Enter".into())
    );
    assert_eq!(
        Chord::pressed("L", false, false, true, false),
        Some("L".into())
    );
}

#[test]
fn the_filer_moves_as_fern_does() {
    let map = Keymap::defaults();
    let files = [Context::Filer, Context::Tree, Context::Global];
    for (key, action) in [
        ("j", Action::FilerDown),
        ("ArrowDown", Action::FilerDown),
        ("k", Action::FilerUp),
        ("ArrowUp", Action::FilerUp),
        ("l", Action::FilerInto),
        ("ArrowRight", Action::FilerInto),
        ("h", Action::FilerOut),
        ("ArrowLeft", Action::FilerOut),
        ("Enter", Action::FilerOpen),
        ("!", Action::FilerHidden),
        ("N", Action::FileNew),
        ("K", Action::DirectoryNew),
        // What the filer leaves unbound is the tree's.
        ("s", Action::CursorSplit),
    ] {
        assert_eq!(step(&map, &files, &[], key), Step::Run(action), "{key}");
    }
}

#[test]
fn m_opens_the_selected_tree_rows_context_menu() {
    let map = Keymap::defaults();
    let Step::Run(action) = step(&map, &[Context::Tree, Context::Global], &[], "m") else {
        panic!("m must run the tree row's menu action");
    };
    assert_eq!(action.to_string(), "tree.menu");
}

#[test]
fn in_the_tree_the_key_says_where_the_row_opens() {
    let map = Keymap::defaults();
    let tree = [Context::Tree, Context::Global];
    for (key, action) in [
        ("Enter", Action::CursorGo),
        ("o", Action::CursorGo),
        ("l", Action::CursorGo),
        ("s", Action::CursorSplit),
        ("v", Action::CursorVsplit),
        ("t", Action::CursorTab),
    ] {
        assert_eq!(step(&map, &tree, &[], key), Step::Run(action), "{key}");
    }
}

#[test]
fn in_the_tree_what_starts_beside_a_row_moved_off_the_keys_that_open_it() {
    let map = Keymap::defaults();
    let tree = [Context::Tree, Context::Global];
    for (key, action) in [
        ("$", Action::ShellOpen),
        ("e", Action::NeovimOpen),
        ("O", Action::SessionResume),
        ("n", Action::SessionNew),
    ] {
        assert_eq!(step(&map, &tree, &[], key), Step::Run(action), "{key}");
    }
}

#[test]
fn in_the_tree_x_closes_the_row_s_windows_capital_x_stops_and_y_copies() {
    let map = Keymap::defaults();
    let sidebar = [Context::Tree, Context::Global];
    let console = [Context::Console, Context::Global];
    assert_eq!(
        step(&map, &[Context::Agents], &[], "x"),
        Step::Run(Action::CursorClose)
    );
    assert_eq!(
        step(&map, &sidebar, &[], "x"),
        Step::Run(Action::CursorClose)
    );
    assert_eq!(
        step(&map, &sidebar, &[], "y"),
        Step::Run(Action::CursorCopy)
    );
    assert_eq!(
        step(&map, &sidebar, &[], "X"),
        Step::Run(Action::SessionStop)
    );
    assert_eq!(
        step(&map, &console, &[], "X"),
        Step::Run(Action::SessionStop)
    );
}

#[test]
fn the_next_waiting_session_is_a_key_away_while_answering_one() {
    // Answering, only global bindings apply.
    let answering = [Context::Global];
    let map = Keymap::defaults();
    assert_eq!(
        step(&map, &answering, &[], "Mod+j"),
        Step::Run(Action::WaitingNext)
    );
    assert_eq!(
        step(&map, &answering, &[], "Mod+k"),
        Step::Run(Action::WaitingPrev)
    );
    // From the prompt's insert mode too.
    assert_eq!(
        step(&map, &[Context::Prompt], &[], "Mod+j"),
        Step::Run(Action::WaitingNext)
    );
}

#[test]
fn in_the_sidebar_i_and_a_start_writing_as_in_the_console() {
    let map = Keymap::defaults();
    for k in ["i", "a"] {
        let got = step(&map, &[Context::Tree, Context::Global], &[], k);
        assert_eq!(got, Step::Run(Action::PromptWrite), "{k}");
    }
}

#[test]
fn in_the_console_other_text_is_not_typed_into_the_session() {
    for k in ["x", "y", "1", "Space", "/"] {
        assert_eq!(console(&[], k), Step::Nothing, "{k}");
    }
}

#[test]
fn in_the_console_the_arrows_reach_the_agent_and_ctrl_p_ctrl_n_recall_prompts() {
    for (k, a) in [
        ("ArrowUp", Action::ConsoleSend(None)),
        ("ArrowLeft", Action::ConsoleSend(None)),
        ("ArrowRight", Action::ConsoleSend(None)),
        ("Ctrl+p", Action::HistoryPrev),
        ("ArrowDown", Action::ConsoleSend(None)),
        ("Ctrl+n", Action::HistoryNext),
    ] {
        assert_eq!(console(&[], k), Step::Run(a), "{k}");
    }
}

#[test]
fn in_the_console_the_keys_claude_code_s_controls_use_are_sent() {
    for k in [
        "Enter",
        "ArrowLeft",
        "ArrowRight",
        "Tab",
        "Shift+Tab",
        "F2",
        "Ctrl+l",
        "Ctrl+o",
        "Ctrl+t",
        "Ctrl+_",
    ] {
        assert_eq!(console(&[], k), Step::Run(Action::ConsoleSend(None)), "{k}");
    }
    assert_eq!(
        console(&[], "Ctrl+-"),
        Step::Run(Action::ConsoleSend(Some(Chord::parse("Ctrl+_").unwrap())))
    );
}

#[test]
fn the_console_binds_two_escapes_to_the_sidebar_and_ctrl_c_to_the_agent() {
    assert_eq!(console(&[], "Escape"), Step::Wait);
    assert_eq!(
        console(&["Escape"], "Escape"),
        Step::Run(Action::SidebarFocus)
    );
    assert_eq!(
        console(&[], "Ctrl+c"),
        Step::Run(Action::ConsoleSend(Some(Chord::parse("Escape").unwrap())))
    );
    assert_eq!(
        console(&["g"], "Ctrl+c"),
        Step::Run(Action::ConsoleSend(Some(Chord::parse("Ctrl+c").unwrap())))
    );
}

#[test]
fn in_the_console_ctrl_g_asks_for_the_next_key_or_every_key() {
    assert_eq!(console(&[], "Ctrl+g"), Step::Wait);
    assert_eq!(
        console(&["Ctrl+g"], "Ctrl+o"),
        Step::Run(Action::ConsoleSendNext)
    );
    assert_eq!(
        console(&["Ctrl+g"], "i"),
        Step::Run(Action::ConsolePassEveryKey)
    );
    assert_eq!(
        console(&["Ctrl+g"], "Ctrl+i"),
        Step::Run(Action::ConsolePassEveryKey)
    );
}

#[test]
fn keys_that_share_their_first_key_are_shown_together() {
    let moves = [
        Action::WindowLeft,
        Action::WindowDown,
        Action::WindowUp,
        Action::WindowRight,
    ];
    let map = Keymap::defaults();
    assert_eq!(
        map.keys_for_all(Context::Global, &moves),
        Some("Ctrl+q h j k l".into())
    );
    let map = Keymap::with_user(
        "[global]\n\"Ctrl+q h\" = \"none\"\n\"Ctrl+q ArrowLeft\" = \"none\"\n\"Alt+h\" = \"window.left\"\n",
    )
    .unwrap();
    assert_eq!(
        map.keys_for_all(Context::Global, &moves),
        Some("Alt+h Ctrl+q j Ctrl+q k Ctrl+q l".into())
    );
    let map =
        Keymap::with_user("[global]\n\"Ctrl+q l\" = \"none\"\n\"Ctrl+q ArrowRight\" = \"none\"\n")
            .unwrap();
    assert_eq!(map.keys_for_all(Context::Global, &moves), None);
}

#[test]
fn window_and_tab_commands_begin_with_ctrl_q_in_every_area() {
    let map = Keymap::defaults();
    for ctx in WINDOW_AREAS {
        let areas = [ctx, Context::Global];
        for (key, action) in [
            ("h", Action::WindowLeft),
            ("ArrowLeft", Action::WindowLeft),
            ("j", Action::WindowDown),
            ("ArrowDown", Action::WindowDown),
            ("k", Action::WindowUp),
            ("ArrowUp", Action::WindowUp),
            ("l", Action::WindowRight),
            ("ArrowRight", Action::WindowRight),
            ("q", Action::WindowNext),
            ("Ctrl+q", Action::WindowNext),
            ("Q", Action::WindowPrev),
            ("t", Action::WindowTop),
            ("b", Action::WindowBottom),
            ("p", Action::WindowBack),
            ("w", Action::WindowJump),
        ] {
            assert_eq!(
                step(&map, &areas, &["Ctrl+q"], key),
                Step::Run(action),
                "{} {key}",
                ctx.name()
            );
        }
        for key in ["W", "Tab", "Shift+Tab", "]", "N", "P"] {
            assert_eq!(
                step(&map, &areas, &["Ctrl+q"], key),
                Step::Nothing,
                "{} {key}",
                ctx.name()
            );
        }
    }
}

#[test]
fn ctrl_q_splits_closes_moves_and_resizes_the_content_s_windows_in_every_area() {
    let map = Keymap::defaults();
    for ctx in WINDOW_AREAS {
        let areas = [ctx, Context::Global];
        for (key, action) in [
            ("v", Action::WindowLayoutTall),
            ("s", Action::WindowLayoutFat),
            ("g", Action::WindowLayoutGrid),
        ] {
            assert_eq!(step(&map, &areas, &["Ctrl+q", "g"], key), Step::Run(action));
        }
        for (key, action) in [
            ("v", Action::WindowVsplit),
            ("s", Action::WindowSplit),
            ("V", Action::ShellVsplit),
            ("S", Action::ShellSplit),
            ("n", Action::WindowNew),
            ("c", Action::WindowQuit),
            ("o", Action::WindowOnly),
            ("H", Action::WindowMoveLeft),
            ("J", Action::WindowMoveDown),
            ("K", Action::WindowMoveUp),
            ("L", Action::WindowMoveRight),
            ("x", Action::WindowExchange),
            ("r", Action::WindowRotate),
            ("=", Action::WindowEqualize),
            ("<", Action::WindowNarrower),
            (">", Action::WindowWider),
            ("Plus", Action::WindowTaller),
            ("-", Action::WindowShorter),
            ("_", Action::WindowMaximizeHeight),
            ("|", Action::WindowMaximizeWidth),
            ("z", Action::WindowZoomToggle),
            ("T", Action::WindowToTab),
            ("e", Action::WindowEdit),
            ("1", Action::TabGo(1)),
            ("9", Action::TabGo(9)),
        ] {
            assert_eq!(
                step(&map, &areas, &["Ctrl+q"], key),
                Step::Run(action),
                "{} {key}",
                ctx.name()
            );
        }
        assert_eq!(
            step(&map, &areas, &["Ctrl+q", "g"], "Tab"),
            Step::Run(Action::TabLast),
            "{}",
            ctx.name()
        );
        for (key, action) in [("<", Action::TabMovePrev), (">", Action::TabMoveNext)] {
            assert_eq!(
                step(&map, &areas, &["Ctrl+q", "g"], key),
                Step::Run(action),
                "{} g {key}",
                ctx.name()
            );
        }
        assert_eq!(
            step(&map, &areas, &["Ctrl+q"], "M"),
            Step::Run(Action::TabMergeLast),
            "{}",
            ctx.name()
        );
        for (key, action) in [
            ("m", Action::TabMergeLast),
            ("1", Action::TabMerge(1)),
            ("9", Action::TabMerge(9)),
        ] {
            assert_eq!(
                step(&map, &areas, &["Ctrl+q", "m"], key),
                Step::Run(action),
                "{} m {key}",
                ctx.name()
            );
        }
    }
}

#[test]
fn a_tab_is_gone_to_by_its_number_from_one_to_nine() {
    assert_eq!("tab.go 3".parse::<Action>(), Ok(Action::TabGo(3)));
    assert_eq!(Action::TabGo(3).to_string(), "tab.go 3");
    for bad in ["tab.go", "tab.go 0", "tab.go 10", "tab.go x"] {
        assert!(bad.parse::<Action>().is_err(), "{bad}");
    }
}

#[test]
fn the_key_after_the_prefix_means_the_same_with_ctrl_held_but_tab() {
    let map = Keymap::defaults();
    let areas = [Context::Console, Context::Global];
    for (key, action) in [
        ("Ctrl+h", Action::WindowLeft),
        ("Ctrl+l", Action::WindowRight),
        ("Ctrl+}", Action::WorkspaceNext),
        ("Ctrl+c", Action::WindowQuit),
        ("Ctrl+Q", Action::WindowPrev),
    ] {
        assert_eq!(
            step(&map, &areas, &["Ctrl+q"], key),
            Step::Run(action),
            "{key}"
        );
    }
    assert_eq!(step(&map, &areas, &["Ctrl+q"], "Ctrl+Tab"), Step::Nothing);
    // A key bound with Ctrl held is its own binding first.
    let map = Keymap::with_user("[global]\n\"Ctrl+q Ctrl+h\" = \"refresh\"\n").unwrap();
    assert_eq!(
        step(&map, &areas, &["Ctrl+q"], "Ctrl+h"),
        Step::Run(Action::Refresh)
    );
}

#[test]
fn ctrl_q_dot_sends_ctrl_q_and_ctrl_w_is_left_to_the_program() {
    let map = Keymap::defaults();
    assert_eq!(
        step(&map, &[Context::Console, Context::Global], &["Ctrl+q"], "."),
        Step::Run(Action::ConsoleSend(Some(Chord::parse("Ctrl+q").unwrap())))
    );
    for areas in [
        &[Context::Tree, Context::Global][..],
        &[Context::Console, Context::Global],
        &[Context::Prompt, Context::Global],
        &[Context::Prompt],
        &[Context::Global],
    ] {
        assert_eq!(step(&map, areas, &[], "Ctrl+w"), Step::Nothing, "{areas:?}");
    }
}

#[test]
fn the_prefix_works_in_the_prompt_s_insert_mode() {
    // In insert mode the window reads the prompt's bindings alone.
    let insert = [Context::Prompt];
    let map = Keymap::defaults();
    assert_eq!(step(&map, &insert, &[], "Ctrl+q"), Step::Wait);
    assert_eq!(
        step(&map, &insert, &["Ctrl+q"], "k"),
        Step::Run(Action::WindowUp)
    );
    // Other global bindings stay out of Neovim's way.
    let map =
        Keymap::with_user("[global]\n\"Ctrl+x\" = \"refresh\"\n\"g t\" = \"refresh\"\n").unwrap();
    assert_eq!(step(&map, &insert, &[], "Ctrl+x"), Step::Nothing);
    assert_eq!(step(&map, &insert, &[], "g"), Step::Nothing);
}

#[test]
fn a_prefix_of_the_user_s_own_works_as_ctrl_q_does() {
    let map = Keymap::with_user("[global]\n\"Ctrl+x k\" = \"window.up\"\n").unwrap();
    assert_eq!(
        step(&map, &[Context::Prompt], &["Ctrl+x"], "Ctrl+k"),
        Step::Run(Action::WindowUp)
    );
}

#[test]
fn side_chat_has_a_prompt_shortcut() {
    assert_eq!(
        step(
            &Keymap::defaults(),
            &[Context::Prompt, Context::Global],
            &[],
            "Mod+Alt+s"
        ),
        Step::Run(Action::PromptSideChat)
    );
}

#[test]
fn z_folds_the_top_level_rows_of_the_tree_and_of_agents() {
    let map = Keymap::defaults();
    for context in [Context::Tree, Context::Agents] {
        for (keys, action) in [
            ("z O", Action::TreeFoldOthers),
            ("z M", Action::TreeFoldAll),
            ("z R", Action::TreeUnfoldAll),
        ] {
            assert_eq!(
                map.keys_for(context, &action),
                Some(keys.into()),
                "{action}"
            );
        }
    }
}

#[test]
fn only_alt_sequences_reach_global_while_inserting() {
    let map = Keymap::with_user(
        "[global]\n'Alt+Space n' = 'shell.open'\n'Alt+ArrowLeft' = 'window.left'",
    )
    .unwrap();
    let here = [Context::Prompt];
    let both =
        Keymap::with_user("[global]\n'Alt+Space' = 'window.up'\n'Alt+Space n' = 'shell.open'")
            .unwrap();
    assert_eq!(step(&both, &here, &[], "Alt+Space"), Step::Wait);
    assert_eq!(
        step(&both, &[Context::Global], &[], "Alt+Space"),
        Step::Run(Action::WindowUp)
    );
    assert_eq!(step(&map, &here, &[], "Alt+Space"), Step::Wait);
    assert_eq!(
        step(&map, &here, &["Alt+Space"], "n"),
        Step::Run("shell.open".parse().unwrap())
    );
    assert_eq!(step(&map, &here, &[], "Alt+ArrowLeft"), Step::Nothing);
    assert_eq!(
        step(&Keymap::defaults(), &here, &[], "Alt+Space"),
        Step::Nothing
    );
}

#[test]
fn tmux_style_bindings_leave_horizontal_arrows_to_broot() {
    let map = Keymap::with_user(
        r#"[global]
# ペイン（tmux: C-←→ / C-PageUp）
"Ctrl+ArrowLeft" = "window.prev"
"Ctrl+ArrowRight" = "window.next"
"Ctrl+PageUp" = "window.back"
# タブ＝tmux のウィンドウ（C-↑↓）
"Ctrl+ArrowUp" = "tab.prev"
"Ctrl+ArrowDown" = "tab.next"
# 場所＝tmux のセッション（M-1 / M-0）
"Alt+1" = "workspace.next"
"Alt+0" = "workspace.prev"
# ペインの大きさ（S-矢印）
"Shift+ArrowLeft" = "window.narrower"
"Shift+ArrowRight" = "window.wider"
"Shift+ArrowUp" = "window.shorter"
"Shift+ArrowDown" = "window.taller"
# 2 つ目のプレフィックス（M-Space）。Ctrl+q はそのまま残る
"Alt+Space n" = "shell.open"
"Alt+Space |" = "shell.vsplit"
"Alt+Space -" = "shell.split"
"Alt+Space w" = "window.to_tab"
"Alt+Space z" = "window.zoom"
"Alt+Space Space" = "console.read"
"Alt+Space [" = "console.read"
"Alt+Space e" = "console.broadcast_toggle"

[prompt]
"Alt+1" = "workspace.next"
"Alt+0" = "workspace.prev"

[console]
"ArrowLeft" = "window.left"
"ArrowDown" = "window.down"
"ArrowUp" = "window.up"
"ArrowRight" = "window.right"

[viewer]
"ArrowLeft" = "window.left"
"ArrowRight" = "window.right"

[tree]
"ArrowRight" = "window.right"

[agents]
"ArrowRight" = "window.right"

[details]
"ArrowLeft" = "window.left"

# #643 が入ったら足す
[terminal]
"ArrowLeft" = "window.left"
"ArrowDown" = "window.down"
"ArrowUp" = "window.up"
"ArrowRight" = "window.right"

[terminal.broot]
"ArrowLeft" = "console.send ArrowLeft"
"ArrowRight" = "console.send ArrowRight"

[terminal.br]
"ArrowLeft" = "console.send ArrowLeft"
"ArrowRight" = "console.send ArrowRight"

[prompt.normal]
"ArrowLeft" = "window.left"
"ArrowDown" = "window.down"
"ArrowUp" = "window.up"
"ArrowRight" = "window.right"

[filer]
"ArrowRight" = "window.right"

# #644 が入ったら、[global] と [prompt] の Alt+1 / Alt+0 を置き換え、Ctrl+PageDown を足す
#   "Alt+1" = "place.next"
#   "Alt+0" = "place.prev"
#   "Ctrl+PageDown" = "place.last"
"#,
    )
    .unwrap();
    use Context::*;
    for program in [None, Some("sh"), Some("broot"), Some("br"), Some("sh")] {
        let here = map.for_program(vec![Terminal, Global], program);
        let action = if matches!(program, Some("broot" | "br")) {
            "console.send ArrowLeft"
        } else {
            "window.left"
        };
        assert_eq!(
            step(&map, &here, &[], "ArrowLeft"),
            Step::Run(action.parse().unwrap())
        );
        assert_eq!(
            step(&map, &here, &[], "ArrowUp"),
            Step::Run(Action::WindowUp)
        );
    }
    assert_eq!(step(&map, &[Global], &[], "ArrowLeft"), Step::Nothing);
    assert_eq!(
        step(&map, &[PromptNormal, Prompt, Global], &[], "ArrowUp"),
        Step::Run(Action::WindowUp)
    );
    assert_eq!(step(&map, &[Prompt], &[], "ArrowUp"), Step::Nothing);
    assert_eq!(
        step(&map, &[Prompt], &["Alt+Space"], "n"),
        Step::Run("shell.open".parse().unwrap())
    );
}

#[test]
fn terminal_program_names_compare_like_comm_and_follow_floating() {
    let map = Keymap::with_user("[terminal.abcdefghijklmno_more]\nArrowLeft = 'window.left'\n[floating]\nArrowLeft = 'window.right'").unwrap();
    use Context::*;
    let here = map.for_program(vec![Floating, Terminal, Global], Some("abcdefghijklmno"));
    assert_eq!(
        step(&map, &here, &[], "ArrowLeft"),
        Step::Run(Action::WindowRight)
    );
    assert_eq!(
        step(&map, &here[1..], &[], "ArrowLeft"),
        Step::Run(Action::WindowLeft)
    );
}
