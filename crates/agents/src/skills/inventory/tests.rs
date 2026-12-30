use super::*;
use crate::skills::shipped;

fn skill(folder: &Path, name: &str, text: &str) -> PathBuf {
    let dir = folder.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("SKILL.md"), text).unwrap();
    dir
}

fn doc(name: &str, description: &str) -> String {
    format!("---\nname: {name}\ndescription: {description}\n---\n\n# {name}\n")
}

struct World {
    dir: tempfile::TempDir,
}

impl World {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
        }
    }

    fn path(&self, rest: &str) -> PathBuf {
        self.dir.path().join(rest)
    }

    fn sources(&self) -> Sources {
        Sources {
            home: self.path("home"),
            profiles: vec![
                ProfileFolder {
                    profiles: vec!["claude".into(), "claude-work".into()],
                    folder: self.path("home/.claude/skills"),
                },
                ProfileFolder {
                    profiles: vec!["codex".into()],
                    folder: self.path("home/.codex/skills"),
                },
            ],
            repositories: vec![Labeled {
                label: "app".into(),
                path: self.path("repo"),
            }],
            bots: vec![Labeled {
                label: "scout (proj)".into(),
                path: self.path("bot"),
            }],
        }
    }

    fn ids(&self) -> Vec<SkillPlace> {
        places(&self.sources())
    }

    fn id(&self, folder: &str) -> String {
        self.ids()
            .into_iter()
            .find(|p| p.folder == self.path(folder))
            .unwrap_or_else(|| panic!("no place {folder}"))
            .id
    }
}

#[test]
fn profiles_that_share_a_folder_are_one_place_and_the_other_places_follow() {
    let world = World::new();
    let found = world.ids();
    let kinds: Vec<_> = found.iter().map(|p| p.kind).collect();
    assert_eq!(
        kinds,
        [
            PlaceKind::Profile,
            PlaceKind::Profile,
            PlaceKind::Common,
            PlaceKind::Repository,
            PlaceKind::Repository,
            PlaceKind::Bot,
        ]
    );
    assert_eq!(found[0].profiles, ["claude", "claude-work"]);
    assert_eq!(found[0].label, "claude, claude-work");
    assert_eq!(found[2].folder, world.path("home/.agents/skills"));
    assert_eq!(found[3].folder, world.path("repo/.agents/skills"));
    assert_eq!(found[4].folder, world.path("repo/.claude/skills"));
    assert_eq!(found[5].folder, world.path("bot/skills"));
    assert!(found.iter().all(|p| !p.exists));
}

#[test]
fn a_profile_that_reads_the_common_folder_is_listed_with_it() {
    let world = World::new();
    let mut sources = world.sources();
    sources.profiles.push(ProfileFolder {
        profiles: vec!["agy".into()],
        folder: world.path("home/.agents/skills"),
    });
    let found = places(&sources);
    let common: Vec<_> = found
        .iter()
        .filter(|p| p.kind == PlaceKind::Common)
        .collect();
    assert_eq!(common.len(), 1);
    assert_eq!(common[0].profiles, ["agy"]);
    assert_eq!(
        found
            .iter()
            .filter(|p| p.kind == PlaceKind::Profile)
            .count(),
        2
    );
}

#[test]
fn a_skill_is_listed_with_its_description_place_and_origin_and_in_a_stable_order() {
    let world = World::new();
    let claude = world.path("home/.claude/skills");
    skill(&claude, "zeta", &doc("zeta", "Does z"));
    skill(&claude, "alpha", &doc("alpha", "Does a"));
    skill(
        &claude,
        "folded",
        "---\nname: folded\ndescription: >\n  first line\n  second line\n---\n",
    );
    std::fs::create_dir_all(claude.join("no-skill-md")).unwrap();
    skill(&claude, ".hidden", &doc("hidden", "x"));
    std::fs::write(claude.join("a-file"), "x").unwrap();
    skill(
        &world.path("repo/.agents/skills"),
        "repo-skill",
        &doc("r", "R"),
    );
    skill(&world.path("bot/skills"), "bot-skill", &doc("b", "B"));

    let seen = inventory(&world.sources(), &shipped());
    let names: Vec<_> = seen
        .entries
        .iter()
        .map(|e| (e.name.as_str(), e.description.as_str()))
        .collect();
    assert_eq!(
        names,
        [
            ("alpha", "Does a"),
            ("folded", "first line second line"),
            ("zeta", "Does z"),
            ("repo-skill", "R"),
            ("bot-skill", "B"),
        ]
    );
    assert!(seen.entries.iter().all(|e| e.origin == Origin::Local));
    assert_eq!(seen.entries[0].place, world.id("home/.claude/skills"));
    assert_eq!(seen.entries[0].path, claude.join("alpha"));
    assert_eq!(seen, inventory(&world.sources(), &shipped()));
}

