//! The sheet pairing with a work machine over the main window: one heard on
//! the local network or at an address typed, then the code shown to type on
//! it. A machine paired is kept, working in its work host's own work.

use dioxus::core::{Runtime, ScopeId, Task, current_scope_id};
use dioxus::prelude::*;
use tsumugi_connect::environments::{Catalog, Environment};
use tsumugi_connect::{Heard, PairingStep, Target};
use tsumugi_core::actions::Action;
use tsumugi_core::msg::Msg;
use tsumugi_core::overlay::{self, Holder};
use tsumugi_model::EnvironmentId;
use tsumugi_model::Key;

use crate::bridge::AppCtx;
use crate::components::{Button, Dialog, InlineField};
use crate::environments::{fresh_name, machine_name, of_machine};
use crate::icons::{Icon, IconView};

/// How far pairing has come.
#[derive(Debug, Clone, PartialEq)]
enum Step {
    Where,
    /// Pairing with the work machine at `address`, called `name`.
    Pair {
        address: String,
        name: String,
    },
}

/// Where a choice leads: to pairing, to a machine kept already, or to
/// keeping the one just paired.
#[derive(Debug, Clone, PartialEq)]
enum Next {
    Step(Step),
    Kept(Environment),
    /// Keep the work machine `target` reaches as `name`: the one kept for it
    /// already, moved there and listed again when it was forgotten, or else
    /// a new one.
    Keep {
        target: Target,
        name: String,
    },
}

/// Where the work machine `heard` on the network leads: to the one kept
/// for it, or else to pairing.
fn heard(catalog: &Catalog, heard: &Heard) -> Next {
    machine(
        of_machine(catalog, |_, server| server.starts_with(&heard.key)),
        Step::Pair {
            address: heard.address.clone(),
            name: heard.name.clone(),
        },
    )
}

/// Where the work machine at the `address` typed leads, as [`heard`] does
/// for one known by that address.
fn typed(catalog: &Catalog, address: &str) -> Next {
    let address = address.trim();
    machine(
        of_machine(catalog, |kept, _| kept == address),
        Step::Pair {
            address: address.into(),
            name: machine_name(address),
        },
    )
}

fn machine(kept: Option<&Environment>, pairing: Step) -> Next {
    match kept.filter(|kept| !kept.archived) {
        Some(kept) => Next::Kept(kept.clone()),
        None => Next::Step(pairing),
    }
}

/// What pairing with the work machine `target` reaches, heard or typed as
/// `name`, keeps: the machine under the name this computer gave it before,
/// or else under `name`.
fn paired(catalog: &Catalog, target: Target, name: &str) -> Next {
    let before = match &target {
        Target::Native { server, .. } => of_machine(catalog, |_, kept| kept == server),
        Target::Local => None,
    };
    let name = match before {
        Some(kept) => kept.name.clone(),
        None => fresh_name(catalog, name),
    };
    Next::Keep { target, name }
}

/// A key while the sheet holds the keys: its options are the sheet's own, so
/// moving among them and choosing one is done here, as the bindings over the
/// window say; every other key is the view state's.
pub(crate) fn take_key(app: AppCtx, key: Key) {
    let keymap = app.chrome.read().keymap.clone();
    match overlay::action_over(&keymap, Holder::Adding, &key) {
        Some(Action::OverlayDown) => step_option(1),
        Some(Action::OverlayUp) => step_option(-1),
        Some(Action::OverlayChoose) => {
            document::eval(
                "document.querySelector('.adding-sheet .adding-option.selected')?.click();",
            );
        }
        _ => app.dispatch(Msg::HeldKey(key)),
    }
}

/// Mark the option `delta` from the one marked, going round at either end.
fn step_option(delta: i32) {
    document::eval(&format!(
        "(() => {{
           const all = [...document.querySelectorAll('.adding-sheet .adding-option:not([disabled])')];
           if (!all.length) return;
           const at = all.findIndex((o) => o.classList.contains('selected'));
           all.forEach((o) => o.classList.remove('selected'));
           const next = at < 0 ? ({delta} > 0 ? 0 : all.length - 1) : (at + {delta} + all.length) % all.length;
           all[next].classList.add('selected');
           all[next].scrollIntoView({{ block: 'nearest' }});
         }})();"
    ));
}

