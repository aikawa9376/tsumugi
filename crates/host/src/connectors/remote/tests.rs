use super::*;
use crate::mcp_servers::{Key, fixture::*, probe};
use tsumugi_model::mcp::McpTransport;
use tsumugi_protocol::Secret;

#[test]
fn reviewed_registration_pkce_refresh_and_logout_keep_secrets_on_the_host() {
    let dir = new_dir();
    let dir = dir.path();
    let (url, seen) = super::super::tests::stub(vec![
        r#"{"client_id":"dynamic","client_secret":"SECRET-client"}"#,
        r#"{"access_token":"SECRET-short","refresh_token":"SECRET-refresh","expires_in":1}"#,
        r#"{"access_token":"SECRET-new","expires_in":3600}"#,
    ]);
    use crate::connectors::proxy::fake;
    let json_reply = |body| fake::http("200 OK", "Content-Type: application/json\r\n", body);
    let (resource, received) = fake::server(vec![
        json_reply(
            r#"{"jsonrpc":"2.0","id":"__ID__","result":{"protocolVersion":"2025-06-18","serverInfo":{"name":"SECRET-new","version":"SECRET-refresh"}}}"#,
        ),
        fake::http("202 Accepted", "", ""),
        json_reply(r#"{"jsonrpc":"2.0","id":"__ID__","result":{"tools":[]}}"#),
    ]);
    let mut server = remote("a", "files", true);
    server.transport = McpTransport::Remote {
        url: resource.clone(),
        headers: vec![entry(
            "X-Test",
            tsumugi_model::mcp::McpValue::Plain { value: "ok".into() },
        )],
    };
    save_confirmed(dir, vec![edit(server.clone(), None)]);
    let ask = |action| answer(dir, "a", action);
    let config = Config {
        authorize: url.clone(),
        token: url.clone(),
        registration: url.clone(),
        scopes: "files".into(),
        ..Default::default()
    };
    let Answer::McpOAuth(status) = ask(Action::Review { config }).unwrap() else {
        panic!()
    };
    let review = status.review;
    let mut changed = review.clone();
    changed.config.token.push_str("/another");
    assert!(
        ask(Action::Start {
            review: changed,
            client_secret: None
        })
        .is_err()
    );
    let login = ask(Action::Start {
        review,
        client_secret: None,
    })
    .unwrap();
    let Answer::McpOAuthLogin {
        ref authorize_url, ..
    } = login
    else {
        panic!()
    };
    assert!(authorize_url.contains("code_challenge_method=S256"));
    assert!(authorize_url.contains("scope=files"));
    let state = super::super::tests::state_of(authorize_url);
    let finish = |query: &str| {
        ask(Action::Finish {
            redirected: Secret::new(format!("{REDIRECT_URI}?{query}")),
        })
    };
    assert!(finish("state=wrong&code=c").is_err());
    assert!(
        !finish(&format!("state={state}&error=SECRET-denied"))
            .unwrap_err()
            .contains("SECRET")
    );
    let private = file(dir, "oauth", &key("a"));
    let verifier = load(dir, "oauth", &key("a")).pending.unwrap().verifier;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&private).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    let signed = finish(&format!("state={state}&code=c")).unwrap();
    let supply = headers(dir, "a", &resource, vec![("X-Test".into(), "ok".into())]);
    std::thread::scope(|scope| {
        for _ in 0..2 {
            scope.spawn(|| {
                let pairs = supply().unwrap();
                assert_eq!(pairs[0].1, "ok");
                assert_eq!(pairs[1].1, "Bearer SECRET-new");
            });
        }
    });
    let requests = seen.lock().unwrap();
    assert_eq!(requests.len(), 3);
    assert!(requests[1].contains(&verifier));
    assert!(requests[2].contains("refresh_token=SECRET-refresh"));
    let probe = probe::probe_in(
        dir,
        Key::Id("a"),
        &|_| None,
        &probe::begin,
        Default::default(),
    );
    assert!(matches!(
        probe,
        tsumugi_protocol::McpProbeStatus::Reachable { tools: 0, .. }
    ));
    let received = received.lock().unwrap();
    assert_eq!(received.len(), 3);
    for request in received.iter() {
        assert!(request.head.contains("Authorization: Bearer SECRET-new"));
        assert!(request.head.contains("X-Test: ok"));
    }
    let visible = format!(
        "{login:?}{signed:?}{probe:?}{:?}{}{}{}",
        current(dir),
        serde_json::to_string(&signed).unwrap(),
        serde_json::to_string(&probe).unwrap(),
        std::fs::read_to_string(dir.join("servers.json")).unwrap()
    );
    assert!(!visible.contains("SECRET") && !visible.contains(&verifier));
    ask(Action::SignOut).unwrap();
    assert!(supply().is_err());
    assert!(
        !std::fs::read_to_string(&private)
            .unwrap()
            .contains("SECRET-refresh")
    );
    if let McpTransport::Remote { url, .. } = &mut server.transport {
        url.push_str("/changed");
    }
    save_confirmed(dir, vec![edit(server, None)]);
    assert!(!private.exists());
}

