//! The work machines this computer keeps: each one's name, where it is
//! reached, a test of that connection, and forgetting it.
use super::widgets::Cx;
use crate::forms::parts::{self, Weight, button, note};
use eframe::egui::{self, RichText, Ui};
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};
use tsumugi_connect::{
    Target,
    environments::{Catalog, Environment},
};
use tsumugi_model::EnvironmentId;
use tsumugi_window_shared::environments::{archive, rename};

/// Where `target` is reached, as its row says.
fn reached_at(target: &Target) -> String {
    match target {
        Target::Local => "This computer".into(),
        Target::Native { address, .. } => format!("At {address}"),
    }
}

/// The work machines `catalog` keeps, as they are listed: those forgotten
/// and this computer's own work are not.
fn kept(catalog: &Catalog) -> Vec<Environment> {
    let listed = catalog.environments.iter();
    let listed = listed.filter(|e| !e.archived && matches!(e.target, Target::Native { .. }));
    listed.cloned().collect()
}

/// How often a machine paired elsewhere is looked for while the page shows.
const LOOK: Duration = Duration::from_secs(1);

/// What a change or a test came to: done, or why not.
type Said = Result<String, String>;

pub struct Machines {
    catalog: Option<(Instant, Result<Catalog, String>)>,
    /// The name being written, and of which machine.
    naming: Option<(String, String)>,
    forgetting: Option<String>,
    checking: Option<String>,
    answers: (mpsc::Sender<Said>, mpsc::Receiver<Said>),
    /// What the last change or test came to.
    said: Option<Said>,
}

impl Default for Machines {
    fn default() -> Self {
        Self {
            catalog: None,
            naming: None,
            forgetting: None,
            checking: None,
            answers: mpsc::channel(),
            said: None,
        }
    }
}

impl Machines {
    pub fn show(&mut self, ui: &mut Ui, cx: &mut Cx<'_, '_>) {
        let theme = cx.theme();
        if let Ok(answer) = self.answers.1.try_recv() {
            self.checking = None;
            self.said = Some(answer);
        }
        if self
            .catalog
            .as_ref()
            .is_none_or(|(at, _)| at.elapsed() >= LOOK)
        {
            self.catalog = Some((Instant::now(), Catalog::load(&Catalog::path())));
        }
        ui.ctx().request_repaint_after(LOOK);
        let (machines, seen) = match &self.catalog {
            Some((_, Ok(catalog))) => (kept(catalog), catalog.revision),
            Some((_, Err(why))) => {
                parts::card_failed(ui, theme, why);
                (Vec::new(), 0)
            }
            None => (Vec::new(), 0),
        };
        if machines.is_empty() {
            parts::row(
                ui,
                theme,
                "None",
                "Add a repository on another machine to a project, from its +, to pair with that machine.",
                |_| {},
            );
        }
        let mut changed = false;
        for machine in &machines {
            let id = EnvironmentId::new(&machine.id);
            let written = self.naming.as_ref().filter(|(of, _)| *of == machine.id);
            let mut name = written.map_or_else(|| machine.name.clone(), |(_, n)| n.clone());
            let (mut test, mut forget, mut retry, mut left) = (false, false, false, false);
            let checking = self.checking.as_deref() == Some(machine.id.as_str());
            let idle = self.checking.is_none();
            let linked = cx.draw.state.reaches(&id);
            let standing = linked.then(|| cx.draw.state.standing(&id));
            let retryable = matches!(
                cx.draw.state.reach(&id),
                tsumugi_core::overlay::context_menu::Reach::Machine { retryable: true }
            );
            let sub = match standing {
                Some(standing) => format!("{} · {}", reached_at(&machine.target), standing.words()),
                None => reached_at(&machine.target),
            };
            let edited = parts::row(ui, theme, &machine.name, &sub, |ui| {
                forget = button(ui, theme, Weight::Danger, "Forget…", true);
                if retryable {
                    retry = button(ui, theme, Weight::Plain, "Retry", true);
                }
                let label = if checking { "Checking…" } else { "Test" };
                test = button(ui, theme, Weight::Plain, label, idle);
                let response = ui.add(
                    egui::TextEdit::singleline(&mut name)
                        .id_salt(&machine.id)
                        .desired_width(180.)
                        .margin(egui::Margin::ZERO)
                        .frame(parts::boxed(theme)),
                );
                response.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Machine name")
                });
                left = response.lost_focus();
                response.changed()
            });
            if edited {
                self.naming = Some((machine.id.clone(), name.clone()));
            }
            if left
                && self
                    .naming
                    .as_ref()
                    .is_some_and(|(of, _)| *of == machine.id)
            {
                self.naming = None;
                self.said = rename(&Catalog::path(), &id, &name, seen).err().map(Err);
                changed = true;
            }
            if retry {
                cx.draw.state.retry_remote(&id);
            }
            if test {
                self.said = None;
                self.checking = Some(machine.id.clone());
                let (name, target) = (machine.name.clone(), machine.target.clone());
                cx.spawn(ui, &self.answers.0, async move {
                    let reached = tsumugi_connect::check(&target).await;
                    reached.map(|_| format!("Connected to {name}."))
                });
            }
            if forget {
                self.forgetting = Some(machine.id.clone());
            }
            if self.forgetting.as_deref() == Some(machine.id.as_str()) {
                parts::card_item(ui, theme, |ui| {
                    egui::Frame::new()
                    .stroke((1., theme.var("--fail")))
                    .corner_radius(8.)
                    .inner_margin(12.)
                    .show(ui, |ui| {
                        let asks = format!("Forget {}?", machine.name);
                        ui.label(RichText::new(asks).font(crate::theme::bold(13.)));
                        note(
                            ui,
                            theme,
                            "Every window stops listing its work. Its sessions keep running there, and the projects naming its repositories keep them. Adding one of them again pairs with it again.",
                        );
                        ui.horizontal(|ui| {
                            if button(ui, theme, Weight::Danger, "Forget", true) {
                                self.forgetting = None;
                                self.said = archive(&Catalog::path(), &id).err().map(Err);
                                changed = true;
                            }
                            if button(ui, theme, Weight::Plain, "Keep", true) {
                                self.forgetting = None;
                            }
                        });
                    });
                });
            }
        }
        if changed {
            self.catalog = None;
            cx.draw.state.refresh_catalog();
        }
        match &self.said {
            Some(Ok(said)) => parts::card_note(ui, theme, said),
            Some(Err(why)) => parts::card_failed(ui, theme, why),
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_machines_listed_are_the_work_machines_kept_and_not_forgotten() {
        let paired = |id: &str, archived| Environment {
            id: id.into(),
            archived,
            ..Environment::new(
                id,
                Target::Native {
                    address: format!("{id}.local:47130"),
                    server: "ab".repeat(32),
                },
            )
        };
        let catalog = Catalog {
            environments: vec![
                Environment::new("Personal", Target::Local),
                paired("box", false),
                paired("old", true),
            ],
            ..Catalog::default()
        };
        assert_eq!(kept(&catalog), [paired("box", false)]);
        assert_eq!(
            reached_at(&paired("box", false).target),
            "At box.local:47130"
        );
    }
}
