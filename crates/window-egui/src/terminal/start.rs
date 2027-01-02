use super::*;
use std::path::{Path, PathBuf};
use tsumugi_core::{content::TerminalAsk, tree};
use tsumugi_model::TerminalSession;
use tsumugi_protocol::{Answer, Ask, HostPath, Request, TerminalStart};

pub(super) struct Ready {
    pub signals: signals::Watch,
    pub pane: Arc<Pane>,
    pub visible: Arc<AtomicBool>,
    pub dirty: Arc<AtomicBool>,
    pub output: Arc<AtomicBool>,
    pub palette: Palette,
}
pub(super) struct Pending {
    ask: TerminalAsk,
    /// Its tab opens behind the one shown.
    behind: bool,
    result: mpsc::Receiver<Result<(TerminalSession, Ready), String>>,
}

fn shell_directory(
    reported: Option<&content::Directory>,
    launch: Option<&Path>,
    file: Option<&Path>,
    root: &Path,
) -> PathBuf {
    let local = match reported {
        Some(content::Directory::Local(path)) => Some(Path::new(path)),
        _ => None,
    };
    [local, launch, file.and_then(Path::parent)]
        .into_iter()
        .flatten()
        .find(|path| path.is_dir())
        .unwrap_or(root)
        .to_owned()
}

fn start_directory(view: &ViewState, ask: &TerminalAsk) -> PathBuf {
    let place = &ask.place;
    let env = &place.environment;
    let fallback = &place.worktree;
    if ask.runs != tsumugi_model::TerminalProgram::Shell || !view.hosts.is_local(env) {
        return fallback.clone();
    }
    let source = match ask.opening {
        content::Opening::Beside(id, _) => view.content.windows.shows(id),
        content::Opening::Tab => view.content.active(),
        _ => None,
    };
    let Some(tab) = source.filter(|tab| tab.environment() == env) else {
        return fallback.clone();
    };
    source_directory(view, tab, fallback)
}

pub(super) fn link_directory(view: &ViewState, tab: &Tab) -> Option<PathBuf> {
    if !view.hosts.is_local(tab.environment())
        || matches!(
            view.content.terminal_signals.cwd(tab),
            Some(content::Directory::Remote { .. })
        )
    {
        return None;
    }
    let root = view
        .content
        .place
        .as_ref()
        .filter(|p| &p.environment == tab.environment())
        .map_or(Path::new(""), |p| p.worktree.as_path());
    Some(source_directory(view, tab, root))
}

pub(super) fn floating_directory(view: &ViewState, env: &EnvironmentId) -> HostPath {
    let Some(tab) = view.content.active().filter(|tab| tab.environment() == env) else {
        return HostPath::default();
    };
    let fallback = view
        .content
        .place
        .as_ref()
        .filter(|p| &p.environment == env)
        .map_or(Path::new(""), |p| p.worktree.as_path());
    HostPath::local(source_directory(view, tab, fallback))
}

fn source_directory(view: &ViewState, tab: &Tab, fallback: &Path) -> PathBuf {
    let env = tab.environment();
    let work = view.hosts.work(env);
    let root = tsumugi_model::innermost(
        tree::listed(work).worktrees().map(|w| &w.worktree.path),
        fallback,
    )
    .map(PathBuf::as_path)
    .unwrap_or(fallback);
    if !view.hosts.is_local(env) {
        // OSC 7 names the remote host relative to the window's computer.
        let reported = match view.content.terminal_signals.cwd(tab) {
            Some(content::Directory::Local(path) | content::Directory::Remote { path, .. }) => {
                Some(Path::new(path))
            }
            None => None,
        };
        let launch = match tab {
            Tab::Terminal(_, id) => tree::terminals(work)
                .iter()
                .find(|t| t.id == *id)
                .map(|t| t.cwd.as_path()),
            Tab::Viewer(_, file) => file.parent(),
            _ => None,
        };
        return reported.or(launch).unwrap_or(root).to_owned();
    }
    match tab {
        Tab::Terminal(_, id) => {
            let terminal = tree::terminals(work).iter().find(|t| t.id == *id);
            shell_directory(
                view.content.terminal_signals.cwd(tab),
                terminal.map(|t| t.cwd.as_path()),
                terminal.and_then(|t| t.file.as_deref()),
                root,
            )
        }
        Tab::Session(..) => {
            shell_directory(view.content.terminal_signals.cwd(tab), None, None, root)
        }
        Tab::Viewer(_, file) => shell_directory(None, None, Some(file), root),
        _ => fallback.to_owned(),
    }
}

