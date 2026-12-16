use super::*;

const SECRET: &str = "SENTINEL-s3cr3t-VALUE";

fn write(dir: &Path, name: &str, text: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, text.replace("SECRET", SECRET)).unwrap();
    path
}

fn remote(url: &str) -> McpTarget {
    McpTarget::Remote { url: url.into() }
}

fn stdio(line: &str) -> McpTarget {
    McpTarget::Stdio {
        command_line: line.into(),
    }
}

fn find<'a>(found: &'a Found, name: &str) -> Vec<&'a DiscoveredMcpServer> {
    found.servers.iter().filter(|s| s.name == name).collect()
}

fn one<'a>(found: &'a Found, name: &str) -> &'a DiscoveredMcpServer {
    let all = find(found, name);
    assert_eq!(all.len(), 1, "{name}: {:?}", found.servers);
    all[0]
}

/// The whole answer as a client receives it.
fn wire(found: &Found) -> String {
    tsumugi_protocol::encode(&Answer::McpDiscovered {
        found: found.servers.clone(),
        problems: found.problems.clone(),
        truncated: found.truncated,
    })
}

#[test]
fn the_user_file_of_claude_code_gives_its_servers_and_each_projects() {
    let home = tempfile::tempdir().unwrap();
    let file = write(
        home.path(),
        ".claude.json",
        r#"{
        "numStartups": 4, "history": ["SECRET"],
        "mcpServers": {
            "files": {"type": "stdio", "command": "npx",
                "args": ["-y", "pkg", "--api-key", "SECRET", "--token=SECRET", "--dir", "/tmp"],
                "env": {"API_KEY": "SECRET", "REGION": "eu"}},
            "api": {"type": "http", "url": "https://user:SECRET@example.com/mcp?key=SECRET#frag",
                "headers": {"Authorization": "Bearer SECRET"}},
            "tsumugi": {"command": "/bin/tsumugi", "args": ["mcp"]}
        },
        "projects": {
            "/work/repo": {"mcpServers": {"local": {"command": "node", "args": ["x.js"]}},
                "disabledMcpServers": ["local"]},
            "/work/none": {}
        }
    }"#,
    );
    let found = discover(&Search {
        claude: vec![file.clone()],
        kept: ["api".to_owned()].into(),
        ..Search::default()
    });
    assert_eq!(found.problems, []);
    assert_eq!(found.servers.len(), 3, "{:?}", found.servers);
    let files = one(&found, "files");
    assert_eq!(
        files.target,
        stdio("npx -y pkg --api-key '<hidden>' '--token=<hidden>' --dir /tmp")
    );
    assert_eq!(files.entries, ["API_KEY", "REGION"]);
    assert_eq!(files.source, McpSource::ClaudeUser);
    assert_eq!(files.path, file.display().to_string());
    assert!(!files.kept && files.enabled.is_none());
    let api = one(&found, "api");
    assert_eq!(api.target, remote("https://example.com/mcp"));
    assert_eq!(api.entries, ["Authorization"]);
    assert!(api.kept);
    let local = one(&found, "local");
    assert_eq!(
        local.source,
        McpSource::ClaudeProject {
            project: "/work/repo".into()
        }
    );
    assert_eq!(local.enabled, Some(false));
    assert!(!wire(&found).contains(SECRET), "{}", wire(&found));
}

