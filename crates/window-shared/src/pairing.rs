//! What pairing with a work machine leads to, and how a machine paired is
//! kept, for either window's sheet.
use std::path::Path;
pub use tsumugi_connect::environments::{Catalog, Environment};
pub use tsumugi_connect::{Heard, PairingStep, Target, discover, pair_with};

/// How far pairing has come.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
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
pub enum Next {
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
pub fn heard(catalog: &Catalog, heard: &Heard) -> Next {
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
pub fn typed(catalog: &Catalog, address: &str) -> Next {
    let address = address.trim();
    machine(
        of_machine(catalog, |kept, _| kept == address),
        Step::Pair {
            address: address.into(),
            name: machine_name(address),
        },
    )
}

pub fn machine(kept: Option<&Environment>, pairing: Step) -> Next {
    match kept.filter(|kept| !kept.archived) {
        Some(kept) => Next::Kept(kept.clone()),
        None => Next::Step(pairing),
    }
}

/// What pairing with the work machine `target` reaches, heard or typed as
/// `name`, keeps: the machine under the name this computer gave it before,
/// or else under `name`.
pub fn paired(catalog: &Catalog, target: Target, name: &str) -> Next {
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

/// A name for the work machine at `address`: its host, without the port, or
/// what a loopback address means.
pub fn machine_name(address: &str) -> String {
    let host = address.rsplit_once(':').map_or(address, |(host, _)| host);
    let host = host.trim_matches(['[', ']']);
    let loopback = host == "localhost"
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback());
    match loopback {
        true => "This computer's gateway".into(),
        false => host.to_string(),
    }
}

/// `base`, or `base` numbered past the names of the environments `catalog`
/// lists.
pub fn fresh_name(catalog: &Catalog, base: &str) -> String {
    let taken = |name: &str| {
        catalog
            .environments
            .iter()
            .any(|e| !e.archived && e.name == name)
    };
    (1..)
        .map(|n| match n {
            1 => base.to_string(),
            n => format!("{base} {n}"),
        })
        .find(|name| !taken(name))
        .unwrap_or_else(|| base.to_string())
}

/// The environment `catalog` keeps for the work machine whose connection
/// `reaches`, one listed before one archived. Environments on this computer
/// are never one machine's: each is one of its own.
pub fn of_machine(catalog: &Catalog, reaches: impl Fn(&str, &str) -> bool) -> Option<&Environment> {
    let mine = |e: &&Environment| matches!(&e.target, Target::Native { address, server } if reaches(address, server));
    let mut kept = catalog.environments.iter().filter(mine);
    let first = kept.clone().find(|e| !e.archived);
    first.or_else(|| kept.next())
}

/// Keep an environment named `name` for `target` in the catalog at `path`,
/// refusing to when another window saved it since it was read: the one the
/// work machine `target` reaches has already, restored when archived, or
/// else a new one.
pub fn add(path: &Path, name: &str, target: Target) -> Result<Environment, String> {
    let mut catalog = Catalog::load(path)?;
    let revision = catalog.revision;
    let known = match &target {
        Target::Native { server, .. } => {
            of_machine(&catalog, |_, kept| kept == server).map(|e| e.id.clone())
        }
        Target::Local => None,
    };
    let added = match catalog
        .environments
        .iter_mut()
        .find(|e| Some(&e.id) == known.as_ref())
    {
        Some(kept) => {
            kept.archived = false;
            kept.name = name.trim().into();
            kept.target = target;
            kept.clone()
        }
        None => {
            let new = Environment::new(name, target);
            catalog.environments.push(new.clone());
            new
        }
    };
    catalog.save(path, revision)?;
    Ok(added)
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
