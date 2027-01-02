use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::actions::Action;
use crate::capture::Keeping;
use crate::content::Area;
use crate::effect::Effect;
use crate::msg::Msg;
use crate::overlay::context_menu::{Reach, Target, entries};
use crate::overlay::{Holder, NewTask, holder};
use crate::scenario::Scenario;
use crate::testing::{here, session, session_tab, show};

use super::*;

fn perform(run: Scenario, action: Action) -> Scenario {
    run.send(Msg::Perform {
        action,
        key: None,
        probe: Box::default(),
    })
}

fn asks(run: &Scenario) -> Vec<Effect> {
    run.last_effects()
        .iter()
        .filter(|e| !matches!(e, Effect::Host { .. }))
        .cloned()
        .collect()
}

/// The New Task form open on project `p1`.
fn new_task() -> Scenario {
    Scenario::new().with_state(|state| {
        state.overlays.new_task = Some(NewTask {
            environment: here(),
            project: "p1".into(),
            start: true,
            attached: Vec::new(),
        })
    })
}

/// A session shown with the prompt focused.
fn prompt() -> Scenario {
    Scenario::new()
        .event(crate::testing::listing([session("a")]))
        .send(show(session_tab("a")))
        .send(Msg::Focus(Area::Prompt))
}

fn attached(run: &Scenario) -> Vec<PathBuf> {
    super::attached(run.state(), Input::NewTask).to_vec()
}

#[test]
fn an_address_is_told_from_a_file_and_only_image_files_go_as_images() {
    assert!(is_address(Path::new("https://example.com/a.png")));
    assert!(is_address(Path::new("http://localhost:3000")));
    assert!(!is_address(Path::new("/notes/https.md")));
    assert!(is_picture(Path::new("/shots/a.PNG")));
    assert!(!is_picture(Path::new("https://example.com/a.png")));
    assert!(!is_picture(Path::new("/docs/plan.md")));
}

#[test]
fn a_link_typed_is_taken_trimmed_and_nothing_typed_attaches_nothing() {
    assert_eq!(
        typed_link("  https://example.com \n"),
        Some(PathBuf::from("https://example.com"))
    );
    assert_eq!(typed_link("   "), None);
}

#[test]
fn the_attach_menu_offers_screenshots_a_file_from_the_work_machine_one_from_the_computer_and_a_link()
 {
    let offered: Vec<Action> = entries(&Target::Attach(Input::Prompt), None, Reach::Here)
        .into_iter()
        .map(|(action, _)| action)
        .collect();
    assert_eq!(
        offered,
        [
            Action::AttachScreenshot,
            Action::AttachScreenshotLater,
            Action::AttachScreenClip,
            Action::AttachFile,
            Action::AttachBrowse,
            Action::AttachLink,
            Action::AttachIssue,
        ]
    );
}

#[test]
fn the_attach_actions_are_for_a_form_open_before_the_prompt() {
    assert_eq!(asking(new_task().state()), Some(Input::NewTask));
    assert_eq!(asking(prompt().state()), Some(Input::Prompt));
    let issues = Scenario::new().with_state(|state| {
        state.overlays.local_issues = Some(crate::overlay::LocalIssues {
            place: crate::tree::Place::at(&here(), "/w"),
            selected: None,

            attached: Vec::new(),
            editing: None,
            edit_attached: Vec::new(),
            trail: Vec::new(),
        })
    });
    assert_eq!(asking(issues.state()), Some(Input::LocalIssue));
}

#[test]
fn the_menu_opens_at_the_button_of_the_input_asking() {
    assert_eq!(
        asks(&perform(prompt(), Action::AttachMenu)),
        [Effect::OpenAttachMenu(Input::Prompt)]
    );
    assert_eq!(
        asks(&perform(new_task(), Action::AttachMenu)),
        [Effect::OpenAttachMenu(Input::NewTask)]
    );
}

#[test]
fn a_screenshot_for_a_form_needs_no_worktree_and_is_kept_for_the_form() {
    let run = perform(new_task(), Action::AttachScreenshot);
    assert!(matches!(
        asks(&run)[..],
        [Effect::CaptureScreen { delay, .. }] if delay == Duration::ZERO
    ));
    let choosing = run.send(Msg::CaptureTaken(vec![[800, 600]]));
    // The stills hold the keys over the form.
    assert_eq!(holder(choosing.state()), Some(Holder::Capture));
    let tab = choosing.state().content.active().cloned();
    let kept = choosing.send(Msg::CaptureDrag {
        from: [10.0, 10.0],
        to: [110.0, 60.0],
        done: true,
    });
    assert_eq!(
        asks(&kept),
        [Effect::KeepCapture {
            keeping: Keeping::Attachment(Input::NewTask),
            tab,
            screen: 0,
            part: [10, 10, 100, 50],
        }]
    );
}

