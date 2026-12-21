use super::*;

#[test]
fn the_prompts_sent_open_whole_and_copy_their_text() {
    let prompt = |turn: u64, text: &str| tsumugi_model::links::Prompt {
        turn,
        text: text.into(),
        at_ms: None,
    };
    let links = Links {
        prompts: vec![
            prompt(2, "add a test\nfor the login"),
            prompt(1, "fix the login"),
        ],
        ..Default::default()
    };
    let run = scenario()
        .event(crate::config::testing::configured(
            "[[panel.session.tabs]]\ntitle = \"P\"\ncomponents = [\"prompts\"]\n",
        ))
        .event(work(read("a", with_links(links))))
        .send(shown(Some("a"), None));
    let Some(Listing::Entries(entries)) = entries_of(&run) else {
        panic!("rows listed");
    };
    let summaries: Vec<&str> = entries
        .iter()
        .filter_map(|e| match e {
            Entry::Prompt(p) => Some(p.summary()),
            _ => None,
        })
        .collect();
    assert_eq!(summaries, ["add a test", "fix the login"]);
    let opened = run.send(Msg::DetailsKey(Key::Open));
    let work = opened.state().hosts.own_work();
    assert_eq!(
        opened_prompt(&opened.state().details, work).map(|p| p.turn),
        Some(2)
    );
    let back = opened
        .send(Msg::DetailsBack)
        .send(Msg::DetailsKey(Key::Down));
    let copied = back.send(Msg::DetailsKey(Key::Copy));
    assert!(copied.effects().iter().any(|e| matches!(
        e,
        Effect::Copy { text, .. } if text == "fix the login"
    )));
}

#[test]
fn s_stages_what_is_not_staged_and_unstages_what_is_only_staged() {
    use tsumugi_protocol::GitOp;
    for (status, stages) in [
        (" M", true),
        ("??", true),
        (" D", true),
        ("MM", true),
        ("UU", true),
        ("M ", false),
        ("A ", false),
        ("D ", false),
    ] {
        let run = changing(&[(status, "a b.rs")]).send(Msg::DetailsKey(Key::Stage));
        let changes = vec![change_of(status, "a b.rs")];
        let op = if stages {
            GitOp::Stage { changes }
        } else {
            GitOp::Unstage { changes }
        };
        assert_eq!(git_effects(&run), [git(op)], "{status:?}");
    }
}

#[test]
fn s_works_on_the_row_the_cursor_is_on() {
    use tsumugi_protocol::GitOp;
    let run = changing(&[(" M", "a.rs"), ("M ", "b.rs")])
        .send(Msg::DetailsKey(Key::Down))
        .send(Msg::DetailsKey(Key::Stage));
    assert_eq!(
        git_effects(&run),
        [git(GitOp::Unstage {
            changes: vec![change_of("M ", "b.rs")]
        })]
    );
}

#[test]
fn capital_s_stages_everything_and_nothing_is_staged_where_no_change_is_selected() {
    use tsumugi_protocol::GitOp;
    let run = changing(&[(" M", "a.rs")]).send(Msg::DetailsKey(Key::StageAll));
    assert_eq!(git_effects(&run), [git(GitOp::StageAll)]);
    let nothing = changing(&[])
        .send(Msg::DetailsKey(Key::Stage))
        .send(Msg::DetailsKey(Key::Discard));
    assert_eq!(git_effects(&nothing), []);
    assert_eq!(nothing.state().overlays.confirm, None);
    let overview = scenario()
        .event(work(DetailsWork::default()))
        .send(shown(Some("a"), Some("/w")))
        .send(Msg::DetailsKey(Key::Stage));
    assert_eq!(git_effects(&overview), []);
}

#[test]
fn discarding_is_asked_first_and_only_a_yes_discards() {
    use tsumugi_protocol::GitOp;
    let asked = changing(&[("MM", "a.rs")]).send(Msg::DetailsKey(Key::Discard));
    assert_eq!(git_effects(&asked), []);
    assert!(matches!(
        asked.state().overlays.confirm,
        Some(crate::overlay::confirm::Ask::DiscardChanges { .. })
    ));
    let yes = asked.send(Msg::ConfirmAnswer(true));
    assert_eq!(
        git_effects(&yes),
        [git(GitOp::Discard {
            changes: vec![change_of("MM", "a.rs")]
        })]
    );
    let no = changing(&[("MM", "a.rs")])
        .send(Msg::DetailsKey(Key::Discard))
        .send(Msg::ConfirmAnswer(false));
    assert_eq!(git_effects(&no), []);
}

