use super::*;
use crate::{content::Area, testing::there};
use tsumugi_model::repository::{Operation, Revision};
use tsumugi_protocol::GitOp;

fn machine(id: &str, file: &str) -> SnapshotBuilder {
    let reads = vec![
        RepositoryRead {
            spot: Spot::Files(Rev::WorkingCopy),
            listing: Ok(Read::Files(vec![change_of(" M", file)])),
            revision: Some(Revision {
                author: String::new(),
                id: id.into(),
                short: id.into(),
                description: file.into(),
            }),
        },
        RepositoryRead {
            spot: Spot::Log,
            listing: Ok(Read::Log(vec![commit_of(id, file, &[])])),
            revision: None,
        },
    ];
    snapshot()
        .listed(listed().session(session(id).cwd("/w")))
        .details(DetailsWork {
            repositories: BTreeMap::from([("/w".into(), reads)]),
            ..Default::default()
        })
}

fn remote(tab: usize) -> Scenario {
    let row = Item::Worktree(there(), "/w".into());
    let run = scenario()
        .send(Msg::EnvironmentOpened {
            environment: there(),
            name: "Other".into(),
        })
        .event(machine("a", "local.rs"))
        .event_from(there(), machine("b", "remote.rs"))
        .send(shown(Some("a"), Some("/w")))
        .send(Msg::Focus(Area::Sidebar))
        .send(Msg::TreeSelect(Some(row.clone())))
        .with_state(|state| {
            crate::sidebar::preview_soon(state, Some(row));
        });
    let moves = run.state().sidebar.moves;
    let run = run
        .send(Msg::PreviewDue(moves))
        .send(Msg::Focus(Area::Details))
        .send(Msg::DetailsTab(tab));
    let state = run.state();
    assert!(state.content.active().is_none());
    assert_eq!(crate::content::shown_environment(state), here());
    assert_eq!(state.details.shown.environment, there());
    assert_eq!(
        state.details.shown.worktree.as_deref(),
        Some(Path::new("/w"))
    );
    let listing = entry_listing(&state.details, state.hosts.whole(&there()));
    let Some(Listing::Entries(rows)) = listing else {
        panic!("missing remote rows")
    };
    let at = rows
        .iter()
        .position(|row| matches!(row, Entry::Changed(_) | Entry::Commit(_)))
        .unwrap();
    run.send(Msg::DetailsSelect(at))
}

fn target(op: GitOp, prompt: bool) -> Effect {
    Effect::Git {
        environment: there(),
        worktree: "/w".into(),
        op,
        prompt,
    }
}

#[test]
fn stage_uses_the_file_on_the_machine_the_panel_describes() {
    let run = remote(CHANGES).send(Msg::DetailsKey(Key::Stage));
    assert_eq!(
        git_effects(&run),
        [target(
            GitOp::Stage {
                changes: vec![change_of(" M", "remote.rs")]
            },
            false
        )]
    );
}

#[test]
fn discard_keeps_the_selected_machine_and_change_until_confirmed() {
    let run = remote(CHANGES)
        .send(Msg::DetailsKey(Key::Discard))
        .send(Msg::Focus(Area::Console))
        .send(Msg::ConfirmAnswer(true));
    assert_eq!(
        git_effects(&run),
        [target(
            GitOp::Discard {
                changes: vec![change_of(" M", "remote.rs")]
            },
            false
        )]
    );
}

#[test]
fn committing_after_staging_keeps_both_operations_on_the_same_machine() {
    let run = remote(CHANGES)
        .send(Msg::DetailsKey(Key::Stage))
        .send(Msg::DetailsKey(Key::Commit))
        .send(Msg::PromptSend)
        .send(Msg::PromptTaken(Box::new(crate::prompt::send::Taken {
            text: "fix".into(),
            ..Default::default()
        })));
    let ops: Vec<_> = run
        .effects()
        .iter()
        .filter(|e| matches!(e, Effect::Git { .. }))
        .cloned()
        .collect();
    assert_eq!(
        ops,
        [
            target(
                GitOp::Stage {
                    changes: vec![change_of(" M", "remote.rs")]
                },
                false
            ),
            target(
                GitOp::Commit {
                    message: "fix".into(),
                    amend: false
                },
                true
            ),
        ]
    );
}

