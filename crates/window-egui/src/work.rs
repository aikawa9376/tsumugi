//! What the core has a window do that draws nothing: asks of the work host and
//! what their answers come to, files shown by the desktop, waits.
use crate::{client::State, part::Part, sidebar::Draw};
use eframe::egui;
use std::collections::BTreeSet;
use tsumugi_core::{attach::Chosen, effect::Effect, msg::Msg};
use tsumugi_model::EnvironmentId;
use tsumugi_protocol::{Answer, Ask, TerminalHostStanding};
use tsumugi_window_shared::link::failure;

pub fn part() -> Box<dyn Part> {
    Box::new(Work {
        asked: BTreeSet::new(),
    })
}

struct Work {
    /// Environments whose sessions' daemon was asked how it stands.
    asked: BTreeSet<EnvironmentId>,
}

impl Part for Work {
    fn effect(&mut self, state: &State, effect: Effect, out: &mut Vec<Msg>) -> Option<Effect> {
        match effect {
            Effect::SetCheckpoint {
                environment,
                worktree,
                status,
            } if state.reaches(&environment) => state.ask_in(
                &environment,
                Ask::SetCheckpoint {
                    worktree,
                    comment: tsumugi_model::Set::Keep,
                    status,
                },
                refused,
            ),
            Effect::Sleep { environment, ids } if state.reaches(&environment) => {
                state.ask_in(&environment, Ask::Sleep { ids }, |answer| {
                    let result = match answer {
                        Answer::Slept { count, left } => Ok((count, left)),
                        other => Err(unexpected(other)),
                    };
                    vec![Msg::Slept { result }]
                })
            }
            Effect::SyncTask {
                environment,
                id,
                on,
            } if state.reaches(&environment) => {
                state.ask_in(&environment, Ask::SyncTask { id, on }, move |answer| {
                    vec![Msg::Notice(match answer {
                        Answer::Done if on => "The main checkouts show the task".into(),
                        Answer::Done => "The main checkouts are back where they were".into(),
                        other => unexpected(other),
                    })]
                })
            }
            Effect::PullWorktree {
                environment,
                repository,
                number,
                prompt,
            } if state.reaches(&environment) => {
                out.push(Msg::Notice(format!(
                    "Making a worktree for pull request #{number}"
                )));
                let env = environment.clone();
                state.ask_in(
                    &env,
                    Ask::PullWorktree { repository, number },
                    move |answer| match answer {
                        Answer::Worktree { path } => vec![Msg::DraftWritten {
                            environment,
                            worktree: path,
                            prompt,
                        }],
                        other => vec![Msg::Status(Some(format!(
                            "cannot make a worktree for pull request #{number}: {}",
                            unexpected(other)
                        )))],
                    },
                )
            }
            Effect::WorktreeMergeInspect { environment, path } if state.reaches(&environment) => {
                let env = environment.clone();
                state.ask_in(
                    &env,
                    Ask::MergeStanding { path: path.clone() },
                    move |answer| {
                        let result = match answer {
                            Answer::MergeStanding { standing } => Ok(standing),
                            other => Err(unexpected(other)),
                        };
                        vec![Msg::WorktreeMergeInspected {
                            environment,
                            path,
                            result,
                        }]
                    },
                )
            }
            Effect::WorktreeMerge {
                environment,
                path,
                changes,
                close_issue,
            } if state.reaches(&environment) => {
                let env = environment.clone();
                state.ask_in(
                    &env,
                    Ask::MergeWorktree {
                        path: path.clone(),
                        changes,
                        message: None,
                        close_issue,
                    },
                    move |answer| {
                        let result = match answer {
                            Answer::Merged { merged } => Ok(merged),
                            other => Err(unexpected(other)),
                        };
                        vec![Msg::WorktreeMerged {
                            environment,
                            path,
                            result,
                        }]
                    },
                )
            }
            Effect::WorktreeResolve { environment, path } if state.reaches(&environment) => state
                .ask_in(
                    &environment,
                    Ask::ResolveMerge { path: path.clone() },
                    move |answer| {
                        let result = match answer {
                            Answer::Told { text } => Ok(text),
                            other => Err(unexpected(other)),
                        };
                        vec![Msg::WorktreeResolved { path, result }]
                    },
                ),
            Effect::GenerateText {
                environment,
                worktree,
                action,
                profile,
                args,
                template,
            } if state.reaches(&environment) => {
                let env = environment.clone();
                state.ask_in(
                    &env,
                    Ask::GenerateText {
                        worktree: worktree.clone(),
                        action,
                        profile,
                        args,
                        template,
                    },
                    move |answer| {
                        let result = match answer {
                            Answer::Told { text } => Ok(text),
                            other => Err(unexpected(other)),
                        };
                        vec![Msg::GeneratedText {
                            environment,
                            worktree,
                            action,
                            result,
                        }]
                    },
                )
            }
            Effect::RestartDaemon(environment) if state.reaches(&environment) => {
                out.push(Msg::Notice("Restarting the sessions' daemon".into()));
                let env = environment.clone();
                state.ask_in(&env, Ask::RestartTerminalHost, move |answer| match answer {
                    Answer::TerminalHost { standing } => vec![
                        Msg::Notice("Restarted the sessions' daemon".into()),
                        Msg::DaemonRestarted {
                            environment,
                            note: note(&standing),
                        },
                        Msg::Relist,
                    ],
                    other => vec![Msg::Status(Some(unexpected(other))), Msg::Relist],
                })
            }
            Effect::Reveal { environment, path } if state.reaches(&environment) => {
                open(vec!["-R".into(), path], out)
            }
            // An address is the browser's part.
            Effect::Open {
                environment,
                target,
            } if state.reaches(&environment) && !target.starts_with("http") => {
                open(vec![target], out)
            }
            Effect::BrowseFiles(into) => browse(state, into),
            Effect::KeepAttachment { into, mime, data } => {
                let env = state.input_environment(into);
                state.ask_in(&env, Ask::KeepAttachment { mime, data }, move |a| {
                    kept(into, a)
                })
            }
            Effect::KeepAttachmentFiles { into, paths } => {
                let env = state.input_environment(into);
                state.background({
                    let asked: Vec<_> = paths
                        .into_iter()
                        .filter_map(|path| {
                            Some(state.link_in(&env)?.ask(Ask::KeepAttachmentFile { path }))
                        })
                        .collect();
                    async move {
                        let mut out = Vec::new();
                        // In the order they were chosen.
                        for answer in asked {
                            out.extend(kept(into, answer.await));
                        }
                        out
                    }
                })
            }
            Effect::Clone {
                environment,
                target,
                then,
            } if state.reaches(&environment) => clone(state, environment, target, then),
            Effect::StartDiffEditor { place, spot, line } => {
                let ask = tsumugi_core::content::TerminalAsk {
                    place,
                    runs: tsumugi_model::TerminalProgram::Neovim,
                    file: None,
                    opening: tsumugi_core::content::Opening::Tab,
                    focus: true,
                };
                if !state.terminals.review(&state.view, &ask, spot, line) {
                    out.push(Msg::Notice("Cannot open the editor".into()));
                }
            }
            Effect::TypeInto { tab, typing } => {
                state.terminals.type_into(&tab, typing);
            }
            Effect::ShowSession(environment, id) => out.push(Msg::ShowSession(environment, id)),
            Effect::ShowReport(environment, id) => out.push(Msg::ReportShow(environment, id)),
            Effect::Show { thing, how } => out.push(Msg::Show {
                thing,
                place: None,
                how: Some(how),
            }),
            Effect::OpenFile {
                environment,
                path,
                how,
            } => out.push(Msg::OpenFileIn(environment, path, how)),
            Effect::LapsePull { pull, after } => state.background(async move {
                tokio::time::sleep(after).await;
                vec![Msg::PullLapsed(pull)]
            }),
            Effect::SendPrompt(taken) => {
                if let Some(tsumugi_core::content::Tab::Session(env, session)) = &taken.tab {
                    state.ask_in(
                        env,
                        Ask::SubmitPrompt {
                            session: session.clone(),
                            agent: taken.agent,
                            text: taken.sent_text(),
                            images: taken.pictures(),
                            wait: None,
                        },
                        submitted,
                    );
                } else {
                    out.push(Msg::PromptWent(false));
                }
            }
            // The editor of each session keeps its own text and history.
            Effect::PromptShow(_) | Effect::PromptClose(_) | Effect::PromptSent => {}
            // The consoles take the theme's colours each frame.
            Effect::Palette(_) => {}
            other => return Some(other),
        }
        None
    }

