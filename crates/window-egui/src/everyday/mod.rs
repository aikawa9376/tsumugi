//! Daily desktop actions shared by the panes.
use crate::{chrome, client::State, part::Part, sidebar::Draw};
use eframe::egui;
use std::{fs, path::PathBuf};
use tsumugi_core::{effect::Effect, msg::Msg, overlay::context_menu::Target, tree::Organize};

mod alerts;
#[cfg(test)]
mod tests;

#[derive(Default)]
struct Stage {
    restored: bool,
    alerts: alerts::Alerts,
    anchor: Option<egui::Pos2>,
}

fn path(name: &str) -> PathBuf {
    tsumugi_model::paths::instance_state()
        .join("egui")
        .join(name)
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
            Effect::TakeSuggestion {
                ref key,
                ref tab,
                no_images,
                hands_back,
                ..
            } => {
                use tsumugi_core::prompt::tab::{PromptTab, TabGoes};
                let tab = tab.as_ref()?;
                let pane = state.terminals.live(tab);
                let route = PromptTab {
                    session: pane.is_some(),
                    empty: no_images && state.editors.empty(tab),
                    hands_back,
                };
                let Some(pane) = pane.filter(|_| route.goes() != TabGoes::Neovim) else {
                    return Some(effect);
                };
                out.push(Msg::InputMayHold(tab.clone()));
                pane.key(key);
            }
            Effect::NotifyWaiting(told) | Effect::NotifyNotices(told) => {
                self.alerts.pending.extend(told)
            }
            Effect::KeepMutes(mutes) => save("notice-mutes.json", mutes.to_json(), out),
            Effect::OpenTreeMenu(row) => chrome::menu::open(
                self.anchor.unwrap_or(egui::pos2(32., 96.)),
                Target::Row(row),
                out,
            ),
            Effect::KeepOrganize(tree) => save("tree-organize.json", tree.to_json(), out),
            other => return Some(other),
        }
        None
    }
    fn show(&mut self, ctx: &egui::Context, draw: &mut Draw<'_>) {
        self.alerts.show(ctx, draw.state);
        self.anchor = ctx.data(|d| d.get_temp(anchor()));
        if !std::mem::replace(&mut self.restored, true) {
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
