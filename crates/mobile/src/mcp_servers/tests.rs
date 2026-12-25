use tsumugi_protocol::{
    McpProblem, McpRefusal as Refusal, McpRefused, McpRegistryPage, McpReviewEntry,
};

use super::*;
use tsumugi_model::mcp::McpScope;

const TYPED: &str = "hunter2-typed-secret";
const HELD: &str = "sk-held-secret-value";

fn remote(name: &str, enabled: bool, reviewed: Option<&str>) -> McpServerView {
    McpServerView {
        server: McpServer {
            id: format!("id-{name}"),
            name: name.into(),
            enabled,
            agents: vec![Agent::Codex],
            scope: None,
            transport: McpTransport::Remote {
                url: format!("https://{name}.example/mcp"),
                headers: vec![
                    McpEntry {
                        name: "Authorization".into(),
                        value: McpValue::Secret,
                    },
                    McpEntry {
                        name: "X-Mode".into(),
                        value: McpValue::Plain {
                            value: "fast".into(),
                        },
                    },
                ],
            },
            origin: McpOrigin::Custom,
            reviewed: reviewed.map(str::to_owned),
        },
        fingerprint: "fp".into(),
        secrets_set: vec!["Authorization".into()],
    }
}

fn list(revision: &str) -> McpServerList {
    McpServerList {
        revision: revision.into(),
        servers: vec![
            remote("alpha", true, Some("fp")),
            remote("beta", false, None),
        ],
        reserved: vec!["tsumugi".into(), "google".into()],
        agents: vec![Agent::Claude, Agent::Codex, Agent::OpenCode],
    }
}

fn loaded() -> McpState {
    let mut state = McpState::default();
    let outcome = state.finish_read(Reached::Answer(Answer::McpServers(Box::new(list("r1")))));
    assert!(matches!(outcome, McpReadOutcome::Loaded { .. }));
    state
}

fn definition(name: &str, secret: &str) -> McpDefinitionInput {
    McpDefinitionInput {
        bots_only: None,
        id: String::new(),
        name: name.into(),
        enabled: true,
        agents: vec![],
        origin: McpOriginInput::Custom,
        transport: McpTransportInput::Remote {
            url: "https://new.example/mcp".into(),
            headers: vec![plain_input("Authorization", McpEntryHow::Secret, secret)],
        },
    }
}

fn refused(reason: Refusal, revision: &str) -> Reached {
    Reached::Answer(Answer::McpServersRefused(Box::new(McpRefused {
        reason,
        current: list(revision),
    })))
}

fn review() -> McpReview {
    McpReview {
        id: "id-new".into(),
        name: "new".into(),
        fingerprint: "fp-new".into(),
        provider: McpProvider::Custom,
        target: McpTarget::Remote {
            url: "https://new.example/mcp".into(),
        },
        entries: vec![McpReviewEntry {
            name: "Authorization".into(),
            how: McpEntryKind::Secret,
            value: None,
        }],
        secrets_kept: vec![],
        is_new: true,
    }
}

fn sent(ask: &Ask) -> (&String, &Vec<McpServerEdit>, &Vec<McpReviewed>) {
    match ask {
        Ask::SaveMcpServers {
            expected_revision,
            servers,
            reviewed,
        } => (expected_revision, servers, reviewed),
        other => panic!("not a save: {other:?}"),
    }
}

#[test]
fn the_list_shows_names_and_whether_a_secret_is_set_and_never_a_value() {
    let McpReadOutcome::Loaded { page } =
        McpState::default().finish_read(Reached::Answer(Answer::McpServers(Box::new(list("r1")))))
    else {
        panic!("not loaded")
    };
    assert_eq!(page.revision, "r1");
    let alpha = &page.servers[0];
    assert_eq!(alpha.standing, McpStanding::On);
    assert!(alpha.can_check);
    assert_eq!(alpha.agents, ["codex"]);
    assert_eq!(alpha.summary, "https://alpha.example/mcp");
    let McpTransportView::Remote { headers, .. } = &alpha.transport else {
        panic!("not remote")
    };
    assert_eq!(headers[0].name, "Authorization");
    assert!(headers[0].secret_set);
    assert_eq!(headers[0].plain_value, None);
    assert_eq!(headers[1].plain_value.as_deref(), Some("fast"));
    assert_eq!(page.servers[1].standing, McpStanding::Off);
    assert!(!page.servers[1].can_check);
    assert_eq!(page.servers[1].standing_label, "Off");
    assert!(page.agents_note.contains("Claude Code, Codex and OpenCode"));
}

