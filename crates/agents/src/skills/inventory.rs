//! Every skill on a work machine: where the places are, what each holds and
//! where it came from, what one says, and how a shipped one is put in or a
//! skill taken out. Plain data in and out, so a window and a phone are told
//! the same.

use std::io::Read;
use std::path::{Path, PathBuf};

use tsumugi_model::skills::{
    Origin, PlaceKind, ShippedOutcome, ShippedSkill, ShippedStanding, SkillDeleted, SkillEntry,
    SkillInventory, SkillPlace, SkillPreview,
};

use super::{FILE, Shipped, Standing, Status, apply, plan, standing};

/// The most of a `SKILL.md` a preview carries.
pub const MAX_PREVIEW: usize = 256 * 1024;

/// What a skill leaves in its own folder to say where it came from.
pub(super) const PROVENANCE: &str = ".tsumugi-source.json";

/// The folders of the profiles' agents that share one, with the profiles.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileFolder {
    pub profiles: Vec<String>,
    pub folder: PathBuf,
}

/// A repository or a bot, as the place's label.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Labeled {
    pub label: String,
    pub path: PathBuf,
}

/// Where the skills may be, as the work host knows them.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Sources {
    pub home: PathBuf,
    pub profiles: Vec<ProfileFolder>,
    /// The roots of the repositories of the projects.
    pub repositories: Vec<Labeled>,
    /// The homes of the bots.
    pub bots: Vec<Labeled>,
}

/// The folders under a repository in which agents look for skills.
const REPOSITORY_FOLDERS: [&str; 2] = [".agents/skills", ".claude/skills"];

fn kind_name(kind: PlaceKind) -> &'static str {
    match kind {
        PlaceKind::Profile => "profile",
        PlaceKind::Common => "common",
        PlaceKind::Repository => "repository",
        PlaceKind::Bot => "bot",
    }
}

fn place(kind: PlaceKind, label: String, folder: PathBuf, profiles: Vec<String>) -> SkillPlace {
    SkillPlace {
        id: format!("{}:{}", kind_name(kind), folder.display()),
        kind,
        label,
        exists: std::fs::symlink_metadata(&folder).is_ok(),
        folder,
        profiles,
    }
}

/// The common folder several agents read, under `home`.
pub fn common_folder(home: &Path) -> PathBuf {
    home.join(".agents").join("skills")
}

/// The places: the profiles' folders, the common one, the repositories' and
/// the bots'. A folder is one place however it was reached.
pub fn places(sources: &Sources) -> Vec<SkillPlace> {
    let common = common_folder(&sources.home);
    let mut found: Vec<SkillPlace> = Vec::new();
    let mut shared: Vec<String> = Vec::new();
    let add = |found: &mut Vec<SkillPlace>, candidate: SkillPlace| {
        if !found.iter().any(|p| p.folder == candidate.folder) {
            found.push(candidate);
        }
    };
    for group in &sources.profiles {
        if group.folder == common {
            shared.extend(group.profiles.iter().cloned());
            continue;
        }
        add(
            &mut found,
            place(
                PlaceKind::Profile,
                group.profiles.join(", "),
                group.folder.clone(),
                group.profiles.clone(),
            ),
        );
    }
    add(
        &mut found,
        place(PlaceKind::Common, "Common".into(), common, shared),
    );
    for repository in &sources.repositories {
        for folder in REPOSITORY_FOLDERS {
            add(
                &mut found,
                place(
                    PlaceKind::Repository,
                    format!("{} ({folder})", repository.label),
                    repository.path.join(folder),
                    Vec::new(),
                ),
            );
        }
    }
    for bot in &sources.bots {
        add(
            &mut found,
            place(
                PlaceKind::Bot,
                bot.label.clone(),
                bot.path.join("skills"),
                Vec::new(),
            ),
        );
    }
    found
}

/// `name` as the one folder of a skill in a place, or why it is not.
pub fn folder_name(name: &str) -> Result<&str, String> {
    let bad = name.is_empty()
        || name.len() > 128
        || name.starts_with('.')
        || name
            .chars()
            .any(|c| c == '/' || c == '\\' || c.is_control());
    if bad {
        Err(format!("`{name}` is not the name of a skill folder"))
    } else {
        Ok(name)
    }
}

fn find<'a>(places: &'a [SkillPlace], id: &str) -> Result<&'a SkillPlace, String> {
    places
        .iter()
        .find(|p| p.id == id)
        .ok_or_else(|| format!("`{id}` is not a place skills are kept in"))
}

/// The description in a `SKILL.md`'s front matter, also when it is a folded
/// or literal block.
pub(super) fn describe(markdown: &str) -> String {
    let Some(rest) = markdown.strip_prefix("---\n") else {
        return String::new();
    };
    let Some((head, _)) = rest.split_once("\n---") else {
        return String::new();
    };
    let mut lines = head.lines();
    while let Some(line) = lines.next() {
        let Some(value) = line.strip_prefix("description:") else {
            continue;
        };
        let value = value.trim();
        if !matches!(value, "" | ">" | "|" | ">-" | "|-" | ">+" | "|+") {
            return value.trim_matches(['"', '\'']).to_string();
        }
        let block: Vec<&str> = lines
            .take_while(|l| l.starts_with(' ') || l.starts_with('\t') || l.is_empty())
            .map(str::trim)
            .collect();
        return block.join(" ").trim().to_string();
    }
    String::new()
}

