//! Daily desktop actions shared by the panes.
use crate::conversation::attachments;
use crate::{chrome, client::State, part::Part, sidebar::Draw};
use eframe::egui;
use std::{fs, path::PathBuf};
use tsumugi_core::{effect::Effect, msg::Msg, overlay::context_menu::Target, tree::Organize};
use tsumugi_protocol::{Answer, Ask, Request};
use tsumugi_window_shared::layout::{Kept, Layout};

mod alerts;
#[cfg(test)]
mod tests;

#[derive(Default)]
struct Stage {
    close: bool,
    layout: Option<Layout>,
    restored: bool,
    alerts: alerts::Alerts,
    plus: Option<egui::Pos2>,
    anchor: Option<egui::Pos2>,
}

fn path(name: &str) -> PathBuf {
    crate::kept(name, &format!("egui/{name}"))
}
fn save(name: &str, data: String, out: &mut Vec<Msg>) {
    let file = path(name);
    if let Err(error) =
        fs::create_dir_all(file.parent().unwrap()).and_then(|_| fs::write(&file, data))
    {
        out.push(Msg::Notice(format!(
            "Cannot save {}: {error}",
            file.display()
        )));
    }
}
fn restore_tree(bytes: &[u8]) -> Option<Msg> {
    Organize::from_json(bytes).ok().map(Msg::OrganizeRestored)
}

fn anchor() -> egui::Id {
    egui::Id::unique("selected tree row")
}
pub fn selected(ui: &egui::Ui, rect: egui::Rect) {
    ui.data_mut(|d| d.insert_temp(anchor(), rect.left_bottom() + egui::vec2(32., 0.)));
}