async fn attach(
    link: &tsumugi_window_shared::link::Link,
    terminal: TerminalSession,
    cols: u16,
    rows: u16,
    ctx: egui::Context,
    palette: Palette,
) -> Result<(TerminalSession, Ready), String> {
    let id = terminal.id;
    let visible = Arc::new(AtomicBool::new(false));
    let dirty = Arc::new(AtomicBool::new(true));
    let output = Arc::new(AtomicBool::new(true));
    let burst = output.clone();
    let (on, changed, wake) = (visible.clone(), dirty.clone(), ctx.clone());
    let attached = async {
        let pane = Pane::attach(
            &link.daemon(),
            id,
            Size::new(cols, rows),
            &palette,
            move || {
                burst.store(true, Ordering::Relaxed);
                changed.store(true, Ordering::Relaxed);
                if on.load(Ordering::Relaxed) {
                    wake.request_repaint();
                }
            },
        )
        .await?;
        pane.fenced().await?;
        Ok::<_, tsumugi_term::Error>(pane)
    };
    let ready = tokio::time::timeout(Duration::from_secs(5), attached).await;
    match ready {
        Ok(Ok(pane)) => Ok((
            terminal,
            Ready {
                signals: signals::Watch::default(),
                pane: Arc::new(pane),
                visible,
                dirty,
                output,
                palette,
            },
        )),
        Ok(Err(e)) => Err(e.to_string()),
        Err(_) => Err("Terminal attachment timed out".into()),
    }
}

struct Replies<T> {
    result: mpsc::Receiver<(usize, Result<T, String>)>,
    slots: Vec<Option<Result<T, String>>>,
}

impl<T> Replies<T> {
    fn new(count: usize, result: mpsc::Receiver<(usize, Result<T, String>)>) -> Self {
        Self {
            result,
            slots: (0..count).map(|_| None).collect(),
        }
    }

    fn take(&mut self) -> Option<Vec<Result<T, String>>> {
        loop {
            match self.result.try_recv() {
                Ok((at, result)) => self.slots[at] = Some(result),
                Err(mpsc::TryRecvError::Empty) if self.slots.iter().any(Option::is_none) => {
                    return None;
                }
                Err(_) => break,
            }
        }
        Some(
            self.slots
                .drain(..)
                .map(|slot| slot.unwrap_or_else(|| Err("Terminal startup interrupted".into())))
                .collect(),
        )
    }
}

pub(super) struct Batch {
    layout: Box<content::LayoutBatch>,
    names: Vec<String>,
    replies: Replies<(TerminalSession, Ready)>,
}

impl Batch {
    fn receive(&mut self, ready: &mut HashMap<Tab, Ready>, out: &mut Vec<Msg>) -> bool {
        let Some(replies) = self.replies.take() else {
            return true;
        };
        let env = &self.layout.place.environment;
        let mut ids = Vec::new();
        let mut errors = Vec::new();
        for (name, reply) in self.names.iter().zip(replies) {
            match reply {
                Ok((terminal, pane)) => {
                    ids.push(Some(terminal.id));
                    ready.insert(Tab::Terminal(env.clone(), terminal.id), pane);
                    out.push(Msg::TerminalOpened {
                        environment: env.clone(),
                        terminal,
                    });
                }
                Err(e) => {
                    ids.push(None);
                    errors.push(format!("{name}: {e}"));
                }
            }
        }
        if ids.iter().any(Option::is_some) {
            out.push(Msg::LayoutOpened {
                batch: self.layout.clone(),
                ids,
            });
        }
        if !errors.is_empty() {
            out.push(Msg::Notice(format!("Could not open {}", errors.join(", "))));
        }
        false
    }
}

