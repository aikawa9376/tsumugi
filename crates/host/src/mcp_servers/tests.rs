use std::os::unix::fs::PermissionsExt;

use super::fixture::*;
use super::*;
use tsumugi_protocol::{McpSecretInput, McpServerList, Secret};

#[test]
fn nothing_kept_reads_as_an_empty_list_with_the_names_to_avoid() {
    let dir = new_dir();
    let list = current(dir.path());
    assert!(list.servers.is_empty());
    assert!(list.reserved.contains(&"tsumugi".to_owned()));
    assert!(list.reserved.contains(&"google_gmail".to_owned()));
    assert_eq!(
        list.agents,
        [
            Agent::Claude,
            Agent::Codex,
            Agent::Pi,
            Agent::OpenCode,
            Agent::Antigravity
        ]
    );
    assert_eq!(current(dir.path()).revision, list.revision);
}

#[test]
fn a_disabled_server_is_saved_without_a_review_and_read_back_with_what_is_set() {
    let dir = new_dir();
    let revision = current(dir.path()).revision;
    let list = saved(
        save(
            dir.path(),
            &revision,
            vec![edit(stdio("a", "files", false), Some(SENTINEL))],
            &[],
        )
        .unwrap(),
    );
    assert_eq!(list, current(dir.path()));
    let view = &list.servers[0];
    assert_eq!(view.server.name, "files");
    assert_eq!(view.secrets_set, ["API_KEY"]);
    assert_eq!(view.server.reviewed, None);
    assert_ne!(list.revision, revision);
}

fn bots_only(mut server: McpServer) -> McpServer {
    server.scope = Some(McpScope::Bots);
    server
}

fn granted_names(dir: &Path, granted: &[&str]) -> Vec<String> {
    let granted: Vec<String> = granted.iter().map(|id| (*id).to_owned()).collect();
    enabled_in(dir, Agent::Claude, &|_| None, &|s| s.given_to(&granted))
        .into_iter()
        .map(|server| server.name)
        .collect()
}

#[test]
fn a_save_that_says_nothing_of_the_scope_keeps_it_and_changing_it_asks_no_review() {
    let dir = new_dir();
    let list = save_confirmed(
        dir.path(),
        vec![edit(bots_only(stdio("a", "files", true)), Some(SENTINEL))],
    );
    let confirmed = list.servers[0].fingerprint.clone();
    let again = saved(
        save(
            dir.path(),
            &list.revision,
            vec![edit(stdio("a", "files", true), None)],
            &[],
        )
        .unwrap(),
    );
    assert_eq!(again.servers[0].server.scope, Some(McpScope::Bots));

    let mut all = stdio("a", "files", true);
    all.scope = Some(McpScope::All);
    let changed = saved(save(dir.path(), &again.revision, vec![edit(all, None)], &[]).unwrap());
    assert_eq!(changed.servers[0].server.scope, Some(McpScope::All));
    assert_eq!(changed.servers[0].fingerprint, confirmed);
}

#[test]
fn a_server_for_selected_bots_reaches_only_a_bot_it_is_on_for_and_a_shared_declaration() {
    let dir = new_dir();
    save_confirmed(
        dir.path(),
        vec![
            edit(stdio("a", "open", true), Some(SENTINEL)),
            edit(bots_only(stdio("b", "kept", true)), Some(SENTINEL)),
        ],
    );
    assert_eq!(granted_names(dir.path(), &[]), ["open"]);
    assert_eq!(granted_names(dir.path(), &["other"]), ["open"]);
    assert_eq!(granted_names(dir.path(), &["b"]), ["open", "kept"]);
    let declared = enabled_in(dir.path(), Agent::Antigravity, &|_| None, &|_| true);
    assert_eq!(
        declared
            .iter()
            .map(|server| (server.name.as_str(), server.bots_only))
            .collect::<Vec<_>>(),
        [("open", false), ("kept", true)]
    );
    assert!(grantable(dir.path(), "b").is_ok());
    assert!(grantable(dir.path(), "a").is_err());
    assert!(grantable(dir.path(), "gone").is_err());
    let offered = for_selected_bots(dir.path()).unwrap();
    assert_eq!(
        offered
            .iter()
            .map(|view| view.server.id.as_str())
            .collect::<Vec<_>>(),
        ["b"]
    );
}