#[test]
fn a_server_enabled_but_not_confirmed_as_it_stands_is_waiting() {
    let mut waiting = list("r1");
    waiting.servers[0].server.reviewed = Some("older".into());
    let McpReadOutcome::Loaded { page } =
        McpState::default().finish_read(Reached::Answer(Answer::McpServers(Box::new(waiting))))
    else {
        panic!("not loaded")
    };
    assert_eq!(page.servers[0].standing, McpStanding::Waiting);
    assert!(!page.servers[0].can_check);
    assert!(page.servers[0].standing_label.contains("not started"));
}

#[test]
fn a_secret_that_has_no_value_yet_is_named_on_its_row() {
    let mut unset = list("r1");
    unset.servers[0].secrets_set.clear();
    let McpReadOutcome::Loaded { page } =
        McpState::default().finish_read(Reached::Answer(Answer::McpServers(Box::new(unset))))
    else {
        panic!("not loaded")
    };
    assert_eq!(page.servers[0].secrets_missing, ["Authorization"]);
}

#[test]
fn a_switch_a_delete_and_a_form_each_send_the_whole_list_with_one_change() {
    let state = loaded();
    let ask = state
        .save_ask(&McpChange::Switch {
            id: "id-beta".into(),
            enabled: true,
        })
        .unwrap();
    let (revision, servers, reviewed) = sent(&ask);
    assert_eq!(revision, "r1");
    assert!(reviewed.is_empty());
    assert_eq!(servers.len(), 2);
    assert!(servers[1].server.enabled);
    assert!(servers[0].server.enabled);
    assert!(servers.iter().all(|e| e.secrets.is_empty()));
    assert!(servers.iter().all(|e| e.server.reviewed.is_none()));

    let ask = state
        .save_ask(&McpChange::Delete {
            id: "id-alpha".into(),
        })
        .unwrap();
    let (_, servers, _) = sent(&ask);
    assert_eq!(servers.len(), 1);
    assert_eq!(servers[0].server.name, "beta");

    let ask = state
        .save_ask(&McpChange::Save {
            definition: definition("new", TYPED),
        })
        .unwrap();
    let (_, servers, _) = sent(&ask);
    assert_eq!(servers.len(), 3);
    assert_eq!(servers[2].server.name, "new");
    assert!(!servers[2].server.id.is_empty());
    assert_eq!(servers[2].secrets.len(), 1);
    assert_eq!(servers[2].secrets[0].value.expose(), TYPED);
}

#[test]
fn editing_a_server_replaces_it_and_a_secret_left_empty_is_not_sent() {
    let state = loaded();
    let mut form = state.page().unwrap().servers[0].form.clone();
    assert_eq!(form.id, "id-alpha");
    form.name = "alpha2".into();
    let ask = state
        .save_ask(&McpChange::Save { definition: form })
        .unwrap();
    let (_, servers, _) = sent(&ask);
    assert_eq!(servers.len(), 2);
    assert_eq!(servers[0].server.name, "alpha2");
    assert!(servers.iter().all(|e| e.secrets.is_empty()));
}

#[test]
fn a_change_of_what_the_list_does_not_hold_is_refused_before_it_is_sent() {
    let state = loaded();
    for change in [
        McpChange::Switch {
            id: "gone".into(),
            enabled: true,
        },
        McpChange::Delete { id: "gone".into() },
    ] {
        assert!(matches!(
            *state.save_ask(&change).unwrap_err(),
            McpSaveOutcome::Failed { .. }
        ));
    }
    assert!(matches!(
        *McpState::default()
            .save_ask(&McpChange::Confirm)
            .unwrap_err(),
        McpSaveOutcome::Failed { .. }
    ));
}

