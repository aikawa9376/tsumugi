use std::path::PathBuf;

use tsumugi_model::skills::{
    Action, Conflict, ConflictKind, ProposalToken, ShippedOutcome, ShippedSkill, ShippedStanding,
    SkillCandidate, SkillDeleted, SkillInstalled, SkillPreview, SkillSearchResult,
};

use super::*;

fn place(id: &str, kind: PlaceKind) -> SkillPlace {
    SkillPlace {
        id: id.into(),
        kind,
        label: id.into(),
        folder: format!("/{id}").into(),
        exists: true,
        profiles: Vec::new(),
    }
}

fn entry(place: &str, name: &str, origin: Origin) -> SkillEntry {
    SkillEntry {
        place: place.into(),
        name: name.into(),
        description: format!("about {name}"),
        path: format!("/{place}/{name}").into(),
        origin,
        updatable: false,
        note: None,
    }
}

fn inventory() -> SkillInventory {
    SkillInventory {
        places: vec![
            place("claude", PlaceKind::Profile),
            place("common", PlaceKind::Common),
        ],
        entries: vec![
            entry(
                "claude",
                "start-session",
                Origin::Shipped {
                    standing: Standing::Current,
                },
            ),
            entry("claude", "tuned", Origin::EditedShipped),
            entry(
                "claude",
                "pdf",
                Origin::External {
                    source: "acme/skills".into(),
                    manager: "tsumugi".into(),
                    commit: Some("abc".into()),
                },
            ),
            entry(
                "common",
                "linked",
                Origin::Link {
                    target: "/dotfiles/linked".into(),
                    broken: false,
                },
            ),
            entry("common", "notes", Origin::Local),
        ],
        shipped: vec![ShippedSkill {
            name: "start-session".into(),
            description: "open a session".into(),
            places: vec![
                ShippedStanding {
                    place: "claude".into(),
                    standing: Standing::Released,
                },
                ShippedStanding {
                    place: "common".into(),
                    standing: Standing::Absent,
                },
            ],
        }],
    }
}

fn loaded() -> SkillsState {
    let mut state = SkillsState::default();
    let outcome = state.finish_read(Reached::Answer(Answer::Skills(inventory())));
    assert!(matches!(outcome, SkillsReadOutcome::Loaded { .. }));
    state
}

fn shipped(skill: &str, place: &str, status: Status) -> ShippedOutcome {
    ShippedOutcome {
        skill: skill.into(),
        place: place.into(),
        folder: format!("/{place}/{skill}").into(),
        standing: Standing::Edited,
        action: Action::Leave,
        status,
        reason: (status == Status::Left).then(|| "you changed it".into()),
        backup: None,
        error: None,
    }
}

fn proposal(blocking: bool) -> SkillProposal {
    SkillProposal {
        token: ProposalToken {
            update: None,
            source: "acme/skills".into(),
            commit: "a".repeat(40),
            path: "pdf".into(),
            name: "pdf".into(),
            target: "claude".into(),
            digest: "d".into(),
        },
        reference: Some("main".into()),
        description: "Read PDFs".into(),
        folder: PathBuf::from("/claude/pdf"),
        skill_md: "---\nname: pdf\n---\nRead PDFs".into(),
        files: vec![
            ProposedFile {
                path: "SKILL.md".into(),
                bytes: 30,
                executable: false,
                generated: false,
            },
            ProposedFile {
                path: "run.sh".into(),
                bytes: 2048,
                executable: true,
                generated: false,
            },
        ],
        total_bytes: 2078,
        conflicts: vec![Conflict {
            kind: if blocking {
                ConflictKind::TargetExists
            } else {
                ConflictKind::PlaceIsLink
            },
            blocking,
            message: if blocking {
                "A folder is already there".into()
            } else {
                "The skills folder is a link".into()
            },
        }],
        installable: !blocking,
    }
}

fn resolved(state: &mut SkillsState, blocking: bool) -> SkillProposalView {
    let answer = Answer::ExternalSkill {
        skill: Box::new(ExternalSkill::Proposal {
            proposal: Box::new(proposal(blocking)),
        }),
    };
    match state.finish_resolve(Reached::Answer(answer)) {
        ExternalSkillOutcome::Proposal { proposal } => proposal,
        other => panic!("not a proposal: {other:?}"),
    }
}

fn form() -> ExternalSkillForm {
    ExternalSkillForm {
        source: " acme/skills ".into(),
        skill: Some("pdf".into()),
        reference: None,
        name: String::new(),
        target: "claude".into(),
    }
}