#[test]
fn the_log_keeps_the_commit_and_machine_it_asked_about() {
    let run = remote(LOG)
        .send(Msg::DetailsKey(Key::LogCherryPick))
        .send(Msg::Focus(Area::Console))
        .send(Msg::ConfirmAnswer(true));
    assert_eq!(
        git_effects(&run),
        [target(
            GitOp::CherryPick {
                commit: commit_of("b", "remote.rs", &[]).id
            },
            false
        )]
    );
}

#[test]
fn the_editor_opens_the_remote_change() {
    let run = remote(CHANGES).send(Msg::DetailsKey(Key::Neovim));
    assert!(run.last_effects().contains(&Effect::StartDiffEditor {
        place: Place::at(&there(), "/w"),
        spot: Spot::Diff(Rev::WorkingCopy, change_of(" M", "remote.rs")),
        line: None
    }));
}

#[test]
fn a_reread_goes_to_the_machine_the_panel_describes() {
    let run = remote(CHANGES).send(Msg::DetailsReadAgain);
    assert!(run.last_effects().contains(&Effect::Host {
        environment: there(),
        request: Request::ReadAgain
    }));
}

#[test]
fn abort_uses_the_operation_in_the_remote_worktree() {
    let branch = branching(&[], Some(Operation::Merge), vec![]);
    let read = branch
        .state()
        .hosts
        .own_work()
        .unwrap()
        .details
        .repository(Path::new("/w"), &Spot::Branch)
        .unwrap()
        .clone();
    let run = remote(CHANGES)
        .event_from(
            there(),
            patch(2).change(DetailsChange::Repository {
                worktree: "/w".into(),
                read,
            }),
        )
        .send(Msg::DetailsKey(Key::Abort))
        .send(Msg::Focus(Area::Console))
        .send(Msg::ConfirmAnswer(true));
    assert_eq!(git_effects(&run), [target(GitOp::Abort, false)]);
}

#[test]
fn amend_reads_the_original_worktrees_message_after_moving_elsewhere() {
    let run = remote(CHANGES)
        .send(Msg::DetailsKey(Key::Amend))
        .send(Msg::Focus(Area::Sidebar))
        .send(Msg::TreeSelect(Some(Item::Workspace(here(), "/r".into()))))
        .send(Msg::ConfirmAnswer(true));
    assert_eq!(written(&run).as_deref(), Some("remote.rs"));
}

#[test]
fn a_click_opens_the_file_the_remote_list_shows() {
    let run = remote(CHANGES);
    let state = run.state();
    let listing = entry_listing(&state.details, state.hosts.whole(&there())).unwrap();
    let at = state.details.drill.selected(&listing).unwrap();
    let opened = run.send(Msg::DetailsClick(at));
    assert_eq!(
        opened.state().details.drill.spot(),
        Some(Spot::Diff(Rev::WorkingCopy, change_of(" M", "remote.rs")))
    );
}

#[test]
fn a_change_menu_closes_when_the_machine_changes_under_it() {
    use crate::overlay::context_menu::{Reach, Target};
    let run = remote(CHANGES).send(Msg::MenuOpen {
        x: 0.,
        y: 0.,
        target: Target::Change { at: 0 },
        reach: Reach::Here,
    });
    assert!(run.state().overlays.menu.is_some());
    let moved = run.send(Msg::Focus(Area::Console));
    assert_eq!(moved.state().details.shown.environment, here());
    assert!(moved.state().overlays.menu.is_none());
}

