//! What a session's agent does with the browser pages of its worktree: the
//! work host hands the command to a window, which renders them, and gives
//! the agent what the window says.
use serde_json::Value;
use tsumugi_protocol::{BrowserCommand, BrowserResult};

use super::Context;
use crate::delegation::{Code, Error, Result, Session};

pub(super) async fn browser(
    context: &Context,
    caller: &Session,
    command: BrowserCommand,
) -> Result<Value> {
    let result = context
        .watched
        .browse(caller.cwd.clone(), command.clone())
        .await
        .map_err(|text| Error::new(Code::Refused, text))?;
    match result {
        BrowserResult::Done { value } => Ok(render(&command, value)),
        BrowserResult::Failed { text } => Err(Error::new(Code::Refused, text)),
        file => {
            let into = crate::paths::data_dir().join("screenshots");
            let kind = match (&command, &file) {
                (_, BrowserResult::Pdf { .. }) => "PDF",
                (BrowserCommand::FullScreenshot { .. }, _) => "full-page screenshot",
                _ => "screenshot",
            };
            let saved = kept(&into, file).await?;
            Ok(Value::String(format!("Saved the {kind} to {saved}")))
        }
    }
}

/// Keep what the window sent as a file in `into`, and say where.
async fn kept(into: &std::path::Path, file: BrowserResult) -> Result<String> {
    let into = into.to_path_buf();
    let saved = crate::environment::spawn_blocking(move || {
        let now = std::time::SystemTime::now();
        match file {
            BrowserResult::Image { data, mime } => crate::pasted::save(&into, &mime, &data, now),
            BrowserResult::Pdf { data } => crate::pasted::save_pdf(&into, &data, now),
            BrowserResult::Done { .. } | BrowserResult::Failed { .. } => {
                unreachable!("only a picture or a PDF is kept")
            }
        }
    })
    .await
    .map_err(Error::storage)?
    .map_err(|error| Error::new(Code::Storage, error.to_string()))?;
    Ok(saved.display().to_string())
}

const MAX_SNAPSHOT_BYTES: usize = 24 * 1024;
const MAX_LOG_BYTES: usize = 16 * 1024;
/// The most of one line in an answer too long to give whole, so a data URL
/// or a dumped object does not take the room of every other line.
const MAX_LINE_BYTES: usize = 2 * 1024;

fn clipped(line: &str) -> std::borrow::Cow<'_, str> {
    if line.len() <= MAX_LINE_BYTES {
        return line.into();
    }
    format!("{}…", &line[..line.floor_char_boundary(MAX_LINE_BYTES)]).into()
}

fn snapshot(title: &str, url: &str, tree: &str) -> String {
    let mut header = format!("Page: {title}\nURL: {url}\n\n");
    if header.len() + tree.len() <= MAX_SNAPSHOT_BYTES {
        header.push_str(tree);
        return header;
    }

    let total = tree.lines().count();
    let notice = |shown| {
        format!(
            "(truncated: showed {shown} of {total} lines; narrow with selector, depth, interactive: true, or delta: true)"
        )
    };
    let room = MAX_SNAPSHOT_BYTES - notice(total).len();
    if header.len() > room {
        // A data URL or page title alone can exceed the entire answer.
        let shorten = |s: &str| {
            let limit = room / 2 - 16;
            if s.len() > limit {
                format!("{}…", &s[..s.floor_char_boundary(limit)])
            } else {
                s.to_owned()
            }
        };
        header = format!("Page: {}\nURL: {}\n\n", shorten(title), shorten(url));
    }
    let mut shown = 0usize;
    for line in tree.lines().map(clipped) {
        if header.len() + line.len() + 1 > room {
            break;
        }
        header.push_str(&line);
        header.push('\n');
        shown += 1;
    }
    header.push_str(&notice(shown));
    header
}

fn log_text(lines: &[String], total: u64) -> String {
    let mut header = if total > lines.len() as u64 {
        format!("(the last {} of {total} entries)\n", lines.len())
    } else {
        String::new()
    };
    let bytes = lines.iter().map(String::len).sum::<usize>() + lines.len().saturating_sub(1);
    if header.len() + bytes > MAX_LOG_BYTES {
        let notice = |shown| {
            format!(
                "(the last {shown} of {total} entries; truncated to fit. To capture a shorter interval, browser_capture_start clears the log and restarts capture.)\n"
            )
        };
        let lines: Vec<_> = lines.iter().map(|line| clipped(line)).collect();
        let mut used = notice(lines.len()).len();
        let mut start = lines.len();
        for line in lines.iter().rev() {
            used += line.len() + usize::from(start < lines.len());
            if used > MAX_LOG_BYTES {
                break;
            }
            start -= 1;
        }
        return notice(lines.len() - start) + &lines[start..].join("\n");
    }
    header.push_str(&lines.join("\n"));
    header
}

