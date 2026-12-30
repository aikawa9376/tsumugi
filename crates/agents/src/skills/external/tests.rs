use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;

use super::*;
use crate::skills::inventory::{Sources, places};

const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

/// A GitHub that answers from what it was given and remembers what it was
/// asked.
#[derive(Default)]
struct Hub {
    pages: RefCell<HashMap<String, Result<Vec<u8>, FetchError>>>,
    asked: RefCell<Vec<String>>,
}

impl Fetch for Hub {
    fn get(&self, request: &Get) -> Result<Vec<u8>, FetchError> {
        assert!(request.url.starts_with("https://"), "{}", request.url);
        self.asked.borrow_mut().push(request.url.clone());
        self.pages
            .borrow()
            .get(&request.url)
            .cloned()
            .unwrap_or(Err(FetchError::NotFound))
    }
}

type Item<'a> = (&'a str, &'a str, &'a [u8]);

impl Hub {
    fn serve(&self, url: &str, body: &[u8]) {
        self.pages
            .borrow_mut()
            .insert(url.to_string(), Ok(body.to_vec()));
    }

    /// `owner/repo` at `commit`, holding `files` as (path, mode, content),
    /// also under the branch `main`.
    fn repo(&self, slug: &str, commit: &str, files: &[Item<'_>]) {
        let api = format!("https://api.github.com/repos/{slug}");
        self.serve(&format!("{api}/commits/HEAD"), commit.as_bytes());
        self.serve(&format!("{api}/commits/main"), commit.as_bytes());
        let tree: Vec<_> = files
            .iter()
            .map(|(path, mode, bytes)| {
                let kind = if *mode == "160000" { "commit" } else { "blob" };
                serde_json::json!({"path": path, "mode": mode, "type": kind, "size": bytes.len()})
            })
            .collect();
        self.serve(
            &format!("{api}/git/trees/{commit}?recursive=1"),
            serde_json::json!({"sha": "t", "tree": tree, "truncated": false})
                .to_string()
                .as_bytes(),
        );
        for (path, _, bytes) in files {
            self.serve(
                &format!("https://raw.githubusercontent.com/{slug}/{commit}/{path}"),
                bytes,
            );
        }
    }

    fn asked(&self) -> Vec<String> {
        self.asked.borrow().clone()
    }
}

fn doc(name: &str) -> Vec<u8> {
    format!("---\nname: {name}\ndescription: Does {name}\n---\n\n# {name}\n").into_bytes()
}

fn two_skills(hub: &Hub) {
    hub.repo(
        "acme/skills",
        COMMIT,
        &[
            ("README.md", "100644", b"readme"),
            ("skills/alpha/SKILL.md", "100644", &doc("alpha")),
            ("skills/alpha/scripts/run.sh", "100755", b"#!/bin/sh\n"),
            ("skills/alpha/notes/a.md", "100644", b"a"),
            ("skills/beta/SKILL.md", "100644", &doc("beta")),
        ],
    );
}

struct Home {
    dir: tempfile::TempDir,
}

impl Home {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
        }
    }

    fn path(&self, rest: &str) -> PathBuf {
        self.dir.path().join(rest)
    }

    fn places(&self) -> Vec<SkillPlace> {
        places(&Sources {
            home: self.path("home"),
            repositories: vec![crate::skills::inventory::Labeled {
                label: "app".into(),
                path: self.path("repo"),
            }],
            ..Sources::default()
        })
    }

    fn common(&self) -> String {
        format!("common:{}", self.path("home/.agents/skills").display())
    }
}

fn ask<'a>(home: &'a Home, source: &'a str) -> Resolve<'a> {
    Resolve {
        source,
        skill: None,
        reference: None,
        name: None,
        target: Box::leak(home.common().into_boxed_str()),
    }
}

fn proposal(shown: ExternalSkill) -> SkillProposal {
    match shown {
        ExternalSkill::Proposal { proposal } => *proposal,
        other => panic!("not a proposal: {other:?}"),
    }
}