#[test]
fn the_list_gives_each_skill_its_origin_and_the_wording_of_deleting_it() {
    let SkillsReadOutcome::Loaded { page } =
        SkillsState::default().finish_read(Reached::Answer(Answer::Skills(inventory())))
    else {
        panic!("not loaded")
    };
    let by = |name: &str| page.entries.iter().find(|e| e.name == name).unwrap();
    assert_eq!(by("start-session").origin, SkillOriginKind::Shipped);
    assert_eq!(by("start-session").delete.kind, SkillDeleteKind::Shipped);
    assert_eq!(by("tuned").origin, SkillOriginKind::EditedShipped);
    assert_eq!(by("tuned").delete.kind, SkillDeleteKind::Backup);
    assert_eq!(by("pdf").repository.as_deref(), Some("acme/skills"));
    assert_eq!(by("pdf").commit.as_deref(), Some("abc"));
    assert_eq!(by("pdf").delete.kind, SkillDeleteKind::Backup);
    assert!(by("pdf").delete.consequence.contains("backup"));
    assert_eq!(by("linked").origin, SkillOriginKind::Link);
    assert_eq!(
        by("linked").link_target.as_deref(),
        Some("/dotfiles/linked")
    );
    assert_eq!(by("linked").delete.kind, SkillDeleteKind::Link);
    assert!(by("linked").delete.consequence.contains("/dotfiles/linked"));
    assert_eq!(by("linked").delete.title, "Delete linked?");
    assert_eq!(by("notes").origin, SkillOriginKind::Local);
    assert_eq!(
        page.entries
            .iter()
            .map(|e| e.place.as_str())
            .collect::<Vec<_>>(),
        ["claude", "claude", "claude", "common", "common"]
    );
    assert_eq!(page.default_target.as_deref(), Some("claude"));
}

#[test]
fn a_shipped_skill_says_in_each_place_whether_installing_or_updating_writes() {
    let SkillsReadOutcome::Loaded { page } =
        SkillsState::default().finish_read(Reached::Answer(Answer::Skills(inventory())))
    else {
        panic!("not loaded")
    };
    let places = &page.shipped[0].places;
    assert!(places[0].can_update && !places[0].can_install);
    assert!(places[1].can_install && !places[1].can_update);
    assert_eq!(places[1].label, "Not installed");
    assert!(page.can_update_all);
}

#[test]
fn a_preview_says_it_was_cut_and_a_whole_one_does_not() {
    let preview = |truncated| {
        finish_preview(Reached::Answer(Answer::SkillPreview(SkillPreview {
            text: "text".into(),
            truncated,
            bytes: 300 * 1024,
        })))
    };
    match preview(true) {
        SkillPreviewOutcome::Loaded {
            notice, truncated, ..
        } => {
            assert!(truncated);
            assert!(notice.unwrap().contains("300.0 KiB"));
        }
        other => panic!("{other:?}"),
    }
    match preview(false) {
        SkillPreviewOutcome::Loaded { notice, .. } => assert_eq!(notice, None),
        other => panic!("{other:?}"),
    }
}

#[test]
fn installing_names_its_skill_and_place_and_updating_all_is_explicit_and_never_forces() {
    let change = |skills: &[&str], places: &[&str], update| ShippedChange {
        skills: skills.iter().map(|s| s.to_string()).collect(),
        places: places.iter().map(|s| s.to_string()).collect(),
        update,
    };
    assert!(change_ask(&change(&[], &["claude"], false)).is_err());
    assert!(change_ask(&change(&["a"], &[], false)).is_err());
    for ask in [
        change_ask(&change(&["a"], &["claude"], false)).unwrap(),
        change_ask(&change(&[], &[], true)).unwrap(),
    ] {
        let Ask::ChangeShippedSkills { force, .. } = ask else {
            panic!("not a change")
        };
        assert!(!force);
    }
}

#[test]
fn a_run_names_the_copies_it_left_because_they_were_changed() {
    let mut state = loaded();
    let outcome = state.finish_change(Reached::Answer(Answer::ShippedSkills {
        outcomes: vec![
            shipped("start-session", "common", Status::Applied),
            shipped("start-session", "claude", Status::Left),
        ],
    }));
    let ShippedChangeOutcome::Done {
        results,
        left,
        replace_question,
        list_stale,
    } = outcome
    else {
        panic!("not done")
    };
    assert!(list_stale);
    assert_eq!(results.len(), 2);
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].reason.as_deref(), Some("you changed it"));
    assert!(replace_question.unwrap().contains("backup"));
    assert!(results[1].line.contains("left alone"));
}

