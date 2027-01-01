use super::*;
use tokio::sync::{
    Notify,
    mpsc::{UnboundedSender, unbounded_channel},
};
use tsumugi_core::console::{ReaderAt, reader::Edge};
use tsumugi_nvim::{Embedded, Event};

enum Command {
    Copy,
    Input(String),
    Resize(u16, u16),
}
enum Update {
    Frame(Screen, String),
    Lines((usize, usize, tsumugi_term::Rgb)),
    Top(usize, usize),
    Copy(String),
    Action(String),
    End(String),
}
pub(super) struct Reader {
    send: UnboundedSender<Command>,
    updates: mpsc::Receiver<Update>,
    screen: Option<Arc<Screen>>,
    normal: bool,
    pub visual: bool,
    pub(super) snapshot: bool,
    top: usize,
    left: usize,
    lines: usize,
    rows: usize,
    background: tsumugi_term::Rgb,
    dims: (u16, u16),
}
async fn refresh(
    n: &Embedded,
    p: &Pane,
    d: &Daemon,
    follow: bool,
) -> Result<(usize, usize, tsumugi_term::Rgb), String> {
    let mut all = p
        .everything(d, p.dims().0)
        .await
        .map_err(|e| e.to_string())?;
    let live = p.screen();
    let count = all.rows;
    all.cursor = live.cursor.map(|c| tsumugi_term::Cursor {
        row: c.row + count.saturating_sub(live.rows),
        ..c
    });
    let cols = all.cols;
    let background = all.background;
    let bg = background.hex();
    let (lines, marks, cursor) =
        tokio::task::spawn_blocking(move || tsumugi_window_shared::console_read::coloured(&all))
            .await
            .map_err(|e| e.to_string())?;
    n.show(lines, marks, cols, cursor, follow, &bg)
        .await
        .map_err(|e| e.to_string())?;
    Ok((count, live.rows, background))
}
pub(super) fn offset(held: usize, rows: usize, top: usize, left: usize) -> egui::Vec2 {
    vec2(
        -(left as f32),
        held.saturating_sub(rows) as f32 - top as f32,
    )
}
impl Reader {
    pub fn offset(&self) -> egui::Vec2 {
        offset(self.lines, self.rows, self.top, self.left)
    }