#[test]
fn a_source_is_understood_in_every_form_and_refused_when_it_is_not_a_repository() {
    let source = |text: &str| parse_source(text).unwrap();
    let plain = Source {
        owner: "acme".into(),
        repo: "skills".into(),
        reference: None,
        path: String::new(),
    };
    for text in [
        "acme/skills",
        " acme/skills/ ",
        "github:acme/skills",
        "https://github.com/acme/skills",
        "https://github.com/acme/skills.git",
        "github.com/acme/skills#readme",
    ] {
        assert_eq!(source(text), plain, "{text}");
    }
    assert_eq!(source("acme/skills/skills/alpha").path, "skills/alpha");
    assert_eq!(source("acme/skills@alpha").path, "alpha");
    assert_eq!(source("https://skills.sh/acme/skills/alpha").path, "alpha");
    let tree = source("https://github.com/acme/skills/tree/dev/skills/alpha");
    assert_eq!(
        (tree.reference.as_deref(), tree.path.as_str()),
        (Some("dev"), "skills/alpha")
    );
    let blob = source("https://github.com/acme/skills/blob/v1/skills/alpha/SKILL.md");
    assert_eq!(
        (blob.reference.as_deref(), blob.path.as_str()),
        (Some("v1"), "skills/alpha")
    );
    for text in [
        "",
        "acme",
        "/acme/skills",
        "http://github.com/acme/skills",
        "https://gitlab.com/acme/skills",
        "acme/skills/../x",
        "acme/sk ills",
        "../skills",
        ".hidden/skills",
        "https://github.com/acme/skills/tree/-x/a",
        "https://github.com/acme/skills/tree/a..b/x",
    ] {
        assert!(parse_source(text).is_err(), "{text:?}");
    }
}

#[test]
fn a_repository_with_several_skills_is_listed_to_choose_from() {
    let (hub, home) = (Hub::default(), Home::new());
    two_skills(&hub);
    let shown = resolve(&hub, &home.places(), &ask(&home, "acme/skills")).unwrap();
    let ExternalSkill::Choose {
        source,
        commit,
        candidates,
    } = shown
    else {
        panic!("{shown:?}")
    };
    assert_eq!((source.as_str(), commit.as_str()), ("acme/skills", COMMIT));
    let found: Vec<_> = candidates
        .iter()
        .map(|c| (c.path.as_str(), c.name.as_str()))
        .collect();
    assert_eq!(found, [("skills/alpha", "alpha"), ("skills/beta", "beta")]);
    // Choosing reads no file.
    assert!(hub.asked().iter().all(|u| !u.contains("raw.")));
}

#[test]
fn a_folder_a_name_or_a_lone_skill_picks_the_one_to_propose() {
    let (hub, home) = (Hub::default(), Home::new());
    two_skills(&hub);
    let places = home.places();
    for (source, skill) in [
        ("acme/skills/skills/alpha", None),
        ("acme/skills/alpha", None),
        ("acme/skills@alpha", None),
        ("acme/skills", Some("alpha")),
        ("acme/skills", Some("skills/alpha")),
        ("acme/skills/skills", Some("alpha")),
    ] {
        let mut request = ask(&home, source);
        request.skill = skill;
        let made = proposal(resolve(&hub, &places, &request).unwrap());
        assert_eq!(made.token.path, "skills/alpha", "{source} {skill:?}");
        assert_eq!(made.token.name, "alpha");
    }
    assert!(resolve(&hub, &places, &ask(&home, "acme/skills/nothing")).is_err());
    let lone = Hub::default();
    lone.repo(
        "acme/one",
        COMMIT,
        &[
            ("SKILL.md", "100644", &doc("one")),
            ("x.txt", "100644", b"x"),
        ],
    );
    let made = proposal(resolve(&lone, &places, &ask(&home, "acme/one")).unwrap());
    // A skill at the root of a repository is named for the repository.
    assert_eq!(
        (made.token.path.as_str(), made.token.name.as_str()),
        ("", "one")
    );
    assert_eq!(made.description, "Does one");
}