#[test]
fn a_file_in_conflict_cannot_be_discarded_and_says_so_without_asking() {
    let run = changing(&[("UU", "a.rs")]).send(Msg::DetailsKey(Key::Discard));
    assert_eq!(run.state().overlays.confirm, None);
    assert!(
        run.last_effects()
            .iter()
            .any(|e| matches!(e, Effect::Notice(text) if text.contains("in conflict")))
    );
}

#[test]
fn p_pulls_and_capital_p_pushes_without_asking() {
    use tsumugi_protocol::GitOp;
    let pulled = changing(&[]).send(Msg::DetailsKey(Key::Pull));
    assert_eq!(git_effects(&pulled), [git(GitOp::Pull)]);
    let pushed = changing(&[]).send(Msg::DetailsKey(Key::Push));
    assert_eq!(git_effects(&pushed), [git(GitOp::Push { lease: false })]);
}

#[test]
fn a_force_push_is_asked_first_and_pushes_with_the_lease() {
    use tsumugi_protocol::GitOp;
    let asked = changing(&[]).send(Msg::DetailsKey(Key::ForcePush));
    assert_eq!(git_effects(&asked), []);
    assert!(matches!(
        asked.state().overlays.confirm,
        Some(crate::overlay::confirm::Ask::ForcePush { .. })
    ));
    let yes = asked.send(Msg::ConfirmAnswer(true));
    assert_eq!(git_effects(&yes), [git(GitOp::Push { lease: true })]);
    let no = changing(&[])
        .send(Msg::DetailsKey(Key::ForcePush))
        .send(Msg::ConfirmAnswer(false));
    assert_eq!(git_effects(&no), []);
}

#[test]
fn c_gives_the_prompt_the_keys_and_what_is_sent_from_it_is_committed() {
    use crate::content::Area;
    use tsumugi_protocol::GitOp;
    let writing = changing(&[("M ", "a.rs")]).send(Msg::DetailsKey(Key::Commit));
    assert_eq!(writing.state().content.focus, Area::Prompt);
    assert!(writing.state().prompt.committing.is_some());
    let sent = writing.send(Msg::PromptSend).send(taken("fix: a\n\nwhy"));
    assert_eq!(
        git_effects(&sent),
        [Effect::Git {
            environment: here(),
            worktree: "/w".into(),
            op: GitOp::Commit {
                message: "fix: a\n\nwhy".into(),
                amend: false,
            },
            prompt: true,
        }]
    );
    let done = sent.send(Msg::PromptWent(true));
    assert!(done.last_effects().contains(&Effect::PromptSent));
    assert!(done.state().prompt.committing.is_none());
}

#[test]
fn a_commit_that_failed_puts_the_message_back_and_stays_a_commit() {
    let failed = changing(&[("M ", "a.rs")])
        .send(Msg::DetailsKey(Key::Commit))
        .send(Msg::PromptSend)
        .send(taken("fix: a"))
        .send(Msg::PromptWent(false));
    assert!(failed.last_effects().iter().any(|e| matches!(
        e,
        Effect::PromptRestore { text, .. } if text == "fix: a"
    )));
    assert!(failed.state().prompt.committing.is_some());
}

#[test]
fn leaving_the_prompt_gives_up_the_commit() {
    let left = changing(&[("M ", "a.rs")])
        .send(Msg::DetailsKey(Key::Commit))
        .send(Msg::Focus(crate::content::Area::Console));
    assert!(left.state().prompt.committing.is_none());
}

