//! Starting sessions and shells with a pane of their own, so their program
//! starts in the theme's colours: a shell or a Neovim asked for, a session
//! from a draft's first prompt, a conversation an agent kept continued. The
//! work host starts each with its program held; the window attaches, tells
//! it the theme's colours, and has the host let the program go.

use std::path::PathBuf;
use std::sync::Arc;

use dioxus::prelude::*;
use tsumugi_core::content::{Area, Tab, TerminalAsk, file_name, fresh_name, label_from};
use tsumugi_core::msg::Msg;
use tsumugi_core::prompt::send::Start;
use tsumugi_protocol::{Answer, Ask, HostPath, Request, SessionStart, TerminalStart};
use tsumugi_term::{Pane, Size};

use super::tell_live;
use crate::bridge::AppCtx;
use crate::console::Hub;
use crate::nav::Item;
use crate::shell::Ui;
use tsumugi_model::EnvironmentId;
use tsumugi_model::daemon as sessions;

/// Run `fut` to its end whatever happens to the component that asked for it.
/// A plain `spawn` belongs to the component whose handler is running, and
/// goes with it: the bot sheet closes the moment its "Sign in" is pressed,
/// which dropped the start of the terminal before the tab was shown.
fn detached(fut: impl Future<Output = ()> + 'static) {
    dioxus::core::spawn_forever(fut);
}

/// This program, as a session should call it to reach the window.
pub(crate) fn tsumugi_program() -> PathBuf {
    tsumugi_sys::process::executable().unwrap_or_else(|_| "tsumugi".into())
}

/// Attach to the session `id`, which the host started with its program
/// held, as `tab` shows it at `size`, so it is told the theme's colours;
/// then have the host let the program go.
async fn attach_held(
    app: AppCtx,
    hub: &Hub,
    id: u128,
    tab: Tab,
    size: Size,
) -> tsumugi_term::Result<()> {
    let palette = hub.palette.peek().clone();
    let wake = hub.wake.clone();
    let woken = tab.clone();
    let pane = Pane::attach(
        &hub.daemon(tab.environment()),
        id,
        size,
        &palette,
        move || {
            let _ = wake.send(woken.clone());
        },
    )
    .await;
    // The colours are told before the program goes; whatever came of the
    // attach, it is not left waiting for a window that cannot show it.
    let fenced = match &pane {
        Ok(pane) => pane.fenced().await,
        Err(_) => Ok(()),
    };
    app.tell_host_in(tab.environment(), Request::Release { id });
    let pane = pane?;
    fenced?;
    // A theme chosen while the session was being started passed it by.
    let now = hub.palette.peek().clone();
    if now != palette {
        pane.set_palette(&now);
    }
    hub.panes.borrow_mut().insert(tab, Arc::new(pane));
    tell_live(app, hub);
    Ok(())
}

impl Ui {
    /// Start the session `start` asks for in `environment`, and attach to
    /// it: its id, or why it could not start, or why its pane could not
    /// attach as `failed` words it.
    async fn start_session(
        &self,
        environment: &EnvironmentId,
        start: SessionStart,
        failed: impl FnOnce(tsumugi_term::Error) -> String,
    ) -> Result<String, String> {
        let size = Size::new(start.cols, start.rows);
        let id = match self
            .app
            .ask_in(environment, Ask::StartSession(Box::new(start)))
            .await
        {
            Answer::Session { id } => id,
            Answer::Failed { text } => return Err(text),
            answer => return Err(format!("the work host answered {answer:?}")),
        };
        let Some(terminal) = sessions::id_of(&id) else {
            return Err(format!("the work host started no session it names: {id}"));
        };
        let tab = Tab::Session(environment.clone(), id.clone());
        attach_held(self.app, &self.hub, terminal, tab, size)
            .await
            .map_err(failed)?;
        Ok(id)
    }

    /// Start a shell or a Neovim as asked, on the host of the environment
    /// its place is in, named apart from those in its worktree, and show it
    /// where it was asked for.
    pub(crate) fn start_terminal(&self, ask: TerminalAsk) {
        self.start_terminal_review(ask, None);
    }