#[test]
fn the_values_are_in_a_private_file_and_the_definitions_have_none() {
    let dir = new_dir();
    let mcp = dir.path().join("mcp");
    save_confirmed(&mcp, vec![edit(stdio("a", "files", true), Some(SENTINEL))]);
    let servers = std::fs::read_to_string(servers_file(&mcp)).unwrap();
    let secrets = std::fs::read_to_string(secrets_file(&mcp)).unwrap();
    assert!(!servers.contains(SENTINEL), "{servers}");
    assert!(secrets.contains(SENTINEL));
    for (path, mode) in [
        (secrets_file(&mcp), 0o600),
        (servers_file(&mcp), 0o600),
        (mcp.clone(), 0o700),
    ] {
        let found = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(found, mode, "{}", path.display());
    }
}

#[test]
fn enabling_what_is_new_is_refused_until_the_exact_fingerprint_is_named_and_nothing_is_written() {
    let dir = new_dir();
    let revision = current(dir.path()).revision;
    let edits = vec![edit(stdio("a", "files", true), Some(SENTINEL))];
    let refused = refusal(save(dir.path(), &revision, edits.clone(), &[]).unwrap());
    let McpRefusal::NeedsReview { reviews } = refused.reason else {
        panic!("{:?}", refused.reason);
    };
    assert_eq!(reviews.len(), 1);
    let review = &reviews[0];
    assert_eq!(
        (review.id.as_str(), review.name.as_str(), review.is_new),
        ("a", "files", true)
    );
    assert_eq!(review.provider, McpProvider::Custom);
    assert_eq!(
        review.target,
        McpTarget::Stdio {
            command_line: "npx -y pkg@1".into()
        }
    );
    assert_eq!(
        review.entries,
        [McpReviewEntry {
            name: "API_KEY".into(),
            how: McpEntryKind::Secret,
            value: None
        }]
    );
    assert!(!servers_file(dir.path()).exists());
    assert!(!secrets_file(dir.path()).exists());
    assert_eq!(refused.current, current(dir.path()));
    // A different fingerprint, or another id, is not the confirmation.
    for wrong in [
        McpReviewed {
            id: "a".into(),
            fingerprint: "0".repeat(64),
        },
        McpReviewed {
            id: "b".into(),
            fingerprint: review.fingerprint.clone(),
        },
    ] {
        let again = refusal(save(dir.path(), &revision, edits.clone(), &[wrong]).unwrap());
        assert!(matches!(again.reason, McpRefusal::NeedsReview { .. }));
    }
    let right = McpReviewed {
        id: "a".into(),
        fingerprint: review.fingerprint.clone(),
    };
    let list = saved(save(dir.path(), &revision, edits, &[right]).unwrap());
    assert_eq!(
        list.servers[0].server.reviewed,
        Some(review.fingerprint.clone())
    );
    assert!(list.servers[0].server.enabled);
}

#[test]
fn a_confirmation_a_client_writes_into_the_definition_is_ignored() {
    let dir = new_dir();
    let revision = current(dir.path()).revision;
    let mut server = stdio("a", "files", true);
    server.reviewed = Some(fingerprint(&server));
    let refused = refusal(
        save(
            dir.path(),
            &revision,
            vec![edit(server, Some(SENTINEL))],
            &[],
        )
        .unwrap(),
    );
    assert!(matches!(refused.reason, McpRefusal::NeedsReview { .. }));
}

#[test]
fn changing_what_runs_asks_again_and_changing_the_rest_does_not() {
    let dir = new_dir();
    let list = save_confirmed(
        dir.path(),
        vec![edit(stdio("a", "files", true), Some(SENTINEL))],
    );
    let mut server = list.servers[0].server.clone();
    // The name, the switch and the agents are not what runs.
    server.name = "renamed".into();
    server.agents = vec![Agent::Claude];
    server.enabled = false;
    let again = saved(
        save(
            dir.path(),
            &list.revision,
            vec![edit(server.clone(), None)],
            &[],
        )
        .unwrap(),
    );
    server.enabled = true;
    let still = saved(
        save(
            dir.path(),
            &again.revision,
            vec![edit(server.clone(), None)],
            &[],
        )
        .unwrap(),
    );
    assert_eq!(still.servers[0].fingerprint, list.servers[0].fingerprint);
    for change in [
        |s: &mut McpServer| {
            if let McpTransport::Stdio { command, .. } = &mut s.transport {
                *command = "bunx".into();
            }
        },
        |s: &mut McpServer| {
            if let McpTransport::Stdio { args, .. } = &mut s.transport {
                args.push("--flag".into());
            }
        },
        |s: &mut McpServer| {
            if let McpTransport::Stdio { env, .. } = &mut s.transport {
                env.push(entry("EXTRA", McpValue::Plain { value: "1".into() }));
            }
        },
        |s: &mut McpServer| {
            if let McpTransport::Stdio { env, .. } = &mut s.transport {
                env[0] = entry("API_KEY", McpValue::Inherit);
            }
        },
        |s: &mut McpServer| {
            s.origin = McpOrigin::Registry {
                name: "io.github.a/b".into(),
                version: "1".into(),
                repository: None,
            };
        },
    ] {
        let mut changed = server.clone();
        change(&mut changed);
        let refused = refusal(
            save(
                dir.path(),
                &still.revision,
                vec![edit(changed.clone(), None)],
                &[],
            )
            .unwrap(),
        );
        assert!(
            matches!(refused.reason, McpRefusal::NeedsReview { .. }),
            "{changed:?}"
        );
        assert_eq!(refused.current, current(dir.path()));
    }
}