/// The first `limit` bytes of `path` and the file's whole size; the file
/// is read as a file, whatever it is linked from.
fn read_head(path: &Path, limit: usize) -> std::io::Result<(Vec<u8>, u64)> {
    let file = std::fs::File::open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(std::io::Error::other("not a file"));
    }
    let mut bytes = Vec::new();
    file.take(limit as u64).read_to_end(&mut bytes)?;
    Ok((bytes, meta.len()))
}

/// What the `skills` CLI recorded: skill name to the repository it came from.
pub(super) fn lock(file: &Path) -> Vec<(String, String)> {
    let Ok((bytes, _)) = read_head(file, 1 << 20) else {
        return Vec::new();
    };
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
        return Vec::new();
    };
    value["skills"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(name, entry)| Some((name.clone(), entry["source"].as_str()?.to_string())))
        .collect()
}

/// What tsumugi recorded in an external skill's folder.
fn provenance(folder: &Path) -> Option<(String, Option<String>)> {
    let (bytes, _) = read_head(&folder.join(PROVENANCE), 16 * 1024).ok()?;
    let value: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    Some((
        value["source"].as_str()?.to_string(),
        value["commit"].as_str().map(str::to_string),
    ))
}

fn entry(
    place: &SkillPlace,
    name: &str,
    shipped: &[Shipped],
    recorded: &[(String, String)],
) -> Option<SkillEntry> {
    let path = place.folder.join(name);
    let meta = std::fs::symlink_metadata(&path).ok()?;
    let skill = |origin, updatable, note: Option<&str>, description| SkillEntry {
        place: place.id.clone(),
        name: name.to_string(),
        description,
        path: path.clone(),
        origin,
        updatable,
        note: note.map(str::to_string),
    };
    let described = |folder: &Path| {
        read_head(&folder.join(FILE), 64 * 1024)
            .map(|(bytes, _)| describe(&String::from_utf8_lossy(&bytes)))
    };
    if meta.file_type().is_symlink() {
        let target = std::fs::read_link(&path).ok()?;
        let description = described(&path);
        return Some(skill(
            Origin::Link {
                target,
                broken: description.is_err(),
            },
            false,
            Some("A link is never written through"),
            description.unwrap_or_default(),
        ));
    }
    if !meta.is_dir() {
        return None;
    }
    let description = described(&path).ok()?;
    let known = shipped.iter().find(|s| s.name == name);
    if let Some(known) = known {
        match standing(known, &path) {
            Standing::Current => {
                return Some(skill(
                    Origin::Shipped {
                        standing: Standing::Current,
                    },
                    false,
                    Some("Up to date"),
                    description,
                ));
            }
            Standing::Released => {
                return Some(skill(
                    Origin::Shipped {
                        standing: Standing::Released,
                    },
                    true,
                    Some("A newer stub is available"),
                    description,
                ));
            }
            Standing::Edited => {
                return Some(skill(
                    Origin::EditedShipped,
                    false,
                    Some("You've changed this copy; updating it needs force"),
                    description,
                ));
            }
            Standing::Absent | Standing::Other => {}
        }
    }
    if let Some((source, commit)) = provenance(&path) {
        return Some(skill(
            Origin::External {
                source,
                manager: "tsumugi".into(),
                commit,
            },
            false,
            Some("Delete it and install it again to update it"),
            description,
        ));
    }
    if place.kind == PlaceKind::Common
        && let Some((_, source)) = recorded.iter().find(|(n, _)| n == name)
    {
        return Some(skill(
            Origin::External {
                source: source.clone(),
                manager: "skills".into(),
                commit: None,
            },
            false,
            Some("Another tool installed it; update it with that tool"),
            description,
        ));
    }
    Some(skill(Origin::Local, false, None, description))
}

/// Every skill of every place, and how each shipped skill stands.
pub fn inventory(sources: &Sources, shipped: &[Shipped]) -> SkillInventory {
    let places = places(sources);
    let recorded = lock(&sources.home.join(".agents").join(".skill-lock.json"));
    let mut entries = Vec::new();
    for place in &places {
        let Ok(read) = std::fs::read_dir(&place.folder) else {
            continue;
        };
        let mut names: Vec<String> = read
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| !n.starts_with('.'))
            .collect();
        names.sort();
        entries.extend(
            names
                .iter()
                .filter_map(|name| entry(place, name, shipped, &recorded)),
        );
    }
    let shipped = shipped
        .iter()
        .map(|skill| ShippedSkill {
            name: skill.name.clone(),
            description: skill.description.clone(),
            places: places
                .iter()
                .filter(|p| matches!(p.kind, PlaceKind::Profile | PlaceKind::Common))
                .map(|p| ShippedStanding {
                    place: p.id.clone(),
                    standing: standing(skill, &p.folder.join(&skill.name)),
                })
                .collect(),
        })
        .collect();
    SkillInventory {
        places,
        entries,
        shipped,
    }
}