#[test]
fn an_amend_is_asked_first_and_then_starts_from_the_last_message() {
    use tsumugi_protocol::GitOp;
    let files = RepositoryRead {
        spot: Spot::Files(Rev::WorkingCopy),
        listing: Ok(Read::Files(Vec::new())),
        revision: Some(tsumugi_model::repository::Revision {
            id: "x-full".into(),
            short: "x".into(),
            description: "core: keep it\n\nWhy.".into(),
        }),
    };
    let asked = changing(&[])
        .event(patch(3).change(DetailsChange::Repository {
            worktree: "/w".into(),
            read: files,
        }))
        .send(Msg::DetailsKey(Key::Amend));
    assert!(asked.state().prompt.committing.is_none());
    assert!(matches!(
        asked.state().overlays.confirm,
        Some(crate::overlay::confirm::Ask::AmendCommit { .. })
    ));
    let yes = asked.send(Msg::ConfirmAnswer(true));
    assert!(yes.last_effects().iter().any(|e| matches!(
        e,
        Effect::PromptRestore { text, .. } if text == "core: keep it\n\nWhy."
    )));
    let sent = yes
        .send(Msg::PromptSend)
        .send(taken("core: keep it, better"));
    assert_eq!(
        git_effects(&sent),
        [Effect::Git {
            environment: here(),
            worktree: "/w".into(),
            op: GitOp::Commit {
                message: "core: keep it, better".into(),
                amend: true,
            },
            prompt: true,
        }]
    );
}

#[test]
fn r_gives_the_prompt_the_keys_starting_from_the_last_commit_under_headers() {
    use crate::content::Area;
    let writing = committed("core: keep it\n\nWhy.").send(Msg::DetailsKey(Key::CreatePull));
    assert_eq!(writing.state().content.focus, Area::Prompt);
    assert!(writing.state().prompt.pulling.is_some());
    assert!(writing.last_effects().iter().any(|e| matches!(
        e,
        Effect::PromptRestore { text, .. }
            if text == "Base: \nDraft: no\n\ncore: keep it\n\nWhy."
    )));
    assert_eq!(git_effects(&writing), []);
}

#[test]
fn what_is_sent_from_the_prompt_opens_a_pull_request_as_written() {
    let sent = committed("a")
        .send(Msg::DetailsKey(Key::CreatePull))
        .send(Msg::PromptSend)
        .send(taken("Base: develop\nDraft: yes\n\ncore: keep it\n\nWhy."));
    assert_eq!(
        git_effects(&sent),
        [pull_op(Some("develop"), "core: keep it", "Why.", true)]
    );
}

#[test]
fn a_pull_request_that_failed_puts_the_text_back_and_stays_a_pull_request() {
    let failed = committed("a")
        .send(Msg::DetailsKey(Key::CreatePull))
        .send(Msg::PromptSend)
        .send(taken("t\n\nb"))
        .send(Msg::PromptWent(false));
    assert!(failed.last_effects().iter().any(|e| matches!(
        e,
        Effect::PromptRestore { text, .. } if text == "t\n\nb"
    )));
    assert!(failed.state().prompt.pulling.is_some());
}

#[test]
fn a_pull_request_that_was_opened_is_shown_in_its_tab_and_ends_the_writing() {
    let done = committed("a")
        .send(Msg::DetailsKey(Key::CreatePull))
        .send(Msg::PromptSend)
        .send(taken("t"))
        .send(Msg::PromptWent(true))
        .send(Msg::PullCreated {
            environment: here(),
            worktree: "/w".into(),
            number: 12,
        });
    assert!(done.state().prompt.pulling.is_none());
    assert!(matches!(
        done.state().content.active(),
        Some(Tab::GitHub { number: 12, .. })
    ));
}

#[test]
fn a_title_that_is_missing_sends_nothing_and_keeps_what_was_written() {
    let refused = committed("a")
        .send(Msg::DetailsKey(Key::CreatePull))
        .send(Msg::PromptSend)
        .send(taken("Base: main\nDraft: no\n\n"));
    assert_eq!(git_effects(&refused), []);
    assert!(refused.last_effects().iter().any(|e| matches!(
        e,
        Effect::PromptRestore { text, .. } if text.starts_with("Base: main")
    )));
    assert!(refused.state().prompt.pulling.is_some());
    assert!(refused.state().prompt.sending.is_none());
}

#[test]
fn leaving_the_prompt_gives_up_the_pull_request_without_sending_anything() {
    let left = committed("a")
        .send(Msg::DetailsKey(Key::CreatePull))
        .send(Msg::Focus(crate::content::Area::Console));
    assert!(left.state().prompt.pulling.is_none());
    assert_eq!(git_effects(&left), []);
}