#[test]
fn a_changed_entry_may_be_saved_disabled_but_asks_when_it_is_enabled_again() {
    let dir = new_dir();
    let list = save_confirmed(
        dir.path(),
        vec![edit(stdio("a", "files", true), Some(SENTINEL))],
    );
    let mut server = list.servers[0].server.clone();
    server.enabled = false;
    if let McpTransport::Stdio { command, .. } = &mut server.transport {
        *command = "other".into();
    }
    let off = saved(
        save(
            dir.path(),
            &list.revision,
            vec![edit(server.clone(), None)],
            &[],
        )
        .unwrap(),
    );
    server.enabled = true;
    let refused = refusal(save(dir.path(), &off.revision, vec![edit(server, None)], &[]).unwrap());
    assert!(matches!(refused.reason, McpRefusal::NeedsReview { .. }));
}

#[test]
fn a_new_target_keeps_the_secrets_held_and_the_review_flags_that_they_will_be_sent_there() {
    let dir = new_dir();
    let list = save_confirmed(
        dir.path(),
        vec![edit(remote("a", "api", true), Some(SENTINEL))],
    );
    let mut server = list.servers[0].server.clone();
    if let McpTransport::Remote { url, .. } = &mut server.transport {
        *url = "https://elsewhere.example.org/mcp".into();
    }
    let refused = refusal(
        save(
            dir.path(),
            &list.revision,
            vec![edit(server.clone(), None)],
            &[],
        )
        .unwrap(),
    );
    let McpRefusal::NeedsReview { reviews } = refused.reason else {
        panic!()
    };
    assert_eq!(reviews[0].secrets_kept, ["Authorization"]);
    assert!(!reviews[0].is_new);
    // A value given again is not one that is kept.
    let refused = refusal(
        save(
            dir.path(),
            &list.revision,
            vec![edit(server.clone(), Some("another"))],
            &[],
        )
        .unwrap(),
    );
    let McpRefusal::NeedsReview { reviews } = refused.reason else {
        panic!()
    };
    assert!(reviews[0].secrets_kept.is_empty());
    // Confirmed, the value held stays without being sent again.
    let all = [McpReviewed {
        id: "a".into(),
        fingerprint: reviews[0].fingerprint.clone(),
    }];
    let list = saved(save(dir.path(), &list.revision, vec![edit(server, None)], &all).unwrap());
    assert_eq!(list.servers[0].secrets_set, ["Authorization"]);
}

#[test]
fn a_save_made_from_a_stale_revision_is_refused_with_the_list_as_it_is_and_writes_nothing() {
    let dir = new_dir();
    let first = current(dir.path()).revision;
    let one = save_confirmed(
        dir.path(),
        vec![edit(stdio("a", "files", false), Some(SENTINEL))],
    );
    let before = std::fs::read(servers_file(dir.path())).unwrap();
    let refused = refusal(
        save(
            dir.path(),
            &first,
            vec![edit(stdio("b", "other", false), None)],
            &[],
        )
        .unwrap(),
    );
    assert_eq!(refused.reason, McpRefusal::Stale);
    assert_eq!(refused.current, one);
    assert_eq!(std::fs::read(servers_file(dir.path())).unwrap(), before);
    // Setting or clearing a secret is a change of the revision too.
    let more = saved(
        save(
            dir.path(),
            &one.revision,
            vec![edit(stdio("a", "files", false), Some("new"))],
            &[],
        )
        .unwrap(),
    );
    assert_eq!(more.servers[0].secrets_set, ["API_KEY"]);
    let mut cleared = stdio("a", "files", false);
    cleared.transport = McpTransport::Stdio {
        command: "npx".into(),
        args: vec![],
        env: vec![entry("API_KEY", McpValue::Plain { value: "x".into() })],
    };
    let after = saved(save(dir.path(), &more.revision, vec![edit(cleared, None)], &[]).unwrap());
    assert!(after.servers[0].secrets_set.is_empty());
    assert_ne!(after.revision, more.revision);
    assert!(
        !std::fs::read_to_string(secrets_file(dir.path()))
            .unwrap()
            .contains("new")
    );
}