    fn show(&mut self, _: &egui::Context, draw: &mut Draw<'_>) {
        self.asked.retain(|env| draw.state.reaches(env));
        for (environment, _) in draw.state.hosts.each() {
            if !self.asked.contains(environment) && draw.state.connected_in(environment) {
                self.asked.insert(environment.clone());
                let env = environment.clone();
                draw.state
                    .ask_in(environment, Ask::TerminalHost, move |answer| match answer {
                        Answer::TerminalHost { standing } => vec![Msg::DaemonStanding {
                            environment: env,
                            note: note(&standing),
                        }],
                        _ => vec![],
                    });
            }
        }
    }
}

fn submitted(answer: Answer) -> Vec<Msg> {
    match answer {
        Answer::Done => vec![Msg::PromptWent(true)],
        other => vec![Msg::PromptWent(false), Msg::Notice(unexpected(other))],
    }
}

/// What a failed answer says, and nothing of one that worked.
fn refused(answer: Answer) -> Vec<Msg> {
    failure(answer).map(Msg::Notice).into_iter().collect()
}

fn unexpected(answer: Answer) -> String {
    failure(answer).unwrap_or_else(|| "The work host gave an unexpected answer".into())
}

/// What the banner says of the sessions' daemon.
fn note(standing: &TerminalHostStanding) -> Option<String> {
    match standing {
        TerminalHostStanding::Old { build: Some(said) } => Some(format!(
            "It runs tsumugi {said}, which this window cannot speak with."
        )),
        TerminalHostStanding::Old { build: None } => {
            Some("It runs a build of tsumugi too old to say which.".into())
        }
        TerminalHostStanding::Absent | TerminalHostStanding::Works => None,
    }
}