#[test]
fn the_files_of_a_repository_are_read_but_a_link_in_one_is_not_followed() {
    let repo = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    write(
        repo.path(),
        ".mcp.json",
        r#"{"mcpServers": {"docs": {"url": "https://docs.example.com/mcp", "headers": {"X-Key": "SECRET"}}}}"#,
    );
    write(
        repo.path(),
        ".cursor/mcp.json",
        r#"{"mcpServers": {"cur": {"command": "uvx", "args": ["tool"], "env": {"K": "SECRET"}, "disabled": true}}}"#,
    );
    let target = write(
        outside.path(),
        "other.json",
        r#"{"mcp": {"sneaky": {"type": "local", "command": ["x"]}}}"#,
    );
    std::os::unix::fs::symlink(&target, repo.path().join("opencode.json")).unwrap();
    write(
        repo.path(),
        "opencode.jsonc",
        "{\n // the servers\n \"mcp\": {\"oc\": {\"type\": \"remote\", \"url\": \"https://oc.example.com/mcp?token=SECRET\",\n \"headers\": {\"A\": \"SECRET\",},},},\n}",
    );
    let found = discover(&Search {
        repositories: vec![repo.path().into()],
        ..Search::default()
    });
    let project = repo.path().display().to_string();
    let docs = one(&found, "docs");
    assert_eq!(
        docs.source,
        McpSource::ClaudeRepo {
            project: project.clone()
        }
    );
    assert_eq!(docs.entries, ["X-Key"]);
    let cur = one(&found, "cur");
    assert_eq!(
        cur.source,
        McpSource::CursorRepo {
            project: project.clone()
        }
    );
    assert_eq!(cur.enabled, Some(false));
    assert_eq!(cur.target, stdio("uvx tool"));
    let oc = one(&found, "oc");
    assert_eq!(oc.source, McpSource::OpenCodeRepo { project });
    assert_eq!(oc.target, remote("https://oc.example.com/mcp"));
    assert!(find(&found, "sneaky").is_empty());
    assert_eq!(found.problems.len(), 1, "{:?}", found.problems);
    assert!(found.problems[0].problem.contains("link"));
    assert!(!wire(&found).contains(SECRET));
}

#[test]
fn codex_tables_give_commands_and_remote_servers_with_the_names_they_take() {
    let home = tempfile::tempdir().unwrap();
    let file = write(
        home.path(),
        "config.toml",
        r#"
model = "x"
[mcp_servers.docs]
command = "uvx"
args = ["docs-server", "--secret-key", "SECRET"]
env = { API_KEY = "SECRET" }
env_vars = ["HOME_KEY"]

[mcp_servers.web]
url = "https://web.example.com/mcp?token=SECRET"
http_headers = { "X-Key" = "SECRET" }
env_http_headers = { "X-Other" = "OTHER_VAR" }
bearer_token_env_var = "WEB_TOKEN"
enabled = false

[mcp_servers.tsumugi]
command = "/bin/tsumugi"
args = ["mcp"]
"#,
    );
    let found = discover(&Search {
        codex: vec![file],
        ..Search::default()
    });
    assert_eq!(found.problems, []);
    assert_eq!(found.servers.len(), 2);
    let docs = one(&found, "docs");
    assert_eq!(docs.source, McpSource::Codex);
    assert_eq!(
        docs.target,
        stdio("uvx docs-server --secret-key '<hidden>'")
    );
    assert_eq!(docs.entries, ["API_KEY", "HOME_KEY"]);
    let web = one(&found, "web");
    assert_eq!(web.target, remote("https://web.example.com/mcp"));
    assert_eq!(web.entries, ["X-Key", "X-Other", "Authorization"]);
    assert_eq!(web.enabled, Some(false));
    assert!(!wire(&found).contains(SECRET));
}

#[test]
fn cursor_opencode_and_antigravity_files_of_the_user_are_read() {
    let home = tempfile::tempdir().unwrap();
    let cursor = write(
        home.path(),
        "cursor.json",
        r#"{"mcpServers": {"c1": {"url": "https://c.example.com/mcp", "headers": {"X": "SECRET"}}}}"#,
    );
    let opencode = write(
        home.path(),
        "opencode.jsonc",
        "{ // comment with a \"quote\n \"mcp\": {\n \"local1\": {\"type\": \"local\", \"command\": [\"bunx\", \"pkg\"], /* c */ \"environment\": {\"K\": \"SECRET\"}, \"enabled\": false,},\n \"servers\": {\"grouped\": {\"type\": \"local\", \"command\": [\"/bin/tsumugi\", \"mcp\"]}, \"mine\": {\"type\": \"local\", \"command\": [\"echo\"]}},\n}}",
    );
    let antigravity = write(
        home.path(),
        "mcp_config.json",
        r#"{"mcpServers": {"ag": {"serverUrl": "https://ag.example.com/sse"}, "run": {"command": "node", "args": ["a.js"]}}}"#,
    );
    let found = discover(&Search {
        cursor: vec![cursor],
        opencode: vec![opencode],
        antigravity: vec![antigravity],
        ..Search::default()
    });
    assert_eq!(found.problems, []);
    assert_eq!(one(&found, "c1").source, McpSource::CursorUser);
    let local = one(&found, "local1");
    assert_eq!(local.source, McpSource::OpenCodeUser);
    assert_eq!(local.target, stdio("bunx pkg"));
    assert_eq!(local.entries, ["K"]);
    assert_eq!(local.enabled, Some(false));
    one(&found, "mine");
    assert!(find(&found, "grouped").is_empty(), "tsumugi's own wrapper");
    assert_eq!(one(&found, "ag").source, McpSource::Antigravity);
    assert_eq!(
        one(&found, "ag").target,
        remote("https://ag.example.com/sse")
    );
    assert_eq!(one(&found, "run").target, stdio("node a.js"));
    assert!(!wire(&found).contains(SECRET));
}

