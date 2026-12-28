use std::io::{BufWriter, Write};

use tsumugi_agents::AgentContext;
use tsumugi_model::{Agent, Session, Worktree};

fn rss() -> i64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let kb = status
        .lines()
        .find_map(|line| line.strip_prefix("VmRSS:"))
        .unwrap();
    kb.split_whitespace()
        .next()
        .unwrap()
        .parse::<i64>()
        .unwrap()
        * 1024
}

fn measure<T>(kind: &str, build: impl FnOnce() -> T) -> T {
    let before = rss();
    let held = build();
    let after = rss();
    eprintln!(
        "{kind}: rss_before={before} rss_after={after} delta={} bytes",
        after - before
    );
    held
}

// Serializing into a Vec would leave another transcript's worth of pages
// in the allocator between readings.
fn serialized(kind: &str, rows: &[impl serde::Serialize]) {
    struct Count(usize);
    impl Write for Count {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0 += buf.len();
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut bytes = Count(0);
    serde_json::to_writer(&mut bytes, rows).unwrap();
    eprintln!("{kind}: rows={} serialized={} bytes", rows.len(), bytes.0);
}

#[test]
#[ignore = "measure RSS in an isolated test process"]
fn measure_host_memory() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path();
    let id = "00000000-0000-4000-8000-000000000001";
    let dir = root.join("sessions");
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join(format!("rollout-test-{id}.jsonl"));
    {
        let mut out = BufWriter::new(std::fs::File::create(&path).unwrap());
        let mut line = serde_json::json!({
            "timestamp":"2026-10-20T12:00:00Z", "type":"response_item",
            "payload":{"type":"message", "role":"assistant",
                "content":[{"type":"output_text", "text":"Sample answer. ".repeat(250)}]}
        })
        .to_string();
        line.extend(std::iter::repeat_n(' ', 4095 - line.len()));
        for _ in 0..10240 {
            writeln!(out, "{line}").unwrap();
        }
        out.flush().unwrap();
    }
    let bytes = path.metadata().unwrap().len();
    assert_eq!(bytes, 40 << 20);
    eprintln!("transcript: source={bytes} bytes");
    let worktrees = measure("worktrees", || {
        (0..30)
            .map(|i| Worktree {
                path: root.join(format!("checkout-{i}")),
                repo: root.join("repo"),
                branch: Some(format!("feature-{i}")),
            })
            .collect::<Vec<_>>()
    });
    serialized("worktrees", &worktrees);
    let sessions = measure("sessions", || {
        (0..40)
            .map(|i| Session {
                agent: Agent::Codex,
                id: format!("terminal-{i}"),
                name: format!("Worker {i}"),
                session_id: format!("00000000-0000-4000-8000-{:012}", i + 1),
                cwd: worktrees[i % worktrees.len()].path.clone(),
                ..Default::default()
            })
            .collect::<Vec<_>>()
    });
    serialized("sessions", &sessions);
    let issues = measure("issues", || {
        (1..=500)
            .map(|number| {
                let mut issue = super::an_issue(&format!("Issue {number}"), false);
                issue.number = number;
                issue.body = "Generated issue description. ".repeat(36);
                issue
            })
            .collect::<Vec<_>>()
    });
    serialized("issues", &issues);
    let reader = measure("transcript reader", || {
        let context = AgentContext {
            home: Some(root.to_owned()),
            ..AgentContext::builtin(Agent::Codex)
        };
        let mut reader = tsumugi_agents::adapter(Agent::Codex)
            .transcript(&context, root, &sessions[0])
            .unwrap();
        reader.read();
        reader
    });
    let messages = measure("transcript message copy", || reader.messages());
    assert!(!messages.is_empty());
    serialized("transcript messages", &messages);
    std::hint::black_box((&reader, &messages, &sessions, &issues, &worktrees));
}