#[test]
fn a_definition_the_model_finds_wrong_is_refused_without_asking_and_without_the_secret() {
    let state = loaded();
    let mut bad = definition("Not Valid", TYPED);
    bad.transport = McpTransportInput::Remote {
        url: "http://elsewhere.example/mcp".into(),
        headers: vec![],
    };
    let McpSaveOutcome::Invalid { problems, .. } = *state
        .save_ask(&McpChange::Save { definition: bad })
        .unwrap_err()
    else {
        panic!("not refused")
    };
    assert!(problems[0].messages.len() >= 2);
    for name in ["tsumugi", "google"] {
        let McpSaveOutcome::Invalid { problems, .. } = *state
            .save_ask(&McpChange::Save {
                definition: definition(name, ""),
            })
            .unwrap_err()
        else {
            panic!("a reserved name was allowed")
        };
        assert!(problems[0].messages[0].contains("uses itself"));
    }
    let McpSaveOutcome::Invalid { problems, .. } = *state
        .save_ask(&McpChange::Save {
            definition: definition("alpha", ""),
        })
        .unwrap_err()
    else {
        panic!("a taken name was allowed")
    };
    assert!(problems[0].messages[0].contains("already called alpha"));
}

#[test]
fn a_list_changed_elsewhere_answers_with_the_fresh_list_and_the_core_holds_it() {
    let mut state = loaded();
    let change = McpChange::Switch {
        id: "id-beta".into(),
        enabled: true,
    };
    let outcome = state.finish_save(&change, refused(Refusal::Stale, "r2"));
    let McpSaveOutcome::Conflict { page, .. } = outcome else {
        panic!("not a conflict")
    };
    assert_eq!(page.revision, "r2");
    let ask = state.save_ask(&change).unwrap();
    assert_eq!(sent(&ask).0, "r2");
}

#[test]
fn what_the_work_host_finds_wrong_is_passed_through_by_entry() {
    let mut state = loaded();
    let outcome = state.finish_save(
        &McpChange::Confirm,
        refused(
            Refusal::Invalid {
                problems: vec![
                    McpProblem {
                        id: "id-alpha".into(),
                        message: "A name".into(),
                    },
                    McpProblem {
                        id: String::new(),
                        message: "Too many".into(),
                    },
                    McpProblem {
                        id: "id-alpha".into(),
                        message: "An address".into(),
                    },
                ],
            },
            "r1",
        ),
    );
    let McpSaveOutcome::Invalid { problems, .. } = outcome else {
        panic!("not invalid")
    };
    assert_eq!(problems[0].id, "");
    assert_eq!(problems[1].messages, ["A name", "An address"]);
}

fn waiting_for_yes(state: &mut McpState, change: &McpChange) -> McpConfirmation {
    let outcome = state.finish_save(
        change,
        refused(
            Refusal::NeedsReview {
                reviews: vec![review()],
            },
            "r1",
        ),
    );
    let McpSaveOutcome::NeedsConfirmation { confirmation, .. } = outcome else {
        panic!("not asked to confirm")
    };
    confirmation
}

#[test]
fn a_save_the_work_host_asks_to_confirm_shows_its_review_and_sends_nothing_again() {
    let mut state = loaded();
    let change = McpChange::Save {
        definition: definition("new", TYPED),
    };
    let confirmation = waiting_for_yes(&mut state, &change);
    let review = &confirmation.reviews[0];
    assert_eq!(
        review.provider,
        "Custom: written by you, not from the registry"
    );
    assert_eq!(review.target_label, "Connects to");
    assert_eq!(review.target, "https://new.example/mcp");
    assert_eq!(review.entries[0].line, "Authorization — secret, hidden");
    assert!(review.is_new);
    assert_eq!(
        confirmation.refs,
        [McpReviewRef {
            id: "id-new".into(),
            fingerprint: "fp-new".into()
        }]
    );
}

#[test]
fn confirming_sends_the_same_save_with_the_fingerprints_the_host_gave() {
    let mut state = loaded();
    let change = McpChange::Save {
        definition: definition("new", TYPED),
    };
    let confirmation = waiting_for_yes(&mut state, &change);
    let ask = state.confirm_ask(&change, &confirmation.refs).unwrap();
    let (revision, servers, reviewed) = sent(&ask);
    assert_eq!(revision, "r1");
    assert_eq!(servers.len(), 3);
    assert_eq!(servers[2].secrets[0].value.expose(), TYPED);
    assert_eq!(
        reviewed,
        &[McpReviewed {
            id: "id-new".into(),
            fingerprint: "fp-new".into()
        }]
    );
}