#[test]
fn a_run_that_changed_nothing_leaves_the_list_as_it_is() {
    let mut state = loaded();
    let ShippedChangeOutcome::Done {
        list_stale, left, ..
    } = state.finish_change(Reached::Answer(Answer::ShippedSkills {
        outcomes: vec![shipped("start-session", "claude", Status::Unchanged)],
    }))
    else {
        panic!("not done")
    };
    assert!(!list_stale);
    assert!(left.is_empty());
}

#[test]
fn only_a_copy_the_last_run_left_is_replaced_and_with_force_by_skill() {
    let mut state = loaded();
    state.finish_change(Reached::Answer(Answer::ShippedSkills {
        outcomes: vec![
            shipped("a", "claude", Status::Left),
            shipped("a", "common", Status::Left),
            shipped("b", "claude", Status::Applied),
        ],
    }));
    let copy = |skill: &str, place: &str| LeftCopyRef {
        skill: skill.into(),
        place: place.into(),
    };
    assert!(state.replace_asks(&[]).is_err());
    assert!(state.replace_asks(&[copy("b", "claude")]).is_err());
    assert!(state.replace_asks(&[copy("zzz", "claude")]).is_err());
    let asks = state
        .replace_asks(&[copy("a", "claude"), copy("a", "common")])
        .unwrap();
    assert_eq!(
        asks,
        [Ask::ChangeShippedSkills {
            skills: vec!["a".into()],
            places: vec!["claude".into(), "common".into()],
            update: false,
            force: true,
        }]
    );
}

#[test]
fn what_replacing_did_takes_the_place_of_what_the_run_reported() {
    let mut state = loaded();
    state.finish_change(Reached::Answer(Answer::ShippedSkills {
        outcomes: vec![
            shipped("a", "claude", Status::Left),
            shipped("b", "claude", Status::Applied),
        ],
    }));
    let mut replaced = shipped("a", "claude", Status::Applied);
    replaced.action = Action::Replace;
    replaced.backup = Some("/backup/a".into());
    let ShippedChangeOutcome::Done {
        results,
        left,
        list_stale,
        ..
    } = state.finish_replace(vec![Reached::Answer(Answer::ShippedSkills {
        outcomes: vec![replaced],
    })])
    else {
        panic!("not done")
    };
    assert!(list_stale);
    assert!(left.is_empty());
    assert_eq!(results.len(), 2);
    assert!(
        results
            .iter()
            .any(|r| r.backup.as_deref() == Some("/backup/a"))
    );
}

#[test]
fn a_replace_that_stops_part_way_is_not_reported_failed() {
    let mut state = loaded();
    state.finish_change(Reached::Answer(Answer::ShippedSkills {
        outcomes: vec![
            shipped("a", "claude", Status::Left),
            shipped("b", "claude", Status::Left),
        ],
    }));
    let mut replaced = shipped("a", "claude", Status::Applied);
    replaced.action = Action::Replace;
    let outcome = state.finish_replace(vec![
        Reached::Answer(Answer::ShippedSkills {
            outcomes: vec![replaced],
        }),
        Reached::Failed("The work machine is busy".into()),
    ]);
    assert!(matches!(
        outcome,
        ShippedChangeOutcome::Unknown {
            list_stale: true,
            ..
        }
    ));
}

#[test]
fn a_lost_answer_is_unknown_and_never_done() {
    let mut state = loaded();
    assert!(matches!(
        state.finish_change(Reached::Lost("hung up".into())),
        ShippedChangeOutcome::Unknown {
            list_stale: true,
            ..
        }
    ));
    assert!(matches!(
        state.finish_change(Reached::Failed("busy".into())),
        ShippedChangeOutcome::Failed { .. }
    ));
}

#[test]
fn the_form_is_checked_before_the_repository_is_read() {
    let mut empty = form();
    empty.source = "  ".into();
    assert!(resolve_ask(&empty).is_err());
    let mut nowhere = form();
    nowhere.target = String::new();
    assert!(resolve_ask(&nowhere).is_err());
    assert_eq!(
        resolve_ask(&form()).unwrap(),
        Ask::ResolveExternalSkill {
            source: "acme/skills".into(),
            skill: Some("pdf".into()),
            reference: None,
            name: None,
            target: "claude".into(),
        }
    );
    assert_eq!(search_ask("  "), None);
}

