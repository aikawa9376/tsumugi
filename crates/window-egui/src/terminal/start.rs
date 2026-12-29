use super::*;
use tsumugi_core::{content::TerminalAsk, tree};
use tsumugi_model::TerminalSession;
use tsumugi_protocol::{Answer, Ask, HostPath, Request, TerminalStart};

pub(super) struct Ready {
    pub pane: Arc<Pane>,
    pub visible: Arc<AtomicBool>,
    pub dirty: Arc<AtomicBool>,
    pub palette: Palette,
}
pub(super) struct Pending {
    ask: TerminalAsk,
    result: mpsc::Receiver<Result<(TerminalSession, Ready), String>>,
}

impl Hub {
    pub(super) fn start(&self, view: &ViewState, ask: &TerminalAsk) -> bool {
        let mut store = self.0.borrow_mut();
        let Some(s) = &store.context else {
            return false;
        };
        let env = &ask.place.environment;
        if env != &view.hosts.environment {
            return false;
        }
        let base = ask
            .file
            .as_deref()
            .map(content::file_name)
            .unwrap_or_else(|| tsumugi_model::base_name(ask.runs, &[]));
        let names = tree::terminals(view.hosts.work(env))
            .iter()
            .filter(|t| t.cwd == ask.place.worktree)
            .map(|t| t.name.as_str())
            .collect::<Vec<_>>();
        let (cols, rows) = view
            .content
            .active()
            .and_then(|tab| store.entries.get(tab)?.pane.as_ref())
            .map_or((80, 24), |p| p.dims());
        let start = TerminalStart {
            name: content::fresh_name(&base, &names),
            cwd: HostPath::local(&ask.place.worktree),
            program: ask.runs,
            file: ask.file.clone(),
            cols,
            rows,
            ..Default::default()
        };
        let link = s.link.clone();
        let ctx = s.ctx.clone();
        let palette = s.palette.clone();
        let (tx, result) = mpsc::channel();
        let answer = link.ask(Ask::StartTerminal(Box::new(start)));
        s.runtime.spawn(async move {
            let result = match answer.await {
                Answer::Terminal { terminal } => {
                    let id = terminal.id;
                    let visible = Arc::new(AtomicBool::new(false));
                    let dirty = Arc::new(AtomicBool::new(true));
                    let (on, changed, wake) = (visible.clone(), dirty.clone(), ctx.clone());
                    let attached = async {
                        let pane = Pane::attach(
                            &link.daemon(),
                            id,
                            Size::new(cols, rows),
                            &palette,
                            move || {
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
                    // The program is held even if attaching or the colour fence failed.
                    let release = Request::Release { id };
                    if crate::client::allowed(&release) {
                        link.send(release);
                    }
                    match ready {
                        Ok(Ok(pane)) => Ok((
                            terminal,
                            Ready {
                                pane: Arc::new(pane),
                                visible,
                                dirty,
                                palette,
                            },
                        )),
                        Ok(Err(e)) => Err(e.to_string()),
                        Err(_) => Err("Terminal attachment timed out".into()),
                    }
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
            result,
        });
        true
    }
    pub fn receive(&self) -> Vec<Msg> {
        let mut store = self.0.borrow_mut();
        let mut out = Vec::new();
        let Store { pending, ready, .. } = &mut *store;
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
                    ready.insert(thing.clone(), pane);
                    out.push(Msg::TerminalOpened {
                        environment,
                        terminal,
                    });
                    out.push(Msg::Show {
                        thing,
                        place: Some(place),
                        how: Some(opening),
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