#[test]
fn a_screenshot_later_for_the_prompt_waits_the_seconds_the_settings_give() {
    let run = perform(prompt(), Action::AttachScreenshotLater);
    assert!(matches!(
        asks(&run)[..],
        [Effect::CaptureScreen { delay, .. }] if delay == Duration::from_secs(5)
    ));
    let kept = run
        .send(Msg::CaptureTaken(vec![[800, 600]]))
        .send(Msg::HeldKey(tsumugi_model::Key::new("Enter")));
    assert!(matches!(
        asks(&kept)[..],
        [Effect::KeepCapture {
            keeping: Keeping::Attachment(Input::Prompt),
            ..
        }]
    ));
}

#[test]
fn a_clip_for_a_form_is_recorded_and_kept_for_it() {
    let run = perform(new_task(), Action::AttachScreenClip);
    let id = run.state().overlays.capture.as_ref().unwrap().id;
    assert_eq!(asks(&run), [Effect::RecordScreen { id }]);

    let kept = run.send(Msg::CaptureComposed { id });
    assert!(matches!(
        asks(&kept)[..],
        [Effect::KeepClip {
            keeping: Keeping::Attachment(Input::NewTask),
            ..
        }]
    ));
}

#[test]
fn what_is_attached_to_a_form_is_kept_once_in_order_and_removed_on_request() {
    let run = new_task()
        .send(Msg::Attach {
            into: Input::NewTask,
            paths: vec!["/a.png".into(), "/plan.md".into()],
        })
        .send(Msg::Attach {
            into: Input::NewTask,
            paths: vec!["/a.png".into(), "https://example.com".into()],
        });
    assert_eq!(
        attached(&run),
        [
            PathBuf::from("/a.png"),
            PathBuf::from("/plan.md"),
            PathBuf::from("https://example.com"),
        ]
    );
    let run = run.send(Msg::Detach {
        from: Input::NewTask,
        path: "/plan.md".into(),
    });
    assert_eq!(
        attached(&run),
        [
            PathBuf::from("/a.png"),
            PathBuf::from("https://example.com")
        ]
    );
    let run = run.send(Msg::AttachClear(Input::NewTask));
    assert!(attached(&run).is_empty());
}

#[test]
fn what_is_attached_to_the_prompt_goes_to_the_window_s_prompt() {
    let run = prompt().send(Msg::Attach {
        into: Input::Prompt,
        paths: vec!["/plan.md".into()],
    });
    assert_eq!(
        asks(&run),
        [Effect::PromptAttach {
            tab: Some(session_tab("a")),
            paths: vec!["/plan.md".into()],
        }]
    );
}

#[test]
fn what_is_attached_to_a_form_closed_since_is_let_go() {
    let run = Scenario::new().send(Msg::Attach {
        into: Input::NewTask,
        paths: vec!["/a.png".into()],
    });
    assert!(asks(&run).is_empty());
}

#[test]
fn the_link_field_opens_for_the_input_asking_and_closes_once_it_attaches() {
    let run = perform(new_task(), Action::AttachLink);
    assert_eq!(run.state().overlays.linking, Some(Input::NewTask));
    assert_eq!(holder(run.state()), Some(Holder::Linking));
    let run = run.send(Msg::Attach {
        into: Input::NewTask,
        paths: vec!["https://example.com".into()],
    });
    assert_eq!(run.state().overlays.linking, None);
    assert_eq!(attached(&run), [PathBuf::from("https://example.com")]);
    let closed = perform(new_task(), Action::AttachLink).send(Msg::LinkClose);
    assert_eq!(closed.state().overlays.linking, None);
}

#[test]
fn a_file_is_picked_among_the_files_of_the_worktree_shown() {
    let run = perform(new_task(), Action::AttachFile);
    let Some(crate::picker::Picking::Go(picker)) = &run.state().picker.open else {
        panic!("no picker open");
    };
    assert_eq!(
        picker.purpose,
        crate::picker::Purpose::Attach(Input::NewTask)
    );
    assert_eq!(picker.aim().sources, [crate::settings::PickerSource::Files]);
}