    pub fn start(
        s: &Services,
        daemon: Daemon,
        p: Arc<Pane>,
        initial: String,
        output: Option<String>,
    ) -> Self {
        let (send, mut commands) = unbounded_channel();
        let (tx, updates) = mpsc::channel();
        let dims = p.dims();
        let ctx = s.ctx.clone();
        let snapshot = output.is_some();
        let background = s.palette.background;

        s.runtime.spawn(async move{
            let publish=|ev|{let _=tx.send(ev);ctx.request_repaint();};
            let (events,mut rx)=unbounded_channel();
            let run=async{
                let theme=tsumugi_nvim::Theme{site:tsumugi_model::paths::nvim_site(),file:None,follow:false};
                let n=Embedded::spawn_reader_themed(&tsumugi_nvim::program(),&[],dims.0,dims.1,Some(theme),move|e|{let _=events.send(e);}).await.map_err(|e|e.to_string())?;
                let wake=Arc::new(Notify::new());
                if let Some(text) = output {
                    let lines: Vec<_> = text.lines().map(str::to_owned).collect();
                    let count = lines.len();
                    n.show(lines, Vec::new(), usize::from(dims.0), (0,0), true, &background.hex()).await.map_err(|e|e.to_string())?;
                    publish(Update::Lines((count, 0, background)));
                } else {
                    p.watch_grid(Some(&wake));
                    publish(Update::Lines(refresh(&n,&p,&daemon,true).await?));
                }
                n.input(&initial).await.map_err(|e|e.to_string())?;
                let mut due=None::<tokio::time::Instant>;
                let mut next=tokio::time::Instant::now();
                loop{
                    tokio::select!{
                        cmd=commands.recv()=>match cmd{
                            None=>{let _=n.quit().await;break;}
                            Some(Command::Copy)=>if let Ok(Some(text))=n.selection(false).await{publish(Update::Copy(text));},
                            Some(Command::Input(k))=>n.input(&k).await.map_err(|e|e.to_string())?,
                            Some(Command::Resize(x,y))=>n.resize(x,y).await.map_err(|e|e.to_string())?,
                        },
                        ev=rx.recv()=>match ev{
                            None=>break,
                            Some(Event::Redraw)=>{let state=n.state();publish(Update::Frame(state.screen(),state.mode().to_owned()));}
                            Some(Event::Scrolled{top,left})=>publish(Update::Top(top,left)),
                            Some(Event::Yank{text,..})=>publish(Update::Copy(text)),
                            Some(Event::Action(name))=>publish(Update::Action(name)),
                            _=>{}
                        },
                        _=wake.notified(),if !snapshot && due.is_none()=>due=Some(next),
                        _=tokio::time::sleep_until(due.unwrap_or_else(tokio::time::Instant::now)),if due.is_some()=>{
                            due=None;
                            let began=tokio::time::Instant::now();
                            publish(Update::Lines(refresh(&n,&p,&daemon,false).await?));
                            next=tokio::time::Instant::now()+Duration::from_millis(30).max(began.elapsed()*3);
                        }
                    }
                }
                Ok::<_,String>(())
            };
            publish(Update::End(run.await.err().unwrap_or_default()));
        });
        Self {
            send,
            updates,
            dims,
            screen: None,
            normal: true,
            visual: false,
            snapshot,
            top: 0,
            left: 0,
            lines: 0,
            rows: dims.1 as usize,
            background: s.palette.background,
        }
    }
    pub fn at(&self) -> ReaderAt {
        ReaderAt {
            normal: self.normal,
            edge: Edge {
                line: self.top
                    + self
                        .screen
                        .as_ref()
                        .and_then(|s| s.cursor)
                        .map_or(0, |c| c.row),
                lines: self.lines,
                page: self.dims.1 as usize,
            },
        }
    }
    pub fn input(&self, keys: String) {
        let _ = self.send.send(Command::Input(keys));
    }
    pub fn copy(&self) {
        let _ = self.send.send(Command::Copy);
    }
    pub fn click(&self, p: &Pane, col: usize, row: usize) {
        if !self.snapshot
            && let Some(y) = (self.top + row).checked_sub(self.lines.saturating_sub(self.rows))
        {
            p.click(self.left + col, y);
        }
    }
    pub fn scroll(&self, lines: i32, p: &Pane) {
        if !self.snapshot
            && p.takes_mouse()
            && (lines > 0 && self.top == 0
                || lines < 0 && self.top + self.dims.1 as usize >= self.lines)
        {
            p.wheel(lines, 0, 0);
        } else {
            self.input(format!(
                "{}{}",
                lines.unsigned_abs(),
                if lines > 0 { "<C-y>" } else { "<C-e>" }
            ));
        }
    }
    pub fn frame(
        &mut self,
        ui: &mut egui::Ui,
        size: Size,
        out: &mut Vec<Msg>,
    ) -> Option<Arc<Screen>> {
        if self.dims != (size.cols, size.rows) {
            self.dims = (size.cols, size.rows);
            let _ = self.send.send(Command::Resize(size.cols, size.rows));
        }
        while let Ok(ev) = self.updates.try_recv() {
            match ev {
                Update::Frame(mut screen, mode) => {
                    screen.background = self.background;
                    if self.screen.as_deref() != Some(&screen) {
                        self.screen = Some(Arc::new(screen));
                    }
                    self.normal = mode == "normal";
                    self.visual = mode.starts_with("visual") || mode.starts_with("select");
                    ui.ctx().request_repaint();
                }
                Update::Top(top, left) => {
                    self.top = top;
                    self.left = left;
                }
                Update::Lines((lines, rows, background)) => {
                    self.rows = rows;
                    self.lines = lines;
                    self.background = background;
                    if let Some(screen) = &mut self.screen
                        && screen.background != background
                    {
                        Arc::make_mut(screen).background = background;
                    }
                }
                Update::Copy(text) => ui.ctx().copy_text(text),
                Update::Action(name) => {
                    if let Ok(action) = name.parse() {
                        out.push(Msg::Perform {
                            action,
                            key: None,
                            probe: Box::default(),
                        });
                    }
                }
                Update::End(err) => {
                    out.push(Msg::ReaderQuit);
                    if !err.is_empty() {
                        out.push(Msg::Notice(err));
                    }
                }
            }
        }
        self.screen.clone()
    }
}