#[test]
fn a_proposal_names_the_commit_the_files_and_the_conflicts_and_writes_nothing() {
    let (hub, home) = (Hub::default(), Home::new());
    two_skills(&hub);
    let places = home.places();
    let mut request = ask(&home, "acme/skills/skills/alpha");
    request.reference = Some("main");
    let made = proposal(resolve(&hub, &places, &request).unwrap());
    assert!(
        hub.asked()
            .contains(&"https://api.github.com/repos/acme/skills/commits/main".to_string())
    );
    assert_eq!(made.token.source, "acme/skills");
    assert_eq!(made.token.commit, COMMIT);
    assert_eq!(made.token.target, home.common());
    assert_eq!(made.reference.as_deref(), Some("main"));
    assert_eq!(made.folder, home.path("home/.agents/skills/alpha"));
    assert_eq!(made.skill_md.as_bytes(), doc("alpha").as_slice());
    assert_eq!(made.description, "Does alpha");
    let files: Vec<_> = made
        .files
        .iter()
        .map(|f| (f.path.as_str(), f.executable, f.generated))
        .collect();
    assert_eq!(
        files,
        [
            ("SKILL.md", false, false),
            ("notes/a.md", false, false),
            ("scripts/run.sh", true, false),
            (".tsumugi-source.json", false, true),
        ]
    );
    assert_eq!(
        made.total_bytes,
        made.files.iter().map(|f| f.bytes).sum::<u64>()
    );
    assert!(made.conflicts.is_empty() && made.installable);
    assert!(!home.path("home").exists(), "a proposal writes nothing");
}

#[test]
fn a_folder_already_there_is_a_conflict_that_refuses_the_install_and_another_name_avoids_it() {
    let (hub, home) = (Hub::default(), Home::new());
    two_skills(&hub);
    let places = home.places();
    let there = home.path("home/.agents/skills/alpha");
    std::fs::create_dir_all(&there).unwrap();
    std::fs::write(there.join("SKILL.md"), "mine").unwrap();
    let request = ask(&home, "acme/skills/alpha");
    let made = proposal(resolve(&hub, &places, &request).unwrap());
    assert!(!made.installable);
    assert_eq!(made.conflicts.len(), 1);
    assert_eq!(made.conflicts[0].kind, ConflictKind::TargetExists);
    assert!(made.conflicts[0].blocking);
    assert!(install(&hub, &places, &made.token, true).is_err());
    assert_eq!(
        std::fs::read_to_string(there.join("SKILL.md")).unwrap(),
        "mine"
    );

    let mut renamed = request;
    renamed.name = Some("alpha-2");
    let made = proposal(resolve(&hub, &places, &renamed).unwrap());
    assert!(made.installable);
    assert_eq!(made.token.name, "alpha-2");
    install(&hub, &places, &made.token, true).unwrap();
    assert!(home.path("home/.agents/skills/alpha-2/SKILL.md").is_file());
    assert_eq!(
        std::fs::read_to_string(there.join("SKILL.md")).unwrap(),
        "mine"
    );
}

#[test]
fn the_same_skill_already_installed_is_told_so() {
    let (hub, home) = (Hub::default(), Home::new());
    two_skills(&hub);
    let places = home.places();
    let request = ask(&home, "acme/skills/alpha");
    let made = proposal(resolve(&hub, &places, &request).unwrap());
    install(&hub, &places, &made.token, true).unwrap();
    let again = proposal(resolve(&hub, &places, &request).unwrap());
    assert!(!again.installable);
    assert!(again.conflicts[0].message.contains("already installed"));
    assert!(install(&hub, &places, &again.token, true).is_err());
}

