//! Commands a project keeps run in the worktree chosen, on the work host.

use std::io::{BufRead, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use crate::isolated::{Hosts, isolated};
use tsumugi_model::{NewSavedCommand, SavedCommand, SessionId, TerminalProgram};
use tsumugi_protocol::{
    Answer, Ask, Event, HostPath, Request, SPOKEN, TerminalStart, decode, encode,
};

pub(crate) type Link = std::io::BufReader<UnixStream>;

pub(crate) fn link(root: &Path) -> Link {
    let stream = UnixStream::connect(root.join("work.sock")).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(15)))
        .unwrap();
    let mut reader = std::io::BufReader::new(stream);
    let mut hello = String::new();
    reader.read_line(&mut hello).unwrap();
    reader
        .get_mut()
        .write_all(
            encode(&Request::Hello {
                versions: SPOKEN.to_vec(),
            })
            .as_bytes(),
        )
        .unwrap();
    loop {
        if matches!(event(&mut reader), Event::Snapshot(_)) {
            return reader;
        }
    }
}

pub(crate) fn event(reader: &mut Link) -> Event {
    let mut line = String::new();
    assert!(reader.read_line(&mut line).unwrap() > 0, "the host hung up");
    decode(&line).unwrap()
}

fn ask(reader: &mut Link, ask: Ask) -> Answer {
    reader
        .get_mut()
        .write_all(
            encode(&Request::Ask {
                asked: 1,
                ask: Box::new(ask),
            })
            .as_bytes(),
        )
        .unwrap();
    loop {
        if let Event::Answer { asked: 1, answer } = event(reader) {
            return answer;
        }
    }
}

fn kept(reader: &mut Link) -> Vec<SavedCommand> {
    reader
        .get_mut()
        .write_all(encode(&Request::Snapshot).as_bytes())
        .unwrap();
    loop {
        if let Event::Snapshot(work) = event(reader) {
            return work.tree.saved_commands;
        }
    }
}