/// The `SKILL.md` of the skill `name` in the place `place`.
pub fn preview(places: &[SkillPlace], place: &str, name: &str) -> Result<SkillPreview, String> {
    let file = find(places, place)?
        .folder
        .join(folder_name(name)?)
        .join(FILE);
    let (bytes, size) =
        read_head(&file, MAX_PREVIEW).map_err(|e| format!("Cannot read `{name}`: {e}"))?;
    let truncated = size > bytes.len() as u64;
    let mut text = String::from_utf8_lossy(&bytes).into_owned();
    if truncated {
        // The cut may be in the middle of a character.
        while text.ends_with('\u{fffd}') {
            text.pop();
        }
    }
    Ok(SkillPreview {
        text,
        truncated,
        bytes: size,
    })
}

/// What to put into which places.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Change {
    /// Empty for every skill.
    pub skills: Vec<String>,
    /// Place ids. Empty: for an update, every place; else every profile's
    /// folder whose agent's state folder is there.
    pub places: Vec<String>,
    /// Only where the skill is already, never adding one.
    pub update: bool,
    /// Replace a copy that is not tsumugi's untouched one, after a backup.
    pub force: bool,
}

/// Install or update shipped skills as `change` says, each place only while
/// its folder is as it was planned.
pub fn change_shipped(
    places: &[SkillPlace],
    shipped: &[Shipped],
    change: &Change,
    backups: &Path,
) -> Result<Vec<ShippedOutcome>, String> {
    let mut chosen = Vec::new();
    for name in &change.skills {
        chosen.push(
            shipped
                .iter()
                .find(|s| &s.name == name)
                .ok_or_else(|| format!("`{name}` is not a skill tsumugi ships"))?
                .clone(),
        );
    }
    if change.skills.is_empty() {
        chosen = shipped.to_vec();
    }
    let writable = |p: &&SkillPlace| matches!(p.kind, PlaceKind::Profile | PlaceKind::Common);
    let targets: Vec<&SkillPlace> = if change.places.is_empty() {
        places
            .iter()
            .filter(writable)
            .filter(|p| {
                change.update
                    || (p.kind == PlaceKind::Profile && p.folder.parent().is_some_and(Path::is_dir))
            })
            .collect()
    } else {
        let mut targets = Vec::new();
        for id in &change.places {
            let found = find(places, id)?;
            if !writable(&found) {
                return Err(
                    "Shipped skills go only to a profile's folder or the common one".into(),
                );
            }
            targets.push(found);
        }
        targets
    };
    let mut outcomes = Vec::new();
    for target in targets {
        let steps = plan(&chosen, &target.folder, change.update, change.force);
        for outcome in apply(&chosen, &steps, backups) {
            outcomes.push(ShippedOutcome {
                skill: outcome.step.skill,
                place: target.id.clone(),
                folder: outcome.step.folder,
                standing: outcome.step.standing,
                action: outcome.step.action,
                status: outcome.status,
                reason: outcome.step.reason.map(str::to_string),
                backup: outcome.backup,
                error: outcome.error,
            });
        }
    }
    Ok(outcomes)
}

/// Whether `outcomes` left something failed or changed meanwhile.
pub fn failed(outcomes: &[ShippedOutcome]) -> bool {
    outcomes
        .iter()
        .any(|o| matches!(o.status, Status::Failed | Status::Changed))
}

/// Take the skill `name` out of `place`. A link is removed alone, never what
/// it points to. A shipped copy nobody changed is removed, since installing
/// it brings it back; any other skill is moved to `backups` whole.
pub fn delete(
    places: &[SkillPlace],
    place: &str,
    name: &str,
    shipped: &[Shipped],
    backups: &Path,
) -> Result<SkillDeleted, String> {
    let path = find(places, place)?.folder.join(folder_name(name)?);
    let meta = std::fs::symlink_metadata(&path)
        .map_err(|e| format!("There is no skill `{name}` there: {e}"))?;
    if meta.file_type().is_symlink() {
        std::fs::remove_file(&path)
            .or_else(|_| std::fs::remove_dir(&path))
            .map_err(|e| format!("Cannot remove the link: {e}"))?;
        return Ok(SkillDeleted {
            path,
            link: true,
            backup: None,
        });
    }
    if !meta.is_dir() || !path.join(FILE).is_file() {
        return Err(format!("`{name}` is not a skill folder"));
    }
    let pristine = shipped
        .iter()
        .find(|s| s.name == name)
        .is_some_and(|s| matches!(standing(s, &path), Standing::Current | Standing::Released));
    if pristine {
        std::fs::remove_dir_all(&path).map_err(|e| format!("Cannot remove `{name}`: {e}"))?;
        return Ok(SkillDeleted {
            path,
            link: false,
            backup: None,
        });
    }
    let backup = super::move_aside(&path, name, backups)
        .map_err(|e| format!("Cannot move `{name}` to a backup: {e}"))?;
    Ok(SkillDeleted {
        path,
        link: false,
        backup: Some(backup),
    })
}

#[cfg(test)]
mod tests;