#[cfg(unix)]
#[test]
fn a_link_at_the_target_is_a_conflict_and_is_never_written_through() {
    let (hub, home) = (Hub::default(), Home::new());
    two_skills(&hub);
    let places = home.places();
    let elsewhere = home.path("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    std::fs::create_dir_all(home.path("home/.agents/skills")).unwrap();
    std::os::unix::fs::symlink(&elsewhere, home.path("home/.agents/skills/alpha")).unwrap();
    let made = proposal(resolve(&hub, &places, &ask(&home, "acme/skills/alpha")).unwrap());
    assert_eq!(made.conflicts[0].kind, ConflictKind::SymlinkAtTarget);
    assert!(!made.installable);
    assert!(install(&hub, &places, &made.token, true).is_err());
    assert_eq!(std::fs::read_dir(&elsewhere).unwrap().count(), 0);
}

#[cfg(unix)]
#[test]
fn a_skills_folder_that_is_a_link_is_written_through_and_told_so_but_what_is_below_never_is() {
    let (hub, home) = (Hub::default(), Home::new());
    two_skills(&hub);
    let places = home.places();
    let dotfiles = home.path("dotfiles/skills");
    std::fs::create_dir_all(&dotfiles).unwrap();
    std::fs::create_dir_all(home.path("home/.agents")).unwrap();
    std::os::unix::fs::symlink(&dotfiles, home.path("home/.agents/skills")).unwrap();
    let made = proposal(resolve(&hub, &places, &ask(&home, "acme/skills/alpha")).unwrap());
    assert_eq!(made.conflicts[0].kind, ConflictKind::PlaceIsLink);
    assert!(!made.conflicts[0].blocking && made.installable);
    install(&hub, &places, &made.token, true).unwrap();
    assert!(dotfiles.join("alpha/SKILL.md").is_file());
}

#[test]
fn the_record_of_another_manager_is_told_but_does_not_refuse() {
    let (hub, home) = (Hub::default(), Home::new());
    two_skills(&hub);
    std::fs::create_dir_all(home.path("home/.agents")).unwrap();
    std::fs::write(
        home.path("home/.agents/.skill-lock.json"),
        r#"{"skills":{"alpha":{"source":"x/y"}}}"#,
    )
    .unwrap();
    let made = proposal(resolve(&hub, &home.places(), &ask(&home, "acme/skills/alpha")).unwrap());
    assert_eq!(made.conflicts[0].kind, ConflictKind::ManagedElsewhere);
    assert!(!made.conflicts[0].blocking && made.installable);
}

#[test]
fn an_install_needs_the_confirmation_and_writes_the_skill_whole_as_external() {
    let (hub, home) = (Hub::default(), Home::new());
    two_skills(&hub);
    let places = home.places();
    let made = proposal(resolve(&hub, &places, &ask(&home, "acme/skills/alpha")).unwrap());
    assert!(install(&hub, &places, &made.token, false).is_err());
    assert!(!home.path("home").exists());

    let done = install(&hub, &places, &made.token, true).unwrap();
    let folder = home.path("home/.agents/skills/alpha");
    assert_eq!(done.folder, folder);
    assert_eq!(done.files as usize, made.files.len());
    assert_eq!(done.bytes, made.total_bytes);
    assert_eq!(
        std::fs::read(folder.join("SKILL.md")).unwrap(),
        doc("alpha")
    );
    assert_eq!(std::fs::read(folder.join("notes/a.md")).unwrap(), b"a");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &str| {
            std::fs::metadata(folder.join(p))
                .unwrap()
                .permissions()
                .mode()
                & 0o777
        };
        assert_eq!(mode("scripts/run.sh"), 0o755);
        assert_eq!(mode("SKILL.md"), 0o644);
    }
    assert!(!folder.join("beta").exists());
    let leftovers: Vec<_> = std::fs::read_dir(home.path("home/.agents/skills"))
        .unwrap()
        .flatten()
        .collect();
    assert_eq!(leftovers.len(), 1, "no staging folder is left");

    let seen = crate::skills::inventory::inventory(
        &Sources {
            home: home.path("home"),
            ..Sources::default()
        },
        &[],
    );
    assert_eq!(
        seen.entries[0].origin,
        tsumugi_model::skills::Origin::External {
            source: "acme/skills".into(),
            manager: "tsumugi".into(),
            commit: Some(COMMIT.into())
        }
    );
    // Nothing replaces what is there.
    assert!(install(&hub, &places, &made.token, true).is_err());
}