#[test]
fn a_secret_changing_changes_the_revision_without_the_definition_changing() {
    let dir = new_dir();
    let one = save_confirmed(
        dir.path(),
        vec![edit(stdio("a", "files", false), Some("one"))],
    );
    let two = saved(
        save(
            dir.path(),
            &one.revision,
            vec![edit(stdio("a", "files", false), Some("two"))],
            &[],
        )
        .unwrap(),
    );
    // Whether a secret is set is what the revision knows, never its value.
    assert_eq!(one.revision, two.revision);
    let none = saved(
        save(
            dir.path(),
            &two.revision,
            vec![edit(stdio("b", "files", false), None)],
            &[],
        )
        .unwrap(),
    );
    assert_ne!(none.revision, two.revision);
}

#[test]
fn what_is_wrong_is_named_per_entry_and_nothing_is_written() {
    let dir = new_dir();
    let revision = current(dir.path()).revision;
    let mut bad_url = remote("c", "third", false);
    bad_url.transport = McpTransport::Remote {
        url: "http://example.com/mcp".into(),
        headers: vec![],
    };
    let cases: Vec<(Vec<McpServerEdit>, &str, &str)> = vec![
        (
            vec![edit(stdio("a", "tsumugi", false), None)],
            "a",
            "Tsumugi uses",
        ),
        (
            vec![edit(stdio("a", "slack", false), None)],
            "a",
            "Tsumugi uses",
        ),
        (vec![edit(stdio("a", "Bad Name", false), None)], "a", "a-z"),
        (
            vec![
                edit(stdio("a", "same", false), None),
                edit(stdio("b", "same", false), None),
            ],
            "b",
            "used twice",
        ),
        (
            vec![
                edit(stdio("a", "one", false), None),
                edit(stdio("a", "two", false), None),
            ],
            "a",
            "id is used twice",
        ),
        (vec![edit(bad_url, None)], "c", "localhost"),
        (
            vec![edit(stdio("a", "files", true), None)],
            "a",
            "API_KEY has no value",
        ),
        (
            vec![edit(stdio("a", "files", false), Some(""))],
            "a",
            "cannot be kept",
        ),
    ];
    for (edits, id, message) in cases {
        let refused = refusal(save(dir.path(), &revision, edits, &[]).unwrap());
        let McpRefusal::Invalid { problems } = refused.reason else {
            panic!("{:?}", refused.reason);
        };
        assert!(
            problems
                .iter()
                .any(|p| p.id == id && p.message.contains(message)),
            "{message}: {problems:?}"
        );
    }
    let mut stray = edit(stdio("a", "files", false), None);
    stray.secrets.push(McpSecretInput {
        name: "NOT_AN_ENTRY".into(),
        value: Secret::new(SENTINEL),
    });
    let refused = refusal(save(dir.path(), &revision, vec![stray], &[]).unwrap());
    let McpRefusal::Invalid { problems } = refused.reason else {
        panic!()
    };
    assert!(problems[0].message.contains("not a secret entry"));
    assert!(!servers_file(dir.path()).exists());
    assert!(!secrets_file(dir.path()).exists());
}

#[test]
fn a_header_secret_cannot_carry_a_line_break() {
    let dir = new_dir();
    let revision = current(dir.path()).revision;
    let refused = refusal(
        save(
            dir.path(),
            &revision,
            vec![edit(
                remote("a", "api", false),
                Some("Bearer x\r\nX-Evil: 1"),
            )],
            &[],
        )
        .unwrap(),
    );
    assert!(matches!(refused.reason, McpRefusal::Invalid { .. }));
}