/// The sheet, while the view state holds it open.
#[component]
pub(crate) fn AddingSheet() -> Element {
    let app = use_context::<AppCtx>();
    let open = app.overlays.read().adding;
    rsx! {
        if open {
            Sheet {}
        }
    }
}

/// What the sheet holds, which each step changes. Its tasks end with it.
#[derive(Clone, Copy)]
struct Adding {
    app: AppCtx,
    /// The sheet's, so pairing outlives the step that started it.
    scope: ScopeId,
    catalog: Signal<Result<Catalog, String>>,
    step: Signal<Step>,
    error: Signal<Option<String>>,
    pairing: Signal<Option<PairingStep>>,
    /// Kept past the next code, so the person knows why the code changed.
    mismatched: Signal<bool>,
    task: Signal<Option<Task>>,
}

impl Adding {
    fn close(self) {
        self.app.dispatch(Msg::AddingClose);
    }

    /// The machine `kept` is listed: the sheet closes, and what opened it
    /// goes on.
    fn done(self, kept: &Environment) {
        self.app.show_environment(kept);
        self.app.dispatch(Msg::AddingPaired);
    }

    fn go(mut self, next: Next) {
        self.error.set(None);
        match next {
            Next::Kept(kept) => self.done(&kept),
            Next::Keep { target, name } => {
                let path = Catalog::path();
                let moved = Catalog::load(&path).ok().and_then(|catalog| match &target {
                    Target::Native { server, address } => {
                        of_machine(&catalog, |_, kept| kept == server)
                            .filter(|kept| kept.target != target)
                            .map(|kept| (EnvironmentId::new(&kept.id), address.clone()))
                    }
                    Target::Local => None,
                });
                match crate::environments::add(&path, &name, target) {
                    Ok(kept) => {
                        if let Some((id, address)) = moved {
                            self.app.move_remote(&id, &address);
                        }
                        self.done(&kept)
                    }
                    Err(why) => self.error.set(Some(why)),
                }
            }
            Next::Step(Step::Pair { address, name }) => {
                self.step.set(Step::Pair {
                    address: address.clone(),
                    name: name.clone(),
                });
                self.pair(address, name);
            }
            Next::Step(step) => self.step.set(step),
        }
    }

    fn pair(mut self, address: String, name: String) {
        self.stop();
        let task = Runtime::current().in_scope(self.scope, || {
            spawn(async move {
                let mut pairing = self.pairing;
                let mut mismatched = self.mismatched;
                let result = tsumugi_connect::pair_with(&address, None, |step| {
                    if step == PairingStep::Mismatched {
                        mismatched.set(true);
                    }
                    pairing.set(Some(step));
                })
                .await;
                self.task.set(None);
                match result {
                    Ok(target) => {
                        let catalog = Catalog::load(&Catalog::path());
                        self.catalog.set(catalog.clone());
                        match catalog {
                            Ok(catalog) => {
                                // Its link, refused while this computer was
                                // not paired, waits to be asked again.
                                if let Target::Native { server, .. } = &target
                                    && let Some(kept) =
                                        of_machine(&catalog, |_, kept| kept == server)
                                {
                                    self.app.retry_remote(&EnvironmentId::new(&kept.id));
                                }
                                let next = paired(&catalog, target, &name);
                                self.go(next)
                            }
                            Err(why) => self.error.set(Some(why)),
                        }
                    }
                    Err(why) => self.error.set(Some(why)),
                }
            })
        });
        self.task.set(Some(task));
    }

    /// Stop pairing, forgetting how far it came.
    fn stop(mut self) {
        if let Some(task) = self.task.write().take() {
            task.cancel();
        }
        self.pairing.set(None);
        self.mismatched.set(false);
    }

    fn back(mut self) {
        self.stop();
        self.error.set(None);
        self.step.set(Step::Where);
    }
}

