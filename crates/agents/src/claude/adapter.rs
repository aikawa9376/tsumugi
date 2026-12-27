use crate::*;
use tsumugi_model::config::SessionOptions;

pub struct Claude;

impl AgentAdapter for Claude {
    fn agent(&self) -> Agent {
        Agent::Claude
    }

    fn judge_startup(&self, screen: &[String]) -> Judgement<tsumugi_model::StartupReadiness> {
        crate::rules::judge_startup(Agent::Claude, screen)
    }

    fn suggested_prompt(&self, rows: &[String]) -> Option<String> {
        crate::suggestion::claude(rows)
    }

    fn instruction_args(&self, instructions: &str, _state: &Path) -> Vec<String> {
        vec!["--append-system-prompt".into(), instructions.into()]
    }

    fn image_prompt(&self, text: &str, images: &[PathBuf]) -> String {
        let mut prompt = text.to_string();
        for image in images {
            prompt.push_str(&format!(" @\"{}\"", image.display()));
        }
        prompt
    }

    // Named with `@` in a prompt typed in, an image is a file for the model
    // to read; pasted, Claude Code attaches it.
    fn image_pastes(&self, images: &[PathBuf]) -> Vec<String> {
        crate::quoted_pastes(images)
    }

    fn program(&self) -> String {
        super::claude_program()
    }
    fn state_variable(&self) -> &'static str {
        "CLAUDE_CONFIG_DIR"
    }
    fn denies(&self, name: &str) -> bool {
        super::denies(name)
    }
    fn login_args(&self) -> Vec<String> {
        vec!["auth".into(), "login".into()]
    }
    // Not `claude doctor`, which makes keychain items of its own as it looks.
    fn status_args(&self, _context: &AgentContext) -> Vec<String> {
        vec!["auth".into(), "status".into(), "--json".into()]
    }
    fn standing(&self, code: Option<i32>, out: &str) -> tsumugi_model::profile::LoginStanding {
        use tsumugi_model::profile::LoginStanding;
        let said = crate::login::first_json(out)
            .and_then(|v| v.get("loggedIn").and_then(serde_json::Value::as_bool));
        match (code, said) {
            (Some(0), Some(true)) => LoginStanding::LoggedIn,
            (Some(0 | 1), Some(false)) => LoginStanding::LoggedOut,
            (code, _) if crate::login::missing(code) => LoginStanding::Missing,
            _ => LoginStanding::Unknown,
        }
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            command_probe: true,
            usage_limits: true,
            shell_bang: true,
        }
    }
    fn usage_url(&self) -> Option<&'static str> {
        Some("https://claude.ai/settings/usage")
    }
    fn commands(&self, context: AgentContext, dir: PathBuf) -> Probe<super::commands::Command> {
        Box::pin(async move {
            super::commands::probe(
                |args| asked(&context, args),
                &dir,
                super::commands::PROBE_TIMEOUT,
            )
            .await
        })
    }
    fn models_within(
        &self,
        context: AgentContext,
        dir: PathBuf,
        timeout: std::time::Duration,
    ) -> Probe<tsumugi_model::ProviderModel> {
        Box::pin(async move {
            super::models::probe(|args| launch_in(&context, args, Vec::new()), &dir, timeout).await
        })
    }
    fn usage(&self, context: AgentContext, home: PathBuf) -> Probe<super::usage::Limit> {
        Box::pin(async move {
            super::usage::probe(
                |args| asked(&context, args),
                &home,
                super::usage::PROBE_TIMEOUT,
            )
            .await
        })
    }
    fn context(
        &self,
        context: AgentContext,
        session: &tsumugi_model::Session,
        model: Option<String>,
    ) -> ContextProbe {
        let (dir, id) = (
            session.started_dir().to_path_buf(),
            session.session_id.clone(),
        );
        Box::pin(async move {
            if id.is_empty() {
                return None;
            }
            super::context::probe(
                |args| asked(&context, args),
                &dir,
                &id,
                model.as_deref(),
                super::context::PROBE_TIMEOUT,
            )
            .await
        })
    }
    fn transcript(
        &self,
        context: &AgentContext,
        home: &Path,
        session: &tsumugi_model::Session,
    ) -> Option<Box<dyn ConversationReader>> {
        let path =
            super::places::transcript(context, home, session.started_dir(), &session.session_id);
        Some(Box::new(ClaudeConversation(
            super::transcript::Transcript::new(path, session.started_dir(), home.to_path_buf()),
        )))
    }
    fn work_behind(
        &self,
        context: &AgentContext,
        home: &Path,
        session: &tsumugi_model::Session,
    ) -> Option<Box<dyn WorkBehind>> {
        let path =
            super::places::transcript(context, home, session.started_dir(), &session.session_id);
        Some(Box::new(super::subagents::Behind::new(&path)))
    }
    fn list_sessions(&self, context: AgentContext) -> Listing {
        Box::pin(async move {
            super::list_sessions(|args| asked(&context, args))
                .await
                .map_err(|e| e.to_string())
        })
    }
    fn follow(
        &self,
        own: &mut [tsumugi_model::Session],
        listed: Vec<tsumugi_model::Running>,
    ) -> Vec<(u128, Learned)> {
        crate::follow(Agent::Claude, own, listed)
    }
    fn resume_args(&self, context: &AgentContext, conversation: &str) -> Option<Vec<String>> {
        Some(super::resume_args(
            conversation,
            &options(&context.claude()),
        ))
    }
    fn fork_args(&self, context: &AgentContext, conversation: &str) -> Option<crate::Fork> {
        let copy = super::new_session_id();
        let mut args = super::resume_args(conversation, &options(&context.claude()));
        args.extend(["--fork-session".into(), "--session-id".into(), copy.clone()]);
        Some(crate::Fork {
            args,
            conversation: copy,
        })
    }
    fn preview(&self, past: &tsumugi_model::Past) -> Option<tsumugi_model::Preview> {
        super::past::preview(past.log.as_deref()?)
    }
    fn search(
        &self,
        past: &tsumugi_model::Past,
        words: &crate::Words,
    ) -> Option<(tsumugi_model::Turn, usize)> {
        crate::search::read(past.log.as_deref()?, words, super::past::turn)
    }
    fn past(
        &self,
        context: &AgentContext,
        home: &Path,
        dir: Option<&Path>,
    ) -> Vec<tsumugi_model::Past> {
        crate::kept_in(
            context,
            super::past::read(&super::places::projects(context, home), dir),
        )
    }
    fn conversation(&self) -> String {
        super::new_session_id()
    }
    fn start_args(
        &self,
        context: &AgentContext,
        name: &str,
        conversation: &str,
        prompt: &str,
    ) -> Vec<String> {
        let options = options(&context.claude());
        super::start_args(name, conversation, &options, prompt)
    }
    fn integration_args(&self, program: &Path, state: &Path) -> Vec<String> {
        super::plugin::args(program, &state.join("plugin"), false)
    }
    fn integration_args_for(
        &self,
        context: &AgentContext,
        program: &Path,
        state: &Path,
    ) -> Vec<String> {
        // Kept apart from the plugin of a release that does not know the
        // event, as sessions of both may run at once.
        match super::version::runs_stop_failure(context) {
            true => super::plugin::args(program, &state.join("plugin-stop-failure"), true),
            false => self.integration_args(program, state),
        }
    }
    fn environment(&self) -> Vec<(String, String)> {
        super::ENV
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }
    fn history(&self, context: &AgentContext, home: &Path, project: &Path) -> Vec<String> {
        super::history::read(context, home, project)
    }
    fn rename_command(&self, name: &str) -> Option<String> {
        Some(format!("/rename {name}"))
    }
}