    pub(crate) fn start_terminal_review(
        &self,
        ask: TerminalAsk,
        diff: Option<(tsumugi_model::repository::Spot, Option<u32>)>,
    ) {
        self.start_terminal_as(ask, diff, None);
    }

    /// Run the saved command `script`, named `label`, in a command terminal
    /// in the place asked, without taking the keys; its tab opens behind the
    /// one shown when `behind`, or else is shown.
    pub(crate) fn run_saved_command(
        &self,
        place: tsumugi_core::tree::Place,
        label: String,
        script: String,
        behind: bool,
    ) {
        self.start_terminal_as(
            TerminalAsk {
                place,
                runs: tsumugi_model::TerminalProgram::Command,
                file: None,
                opening: tsumugi_core::content::Opening::Tab,
                line: None,
                col: None,
                focus: false,
            },
            None,
            Some((label, script, behind)),
        );
    }

    fn start_terminal_as(
        &self,
        ask: TerminalAsk,
        diff: Option<(tsumugi_model::repository::Spot, Option<u32>)>,
        command: Option<(String, String, bool)>,
    ) {
        let app = self.app;
        let TerminalAsk {
            place: p,
            runs,
            file,
            opening,
            focus: take_keys,
            ..
        } = ask;
        let environment = p.environment.clone();
        let names: Vec<String> = {
            let hosts = app.hosts.peek();
            tsumugi_core::tree::terminals(hosts.work(&environment))
                .iter()
                .filter(|s| s.cwd == p.worktree)
                .map(|s| s.name.clone())
                .collect()
        };
        let taken: Vec<&str> = names.iter().map(String::as_str).collect();
        let behind = command.as_ref().is_some_and(|(_, _, behind)| *behind);
        let (base, script) = match (&file, runs, command) {
            (_, _, Some((label, script, _))) => (label, Some(script)),
            (Some(f), ..) => (file_name(f), None),
            (None, runs, None) => (tsumugi_model::base_name(runs, &[]), None),
        };
        let name = fresh_name(&base, &taken);
        let size = *self.local.console_size.peek();
        let start = TerminalStart {
            name,
            cwd: HostPath::local(&p.worktree),
            program: runs,
            script,
            file,
            line: diff.as_ref().and_then(|(_, line)| *line),
            diff: diff.map(|(spot, _)| spot),
            floating: false,
            cols: size.cols,
            rows: size.rows,
        };
        let hub = self.hub.clone();
        detached(async move {
            let asked = app.ask_in(&environment, Ask::StartTerminal(Box::new(start)));
            let terminal = match asked.await {
                Answer::Terminal { terminal } => terminal,
                Answer::Failed { text } => {
                    app.status(Some(format!("cannot start {base}: {text}")));
                    app.dispatch(Msg::TerminalFailed { opening });
                    return;
                }
                answer => {
                    app.status(Some(format!("cannot start {base}: {answer:?}")));
                    app.dispatch(Msg::TerminalFailed { opening });
                    return;
                }
            };
            let id = terminal.id;
            let tab = Tab::Terminal(environment.clone(), id);
            if let Err(e) = attach_held(app, &hub, id, tab.clone(), size).await {
                app.status(Some(format!("cannot start {base}: {e}")));
                app.dispatch(Msg::TerminalFailed { opening });
                return;
            }
            app.dispatch(Msg::TerminalOpened {
                environment,
                terminal,
            });
            if behind {
                app.dispatch(Msg::OpenBehind(tab));
                return;
            }
            app.dispatch(Msg::Show {
                thing: tab,
                place: Some(p),
                how: Some(opening),
            });
            if take_keys {
                app.dispatch(Msg::Focus(Area::Console));
            }
        });
    }