impl Part for Stage {
    fn effect(&mut self, state: &State, effect: Effect, out: &mut Vec<Msg>) -> Option<Effect> {
        match effect {
            Effect::SwitchBranch {
                environment,
                worktree,
                to,
            } => {
                let name = to.name();
                if !state.connected_in(&environment) {
                    out.push(Msg::BranchSwitched {
                        to: name,
                        result: Err("Host unavailable".into()),
                    });
                } else {
                    state.ask_in(
                        &environment,
                        Ask::SwitchBranch { worktree, to },
                        move |answer| vec![switched(name, answer)],
                    );
                }
            }
            Effect::OpenLogin {
                environment,
                profile,
            } => {
                if let Err(text) =
                    tsumugi_window_shared::logins::login_terminal(state.is_remote(&environment))
                {
                    out.push(Msg::Notice(format!(
                        "cannot open the login terminal: {text}"
                    )));
                } else {
                    let env = environment.clone();
                    let logins = state.logins.clone();
                    state.ask_in(
                        &env,
                        Ask::OpenLogin {
                            profile: profile.clone(),
                            cols: 100,
                            rows: 30,
                        },
                        move |answer| {
                            logins.opened(&environment, &profile, &answer);
                            crate::terminal::started(environment, false, answer)
                        },
                    );
                }
            }
            Effect::SetTerminalFloating {
                environment,
                id,
                floating,
            } => {
                state.ask_in(
                    &environment.clone(),
                    Ask::SetTerminalFloating { id, floating },
                    move |answer| match answer {
                        Answer::Done => vec![Msg::TerminalMoved {
                            environment,
                            id,
                            floating,
                        }],
                        other => vec![Msg::Notice(
                            tsumugi_window_shared::link::failure(other)
                                .unwrap_or_else(|| "Cannot move the shell".into()),
                        )],
                    },
                );
            }
            Effect::StartFloating { environment } => {
                crate::terminal::start_floating(state, environment, out)
            }
            Effect::FloatingKey(_) | Effect::FloatingText { .. } => {
                if let Some(p) = tsumugi_core::floating::shown(&state.view)
                    .and_then(|t| state.terminals.floating_input_pane(&t))
                {
                    match effect {
                        Effect::FloatingKey(k) => {
                            p.key(&k);
                        }
                        Effect::FloatingText { text, pasted } => {
                            if pasted {
                                p.paste(&text)
                            } else {
                                p.type_text(&text)
                            }
                        }
                        _ => unreachable!(),
                    }
                }
            }
            Effect::NewBotChat {
                environment,
                id,
                name,
                force,
            } if state.reaches(&environment) => {
                let env = environment.clone();
                state.ask_in(
                    &env,
                    Ask::OpenBotChat {
                        id: id.clone(),
                        fresh: true,
                        force,
                    },
                    move |ans| chat(environment, id, name, ans),
                )
            }
            Effect::SessionDismissReplyWait { environment, id } if state.reaches(&environment) => {
                state.ask_in(&environment, Ask::DismissReplyWait { session: id }, |ans| {
                    tsumugi_window_shared::link::failure(ans)
                        .map(Msg::Notice)
                        .into_iter()
                        .collect()
                })
            }
            Effect::CloseWindow => self.close = true,
            Effect::OpenWindow => {
                if let Err(e) = another() {
                    out.push(Msg::Notice(format!("Cannot open another window: {e}")));
                }
            }
            Effect::KeepLayout(layout) => self.layout = Some(layout),
            Effect::EndShell { environment, id } if state.reaches(&environment) => {
                if let Some(link) = state.link_in(&environment) {
                    link.send(Request::EndTerminal { id });
                    state.terminals.close(&tsumugi_core::content::Tab::Terminal(
                        environment.clone(),
                        id,
                    ));
                    out.push(Msg::ShellClosed { environment, id });
                }
            }
            Effect::AppendQueued(tab, text) => state.editors.append_queued(&tab, &text),
            Effect::TakeQueued(tab, item) => {
                let tsumugi_core::content::Tab::Session(env, session) = tab.clone() else {
                    return None;
                };
                let finish = move |answer| {
                    let mut messages = vec![Msg::QueuedNowAnswered {
                        tab: tab.clone(),
                        failed: None,
                    }];
                    match answer {
                        Answer::QueuedTaken { .. } => {}
                        other => {
                            messages.push(Msg::Notice(tsumugi_window_shared::link::refusal(other)))
                        }
                    }
                    messages
                };
                if state.connected_in(&env) {
                    state.ask_in(&env, Ask::TakeQueued { session, item }, finish);
                } else {
                    out.extend(finish(Answer::Failed {
                        text: "Host unavailable".into(),
                    }));
                }
            }
            Effect::SideChat(tab, item) => state.editors.side(state, tab, item, out),
            Effect::SendQueuedNow {
                tab,
                session,
                agent,
            } => {
                if !state.connected_in(tab.environment()) {
                    out.push(Msg::QueuedNowAnswered {
                        tab,
                        failed: Some("Host unavailable".into()),
                    });
                } else {
                    let env = tab.environment().clone();
                    state.ask_in(&env, Ask::SendQueuedNow { session, agent }, move |answer| {
                        vec![Msg::QueuedNowAnswered {
                            tab,
                            failed: tsumugi_window_shared::link::failure(answer),
                        }]
                    });
                }
            }
            Effect::OpenAttachMenu(input) => chrome::menu::open(
                self.plus.or(self.anchor).unwrap_or_default(),
                Target::Attach(input),
                out,
            ),
            Effect::PromptAttach { tab, paths } => state.editors.attach(tab, paths),
            Effect::RemoveImage(path) => state.editors.remove(state.view.content.active(), &path),
            Effect::KeepImage { mime, data } => {
                attachments::keep(state, [Ask::KeepImage { mime, data }])
            }
            Effect::KeepImageFiles(paths) => attachments::keep(
                state,
                paths.into_iter().map(|path| Ask::KeepImageFile { path }),
            ),
            Effect::TakeSuggestion {
                ref key,
                ref tab,
                no_images,
                hands_back,
                ..
            } => {
                use tsumugi_core::prompt::tab::{PromptTab, TabGoes};
                let tab = tab.as_ref()?;

                let route = PromptTab {
                    session: matches!(tab, tsumugi_core::content::Tab::Session(env, _) if state.reaches(env))
                        && !tsumugi_core::content::runs_nothing(&state.view.hosts, tab),
                    empty: no_images && state.editors.empty(tab),
                    hands_back,
                };
                let goes = route.goes();
                let pane = state.terminals.live(tab);
                let before = pane.as_ref().map(|pane| pane.screen());
                if goes == TabGoes::Neovim || !state.terminals.prompt_key(tab, key) {
                    return Some(effect);
                }
                out.push(Msg::InputMayHold(tab.clone()));
                // What the agent suggested is in its input once it repaints.
                if goes == TabGoes::SessionThenBack
                    && let (Some(pane), Some(before)) = (pane, before)
                {
                    state.background(async move {
                        pane.repainted(&before).await;
                        vec![Msg::AskInput]
                    });
                }
            }
            Effect::NotifyWaiting(told) | Effect::NotifyNotices(told) => {
                self.alerts.pending.extend(told)
            }
            Effect::KeepReads(reads) => save("notice-reads.json", reads.to_json(), out),
            Effect::KeepMutes(mutes) => save("notice-mutes.json", mutes.to_json(), out),
            Effect::OpenTreeMenu(row) => chrome::menu::open_for(
                state,
                self.anchor.unwrap_or(egui::pos2(32., 96.)),
                Target::Row(row),
                out,
            ),
            Effect::KeepOrganize(tree) => save("tree-organize.json", tree.to_json(), out),
            other => return Some(other),
        }
        None
    }
    /// A window out of sight is the one that has to tell.
    fn work(&mut self, ctx: &egui::Context, draw: &mut Draw<'_>) {
        self.alerts.send(ctx, draw.state);
    }
    fn show(&mut self, ctx: &egui::Context, draw: &mut Draw<'_>) {
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        attachments::receive(ctx, draw);
        if std::mem::take(&mut self.close) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if let Some(layout) = self.layout.take() {
            layout.save(&path("layout.json"));
        }
        crate::terminal::panel(ctx, draw);
        self.plus = ctx
            .data(|d| d.get_temp(attachments::anchor()))
            .or_else(|| ctx.pointer_latest_pos());
        self.anchor = ctx.data(|d| d.get_temp(anchor()));
        if !std::mem::replace(&mut self.restored, true) {
            draw.out
                .push(Msg::PanelsKept(Layout::load(&path("layout.json"))));
            draw.out.extend(
                fs::read(path("notice-reads.json"))
                    .ok()
                    .and_then(|b| tsumugi_core::notices::Reads::from_json(&b).ok())
                    .map(Msg::ReadsRestored),
            );
            draw.out.extend(
                fs::read(path("notice-mutes.json"))
                    .ok()
                    .and_then(|b| tsumugi_core::notices::Mutes::from_json(&b).ok())
                    .map(Msg::MutesRestored),
            );
            draw.out.extend(
                fs::read(path("tree-organize.json"))
                    .ok()
                    .and_then(|bytes| restore_tree(&bytes)),
            );
        }
    }
}

