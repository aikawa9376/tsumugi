use super::*;
use tokio::sync::{
    Notify,
    mpsc::{UnboundedSender, unbounded_channel},
};
use tsumugi_core::console::{ReaderAt, reader::Edge};
use tsumugi_nvim::{Embedded, Event};
use unicode_segmentation::UnicodeSegmentation;

enum Command {
    Copy,
    Input(String),
    Resize(u16, u16),
}
enum Update {
    Frame(Screen, String),
    Lines(usize),
    Top(usize, usize),
    Copy(String),
    Action(String),
    End(String),
}
pub(super) struct Reader {
    send: UnboundedSender<Command>,
    updates: mpsc::Receiver<Update>,
    screen: Option<Screen>,
    normal: bool,
    pub visual: bool,
    top: usize,
    left: usize,
    lines: usize,
    dims: (u16, u16),
}
async fn refresh(
    n: &Embedded,
    p: &Pane,
    d: &Daemon,
    fg: tsumugi_term::Rgb,
    follow: bool,
) -> Result<usize, String> {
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
    let bg = all.background.hex();
    let (lines, marks, cursor) =
        tokio::task::spawn_blocking(move || tsumugi_window_shared::console_read::reading(&all, fg))
            .await
            .map_err(|e| e.to_string())?;
    n.show(lines, marks, cols, cursor, follow, &bg)
        .await
        .map_err(|e| e.to_string())?;
    Ok(count)
}
impl Reader {
    pub fn start(s: &Services, p: Arc<Pane>, initial: String) -> Self {
        let (send, mut commands) = unbounded_channel();
        let (tx, updates) = mpsc::channel();
        let dims = p.dims();
        let ctx = s.ctx.clone();
        let daemon = s.daemon.clone();
        let fg = s.palette.foreground;
        s.runtime.spawn(async move{
            let publish=|ev|{let _=tx.send(ev);ctx.request_repaint();};
            let (events,mut rx)=unbounded_channel();
            let run=async{
                let n=Embedded::spawn_reader(&tsumugi_nvim::program(),&[],dims.0,dims.1,move|e|{let _=events.send(e);}).await.map_err(|e|e.to_string())?;
                let wake=Arc::new(Notify::new());
                p.watch_grid(Some(&wake));
                publish(Update::Lines(refresh(&n,&p,&daemon,fg,true).await?));
                n.input(&initial).await.map_err(|e|e.to_string())?;
                let mut due=None::<tokio::time::Instant>;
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
                        _=wake.notified(),if due.is_none()=>due=Some(tokio::time::Instant::now()+Duration::from_millis(30)),
                        _=tokio::time::sleep_until(due.unwrap_or_else(tokio::time::Instant::now)),if due.is_some()=>{
                            due=None;
                            publish(Update::Lines(refresh(&n,&p,&daemon,fg,false).await?));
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
            top: 0,
            left: 0,
            lines: 0,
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
        if let Some(y) =
            (self.top + row).checked_sub(self.lines.saturating_sub(p.dims().1 as usize))
        {
            p.click(self.left + col, y);
        }
    }
    pub fn scroll(&self, lines: i32, p: &Pane) {
        if p.takes_mouse()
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
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        size: Size,
        out: &mut Vec<Msg>,
        caret: &mut Option<(usize, usize)>,
        preedit: &str,
    ) {
        if self.dims != (size.cols, size.rows) {
            self.dims = (size.cols, size.rows);
            let _ = self.send.send(Command::Resize(size.cols, size.rows));
        }
        while let Ok(ev) = self.updates.try_recv() {
            match ev {
                Update::Frame(screen, mode) => {
                    self.screen = Some(screen);
                    self.normal = mode == "normal";
                    self.visual = mode.starts_with("visual") || mode.starts_with("select");
                    ui.ctx().request_repaint();
                }
                Update::Top(top, left) => {
                    self.top = top;
                    self.left = left;
                }
                Update::Lines(lines) => self.lines = lines,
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
        if let Some(screen) = &self.screen {
            *caret = screen.caret;
            paint(ui, rect, size, screen, preedit);
        } else {
            ui.label("Opening reader…");
        }
    }
}
pub(super) fn paint(ui: &egui::Ui, rect: Rect, size: Size, screen: &Screen, preedit: &str) {
    let rgb = |c: tsumugi_term::Rgb| egui::Color32::from_rgb(c.r, c.g, c.b);
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0., rgb(screen.background));
    let cell = vec2(size.cell_width as f32, size.cell_height as f32);
    let at = |row: usize, col: usize| rect.min + vec2(col as f32 * cell.x, row as f32 * cell.y);
    let font = egui::FontId::monospace(cell.y * 0.8);
    for (row, line) in screen.lines.iter().take(size.rows as usize).enumerate() {
        let mut col = 0;
        for run in &line.runs {
            let r = Rect::from_min_size(at(row, col), vec2(cell.x * run.width as f32, cell.y));
            if let Some(bg) = run.style.bg {
                painter.rect_filled(r, 0., rgb(bg));
            }
            let ink = rgb(run.style.fg);
            if run.style.underline {
                painter.line_segment([r.left_bottom(), r.right_bottom()], (1., ink));
            }
            for (i, g) in run.text.graphemes(true).enumerate() {
                if g != " " {
                    painter.text(
                        at(row, col + i),
                        egui::Align2::LEFT_TOP,
                        g,
                        font.clone(),
                        ink,
                    );
                }
            }
            col += run.width;
        }
    }
    if let Some(c) = screen.cursor {
        let r = Rect::from_min_size(at(c.row, c.col), cell);
        let ink = ui.visuals().text_color();
        match c.shape {
            tsumugi_term::CursorShape::Block => {
                painter.rect_filled(r, 0., ink.gamma_multiply(0.5));
            }
            tsumugi_term::CursorShape::Beam => {
                painter.line_segment([r.left_top(), r.left_bottom()], (2., ink));
            }
            tsumugi_term::CursorShape::Underline => {
                painter.line_segment([r.left_bottom(), r.right_bottom()], (2., ink));
            }
        }
        if !preedit.is_empty() {
            painter.text(r.min, egui::Align2::LEFT_TOP, preedit, font, ink);
        }
    }
}