/// Hands `args` to the desktop, as `open` of a Mac takes them.
fn open(args: Vec<String>, out: &mut Vec<Msg>) {
    let args: Vec<std::ffi::OsString> = args.into_iter().map(Into::into).collect();
    let Some(mut command) = tsumugi_sys::desktop::open_command(&args) else {
        return;
    };
    match command.stdin(std::process::Stdio::null()).spawn() {
        Ok(mut child) => {
            std::thread::spawn(move || child.wait());
        }
        Err(e) => out.push(Msg::Notice(format!("Cannot open it: {e}"))),
    }
}

/// Attaches what the work host kept of a form's file.
fn kept(into: tsumugi_core::attach::Input, answer: Answer) -> Vec<Msg> {
    match answer {
        Answer::Kept { path } => vec![Msg::Attach {
            into,
            paths: vec![path],
        }],
        other => refused(other),
    }
}

/// Asks the desktop for files, and tells which were chosen.
fn browse(state: &State, into: tsumugi_core::attach::Input) {
    state.background(async move {
        let chosen = rfd::AsyncFileDialog::new()
            .set_title("Attach files")
            .pick_files()
            .await;
        let (mut files, mut out) = (Vec::new(), Vec::new());
        for handle in chosen.unwrap_or_default() {
            let path = handle.path().to_path_buf();
            match std::fs::metadata(&path) {
                Ok(meta) if meta.is_file() => files.push(Chosen::sized(path, meta.len())),
                Ok(_) => out.push(Msg::Notice(format!("{} is not a file", path.display()))),
                Err(e) => out.push(Msg::Notice(format!("Cannot read {}: {e}", path.display()))),
            }
        }
        if !files.is_empty() {
            out.push(Msg::FilesChosen { into, files });
        }
        out
    });
}

/// Clones `target` in a terminal of its own, which shows what goes wrong,
/// and tells once the repository is there.
fn clone(
    state: &State,
    environment: EnvironmentId,
    target: tsumugi_model::CloneTarget,
    then: tsumugi_core::picker::Then,
) {
    let Some(link) = state.link_in(&environment).cloned() else {
        return;
    };
    let (runs, running) = tokio::sync::oneshot::channel();
    let env = environment.clone();
    let asked = Ask::Clone {
        typed: target.typed.clone(),
        cols: 100,
        rows: 30,
    };
    state.ask_in(&environment, asked, move |answer| {
        if let Answer::Terminal { terminal } = &answer {
            let _ = runs.send(terminal.id);
        }
        crate::terminal::started(env, false, answer)
    });
    state.background(async move {
        let Ok(after) = running.await else {
            return vec![];
        };
        let path = target.path;
        match link.ask(Ask::Cloned { path, after }).await {
            Answer::Cloned { dir: Some(dir) } => vec![Msg::Cloned {
                environment,
                dir,
                then,
            }],
            _ => vec![],
        }
    });
}

#[test]
fn composed_prompt_requires_host_acknowledgement() {
    assert!(matches!(
        submitted(Answer::Done).as_slice(),
        [Msg::PromptWent(true)]
    ));
    assert!(matches!(
        submitted(Answer::Failed {
            text: "offline".into()
        })
        .as_slice(),
        [Msg::PromptWent(false), Msg::Notice(_)]
    ));
}