#[test]
fn a_shipped_skill_is_told_by_its_standing_and_an_edited_one_cannot_be_updated() {
    let world = World::new();
    let claude = world.path("home/.claude/skills");
    let all = shipped();
    let start = all.iter().find(|s| s.name == "start-session").unwrap();
    let reset = all.iter().find(|s| s.name == "bot-reset").unwrap();
    skill(&claude, &start.name, &start.stub);
    skill(
        &claude,
        &reset.name,
        "---\nname: bot-reset\ndescription: mine\n---\nmine",
    );
    let seen = inventory(&world.sources(), &all);
    let by = |name: &str| seen.entries.iter().find(|e| e.name == name).unwrap();
    assert_eq!(
        by("start-session").origin,
        Origin::Shipped {
            standing: Standing::Current
        }
    );
    assert!(!by("start-session").updatable);
    assert_eq!(by("bot-reset").origin, Origin::EditedShipped);
    assert!(!by("bot-reset").updatable);
}

#[test]
fn every_shipped_skill_stands_in_every_profile_and_the_common_place() {
    let world = World::new();
    let all = shipped();
    let start = all.iter().find(|s| s.name == "start-session").unwrap();
    skill(&world.path("home/.agents/skills"), &start.name, &start.stub);
    let seen = inventory(&world.sources(), &all);
    assert_eq!(seen.shipped.len(), all.len());
    let one = seen
        .shipped
        .iter()
        .find(|s| s.name == "start-session")
        .unwrap();
    // two profile folders and the common one, not repositories or bots
    assert_eq!(one.places.len(), 3);
    let at = |folder: &str| {
        let id = world.id(folder);
        one.places.iter().find(|p| p.place == id).unwrap().standing
    };
    assert_eq!(at("home/.claude/skills"), Standing::Absent);
    assert_eq!(at("home/.agents/skills"), Standing::Current);
}

#[cfg(unix)]
#[test]
fn a_link_is_listed_as_a_link_with_its_target_and_a_broken_one_too() {
    let world = World::new();
    let claude = world.path("home/.claude/skills");
    let real = skill(
        &world.path("elsewhere"),
        "linked",
        &doc("linked", "Via link"),
    );
    std::fs::create_dir_all(&claude).unwrap();
    std::os::unix::fs::symlink(&real, claude.join("linked")).unwrap();
    std::os::unix::fs::symlink(world.path("gone"), claude.join("dangling")).unwrap();
    let seen = inventory(&world.sources(), &shipped());
    let by = |name: &str| seen.entries.iter().find(|e| e.name == name).unwrap();
    assert_eq!(
        by("linked").origin,
        Origin::Link {
            target: real,
            broken: false
        }
    );
    assert_eq!(by("linked").description, "Via link");
    assert!(!by("linked").updatable);
    assert_eq!(
        by("dangling").origin,
        Origin::Link {
            target: world.path("gone"),
            broken: true
        }
    );
}

#[test]
fn a_skill_the_skills_cli_recorded_or_tsumugi_installed_is_external_with_its_repository() {
    let world = World::new();
    let common = world.path("home/.agents/skills");
    skill(&common, "from-cli", &doc("from-cli", "c"));
    skill(&common, "plain", &doc("plain", "p"));
    std::fs::write(
        world.path("home/.agents/.skill-lock.json"),
        r#"{"version":3,"skills":{"from-cli":{"source":"acme/tools","sourceType":"github"}}}"#,
    )
    .unwrap();
    let mine = skill(
        &world.path("repo/.agents/skills"),
        "mine",
        &doc("mine", "m"),
    );
    std::fs::write(
        mine.join(PROVENANCE),
        r#"{"source":"acme/skills","commit":"abc"}"#,
    )
    .unwrap();
    let seen = inventory(&world.sources(), &shipped());
    let by = |name: &str| seen.entries.iter().find(|e| e.name == name).unwrap();
    assert_eq!(
        by("from-cli").origin,
        Origin::External {
            source: "acme/tools".into(),
            manager: "skills".into(),
            commit: None
        }
    );
    assert!(by("mine").updatable);
    assert!(!by("from-cli").updatable);
    assert_eq!(by("plain").origin, Origin::Local);
    assert_eq!(
        by("mine").origin,
        Origin::External {
            source: "acme/skills".into(),
            manager: "tsumugi".into(),
            commit: Some("abc".into())
        }
    );
}