impl Hub {
    pub fn layout(&self, view: &ViewState, layout: Box<content::LayoutBatch>) -> bool {
        let mut store = self.0.borrow_mut();
        let Some(s) = &store.context else {
            return false;
        };
        let Some(link) = s.link(&layout.place.environment) else {
            return false;
        };
        let Some(epoch) = link.writable_epoch() else {
            return false;
        };
        let (cols, rows) = view
            .content
            .active()
            .and_then(|tab| store.entries.get(tab)?.pane.as_ref())
            .map_or((80, 24), |p| p.dims());
        let (tx, rx) = mpsc::channel();
        let panes = layout.starts(view);
        let names = panes
            .iter()
            .map(|pane| pane.name.clone().unwrap_or_default())
            .collect::<Vec<_>>();
        let count = names.len();
        let ask = Ask::StartLayout {
            dir: layout.place.worktree.clone(),
            panes,
            cols,
            rows,
        };
        let (link, ctx, palette) = (link.clone(), s.ctx.clone(), s.palette.clone());
        s.runtime.spawn(async move {
            let results =
                match tokio::time::timeout(Duration::from_secs(5), link.ask_on(epoch, ask)).await {
                    Ok(Some(Answer::LayoutStarted { results })) => results,
                    Ok(Some(Answer::Failed { text } | Answer::Unconfirmed { text })) => {
                        vec![Err(text); count]
                    }
                    Ok(None) => vec![Err("The work host disconnected".into()); count],
                    _ => vec![Err("Terminal startup not confirmed in time".into()); count],
                };
            let mut ids = BTreeSet::new();
            let mut tasks = tokio::task::JoinSet::new();
            for (at, result) in results.into_iter().enumerate().take(count) {
                match result {
                    Ok(tsumugi_protocol::LayoutTerminal(terminal)) => {
                        ids.insert(terminal.id);
                        let (link, ctx, palette) = (link.clone(), ctx.clone(), palette.clone());
                        tasks.spawn(async move {
                            (at, attach(&link, terminal, cols, rows, ctx, palette).await)
                        });
                    }
                    Err(e) => {
                        let _ = tx.send((at, Err(e)));
                    }
                }
            }
            while let Some(reply) = tasks.join_next().await {
                if let Ok(reply) = reply {
                    let _ = tx.send(reply);
                }
            }
            drop(tx);
            ctx.request_repaint();
            if !ids.is_empty() {
                // A remote host allows only one change in flight, including releases.
                let _ = link.ask_on(epoch, Ask::ReleaseLayout { ids }).await;
            }
        });
        store.batches.push(Batch {
            layout,
            replies: Replies::new(names.len(), rx),
            names,
        });
        true
    }

    pub(super) fn start(&self, view: &ViewState, ask: &TerminalAsk) -> bool {
        self.start_as(view, ask, None, None, false)
    }

    /// Neovim on the diff `spot`, its cursor on `line` of the new side.
    pub fn review(
        &self,
        view: &ViewState,
        ask: &TerminalAsk,
        spot: tsumugi_model::repository::Spot,
        line: Option<u32>,
    ) -> bool {
        self.start_as(view, ask, Some((spot, line)), None, false)
    }

    /// Runs `script` in a terminal of its own named `label`.
    pub fn run(
        &self,
        view: &ViewState,
        place: tree::Place,
        label: String,
        script: String,
        behind: bool,
    ) -> bool {
        let ask = TerminalAsk {
            place,
            runs: tsumugi_model::TerminalProgram::Command,
            file: None,
            opening: content::Opening::Tab,
            line: None,
            col: None,
            focus: false,
        };
        self.start_as(view, &ask, None, Some((label, script)), behind)
    }