#[test]
fn what_runs_tsumugis_wrapper_is_left_out_whatever_it_is_called() {
    let home = tempfile::tempdir().unwrap();
    let file = write(
        home.path(),
        ".claude.json",
        r#"{"mcpServers": {
            "files": {"command": "/usr/local/bin/tsumugi", "args": ["mcp-server", "run", "files", "--root", "/d"]},
            "slack": {"command": "tsumugi", "args": ["bot", "connector", "proxy", "b", "slack", "slack"]},
            "real": {"command": "tsumugi-other", "args": ["mcp"]}
        }}"#,
    );
    let found = discover(&Search {
        claude: vec![file],
        ..Search::default()
    });
    assert_eq!(
        found
            .servers
            .iter()
            .map(|s| s.name.as_str())
            .collect::<Vec<_>>(),
        ["real"]
    );
}

#[test]
fn a_file_that_cannot_be_read_is_named_with_a_note_and_the_rest_goes_on() {
    let home = tempfile::tempdir().unwrap();
    let broken = write(home.path(), "broken.json", "{ \"mcpServers\": {SECRET");
    let array = write(home.path(), "array.json", "[1, 2]");
    let bad_toml = write(
        home.path(),
        "config.toml",
        "[mcp_servers.x\ncommand = SECRET",
    );
    let directory = home.path().join("directory.json");
    std::fs::create_dir(&directory).unwrap();
    let missing = home.path().join("missing.json");
    let binary = home.path().join("binary.json");
    std::fs::write(&binary, [0xff, 0xfe, 0x00]).unwrap();
    let good = write(
        home.path(),
        "good.json",
        r#"{"mcpServers": {"fine": {"command": "ok"}}}"#,
    );
    let found = discover(&Search {
        claude: vec![broken.clone(), array, directory, missing, binary],
        codex: vec![bad_toml],
        cursor: vec![good],
        ..Search::default()
    });
    assert_eq!(one(&found, "fine").source, McpSource::CursorUser);
    assert_eq!(found.problems.len(), 5, "{:?}", found.problems);
    assert!(found.problems.iter().any(|p| p.source == McpSource::Codex));
    assert!(
        found
            .problems
            .iter()
            .any(|p| p.path == broken.display().to_string() && p.problem.contains("JSON"))
    );
    assert!(
        !wire(&found).contains(SECRET),
        "a file's text is never repeated"
    );
}

#[test]
fn a_file_over_the_limit_is_not_read_and_the_lists_are_capped() {
    let home = tempfile::tempdir().unwrap();
    let big = home.path().join("big.json");
    let file = std::fs::File::create(&big).unwrap();
    file.set_len(FILE_MAX + 1).unwrap();
    let found = discover(&Search {
        claude: vec![big],
        ..Search::default()
    });
    assert!(found.problems[0].problem.contains("large"));

    let many: Vec<String> = (0..FOUND_MAX + 5)
        .map(|i| format!("\"s{i}\": {{\"command\": \"c\"}}"))
        .collect();
    let file = write(
        home.path(),
        "many.json",
        &format!("{{\"mcpServers\": {{{}}}}}", many.join(",")),
    );
    let found = discover(&Search {
        cursor: vec![file],
        ..Search::default()
    });
    assert_eq!(found.servers.len(), FOUND_MAX);
    assert!(found.truncated);

    let repositories: Vec<PathBuf> = (0..REPOSITORIES_MAX + 3)
        .map(|i| home.path().join(format!("repo{i}")))
        .collect();
    let found = discover(&Search {
        repositories,
        ..Search::default()
    });
    assert!(found.truncated && found.servers.is_empty());
}

#[test]
fn a_file_named_twice_is_read_once() {
    let home = tempfile::tempdir().unwrap();
    let file = write(
        home.path(),
        "mcp.json",
        r#"{"mcpServers": {"a": {"command": "x"}}}"#,
    );
    let found = discover(&Search {
        cursor: vec![file.clone(), file],
        ..Search::default()
    });
    assert_eq!(found.servers.len(), 1);
}

