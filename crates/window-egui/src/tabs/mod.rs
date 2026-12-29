mod bar;
mod split;

use crate::{pane_router::Router, sidebar::Draw};
use eframe::egui;
use tsumugi_core::{content::DropAt, msg::Msg};

#[derive(Default)]
pub struct Tabs {
    bar: bar::Bar,
}

impl Tabs {
    pub fn show(&mut self, ui: &mut egui::Ui, draw: &mut Draw<'_>, router: &mut Router) {
        let mut over = None;
        let mut moving = draw.state.view.content.moving.is_some();
        self.bar.show(ui, draw, &mut moving, &mut over);
        split::show(ui, draw, router, &mut over);
        if moving {
            let (pointer, down) =
                ui.input(|i| (i.pointer.interact_pos(), i.pointer.primary_down()));
            if let Some(p) = pointer {
                let at = (f64::from(p.x), f64::from(p.y));
                let target = match over {
                    Some(DropAt::Tab(i)) => Some(DropAt::Place(i)),
                    other => other,
                };
                if !draw
                    .state
                    .view
                    .content
                    .moving
                    .as_ref()
                    .is_some_and(|m| m.at == at && m.over == target)
                {
                    draw.out.push(Msg::WindowMoveOver {
                        x: at.0,
                        y: at.1,
                        over,
                    });
                }
            }
            if !down || pointer.is_none() {
                draw.out.push(Msg::WindowMoveEnd);
            }
        }
    }
}