struct ClaudeConversation(super::transcript::Transcript);

#[cfg(test)]
mod reply_boundary_tests {
    use super::*;
    use crate::testing::append;
    use serde_json::{Value, json};
    use tsumugi_model::conversation::reply::awaits_reply;

    fn reader(dir: &Path) -> (ClaudeConversation, PathBuf) {
        let path = dir.join("conversation.jsonl");
        let conv = ClaudeConversation(super::super::transcript::Transcript::new(&path, dir, dir));
        (conv, path)
    }

    fn write_lines(path: &Path, lines: &[Value]) {
        for line in lines {
            append(path, &format!("{line}\n"));
        }
    }

    fn judged(reader: &mut ClaudeConversation) -> bool {
        reader.read();
        let messages = reader.messages();
        let start = reader.turn_start().min(messages.len());
        awaits_reply(&messages[start..])
    }

    fn user(text: &str) -> Value {
        json!({"type": "user", "message": {"role": "user", "content": text}})
    }

    fn assistant_call(id: &str, name: &str) -> Value {
        json!({
            "type": "assistant",
            "message": {
                "role": "assistant",
                "stop_reason": "tool_use",
                "content": [{"type": "tool_use", "id": id, "name": name, "input": {}}]
            }
        })
    }

    fn tool_result(id: &str, text: &str) -> Value {
        json!({
            "type": "user",
            "message": {
                "role": "user",
                "content": [{"type": "tool_result", "tool_use_id": id, "content": text}]
            }
        })
    }