#[test]
fn an_image_pasted_or_dropped_on_a_form_is_kept_for_the_form() {
    let run = new_task().send(Msg::ImagePasted {
        mime: "image/png".into(),
        data: "AAAA".into(),
    });
    assert_eq!(
        asks(&run),
        [Effect::KeepAttachment {
            into: Input::NewTask,
            mime: "image/png".into(),
            data: "AAAA".into(),
        }]
    );
    let dropped = new_task().send(Msg::FilesDropped(vec![
        "/shot.png".into(),
        "/plan.md".into(),
    ]));
    assert_eq!(
        asks(&dropped),
        [Effect::KeepAttachmentFiles {
            into: Input::NewTask,
            paths: vec!["/shot.png".into()],
        }]
    );
    assert_eq!(attached(&dropped), [PathBuf::from("/plan.md")]);
}

#[test]
fn a_file_other_than_an_image_dropped_on_the_prompt_is_attached_as_it_is() {
    let run = prompt().send(Msg::FilesDropped(vec![
        "/shot.png".into(),
        "/plan.md".into(),
    ]));
    assert_eq!(
        asks(&run),
        [
            Effect::KeepImageFiles(vec!["/shot.png".into()]),
            Effect::PromptAttach {
                tab: Some(session_tab("a")),
                paths: vec!["/plan.md".into()],
            },
        ]
    );
}

/// The issue sheet open on one issue, with its edit begun when `editing`.
fn editing_issue(editing: Option<&str>) -> Scenario {
    Scenario::new()
        .with_state(|state| {
            state.overlays.local_issues = Some(crate::overlay::LocalIssues {
                place: crate::tree::Place::at(&here(), "/w"),
                selected: None,

                attached: Vec::new(),
                editing: None,
                edit_attached: Vec::new(),
                trail: Vec::new(),
            })
        })
        .send(Msg::IssueEdit(editing.map(str::to_string)))
}

fn edit_attached(run: &Scenario) -> Vec<PathBuf> {
    super::attached(run.state(), Input::IssueEdit).to_vec()
}

#[test]
fn an_issue_edit_takes_the_attach_actions_before_the_new_issue_form() {
    assert_eq!(
        asking(editing_issue(Some("a")).state()),
        Some(Input::IssueEdit)
    );
    assert_eq!(asking(editing_issue(None).state()), Some(Input::LocalIssue));
    assert_eq!(
        asks(&perform(editing_issue(Some("a")), Action::AttachMenu)),
        [Effect::OpenAttachMenu(Input::IssueEdit)]
    );
}

#[test]
fn an_issue_edit_keeps_what_is_pasted_dropped_or_attached_for_itself() {
    let run = editing_issue(Some("a")).send(Msg::ImagePasted {
        mime: "image/png".into(),
        data: "AAAA".into(),
    });
    assert_eq!(
        asks(&run),
        [Effect::KeepAttachment {
            into: Input::IssueEdit,
            mime: "image/png".into(),
            data: "AAAA".into(),
        }]
    );
    let run = editing_issue(Some("a"))
        .send(Msg::FilesDropped(vec!["/plan.md".into()]))
        .send(Msg::Attach {
            into: Input::IssueEdit,
            paths: vec!["https://example.com".into()],
        });
    assert_eq!(
        edit_attached(&run),
        [
            PathBuf::from("/plan.md"),
            PathBuf::from("https://example.com")
        ]
    );
    let run = run.send(Msg::Detach {
        from: Input::IssueEdit,
        path: "/plan.md".into(),
    });
    assert_eq!(edit_attached(&run), [PathBuf::from("https://example.com")]);
    // The new issue's own attachments are left alone.
    assert!(super::attached(run.state(), Input::LocalIssue).is_empty());
}