pub fn part() -> Box<dyn Part> {
    Box::<Stage>::default()
}

fn another() -> std::io::Result<()> {
    let mut command = std::process::Command::new(tsumugi_sys::process::itself()?);
    if crate::DESKTOP.get().is_some() {
        command.args([
            "--instance",
            &tsumugi_model::paths::instance(),
            "--new-window",
        ]);
    }
    let mut child = command.stdin(std::process::Stdio::null()).spawn()?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

fn chat(
    environment: tsumugi_model::EnvironmentId,
    id: String,
    name: String,
    answer: Answer,
) -> Vec<Msg> {
    match answer {
        Answer::Done => vec![],
        Answer::BotChatReserved => vec![Msg::Notice(format!(
            "{name}'s Home Chat is in a turn; it switches to a new Home Chat when this turn ends"
        ))],
        Answer::BotChatWaits { what } => vec![Msg::Confirm(Box::new(
            tsumugi_core::overlay::confirm::Ask::NewBotChat {
                environment,
                id,
                name,
                what,
            },
        ))],
        other => vec![Msg::Notice(format!(
            "Could not open a new Home Chat for {name}: {}. Try New Home Chat again.",
            tsumugi_window_shared::link::failure(other)
                .unwrap_or_else(|| "Unexpected host answer".into())
        ))],
    }
}

fn switched(to: String, answer: Answer) -> Msg {
    let result = match answer {
        Answer::Done => Ok(()),
        other => Err(tsumugi_window_shared::link::failure(other)
            .unwrap_or_else(|| "Unexpected host answer".into())),
    };
    Msg::BranchSwitched { to, result }
}