#[test]
fn an_install_of_content_that_is_not_what_was_shown_is_refused() {
    let (hub, home) = (Hub::default(), Home::new());
    two_skills(&hub);
    let places = home.places();
    let made = proposal(resolve(&hub, &places, &ask(&home, "acme/skills/alpha")).unwrap());
    hub.serve(
        &format!("https://raw.githubusercontent.com/acme/skills/{COMMIT}/skills/alpha/notes/a.md"),
        b"b",
    );
    let error = install(&hub, &places, &made.token, true).unwrap_err();
    assert!(error.contains("not what the repository lists") || error.contains("does not give"));
    assert!(!home.path("home/.agents/skills/alpha").exists());
    // The same size, a different byte.
    let other = Hub::default();
    other.repo(
        "acme/skills",
        COMMIT,
        &[
            ("skills/alpha/SKILL.md", "100644", &doc("alpha")),
            ("skills/alpha/scripts/run.sh", "100755", b"#!/bin/sh\n"),
            ("skills/alpha/notes/a.md", "100644", b"B"),
        ],
    );
    let error = install(&other, &places, &made.token, true).unwrap_err();
    assert!(error.contains("does not give what was shown"), "{error}");
    assert!(!home.path("home/.agents/skills/alpha").exists());
}

#[test]
fn a_token_tsumugi_did_not_make_is_refused() {
    let (hub, home) = (Hub::default(), Home::new());
    two_skills(&hub);
    let places = home.places();
    let good = proposal(resolve(&hub, &places, &ask(&home, "acme/skills/alpha")).unwrap()).token;
    let forged: Vec<ProposalToken> = vec![
        ProposalToken {
            commit: "main".into(),
            ..good.clone()
        },
        ProposalToken {
            source: "acme/skills/alpha".into(),
            ..good.clone()
        },
        ProposalToken {
            source: "https://evil.example/x".into(),
            ..good.clone()
        },
        ProposalToken {
            path: "skills/../..".into(),
            ..good.clone()
        },
        ProposalToken {
            name: "../escape".into(),
            ..good.clone()
        },
        ProposalToken {
            name: ".hidden".into(),
            ..good.clone()
        },
        ProposalToken {
            name: "a/b".into(),
            ..good.clone()
        },
        ProposalToken {
            name: "other".into(),
            ..good.clone()
        },
        ProposalToken {
            target: "profile:/".into(),
            ..good.clone()
        },
        ProposalToken {
            digest: "0".repeat(64),
            ..good.clone()
        },
        ProposalToken {
            path: "skills/beta".into(),
            ..good.clone()
        },
    ];
    for token in forged {
        assert!(install(&hub, &places, &token, true).is_err(), "{token:?}");
    }
    assert!(!home.path("home").exists());
    assert!(install(&hub, &places, &good, true).is_ok());
}

#[test]
fn a_file_that_would_leave_the_skills_folder_is_refused_before_anything_is_written() {
    let home = Home::new();
    let places = home.places();
    for evil in [
        "x/../../evil",
        "x/..",
        "x//etc/passwd",
        "x/.git/config",
        "x/a\\b",
        "x/c:d",
    ] {
        let hub = Hub::default();
        hub.repo(
            "acme/bad",
            COMMIT,
            &[
                ("x/SKILL.md", "100644", &doc("x")),
                (evil, "100644", b"evil"),
            ],
        );
        let result = resolve(&hub, &places, &ask(&home, "acme/bad"));
        assert!(result.is_err(), "{evil}: {result:?}");
    }
    assert!(!home.path("home").exists());
    let hub = Hub::default();
    hub.repo(
        "acme/bad",
        COMMIT,
        &[
            ("x/SKILL.md", "100644", &doc("x")),
            ("x/.tsumugi-source.json", "100644", b"{}"),
        ],
    );
    assert!(resolve(&hub, &places, &ask(&home, "acme/bad")).is_err());
}