#[test]
fn ending_an_edit_or_beginning_another_lets_its_attachments_go() {
    let attached = |run: Scenario| {
        run.send(Msg::Attach {
            into: Input::IssueEdit,
            paths: vec!["/plan.md".into()],
        })
    };
    let ended = attached(editing_issue(Some("a"))).send(Msg::IssueEdit(None));
    assert!(edit_attached(&ended).is_empty());
    let other = attached(editing_issue(Some("a"))).send(Msg::IssueEdit(Some("b".into())));
    assert!(edit_attached(&other).is_empty());
    assert_eq!(
        other
            .state()
            .overlays
            .local_issues
            .as_ref()
            .and_then(|sheet| sheet.editing.as_deref()),
        Some("b")
    );
    let closed = attached(editing_issue(Some("a"))).send(Msg::LocalIssuesClose);
    assert!(closed.state().overlays.local_issues.is_none());
}

/// `run` with the work host of the window's environment on another computer,
/// speaking `version`.
fn on_work_machine(run: Scenario, version: tsumugi_protocol::Version) -> Scenario {
    run.with_state(|state| {
        let environment = state.hosts.environment.clone();
        state.hosts.on_work_machine(&environment);
        state.hosts.own_mut().link = crate::host::Link::Ready { version };
    })
}

fn chosen(path: &str, size: u64) -> Chosen {
    Chosen::sized(path.into(), size)
}

fn choose(run: Scenario, into: Input, files: Vec<Chosen>) -> Scenario {
    run.send(Msg::FilesChosen { into, files })
}

#[test]
fn the_file_chooser_opens_for_the_input_asking() {
    assert_eq!(
        asks(&perform(prompt(), Action::AttachBrowse)),
        [Effect::BrowseFiles(Input::Prompt)]
    );
    assert_eq!(
        asks(&perform(new_task(), Action::AttachBrowse)),
        [Effect::BrowseFiles(Input::NewTask)]
    );
    assert_eq!(
        asks(&perform(editing_issue(Some("a")), Action::AttachBrowse)),
        [Effect::BrowseFiles(Input::IssueEdit)]
    );
}

#[test]
fn files_chosen_for_the_prompt_are_attached_as_files_dropped_are() {
    let run = choose(
        prompt(),
        Input::Prompt,
        vec![chosen("/shot.png", 10), chosen("/plan.md", 10)],
    );
    assert_eq!(
        asks(&run),
        [
            Effect::KeepImageFiles(vec!["/shot.png".into()]),
            Effect::PromptAttach {
                tab: Some(session_tab("a")),
                paths: vec!["/plan.md".into()],
            },
        ]
    );
}

#[test]
fn files_chosen_for_a_form_keep_its_images_and_attach_the_rest_by_path() {
    let run = choose(
        new_task(),
        Input::NewTask,
        vec![chosen("/shot.png", 10), chosen("/plan.md", 10)],
    );
    assert_eq!(
        asks(&run),
        [Effect::KeepAttachmentFiles {
            into: Input::NewTask,
            paths: vec!["/shot.png".into()],
        }]
    );
    assert_eq!(attached(&run), [PathBuf::from("/plan.md")]);
}

#[test]
fn a_file_chosen_for_a_work_machine_on_this_computer_is_attached_by_its_path() {
    let run = choose(
        prompt(),
        Input::Prompt,
        vec![chosen("/plan.md", u64::from(MAX_KEPT_FILE_BYTES) + 1)],
    );
    assert_eq!(
        asks(&run),
        [Effect::PromptAttach {
            tab: Some(session_tab("a")),
            paths: vec!["/plan.md".into()],
        }]
    );
}

#[test]
fn a_file_chosen_for_another_work_machine_is_uploaded_and_an_image_too() {
    let run = choose(
        on_work_machine(prompt(), KEEP_FILE),
        Input::Prompt,
        vec![chosen("/plan.md", 10), chosen("/shot.png", 10)],
    );
    assert_eq!(
        asks(&run),
        [Effect::UploadFiles {
            into: Input::Prompt,
            paths: vec!["/plan.md".into(), "/shot.png".into()],
        }]
    );
    let run = choose(
        on_work_machine(new_task(), KEEP_FILE),
        Input::NewTask,
        vec![chosen("/plan.md", 10)],
    );
    assert_eq!(
        asks(&run),
        [Effect::UploadFiles {
            into: Input::NewTask,
            paths: vec!["/plan.md".into()],
        }]
    );
    assert_eq!(attached(&run), Vec::<PathBuf>::new());
}

