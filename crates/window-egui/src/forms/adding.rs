//! Pairing with a work machine: one heard on the local network or at an
//! address typed, then the code shown to type on it.
use super::parts::{self, Weight};
use crate::sidebar::Draw;
use eframe::egui::{self, RichText, Ui};
use std::{future::Future, sync::mpsc};
use tokio::sync::oneshot;
use tsumugi_core::{
    actions::Action,
    msg::Msg,
    overlay::{self, Holder},
    state::ViewState,
};
use tsumugi_model::EnvironmentId;
use tsumugi_window_shared::pairing::{
    self, Catalog, Environment, Heard, Next, PairingStep, Step, Target,
};

enum Told {
    Step(PairingStep),
    Paired(Result<Target, String>),
}

/// Runs `work` on a thread of its own, so that nothing of it need be sent
/// between threads; it is given up once what `keep` pairs with is dropped.
fn run<F: Future<Output = ()>>(
    work: impl FnOnce() -> F + Send + 'static,
    given_up: oneshot::Receiver<()>,
) {
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build();
        if let Ok(runtime) = runtime {
            runtime.block_on(async {
                tokio::select! {
                    _ = given_up => {}
                    () = work() => {}
                }
            });
        }
    });
}

/// What a thread tells, and what gives it up once dropped.
type Running<T> = (mpsc::Receiver<T>, oneshot::Sender<()>);

struct Sheet {
    catalog: Result<Catalog, String>,
    step: Step,
    address: String,
    error: Option<String>,
    heard: Vec<Heard>,
    looking: Option<Running<Result<Vec<Heard>, String>>>,
    /// The machine marked for the keys.
    selected: Option<usize>,
    choose: bool,
    pairing: Option<Running<Told>>,
    shown: Option<PairingStep>,
    /// Kept past the next code, so the person knows why the code changed.
    mismatched: bool,
}

impl Sheet {
    fn new(ctx: &egui::Context, again: Option<(String, String)>) -> Self {
        let mut sheet = Self {
            catalog: Catalog::load(&Catalog::path()),
            step: Step::Where,
            address: String::new(),
            error: None,
            heard: Vec::new(),
            looking: None,
            selected: None,
            choose: false,
            pairing: None,
            shown: None,
            mismatched: false,
        };
        if let Some((address, name)) = again {
            sheet.step = Step::Pair {
                address: address.clone(),
                name,
            };
            sheet.pair(ctx, address);
        } else {
            sheet.look(ctx);
        }
        sheet
    }

    fn look(&mut self, ctx: &egui::Context) {
        if self.looking.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let (keep, given_up) = oneshot::channel();
        let ctx = ctx.clone();
        run(
            move || async move {
                let _ = tx.send(pairing::discover().await);
                ctx.request_repaint();
            },
            given_up,
        );
        self.looking = Some((rx, keep));
    }

    fn pair(&mut self, ctx: &egui::Context, address: String) {
        self.stop();
        let (tx, rx) = mpsc::channel();
        let (keep, given_up) = oneshot::channel();
        let ctx = ctx.clone();
        run(
            move || async move {
                let result = pairing::pair_with(&address, None, |step| {
                    let _ = tx.send(Told::Step(step));
                    ctx.request_repaint();
                })
                .await;
                let _ = tx.send(Told::Paired(result));
                ctx.request_repaint();
            },
            given_up,
        );
        self.pairing = Some((rx, keep));
    }

    fn stop(&mut self) {
        self.pairing = None;
        self.shown = None;
        self.mismatched = false;
    }