    fn start_as(
        &self,
        view: &ViewState,
        ask: &TerminalAsk,
        diff: Option<(tsumugi_model::repository::Spot, Option<u32>)>,
        command: Option<(String, String)>,
        behind: bool,
    ) -> bool {
        let mut store = self.0.borrow_mut();
        let Some(s) = &store.context else {
            return false;
        };
        let env = &ask.place.environment;
        let Some(link) = s.link(env).cloned() else {
            return false;
        };
        let (base, script) = match (command, &ask.file) {
            (Some((label, script)), _) => (label, Some(script)),
            (None, Some(file)) => (content::file_name(file), None),
            (None, None) => (tsumugi_model::base_name(ask.runs, &[]), None),
        };
        let cwd = start_directory(view, ask);
        let names = tree::terminals(view.hosts.work(env))
            .iter()
            .filter(|t| t.cwd == cwd)
            .map(|t| t.name.as_str())
            .collect::<Vec<_>>();
        let (cols, rows) = view
            .content
            .active()
            .and_then(|tab| store.entries.get(tab)?.pane.as_ref())
            .map_or((80, 24), |p| p.dims());
        let start = TerminalStart {
            name: content::fresh_name(&base, &names),
            cwd: HostPath::local(&cwd),
            program: ask.runs,
            script,
            file: ask.file.clone(),
            line: diff.as_ref().map_or(ask.line, |(_, line)| *line),
            diff: diff.map(|(spot, _)| spot),
            cols,
            rows,
            ..Default::default()
        };
        let ctx = s.ctx.clone();
        let palette = s.palette.clone();
        let (tx, result) = mpsc::channel();
        let answer = link.ask(Ask::StartTerminal(Box::new(start)));
        s.runtime.spawn(async move {
            let result = match answer.await {
                Answer::Terminal { terminal } => {
                    let id = terminal.id;
                    let attached = attach(&link, terminal, cols, rows, ctx.clone(), palette).await;
                    // Release even when the attachment or colour fence failed.
                    link.send(Request::Release { id });
                    attached
                }
                Answer::Failed { text } => Err(text),
                _ => Err("The work host did not confirm terminal startup".into()),
            };
            if tx.send(result).is_ok() {
                ctx.request_repaint();
            }
        });
        store.pending.push(Pending {
            ask: ask.clone(),
            behind,
            result,
        });
        true
    }
    pub fn receive(&self, view: &ViewState) -> Vec<Msg> {
        let mut store = self.0.borrow_mut();
        let mut out = Vec::new();
        for (environment, id) in view.content.fresh_terminals() {
            let tab = Tab::Terminal(environment.clone(), *id);
            let lost = match store.entries.get(&tab) {
                Some(e) => e.error.is_some() || e.pane.as_ref().is_some_and(|p| p.exited()),
                None => store.ready.get(&tab).is_some_and(|r| r.pane.exited()),
            };
            if lost {
                out.push(Msg::TerminalLost {
                    environment: environment.clone(),
                    id: *id,
                });
            }
        }
        store.input_errors.retain(|rx| match rx.try_recv() {
            Ok(error) => {
                out.push(Msg::Notice(error));
                false
            }
            Err(e) => e == mpsc::TryRecvError::Empty,
        });
        wake::receive(&mut store.wakes, &mut out);
        let mut live = BTreeSet::new();
        let mut typed: std::collections::BTreeMap<
            EnvironmentId,
            std::collections::BTreeMap<u128, u64>,
        > = std::collections::BTreeMap::new();
        for (tab, e) in &store.entries {
            if let Tab::Session(env, id) = tab
                && e.error.is_none()
                && e.pane.as_ref().is_none_or(|p| !p.exited())
            {
                live.insert((env.clone(), id.clone()));
                if let Some(p) = &e.pane
                    && let Some(at) = p.last_input_ms()
                {
                    typed.entry(env.clone()).or_default().insert(p.id(), at);
                }
            }
        }
        if live != store.live {
            // Something may have been typed into it before.
            out.extend(
                live.difference(&store.live)
                    .map(|(env, id)| Msg::InputMayHold(Tab::Session(env.clone(), id.clone()))),
            );
            store.live = live.clone();
            out.push(Msg::PanesLive(live));
        }
        if typed != store.typed {
            for (env, inputs) in &typed {
                if store.typed.get(env) != Some(inputs) {
                    out.push(Msg::Typed {
                        environment: env.clone(),
                        inputs: inputs.clone(),
                    });
                }
            }
            store.typed = typed;
        }
        let Store {
            pending,
            batches,
            ready,
            positions,
            ..
        } = &mut *store;
        batches.retain_mut(|b| b.receive(ready, &mut out));
        pending.retain(|p| {
            let result = match p.result.try_recv() {
                Ok(r) => r,
                Err(mpsc::TryRecvError::Empty) => return true,
                Err(_) => Err("Terminal startup interrupted".into()),
            };
            let TerminalAsk {
                place,
                opening,
                focus,
                ..
            } = p.ask.clone();
            match result {
                Ok((terminal, pane)) => {
                    let environment = place.environment.clone();
                    let thing = Tab::Terminal(environment.clone(), terminal.id);
                    if let (Some(line), Some(col)) = (p.ask.line, p.ask.col) {
                        positions.insert(thing.clone(), (line, col));
                    }
                    ready.insert(thing.clone(), pane);
                    out.push(Msg::TerminalOpened {
                        environment,
                        terminal,
                    });
                    out.push(if p.behind {
                        Msg::OpenBehind(thing)
                    } else {
                        Msg::Show {
                            thing,
                            place: Some(place),
                            how: Some(opening),
                        }
                    });
                    if focus {
                        out.push(Msg::Focus(Area::Console));
                    }
                }
                Err(err) => {
                    out.push(Msg::TerminalFailed { opening });
                    out.push(Msg::Notice(err));
                }
            }
            false
        });
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use content::Directory;
    use std::path::Path;

    #[test]
    fn floating_cwd_stays_on_the_same_machine_and_does_not_probe_remote_paths() {
        let mut view = ViewState::default();
        let env = view.hosts.environment.clone();
        let tab = Tab::Terminal(env.clone(), 1);
        tsumugi_core::update::step(&mut view, Msg::OnWorkMachine(env.clone()));
        view.content.windows.open_tab(tab.clone());
        view.content.place = Some(tree::Place::at(&env, "/remote/worktree"));
        assert_eq!(
            floating_directory(&view, &env),
            HostPath::local("/remote/worktree")
        );
        view.content
            .terminal_signals
            .set_cwd(&tab, "file://build-box/remote/subdir", None);
        assert_eq!(
            floating_directory(&view, &env),
            HostPath::local("/remote/subdir")
        );
        assert_eq!(
            floating_directory(&view, &EnvironmentId::new("another")),
            HostPath::default()
        );
    }

    #[test]
    fn shell_directory_ignores_remote_reports_and_skips_missing_directories() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let launch = root.join("src");
        let file = launch.join("terminal/start.rs");
        let report = Directory::Local(root.to_string_lossy().into_owned());
        let remote = Directory::Remote {
            host: "elsewhere".into(),
            path: root.to_string_lossy().into_owned(),
        };
        let gone = Directory::Local(file.to_string_lossy().into_owned());
        let resolve = |cwd| shell_directory(cwd, Some(&launch), Some(&file), root);
        assert_eq!(resolve(Some(&report)), root);
        assert_eq!(resolve(Some(&remote)), launch);
        assert_eq!(resolve(Some(&gone)), launch);
        assert_eq!(resolve(None), launch);
        assert_eq!(
            shell_directory(None, Some(&file), Some(&file), root),
            file.parent().unwrap()
        );
        assert_eq!(shell_directory(None, None, None, root), root);
    }