#[test]
fn nothing_is_confirmed_that_was_not_reviewed_or_not_shown() {
    let mut state = loaded();
    let change = McpChange::Save {
        definition: definition("new", TYPED),
    };
    // Nothing waits for a yes yet.
    assert!(matches!(
        *state.confirm_ask(&change, &[]).unwrap_err(),
        McpSaveOutcome::Failed { .. }
    ));
    let confirmation = waiting_for_yes(&mut state, &change);
    // Another form than the one reviewed.
    let other = McpChange::Save {
        definition: definition("another", TYPED),
    };
    assert!(state.confirm_ask(&other, &confirmation.refs).is_err());
    // A fingerprint the host did not give, and none at all.
    let invented = [McpReviewRef {
        id: "id-new".into(),
        fingerprint: "fp-made-up".into(),
    }];
    assert!(state.confirm_ask(&change, &invented).is_err());
    assert!(state.confirm_ask(&change, &[]).is_err());
    // A typed secret changing is not another form, but the name is.
    assert!(
        state
            .confirm_ask(
                &McpChange::Save {
                    definition: definition("new", "typed again")
                },
                &confirmation.refs
            )
            .is_ok()
    );
}

#[test]
fn reading_or_saving_again_drops_what_waited_for_a_yes() {
    let mut state = loaded();
    let change = McpChange::Confirm;
    let confirmation = waiting_for_yes(&mut state, &change);
    state.finish_read(Reached::Answer(Answer::McpServers(Box::new(list("r1")))));
    assert!(state.confirm_ask(&change, &confirmation.refs).is_err());
    let confirmation = waiting_for_yes(&mut state, &change);
    state.finish_save(&change, Reached::Failed("busy".into()));
    assert!(state.confirm_ask(&change, &confirmation.refs).is_err());
}

#[test]
fn a_save_is_saved_failed_or_unknown_and_a_lost_answer_is_never_saved() {
    let mut state = loaded();
    let change = McpChange::Confirm;
    let saved = state.finish_save(
        &change,
        Reached::Answer(Answer::McpServersSaved(Box::new(list("r2")))),
    );
    assert!(matches!(saved, McpSaveOutcome::Saved { page } if page.revision == "r2"));
    assert!(matches!(
        state.finish_save(&change, Reached::Lost("hung up".into())),
        McpSaveOutcome::Unknown { .. }
    ));
    assert!(matches!(
        state.finish_save(&change, Reached::Failed("The connection changed".into())),
        McpSaveOutcome::Failed { .. }
    ));
    assert!(matches!(
        state.finish_save(
            &change,
            Reached::Answer(Answer::Failed { text: "no".into() })
        ),
        McpSaveOutcome::Failed { .. }
    ));
    assert!(matches!(
        state.finish_save(&change, Reached::Unsupported),
        McpSaveOutcome::Unsupported { why } if why.contains("update")
    ));
}

#[test]
fn a_typed_secret_is_in_the_save_request_alone() {
    let mut state = loaded();
    let change = McpChange::Save {
        definition: definition("new", TYPED),
    };
    // The change a screen holds prints no secret.
    assert!(!format!("{change:?}").contains(TYPED));
    let ask = state.save_ask(&change).unwrap();
    assert!(!format!("{ask:?}").contains(TYPED));
    assert!(serde_json::to_string(&ask).unwrap().contains(TYPED));
    // What is held for a yes holds none.
    let confirmation = waiting_for_yes(&mut state, &change);
    let pending = state.pending.as_ref().unwrap();
    assert!(!format!("{:?}", pending.change).contains(TYPED));
    assert!(!format!("{:?}", pending.reviews).contains(TYPED));
    assert!(!format!("{:?}", state.list).contains(TYPED));
    // No outcome shows one, whatever it comes to.
    let outcomes = [
        format!("{confirmation:?}"),
        format!(
            "{:?}",
            state.finish_save(&change, Reached::Lost(format!("lost {TYPED}")))
        )
        .replace(TYPED, ""),
        format!(
            "{:?}",
            state.finish_save(
                &change,
                Reached::Answer(Answer::McpServersSaved(Box::new(list("r3"))))
            )
        ),
        format!(
            "{:?}",
            state.finish_save(&change, refused(Refusal::Stale, "r4"))
        ),
        format!(
            "{:?}",
            state.finish_save(
                &change,
                refused(
                    Refusal::Invalid {
                        problems: vec![McpProblem {
                            id: "id-alpha".into(),
                            message: "bad".into()
                        }]
                    },
                    "r5"
                )
            )
        ),
        format!("{:?}", state.finish_save(&change, Reached::Unsupported)),
        format!("{:?}", state.page()),
    ];
    for shown in outcomes {
        assert!(!shown.contains(TYPED), "{shown}");
        assert!(!shown.contains(HELD), "{shown}");
    }
}