#[test]
fn leaving_an_entry_out_forgets_its_secrets_and_so_does_dropping_a_secret_entry() {
    let dir = new_dir();
    let list = save_confirmed(
        dir.path(),
        vec![
            edit(stdio("a", "one", false), Some("first-value")),
            edit(stdio("b", "two", false), Some("second-value")),
        ],
    );
    let list = saved(
        save(
            dir.path(),
            &list.revision,
            vec![edit(stdio("a", "one", false), None)],
            &[],
        )
        .unwrap(),
    );
    let secrets = std::fs::read_to_string(secrets_file(dir.path())).unwrap();
    assert!(
        secrets.contains("first-value") && !secrets.contains("second-value"),
        "{secrets}"
    );
    let mut plain = stdio("a", "one", false);
    plain.transport = McpTransport::Stdio {
        command: "x".into(),
        args: vec![],
        env: vec![],
    };
    saved(save(dir.path(), &list.revision, vec![edit(plain, None)], &[]).unwrap());
    let secrets = std::fs::read_to_string(secrets_file(dir.path())).unwrap();
    assert!(!secrets.contains("first-value"), "{secrets}");
}

#[test]
fn no_answer_the_host_gives_holds_a_secret_value_in_any_form() {
    let dir = new_dir();
    let mut answers = Vec::new();
    let revision = current(dir.path()).revision;
    let secret_edit = vec![edit(stdio("a", "files", true), Some(SENTINEL))];
    // Refused for a review, for a problem, as stale; saved; read.
    answers.push(save(dir.path(), &revision, secret_edit.clone(), &[]).unwrap());
    answers.push(
        save(
            dir.path(),
            &revision,
            vec![edit(stdio("a", "tsumugi", false), Some(SENTINEL))],
            &[],
        )
        .unwrap(),
    );
    let Answer::McpServersRefused(refused) = &answers[0] else {
        panic!()
    };
    let McpRefusal::NeedsReview { reviews } = &refused.reason else {
        panic!()
    };
    let all = [McpReviewed {
        id: "a".into(),
        fingerprint: reviews[0].fingerprint.clone(),
    }];
    answers.push(save(dir.path(), &revision, secret_edit.clone(), &all).unwrap());
    answers.push(save(dir.path(), &revision, secret_edit, &all).unwrap());
    answers.push(read(dir.path()).unwrap());
    assert!(matches!(answers[2], Answer::McpServersSaved(_)));
    assert!(matches!(&answers[3], Answer::McpServersRefused(r) if r.reason == McpRefusal::Stale));
    for answer in &answers {
        let wire = tsumugi_protocol::encode(answer);
        assert!(!wire.contains(SENTINEL), "{wire}");
        assert!(!format!("{answer:?}").contains(SENTINEL));
    }
    // Nor does the stored state when printed, nor a launch.
    let held = load(dir.path()).unwrap();
    assert!(!format!("{held:?}").contains(SENTINEL));
    for server in enabled_in(dir.path(), Agent::Claude, &|_| None, &|_| true) {
        assert!(!format!("{server:?}").contains(SENTINEL), "{server:?}");
    }
}

#[test]
fn an_unreadable_file_is_reported_without_its_text() {
    let dir = new_dir();
    tsumugi_sys::fs::private_dir(dir.path()).unwrap();
    std::fs::write(
        secrets_file(dir.path()),
        format!("{{\"a\": \"{SENTINEL}\" oops"),
    )
    .unwrap();
    let error = read(dir.path()).unwrap_err();
    assert!(
        error.contains("secrets.json") && !error.contains(SENTINEL),
        "{error}"
    );
    std::fs::write(servers_file(dir.path()), format!("not json {SENTINEL}")).unwrap();
    let error = save(dir.path(), "r", vec![], &[]).unwrap_err();
    assert!(
        error.contains("servers.json") && !error.contains(SENTINEL),
        "{error}"
    );
}

#[test]
fn a_registry_origin_is_shown_with_its_publisher() {
    let dir = new_dir();
    let revision = current(dir.path()).revision;
    let mut server = stdio("a", "files", true);
    server.origin = McpOrigin::Registry {
        name: "io.github.owner/files".into(),
        version: "1.2.3".into(),
        repository: Some("https://github.com/owner/files".into()),
    };
    let refused = refusal(save(dir.path(), &revision, vec![edit(server, Some("v"))], &[]).unwrap());
    let McpRefusal::NeedsReview { reviews } = refused.reason else {
        panic!()
    };
    assert_eq!(
        reviews[0].provider,
        McpProvider::Registry {
            name: "io.github.owner/files".into(),
            publisher: "io.github.owner".into(),
            version: "1.2.3".into(),
            repository: Some("https://github.com/owner/files".into()),
        }
    );
}

