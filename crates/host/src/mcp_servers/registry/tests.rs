use std::cell::{Cell, RefCell};

use tsumugi_model::mcp::{McpEntry, McpOrigin, McpServer, McpTransport, McpValue};
use tsumugi_protocol::{
    Answer, McpCandidate, McpOption, McpOptionSource, McpRegistryError, McpRegistryPage,
};

use super::*;

const FIXTURE: &str = include_str!("../registry_fixture.json");

fn ok(body: &str) -> Result<Reply, FetchError> {
    Ok(Reply {
        status: 200,
        body: body.as_bytes().to_vec(),
    })
}

fn page_of_fixture() -> McpRegistryPage {
    search(&|_| ok(FIXTURE), "files", None, None).unwrap()
}

fn find<'a>(page: &'a McpRegistryPage, name: &str) -> &'a McpCandidate {
    page.candidates
        .iter()
        .find(|candidate| candidate.name == name)
        .unwrap_or_else(|| panic!("{name} is not in the fixture"))
}

fn stdio(option: &McpOption) -> (&str, &[String], &[McpEntry]) {
    match &option.draft.as_ref().expect("a draft").transport {
        McpTransport::Stdio { command, args, env } => (command, args, env),
        other => panic!("{other:?}"),
    }
}

fn words(args: &[String]) -> Vec<&str> {
    args.iter().map(String::as_str).collect()
}

#[test]
fn a_query_shorter_than_three_characters_asks_nothing() {
    let asked = Cell::new(0);
    let fetch = |_: &str| {
        asked.set(asked.get() + 1);
        ok(FIXTURE)
    };
    for short in ["", "a", "ab", "  ab  ", "   ", "日本", " 日本 "] {
        assert_eq!(
            search(&fetch, short, None, None).unwrap_err(),
            McpRegistryError::QueryTooShort { min: 3 },
            "{short:?}"
        );
    }
    assert_eq!(asked.get(), 0);
    // Characters are counted, not bytes: two kanji are six bytes.
    assert!(search(&fetch, "日本語", None, None).is_ok());
    assert!(search(&fetch, " abc ", None, None).is_ok());
    assert_eq!(asked.get(), 2);
}

#[test]
fn a_short_query_is_answered_as_a_typed_failure() {
    let answer = answer(&|_| panic!("no request"), "ab", None, None);
    assert_eq!(
        answer,
        Answer::McpRegistryFailed {
            error: McpRegistryError::QueryTooShort { min: 3 }
        }
    );
}

#[test]
fn the_request_asks_the_latest_versions_with_the_query_the_limit_and_the_cursor() {
    let seen = RefCell::new(Vec::new());
    let fetch = |url: &str| {
        seen.borrow_mut().push(url.to_owned());
        ok(FIXTURE)
    };
    search(&fetch, " a&b=c/d é ", Some("io.github.x/y:1.0@2"), Some(7)).unwrap();
    search(&fetch, "abc", Some(""), Some(0)).unwrap();
    search(&fetch, "abc", None, Some(1000)).unwrap();
    search(&fetch, "abc", None, None).unwrap();
    let seen = seen.into_inner();
    assert_eq!(
        seen[0],
        "https://registry.modelcontextprotocol.io/v0.1/servers?version=latest&limit=7\
         &search=a%26b%3Dc%2Fd%20%C3%A9&cursor=io.github.x%2Fy%3A1.0%402"
    );
    assert!(
        seen[1].contains("limit=1&") && !seen[1].contains("cursor"),
        "{}",
        seen[1]
    );
    assert!(seen[2].contains("limit=50&"), "{}", seen[2]);
    assert!(seen[3].contains("limit=20&"), "{}", seen[3]);
}