#[test]
fn a_link_or_a_submodule_in_the_repository_is_left_out_and_told() {
    let (hub, home) = (Hub::default(), Home::new());
    hub.repo(
        "acme/odd",
        COMMIT,
        &[
            ("SKILL.md", "100644", &doc("odd")),
            ("link", "120000", b"/etc/passwd"),
            ("sub", "160000", b""),
        ],
    );
    let places = home.places();
    let made = proposal(resolve(&hub, &places, &ask(&home, "acme/odd")).unwrap());
    let left: Vec<_> = made
        .conflicts
        .iter()
        .filter(|c| c.kind == ConflictKind::LeftOut)
        .collect();
    assert_eq!(left.len(), 2);
    assert!(left.iter().all(|c| !c.blocking));
    assert!(made.installable);
    install(&hub, &places, &made.token, true).unwrap();
    let folder = home.path("home/.agents/skills/odd");
    assert!(!folder.join("link").exists() && !folder.join("sub").exists());
    assert!(std::fs::symlink_metadata(folder.join("link")).is_err());
}

#[test]
fn a_skill_with_too_many_files_or_too_large_a_file_or_too_much_in_all_is_refused() {
    let home = Home::new();
    let places = home.places();
    let many: Vec<(String, String)> = (0..=MAX_FILES)
        .map(|n| (format!("x/f{n}.txt"), "1".to_string()))
        .collect();
    let mut files: Vec<(&str, &str, &[u8])> = many
        .iter()
        .map(|(p, c)| (p.as_str(), "100644", c.as_bytes()))
        .collect();
    let skill_md = doc("x");
    files.push(("x/SKILL.md", "100644", &skill_md));
    let hub = Hub::default();
    hub.repo("acme/many", COMMIT, &files);
    assert!(resolve(&hub, &places, &ask(&home, "acme/many")).is_err());

    let big = vec![b'a'; MAX_FILE as usize + 1];
    let hub = Hub::default();
    hub.repo(
        "acme/big",
        COMMIT,
        &[
            ("x/SKILL.md", "100644", &skill_md),
            ("x/big.bin", "100644", &big),
        ],
    );
    assert!(resolve(&hub, &places, &ask(&home, "acme/big")).is_err());

    let half = vec![b'a'; MAX_FILE as usize];
    let names: Vec<String> = (0..6).map(|n| format!("x/h{n}.bin")).collect();
    let mut files: Vec<(&str, &str, &[u8])> = names
        .iter()
        .map(|p| (p.as_str(), "100644", half.as_slice()))
        .collect();
    files.push(("x/SKILL.md", "100644", &skill_md));
    let hub = Hub::default();
    hub.repo("acme/total", COMMIT, &files);
    assert!(resolve(&hub, &places, &ask(&home, "acme/total")).is_err());

    let long = vec![b'a'; MAX_SKILL_MD as usize + 1];
    let hub = Hub::default();
    hub.repo("acme/long", COMMIT, &[("x/SKILL.md", "100644", &long)]);
    assert!(resolve(&hub, &places, &ask(&home, "acme/long")).is_err());
}