    fn assistant_end(text: &str) -> Value {
        json!({
            "type": "assistant",
            "message": {
                "role": "assistant",
                "stop_reason": "end_turn",
                "content": [{"type": "text", "text": text}]
            }
        })
    }

    fn turn_duration() -> Value {
        json!({"type": "system", "subtype": "turn_duration", "isMeta": false})
    }

    fn channel(body: &str) -> Value {
        json!({
            "type": "user",
            "isMeta": true,
            "origin": {"kind": "channel", "server": "tsumugi"},
            "message": {
                "role": "user",
                "content": format!("<channel source=\"tsumugi\" message_id=\"m1\" from=\"s1\">{body}</channel>")
            }
        })
    }

    #[test]
    fn incoming_envelopes() {
        crate::links::check_incoming(|raw| {
            let root = tempfile::tempdir().unwrap();
            let (mut r, path) = reader(root.path());
            let result = json!({"message":{"id":"m1","content":raw}});
            write_lines(
                &path,
                &[
                    channel(raw),
                    user(&format!(
                        "<task-notification><result>{result}</result></task-notification>"
                    )),
                    channel(raw),
                ],
            );
            r.read();
            r.messages()
        });
    }

    #[test]
    fn incoming_task_without_an_id_only_matches_the_adjacent_channel() {
        let root = tempfile::tempdir().unwrap();
        let (mut r, path) = reader(root.path());
        let raw = "[schedule]\ndaily";
        let task = user(&format!(
            "<task-notification><result>{raw}</result></task-notification>"
        ));
        write_lines(
            &path,
            &[task.clone(), channel(raw), assistant_end("done"), task],
        );
        r.read();
        let ms = r.messages();
        assert_eq!(ms.iter().filter(|m| m.incoming.is_some()).count(), 2);
        assert!(ms[0].incoming.is_some());
        assert!(ms[2].incoming.is_some());
    }

    #[test]
    fn incoming_stop_hook_keeps_the_message_without_the_hook_command() {
        crate::links::check_incoming(|raw| {
            let root = tempfile::tempdir().unwrap();
            let (mut r, path) = reader(root.path());
            write_lines(
                &path,
                &[
                    json!({"type":"user","isMeta":true,"message":{"content":format!("Stop hook feedback:\n[/bin/tsumugi mcp hook]: {raw}")}}),
                ],
            );
            r.read();
            r.messages()
        });
    }