    #[cfg(unix)]
    #[test]
    fn shell_splits_and_tabs_use_the_report_but_tree_launches_keep_their_place() {
        let mut view = ViewState::default();
        let env = view.hosts.environment.clone();
        let tab = Tab::Terminal(env.clone(), 1);
        view.content.windows.open_tab(tab.clone());
        let id = view.content.windows.focused_window().unwrap();
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let dir = root.join("src");
        view.content
            .terminal_signals
            .set_cwd(&tab, &format!("file://{}", dir.display()), None);
        let mut ask = TerminalAsk {
            place: tree::Place::at(&env, root),
            runs: tsumugi_model::TerminalProgram::Shell,
            file: None,
            opening: content::Opening::Existing,
            line: None,
            col: None,
            focus: true,
        };
        assert_eq!(start_directory(&view, &ask), root);
        ask.opening = content::Opening::Tab;
        assert_eq!(start_directory(&view, &ask), dir);
        ask.opening = content::Opening::Beside(id, content::Axis::Row);
        view.content.windows.open_tab(Tab::Terminal(env, 2));
        assert_eq!(start_directory(&view, &ask), dir);
        view.content.terminal_signals.set_cwd(
            &tab,
            &format!("file://remote{}", dir.display()),
            None,
        );
        assert_eq!(start_directory(&view, &ask), root);
    }
}

#[cfg(test)]
mod batch_tests {
    use super::*;
    #[test]
    fn layout_replies_wait_for_the_last_and_keep_the_original_order() {
        let (tx, result) = mpsc::channel();
        let mut batch = Replies::new(3, result);
        tx.send((2, Ok(3))).unwrap();
        tx.send((0, Ok(7))).unwrap();
        assert!(batch.take().is_none());
        tx.send((1, Err("failed".into()))).unwrap();
        assert_eq!(batch.take().unwrap(), [Ok(7), Err("failed".into()), Ok(3)]);
    }
    #[test]
    fn a_lost_sender_ends_the_batch() {
        let (tx, result) = mpsc::channel();
        let mut batch = Replies::<u8>::new(1, result);
        drop(tx);
        assert!(batch.take().unwrap()[0].is_err());
    }
}