    /// Start a shell for the floating terminal of `environment`, where that
    /// host's settings say, and attach to it without showing it anywhere
    /// else or moving the keys.
    pub(crate) fn start_floating(&self, environment: EnvironmentId) {
        let (app, hub) = (self.app, self.hub.clone());
        let size = *self.local.console_size.peek();
        let start = TerminalStart {
            name: "floating".into(),
            floating: true,
            cols: size.cols,
            rows: size.rows,
            ..TerminalStart::default()
        };
        spawn(async move {
            let failed = |text: String| {
                app.status(Some(format!("cannot start the floating terminal: {text}")));
                app.dispatch(Msg::FloatingFailed {
                    environment: environment.clone(),
                });
            };
            let terminal = match app
                .ask_in(&environment, Ask::StartTerminal(Box::new(start)))
                .await
            {
                Answer::Terminal { terminal } => terminal,
                Answer::Failed { text } => return failed(text),
                answer => return failed(format!("{answer:?}")),
            };
            let id = terminal.id;
            let tab = Tab::Terminal(environment.clone(), id);
            if let Err(e) = attach_held(app, &hub, id, tab, size).await {
                return failed(e.to_string());
            }
            app.dispatch(Msg::TerminalOpened {
                environment: environment.clone(),
                terminal,
            });
            app.dispatch(Msg::FloatingStarted { environment, id });
        });
    }

    /// Open a terminal that runs the CLI's own login where `environment`
    /// runs `profile`, shown with the keys, for the user to log in there;
    /// whether it is logged in is asked again once it ends. One on a work
    /// machine is logged in to there instead.
    pub(crate) fn open_login(
        &self,
        environment: EnvironmentId,
        profile: tsumugi_model::profile::ProfileId,
    ) {
        let (app, hub) = (self.app, self.hub.clone());
        if let Err(text) =
            crate::logins::login_terminal(app.remote_status_of(&environment).is_some())
        {
            app.status(Some(format!("cannot open the login terminal: {text}")));
            return;
        }
        let size = *self.local.console_size.peek();
        spawn(async move {
            let asked = Ask::OpenLogin {
                profile: profile.clone(),
                cols: size.cols,
                rows: size.rows,
            };
            let terminal = match app.ask_in(&environment, asked).await {
                Answer::Terminal { terminal } => terminal,
                Answer::Failed { text } => {
                    app.status(Some(format!("cannot open the login terminal: {text}")));
                    return;
                }
                answer => {
                    app.status(Some(format!("cannot open the login terminal: {answer:?}")));
                    return;
                }
            };
            let id = terminal.id;
            crate::logins::ask(app, environment.clone(), profile, Some(id));
            let tab = Tab::Terminal(environment.clone(), id);
            if let Err(e) = attach_held(app, &hub, id, tab.clone(), size).await {
                app.status(Some(format!("cannot open the login terminal: {e}")));
                return;
            }
            app.dispatch(Msg::TerminalOpened {
                environment,
                terminal,
            });
            app.dispatch(Msg::Show {
                thing: tab,
                place: None,
                how: None,
            });
            app.dispatch(Msg::Focus(Area::Console));
        });
    }

    /// Clone `target` with ghq where `environment` runs, in a terminal shown
    /// with the keys for the user to answer what the clone asks; once it
    /// ends having cloned it, the repository's directory is taken for
    /// `then`. A clone that fails leaves its terminal showing why.
    pub(crate) fn clone_repository(
        &self,
        environment: EnvironmentId,
        target: tsumugi_model::CloneTarget,
        then: tsumugi_core::picker::Then,
    ) {
        let (app, hub) = (self.app, self.hub.clone());
        let size = *self.local.console_size.peek();
        spawn(async move {
            let cannot = |text: String| format!("cannot clone {}: {text}", target.path);
            let asked = Ask::Clone {
                typed: target.typed.clone(),
                cols: size.cols,
                rows: size.rows,
            };
            let terminal = match app.ask_in(&environment, asked).await {
                Answer::Terminal { terminal } => terminal,
                Answer::Failed { text } => {
                    app.status(Some(cannot(text)));
                    return;
                }
                answer => {
                    app.status(Some(cannot(format!("{answer:?}"))));
                    return;
                }
            };
            let id = terminal.id;
            let tab = Tab::Terminal(environment.clone(), id);
            if let Err(e) = attach_held(app, &hub, id, tab.clone(), size).await {
                app.status(Some(cannot(e.to_string())));
                return;
            }
            app.dispatch(Msg::TerminalOpened {
                environment: environment.clone(),
                terminal,
            });
            app.dispatch(Msg::Show {
                thing: tab,
                place: None,
                how: None,
            });
            app.dispatch(Msg::Focus(Area::Console));
            let asked = Ask::Cloned {
                path: target.path.clone(),
                after: id,
            };
            if let Answer::Cloned { dir: Some(dir) } = app.ask_in(&environment, asked).await {
                app.dispatch(Msg::Cloned {
                    environment,
                    dir,
                    then,
                });
            }
        });
    }