#[test]
fn a_failed_write_leaves_nothing_behind_in_the_skills_folder() {
    let (hub, home) = (Hub::default(), Home::new());
    // `a` is a file and `a/b` needs it to be a folder: the second write fails.
    hub.repo(
        "acme/clash",
        COMMIT,
        &[
            ("SKILL.md", "100644", &doc("clash")),
            ("a", "100644", b"file"),
            ("a/b", "100644", b"below"),
        ],
    );
    let places = home.places();
    let made = proposal(resolve(&hub, &places, &ask(&home, "acme/clash")).unwrap());
    assert!(install(&hub, &places, &made.token, true).is_err());
    let left: Vec<_> = std::fs::read_dir(home.path("home/.agents/skills"))
        .unwrap()
        .flatten()
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn a_repository_that_is_not_there_or_has_no_skill_or_a_listing_that_is_too_big_is_an_error() {
    let (hub, home) = (Hub::default(), Home::new());
    let places = home.places();
    let error = resolve(&hub, &places, &ask(&home, "acme/missing")).unwrap_err();
    assert!(error.contains("not found"), "{error}");
    hub.repo("acme/empty", COMMIT, &[("README.md", "100644", b"x")]);
    assert!(
        resolve(&hub, &places, &ask(&home, "acme/empty"))
            .unwrap_err()
            .contains("no skill")
    );
    hub.serve(
        "https://api.github.com/repos/acme/huge/commits/HEAD",
        COMMIT.as_bytes(),
    );
    hub.serve(
        &format!("https://api.github.com/repos/acme/huge/git/trees/{COMMIT}?recursive=1"),
        br#"{"tree":[],"truncated":true}"#,
    );
    assert!(
        resolve(&hub, &places, &ask(&home, "acme/huge"))
            .unwrap_err()
            .contains("too many")
    );
    hub.serve(
        "https://api.github.com/repos/acme/odd/commits/HEAD",
        b"not a commit",
    );
    assert!(resolve(&hub, &places, &ask(&home, "acme/odd")).is_err());
    assert!(
        resolve(
            &hub,
            &places,
            &Resolve {
                target: "profile:/nope",
                ..ask(&home, "acme/empty")
            }
        )
        .is_err()
    );
}

const SEARCH: &str = r#"{"query":"react","searchType":"fuzzy","skills":[
{"id":"vercel-labs/agent-skills/react","source":"vercel-labs/agent-skills","skillId":"react","name":"react","installs":992610},
{"id":"open.feishu.cn/lark-event","source":"open.feishu.cn","skillId":"lark-event","name":"lark-event","installs":9},
{"id":"x","source":"a/b"},
{"id":"nameless","source":"a/b","name":""}],"count":4}"#;

#[test]
fn a_search_answers_names_repositories_and_installs() {
    let hub = Hub::default();
    hub.serve(
        "https://skills.sh/api/search?q=react%20hooks&limit=20",
        SEARCH.as_bytes(),
    );
    let found = search(&hub, "  react hooks ").unwrap();
    assert_eq!(found.len(), 2);
    assert_eq!(
        found[0],
        SkillSearchResult {
            name: "react".into(),
            source: "vercel-labs/agent-skills".into(),
            installs: Some(992_610),
            fetchable: true
        }
    );
    assert!(!found[1].fetchable);
}

#[test]
fn a_failed_or_malformed_search_is_an_error_not_a_crash() {
    let hub = Hub::default();
    assert!(search(&hub, "x").unwrap_err().contains("not found"));
    hub.pages.borrow_mut().insert(
        "https://skills.sh/api/search?q=a&limit=20".into(),
        Err(FetchError::Failed("no route to host".into())),
    );
    assert!(search(&hub, "a").unwrap_err().contains("no route to host"));
    for body in ["<html>", "[]", r#"{"skills":"nope"}"#, ""] {
        hub.serve("https://skills.sh/api/search?q=b&limit=20", body.as_bytes());
        assert!(search(&hub, "b").is_err(), "{body}");
    }
    for query in ["", "   ", "a\nb"] {
        assert!(search(&hub, query).is_err());
    }
    assert!(search(&hub, &"q".repeat(101)).is_err());
}