#[test]
fn a_secret_entry_prints_as_a_secret_and_a_plain_one_as_itself() {
    let secret = plain_input("TOKEN", McpEntryHow::Secret, TYPED);
    let plain = plain_input("MODE", McpEntryHow::Plain, "fast");
    assert!(!format!("{secret:?}").contains(TYPED));
    assert!(format!("{secret:?}").contains("<secret>"));
    assert!(format!("{plain:?}").contains("fast"));
}

#[test]
fn a_registry_search_of_fewer_than_three_characters_asks_nothing() {
    let mut state = loaded();
    for query in ["", "a", "  ab  ", "日本"] {
        assert!(matches!(
            state.search_ask(query, None),
            Err(McpRegistryOutcome::TooShort { min: 3, .. })
        ));
    }
    assert!(state.search_ask("abc", None).is_ok());
    assert!(state.search_ask("日本語", None).is_ok());
}

fn candidate(name: &str, runnable: bool) -> McpCandidate {
    McpCandidate {
        name: name.into(),
        title: None,
        description: "does things".into(),
        version: "1.0".into(),
        repository: Some("http://insecure.example".into()),
        website: None,
        options: vec![McpOption {
            source: McpOptionSource::Package {
                registry_type: "npm".into(),
            },
            target: "pkg".into(),
            version: None,
            fields: vec![McpField {
                name: "TOKEN".into(),
                description: String::new(),
                required: true,
                secret: true,
                default: None,
            }],
            draft: runnable.then(|| McpDraft {
                name: "pkg".into(),
                transport: McpTransport::Stdio {
                    command: "npx".into(),
                    args: vec!["-y".into(), "pkg@1.0".into()],
                    env: vec![McpEntry {
                        name: "TOKEN".into(),
                        value: McpValue::Secret,
                    }],
                },
                origin: McpOrigin::Custom,
            }),
            unsupported: (!runnable).then(|| "A package of an unsupported kind".into()),
        }],
    }
}

fn page(names: &[&str], next: Option<&str>) -> Reached {
    Reached::Answer(Answer::McpRegistry(Box::new(McpRegistryPage {
        candidates: names.iter().map(|n| candidate(n, *n != "cannot")).collect(),
        next_cursor: next.map(str::to_owned),
    })))
}

#[test]
fn a_page_of_the_registry_gives_each_option_a_form_or_the_reason_it_has_none() {
    let mut state = loaded();
    state.search_ask("files", None).unwrap();
    let McpRegistryOutcome::Found {
        candidates,
        next_cursor,
        ..
    } = state.finish_search("files", page(&["one", "cannot"], Some("c2")))
    else {
        panic!("not found")
    };
    assert_eq!(next_cursor.as_deref(), Some("c2"));
    let option = &candidates[0].options[0];
    assert_eq!(option.label, "Package (npm)");
    assert_eq!(
        option.fields_line.as_deref(),
        Some("Takes TOKEN (required, secret)")
    );
    let template = option.template.as_ref().unwrap();
    assert!(template.id.is_empty());
    let McpTransportInput::Stdio { env, .. } = &template.transport else {
        panic!("not a command")
    };
    assert_eq!(
        (env[0].how, env[0].value.as_str()),
        (McpEntryHow::Secret, "")
    );
    assert_eq!(candidates[0].repository, None);
    assert_eq!(candidates[0].title, "one");
    let cannot = &candidates[1].options[0];
    assert!(cannot.template.is_none());
    assert_eq!(
        cannot.unsupported.as_deref(),
        Some("A package of an unsupported kind")
    );
}

