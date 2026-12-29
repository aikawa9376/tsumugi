//! A persistent editor belongs to the host. Dropping this UI only detaches it.
use super::*;
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use tsumugi_model::TerminalProgram;
use tsumugi_nvim::{Gui, notation};

fn editor(program: TerminalProgram) -> bool {
    program == TerminalProgram::Neovim
}
enum Command {
    Keys(String),
    Text(String, bool),
    Resize(u16, u16),
    Click(usize, usize),
    Wheel(i32, usize, usize),
    Palette(Palette),
}
pub(super) struct Editor {
    send: UnboundedSender<Command>,
    frames: tokio::sync::watch::Receiver<Option<Arc<Screen>>>,
    size: (u16, u16),
    palette: Palette,
}
impl Editor {
    pub fn attach(
        s: &Services,
        view: &ViewState,
        tab: &Tab,
        size: Size,
        visible: Arc<AtomicBool>,
    ) -> Option<Self> {
        let Tab::Terminal(env, id) = tab else {
            return None;
        };
        let terminal = tsumugi_core::tree::terminals(view.hosts.work(env))
            .iter()
            .find(|t| t.id == *id && editor(t.program))?;
        let socket = tsumugi_model::paths::neovim_socket(tsumugi_sys::euid(), terminal.resource_id);
        let (send, mut commands) = unbounded_channel();
        let (tx, frames) = tokio::sync::watch::channel(None);
        let ctx = s.ctx.clone();
        let mut palette = s.palette.clone();
        s.runtime.spawn(async move {
            let wake = Arc::new(tokio::sync::Notify::new());
            let signal = wake.clone();
            let connect = Gui::connect(&socket, size.cols, size.rows, move || signal.notify_one());
            let Ok(Ok(gui)) = tokio::time::timeout(Duration::from_secs(2), connect).await else {
                drop(tx);
                ctx.request_repaint();
                return;
            };
            let _ = gui.set_palette(&palette).await;
            wake.notify_one();
            loop {
                tokio::select! {
                    cmd=commands.recv()=>{
                        let result=match cmd{
                            None=>break,
                            Some(Command::Keys(k))=>gui.input(&k).await,
                            Some(Command::Text(t,pasted))=>gui.text(&t,pasted).await,
                            Some(Command::Resize(w,h))=>gui.resize(w,h).await,
                            Some(Command::Click(x,y))=>gui.click(x,y).await,
                            Some(Command::Wheel(n,x,y))=>gui.wheel(n,x,y).await,
                            Some(Command::Palette(p))=>{palette=p;gui.set_palette(&palette).await}
                        };
                        if result.is_err(){break}
                    }
                    _=wake.notified()=>{
                        if gui.ended(){break}
                        if !visible.load(Ordering::Relaxed){continue}
                        if gui.take_colour_change(){let _=gui.set_palette(&palette).await;}
                        if tx.send(Some(Arc::new(gui.screen()))).is_err(){break}
                        ctx.request_repaint();
                    }
                }
            }
            drop(tx);
            ctx.request_repaint();
        });
        Some(Self {
            send,
            frames,
            size: (size.cols, size.rows),
            palette: s.palette.clone(),
        })
    }
    pub fn ended(&self) -> bool {
        self.frames.has_changed().is_err()
    }
    pub fn ready(&self) -> bool {
        !self.ended() && self.frames.borrow().is_some()
    }
    pub fn effect(&self, e: &Effect) -> bool {
        if !self.ready() {
            return false;
        }
        let command = match e {
            Effect::PaneKey(k) | Effect::PaneScrollKey(k) => {
                let Some(k) = notation(k) else { return true };
                Command::Keys(k)
            }
            Effect::PaneText { text, pasted } => Command::Text(text.clone(), *pasted),
            Effect::PaneWheel(lines) => Command::Wheel(*lines, 0, 0),
            _ => return false,
        };
        let _ = self.send.send(command);
        true
    }
    pub fn click(&self, x: usize, y: usize) {
        let _ = self.send.send(Command::Click(x, y));
    }
    pub fn wheel(&self, n: i32, x: usize, y: usize) {
        let _ = self.send.send(Command::Wheel(n, x, y));
    }
    pub fn show(
        &mut self,
        ui: &egui::Ui,
        rect: Rect,
        size: Size,
        palette: &Palette,
        preedit: &str,
    ) -> Option<Option<(usize, usize)>> {
        if self.palette != *palette {
            self.palette = palette.clone();
            let _ = self.send.send(Command::Palette(palette.clone()));
        }
        if self.size != (size.cols, size.rows) {
            self.size = (size.cols, size.rows);
            let _ = self.send.send(Command::Resize(size.cols, size.rows));
        }
        let frame = self.frames.borrow_and_update().clone()?;
        reader::paint(ui, rect, size, &frame, preedit);
        Some(frame.caret)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ordinary_terminals_never_request_an_editor_socket() {
        assert!(!editor(TerminalProgram::Shell));
        assert!(!editor(TerminalProgram::Command));
        assert!(editor(TerminalProgram::Neovim));
    }
}