#[test]
fn a_preview_is_cut_at_the_cap_and_says_so() {
    let world = World::new();
    let claude = world.path("home/.claude/skills");
    skill(&claude, "short", "short text");
    skill(&claude, "long", &"é".repeat(MAX_PREVIEW));
    let found = world.ids();
    let id = world.id("home/.claude/skills");
    let short = preview(&found, &id, "short").unwrap();
    assert_eq!(
        short,
        SkillPreview {
            text: "short text".into(),
            truncated: false,
            bytes: 10
        }
    );
    let long = preview(&found, &id, "long").unwrap();
    assert!(long.truncated);
    assert_eq!(long.bytes, 2 * MAX_PREVIEW as u64);
    assert!(long.text.len() <= MAX_PREVIEW);
    assert!(long.text.chars().all(|c| c == 'é'));
}

#[test]
fn a_preview_refuses_a_name_that_is_a_path_and_a_place_that_is_not_listed() {
    let world = World::new();
    let found = world.ids();
    let id = world.id("home/.claude/skills");
    skill(&world.path("home/.claude"), "secret", "secret");
    for name in ["../secret", "a/b", "", ".", "..", ".hidden", "a\\b", "a\0b"] {
        assert!(preview(&found, &id, name).is_err(), "{name:?}");
    }
    assert!(preview(&found, "profile:/etc", "passwd").is_err());
    assert!(preview(&found, &id, "missing").is_err());
}

#[test]
fn installing_shipped_skills_answers_each_place_and_never_overwrites_an_edited_copy() {
    let world = World::new();
    std::fs::create_dir_all(world.path("home/.claude")).unwrap();
    let all = shipped();
    let backups = world.path("backups");
    let found = world.ids();
    let claude = world.id("home/.claude/skills");
    let change = Change {
        skills: vec!["start-session".into()],
        places: vec![claude.clone()],
        ..Change::default()
    };
    let done = change_shipped(&found, &all, &change, &backups).unwrap();
    assert_eq!(done.len(), 1);
    assert_eq!(
        (done[0].status, done[0].action, done[0].place.as_str()),
        (
            Status::Applied,
            super::super::Action::Write,
            claude.as_str()
        )
    );
    assert!(
        world
            .path("home/.claude/skills/start-session/SKILL.md")
            .is_file()
    );

    let edited = "---\nname: start-session\ndescription: mine\n---\nmine";
    std::fs::write(
        world.path("home/.claude/skills/start-session/SKILL.md"),
        edited,
    )
    .unwrap();
    let left = change_shipped(&found, &all, &change, &backups).unwrap();
    assert_eq!(left[0].status, Status::Left);
    assert!(left[0].reason.is_some());
    assert!(!failed(&left));
    assert_eq!(
        std::fs::read_to_string(world.path("home/.claude/skills/start-session/SKILL.md")).unwrap(),
        edited
    );

    let forced = Change {
        force: true,
        ..change
    };
    let done = change_shipped(&found, &all, &forced, &backups).unwrap();
    assert_eq!(done[0].status, Status::Applied);
    let kept = done[0].backup.clone().unwrap();
    assert_eq!(
        std::fs::read_to_string(kept.join("SKILL.md")).unwrap(),
        edited
    );
}