#[test]
fn a_branch_with_a_pull_request_open_says_so_instead_of_writing_another() {
    let mut repository = tsumugi_model::github::Repository::new("o/r");
    repository.pulls = Some(Ok(vec![tsumugi_model::github::Item {
        number: 7,
        pull: Some(tsumugi_model::github::Pull {
            head: "main".into(),
            base: "trunk".into(),
            head_sha: String::new(),
            additions: 0,
            deletions: 0,
            changed_files: 0,
            review: None,
            requested: Vec::new(),
            checks: Default::default(),
        }),
        ..Default::default()
    }]));
    let run = scenario()
        .event(snapshot().listed(listed().session(session("a").cwd("/r"))))
        .event(patch(2).change(tsumugi_protocol::TreeChange::GitHub {
            repository: "/r".into(),
            github: Some(Box::new(repository)),
        }))
        .send(shown(Some("a"), Some("/r")))
        .send(Msg::DetailsKey(Key::CreatePull));
    assert!(run.state().prompt.pulling.is_none());
    assert!(run.last_effects().iter().any(|e| matches!(
        e,
        Effect::Notice(text) if text.contains("#7")
    )));
}

#[test]
fn m_asks_the_recipe_s_agent_for_the_commit_message_and_commits_nothing() {
    use tsumugi_model::AiAction;
    let asked = changing(&[("M ", "a.rs")]).send(Msg::DetailsKey(Key::GenerateCommit));
    assert_eq!(
        generating(&asked),
        [Effect::GenerateText {
            environment: here(),
            worktree: "/w".into(),
            action: AiAction::CommitMessage,
            profile: None,
            args: Vec::new(),
            template: "{basePrompt}".into(),
        }]
    );
    assert_eq!(git_effects(&asked), []);
    assert!(asked.state().prompt.committing.is_none());
    // One press at a time: the agent is still writing.
    let again = asked.send(Msg::DetailsKey(Key::GenerateCommit));
    assert_eq!(generating(&again), []);
}

#[test]
fn a_commit_message_is_not_asked_for_when_nothing_is_staged() {
    let asked =
        changing(&[(" M", "a.rs"), ("??", "b.rs")]).send(Msg::DetailsKey(Key::GenerateCommit));
    assert_eq!(generating(&asked), []);
    assert!(
        asked
            .last_effects()
            .iter()
            .any(|e| matches!(e, Effect::Notice(text) if text.contains("Nothing is staged")))
    );
}

#[test]
fn the_repository_s_recipe_decides_the_agent_arguments_and_template_asked_with() {
    let settings = "[ai_actions.commit_message]\nprofile = 'codex'\nargs = '--model x'\n\
             template = 'Be brief. {basePrompt}'\n\
             [[ai_actions.repositories]]\npath = '/w'\naction = 'commit_message'\n\
             template = 'Japanese. {basePrompt}'\n";
    let asked = changing(&[("M ", "a.rs")])
        .with_state(with_recipes(settings))
        .send(Msg::DetailsKey(Key::GenerateCommit));
    assert!(matches!(
        generating(&asked).as_slice(),
        [Effect::GenerateText { profile: Some(p), args, template, .. }]
            if p.as_str() == "codex"
                && args == &["--model".to_string(), "x".to_string()]
                && template == "Japanese. {basePrompt}"
    ));
    let undefined = changing(&[("M ", "a.rs")])
        .with_state(with_recipes(
            "[ai_actions.commit_message]\nprofile = 'nope'\n",
        ))
        .send(Msg::DetailsKey(Key::GenerateCommit));
    assert_eq!(generating(&undefined), []);
    assert!(
        undefined
            .last_effects()
            .iter()
            .any(|e| matches!(e, Effect::Notice(text) if text.contains("`nope`")))
    );
}

#[test]
fn what_the_agent_wrote_waits_in_the_prompt_until_the_user_sends_it() {
    use tsumugi_model::AiAction;
    use tsumugi_protocol::GitOp;
    let wrote = |text: &str| Msg::GeneratedText {
        environment: here(),
        worktree: "/w".into(),
        action: AiAction::CommitMessage,
        result: Ok(text.into()),
    };
    let run = changing(&[("M ", "a.rs")])
        .send(Msg::DetailsKey(Key::GenerateCommit))
        .send(wrote("core: add a\n\nWhy."));
    assert_eq!(written(&run).as_deref(), Some("core: add a\n\nWhy."));
    assert!(run.state().prompt.committing.is_some());
    assert_eq!(git_effects(&run), []);
    assert!(!run.state().ai.is_writing());
    // Only sending it from the prompt commits, with what the user left there.
    let sent = run.send(Msg::PromptSend).send(taken("core: add a, edited"));
    assert_eq!(
        git_effects(&sent),
        [Effect::Git {
            environment: here(),
            worktree: "/w".into(),
            op: GitOp::Commit {
                message: "core: add a, edited".into(),
                amend: false,
            },
            prompt: true,
        }]
    );
}