#[test]
fn the_next_page_is_appended_without_repeating_a_server_and_a_typed_over_answer_is_dropped() {
    let mut state = loaded();
    state.search_ask("files", None).unwrap();
    state.finish_search("files", page(&["one", "two"], Some("c2")));
    assert!(state.search_ask("files", Some("c2".into())).is_ok());
    let McpRegistryOutcome::Found {
        candidates,
        next_cursor,
        ..
    } = state.finish_search("files", page(&["two", "three"], None))
    else {
        panic!("not found")
    };
    assert_eq!(
        candidates
            .iter()
            .map(|c| c.name.as_str())
            .collect::<Vec<_>>(),
        ["one", "two", "three"]
    );
    assert_eq!(next_cursor, None);
    // A page of another query is not a continuation.
    assert!(state.search_ask("other", Some("c2".into())).is_err());
    // The answer of a query that was typed over is not shown.
    state.search_ask("slack", None).unwrap();
    assert!(matches!(
        state.finish_search("files", page(&["late"], None)),
        McpRegistryOutcome::Failed { .. }
    ));
}

#[test]
fn each_registry_failure_has_a_text_of_its_own() {
    let mut state = loaded();
    state.search_ask("files", None).unwrap();
    let mut texts = std::collections::BTreeSet::new();
    for error in [
        McpRegistryError::Timeout,
        McpRegistryError::Offline,
        McpRegistryError::Status { code: 503 },
        McpRegistryError::BadResponse,
        McpRegistryError::TooLarge,
    ] {
        let McpRegistryOutcome::RegistryFailed { why } = state.finish_search(
            "files",
            Reached::Answer(Answer::McpRegistryFailed { error }),
        ) else {
            panic!("not a registry failure")
        };
        texts.insert(why);
    }
    assert_eq!(texts.len(), 5);
}

#[test]
fn a_check_is_asked_of_a_listed_server_and_says_what_it_found() {
    let state = loaded();
    assert!(state.probe_ask("gone").is_err());
    assert_eq!(
        state.probe_ask("id-alpha").unwrap(),
        Ask::ProbeMcpServer {
            id: "id-alpha".into()
        }
    );
    let probed = |status| {
        finish_probe(Reached::Answer(Answer::McpProbed {
            id: "id-alpha".into(),
            status,
        }))
    };
    let McpProbeOutcome::Done { tone, text } = probed(McpProbeStatus::Reachable {
        server_name: Some("files".into()),
        server_version: Some("2".into()),
        tools: 3,
    }) else {
        panic!("not done")
    };
    assert_eq!(tone, McpTone::Good);
    assert_eq!(text, "Reachable (3 tools) · files 2");
    let McpProbeOutcome::Done { tone, text } = probed(McpProbeStatus::NeedsAuth {
        status: 401,
        auth_header_set: false,
    }) else {
        panic!("not done")
    };
    assert_eq!(tone, McpTone::Warn);
    assert!(text.contains("HTTP 401"));
    let McpProbeOutcome::Done { tone, text } = probed(McpProbeStatus::Failed {
        reason: McpProbeFailure::MissingSecret,
        detail: "Authorization".into(),
    }) else {
        panic!("not done")
    };
    assert_eq!(tone, McpTone::Bad);
    assert_eq!(text, "Failed: a secret has no value — Authorization");
}

