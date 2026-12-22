//! What a server started in a terminal listens on, listed and stopped
//! through the hosts of an instance of the test's own.

use std::io::Write;
use std::net::TcpListener;
use std::path::Path;
use std::time::{Duration, Instant};

use tsumugi_model::{Port, Session, daemon::hex};
use tsumugi_protocol::{Change, DetailsChange, Event, Request, Sight, encode};

use crate::isolated::{Hosts, isolated};
use crate::saved_commands::{Link, event, link, repository};

fn free_port() -> u16 {
    let probe = TcpListener::bind("127.0.0.1:0").unwrap();
    probe.local_addr().unwrap().port()
}

/// What `tsumugi ports <args>` prints once `ready` says so of it.
fn listed(root: &Path, args: &[&str], ready: impl Fn(&str) -> bool) -> String {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let output = isolated(root).arg("ports").args(args).output().unwrap();
        let text = String::from_utf8(output.stdout).unwrap();
        if ready(&text) {
            return text;
        }
        assert!(Instant::now() < deadline, "ports {args:?} said: {text}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Each port of `wanted`, by its terminal's id and its number, once the host
/// has told them all; it tells what has not changed only once.
fn told(link: &mut Link, wanted: &[(String, u16)]) -> Vec<Port> {
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut found = vec![None; wanted.len()];
    while Instant::now() < deadline {
        let Event::Patch(patch) = event(link) else {
            continue;
        };
        for change in patch.changes {
            let Change::Details(DetailsChange::Ports { session, ports }) = change else {
                continue;
            };
            for ((id, number), found) in wanted.iter().zip(&mut found) {
                if *id == session {
                    *found = ports.iter().find(|p| p.port == *number).cloned();
                }
            }
        }
        if found.iter().all(Option::is_some) {
            return found.into_iter().flatten().collect();
        }
    }
    panic!("the host told only {found:?} of {wanted:?}");
}

#[test]
fn a_server_in_a_terminal_is_listed_in_its_worktree_until_it_is_killed() {
    let hosts = Hosts::new();
    let root = hosts.0.path();
    let config = root.join("config/tsumugi");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(
        config.join("settings.toml"),
        "[shell]\ncommand = [\"/bin/sh\"]\n",
    )
    .unwrap();
    let (main, other) = repository(root);
    let (main, other) = (main.to_str().unwrap(), other.to_str().unwrap());
    let (run, typed) = (free_port().to_string(), free_port().to_string());
    let serve = ["python3", "-m", "http.server", "--bind", "127.0.0.1"];

    // One server runs under the command its terminal keeps; the other takes
    // the place of its terminal's shell.
    let mut start = vec!["terminal", "start", "--program", "command", "--dir", main];
    start.extend(["--name", "preview", "--background", "--json", "--"]);
    start.extend(serve);
    start.push(&run);
    hosts.run(&start);
    let start = ["terminal", "start", "--dir", other, "--name", "shell"];
    let shell = hosts.run(&[&start[..], &["--background", "--json"]].concat());
    let shell = shell["resource_id"].as_str().unwrap();
    let exec = format!("exec {} {typed}", serve.join(" "));
    let input = ["terminal", "input", "--terminal", shell, "--text", &exec];
    hosts.run(&[&input[..], &["--keys", "Enter", "--json"]].concat());

    let both = |text: &str| text.contains(&run) && text.contains(&typed);
    let all = listed(root, &["--all"], both);
    assert!(all.contains("preview") && all.contains("shell"), "{all}");
    let here = listed(root, &["--worktree", other], |text| text.contains(&typed));
    assert!(!here.contains(&run), "{here}");

    let daemon = tsumugi_term::Daemon::new(root.join("term.sock"));
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let ids = runtime.block_on(daemon.sessions()).unwrap();
    let id = |name: &str| {
        let tag = format!("tsumugi.name={name}");
        hex(ids.iter().find(|s| s.tags.contains(&tag)).unwrap().id)
    };
    let mut link = link(root);
    let sight = Sight {
        details: true,
        all_ports: true,
        ..Sight::default()
    };
    let send = |link: &mut Link, request: Request| {
        let line = encode(&request);
        link.get_mut().write_all(line.as_bytes()).unwrap();
    };
    send(&mut link, Request::Watch(Box::new(sight)));
    let wanted = [("preview", &run), ("shell", &typed)]
        .map(|(name, number)| (id(name), number.parse().unwrap()));
    for ((id, number), port) in wanted.iter().zip(told(&mut link, &wanted)) {
        let owner = Session {
            id: id.clone(),
            ..Session::default()
        };
        send(
            &mut link,
            Request::Kill {
                session: Box::new(owner),
                process: port.process,
            },
        );
        listed(root, &["--all"], |text| !text.contains(&number.to_string()));
    }
}