#[test]
fn a_repository_of_several_skills_lists_them_with_what_picks_each() {
    let mut state = loaded();
    let answer = Answer::ExternalSkill {
        skill: Box::new(ExternalSkill::Choose {
            source: "acme/skills".into(),
            commit: "c".repeat(40),
            candidates: vec![
                SkillCandidate {
                    path: "skills/pdf".into(),
                    name: "pdf".into(),
                },
                SkillCandidate {
                    path: String::new(),
                    name: "root".into(),
                },
            ],
        }),
    };
    let ExternalSkillOutcome::Choose { candidates, .. } =
        state.finish_resolve(Reached::Answer(answer))
    else {
        panic!("not a choice")
    };
    assert_eq!(candidates[0].pick, "skills/pdf");
    assert_eq!(candidates[1].pick, "root");
}

#[test]
fn a_proposal_gives_the_whole_skill_and_what_the_confirmation_names() {
    let mut state = loaded();
    let view = resolved(&mut state, false);
    assert!(view.can_install && view.blocked.is_none());
    assert_eq!(view.skill_md, "---\nname: pdf\n---\nRead PDFs");
    let confirmation = &view.confirmation;
    assert_eq!(confirmation.title, "Install pdf?");
    assert_eq!(confirmation.repository, "acme/skills");
    assert_eq!(confirmation.commit, "a".repeat(40));
    assert_eq!(confirmation.reference.as_deref(), Some("main"));
    assert_eq!(confirmation.destination, "claude (profile)");
    assert_eq!(confirmation.folder, "/claude/pdf");
    assert_eq!(confirmation.files.len(), 2);
    assert!(confirmation.files[1].line.contains("executable"));
    assert_eq!(confirmation.total, "2.0 KiB");
    assert_eq!(
        confirmation.conflicts[0].label,
        "The skills folder is a link"
    );
    assert!(!confirmation.conflicts[0].blocking);
}

#[test]
fn an_install_is_made_only_from_a_confirmed_proposal_the_core_holds() {
    let mut state = loaded();
    let view = resolved(&mut state, false);
    assert!(state.install_ask(&view.proposal_id, false).is_err());
    assert!(state.install_ask("made up by the screen", true).is_err());
    assert_eq!(
        state.install_ask(&view.proposal_id, true).unwrap(),
        Ask::InstallExternalSkill {
            token: proposal(false).token,
            confirmed: true,
        }
    );
}

#[test]
fn a_blocked_proposal_is_never_installed_and_says_why() {
    let mut state = loaded();
    let view = resolved(&mut state, true);
    assert!(!view.can_install);
    assert_eq!(view.blocked.as_deref(), Some("A folder is already there"));
    assert_eq!(
        state.install_ask(&view.proposal_id, true),
        Err("A folder is already there".into())
    );
}

#[test]
fn an_installed_proposal_is_not_held_for_a_second_install() {
    let mut state = loaded();
    let view = resolved(&mut state, false);
    let done = state.finish_install(
        &view.proposal_id,
        Reached::Answer(Answer::SkillInstalled(SkillInstalled {
            backup: None,
            folder: "/claude/pdf".into(),
            files: 2,
            bytes: 2078,
        })),
    );
    let SkillInstallOutcome::Done {
        notice, list_stale, ..
    } = done
    else {
        panic!("not installed")
    };
    assert!(list_stale);
    assert!(notice.contains("2 files"));
    assert!(state.install_ask(&view.proposal_id, true).is_err());
}

#[test]
fn an_install_whose_answer_was_lost_is_unknown_and_keeps_its_proposal() {
    let mut state = loaded();
    let view = resolved(&mut state, false);
    let outcome = state.finish_install(&view.proposal_id, Reached::Lost("hung up".into()));
    assert!(matches!(
        outcome,
        SkillInstallOutcome::Unknown {
            list_stale: true,
            ..
        }
    ));
    assert!(state.install_ask(&view.proposal_id, true).is_ok());
    let refused = state.finish_install(
        &view.proposal_id,
        Reached::Answer(Answer::Failed {
            text: "What the commit holds is not what was shown".into(),
        }),
    );
    assert!(matches!(refused, SkillInstallOutcome::Failed { .. }));
}

#[test]
fn only_the_last_proposals_are_held() {
    let mut state = loaded();
    let first = resolved(&mut state, false);
    for _ in 0..PROPOSALS_HELD {
        resolved(&mut state, false);
    }
    assert!(state.install_ask(&first.proposal_id, true).is_err());
}