    #[test]
    fn a_channel_turn_after_await_reply_judges_only_the_new_turn_once_it_answers_and_hides_meta() {
        let dir = tempfile::tempdir().unwrap();
        let (mut r, path) = reader(dir.path());
        write_lines(
            &path,
            &[
                user("Start"),
                assistant_call("c1", "mcp__tsumugi__await_reply"),
                tool_result("c1", "Noted"),
                assistant_end("Tell me which option to take."),
                json!({"type": "system", "subtype": "stop_hook_summary"}),
                turn_duration(),
            ],
        );
        assert!(judged(&mut r));

        // A boundary with nothing after it keeps the finished turn's wait.
        write_lines(
            &path,
            &[channel(
                "[schedule]\nheld_start_started\n\"worker\" has started",
            )],
        );
        assert!(judged(&mut r));

        // Once the notification turn reports without asking, the earlier wait clears.
        write_lines(
            &path,
            &[
                assistant_end("The held worker started and completed."),
                turn_duration(),
            ],
        );
        assert!(!judged(&mut r));

        // Two notification turns in a row: the next asks again, and the third settles it.
        write_lines(
            &path,
            &[channel(
                "[message] from worker (w1) working in /w:\nworker_done\noutcome: failed\nsummary: conflict",
            )],
        );
        assert!(!judged(&mut r));
        write_lines(
            &path,
            &[
                assistant_end("The worker hit a conflict. Should I rebase?"),
                turn_duration(),
            ],
        );
        assert!(judged(&mut r));

        write_lines(
            &path,
            &[channel(
                "[message] from worker (w1) working in /w:\nresolved",
            )],
        );
        assert!(judged(&mut r));
        write_lines(
            &path,
            &[assistant_end("Conflict is resolved now."), turn_duration()],
        );
        assert!(!judged(&mut r));

        // A notification turn that calls await_reply itself waits again.
        write_lines(
            &path,
            &[channel(
                "[message] from peer (p1) working in /w:\ncheck config",
            )],
        );
        write_lines(
            &path,
            &[
                assistant_call("c2", "mcp__tsumugi__await_reply"),
                tool_result("c2", "Noted"),
                assistant_end("Pick staging or production."),
                turn_duration(),
            ],
        );
        assert!(judged(&mut r));

        for m in r.messages() {
            assert!(
                !m.text.contains("<channel") && !m.text.contains("[message] from "),
                "{m:?}"
            );
        }

        // Re-reading a replaced transcript resets turn_start cleanly.
        std::fs::write(
            &path,
            format!("{}\n{}\n", user("Fresh"), assistant_end("Done.")),
        )
        .unwrap();
        assert!(!judged(&mut r));
        assert_eq!(r.turn_start(), 0);
    }

