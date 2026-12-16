use std::collections::HashMap;
use std::path::PathBuf;

use tsumugi_agents::skills::external::{FetchError, Get};
use tsumugi_model::Agent;
use tsumugi_model::profile::AgentProfile;
use tsumugi_model::skills::{ExternalSkill, Origin, PlaceKind};

use super::*;

const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

#[derive(Default)]
struct Pages(HashMap<String, Vec<u8>>);

impl Fetch for Pages {
    fn get(&self, request: &Get) -> Result<Vec<u8>, FetchError> {
        self.0
            .get(&request.url)
            .cloned()
            .ok_or(FetchError::NotFound)
    }
}

fn hub() -> Pages {
    let mut pages = Pages::default();
    let skill = "---\nname: alpha\ndescription: Does alpha\n---\n# alpha\n";
    let api = "https://api.github.com/repos/acme/skills";
    pages.0.insert(format!("{api}/commits/HEAD"), COMMIT.into());
    pages.0.insert(
        format!("{api}/git/trees/{COMMIT}?recursive=1"),
        serde_json::json!({"tree": [
            {"path": "alpha/SKILL.md", "mode": "100644", "type": "blob", "size": skill.len()}
        ]})
        .to_string()
        .into_bytes(),
    );
    pages.0.insert(
        format!("https://raw.githubusercontent.com/acme/skills/{COMMIT}/alpha/SKILL.md"),
        skill.into(),
    );
    pages.0.insert(
        "https://skills.sh/api/search?q=alpha&limit=20".into(),
        br#"{"skills":[{"name":"alpha","source":"acme/skills","installs":7}]}"#.to_vec(),
    );
    pages
}

fn context(dir: &tempfile::TempDir) -> Context {
    let home = dir.path().join("home");
    Context {
        sources: Sources {
            profiles: vec![ProfileFolder {
                profiles: vec!["claude".into()],
                folder: home.join(".claude/skills"),
            }],
            home,
            repositories: vec![Labeled {
                label: "app (proj)".into(),
                path: dir.path().join("repo"),
            }],
            bots: vec![Labeled {
                label: "scout (proj)".into(),
                path: dir.path().join("bot"),
            }],
        },
        backups: dir.path().join("backups"),
    }
}

fn ask(context: &Context, ask: Ask) -> Result<Answer, String> {
    handle(ask, context, &hub())
}

fn listed(context: &Context) -> tsumugi_model::skills::SkillInventory {
    match ask(context, Ask::ListSkills).unwrap() {
        Answer::Skills(found) => found,
        other => panic!("{other:?}"),
    }
}

fn place(context: &Context, kind: PlaceKind) -> String {
    listed(context)
        .places
        .into_iter()
        .find(|p| p.kind == kind)
        .unwrap()
        .id
}

#[test]
fn the_places_are_the_profiles_the_common_folder_the_repositories_and_the_bots() {
    let dir = tempfile::tempdir().unwrap();
    let found = listed(&context(&dir));
    let kinds: Vec<_> = found.places.iter().map(|p| p.kind).collect();
    assert_eq!(
        kinds,
        [
            PlaceKind::Profile,
            PlaceKind::Common,
            PlaceKind::Repository,
            PlaceKind::Repository,
            PlaceKind::Bot
        ]
    );
    assert!(found.entries.is_empty());
    assert!(found.shipped.iter().all(|s| s.places.len() == 2));
}

#[test]
fn a_shipped_skill_is_installed_listed_read_updated_and_deleted_through_the_asks() {
    let dir = tempfile::tempdir().unwrap();
    let context = context(&dir);
    let claude = place(&context, PlaceKind::Profile);
    let done = ask(
        &context,
        Ask::ChangeShippedSkills {
            skills: vec!["start-session".into()],
            places: vec![claude.clone()],
            update: false,
            force: false,
        },
    )
    .unwrap();
    let Answer::ShippedSkills { outcomes } = done else {
        panic!("{done:?}")
    };
    assert_eq!(outcomes.len(), 1);
    assert_eq!(outcomes[0].place, claude);
    let found = listed(&context);
    assert_eq!(found.entries.len(), 1);
    assert!(matches!(found.entries[0].origin, Origin::Shipped { .. }));

    let preview = ask(
        &context,
        Ask::PreviewSkill {
            place: claude.clone(),
            name: "start-session".into(),
        },
    )
    .unwrap();
    assert!(matches!(preview, Answer::SkillPreview(p) if p.text.contains("tsumugi skills get")));

    // Updating everything where it already is finds nothing newer.
    let updated = ask(
        &context,
        Ask::ChangeShippedSkills {
            skills: vec![],
            places: vec![],
            update: true,
            force: false,
        },
    )
    .unwrap();
    assert!(matches!(updated, Answer::ShippedSkills { outcomes } if outcomes.len() == 1));

    let deleted = ask(
        &context,
        Ask::DeleteSkill {
            place: claude,
            name: "start-session".into(),
        },
    )
    .unwrap();
    assert!(matches!(deleted, Answer::SkillDeleted(d) if !d.link && d.backup.is_none()));
    assert!(listed(&context).entries.is_empty());
}