/// What the host keeps once `ready` says so of it.
fn kept_by(reader: &mut Link, ready: impl Fn(&[SavedCommand]) -> bool) -> Vec<SavedCommand> {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let commands = kept(reader);
        if ready(&commands) {
            return commands;
        }
        assert!(Instant::now() < deadline, "the host kept nothing");
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn git(dir: &Path, args: &[&str]) {
    let status = Command::new("git")
        .current_dir(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .status()
        .unwrap();
    assert!(status.success(), "git {args:?}");
}

/// A repository and a second worktree of it, in directories whose names
/// hold a space and non-ASCII characters.
pub(crate) fn repository(root: &Path) -> (PathBuf, PathBuf) {
    let main = root.join("リポジトリ a");
    std::fs::create_dir_all(&main).unwrap();
    git(&main, &["init", "-q", "-b", "main"]);
    git(&main, &["commit", "-q", "--allow-empty", "-m", "first"]);
    let other = root.join("作業 b");
    git(
        &main,
        &["worktree", "add", "-q", other.to_str().unwrap(), "-b", "b"],
    );
    (
        std::fs::canonicalize(main).unwrap(),
        std::fs::canonicalize(other).unwrap(),
    )
}

/// Start `script` as a command terminal in `dir`, let it go, and say which
/// terminal it is.
fn run_in(link: &mut Link, dir: &Path, script: &str) -> String {
    let start = TerminalStart {
        name: "run".into(),
        cwd: HostPath::local(dir),
        program: TerminalProgram::Command,
        script: Some(script.into()),
        cols: 100,
        rows: 30,
        ..TerminalStart::default()
    };
    let Answer::Terminal { terminal } = ask(link, Ask::StartTerminal(Box::new(start))) else {
        panic!("the terminal did not start");
    };
    link.get_mut()
        .write_all(encode(&Request::Release { id: terminal.id }).as_bytes())
        .unwrap();
    terminal.resource_id.to_string()
}

/// The screen of the terminal once its command has ended.
fn ended(hosts: &Hosts, resource: &str) -> serde_json::Value {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let screen = hosts.run(&["terminal", "screen", "--terminal", resource, "--json"]);
        if !screen["exit"].is_null() {
            return screen;
        }
        assert!(
            Instant::now() < deadline,
            "the command did not end: {screen}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn saved(dir: &Path, label: &str, command: &str) -> NewSavedCommand {
    NewSavedCommand {
        id: SessionId::new().to_string(),
        dir: dir.into(),
        label: label.into(),
        command: command.into(),
    }
}

#[test]
fn a_command_saved_in_one_worktree_is_kept_for_the_project_and_runs_where_it_is_chosen() {
    let hosts = Hosts::new();
    let root = hosts.0.path();
    let (main, other) = repository(root);
    hosts.run(&["terminal", "list", "--json"]);
    let mut link = link(root);
    let text = "pwd\nprintf 'saw:%s\\n' \"$0\" >/dev/null\nexit 3";
    let new = saved(&main, "Where am I", text);
    assert_eq!(ask(&mut link, Ask::SaveCommand(new.clone())), Answer::Done);

    let commands = kept(&mut link);
    assert_eq!(commands.len(), 1);
    assert_eq!(commands[0].project, main);
    assert_eq!(
        (&*commands[0].label, &*commands[0].command),
        ("Where am I", text)
    );

    // Chosen in the other worktree, it runs there, not where it was saved.
    let resource = run_in(&mut link, &other, &commands[0].command);
    let screen = ended(&hosts, &resource);
    assert_eq!(screen["exit"], 3, "{screen}");
    let shown = screen["lines"].to_string();
    assert!(shown.contains(other.to_str().unwrap()), "{shown}");
    assert!(!shown.contains(main.to_str().unwrap()), "{shown}");
}

#[test]
fn a_saved_command_survives_a_restart_changes_in_place_and_goes_when_deleted() {
    let hosts = Hosts::new();
    let root = hosts.0.path();
    let (main, other) = repository(root);
    hosts.run(&["terminal", "list", "--json"]);
    let mut first = link(root);
    let new = saved(&main, "Checks", "just ci");
    assert_eq!(ask(&mut first, Ask::SaveCommand(new.clone())), Answer::Done);
    let mut edited = new.clone();
    edited.dir = other;
    edited.label = "Checks again".into();
    edited.command = "just ci\njust test".into();
    assert_eq!(ask(&mut first, Ask::SaveCommand(edited)), Answer::Done);
    let commands = kept(&mut first);
    assert_eq!(commands.len(), 1);
    assert_eq!(commands[0].label, "Checks again");
    assert_eq!(commands[0].project, main);
    drop(first);

    let stopped = isolated(root).args(["host", "stop"]).output().unwrap();
    assert!(
        stopped.status.success(),
        "{}",
        String::from_utf8_lossy(&stopped.stderr)
    );
    hosts.run(&["terminal", "list", "--json"]);
    let mut again = link(root);
    // The host tells what it keeps once it has read its sessions, which a
    // snapshot taken as it starts may come before.
    assert_eq!(kept_by(&mut again, |kept| !kept.is_empty()), commands);

    let id = commands[0].id.clone();
    assert_eq!(
        ask(&mut again, Ask::DeleteSavedCommand { id: id.clone() }),
        Answer::Done
    );
    assert!(kept(&mut again).is_empty());
    assert!(matches!(
        ask(&mut again, Ask::DeleteSavedCommand { id }),
        Answer::Failed { .. }
    ));
}

#[test]
fn a_command_that_holds_together_no_better_is_refused_and_nothing_runs() {
    let hosts = Hosts::new();
    let root = hosts.0.path();
    let (main, _) = repository(root);
    hosts.run(&["terminal", "list", "--json"]);
    let mut link = link(root);
    for bad in [saved(&main, "", "x"), saved(&main, "x", "  ")] {
        assert!(matches!(
            ask(&mut link, Ask::SaveCommand(bad)),
            Answer::Failed { .. }
        ));
    }
    let missing = saved(&root.join("nowhere"), "x", "x");
    assert!(matches!(
        ask(&mut link, Ask::SaveCommand(missing)),
        Answer::Failed { .. }
    ));
    assert!(kept(&mut link).is_empty());
}

#[test]
fn a_saved_layout_rechecks_links_and_starts_the_other_commands_after_restart() {
    use tsumugi_model::{
        LayoutBody, LayoutTemplate, TemplateAxis, TemplateNode, TemplatePane, TemplateTab,
    };
    let hosts = Hosts::new();
    let root = hosts.0.path();
    let (main, other) = repository(root);
    std::fs::create_dir(other.join("src")).unwrap();
    std::os::unix::fs::symlink(&main, other.join("outside")).unwrap();
    hosts.run(&["terminal", "list", "--json"]);
    let mut first = link(root);
    let parts = ["src", "outside", "missing"]
        .into_iter()
        .map(|cwd| {
            (
                1. / 3.,
                TemplateNode::Pane(TemplatePane {
                    name: Some(cwd.into()),
                    cwd: cwd.into(),
                    program: TerminalProgram::Command,
                    script: Some("pwd\nexit 3".into()),
                    ..Default::default()
                }),
            )
        })
        .collect();
    let layout = LayoutTemplate {
        id: SessionId::new().to_string(),
        project: main.clone(),
        label: "Checks".into(),
        body: LayoutBody {
            version: 1,
            tabs: vec![TemplateTab {
                title: None,
                focus: 2,
                root: TemplateNode::Split(TemplateAxis::Row, parts),
            }],
        },
    };
    assert!(matches!(
        ask(
            &mut first,
            Ask::SaveLayoutTemplate {
                dir: other.clone(),
                layout: layout.clone()
            }
        ),
        Answer::Failed { .. }
    ));
    assert_eq!(
        ask(
            &mut first,
            Ask::SaveLayoutTemplate {
                dir: main,
                layout: layout.clone()
            }
        ),
        Answer::Done
    );
    drop(first);
    assert!(
        isolated(root)
            .args(["host", "stop"])
            .output()
            .unwrap()
            .status
            .success()
    );
    hosts.run(&["terminal", "list", "--json"]);
    let mut again = link(root);
    let deadline = Instant::now() + Duration::from_secs(20);
    let saved = 'read: loop {
        again
            .get_mut()
            .write_all(encode(&Request::Snapshot).as_bytes())
            .unwrap();
        loop {
            if let Event::Snapshot(mut work) = event(&mut again) {
                if let Some(saved) = work.tree.layout_templates.pop() {
                    break 'read saved;
                }
                break;
            }
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(25));
    };
    assert_eq!(saved, layout);
    let panes = saved.body.tabs[0]
        .root
        .panes()
        .into_iter()
        .cloned()
        .collect();
    let Answer::LayoutStarted { results } = ask(
        &mut again,
        Ask::StartLayout {
            dir: other.clone(),
            panes,
            cols: 100,
            rows: 30,
        },
    ) else {
        panic!("layout start failed")
    };
    let [Ok(src), Err(_), Ok(root)] = results.as_slice() else {
        panic!("{results:?}")
    };
    assert_eq!(src.0.cwd, other.join("src"));
    assert_eq!(root.0.cwd, other);
    assert_eq!(
        ask(
            &mut again,
            Ask::ReleaseLayout {
                ids: [src.0.id, root.0.id].into()
            }
        ),
        Answer::Done
    );
    for terminal in [src, root] {
        let screen = ended(&hosts, &terminal.0.resource_id.to_string());
        assert_eq!(screen["exit"], 3);
    }
}