#[test]
fn what_other_tools_have_is_grouped_by_file_with_templates_of_names_only() {
    let found =
        |name: &str, source: McpSource, path: &str, target: McpTarget| DiscoveredMcpServer {
            name: name.into(),
            target,
            entries: vec!["API_KEY".into()],
            source,
            path: path.into(),
            enabled: Some(false),
            kept: name == "kept",
        };
    let outcome = finish_discover(Reached::Answer(Answer::McpDiscovered {
        found: vec![
            found(
                "Fetch Tool",
                McpSource::Codex,
                "/home/u/.codex/config.toml",
                McpTarget::Stdio {
                    command_line: "npx -y fetch".into(),
                },
            ),
            found(
                "kept",
                McpSource::ClaudeUser,
                "/home/u/.claude.json",
                McpTarget::Remote {
                    url: "https://x.example/mcp".into(),
                },
            ),
        ],
        problems: vec![McpDiscoveryProblem {
            source: McpSource::CursorUser,
            path: "/home/u/.cursor/mcp.json".into(),
            problem: "not valid JSON".into(),
        }],
        truncated: true,
    }));
    let McpDiscoverOutcome::Found {
        groups,
        truncated_note,
    } = outcome
    else {
        panic!("not found")
    };
    assert!(truncated_note.is_some());
    assert_eq!(
        groups.iter().map(|g| g.label.as_str()).collect::<Vec<_>>(),
        ["Claude Code · user", "Codex", "Cursor · user"]
    );
    assert_eq!(groups[2].problem.as_deref(), Some("not valid JSON"));
    let fetch = &groups[1].servers[0];
    assert_eq!(fetch.enabled_note.as_deref(), Some("off there"));
    assert!(groups[0].servers[0].kept);
    assert_eq!(fetch.template.name, "fetch-tool");
    let McpTransportInput::Stdio {
        command, args, env, ..
    } = &fetch.template.transport
    else {
        panic!("not a command")
    };
    assert_eq!(
        (command.as_str(), args.as_slice()),
        ("npx", ["-y".to_string(), "fetch".to_string()].as_slice())
    );
    assert_eq!(
        (env[0].name.as_str(), env[0].how, env[0].value.as_str()),
        ("API_KEY", McpEntryHow::Secret, "")
    );
}

#[test]
fn a_host_that_does_not_speak_mcp_servers_is_told_to_update_by_every_ask() {
    let mut state = McpState::default();
    assert!(matches!(
        state.finish_read(Reached::Unsupported),
        McpReadOutcome::Unsupported { why } if why.contains("update")
    ));
    assert!(matches!(
        state.finish_search("abc", Reached::Unsupported),
        McpRegistryOutcome::Unsupported { .. }
    ));
    assert!(matches!(
        finish_probe(Reached::Unsupported),
        McpProbeOutcome::Unsupported { .. }
    ));
    assert!(matches!(
        finish_discover(Reached::Unsupported),
        McpDiscoverOutcome::Unsupported { .. }
    ));
}

#[test]
fn a_read_that_fails_keeps_what_was_held_and_says_why() {
    let mut state = loaded();
    assert!(matches!(
        state.finish_read(Reached::Failed("The connection changed".into())),
        McpReadOutcome::Failed { .. }
    ));
    assert_eq!(state.page().unwrap().revision, "r1");
}

#[test]
fn oauth_reports_reauthentication() {
    let status = tsumugi_protocol::McpOAuthStatus {
        needs_login: true,
        ..Default::default()
    };
    let RemoteAuthResult::Status { label, .. } =
        auth_result(Reached::Answer(Answer::McpOAuth(Box::new(status))))
    else {
        panic!()
    };
    assert_eq!(label, "Sign in again");
}

#[test]
fn a_form_says_the_scope_it_was_given_and_says_nothing_where_none_is_offered() {
    let mut state = loaded();
    let mut chosen = definition("gamma", "");
    let scope_of = |input: &McpDefinitionInput| edit_of(input).unwrap().server.scope;
    assert_eq!(scope_of(&chosen), None);
    chosen.bots_only = Some(true);
    assert_eq!(scope_of(&chosen), Some(McpScope::Bots));
    chosen.bots_only = Some(false);
    assert_eq!(scope_of(&chosen), Some(McpScope::All));

    let mut kept = list("r2");
    kept.servers[0].server.scope = Some(McpScope::Bots);
    state.offer_scopes(true);
    let McpReadOutcome::Loaded { page } =
        state.finish_read(Reached::Answer(Answer::McpServers(Box::new(kept))))
    else {
        panic!("not loaded")
    };
    assert!(page.scopes_supported);
    let rows: Vec<_> = page.servers.iter().map(|row| row.bots_only).collect();
    assert_eq!(rows, [true, false]);
    assert_eq!(page.servers[0].form.bots_only, Some(true));
}