#[test]
fn a_page_of_the_registry_is_read_with_its_next_cursor() {
    let page = page_of_fixture();
    assert_eq!(page.candidates.len(), 7);
    assert_eq!(
        page.next_cursor.as_deref(),
        Some("io.github.Evozim/chroot-filesystem-jail-mcp:2.0.0")
    );
    let candidate = find(&page, "com.githubcard/mcp");
    assert_eq!(candidate.title.as_deref(), Some("GitHubCard"));
    assert_eq!(candidate.version, "0.3.0");
    assert_eq!(
        candidate.repository.as_deref(),
        Some("https://github.com/ghcardhq/githubcard-mcp")
    );
    assert_eq!(candidate.website.as_deref(), Some("https://githubcard.com"));
    let last = r#"{"servers":[],"metadata":{"count":0}}"#;
    let empty = search(&|_| ok(last), "abc", None, None).unwrap();
    assert!(empty.candidates.is_empty());
    assert_eq!(empty.next_cursor, None);
    let blank = r#"{"servers":[],"metadata":{"nextCursor":""}}"#;
    assert_eq!(
        search(&|_| ok(blank), "abc", None, None)
            .unwrap()
            .next_cursor,
        None
    );
}

#[test]
fn an_npm_package_runs_with_npx_and_every_required_or_secret_variable_is_drafted() {
    let page = page_of_fixture();
    let option = &find(&page, "io.github.Digital-Defiance/mcp-filesystem").options[0];
    assert_eq!(
        option.source,
        McpOptionSource::Package {
            registry_type: "npm".into()
        }
    );
    let (command, args, env) = stdio(option);
    assert_eq!(command, "npx");
    assert_eq!(
        words(args),
        ["-y", "@ai-capabilities-suite/mcp-filesystem@0.1.9"]
    );
    assert_eq!(
        env,
        [McpEntry {
            name: "WORKSPACE_ROOT".into(),
            value: McpValue::Plain {
                value: String::new()
            }
        }]
    );
    let draft = option.draft.as_ref().unwrap();
    assert_eq!(draft.name, "mcp-filesystem");
    assert_eq!(
        draft.origin,
        McpOrigin::Registry {
            name: "io.github.Digital-Defiance/mcp-filesystem".into(),
            version: "0.1.9".into(),
            repository: Some("https://github.com/Digital-Defiance/ai-capabilities-suite".into()),
        }
    );
}

#[test]
fn the_yes_flag_is_not_added_twice_and_optional_variables_are_listed_but_not_drafted() {
    let page = page_of_fixture();
    let option = &find(&page, "com.pulsemcp/remote-filesystem").options[0];
    let (_, args, env) = stdio(option);
    assert_eq!(words(args), ["-y", "remote-filesystem-mcp-server@0.1.5"]);
    let drafted: Vec<_> = env.iter().map(|e| (e.name.as_str(), &e.value)).collect();
    assert_eq!(
        drafted,
        [
            (
                "GCS_BUCKET",
                &McpValue::Plain {
                    value: String::new()
                }
            ),
            ("GCS_PRIVATE_KEY", &McpValue::Secret),
            (
                "GCS_MAKE_PUBLIC",
                &McpValue::Plain {
                    value: "false".into()
                }
            ),
        ]
    );
    assert_eq!(option.fields.len(), 8);
    let key = option
        .fields
        .iter()
        .find(|f| f.name == "GCS_PRIVATE_KEY")
        .unwrap();
    assert!(key.secret && !key.required);
    let bucket = option
        .fields
        .iter()
        .find(|f| f.name == "GCS_BUCKET")
        .unwrap();
    assert!(bucket.required && !bucket.secret);
}

#[test]
fn pypi_runs_with_uvx_and_oci_with_docker_and_the_image_is_not_given_a_second_tag() {
    let page = page_of_fixture();
    let armory = find(&page, "com.mcparmory/github");
    let (command, args, env) = stdio(&armory.options[0]);
    assert_eq!(
        (command, words(args)),
        ("uvx", vec!["mcparmory-github==1.0.6"])
    );
    assert!(env.is_empty());
    let (command, args, _) = stdio(&armory.options[1]);
    assert_eq!(
        (command, words(args)),
        (
            "docker",
            vec!["run", "-i", "--rm", "ghcr.io/mcparmory/github:1.0.6"]
        )
    );
}