#[test]
fn a_skill_is_found_by_the_name_it_gives_itself_when_no_folder_is_called_that() {
    let (hub, home) = (Hub::default(), Home::new());
    // skills.sh lists `vercel-react`, which lives in the folder `react`.
    hub.repo(
        "acme/named",
        COMMIT,
        &[
            ("skills/react/SKILL.md", "100644", &doc("vercel-react")),
            ("skills/other/SKILL.md", "100644", &doc("other")),
        ],
    );
    let places = home.places();
    let mut request = ask(&home, "acme/named");
    request.skill = Some("vercel-react");
    let made = proposal(resolve(&hub, &places, &request).unwrap());
    assert_eq!(made.token.path, "skills/react");
    assert_eq!(made.token.name, "react");
    request.skill = Some("nothing-like-it");
    assert!(
        resolve(&hub, &places, &request)
            .unwrap_err()
            .contains("No skill")
    );
}

const NEXT: &str = "abcdef0123456789abcdef0123456789abcdef01";

fn installed_alpha() -> (Home, Hub, PathBuf) {
    let home = Home::new();
    let hub = Hub::default();
    two_skills(&hub);
    let places = home.places();
    let p = proposal(resolve(&hub, &places, &ask(&home, "acme/skills/alpha")).unwrap());
    let folder = install(&hub, &places, &p.token, true).unwrap().folder;
    (home, hub, folder)
}

#[test]
fn checking_an_unchanged_skill_cannot_replace_it() {
    let (home, hub, _) = installed_alpha();
    let p = proposal(check_update(&hub, &home.places(), &home.common(), "alpha").unwrap());
    assert!(!p.installable);
    assert!(!p.token.update.unwrap().edited);
}

#[test]
fn checking_a_missing_repository_or_moved_folder_leaves_the_skill_alone() {
    let (home, hub, folder) = installed_alpha();
    let check = || check_update(&hub, &home.places(), &home.common(), "alpha");
    hub.pages.borrow_mut().clear();
    assert!(check().is_err());
    hub.repo(
        "acme/skills",
        NEXT,
        &[("other/alpha/SKILL.md", "100644", b"other")],
    );
    assert!(check().is_err());
    assert_eq!(std::fs::read(folder.join(FILE)).unwrap(), doc("alpha"));
}

#[test]
fn an_update_checks_both_copies_and_backs_up_the_confirmed_edits() {
    let (home, hub, folder) = installed_alpha();
    let places = home.places();
    let backups = home.path("backups");
    let check = || proposal(check_update(&hub, &places, &home.common(), "alpha").unwrap());
    let publish = |text: &[u8]| {
        hub.repo(
            "acme/skills",
            NEXT,
            &[("skills/alpha/SKILL.md", "100644", text)],
        )
    };
    publish(b"new");
    let clean = check();
    assert!(clean.installable);
    assert!(!clean.token.update.as_ref().unwrap().edited);
    assert!(!backups.exists());
    let apply = |p: &SkillProposal, confirmed| update(&hub, &places, &p.token, confirmed, &backups);
    assert!(apply(&clean, false).is_err());
    std::fs::write(folder.join(FILE), "mine").unwrap();
    assert!(apply(&clean, true).is_err());
    let changed = check();
    assert!(changed.token.update.as_ref().unwrap().edited);
    publish(b"bad");
    assert!(apply(&changed, true).is_err());
    publish(b"new");
    std::fs::write(&backups, "blocked").unwrap();
    assert!(apply(&changed, true).is_err());
    assert_eq!(std::fs::read(folder.join(FILE)).unwrap(), b"mine");
    std::fs::remove_file(&backups).unwrap();
    let done = apply(&changed, true).unwrap();
    assert_eq!(
        std::fs::read(done.backup.unwrap().join(FILE)).unwrap(),
        b"mine"
    );
    assert_eq!(std::fs::read(folder.join(FILE)).unwrap(), b"new");
    assert!(!check().installable);
}