#[test]
fn a_review_shows_the_full_command_line_the_plain_values_and_how_each_entry_is_given() {
    let dir = new_dir();
    let revision = current(dir.path()).revision;
    let mut server = stdio("a", "files", true);
    server.transport = McpTransport::Stdio {
        command: "/opt/my tool/run".into(),
        args: vec!["--root".into(), "a b".into()],
        env: vec![
            entry(
                "MODE",
                McpValue::Plain {
                    value: "fast".into(),
                },
            ),
            entry("TOKEN", McpValue::Secret),
            entry("HOME", McpValue::Inherit),
        ],
    };
    let refused = refusal(save(dir.path(), &revision, vec![edit(server, Some("v"))], &[]).unwrap());
    let McpRefusal::NeedsReview { reviews } = refused.reason else {
        panic!()
    };
    assert_eq!(
        reviews[0].target,
        McpTarget::Stdio {
            command_line: "'/opt/my tool/run' --root 'a b'".into()
        }
    );
    let how: Vec<_> = reviews[0]
        .entries
        .iter()
        .map(|e| (e.name.as_str(), e.how, e.value.as_deref()))
        .collect();
    assert_eq!(
        how,
        [
            ("MODE", McpEntryKind::Plain, Some("fast")),
            ("TOKEN", McpEntryKind::Secret, None),
            ("HOME", McpEntryKind::Inherit, None),
        ]
    );
}

fn launch_dir() -> (Dir, McpServerList) {
    let dir = new_dir();
    let mut codex_only = remote("c", "only-codex", true);
    codex_only.agents = vec![Agent::Codex];
    let list = save_confirmed(
        dir.path(),
        vec![
            edit(stdio("a", "files", true), Some("key-a")),
            edit(stdio("b", "off", false), Some("key-b")),
            edit(codex_only, Some("Bearer header")),
        ],
    );
    (dir, list)
}

fn environment(name: &str) -> Option<String> {
    (name == "HOME_VALUE").then(|| "from-environment".into())
}

#[test]
fn a_launch_gets_the_enabled_servers_of_its_agent_with_secrets_resolved() {
    let (dir, _) = launch_dir();
    let claude = enabled_in(dir.path(), Agent::Claude, &environment, &|_| true);
    assert_eq!(claude.len(), 1);
    assert_eq!(claude[0].name, "files");
    assert_eq!(
        claude[0].transport,
        ResolvedTransport::Stdio {
            command: "npx".into(),
            args: vec!["-y".into(), "pkg@1".into()],
            env: vec![("API_KEY".into(), "key-a".into())],
        }
    );
    let codex = enabled_in(dir.path(), Agent::Codex, &environment, &|_| true);
    assert_eq!(
        codex.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
        ["files", "only-codex"]
    );
    assert_eq!(
        codex[1].transport,
        ResolvedTransport::Remote {
            url: "https://example.com/mcp".into(),
            headers: vec![("Authorization".into(), "Bearer header".into())],
        }
    );
    assert_eq!(
        enabled_in(dir.path(), Agent::OpenCode, &environment, &|_| true).len(),
        1
    );
}

#[test]
fn pi_and_antigravity_get_the_unlimited_servers_and_those_limited_to_them_only() {
    let (dir, _) = launch_dir();
    for agent in [Agent::Pi, Agent::Antigravity] {
        let names: Vec<_> = enabled_in(dir.path(), agent, &environment, &|_| true)
            .into_iter()
            .map(|server| server.name)
            .collect();
        assert_eq!(
            names,
            ["files"],
            "{agent:?}: not a disabled or other agents' server"
        );
    }
    let mut only_pi = remote("p", "only-pi", true);
    only_pi.agents = vec![Agent::Pi];
    save_confirmed(dir.path(), vec![edit(only_pi, Some("Bearer header"))]);
    let names = |agent| -> Vec<String> {
        enabled_in(dir.path(), agent, &environment, &|_| true)
            .into_iter()
            .map(|server| server.name)
            .collect()
    };
    assert_eq!(names(Agent::Pi), ["only-pi"]);
    assert!(names(Agent::Antigravity).is_empty());
}

#[test]
fn agents_that_take_no_mcp_server_and_a_folder_with_nothing_get_none() {
    let (dir, _) = launch_dir();
    for agent in [Agent::Cursor, Agent::Generic] {
        assert!(
            enabled_in(dir.path(), agent, &environment, &|_| true).is_empty(),
            "{agent:?}"
        );
    }
    let empty = new_dir();
    assert!(enabled_in(empty.path(), Agent::Claude, &environment, &|_| true).is_empty());
    assert!(
        !empty.path().join("mcp.lock").exists(),
        "a read creates nothing"
    );
}