    /// Start a session from a draft with its first prompt, in the draft's
    /// place, where the host makes a folder of its own for a scratch draft
    /// only now: a draft left unsent leaves no empty directory behind.
    pub(crate) fn start_draft(&self, asked: Start) {
        let (app, ui) = (self.app, self.clone());
        spawn(async move {
            let size = *ui.local.console_size.peek();
            let Start {
                draft,
                profile,
                name,
                name_given,
                text,
                options,
                taken,
                claim,
            } = asked;
            let Tab::Draft {
                environment,
                worktree,
                ..
            } = &draft
            else {
                app.dispatch(Msg::PromptWent(false));
                return;
            };
            // The session started from a draft belongs to the draft's
            // environment.
            let environment = environment.clone();
            let start = SessionStart {
                agent: taken.agent,
                preset: None,
                profile: Some(profile),
                name: name.clone(),
                name_given,
                cwd: HostPath::local(worktree),
                draft: true,
                model: options.model,
                effort: options.effort,
                permissions: options.permissions,
                prompt: text,
                images: taken.pictures(),
                resume: None,
                fork: false,
                home: None,
                pull_request_comments_draft: claim,
                cols: size.cols,
                rows: size.rows,
            };
            let claims_comments = start.pull_request_comments_draft.is_some();
            let ask = Ask::StartSession(Box::new(start));
            let (answer, remote_context) = if app.remote_status_of(&environment).is_some() {
                let Some(context) = crate::prompts::remote::context(&taken) else {
                    app.dispatch(Msg::PromptRetained);
                    return;
                };
                (
                    app.ask_prompt(&environment, ask, context.clone()).await,
                    Some(context),
                )
            } else {
                (app.ask_in(&environment, ask).await, None)
            };
            let Answer::Session { id } = answer else {
                if let Some(context) = remote_context {
                    if matches!(answer, Answer::Failed { .. })
                        && let Err(text) =
                            ui.finish_remote_prompt(&environment, &context, false).await
                    {
                        app.status(Some(text));
                    }
                    app.status(Some(format!("The draft is retained: {answer:?}")));
                    app.dispatch(Msg::PromptRetained);
                } else {
                    let why = match answer {
                        Answer::Failed { text } | Answer::Unconfirmed { text } => text,
                        answer => format!("the work host answered {answer:?}"),
                    };
                    app.status(Some(format!("Cannot confirm the start of {name}: {why}")));
                    app.dispatch(Msg::PromptWent(false));
                }
                return;
            };
            let cleanup = match &remote_context {
                Some(context) => ui.finish_remote_prompt(&environment, context, true).await,
                None => Ok(()),
            };
            let tab = Tab::Session(environment.clone(), id.clone());
            let attach_error = match sessions::id_of(&id) {
                Some(terminal) => attach_held(app, &ui.hub, terminal, tab.clone(), size)
                    .await
                    .err()
                    .map(|error| error.to_string()),
                None => Some(format!("The work host did not name the terminal for {id}")),
            };
            app.dispatch(Msg::Relist);
            if cleanup.is_ok() || claims_comments {
                if remote_context.is_none() {
                    app.dispatch(Msg::TreeSelect(Some(Item::Session(
                        environment.clone(),
                        id.clone(),
                    ))));
                }
                app.dispatch(Msg::Replace {
                    from: draft,
                    to: tab,
                });
                app.dispatch(Msg::PromptWent(true));
            } else {
                app.dispatch(Msg::PromptRetained);
            }
            if let Err(text) = cleanup {
                app.status(Some(format!("The session started; {text}")));
            }
            if let Some(error) = attach_error {
                app.status(Some(format!(
                    "The session started, but its console could not attach: {error}"
                )));
            }
        });
    }