    fn go(&mut self, ctx: &egui::Context, draw: &mut Draw<'_>, next: Next) {
        self.error = None;
        match next {
            Next::Kept(kept) => done(draw, &kept),
            Next::Keep { target, name } => {
                let path = Catalog::path();
                let moved = Catalog::load(&path).ok().and_then(|catalog| match &target {
                    Target::Native { server, address } => {
                        pairing::of_machine(&catalog, |_, kept| kept == server)
                            .filter(|kept| kept.target != target)
                            .map(|kept| (EnvironmentId::new(&kept.id), address.clone()))
                    }
                    Target::Local => None,
                });
                match pairing::add(&path, &name, target) {
                    Ok(kept) => {
                        if let Some((id, address)) = moved {
                            draw.state.move_remote(&id, &address);
                        }
                        done(draw, &kept);
                    }
                    Err(why) => self.error = Some(why),
                }
            }
            Next::Step(step) => {
                if let Step::Pair { address, .. } = &step {
                    let address = address.clone();
                    self.pair(ctx, address);
                }
                self.step = step;
            }
        }
    }

    fn receive(&mut self, ctx: &egui::Context, draw: &mut Draw<'_>) {
        if let Some(found) = self.looking.as_ref().and_then(|(rx, _)| rx.try_recv().ok()) {
            self.looking = None;
            match found {
                Ok(found) => self.heard = found,
                Err(why) => self.error = Some(why),
            }
        }
        while let Some(told) = self.pairing.as_ref().and_then(|(rx, _)| rx.try_recv().ok()) {
            match told {
                Told::Step(step) => {
                    self.mismatched |= step == PairingStep::Mismatched;
                    self.shown = Some(step);
                }
                Told::Paired(Ok(target)) => {
                    self.pairing = None;
                    self.catalog = Catalog::load(&Catalog::path());
                    let Step::Pair { name, .. } = &self.step else {
                        continue;
                    };
                    match &self.catalog {
                        Ok(catalog) => {
                            if let Target::Native { server, .. } = &target
                                && let Some(kept) =
                                    pairing::of_machine(catalog, |_, kept| kept == server)
                            {
                                draw.state.retry_remote(&EnvironmentId::new(&kept.id));
                            }
                            let next = pairing::paired(catalog, target, name);
                            self.go(ctx, draw, next);
                        }
                        Err(why) => self.error = Some(why.clone()),
                    }
                }
                Told::Paired(Err(why)) => {
                    self.pairing = None;
                    self.error = Some(why);
                }
            }
        }
    }

    /// Takes a key that moves among the machines or chooses one.
    fn key(&mut self, editing: bool, view: &ViewState, event: &egui::Event) -> bool {
        let egui::Event::Key {
            key,
            modifiers,
            pressed: true,
            ..
        } = event
        else {
            return false;
        };
        let arrow = matches!(key, egui::Key::ArrowUp | egui::Key::ArrowDown);
        if self.step != Step::Where || (editing && !arrow && !modifiers.ctrl) {
            return false;
        }
        let code = crate::input::key(*key, *modifiers);
        let count = self.heard.len();
        match overlay::action_over(&view.chrome.keymap, Holder::Adding, &code) {
            Some(Action::OverlayDown) if count > 0 => {
                self.selected = Some(self.selected.map_or(0, |at| (at + 1) % count));
            }
            Some(Action::OverlayUp) if count > 0 => {
                self.selected = Some(
                    self.selected
                        .map_or(count - 1, |at| (at + count - 1) % count),
                );
            }
            Some(Action::OverlayChoose) if !editing => self.choose = true,
            _ => return false,
        }
        true
    }

    fn places(&mut self, ui: &mut Ui, draw: &mut Draw<'_>, editing: &mut bool) {
        let theme = draw.theme;
        let catalog = self.catalog.clone().unwrap_or_default();
        let mut next = None;
        ui.horizontal(|ui| {
            parts::section(ui, theme, "On this network");
            let idle = self.looking.is_none();
            if parts::button(ui, theme, Weight::Plain, "Look again", idle) {
                self.look(ui.ctx());
            }
        });
        let choose = std::mem::take(&mut self.choose);
        for (at, found) in self.heard.iter().enumerate() {
            let leads = pairing::heard(&catalog, found);
            let go = match leads {
                Next::Kept(_) => "Paired",
                _ => "Pair →",
            };
            let text = format!(
                "{} — {} · key {}    {go}",
                found.name, found.address, found.key
            );
            let marked = self.selected == Some(at);
            if crate::forms::parts::option(ui, theme, marked, text).clicked() || (choose && marked)
            {
                next = Some(leads);
            }
        }
        if self.heard.is_empty() {
            let none = if self.looking.is_some() {
                "Looking for work machines…"
            } else {
                "No work machine announced itself on this network. Type its address below instead."
            };
            parts::note(ui, theme, none);
        }
        parts::section(ui, theme, "Or by address");
        let label = "Work machine address (work-box.local:47130)";
        let field = parts::field(ui, theme, editing, label, &mut self.address, 1);
        let entered = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let pressed = parts::button(ui, theme, Weight::Primary, "Pair", true);
        if (entered || pressed) && !self.address.trim().is_empty() {
            next = Some(pairing::typed(&catalog, &self.address));
        }
        if let Some(next) = next {
            self.go(ui.ctx(), draw, next);
        }
    }