#[test]
fn arguments_go_where_the_registry_puts_them_and_a_secret_variable_is_passed_through_docker() {
    let page = page_of_fixture();
    let (_, args, env) = stdio(&find(&page, "com.githubcard/mcp").options[1]);
    assert_eq!(words(args), ["-y", "@ghcardhq/ghcard@0.3.0", "mcp"]);
    assert_eq!(
        env,
        [McpEntry {
            name: "GHCARD_API_KEY".into(),
            value: McpValue::Secret
        }]
    );
    let postgres = find(&page, "io.github.Eszetael/postgres-mcp-hardened");
    let (_, args, _) = stdio(&postgres.options[0]);
    assert_eq!(
        words(args),
        ["-y", "--stdio", "postgres-mcp-hardened@0.1.15"]
    );
}

#[test]
fn what_cannot_be_run_is_shown_with_the_reason_and_no_draft() {
    let page = page_of_fixture();
    let postgres = find(&page, "io.github.Eszetael/postgres-mcp-hardened");
    let oci = &postgres.options[1];
    assert!(oci.draft.is_none());
    assert!(
        oci.unsupported
            .as_deref()
            .unwrap()
            .contains("standard input")
    );
    assert_eq!(oci.fields.len(), 2);
    let sse = &find(&page, "io.github.Evozim/chroot-filesystem-jail-mcp").options[0];
    assert!(sse.draft.is_none());
    assert!(sse.unsupported.as_deref().unwrap().contains("sse"));
    assert!(sse.fields[0].secret);
}

#[test]
fn a_remote_server_is_drafted_with_its_headers_and_a_template_value_is_left_to_the_user() {
    let page = page_of_fixture();
    let option = &find(&page, "ai.smithery/Hint-Services-obsidian-github-mcp").options[0];
    assert_eq!(
        option.source,
        McpOptionSource::Remote {
            transport: "streamable-http".into()
        }
    );
    let draft = option.draft.as_ref().unwrap();
    assert_eq!(draft.name, "hint-services-obsidian-github-mc");
    assert_eq!(
        draft.transport,
        McpTransport::Remote {
            url: "https://server.smithery.ai/@Hint-Services/obsidian-github-mcp/mcp".into(),
            headers: vec![McpEntry {
                name: "Authorization".into(),
                value: McpValue::Secret
            }],
        }
    );
    assert_eq!(option.fields[0].default, None);
}

#[test]
fn every_draft_is_a_definition_that_can_be_saved() {
    let page = page_of_fixture();
    let mut drafted = 0;
    for candidate in &page.candidates {
        for option in &candidate.options {
            let Some(draft) = &option.draft else { continue };
            drafted += 1;
            let server = McpServer {
                id: "a".into(),
                name: draft.name.clone(),
                enabled: false,
                agents: vec![],
                scope: None,
                transport: draft.transport.clone(),
                origin: draft.origin.clone(),
                reviewed: None,
            };
            assert_eq!(
                mcp::problems(&server),
                Vec::<String>::new(),
                "{}",
                candidate.name
            );
        }
    }
    assert!(drafted >= 7);
}

#[test]
fn a_remote_that_is_not_https_or_has_variables_is_not_drafted() {
    let body = r#"{"servers":[{"server":{"name":"a/b","version":"1","remotes":[
        {"type":"streamable-http","url":"http://example.com/mcp"},
        {"type":"streamable-http","url":"https://{tenant}.example.com/mcp"}]}}]}"#;
    let page = search(&|_| ok(body), "abc", None, None).unwrap();
    for option in &page.candidates[0].options {
        assert!(
            option.draft.is_none() && option.unsupported.is_some(),
            "{option:?}"
        );
    }
}