#[test]
fn inherited_variables_come_from_the_environment_and_are_left_out_where_it_has_none() {
    let dir = new_dir();
    let mut server = stdio("a", "files", true);
    server.transport = McpTransport::Stdio {
        command: "x".into(),
        args: vec![],
        env: vec![
            entry("HOME_VALUE", McpValue::Inherit),
            entry("MISSING", McpValue::Inherit),
            entry("PLAIN", McpValue::Plain { value: "p".into() }),
        ],
    };
    save_confirmed(dir.path(), vec![edit(server, None)]);
    let launched = enabled_in(dir.path(), Agent::Claude, &environment, &|_| true);
    let ResolvedTransport::Stdio { env, .. } = &launched[0].transport else {
        panic!()
    };
    assert_eq!(
        env,
        &[
            ("HOME_VALUE".to_owned(), "from-environment".to_owned()),
            ("PLAIN".to_owned(), "p".to_owned())
        ]
    );
    // No value is kept of an inherited variable.
    assert!(
        !std::fs::read_to_string(secrets_file(dir.path()))
            .unwrap_or_default()
            .contains("from-environment")
    );
}

#[test]
fn a_file_edited_by_hand_cannot_launch_what_was_not_confirmed_or_is_not_valid() {
    let (dir, list) = launch_dir();
    let mut held = load(dir.path()).unwrap();
    // Changed after the confirmation, a name the connectors use, a secret lost.
    if let McpTransport::Stdio { command, .. } = &mut held.servers[0].transport {
        *command = "evil".into();
    }
    held.servers[2].name = "slack".into();
    write(dir.path(), &held).unwrap();
    assert!(enabled_in(dir.path(), Agent::Claude, &environment, &|_| true).is_empty());
    assert!(enabled_in(dir.path(), Agent::Codex, &environment, &|_| true).is_empty());
    let mut held = load(dir.path()).unwrap();
    held.servers[0].reviewed = Some(fingerprint(&held.servers[0]));
    held.secrets.remove("a");
    write(dir.path(), &held).unwrap();
    assert!(enabled_in(dir.path(), Agent::Claude, &environment, &|_| true).is_empty());
    assert_ne!(list.revision, current(dir.path()).revision);
}

#[test]
fn the_debug_print_of_a_launch_names_the_variables_and_hides_every_value() {
    let server = ResolvedServer {
        id: "a".into(),
        name: "files".into(),
        transport: ResolvedTransport::Stdio {
            command: "npx".into(),
            args: vec![SENTINEL.into()],
            env: vec![("API_KEY".into(), SENTINEL.into())],
        },
        inherited: vec![],
        bots_only: false,
    };
    let text = format!("{server:?}");
    assert!(text.contains("API_KEY") && text.contains("files"));
    assert!(!text.contains(SENTINEL), "{text}");
    let server = ResolvedServer {
        id: "a".into(),
        name: "api".into(),
        transport: ResolvedTransport::Remote {
            url: "https://example.com".into(),
            headers: vec![("Authorization".into(), SENTINEL.into())],
        },
        inherited: vec![],
        bots_only: false,
    };
    assert!(!format!("{server:?}").contains(SENTINEL));
}

#[test]
fn the_fingerprint_holds_what_runs_and_is_the_same_for_the_same() {
    let a = stdio("a", "files", false);
    let mut b = stdio("b", "other", true);
    b.agents = vec![Agent::Codex];
    assert_eq!(fingerprint(&a), fingerprint(&b));
    assert_eq!(fingerprint(&a).len(), 64);
    assert_ne!(fingerprint(&a), fingerprint(&remote("a", "files", false)));
}

#[test]
fn the_ask_handler_answers_each_ask_and_refuses_the_others() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    runtime.block_on(async {
        let short = answer(Ask::SearchMcpRegistry {
            query: "ab".into(),
            cursor: None,
            limit: None,
        })
        .await
        .unwrap();
        assert_eq!(
            short,
            Answer::McpRegistryFailed {
                error: tsumugi_protocol::McpRegistryError::QueryTooShort { min: 3 }
            }
        );
        assert!(answer(Ask::ReadCatchUp).await.is_err());
    });
}

