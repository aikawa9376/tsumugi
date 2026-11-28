//! The work machines this computer keeps, as the Settings window lists
//! them: each one's name, where it is reached, a test of that connection,
//! and forgetting it. A machine is paired where a repository on it is added.

use dioxus::prelude::*;
use tsumugi_connect::Target;
use tsumugi_connect::environments::{Catalog, Environment};
use tsumugi_model::EnvironmentId;

use crate::components::{
    Button, ConfirmInline, SettingGroup, SettingRow, SettingsError, TextField,
};
use crate::environments;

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
    catalog
        .environments
        .iter()
        .filter(|e| !e.archived && matches!(e.target, Target::Native { .. }))
        .cloned()
        .collect()
}

#[component]
pub(super) fn MachinesPane() -> Element {
    let mut catalog = use_signal(|| Catalog::load(&Catalog::path()));
    let mut error = use_signal(|| None::<String>);
    let mut notice = use_signal(|| None::<String>);
    let mut checking = use_signal(|| None::<String>);
    let mut forgetting = use_signal(|| None::<String>);
    // A machine paired in the main window while this is open should show up
    // here without opening it again.
    use_future(move || async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            let fresh = Catalog::load(&Catalog::path());
            let revision = |c: &Result<Catalog, String>| c.as_ref().ok().map(|c| c.revision);
            if revision(&fresh) != revision(&catalog.peek()) {
                catalog.set(fresh);
            }
        }
    });
    let machines = catalog.read().as_ref().map(kept).unwrap_or_default();
    rsx! {
        if let Err(why) = &*catalog.read() { SettingsError { "{why}" } }
        SettingGroup {
            if machines.is_empty() {
                SettingRow { label: "None", hint: "Add a repository on another machine to a project, from its +, to pair with that machine." }
            }
            for machine in machines {
                SettingRow { key: "{machine.id}", label: machine.name.clone(), hint: reached_at(&machine.target),
                    TextField {
                        aria_label: "Machine name",
                        value: machine.name.clone(),
                        onchange: {
                            let id = EnvironmentId::new(&machine.id);
                            move |name: String| {
                                notice.set(None);
                                let seen = catalog.read().as_ref().map_or(0, |c| c.revision);
                                error.set(environments::rename(&Catalog::path(), &id, &name, seen).err());
                                catalog.set(Catalog::load(&Catalog::path()));
                            }
                        },
                    }
                    Button {
                        disabled: checking().is_some(),
                        onclick: {
                            let (id, name, target) = (machine.id.clone(), machine.name.clone(), machine.target.clone());
                            move |_| {
                                notice.set(None);
                                error.set(None);
                                checking.set(Some(id.clone()));
                                let (name, target) = (name.clone(), target.clone());
                                spawn(async move {
                                    match tsumugi_connect::check(&target).await {
                                        Ok(_) => notice.set(Some(format!("Connected to {name}."))),
                                        Err(why) => error.set(Some(why)),
                                    }
                                    checking.set(None);
                                });
                            }
                        },
                        if checking().as_deref() == Some(machine.id.as_str()) { "Checking…" } else { "Test" }
                    }
                    Button {
                        kind: "danger",
                        onclick: {
                            let id = machine.id.clone();
                            move |_| forgetting.set(Some(id.clone()))
                        },
                        "Forget…"
                    }
                }
                if forgetting().as_deref() == Some(machine.id.as_str()) {
                    ConfirmInline {
                        question: "Forget {machine.name}?",
                        confirm: "Forget",
                        onconfirm: {
                            let id = EnvironmentId::new(&machine.id);
                            move |()| {
                                forgetting.set(None);
                                error.set(environments::archive(&Catalog::path(), &id).err());
                                catalog.set(Catalog::load(&Catalog::path()));
                            }
                        },
                        onkeep: move |()| forgetting.set(None),
                        p { class: "settings-agent-note",
                            "Every window stops listing its work. Its sessions keep running there, and the projects naming its repositories keep them. Adding one of them again pairs with it again."
                        }
                    }
                }
            }
        }
        if let Some(why) = error() { SettingsError { "{why}" } }
        if let Some(text) = notice() { p { class: "settings-agent-note", role: "status", "{text}" } }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paired(id: &str, archived: bool) -> Environment {
        Environment {
            id: id.into(),
            archived,
            ..Environment::new(
                id,
                Target::Native {
                    address: format!("{id}.local:47130"),
                    server: "ab".repeat(32),
                },
            )
        }
    }

    #[test]
    fn the_machines_listed_are_the_work_machines_kept_and_not_forgotten() {
        let catalog = Catalog {
            environments: vec![
                Environment::new("Personal", Target::Local),
                paired("box", false),
                paired("old", true),
            ],
            ..Catalog::default()
        };
        assert_eq!(kept(&catalog), [paired("box", false)]);
    }

    #[test]
    fn a_machine_says_where_it_is_reached() {
        assert_eq!(
            reached_at(&paired("box", false).target),
            "At box.local:47130"
        );
    }
}