#[test]
fn generated_pull_text_checks_the_original_branch_after_moving_elsewhere() {
    let pulls = with_pulls(&[(7, "main")]);
    let github = crate::tree::github(pulls.state().hosts.work(&here()), Path::new("/r"))
        .unwrap()
        .clone();
    let run = remote(CHANGES)
        .event_from(
            there(),
            patch(2).change(tsumugi_protocol::TreeChange::GitHub {
                repository: "/r".into(),
                github: Some(Box::new(github)),
            }),
        )
        .send(Msg::DetailsKey(Key::DraftPull))
        .send(Msg::Focus(Area::Sidebar))
        .send(Msg::TreeSelect(Some(Item::Workspace(here(), "/r".into()))))
        .send(Msg::GeneratedText {
            environment: there(),
            worktree: "/w".into(),
            action: tsumugi_model::AiAction::PullRequest,
            result: Ok("Title".into()),
        });
    assert!(notice_of(&run).is_some_and(|text| text.contains("#7")));
}

#[test]
fn a_generated_commit_cannot_be_sent_as_a_pull_request_on_the_other_machine() {
    let run = remote(CHANGES)
        .send(Msg::DetailsKey(Key::CreatePull))
        .send(Msg::GeneratedText {
            environment: here(),
            worktree: "/w".into(),
            action: tsumugi_model::AiAction::CommitMessage,
            result: Ok("fix".into()),
        });
    assert!(run.state().prompt.committing.is_some());
    assert!(run.state().prompt.pulling.is_none());
}

#[test]
fn only_the_described_machine_supplies_profiles() {
    let run = remote(CHANGES)
        .with_state(with_recipes(
            "[[panel.session.tabs]]\ntitle='Profiles'\ncomponents=['profiles']",
        ))
        .send(Msg::DetailsTab(0));
    assert!(crate::settle::sight(run.state(), &there()).agents);
    assert!(!crate::settle::sight(run.state(), &here()).agents);
}

#[test]
fn a_remote_diff_disappears_when_its_machine_reports_it_empty() {
    let run = remote(CHANGES).send(Msg::DetailsKey(Key::Open));
    let spot = Spot::Diff(Rev::WorkingCopy, change_of(" M", "remote.rs"));
    assert_eq!(run.state().details.drill.spot(), Some(spot.clone()));
    let run = run.event_from(
        there(),
        patch(2).change(DetailsChange::Repository {
            worktree: "/w".into(),
            read: RepositoryRead {
                spot,
                listing: Ok(Read::Diff(vec![])),
                revision: None,
            },
        }),
    );
    assert!(run.state().details.drill.spot().is_none());
}

#[test]
fn the_drawn_rows_never_borrow_the_other_machines_readings() {
    let run = remote(CHANGES);
    let state = run.state();
    let hosts = state.hosts.without_details();
    let mut readings = state.hosts.readings();
    let details = &state.details;
    let drawn = |readings: &crate::host::Readings| {
        parts(details, details.shown.joined(&hosts, readings))
            .into_iter()
            .flat_map(|part| part.rows)
            .filter_map(|entry| match entry {
                Entry::Changed(change) => Some(change.path),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(drawn(&readings), ["remote.rs"]);
    readings.remove(&there());
    assert!(drawn(&readings).is_empty());
}

#[test]
fn a_file_clicked_inside_a_commit_uses_the_remote_listing() {
    let rev = Rev::Commit(commit_of("b", "remote.rs", &[]).id);
    let change = change_of("M", "inside.rs");
    let run = remote(LOG)
        .send(Msg::DetailsKey(Key::Open))
        .event_from(
            there(),
            patch(2).change(DetailsChange::Repository {
                worktree: "/w".into(),
                read: RepositoryRead {
                    spot: Spot::Files(rev.clone()),
                    listing: Ok(Read::Files(vec![change.clone()])),
                    revision: None,
                },
            }),
        )
        .send(Msg::DetailsOpenRow(0));
    assert_eq!(
        run.state().details.drill.spot(),
        Some(Spot::Diff(rev, change))
    );
}