    fn code(&self, ui: &mut Ui, draw: &Draw<'_>, name: &str) {
        let theme = draw.theme;
        match &self.shown {
            Some(PairingStep::Shown { code }) => {
                let again = if self.mismatched {
                    "That was not the code, so this is a new one. "
                } else {
                    ""
                };
                let words =
                    format!("{again}On {name}, type this code beside this computer's request.");
                parts::note(ui, theme, &words);
                ui.label(
                    RichText::new(code.to_string())
                        .monospace()
                        .size(24.)
                        .strong(),
                );
            }
            Some(PairingStep::NotAccepting) => {
                let words = format!(
                    "{name} does not allow pairing now. On it, run `tsumugi remote pair`, or \
                     allow pairing under Accept connections in its Settings."
                );
                parts::note(ui, theme, &words);
            }
            Some(PairingStep::Mismatched) => parts::note(
                ui,
                theme,
                "That was not the code. Asking again with a new one…",
            ),
            None => {}
        }
        if self.pairing.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                parts::note(ui, theme, &format!("Waiting for {name}…"));
            });
        }
    }
}

fn done(draw: &mut Draw<'_>, kept: &Environment) {
    draw.state.refresh_catalog();
    draw.out.push(Msg::AddingPaired);
    if kept.archived {
        draw.out.push(Msg::Notice(format!(
            "{} is removed; restore it first",
            kept.name
        )));
    }
}

#[derive(Default)]
pub struct Form(Option<Sheet>);

impl Form {
    pub fn key(&mut self, editing: bool, view: &ViewState, event: &egui::Event) -> bool {
        self.0
            .as_mut()
            .is_some_and(|sheet| sheet.key(editing, view, event))
    }

    pub fn show(&mut self, ctx: &egui::Context, draw: &mut Draw<'_>, editing: &mut bool) {
        if !draw.state.view.overlays.adding {
            self.0 = None;
            return;
        }
        let sheet = self
            .0
            .get_or_insert_with(|| Sheet::new(ctx, draw.state.take_pair_again()));
        sheet.receive(ctx, draw);
        let (title, pairing) = match &sheet.step {
            Step::Where => ("Pair with a work machine".to_owned(), None),
            Step::Pair { name, .. } => (format!("Pair with {name}"), Some(name.clone())),
        };
        let at_pair = pairing.is_some();
        let mut back = false;
        let mut cancel = false;
        let closed = parts::Sheet::new("adding-sheet", &title).width(560.).show(
            ctx,
            draw,
            |ui, draw| {
                match &pairing {
                    None => sheet.places(ui, draw, editing),
                    Some(name) => sheet.code(ui, draw, name),
                }
                if let Some(why) = &sheet.error {
                    parts::failed(ui, draw.theme, why);
                }
            },
            |ui, draw| {
                let theme = draw.theme;
                if at_pair {
                    back = parts::button(ui, theme, Weight::Plain, "Back", true);
                }
                cancel = parts::button(ui, theme, Weight::Plain, "Cancel", true);
            },
        );
        if back {
            sheet.stop();
            sheet.error = None;
            sheet.step = Step::Where;
            sheet.look(ctx);
        }
        if cancel || closed {
            draw.out.push(Msg::AddingClose);
        }
    }
}