#[test]
fn metadata_for_another_resource_is_refused() {
    let (url, _) = super::super::tests::stub(vec![r#"{}"#, r#"{}"#]);
    let mut config = Config::default();
    assert!(discover(&url, &mut config).is_err());
}

#[test]
fn metadata_for_a_resource_selects_its_authorization_server() {
    let (url, _) = super::super::tests::stub(vec![
        r#"{"resource":"$ENDPOINT","authorization_servers":["$ENDPOINT"]}"#,
        r#"{"issuer":"$ENDPOINT","authorization_endpoint":"$ENDPOINT/auth","token_endpoint":"$ENDPOINT/token","registration_endpoint":"$ENDPOINT/register","code_challenge_methods_supported":["S256"]}"#,
    ]);
    let mut c = Config::default();
    discover(&url, &mut c).unwrap();
    assert_eq!(c.authorize, format!("{url}/auth"));
    assert_eq!(c.token, format!("{url}/token"));
    assert_eq!(c.registration, format!("{url}/register"));
}

#[test]
fn a_manual_secret_never_follows_an_endpoint_change() {
    let dir = new_dir();
    let dir = dir.path();
    let mut server = remote("a", "api", true);
    if let McpTransport::Remote { headers, .. } = &mut server.transport {
        headers.clear();
    }
    save_confirmed(dir, vec![edit(server, None)]);
    let mut config = Config {
        authorize: "https://example.com/auth".into(),
        token: "https://example.com/token".into(),
        client_id: "manual".into(),
        ..Default::default()
    };
    for first in [true, false] {
        let Answer::McpOAuth(s) = answer(
            dir,
            "a",
            Action::Review {
                config: config.clone(),
            },
        )
        .unwrap() else {
            panic!()
        };
        assert!(!s.secret_set);
        let login = answer(
            dir,
            "a",
            Action::Start {
                review: s.review,
                client_secret: first.then(|| Secret::new("SECRET-manual")),
            },
        )
        .unwrap();
        let status = answer(dir, "a", Action::Status).unwrap();
        assert!(
            !format!(
                "{login:?}{status:?}{}",
                serde_json::to_string(&status).unwrap()
            )
            .contains("SECRET")
        );
        assert_eq!(load(dir, "oauth", &key("a")).client_secret.is_some(), first);
        config.token.push_str("/changed");
    }
}

#[test]
fn a_static_authorization_header_replaces_the_sign_in() {
    let dir = new_dir();
    let dir = dir.path();
    let server = remote("a", "files", true);
    let mut before = server.clone();
    if let McpTransport::Remote { headers, .. } = &mut before.transport {
        headers.clear();
    }
    save_confirmed(dir, vec![edit(before, None)]);
    let config = Config {
        authorize: "https://example.com/auth".into(),
        token: "https://example.com/token".into(),
        client_id: "manual".into(),
        ..Default::default()
    };
    let Answer::McpOAuth(status) = answer(dir, "a", Action::Review { config }).unwrap() else {
        panic!()
    };
    answer(
        dir,
        "a",
        Action::Start {
            review: status.review,
            client_secret: None,
        },
    )
    .unwrap();
    save_confirmed(dir, vec![edit(server, Some("static"))]);
    let pairs = vec![("Authorization".into(), "static".into())];
    assert_eq!(
        headers(dir, "a", "https://example.com/mcp", pairs.clone())().unwrap(),
        pairs
    );
}