/// What the agent is handed for what the window read: a snapshot, the console
/// and the network as the text they are, anything else as the window said it.
/// What a page wrote stays a line of its own after its level or status, so it
/// cannot pass for the note that says entries were left out.
fn render(command: &BrowserCommand, value: Value) -> Value {
    let text = |value: &Value, key: &str| value[key].as_str().unwrap_or_default().to_string();
    match command {
        BrowserCommand::Snapshot { .. } => {
            let (title, url, tree) = (
                text(&value, "title"),
                text(&value, "url"),
                text(&value, "snapshot"),
            );
            Value::String(snapshot(&title, &url, &tree))
        }
        BrowserCommand::Console { .. } | BrowserCommand::Network { .. } => {
            let console = matches!(command, BrowserCommand::Console { .. });
            let entries = value["entries"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let total = value["total"].as_u64().unwrap_or(entries.len() as u64);
            if entries.is_empty() {
                return Value::String(
                    if console {
                        "No console entries"
                    } else {
                        "No network entries"
                    }
                    .into(),
                );
            }
            let lines: Vec<_> = entries
                .iter()
                .map(|entry| {
                    if console {
                        format!("[{}] {}", text(entry, "level"), text(entry, "text"))
                    } else {
                        let status = entry["status"]
                            .as_u64()
                            .map_or_else(|| "-".to_string(), |status| status.to_string());
                        let mime = text(entry, "mimeType");
                        let mime = if mime.is_empty() {
                            String::new()
                        } else {
                            format!(" ({mime})")
                        };
                        format!(
                            "{status} {} {}{mime}",
                            text(entry, "method"),
                            text(entry, "url")
                        )
                    }
                })
                .collect();
            Value::String(log_text(&lines, total))
        }
        _ => value,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::delegation::service::fixtures::conversation_watch;
    use serde_json::json;

    #[test]
    fn snapshots_keep_complete_lines_and_explain_how_to_narrow_the_page() {
        let command = BrowserCommand::Snapshot {
            interactive: true,
            delta: true,
            selector: Some("main".into()),
            depth: Some(2),
        };
        let page = |tree: &str| render(&command, json!({"title":"頁","url":"url","snapshot":tree}));
        let header = "Page: 頁\nURL: url\n\n";
        let exact = "x".repeat(24 * 1024 - header.len());
        assert_eq!(page(&exact), format!("{header}{exact}"));
        let long = "あ".repeat(9000);
        let tree = format!("一\n{}末", format!("{}\n", &long[..1500]).repeat(20));
        let result = page(&tree);
        let text = result.as_str().unwrap();
        assert!(text.len() <= 24 * 1024);
        assert!(text.starts_with(&format!("{header}一\nあ")));
        assert!(
            text.contains("あ\n(truncated: showed 17 of 22 lines"),
            "{text}"
        );
        let result = page(&format!("一\n{long}\n末"));
        let text = result.as_str().unwrap();
        assert!(text.contains("あ…\n末\n(truncated: showed 3 of 3 lines"));
        for option in ["selector", "depth", "interactive", "delta"] {
            assert!(text.contains(option));
        }
    }

    #[test]
    fn logs_keep_the_latest_whole_entries_and_count_against_the_original_total() {
        for command in [
            BrowserCommand::Console { limit: Some(3) },
            BrowserCommand::Network { limit: Some(3) },
        ] {
            let entry = |s: &str| json!({"level":"log","text":s,"method":"GET","url":s});
            let exact = "x".repeat(16 * 1024 - 6);
            let prefix = if matches!(command, BrowserCommand::Console { .. }) {
                "[log] "
            } else {
                "- GET "
            };
            assert_eq!(
                render(&command, json!({"entries":[entry(&exact)]})),
                format!("{prefix}{exact}")
            );
            let result = render(
                &command,
                json!({"total":9,"entries":[entry("一"),entry(&exact),entry("二\n続"),entry("三")]}),
            );
            let text = result.as_str().unwrap();
            assert!(text.len() <= 16 * 1024);
            assert!(text.starts_with("(the last 4 of 9 entries; truncated to fit"));
            assert!(text.contains(&format!("{prefix}一\n{prefix}xxx")));
            assert!(text.contains("x…\n"));
            assert!(text.ends_with(&format!("\n{prefix}二\n続\n{prefix}三")));
            let many: Vec<_> = (0..20).map(|_| entry(&"y".repeat(1000))).collect();
            let result = render(&command, json!({"total":20,"entries":many}));
            let text = result.as_str().unwrap();
            assert!(text.len() <= 16 * 1024);
            assert!(text.starts_with("(the last 16 of 20 entries; truncated to fit"));
        }
    }

    #[test]
    fn a_snapshot_is_handed_over_as_text_and_anything_else_as_the_window_said_it() {
        let snapshot = BrowserCommand::Snapshot {
            interactive: false,
            delta: false,
            selector: None,
            depth: None,
        };
        let read = json!({"title": "Login", "url": "http://localhost:3000/", "snapshot": "- textbox \"Email\" [ref=@e1]"});
        assert_eq!(
            render(&snapshot, read),
            Value::String(
                "Page: Login\nURL: http://localhost:3000/\n\n- textbox \"Email\" [ref=@e1]".into()
            )
        );
        let tabs = json!({"tabs": []});
        assert_eq!(render(&BrowserCommand::TabList, tabs.clone()), tabs);
    }

    #[test]
    fn the_console_is_handed_over_a_line_to_an_entry_and_says_when_it_left_some_out() {
        let console = BrowserCommand::Console { limit: Some(2) };
        let read = json!({"total": 5, "entries": [
            {"level": "warn", "text": "careful"},
            {"level": "error", "text": "boom\nsecond line"},
        ]});
        assert_eq!(
            render(&console, read),
            Value::String(
                "(the last 2 of 5 entries)\n[warn] careful\n[error] boom\nsecond line".into()
            )
        );
        let none = json!({"total": 0, "entries": []});
        assert_eq!(
            render(&console, none),
            Value::String("No console entries".into())
        );
    }

    #[test]
    fn the_network_is_handed_over_as_status_method_and_address() {
        let network = BrowserCommand::Network { limit: None };
        let read = json!({"total": 2, "entries": [
            {"method": "GET", "url": "http://localhost:3000/", "status": 200, "mimeType": "text/html"},
            {"method": "POST", "url": "http://localhost:3000/api"},
        ]});
        assert_eq!(
            render(&network, read),
            Value::String(
                "200 GET http://localhost:3000/ (text/html)\n- POST http://localhost:3000/api"
                    .into()
            )
        );
        assert_eq!(
            render(&network, json!({"total": 0, "entries": []})),
            Value::String("No network entries".into())
        );
    }

    #[test]
    fn a_page_s_own_words_cannot_pass_for_the_end_of_a_list() {
        // A line of a page's console that looks like the note this host
        // writes is still one entry's text, shown after its level.
        let console = BrowserCommand::Console { limit: None };
        let read =
            json!({"total": 1, "entries": [{"level": "log", "text": "(the last 1 of 1 entries)"}]});
        assert_eq!(
            render(&console, read),
            Value::String("[log] (the last 1 of 1 entries)".into())
        );
    }

    #[tokio::test]
    async fn a_pdf_and_a_jpeg_are_kept_as_files_and_their_paths_handed_over() {
        let dir = tempfile::tempdir().unwrap();
        let saved = kept(
            dir.path(),
            BrowserResult::Pdf {
                data: "JVBERi0=".into(),
            },
        )
        .await
        .unwrap();
        assert!(saved.ends_with(".pdf"), "{saved}");
        let saved = kept(
            dir.path(),
            BrowserResult::Image {
                data: "iVBORw0KGgo=".into(),
                mime: "image/jpeg".into(),
            },
        )
        .await
        .unwrap();
        assert!(saved.ends_with(".jpg"), "{saved}");
        assert!(
            kept(
                dir.path(),
                BrowserResult::Image {
                    data: "!!".into(),
                    mime: "image/png".into()
                }
            )
            .await
            .is_err()
        );
    }

    #[tokio::test]
    async fn with_no_window_open_the_agent_is_refused_and_told_why() {
        let (_dir, context, caller, _) = conversation_watch("browse");
        let failed = browser(
            &context,
            &caller,
            BrowserCommand::Goto {
                url: "http://localhost:3000".into(),
            },
        )
        .await
        .unwrap_err();
        assert_eq!(failed.code, Code::Refused);
        assert!(failed.message.contains("No Tsumugi window is open"));
    }
}