#[component]
fn Sheet() -> Element {
    let app = use_context::<AppCtx>();
    let adding = Adding {
        app,
        scope: current_scope_id(),
        catalog: use_signal(|| Catalog::load(&Catalog::path())),
        step: use_signal(|| Step::Where),
        error: use_signal(|| None),
        pairing: use_signal(|| None),
        mismatched: use_signal(|| false),
        task: use_signal(|| None),
    };
    use_hook(move || {
        if let Some((address, name)) = app.take_pair_again() {
            adding.go(Next::Step(Step::Pair { address, name }));
        }
    });
    let step = adding.step.read().clone();
    let (title, at) = match &step {
        Step::Where => ("Pair with a work machine".to_string(), 0),
        Step::Pair { name, .. } => (format!("Pair with {name}"), 1),
    };
    let error = adding.error.read().clone();
    rsx! {
        Dialog { kind: "adding-sheet", label: "Pair with a work machine", escapes: true, onclose: move |_| adding.close(),
            div { class: "adding-head",
                h3 { "{title}" }
                div { class: "adding-steps",
                    for (i , label) in ["Where", "Pair"].into_iter().enumerate() {
                        span { class: if i == at { "on" } else { "" }, "{label}" }
                    }
                }
            }
            div { class: "adding-body",
                match step {
                    Step::Where => rsx! { Where { adding } },
                    Step::Pair { name, .. } => rsx! { Pair { adding, name } },
                }
                if let Some(why) = error {
                    p { class: "adding-error", role: "alert", "{why}" }
                }
            }
        }
    }
}

impl PartialEq for Adding {
    fn eq(&self, other: &Self) -> bool {
        self.step == other.step
    }
}

#[component]
fn Where(adding: Adding) -> Element {
    let mut heard_now = use_signal(Vec::<Heard>::new);
    let mut looking = use_signal(|| false);
    let mut address = use_signal(String::new);
    let mut look = move || {
        if *looking.peek() {
            return;
        }
        looking.set(true);
        let mut error = adding.error;
        spawn(async move {
            match tsumugi_connect::discover().await {
                Ok(found) => heard_now.set(found),
                Err(why) => error.set(Some(why)),
            }
            looking.set(false);
        });
    };
    use_hook(look);
    let catalog = adding.catalog.read().clone().unwrap_or_default();
    let machines: Vec<(Heard, Next)> = heard_now
        .read()
        .iter()
        .map(|found| (found.clone(), heard(&catalog, found)))
        .collect();
    let pair_typed = move || {
        let typed = address.peek().clone();
        if !typed.trim().is_empty() {
            let catalog = adding.catalog.peek().clone().unwrap_or_default();
            adding.go(self::typed(&catalog, &typed));
        }
    };
    rsx! {
        div { class: "adding-label",
            span { "On this network" }
            button {
                r#type: "button",
                class: if looking() { "sidebar-tool looking" } else { "sidebar-tool" },
                title: "Look again",
                aria_label: "Look for work machines again",
                disabled: looking(),
                onclick: move |_| look(),
                IconView { icon: Icon::Refresh, size: 13 }
            }
        }
        div { class: "adding-options", role: "list", aria_busy: looking(),
            for (found , next) in machines {
                button {
                    key: "{found.key}",
                    r#type: "button",
                    role: "listitem",
                    class: "adding-option",
                    onclick: {
                        let next = next.clone();
                        move |_| adding.go(next.clone())
                    },
                    IconView { icon: Icon::Server, size: 16 }
                    span { class: "adding-option-text",
                        "{found.name}"
                        small { "{found.address} · key {found.key}" }
                    }
                    span { class: "adding-option-go",
                        match next {
                            Next::Kept(_) => "Paired",
                            _ => "Pair →",
                        }
                    }
                }
            }
            if heard_now.read().is_empty() {
                p { class: "adding-note",
                    if looking() { "Looking for work machines…" } else { "No work machine announced itself on this network. Type its address below instead." }
                }
            }
        }
        div { class: "adding-label", "Or by address" }
        div { class: "adding-address",
            InlineField {
                class: "adding-input",
                contained: true,
                aria_label: "Work machine address",
                placeholder: "work-box.local:47130",
                value: address(),
                oninput: move |text| address.set(text),
                onenter: move |()| pair_typed(),
                onkey: move |k| take_key(adding.app, k),
            }
            Button { kind: "primary", onclick: move |_| pair_typed(), "Pair" }
        }
        div { class: "dialog-actions",
            Button { onclick: move |_| adding.close(), "Cancel" }
        }
    }
}