    #[test]
    fn peer_task_notification_stop_hook_and_earlier_ask_opener_do_not_leak_across_turns() {
        let dir = tempfile::tempdir().unwrap();
        let (mut r, path) = reader(dir.path());
        // Words before await_reply in Turn 1 still wait, then peer turn clears it.
        write_lines(
            &path,
            &[
                user("Go"),
                json!({
                    "type": "assistant",
                    "message": {
                        "role": "assistant",
                        "stop_reason": "tool_use",
                        "content": [
                            {"type": "text", "text": "Choose A or B."},
                            {"type": "tool_use", "id": "c1", "name": "mcp__tsumugi__await_reply", "input": {}}
                        ]
                    }
                }),
                tool_result("c1", "Noted"),
                json!({"type": "assistant", "message": {"role": "assistant", "stop_reason": "end_turn", "content": []}}),
                turn_duration(),
            ],
        );
        assert!(judged(&mut r));

        write_lines(
            &path,
            &[
                json!({"type": "user", "origin": {"kind": "peer", "name": "helper"}, "message": {"role": "user", "content": "Peer update"}}),
            ],
        );
        assert!(judged(&mut r), "peer boundary alone keeps wait");
        write_lines(&path, &[assistant_end("Peer handled it."), turn_duration()]);
        assert!(!judged(&mut r));

        // Turn calls await_reply, then a task-notification turn clears it.
        write_lines(
            &path,
            &[
                user("Run background"),
                assistant_call("c2", "mcp__tsumugi__await_reply"),
                tool_result("c2", "Noted"),
                assistant_end("Waiting on you while background runs."),
                turn_duration(),
                json!({
                    "type": "user",
                    "promptSource": "system",
                    "origin": {"kind": "task-notification"},
                    "message": {"role": "user", "content": "<task-notification>\n<task-id>k1</task-id>\n<status>completed</status>\n</task-notification>"}
                }),
            ],
        );
        assert!(judged(&mut r), "task-notification notice alone keeps wait");
        write_lines(
            &path,
            &[
                assistant_end("Background task k1 finished."),
                turn_duration(),
            ],
        );
        assert!(!judged(&mut r));

        // Plain task-notification without isMeta or XML tags is also a turn boundary.
        write_lines(
            &path,
            &[
                user("Another background"),
                assistant_call("c2b", "mcp__tsumugi__await_reply"),
                tool_result("c2b", "Noted"),
                assistant_end("Waiting again."),
                turn_duration(),
                json!({
                    "type": "user",
                    "origin": {"kind": "task-notification"},
                    "message": {"role": "user", "content": "Task finished"}
                }),
            ],
        );
        assert!(judged(&mut r), "plain task-notification alone keeps wait");
        write_lines(
            &path,
            &[assistant_end("Handled task result."), turn_duration()],
        );
        assert!(!judged(&mut r));

        // Stop hook continuation after end_turn (without turn_duration) clears earlier await_reply.
        write_lines(
            &path,
            &[
                user("Ask then get held at stop"),
                assistant_call("c3", "mcp__tsumugi__await_reply"),
                tool_result("c3", "Noted"),
                assistant_end("Choose one."),
                json!({
                    "type": "user",
                    "isMeta": true,
                    "message": {"role": "user", "content": "Stop hook feedback:\n[/bin/tsumugi mcp hook]: [message] from lead (l1) working in /w:\nuse the default"}
                }),
            ],
        );
        assert!(judged(&mut r), "stop hook feedback alone keeps wait");
        write_lines(
            &path,
            &[
                assistant_end("Lead answered; used the default."),
                turn_duration(),
            ],
        );
        assert!(!judged(&mut r));

        // Earlier ask_opener does not suppress a question asked of the user in the next channel turn.
        write_lines(
            &path,
            &[
                user("Consult lead"),
                assistant_call("c4", "mcp__tsumugi__ask_opener"),
                tool_result("c4", "Sent"),
                assistant_end("Asked the lead."),
                turn_duration(),
            ],
        );
        assert!(!judged(&mut r));
        write_lines(
            &path,
            &[
                channel("[message] from lead (l1) working in /w:\nask the user directly"),
                assistant_end("Lead asked me to check with you: should we ship this?"),
                turn_duration(),
            ],
        );
        assert!(judged(&mut r));
    }

    #[test]
    fn mid_turn_meta_reminders_and_image_notes_after_await_reply_keep_the_wait() {
        let dir = tempfile::tempdir().unwrap();
        let (mut r, path) = reader(dir.path());
        write_lines(
            &path,
            &[
                user("Inspect screenshot and ask me"),
                assistant_call("c1", "mcp__tsumugi__await_reply"),
                tool_result("c1", "Noted"),
                assistant_call("c2", "Read"),
                tool_result("c2", "image bytes"),
                json!({"type": "user", "isMeta": true, "message": {"role": "user", "content": "[Image: original 1920x1080, displayed at 1000x562]"}}),
                json!({"type": "user", "isMeta": true, "message": {"role": "user", "content": "<system-reminder>Stay concise.</system-reminder>"}}),
                json!({"type": "user", "origin": {"kind": "task-notification"}, "message": {"role": "user", "content": "mid-turn task finished"}}),
                assistant_end("Pick layout A or layout B."),
                turn_duration(),
            ],
        );
        assert!(judged(&mut r));
        assert_eq!(r.turn_start(), 0);
    }
}