    /// Continue a conversation an agent of `environment` kept in a new
    /// session there, in the directory it ran in, shown where the user is;
    /// a copy of it when `fork`.
    pub(crate) fn resume(&self, environment: EnvironmentId, past: tsumugi_model::Past, fork: bool) {
        let (app, ui) = (self.app, self.clone());
        spawn(async move {
            let size = *ui.local.console_size.peek();
            let names: Vec<String> = {
                let hosts = app.hosts.peek();
                tsumugi_core::tree::listed(hosts.work(&environment))
                    .sessions()
                    .map(|(_, s)| s.name.clone())
                    .collect()
            };
            let taken: Vec<&str> = names.iter().map(String::as_str).collect();
            let name = fresh_name(&label_from(&past.title), &taken);
            let (verb, doing) = match fork {
                true => ("fork", "forking"),
                false => ("resume", "resuming"),
            };
            app.status(Some(format!("{doing} {name}…")));
            let start = SessionStart {
                agent: past.agent,
                profile: Some(past.profile.clone()),
                name: name.clone(),
                cwd: HostPath::local(&past.cwd),
                resume: Some(past.id.clone()),
                fork,
                home: past.home.clone(),
                cols: size.cols,
                rows: size.rows,
                ..Default::default()
            };
            let failed = |e| format!("cannot {verb} {name}: {e}");
            match ui.start_session(&environment, start, failed).await {
                Ok(id) => {
                    app.status(None);
                    app.dispatch(Msg::Relist);
                    app.dispatch(Msg::TreeSelect(Some(Item::Session(
                        environment.clone(),
                        id.clone(),
                    ))));
                    app.dispatch(Msg::Show {
                        thing: Tab::Session(environment, id),
                        place: None,
                        how: None,
                    });
                }
                Err(e) => app.status(Some(e)),
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use super::*;

    #[derive(Clone)]
    struct Probe {
        shown: Rc<Cell<Option<Signal<bool>>>>,
        gate: Rc<tokio::sync::Notify>,
        detached: Rc<Cell<bool>>,
        plain: Rc<Cell<bool>>,
    }

    #[component]
    fn Parent() -> Element {
        let probe = use_context::<Probe>();
        let shown = use_signal(|| true);
        probe.shown.set(Some(shown));
        rsx! { if shown() { Child {} } }
    }

    #[component]
    fn Child() -> Element {
        let probe = use_context::<Probe>();
        use_hook(|| {
            let (gate, done) = (probe.gate.clone(), probe.detached.clone());
            detached(async move {
                gate.notified().await;
                done.set(true);
            });
            let (gate, done) = (probe.gate.clone(), probe.plain.clone());
            spawn(async move {
                gate.notified().await;
                done.set(true);
            });
        });
        rsx! {}
    }

    #[tokio::test]
    async fn a_detached_task_outlives_the_component_that_started_it() {
        let probe = Probe {
            shown: Rc::default(),
            gate: Rc::default(),
            detached: Rc::default(),
            plain: Rc::default(),
        };
        let mut dom = VirtualDom::new(Parent).with_root_context(probe.clone());
        dom.rebuild_in_place();
        dom.in_runtime(|| probe.shown.get().unwrap().set(false));
        dom.wait_for_work().await;
        dom.render_immediate(&mut dioxus::core::NoOpMutations);
        probe.gate.notify_waiters();
        probe.gate.notify_one();
        let _ =
            tokio::time::timeout(std::time::Duration::from_millis(200), dom.wait_for_work()).await;
        assert!(probe.detached.get(), "the detached task was dropped");
        assert!(!probe.plain.get(), "a plain spawn outlived its component");
    }
}