#[test]
fn reading_the_list_again_drops_the_proposals_of_the_one_before() {
    let mut state = loaded();
    let view = resolved(&mut state, false);
    state.finish_read(Reached::Answer(Answer::Skills(inventory())));
    assert!(state.install_ask(&view.proposal_id, true).is_err());
}

#[test]
fn a_delete_is_asked_only_of_a_listed_skill_and_after_the_confirmation() {
    let state = loaded();
    assert!(state.delete_ask("claude", "tuned", false).is_err());
    assert!(state.delete_ask("claude", "../etc", true).is_err());
    assert!(state.delete_ask("nowhere", "tuned", true).is_err());
    assert_eq!(
        state.delete_ask("claude", "tuned", true).unwrap(),
        Ask::DeleteSkill {
            place: "claude".into(),
            name: "tuned".into(),
        }
    );
    assert!(
        SkillsState::default()
            .delete_ask("claude", "tuned", true)
            .is_err()
    );
}

#[test]
fn a_delete_tells_what_became_of_the_skill_and_leaves_the_list_stale() {
    let mut state = loaded();
    let outcome = state.finish_delete(
        "common",
        "linked",
        Reached::Answer(Answer::SkillDeleted(SkillDeleted {
            path: "/common/linked".into(),
            link: true,
            backup: None,
        })),
    );
    let SkillDeleteOutcome::Done {
        notice,
        link,
        list_stale,
        ..
    } = outcome
    else {
        panic!("not deleted")
    };
    assert!(link && list_stale);
    assert!(notice.contains("link"));
    assert!(state.delete_ask("common", "linked", true).is_err());
    assert!(matches!(
        state.finish_delete("claude", "tuned", Reached::Lost("hung up".into())),
        SkillDeleteOutcome::Unknown {
            list_stale: true,
            ..
        }
    ));
}

#[test]
fn a_search_marks_the_skills_that_cannot_be_fetched_with_the_reason() {
    let outcome = finish_search(Reached::Answer(Answer::SkillSearch {
        results: vec![
            SkillSearchResult {
                name: "pdf".into(),
                source: "acme/skills".into(),
                installs: Some(10),
                fetchable: true,
            },
            SkillSearchResult {
                name: "odd".into(),
                source: "gitlab.com/x/y".into(),
                installs: None,
                fetchable: false,
            },
        ],
    }));
    let SkillSearchOutcome::Found { hits } = outcome else {
        panic!("not found")
    };
    assert_eq!(hits[0].unfetchable, None);
    assert!(
        hits[1]
            .unfetchable
            .as_deref()
            .unwrap()
            .contains("gitlab.com/x/y")
    );
}

#[test]
fn a_host_that_does_not_speak_skills_is_told_to_update() {
    let mut state = SkillsState::default();
    for outcome in [
        matches!(
            state.finish_read(Reached::Unsupported),
            SkillsReadOutcome::Unsupported { why } if why.contains("update")
        ),
        matches!(
            finish_preview(Reached::Unsupported),
            SkillPreviewOutcome::Unsupported { .. }
        ),
        matches!(
            state.finish_change(Reached::Unsupported),
            ShippedChangeOutcome::Unsupported { .. }
        ),
        matches!(
            finish_search(Reached::Unsupported),
            SkillSearchOutcome::Unsupported { .. }
        ),
        matches!(
            state.finish_resolve(Reached::Unsupported),
            ExternalSkillOutcome::Unsupported { .. }
        ),
        matches!(
            state.finish_install("x", Reached::Unsupported),
            SkillInstallOutcome::Unsupported { .. }
        ),
        matches!(
            state.finish_delete("a", "b", Reached::Unsupported),
            SkillDeleteOutcome::Unsupported { .. }
        ),
    ] {
        assert!(outcome);
    }
}

#[test]
fn replacing_local_edits_is_explicit_in_the_held_proposal() {
    let mut p = proposal(false);
    p.token.update = Some(Box::new(tsumugi_model::skills::SkillUpdate {
        previous: "b".repeat(40),
        edited: true,
        local_digest: "c".repeat(64),
        changes: vec!["Changed SKILL.md".into()],
    }));
    let view = loaded().proposal_view("held", &p);
    assert_eq!(view.confirm_label, "Replace local edits");
    assert!(view.update_summary.unwrap().contains("Changed SKILL.md"));
}