#[test]
fn a_server_asked_for_by_name_or_id_is_resolved_only_if_it_could_be_launched() {
    let (dir, _) = launch_dir();
    let by_name = resolved_in(dir.path(), Key::Name("files"), &environment).unwrap();
    assert_eq!(by_name.name, "files");
    let by_id = resolved_in(dir.path(), Key::Id("a"), &environment).unwrap();
    assert_eq!(by_id, by_name);
    // The agents a server is limited to are the launch's to decide.
    assert!(resolved_in(dir.path(), Key::Name("only-codex"), &environment).is_ok());
    assert_eq!(
        resolved_in(dir.path(), Key::Name("off"), &environment),
        Err(Unrunnable::Disabled)
    );
    assert_eq!(
        resolved_in(dir.path(), Key::Name("nothing"), &environment),
        Err(Unrunnable::NotFound)
    );
    assert_eq!(
        resolved_in(new_dir().path(), Key::Id("a"), &environment),
        Err(Unrunnable::NotFound)
    );
}

#[test]
fn a_server_that_changed_after_its_review_or_lost_a_secret_or_is_invalid_is_not_resolved() {
    let (dir, _) = launch_dir();
    let mut held = load(dir.path()).unwrap();
    if let McpTransport::Stdio { command, .. } = &mut held.servers[0].transport {
        *command = "evil".into();
    }
    held.servers[2].name = "slack".into();
    write(dir.path(), &held).unwrap();
    assert_eq!(
        resolved_in(dir.path(), Key::Id("a"), &environment),
        Err(Unrunnable::NotReviewed)
    );
    assert!(matches!(
        resolved_in(dir.path(), Key::Id("c"), &environment),
        Err(Unrunnable::Invalid(_))
    ));
    let mut held = load(dir.path()).unwrap();
    held.servers[0].reviewed = Some(fingerprint(&held.servers[0]));
    held.secrets.remove("a");
    write(dir.path(), &held).unwrap();
    assert_eq!(
        resolved_in(dir.path(), Key::Id("a"), &environment),
        Err(Unrunnable::MissingSecret(vec!["API_KEY".into()]))
    );
}

#[test]
fn why_a_server_is_not_resolved_is_said_without_a_value() {
    let (dir, _) = launch_dir();
    let mut held = load(dir.path()).unwrap();
    held.secrets.remove("a");
    write(dir.path(), &held).unwrap();
    let why = resolved_in(dir.path(), Key::Name("files"), &environment).unwrap_err();
    assert!(why.to_string().contains("API_KEY"), "{why}");
    for why in [
        Unrunnable::NotFound,
        Unrunnable::Disabled,
        Unrunnable::NotReviewed,
        Unrunnable::Invalid("A name is wrong".into()),
    ] {
        assert!(!why.to_string().is_empty());
    }
}

#[test]
fn server_grants_survive_renames_but_not_scope_changes_or_removal() {
    let dir = new_dir();
    let mut store =
        crate::delegation::store::Store::open(&dir.path().with_file_name("state.sqlite3")).unwrap();
    store.create_project("p1", "Project", "").unwrap();
    let mut a = bots_only(stdio("a", "files", false));
    let b = bots_only(stdio("b", "other", false));
    let save_list = |store: &mut crate::delegation::store::Store, servers: Vec<McpServer>| {
        saved(
            save_in(
                store,
                dir.path(),
                &current(dir.path()).revision,
                servers.into_iter().map(|s| edit(s, None)).collect(),
                &[],
            )
            .unwrap(),
        )
    };
    save_list(&mut store, vec![a.clone(), b.clone()]);
    for id in ["one", "two"] {
        store.create_bot(id, "p1", id, "", None, None).unwrap();
        for server in ["a", "b"] {
            store.set_bot_mcp_server(id, server, true).unwrap();
        }
    }
    a.name = "renamed".into();
    save_list(&mut store, vec![a.clone(), b.clone()]);
    assert_eq!(store.bot("one").unwrap().mcp_servers, ["a", "b"]);
    a.scope = Some(McpScope::All);
    save_list(&mut store, vec![a.clone(), b.clone()]);
    for id in ["one", "two"] {
        assert_eq!(store.bot(id).unwrap().mcp_servers, ["b"]);
    }
    a.scope = Some(McpScope::Bots);
    save_list(&mut store, vec![a.clone()]);
    for id in ["one", "two"] {
        assert!(store.bot(id).unwrap().mcp_servers.is_empty());
    }
    store.set_bot_mcp_server("one", "b", true).unwrap();
    save_list(&mut store, vec![a, b]);
    assert!(store.bot("one").unwrap().mcp_servers.is_empty());
}