#[test]
fn an_agent_that_failed_writes_nothing_and_says_why() {
    use tsumugi_model::AiAction;
    let run = changing(&[("M ", "a.rs")])
        .send(Msg::DetailsKey(Key::GenerateCommit))
        .send(Msg::GeneratedText {
            environment: here(),
            worktree: "/w".into(),
            action: AiAction::CommitMessage,
            result: Err("codex ended with status 1: not logged in".into()),
        });
    assert!(written(&run).is_none());
    assert!(run.state().prompt.committing.is_none());
    assert!(
        run.last_effects()
            .iter()
            .any(|e| matches!(e, Effect::Notice(text) if text.contains("not logged in")))
    );
    assert!(!run.state().ai.is_writing());
}

#[test]
fn a_asks_for_the_pull_request_and_puts_it_under_the_headers_to_read() {
    use tsumugi_model::AiAction;
    let asked = committed("core: x").send(Msg::DetailsKey(Key::DraftPull));
    assert!(matches!(
        generating(&asked).as_slice(),
        [Effect::GenerateText {
            action: AiAction::PullRequest,
            ..
        }]
    ));
    assert_eq!(git_effects(&asked), []);
    let run = asked.send(Msg::GeneratedText {
        environment: here(),
        worktree: "/w".into(),
        action: AiAction::PullRequest,
        result: Ok("core: add x\n\nProblem.".into()),
    });
    assert_eq!(
        written(&run).as_deref(),
        Some("Base: \nDraft: no\n\ncore: add x\n\nProblem.")
    );
    assert!(run.state().prompt.pulling.is_some());
    assert_eq!(git_effects(&run), []);
}

#[test]
fn h_without_a_refused_commit_says_there_is_nothing_to_fix() {
    let run = changing(&[("M ", "a.rs")]).send(Msg::DetailsKey(Key::FixCommit));
    assert!(
        run.last_effects()
            .iter()
            .any(|e| matches!(e, Effect::Notice(text) if text.contains("No commit was refused")))
    );
    assert_eq!(written(&run), None);
}

#[test]
fn a_refused_commit_is_fixed_in_a_draft_the_user_sends_and_never_by_bypassing_the_hook() {
    let refused = changing(&[("M ", "a.rs"), (" M", "other.rs")])
        .send(Msg::CommitRefused {
            environment: here(),
            worktree: "/w".into(),
            message: "core: add a".into(),
            output: "eslint: a.rs:1 no-unused".into(),
        })
        .with_state(with_recipes(
            "[ai_actions.fix_commit_failure]\nprofile = 'pi'\n",
        ))
        .send(Msg::DetailsKey(Key::FixCommit));
    let text = written(&refused).expect("no prompt was written");
    assert!(text.contains("eslint: a.rs:1 no-unused"), "{text}");
    assert!(text.contains("\"core: add a\""), "{text}");
    assert!(
        text.contains("\"a.rs\"") && !text.contains("other.rs"),
        "{text}"
    );
    assert!(
        text.contains("Do not bypass hooks with --no-verify"),
        "{text}"
    );
    assert!(text.contains("Do not commit, push"), "{text}");
    assert_eq!(git_effects(&refused), []);
    // The session is of the recipe's profile, and starts only once sent.
    let draft = refused.state().content.active().cloned().unwrap();
    assert!(matches!(draft, Tab::Draft { .. }));
    assert_eq!(
        refused
            .state()
            .content
            .drafts
            .options
            .get(&draft)
            .and_then(|o| o.profile.as_ref())
            .map(|p| p.as_str()),
        Some("pi")
    );
}

#[test]
fn a_commit_that_went_through_forgets_the_refusal() {
    let run = changing(&[("M ", "a.rs")])
        .send(Msg::CommitRefused {
            environment: here(),
            worktree: "/w".into(),
            message: "m".into(),
            output: "x".into(),
        })
        .send(Msg::CommitMade {
            environment: here(),
            worktree: "/w".into(),
        })
        .send(Msg::DetailsKey(Key::FixCommit));
    assert_eq!(written(&run), None);
}
