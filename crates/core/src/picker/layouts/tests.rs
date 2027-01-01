use super::*;
use crate::msg::Msg;
use crate::scenario::Scenario;
use crate::testing::{here, listing, session};
use tsumugi_model::{LayoutBody, TemplateNode, TemplatePane, TemplateTab, TerminalProgram};
use tsumugi_protocol::{Event, TreeChange};

fn open() -> Scenario {
    let pane = TemplatePane {
        program: TerminalProgram::Command,
        script: Some("just ci\necho done".into()),
        cwd: "app".into(),
        ..Default::default()
    };
    let layout = LayoutTemplate {
        id: "1".into(),
        label: "Check".into(),
        project: "/r".into(),
        body: LayoutBody {
            version: 1,
            tabs: vec![TemplateTab {
                title: None,
                focus: 0,
                root: TemplateNode::Pane(pane),
            }],
        },
    };
    Scenario::new()
        .event(Event::Welcome {
            version: tsumugi_protocol::LAYOUT_TEMPLATES,
        })
        .event(listing([session("a"), session("b")]))
        .tell(TreeChange::LayoutTemplates {
            templates: vec![
                layout.clone(),
                LayoutTemplate {
                    project: "/other".into(),
                    ..layout
                },
            ],
        })
        .send(Msg::ShowSession(here(), "b".into()))
        .send(Msg::LayoutsOpen)
}

fn key(name: &str) -> Msg {
    Msg::PickerKey(Key {
        ctrl: name.len() == 1,
        ..Key::new(name)
    })
}

#[test]
fn the_list_previews_the_whole_script_and_one_enter_runs_in_the_selected_worktree() {
    let run = open().send(Msg::PickerQuery("check done".into()));
    let Some(Picking::Layouts(list)) = &run.state().picker.open else {
        panic!()
    };
    let rows = rows(list, &run.state().hosts);
    assert_eq!(rows.len(), 1);
    assert!(preview(rows[0]).contains("just ci\necho done"));
    let run = run.send(key("Enter"));
    assert!(run.state().picker.open.is_none());
    assert!(run.last_effects().iter().any(
        |e| matches!(e,Effect::Layout(Do::Open(batch)) if batch.place==Place::at(&here(),"/r/b"))
    ));
}

#[test]
fn renaming_keeps_the_layout_and_delete_waits_for_confirmation() {
    let run = open()
        .send(key("e"))
        .send(Msg::LayoutName("New".into()))
        .send(key("s"));
    assert!(run.last_effects().iter().any(
        |e| matches!(e,Effect::Layout(Do::Save{layout,..}) if layout.id=="1" && layout.label=="New")
    ));
    let run = run.send(key("d"));
    assert!(
        !run.last_effects()
            .iter()
            .any(|e| matches!(e, Effect::Layout(_)))
    );
    let run = run.send(key("Enter"));
    assert!(
        run.last_effects()
            .iter()
            .any(|e| matches!(e,Effect::Layout(Do::Delete{ id,.. }) if id=="1"))
    );
}

#[test]
fn an_older_machine_gets_an_update_notice_and_no_picker() {
    let run = Scenario::new()
        .event(Event::Welcome {
            version: tsumugi_protocol::TERMINAL_FLOATING,
        })
        .event(listing([session("a")]))
        .send(Msg::LayoutsOpen);
    assert!(run.state().picker.open.is_none());
    assert!(
        run.last_effects()
            .iter()
            .any(|e| matches!(e, Effect::Notice(_)))
    );
}

#[test]
fn saving_a_tab_from_a_subdirectory_uses_its_worktree_without_starting_anything() {
    use crate::testing::{listed, shell, show_in, snapshot, worktree};
    let run = Scenario::new()
        .event(Event::Welcome {
            version: tsumugi_protocol::LAYOUT_TEMPLATES,
        })
        .event(
            snapshot().listed(
                listed()
                    .terminal(shell(7, "/r/a/src"))
                    .found("/r/a/src", Some(worktree("/r/a", "/r", "main"))),
            ),
        )
        .send(show_in(content::Tab::Terminal(here(), 7), "/r/a/src"))
        .send(Msg::LayoutsOpen)
        .send(Msg::PickerKey(Key::new("N").ctrl().shift()))
        .send(Msg::LayoutName("Tools".into()))
        .send(key("s"));
    assert!(run.last_effects().iter().any(|e|matches!(e,Effect::Layout(Do::Save{place,layout})
        if place.worktree==std::path::Path::new("/r/a") && layout.body.tabs[0].root.panes()[0].cwd==std::path::Path::new("src"))));
    assert!(
        !run.effects()
            .iter()
            .any(|e| matches!(e, Effect::Layout(Do::Open(_))))
    );
}