#[test]
fn a_file_over_the_limit_is_refused_and_the_others_chosen_still_go() {
    let limit = u64::from(MAX_KEPT_FILE_BYTES);
    let run = choose(
        on_work_machine(prompt(), KEEP_FILE),
        Input::Prompt,
        vec![
            chosen("/big.zip", limit + 1),
            chosen("/edge.bin", limit),
            chosen("/big.png", limit + 1),
        ],
    );
    assert_eq!(
        asks(&run),
        [
            Effect::UploadFiles {
                into: Input::Prompt,
                paths: vec!["/edge.bin".into()],
            },
            Effect::Notice("big.zip is larger than 750 KiB and was not attached".into()),
            Effect::Notice("big.png is larger than 750 KiB and was not attached".into()),
        ]
    );
}

#[test]
fn a_work_machine_before_the_version_that_keeps_files_gets_images_only() {
    let older = tsumugi_protocol::Version(KEEP_FILE.0 - 1);
    let run = choose(
        on_work_machine(prompt(), older),
        Input::Prompt,
        vec![chosen("/plan.md", 10), chosen("/shot.png", 10)],
    );
    assert_eq!(
        asks(&run),
        [
            Effect::UploadFiles {
                into: Input::Prompt,
                paths: vec!["/shot.png".into()],
            },
            Effect::Notice("Update the work machine to attach files".into()),
        ]
    );
}

#[test]
fn the_environment_of_a_form_decides_where_its_files_go() {
    // The prompt's window is on this computer; the form's work machine is not.
    let remote = tsumugi_model::EnvironmentId::new("remote");
    let run = Scenario::new()
        .with_state({
            let remote = remote.clone();
            move |state| {
                state.overlays.new_task = Some(NewTask {
                    environment: remote,
                    project: "p1".into(),
                    start: true,
                    attached: Vec::new(),
                })
            }
        })
        .send(Msg::EnvironmentOpened {
            environment: remote.clone(),
            name: "remote".into(),
        })
        .send(Msg::OnWorkMachine(remote));
    let run = choose(run, Input::NewTask, vec![chosen("/plan.md", 10)]);
    // Its host has said nothing yet, so it is taken for one too old.
    assert_eq!(
        asks(&run),
        [Effect::Notice(
            "Update the work machine to attach files".into()
        )]
    );
}

#[test]
fn nothing_chosen_attaches_nothing() {
    assert_eq!(asks(&choose(prompt(), Input::Prompt, Vec::new())), []);
    assert_eq!(asks(&choose(new_task(), Input::NewTask, Vec::new())), []);
}

#[test]
fn issue_references_separate_words_but_follow_opening_quotes() {
    assert_eq!(issue_text(Some('字'), "#12"), " #12 ");
    assert_eq!(issue_text(Some('「'), "#12"), "#12 ");
    assert_eq!(issue_text(Some(' '), "#13"), "#13 ");
    assert_eq!(issue_text(None, "Old title"), "Old title ");
}

#[test]
fn issue_picker_prefers_the_form_project_and_searches_all_states() {
    use tsumugi_model::{LocalIssue, LocalIssueState};
    let issue = |number: u64| LocalIssue {
        number,
        project: Some(if number == 12 { "p1" } else { "other" }.into()),
        title: format!("Fix {number}"),
        hidden: number == 14,
        state: if number == 15 {
            LocalIssueState::Done
        } else {
            LocalIssueState::Open
        },
        ..crate::testing::open_issue(&number.to_string(), "/elsewhere")
    };
    let issues = (12..=15).map(issue).collect::<Vec<_>>();
    let numbers = |q| {
        matching_issues(&issues, Some("p1"), None, q)
            .iter()
            .map(|i| i.number)
            .collect::<Vec<_>>()
    };
    assert_eq!(numbers(""), [12, 13]);
    assert_eq!(numbers("#14"), [14]);
    assert_eq!(numbers("15"), [15]);
    assert_eq!(numbers("fIX"), [12, 13, 15, 14]);

    let run = perform(
        new_task()
            .event(tsumugi_protocol::testing::snapshot().with(|w| w.tree.local_issues = issues)),
        Action::AttachIssue,
    );
    let Some(crate::picker::Picking::Go(p)) = &run.state().picker.open else {
        panic!()
    };
    assert_eq!(
        p.purpose,
        crate::picker::Purpose::AttachIssue(Input::NewTask)
    );
    assert!(matches!(asks(&run.send(Msg::PickerChoose(0))).as_slice(),
        [Effect::InsertIssue(Input::NewTask, word)] if word == "#12"));
}