#[test]
fn a_package_of_another_kind_or_with_arguments_to_fill_in_is_not_drafted() {
    let body = r#"{"servers":[{"server":{"name":"a/b","version":"1","packages":[
        {"registryType":"nuget","identifier":"A.B","version":"1","transport":{"type":"stdio"}},
        {"registryType":"npm","identifier":"x","version":"1","transport":{"type":"stdio"},
         "packageArguments":[{"type":"positional","value":"--root={root}"}]},
        {"registryType":"npm","identifier":"y","version":"1","transport":{"type":"stdio"},
         "packageArguments":[{"type":"positional","isRequired":true}]},
        {"registryType":"npm","identifier":"z","version":"1","transport":{"type":"stdio"},
         "packageArguments":[{"type":"named","name":"--port","value":"80"},
                             {"type":"named","name":"--fast","isRequired":true},
                             {"type":"named","name":"--maybe"}]}]}}]}"#;
    let page = search(&|_| ok(body), "abc", None, None).unwrap();
    let options = &page.candidates[0].options;
    assert!(options[0].unsupported.as_deref().unwrap().contains("nuget"));
    assert!(
        options[1]
            .unsupported
            .as_deref()
            .unwrap()
            .contains("fill in")
    );
    assert!(options[2].draft.is_none());
    let (_, args, _) = stdio(&options[3]);
    assert_eq!(words(args), ["-y", "z@1", "--port", "80", "--fast"]);
}

#[test]
fn a_suggested_name_is_valid_whatever_the_registry_calls_the_server() {
    for (registry, want) in [
        ("io.github.owner/Some.Server", "some-server"),
        ("ai.x/__a__", "__a__"),
        ("only", "only"),
        ("a/---", "server"),
        ("a/tsumugi", "server"),
        ("a/slack", "server"),
        (&format!("a/{}", "x".repeat(60)), &"x".repeat(32)),
    ] {
        assert_eq!(suggest(registry), want, "{registry}");
    }
}

#[test]
fn errors_become_typed_answers_and_never_a_panic() {
    let fail = |error| move |_: &str| Err::<Reply, _>(error);
    for (error, want) in [
        (FetchError::Timeout, McpRegistryError::Timeout),
        (FetchError::Offline, McpRegistryError::Offline),
        (FetchError::TooLarge, McpRegistryError::TooLarge),
    ] {
        assert_eq!(search(&fail(error), "abc", None, None).unwrap_err(), want);
    }
    let status = |code| {
        move |_: &str| {
            Ok(Reply {
                status: code,
                body: b"{}".to_vec(),
            })
        }
    };
    for code in [404, 429, 500, 503] {
        assert_eq!(
            search(&status(code), "abc", None, None).unwrap_err(),
            McpRegistryError::Status { code }
        );
    }
    for body in [
        "",
        "not json",
        "[]",
        "{}",
        r#"{"servers":"x"}"#,
        r#"{"servers":[{"server":{}}]}"#,
    ] {
        assert_eq!(
            search(&|_| ok(body), "abc", None, None).unwrap_err(),
            McpRegistryError::BadResponse,
            "{body:?}"
        );
    }
    let big = Reply {
        status: 200,
        body: vec![b' '; MAX_BYTES + 1],
    };
    let big = RefCell::new(Some(big));
    assert_eq!(
        search(&|_| Ok(big.borrow_mut().take().unwrap()), "abc", None, None).unwrap_err(),
        McpRegistryError::TooLarge
    );
}

#[test]
fn what_curl_writes_after_the_body_is_its_status() {
    let reply = reply_of(b"{\"a\":1}\n200".to_vec()).unwrap();
    assert_eq!((reply.status, reply.body), (200, b"{\"a\":1}".to_vec()));
    let reply = reply_of(b"line one\nline two\n503".to_vec()).unwrap();
    assert_eq!((reply.status, reply.body.len()), (503, 17));
    assert!(reply_of(b"no status".to_vec()).is_none());
    assert!(reply_of(b"body\nxyz".to_vec()).is_none());
}

#[test]
fn the_answer_is_a_page_of_candidates() {
    let Answer::McpRegistry(page) = answer(&|_| ok(FIXTURE), "files", None, None) else {
        panic!("a page");
    };
    assert_eq!(page.candidates.len(), 7);
}