#[test]
fn nothing_is_written_while_looking() {
    let home = tempfile::tempdir().unwrap();
    let file = write(
        home.path(),
        ".claude.json",
        r#"{"mcpServers": {"a": {"command": "x"}}}"#,
    );
    let repo = tempfile::tempdir().unwrap();
    write(
        repo.path(),
        ".mcp.json",
        r#"{"mcpServers": {"b": {"command": "y"}}}"#,
    );
    let snapshot = |dir: &Path| -> Vec<(PathBuf, Vec<u8>, std::time::SystemTime)> {
        let mut all = Vec::new();
        let mut pending = vec![dir.to_path_buf()];
        while let Some(dir) = pending.pop() {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    pending.push(path);
                } else {
                    let modified = std::fs::metadata(&path).unwrap().modified().unwrap();
                    all.push((path.clone(), std::fs::read(path).unwrap(), modified));
                }
            }
        }
        all.sort();
        all
    };
    let before = (snapshot(home.path()), snapshot(repo.path()));
    let _ = discover(&Search {
        claude: vec![file],
        repositories: vec![repo.path().into()],
        ..Search::default()
    });
    assert_eq!((snapshot(home.path()), snapshot(repo.path())), before);
}

#[test]
fn comments_and_trailing_commas_go_but_not_what_is_inside_a_string() {
    let value = json_of(
        "{\n // one\n \"u\": \"http://x/y // not a comment\", /* two */ \"l\": [1, 2,],\n}",
    )
    .unwrap();
    assert_eq!(value["u"], "http://x/y // not a comment");
    assert_eq!(value["l"], serde_json::json!([1, 2]));
    let value = json_of("\u{feff}{\"a\": \"b,}\"}").unwrap();
    assert_eq!(value["a"], "b,}");
    assert!(json_of("{").is_err());
    assert!(json_of("{\"a\": ").is_err());
}

#[test]
fn an_address_has_no_credentials_query_or_fragment() {
    for (given, shown) in [
        (
            "https://u:p@example.com/mcp?key=1#f",
            "https://example.com/mcp",
        ),
        ("http://127.0.0.1:8080/x", "http://127.0.0.1:8080/x"),
        ("https://example.com?token=1", "https://example.com"),
        ("https://a@b@example.com/p", "https://example.com/p"),
    ] {
        assert_eq!(address(given), shown, "{given}");
    }
}

#[test]
fn what_looks_like_a_secret_in_a_command_line_is_hidden() {
    let args = |list: &[&str]| list.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
    assert_eq!(
        command_line(
            "run",
            &args(&["--password", "p", "--name=x", "Authorization: Bearer abc"])
        ),
        "run --password '<hidden>' '--name=x' '<hidden>'"
    );
    assert_eq!(
        command_line(
            "npx",
            &args(&["mcp-remote", "https://u:p@h.example/sse?k=1"])
        ),
        "npx mcp-remote https://h.example/sse"
    );
}

#[test]
fn the_places_are_the_usual_ones_and_those_a_profile_moves_to() {
    use tsumugi_model::Agent;
    use tsumugi_model::profile::AgentProfile;
    let home = Path::new("/home/u");
    let search = search_of(home, &[], vec!["/r".into()], BTreeSet::new());
    assert_eq!(search.claude, [home.join(".claude.json")]);
    assert_eq!(search.codex, [home.join(".codex/config.toml")]);
    assert_eq!(search.cursor, [home.join(".cursor/mcp.json")]);
    assert_eq!(search.opencode.len(), 2);
    assert_eq!(
        search.antigravity,
        [home.join(".gemini/config/mcp_config.json")]
    );
    assert_eq!(search.repositories, [PathBuf::from("/r")]);
    let mut moved = AgentProfile::builtin(Agent::Claude);
    moved.home = Some("/w/claude-work".into());
    let mut codex = AgentProfile::builtin(Agent::Codex);
    codex.home = Some("/w/codex-work".into());
    let search = search_of(home, &[moved, codex], vec![], BTreeSet::new());
    assert!(
        search
            .claude
            .contains(&PathBuf::from("/w/claude-work/.claude.json"))
    );
    assert!(
        search
            .codex
            .contains(&PathBuf::from("/w/codex-work/config.toml"))
    );
}