#[cfg(test)]
#[test]
fn a_claude_conversation_stamp_changes_when_its_transcript_grows() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("conversation.jsonl");
    let reader = ClaudeConversation(super::transcript::Transcript::new(
        &path,
        dir.path(),
        dir.path(),
    ));
    assert_eq!(reader.stamp(), None);
    crate::testing::append(&path, "{}\n");
    let first = reader.stamp().unwrap();
    assert_eq!(reader.stamp(), Some(first));
    crate::testing::append(&path, "{}\n");
    assert_ne!(reader.stamp().unwrap(), first);
}

#[test]
fn counting_claude_keeps_cost_and_queue_across_visibility_changes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("conversation.jsonl");
    let mut reader = ClaudeConversation(super::transcript::Transcript::new(
        &path,
        dir.path(),
        dir.path(),
    ));
    let say = |id: &str| {
        crate::testing::append(
            &path,
            &format!(
                "{}\n",
                serde_json::json!({
                    "type":"assistant","message":{"id":id,"model":"claude-opus-4-7",
                    "content":[{"type":"text","text":id}],"usage":{"input_tokens":10,"output_tokens":2}}
                })
            ),
        )
    };
    say("one");
    crate::testing::append(
        &path,
        "{\"type\":\"queue-operation\",\"operation\":\"enqueue\",\"content\":\"next\"}\n",
    );
    let counted = reader.refresh_stats();
    assert!(counted.estimated_cost().is_some());
    assert_eq!(reader.queued(), ["next"]);
    assert!(reader.messages().is_empty());
    reader.read();
    assert_eq!(reader.stats(), counted);
    assert_eq!(reader.messages().len(), 1);
    assert_eq!(reader.refresh_stats(), counted);
    say("two");
    let next = reader.refresh_stats();
    assert_eq!(next.tokens.unwrap().total(), 24);
    assert!(reader.messages().is_empty());
    reader.read();
    assert_eq!(reader.stats(), next);
    assert_eq!(reader.messages().len(), 2);
    assert_eq!(reader.queued(), ["next"]);
}

impl ConversationReader for ClaudeConversation {
    fn stamp(&self) -> Option<u64> {
        self.0.stamp()
    }
    fn messages(&self) -> Vec<tsumugi_model::conversation::Message> {
        self.0.messages()
    }
    fn turn_start(&self) -> usize {
        self.0.turn_start()
    }
    fn stats(&self) -> tsumugi_model::ConversationStats {
        self.0.stats()
    }
    fn refresh_stats(&mut self) -> tsumugi_model::ConversationStats {
        self.0.refresh_stats();
        self.stats()
    }
    fn pictures(&mut self) -> crate::links::Pictures {
        self.0.pictures()
    }
    fn queued(&self) -> Vec<String> {
        self.0.queued()
    }
    fn read(&mut self) -> super::links::Links {
        self.0.read(&|p: &Path| p.is_file());
        self.0.links()
    }
}

/// Claude Code's options for a session as `sessions` says, each word trimmed
/// and empty tools dropped.
fn options(sessions: &SessionOptions) -> super::Options {
    super::Options {
        model: sessions.model.trim().to_string(),
        effort: sessions.effort.trim().to_string(),
        permission_mode: sessions.permission_mode.trim().to_string(),
        disallowed_tools: sessions
            .disallowed_tools
            .iter()
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
            .collect(),
        read_only: sessions
            .read_only
            .as_ref()
            .map(|protected| super::ReadOnly::protecting(protected).writing(&sessions.writable)),
    }
}

/// What starts Claude Code with `args` to ask it something outside a console,
/// as `context` starts a session: the program, its arguments, and the
/// variables its launch adds.
pub(super) fn asked(context: &AgentContext, args: Vec<String>) -> Started {
    crate::own_login::started(&Claude, context, args, Vec::new())
}
