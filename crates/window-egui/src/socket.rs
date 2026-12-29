//! This window's socket: `tsumugi editor`, run by a session asked for its
//! input, hands that input over to the prompt when this window asked for it.
use crate::{client::State, part::Part, sidebar::Draw};
use eframe::egui;
use std::{path::Path, sync::mpsc};
use tsumugi_core::{effect::Effect, msg::Msg};
use tsumugi_window_shared::{
    editor,
    window_socket::{Asked, Request, Response, claim_beside, serve, windows},
};

#[derive(Default)]
struct Socket {
    asked: Option<mpsc::Receiver<Result<Asked, String>>>,
}

pub fn part() -> Box<dyn Part> {
    Box::<Socket>::default()
}

impl Part for Socket {
    fn effect(&mut self, state: &State, effect: Effect, out: &mut Vec<Msg>) -> Option<Effect> {
        match effect {
            Effect::AskInput(tab) => {
                if let Some(pane) = state.terminals.live(&tab) {
                    pane.type_text("\x07");
                    out.push(Msg::InputAsked(tab));
                }
            }
            Effect::AskInputAfter(after) => state.background(async move {
                tokio::time::sleep(after).await;
                vec![Msg::AskInput]
            }),
            other => return Some(other),
        }
        None
    }

    fn work(&mut self, ctx: &egui::Context, draw: &mut Draw<'_>) {
        let Some(asked) = &self.asked else {
            self.asked = listen(ctx, draw);
            return;
        };
        while let Ok(asked) = asked.try_recv() {
            match asked {
                Ok((Request::Editor { path }, reply)) => {
                    let _ = reply.send(take(&path, draw));
                }
                Ok((Request::Show, reply)) if crate::DESKTOP.get().is_some() => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                    let _ = reply.send(Response::Shown);
                }
                Ok((Request::Show, reply)) => {
                    let _ = reply.send(Response::Declined);
                }
                Err(e) => draw.out.push(Msg::Status(Some(e))),
            }
        }
    }
}

fn listen(
    ctx: &egui::Context,
    draw: &mut Draw<'_>,
) -> Option<mpsc::Receiver<Result<Asked, String>>> {
    let runtime = draw.state.runtime.as_ref()?;
    let (tx, rx) = mpsc::channel();
    let ctx = ctx.clone();
    let listener = if crate::DESKTOP.get().is_some() {
        tsumugi_window_shared::window_socket::take_listener()
            .ok_or_else(|| std::io::Error::other("No window socket claimed"))
    } else {
        claim_beside(&windows()).map(|c| c.listener)
    };
    match listener {
        Ok(listener) => {
            // A missing editor script must not prevent bringing the window forward.
            match tsumugi_sys::process::executable().and_then(|p| editor::install(&p, &windows())) {
                Ok(_) => draw.out.push(Msg::EditorAnswers),
                Err(e) => draw
                    .out
                    .push(Msg::Status(Some(format!("Cannot install editor: {e}")))),
            }
            runtime.spawn(async move {
                let mut asked = match serve(listener) {
                    Ok(asked) => asked,
                    Err(e) => {
                        let _ = tx.send(Err(format!("cannot answer window requests: {e}")));
                        return ctx.request_repaint();
                    }
                };
                while let Some(asked) = asked.recv().await {
                    if tx.send(Ok(asked)).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
            });
        }
        Err(e) => {
            let _ = tx.send(Err(format!("cannot answer window requests: {e}")));
        }
    }
    Some(rx)
}

/// Moves the text a session handed its editor in `path` into the prompt,
/// leaving the file empty so its input is cleared. One this window did not
/// ask for is left alone: the user opened the editor.
fn take(path: &Path, draw: &mut Draw<'_>) -> Response {
    let Some(tab) = draw.state.view.console.pull.clone() else {
        return Response::Declined;
    };
    draw.out.push(Msg::InputTaken);
    let lines = editor::typed(&std::fs::read_to_string(path).unwrap_or_default());
    if lines.is_empty() {
        return Response::Taken(0);
    }
    if let Err(e) = std::fs::write(path, "") {
        let said = format!("cannot clear the session's input: {e}");
        draw.out.push(Msg::Status(Some(said)));
        return Response::Taken(0);
    }
    draw.state.editors.add(&tab, &lines.join("\n"));
    let n = lines.len();
    let s = if n == 1 { "" } else { "s" };
    draw.out.push(Msg::Notice(format!(
        "moved {n} line{s} from the session's input to the prompt"
    )));
    Response::Taken(n)
}