#[test]
fn an_external_skill_is_searched_proposed_and_installed_only_when_confirmed() {
    let dir = tempfile::tempdir().unwrap();
    let context = context(&dir);
    let repository = place(&context, PlaceKind::Repository);
    let found = ask(
        &context,
        Ask::SearchSkills {
            query: "alpha".into(),
        },
    )
    .unwrap();
    assert!(matches!(found, Answer::SkillSearch { results } if results[0].fetchable));

    let resolved = ask(
        &context,
        Ask::ResolveExternalSkill {
            source: "acme/skills/alpha".into(),
            skill: None,
            reference: None,
            name: None,
            target: repository.clone(),
        },
    )
    .unwrap();
    let Answer::ExternalSkill { skill } = resolved else {
        panic!("{resolved:?}")
    };
    let ExternalSkill::Proposal { proposal } = *skill else {
        panic!("a proposal")
    };
    assert!(proposal.installable);
    assert!(
        !dir.path().join("repo").exists(),
        "a proposal writes nothing"
    );

    let unconfirmed = ask(
        &context,
        Ask::InstallExternalSkill {
            token: proposal.token.clone(),
            confirmed: false,
        },
    );
    assert!(unconfirmed.is_err());
    assert!(!dir.path().join("repo").exists());

    let installed = ask(
        &context,
        Ask::InstallExternalSkill {
            token: proposal.token,
            confirmed: true,
        },
    )
    .unwrap();
    assert!(matches!(installed, Answer::SkillInstalled(_)));
    let written = dir.path().join("repo/.agents/skills/alpha");
    assert!(written.join("SKILL.md").is_file());
    let found = listed(&context);
    assert!(matches!(
        &found.entries[0].origin,
        Origin::External { source, manager, .. } if source == "acme/skills" && manager == "tsumugi"
    ));
}

#[test]
fn a_skills_ask_that_fails_says_why() {
    let dir = tempfile::tempdir().unwrap();
    let context = context(&dir);
    for asked in [
        Ask::PreviewSkill {
            place: "nowhere".into(),
            name: "x".into(),
        },
        Ask::DeleteSkill {
            place: place(&context, PlaceKind::Profile),
            name: "../x".into(),
        },
        Ask::SearchSkills {
            query: "missing".into(),
        },
        Ask::ResolveExternalSkill {
            source: "not a repo".into(),
            skill: None,
            reference: None,
            name: None,
            target: place(&context, PlaceKind::Bot),
        },
    ] {
        assert!(
            !ask(&context, asked.clone()).unwrap_err().is_empty(),
            "{asked:?}"
        );
    }
    assert!(ask(&context, Ask::UsageProfiles).is_err());
}

#[test]
fn profiles_that_share_a_folder_are_one_place_and_a_command_agent_has_none() {
    let home = PathBuf::from("/h");
    // A login folder of its own does not depend on the environment's variables.
    let owned = |agent, id: &str, dir: &str| {
        let mut profile = AgentProfile::builtin(agent);
        profile.id = id.parse().unwrap();
        profile.home = Some(dir.into());
        profile
    };
    let folders = profile_folders(
        &[
            owned(Agent::Claude, "a", "/w"),
            owned(Agent::Claude, "b", "/w"),
            AgentProfile::builtin(Agent::Generic),
            owned(Agent::Codex, "c", "/x"),
        ],
        &home,
    );
    assert_eq!(folders.len(), 2);
    assert_eq!(folders[0].profiles, ["a", "b"]);
    assert_eq!(folders[0].folder, PathBuf::from("/w/skills"));
    assert_eq!(folders[1].folder, PathBuf::from("/x/skills"));
}

#[test]
fn the_repositories_and_bots_of_a_project_are_places_unless_it_is_archived_or_remote() {
    let project = |archived: bool| -> tsumugi_model::project::Project {
        serde_json::from_value(serde_json::json!({
            "id": "p1", "name": "Proj", "archived": archived,
            "repositories": [
                {"alias": "app", "path": "/src/app"},
                {"alias": "far", "path": "/src/far", "environment": "ssh"},
            ],
            "bots": [{"id": "b1", "project": "p1", "name": "scout"}],
        }))
        .unwrap()
    };
    let (repositories, bots) = project_sources(&[project(false)], std::path::Path::new("/data"));
    assert_eq!(repositories.len(), 1);
    assert_eq!(repositories[0].label, "app (Proj)");
    assert_eq!(bots[0].path, PathBuf::from("/data/p1/bots/b1"));
    let (repositories, bots) = project_sources(&[project(true)], std::path::Path::new("/data"));
    assert!(repositories.is_empty() && bots.is_empty());
}