#[component]
fn Pair(adding: Adding, name: String) -> Element {
    let pairing = adding.pairing.read().clone();
    let mismatched = *adding.mismatched.read();
    let waiting = adding.task.read().is_some();
    rsx! {
        match pairing {
            Some(PairingStep::Shown { code }) => rsx! {
                p { class: "adding-note", aria_live: "polite",
                    if mismatched { "That was not the code, so this is a new one. " }
                    "On {name}, type this code beside this computer's request."
                }
                div { class: "adding-code", "{code}" }
            },
            Some(PairingStep::NotAccepting) => rsx! {
                p { class: "adding-note", aria_live: "polite",
                    "{name} does not allow pairing now. On it, run "
                    code { "tsumugi remote pair" }
                    ", or allow pairing under Accept connections in its Settings."
                }
            },
            Some(PairingStep::Mismatched) => rsx! {
                p { class: "adding-note", aria_live: "polite", "That was not the code. Asking again with a new one…" }
            },
            None => rsx! {},
        }
        if waiting {
            p { class: "adding-note adding-waiting", span { class: "adding-spinner" } "Waiting for {name}…" }
        }
        div { class: "dialog-actions",
            Button { onclick: move |_| adding.back(), "Back" }
            Button { onclick: move |_| adding.close(), "Cancel" }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kept(id: &str, name: &str, address: &str, archived: bool) -> Environment {
        Environment {
            archived,
            ..Environment {
                id: id.into(),
                ..Environment::new(
                    name,
                    Target::Native {
                        address: address.into(),
                        server: format!("{id:0<64}"),
                    },
                )
            }
        }
    }

    fn catalog(environments: impl IntoIterator<Item = Environment>) -> Catalog {
        Catalog {
            environments: environments.into_iter().collect(),
            ..Catalog::default()
        }
    }

    fn found(name: &str, address: &str, key: &str) -> Heard {
        Heard {
            name: name.into(),
            address: address.into(),
            key: format!("{key:0<16}"),
        }
    }

    #[test]
    fn a_machine_heard_and_kept_is_paired_already_and_one_unknown_is_paired() {
        let listed = kept("aa", "Box", "box.local:47130", false);
        let catalog = catalog([listed.clone()]);
        assert_eq!(
            heard(&catalog, &found("box", "10.0.0.2:47130", "aa")),
            Next::Kept(listed)
        );
        assert_eq!(
            heard(&catalog, &found("gpu", "gpu.local:47130", "bb")),
            Next::Step(Step::Pair {
                address: "gpu.local:47130".into(),
                name: "gpu".into()
            })
        );
    }

    #[test]
    fn a_machine_forgotten_is_paired_again() {
        let removed = kept("aa", "Box", "box.local:47130", true);
        assert!(matches!(
            heard(&catalog([removed]), &found("box", "box.local:47130", "aa")),
            Next::Step(Step::Pair { .. })
        ));
    }

    #[test]
    fn an_address_typed_is_paired_named_after_its_host_unless_a_machine_is_kept_there() {
        let listed = kept("aa", "Box", "box.local:47130", false);
        let catalog = catalog([listed.clone()]);
        assert_eq!(typed(&catalog, " box.local:47130 "), Next::Kept(listed));
        assert_eq!(
            typed(&catalog, "gpu.example.com:47130"),
            Next::Step(Step::Pair {
                address: "gpu.example.com:47130".into(),
                name: "gpu.example.com".into()
            })
        );
    }

    #[test]
    fn a_machine_paired_is_kept_under_the_name_it_had_or_else_one_of_its_own() {
        let listed = kept("aa", "Box", "box.local:47130", true);
        let catalog = catalog([listed.clone()]);
        let new = Target::Native {
            address: "gpu.local:47130".into(),
            server: format!("{:0<64}", "bb"),
        };
        assert_eq!(
            paired(&catalog, new.clone(), "gpu"),
            Next::Keep {
                target: new,
                name: "gpu".into()
            }
        );
        let moved = Target::Native {
            address: "10.0.0.2:47130".into(),
            server: format!("{:0<64}", "aa"),
        };
        assert_eq!(
            paired(&catalog, moved.clone(), "box"),
            Next::Keep {
                target: moved,
                name: "Box".into()
            }
        );
    }
}
