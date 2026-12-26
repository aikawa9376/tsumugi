use super::*;
use crate::approvals;
use crate::questions::Source;
use std::os::unix::fs::{PermissionsExt, symlink};
use tsumugi_protocol::ProjectSecretKind::{Secret as Hidden, Variable};

fn save(store: &Store, name: &str, value: Option<&str>, allowed: bool) -> Result<Answer, String> {
    store.apply(Ask::SaveProjectSecret {
        project: "p".into(),
        name: name.into(),
        kind: if name == "V" { Variable } else { Hidden },
        description: String::new(),
        allowed_commands: if allowed {
            vec![vec!["/bin/sh".into(), "script".into()]]
        } else {
            vec![]
        },
        value: value.map(Secret::new),
    })
}
#[test]
fn private_storage_keeps_values_out_of_replies_and_diagnostics() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store(dir.path().join("store"));
    let answer = save(&store, "TOKEN", Some("sensitive"), true).unwrap();
    assert!(
        !serde_json::to_string(&answer)
            .unwrap()
            .contains("sensitive")
    );
    assert!(!format!("{:?}", store.load("p")).contains("sensitive"));
    assert_eq!(
        std::fs::metadata(store.path("p"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    for value in ["", "abc", "sensitive\0"] {
        assert!(
            !save(&store, "TOKEN", Some(value), true)
                .unwrap_err()
                .contains("sensitive")
        );
    }
    for name in ["", "bad", "0FIRST", "A=B"] {
        assert!(save(&store, name, Some("sensitive"), true).is_err());
    }
    save(&store, "TOKEN", None, true).unwrap();
    assert_eq!(
        store.load("p").unwrap()["TOKEN"].value.expose(),
        "sensitive"
    );
    let answer = save(&store, "V", Some("visible"), false).unwrap();
    assert!(serde_json::to_string(&answer).unwrap().contains("visible"));
    store
        .apply(Ask::DeleteProjectSecret {
            project: "p".into(),
            name: "TOKEN".into(),
        })
        .unwrap();
    assert!(save(&store, "TOKEN", None, true).is_err());
}

fn setup(id: &str) -> (tempfile::TempDir, Run, RunWithSecrets) {
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path().to_owned();
    let store = Store(cwd.join("store"));
    save(&store, "TOKEN", Some("sensitive"), true).unwrap();
    save(&store, "V", Some("visible"), false).unwrap();
    std::fs::write(
        cwd.join("script"),
        r#"test "$TOKEN" = sensitive || exit 9
echo "$TOKEN $V" | tee result >&2
cat result"#,
    )
    .unwrap();
    (
        dir,
        Run {
            project_name: "Example".into(),
            agent: tsumugi_model::Agent::Codex,
            store,
            project: "p".into(),
            session: id.into(),
            name: "caller".into(),
            roots: vec![cwd.clone()],
            cwd,
            read_only: false,
        },
        RunWithSecrets {
            program: "/bin/sh".into(),
            args: vec!["script".into()],
            secrets: vec!["TOKEN".into()],
            cwd: None,
            timeout_seconds: None,
        },
    )
}

async fn pick(id: &str, option: u8) {
    loop {
        if let Some(q) = approvals::active(id) {
            assert!(q.questions[0].text.contains("Keys: "));
            let Source::ConnectorProxy(key, _) = q.source else {
                panic!()
            };
            approvals::answer(id, &key, option).unwrap();
            return;
        }
        tokio::task::yield_now().await;
    }
}

async fn asked(run: &Run, args: &RunWithSecrets, option: u8) -> Result<serde_json::Value, String> {
    tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(run.execute(args.clone(), || {}), pick(&run.session, option)).0
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn empty_selections_invalid_names_and_directory_escapes_fail() {
    let (_d, mut run, mut args) = setup("354scope");
    args.secrets.clear();
    assert!(run.execute(args.clone(), || {}).await.is_err());
    args.secrets = vec!["TOKEN".into(), "bad".into()];
    run.project = "other".into();
    let e = run.execute(args.clone(), || {}).await.unwrap_err();
    assert!(e.contains("TOKEN") && e.contains("bad"));
    run.project = "p".into();
    args.secrets.pop();
    symlink("/", run.cwd.join("escape")).unwrap();
    args.cwd = Some("escape".into());
    assert!(run.execute(args, || {}).await.is_err());
    assert!(!run.cwd.join("result").exists());
}

#[tokio::test]
async fn only_approved_commands_receive_selected_values() {
    let (_d, run, mut args) = setup("354approval");
    assert!(asked(&run, &args, 2).await.is_err());
    assert!(!run.cwd.join("result").exists());
    args.secrets.push("V".into());
    let output = asked(&run, &args, 1).await.unwrap();
    assert_eq!(output["exit_code"], 0);
    for stream in ["stdout", "stderr"] {
        assert_eq!(output[stream], "*** visible\n");
    }
}

#[tokio::test]
async fn reuse_needs_every_allowance_and_unchanged_files() {
    let (_d, mut run, mut args) = setup("354reuse");
    asked(&run, &args, 1).await.unwrap();
    let output = tokio::time::timeout(Duration::from_secs(5), run.execute(args.clone(), || {}))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(output["stdout"], "*** \n");
    args.secrets.push("V".into());
    assert!(asked(&run, &args, 2).await.is_err());
    args.secrets.pop();
    run.read_only = true;
    assert!(asked(&run, &args, 2).await.is_err());
    run.read_only = false;
    save(&run.store, "TOKEN", Some("changed"), true).unwrap();
    assert!(asked(&run, &args, 2).await.is_err());
    save(&run.store, "TOKEN", Some("sensitive"), true).unwrap();
    asked(&run, &args, 1).await.unwrap();
    std::fs::write(run.cwd.join("script"), "exit 1").unwrap();
    assert!(asked(&run, &args, 2).await.is_err());
}

#[tokio::test]
async fn disconnect_withdraws_a_question_or_stops_a_running_group() {
    let (_d, run, args) = setup("354drop");
    {
        let mut pending = Box::pin(run.execute(args.clone(), || {}));
        tokio::select! {_=&mut pending=>panic!(),_=async{while !approvals::holds(&run.session){tokio::task::yield_now().await}}=>{}}
    }
    assert!(!approvals::holds(&run.session));
    assert!(!run.cwd.join("result").exists());
    std::fs::write(
        run.cwd.join("script"),
        "touch started; (sleep 0.4; touch result) & wait",
    )
    .unwrap();
    tokio::select! {_ = run.execute(args,||{})=>panic!(),_=async{pick(&run.session,1).await;while !run.cwd.join("started").exists(){tokio::task::yield_now().await}}=>{}}
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert!(!run.cwd.join("result").exists());
}

#[tokio::test]
async fn both_streams_mask_encoded_values_before_truncation() {
    use base64::{Engine, engine::general_purpose::*};
    let (_d, run, args) = setup("354mask");
    let value = "a+/?>\"\\abc\nsecondline";
    save(&run.store, "TOKEN", Some(value), true).unwrap();
    let mut forms = vec![
        value.to_owned(),
        "secondline".into(),
        "a+/?>\"\\abc".into(),
        serde_json::to_string(value).unwrap(),
    ];
    for engine in [STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD] {
        for prefix in ["", "u", "user:"] {
            forms.push(engine.encode(format!("{prefix}{value}")));
        }
    }
    forms.extend([
        "a%2B%2F%3F%3E%22%5Cabc%0Asecondline".into(),
        "a%2b%2f%3f%3e%22%5cabc%0asecondline".into(),
    ]);
    let mut input = forms.join("|");
    input.push_str(&".".repeat(OUTPUT_LIMIT - input.len() - 2));
    input.push_str(&value.repeat(20000));
    std::fs::write(run.cwd.join("input"), input).unwrap();
    std::fs::write(run.cwd.join("script"), "cat input; cat input >&2").unwrap();
    let output = asked(&run, &args, 1).await.unwrap();
    for key in ["stdout", "stderr"] {
        let text = output[key].as_str().unwrap();
        assert!(output[format!("{key}_truncated")].as_bool().unwrap());
        for part in text.split('|') {
            assert!(part.contains("***"));
        }
        assert!(!text.contains("secondline"));
        assert!(!text.contains("a+"));
    }
}

#[tokio::test]
async fn timeout_returns_the_masked_output_so_far_and_stops_the_group() {
    let (_d, run, mut args) = setup("354timeout");
    args.timeout_seconds = Some(1);
    std::fs::write(run.cwd.join("script"), "echo \"$TOKEN\"; sleep 20").unwrap();
    let output = asked(&run, &args, 1).await.unwrap();
    assert_eq!(output["timed_out"], true);
    assert_eq!(output["stdout"], "***\n");
}

#[tokio::test]
async fn a_script_changed_during_approval_never_runs() {
    let (_d, run, args) = setup("354change");
    let change = async {
        while !approvals::holds(&run.session) {
            tokio::task::yield_now().await;
        }
        std::fs::write(run.cwd.join("script"), "touch result").unwrap();
        pick(&run.session, 1).await;
    };
    let (result, ()) = tokio::join!(run.execute(args, || {}), change);
    assert!(result.unwrap_err().contains("changed"));
    assert!(!run.cwd.join("result").exists());
}

#[test]
fn new_commands_are_private_to_sessions_and_running_acts() {
    use crate::delegation::protocol::Command;
    let (_d, _, args) = setup("354private");
    let run = Command::RunWithSecrets(args);
    assert!(run.acts());
    for command in [Command::ProjectSecrets, run] {
        let wire = serde_json::to_vec(&command).unwrap();
        let decoded: Command = serde_json::from_slice(&wire).unwrap();
        assert!(decoded.client_grant().is_none());
    }
}

#[tokio::test]
async fn masking_can_leave_room_for_more_output() {
    let (_d, run, args) = setup("354cut");
    let input = format!("{}{}tail", ".".repeat(OUTPUT_LIMIT - 8), "sensitive");
    std::fs::write(run.cwd.join("input"), input).unwrap();
    std::fs::write(run.cwd.join("script"), "cat input").unwrap();
    let output = asked(&run, &args, 1).await.unwrap();
    assert!(output["stdout"].as_str().unwrap().ends_with("***tail"));
    assert_eq!(output["stdout_truncated"], false);
}

#[test]
fn a_program_is_found_only_in_absolute_directories_and_when_it_can_run() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let (first, second) = (dir.path().join("first"), dir.path().join("second"));
    for (at, mode) in [(&first, 0o644), (&second, 0o755)] {
        std::fs::create_dir(at).unwrap();
        std::fs::write(at.join("tool"), "").unwrap();
        std::fs::set_permissions(at.join("tool"), std::fs::Permissions::from_mode(mode)).unwrap();
    }
    let path = std::env::join_paths([&first, &second]).unwrap();
    assert_eq!(super::run::search(&path, "tool"), Some(second.join("tool")));
    // The tests run in the crate's directory, which holds this file.
    for relative in ["src", "", "."] {
        assert_eq!(super::run::search(relative.as_ref(), "lib.rs"), None);
    }
}

#[tokio::test]
async fn names_that_choose_the_code_to_run_are_refused() {
    let (_d, run, mut args) = setup("354names");
    for name in ["LD_PRELOAD", "PATH", crate::delegation::launch::TOKEN_ENV] {
        assert!(save(&run.store, name, Some("/value"), false).is_err());
        args.secrets = vec![name.into()];
        let error = run.execute(args.clone(), || {}).await.unwrap_err();
        assert!(error.contains("Choose another name"), "{error}");
    }
    save(&run.store, "LD_SDK_KEY", Some("fine"), false).unwrap();
}

#[tokio::test]
async fn a_non_executable_program_reports_no_value() {
    let (_d, run, mut args) = setup("354spawn");
    args.program = "./script".into();
    args.args.clear();
    let error = asked(&run, &args, 1).await.unwrap_err();
    assert!(!error.contains("sensitive"));
}

#[tokio::test]
async fn a_variable_alone_is_printed_and_kind_changes_require_a_value() {
    let (_d, run, mut args) = setup("354variable");
    args.secrets = vec!["V".into()];
    std::fs::write(run.cwd.join("script"), "echo \"$V\"").unwrap();
    let output = asked(&run, &args, 1).await.unwrap();
    assert_eq!(output["stdout"], "visible\n");
    for (name, kind) in [("V", Hidden), ("TOKEN", Variable)] {
        let ask = Ask::SaveProjectSecret {
            project: "p".into(),
            name: name.into(),
            kind,
            description: String::new(),
            allowed_commands: vec![],
            value: None,
        };
        assert!(run.store.apply(ask).is_err());
    }
}

#[test]
fn invisible_and_direction_changing_characters_are_shown_as_escapes() {
    for code in (0x200b..=0x200f)
        .chain(0x202a..=0x202e)
        .chain(0x2060..=0x2069)
        .chain([0xfeff, 0x61c])
    {
        let ch = char::from_u32(code).unwrap();
        let line = run::display(&["echo".into(), format!("a{ch}b")]).unwrap();
        assert!(!line.contains(ch));
        assert!(line.contains(&ch.escape_default().to_string()));
    }
}

#[tokio::test]
async fn the_question_explains_whether_this_approval_is_remembered() {
    let (_d, mut run, mut args) = setup("354question");
    for (read_only, listed) in [(false, true), (true, true), (false, false)] {
        run.read_only = read_only;
        if !listed {
            args.args.push("extra".into());
        }
        let answer = async {
            while !approvals::holds(&run.session) {
                tokio::task::yield_now().await;
            }
            let active = approvals::active(&run.session).unwrap();
            let q = &active.questions[0];
            assert!(q.text.contains("Project 'Example'"));
            if listed && !read_only {
                assert_eq!(q.options[0].label, "Run and remember");
                assert!(q.text.contains("without asking"));
            } else {
                assert_eq!(q.options[0].label, "Run once");
            }
            pick(&run.session, 2).await;
        };
        let (result, ()) = tokio::join!(run.execute(args.clone(), || {}), answer);
        assert!(result.is_err());
    }
}

#[tokio::test]
async fn concurrent_approvals_for_different_commands_both_survive() {
    let (_d, run, args) = setup("354first");
    let (_other, mut second, mut other) = setup("354second");
    second.store = run.store.clone();
    second.cwd = run.cwd.clone();
    second.roots = run.roots.clone();
    other.args = vec!["-c".into(), "true".into()];
    run.store
        .apply(Ask::SaveProjectSecret {
            project: "p".into(),
            name: "TOKEN".into(),
            kind: Hidden,
            description: String::new(),
            value: None,
            allowed_commands: vec![
                vec!["/bin/sh".into(), "script".into()],
                vec!["/bin/sh".into(), "-c".into(), "true".into()],
            ],
        })
        .unwrap();
    let approve = async {
        while !approvals::holds(&run.session) || !approvals::holds(&second.session) {
            tokio::task::yield_now().await;
        }
        pick(&run.session, 1).await;
        pick(&second.session, 1).await;
    };
    let (a, b, ()) = tokio::join!(
        run.execute(args, || {}),
        second.execute(other, || {}),
        approve
    );
    a.unwrap();
    b.unwrap();
    assert_eq!(run.store.load("p").unwrap()["TOKEN"].approvals.len(), 2);
}

#[test]
fn the_agent_sets_the_approval_and_whole_request_limits() {
    use tsumugi_model::Agent::*;
    for agent in [Claude, Codex] {
        assert_eq!(
            run::limits(agent),
            (Duration::from_secs(600), Duration::from_secs(840))
        );
    }
    for agent in [Antigravity, Pi, OpenCode, Cursor, Generic] {
        assert_eq!(
            run::limits(agent),
            (Duration::from_secs(100), Duration::from_secs(160))
        );
    }
}

#[test]
fn custom_read_only_sandboxes_and_plan_mode_always_ask() {
    use tsumugi_model::{AgentPermissions, CustomPermissions};
    for (custom, read_only) in [
        (
            CustomPermissions::Codex {
                approval_policy: "never".into(),
                sandbox_mode: "read-only".into(),
            },
            true,
        ),
        (
            CustomPermissions::Codex {
                approval_policy: "never".into(),
                sandbox_mode: "workspace-write".into(),
            },
            false,
        ),
        (
            CustomPermissions::Claude {
                permission_mode: "plan".into(),
                disallowed_tools: vec![],
            },
            true,
        ),
        (
            CustomPermissions::Claude {
                permission_mode: "default".into(),
                disallowed_tools: vec![],
            },
            false,
        ),
    ] {
        assert_eq!(
            crate::permissions::read_only(&AgentPermissions::Custom(Box::new(custom))),
            read_only
        );
    }
}

async fn missing(session: &str) -> String {
    tokio::time::timeout(Duration::from_secs(4), async {
        loop {
            if let Some(q) = approvals::active(session) {
                assert_eq!(q.questions[0].options.len(), 1);
                assert_eq!(q.questions[0].options[0].label, "Deny");
                let Source::ConnectorProxy(id, names) = q.source else {
                    panic!()
                };
                assert_eq!(names, ["A", "B"]);
                return id;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap()
}

fn values(a: &str) -> BTreeMap<String, Secret> {
    BTreeMap::from([
        ("A".into(), Secret::new(a)),
        ("B".into(), Secret::new("private")),
    ])
}

#[tokio::test]
async fn supplying_missing_secrets_approves_one_masked_read_only_run() {
    let (_d, mut run, mut args) = setup("356save");
    run.read_only = true;
    args.secrets.extend(["A".into(), "B".into()]);
    std::fs::write(
        run.cwd.join("script"),
        r#"echo "$TOKEN $A $B" | tee -a result"#,
    )
    .unwrap();
    let answer = async {
        let id = missing(&run.session).await;
        let mut wrong = values("hidden");
        wrong.remove("A");
        for invalid in [
            wrong.clone(),
            {
                wrong.insert("C".into(), Secret::new("hidden"));
                wrong
            },
            values("abc"),
            values("hidden\0"),
            values(&"x".repeat(MAX_VALUE + 1)),
        ] {
            let err = approvals::save(&run.session, &id, invalid, || panic!()).unwrap_err();
            assert!(!err.contains("hidden"));
            assert!(approvals::holds(&run.session));
        }
        approvals::save(&run.session, &id, values("hidden"), || Ok(())).unwrap();
    };
    let out = tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(run.execute(args, || {}), answer).0
    })
    .await
    .unwrap()
    .unwrap();
    assert_eq!(out["stdout"], "*** *** ***\n");
    assert_eq!(
        std::fs::read_to_string(run.cwd.join("result"))
            .unwrap()
            .lines()
            .count(),
        1
    );
    let entries = run.store.load("p").unwrap();
    assert!(!format!("{entries:?}").contains("hidden"));
    for n in ["A", "B"] {
        let e = &entries[n];
        assert_eq!(e.kind, Hidden);
        assert!(
            e.description.is_empty() && e.allowed_commands.is_empty() && e.approvals.is_empty()
        );
    }
    assert!(entries["TOKEN"].approvals.is_empty());
}

#[tokio::test]
async fn missing_secrets_can_be_denied_withdrawn_or_expire() {
    let (_d, run, mut args) = setup("356deny");
    args.secrets.extend(["A".into(), "B".into()]);
    assert_eq!(asked(&run, &args, 1).await.unwrap_err(), "Run denied");
    let id =
        tokio::select! {_=run.execute(args.clone(),||{})=>panic!(),id=missing(&run.session)=>id};
    assert!(approvals::save(&run.session, &id, values("hidden"), || panic!()).is_err());
    assert_eq!(
        run.run(
            args,
            || {},
            Duration::ZERO,
            tokio::time::Instant::now() + Duration::from_secs(30)
        )
        .await
        .unwrap_err(),
        "No approval in time"
    );
    assert_eq!(run.store.list("p").unwrap().len(), 2);
    assert!(!run.cwd.join("result").exists());
    assert!(
        run.store
            .selected("p", &(0..9).map(|i| format!("X{i}")).collect::<Vec<_>>())
            .is_err()
    );
}

#[tokio::test]
async fn concurrent_additions_survive_and_a_late_save_requires_retry() {
    for conflict in [true, false] {
        let (_d, run, mut args) = setup("356late");
        args.secrets.extend(["A".into(), "B".into()]);
        let answer = async {
            let id = missing(&run.session).await;
            if conflict {
                save(&run.store, "B", Some("existing"), false).unwrap();
            }
            let result = approvals::save(&run.session, &id, values("hidden"), || Ok(()));
            assert_eq!(result.is_err(), conflict);
        };
        let error = tokio::join!(
            run.run(
                args,
                || {},
                Duration::from_secs(2),
                tokio::time::Instant::now() + Duration::from_secs(5)
            ),
            answer
        )
        .0
        .unwrap_err();
        assert!(!error.contains("hidden"));
        let entries = run.store.load("p").unwrap();
        if conflict {
            assert!(!entries.contains_key("A"));
            assert_eq!(entries["B"].value.expose(), "existing");
        } else {
            assert!(error.contains("run_with_secrets"));
            assert!(entries.contains_key("A"));
        }
        assert!(!run.cwd.join("result").exists());
    }
}

#[tokio::test]
async fn a_save_claimed_at_expiry_requires_retry() {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let (guard, _) = approvals::hold(
        "356race",
        tsumugi_protocol::ChoiceQuestion {
            header: String::new(),
            text: String::new(),
            options: vec![],
            multiple: false,
            allows_own: false,
        },
        || {},
    );
    let wait = run::saved(guard, rx, tokio::time::Instant::now());
    let finish = async {
        while approvals::holds("356race") {
            tokio::task::yield_now().await;
        }
        tx.send(Ok(Entries::new())).unwrap();
    };
    assert!(
        tokio::join!(wait, finish)
            .0
            .unwrap_err()
            .contains("run_with_secrets")
    );
}

#[tokio::test]
async fn an_ended_session_withdraws_a_request_even_with_the_socket_open() {
    let (_d, run, mut args) = setup("356ended");
    args.secrets.extend(["A".into(), "B".into()]);
    let end = async {
        let id = missing(&run.session).await;
        approvals::withdraw_ended(vec![(run.session.clone(), id.clone())], &[]);
        assert!(approvals::save(&run.session, &id, values("hidden"), || panic!()).is_err());
    };
    let result = tokio::join!(
        run.run(
            args,
            || {},
            Duration::from_secs(2),
            tokio::time::Instant::now() + Duration::from_secs(30)
        ),
        end
    )
    .0;
    assert_eq!(result.unwrap_err(), "Approval withdrawn");
    assert_eq!(run.store.list("p").unwrap().len(), 2);
}