#[test]
fn updating_every_shipped_skill_touches_only_places_that_hold_one() {
    let world = World::new();
    let all = shipped();
    let start = all.iter().find(|s| s.name == "start-session").unwrap();
    let old = "---\nname: start-session\ndescription: old\n---\n";
    let mut older = start.clone();
    older.released.push(super::super::digest(old.as_bytes()));
    skill(&world.path("home/.codex/skills"), "start-session", old);
    let backups = world.path("backups");
    let found = world.ids();
    let swapped: Vec<Shipped> = all
        .iter()
        .map(|s| {
            if s.name == older.name {
                older.clone()
            } else {
                s.clone()
            }
        })
        .collect();
    let done = change_shipped(
        &found,
        &swapped,
        &Change {
            update: true,
            ..Change::default()
        },
        &backups,
    )
    .unwrap();
    assert_eq!(done.len(), 1, "{done:?}");
    assert_eq!(done[0].status, Status::Applied);
    assert_eq!(done[0].place, world.id("home/.codex/skills"));
    assert!(!world.path("home/.claude/skills").exists());
}

#[test]
fn shipped_skills_go_only_where_agents_read_them_and_only_those_the_build_ships() {
    let world = World::new();
    let found = world.ids();
    let all = shipped();
    let repo = world.id("repo/.agents/skills");
    let mut change = Change {
        places: vec![repo],
        ..Change::default()
    };
    assert!(change_shipped(&found, &all, &change, &world.path("b")).is_err());
    change.places = vec!["profile:/nowhere".into()];
    assert!(change_shipped(&found, &all, &change, &world.path("b")).is_err());
    change.places.clear();
    change.skills = vec!["nonexistent".into()];
    assert!(change_shipped(&found, &all, &change, &world.path("b")).is_err());
}

#[cfg(unix)]
#[test]
fn deleting_a_link_removes_the_link_and_nothing_it_points_to() {
    let world = World::new();
    let real = skill(&world.path("elsewhere"), "real", &doc("real", "r"));
    let claude = world.path("home/.claude/skills");
    std::fs::create_dir_all(&claude).unwrap();
    std::os::unix::fs::symlink(&real, claude.join("real")).unwrap();
    let found = world.ids();
    let id = world.id("home/.claude/skills");
    let done = delete(&found, &id, "real", &shipped(), &world.path("backups")).unwrap();
    assert!(done.link);
    assert_eq!(done.backup, None);
    assert!(std::fs::symlink_metadata(claude.join("real")).is_err());
    assert!(real.join("SKILL.md").is_file());
    assert!(!world.path("backups").exists());
}

#[test]
fn deleting_a_skill_moves_it_to_a_backup_whole_and_a_pristine_shipped_stub_is_removed() {
    let world = World::new();
    let claude = world.path("home/.claude/skills");
    let mine = skill(&claude, "mine", &doc("mine", "m"));
    std::fs::write(mine.join("notes.md"), "notes").unwrap();
    let start = shipped()
        .into_iter()
        .find(|s| s.name == "start-session")
        .unwrap();
    skill(&claude, "start-session", &start.stub);
    let found = world.ids();
    let id = world.id("home/.claude/skills");
    let backups = world.path("backups");

    let done = delete(&found, &id, "mine", &shipped(), &backups).unwrap();
    assert!(!done.link);
    assert!(!mine.exists());
    let kept = done.backup.unwrap();
    assert!(kept.starts_with(&backups));
    assert_eq!(
        std::fs::read_to_string(kept.join("notes.md")).unwrap(),
        "notes"
    );

    let done = delete(&found, &id, "start-session", &shipped(), &backups).unwrap();
    assert_eq!(done.backup, None);
    assert!(!claude.join("start-session").exists());
}

#[test]
fn deleting_refuses_what_is_not_a_listed_skill() {
    let world = World::new();
    let found = world.ids();
    let id = world.id("home/.claude/skills");
    let claude = world.path("home/.claude/skills");
    std::fs::create_dir_all(claude.join("empty")).unwrap();
    std::fs::write(claude.join("file"), "x").unwrap();
    let outside = skill(world.dir.path(), "outside", &doc("outside", "o"));
    let all = shipped();
    let backups = world.path("backups");
    for name in [
        "../../../outside",
        "..",
        "a/b",
        "empty",
        "file",
        "missing",
        ".x",
    ] {
        assert!(delete(&found, &id, name, &all, &backups).is_err(), "{name}");
    }
    assert!(delete(&found, "profile:/", "outside", &all, &backups).is_err());
    assert!(
        delete(
            &found,
            &format!("profile:{}", world.dir.path().display()),
            "outside",
            &all,
            &backups
        )
        .is_err()
    );
    assert!(outside.join("SKILL.md").is_file());
    assert!(claude.join("empty").is_dir());
}
