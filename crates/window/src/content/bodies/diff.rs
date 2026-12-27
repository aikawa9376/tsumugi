//! Repository reviews use the same host reads as the details panel.

use crate::bridge::AppCtx;
use crate::components::InlineField;
use crate::details::changes::DiffRows;
use crate::review::{GuideRows, Lines, ResumePanel, ReviewRows, Shared, guide_group};
use crate::shell::overlays::menu_opener;
use dioxus::prelude::*;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use tsumugi_core::content::{Area, Opening, Tab, WindowId};
use tsumugi_core::diff_view::{
    self, Choice, DiffMode, GuideHeading, GuideLayout, GuideOffer, Pictures, hunk_from, hunk_starts,
};
use tsumugi_core::msg::Msg;
use tsumugi_core::overlay::context_menu::Target;
use tsumugi_core::review_resume;
use tsumugi_core::viewers::{Diff, FileKind, ViewerAction, is_text};
use tsumugi_model::{
    EnvironmentId,
    repository::{Change, DiffLine, Listing, Rev, Spot},
    review::GuideDraft,
};

type ListingResult = Result<Listing, String>;
type Listings = HashMap<Spot, Shared<ListingResult>>;

fn snapshot(
    previous: Option<&Shared<ListingResult>>,
    current: Option<&ListingResult>,
) -> Option<Shared<ListingResult>> {
    let current = current?;
    match previous {
        Some(old) if &**old == current => Some(old.clone()),
        _ => Some(Shared::new(current.clone())),
    }
}

/// `lines`, a stream, with each file of `unfolded` whose whole diff has been
/// read put in place of its hunks.
fn spliced(
    listings: &Listings,
    rev: &Rev,
    files: &[Change],
    unfolded: &[String],
    lines: Vec<DiffLine>,
) -> Vec<DiffLine> {
    let mut lines = lines;
    for path in unfolded {
        let Some(change) = files.iter().find(|f| &f.path == path) else {
            continue;
        };
        let Some(Ok(Listing::Diff(whole))) = listings
            .get(&Spot::Whole(rev.clone(), change.clone()))
            .map(std::ops::Deref::deref)
        else {
            continue;
        };
        let heading = |l: &DiffLine| l.kind == tsumugi_model::repository::DiffKind::File;
        let Some(start) = lines.iter().position(|l| heading(l) && &l.text == path) else {
            continue;
        };
        let end = lines[start + 1..]
            .iter()
            .position(heading)
            .map_or(lines.len(), |k| start + 1 + k);
        lines.splice(start..end, whole.iter().cloned());
    }
    lines
}

fn use_lines(source: Option<Shared<ListingResult>>) -> Option<Lines> {
    use_memo(use_reactive((&source,), |(source,)| {
        match source.as_deref() {
            Some(Ok(Listing::Diff(lines))) => Some(Shared::new(lines.clone())),
            _ => None,
        }
    }))()
}

fn use_stream(
    source: Option<Shared<ListingResult>>,
    guided: bool,
    digest: impl Fn(&[DiffLine]) -> String + 'static,
) -> (Lines, Option<String>) {
    let lines = use_lines(source);
    let stamp = use_memo(use_reactive((&lines, &guided), move |(lines, guided)| {
        lines.filter(|_| guided).map(|lines| digest(&lines))
    }));
    let empty = use_hook(Lines::default);
    (lines.unwrap_or(empty), stamp())
}

fn use_file_digests(lines: &Lines) -> Shared<HashMap<String, String>> {
    use_memo(use_reactive((lines,), |(lines,)| {
        Shared::new(diff_view::file_digests(&lines))
    }))()
}

#[derive(Clone, PartialEq)]
struct Layout {
    lines: Lines,
    sections: Vec<GuideHeading>,
    indices: Shared<Vec<usize>>,
}

fn use_layout(
    full: &Lines,
    draft: &Option<GuideDraft>,
    seen: &BTreeSet<String>,
    rev: &Rev,
    toggled: Signal<HashSet<(Rev, usize)>>,
) -> Option<Layout> {
    use_memo(use_reactive(
        (full, draft, seen, rev),
        move |(full, draft, seen, rev)| {
            let draft = draft?;
            let toggled = toggled.read();
            let layout = GuideLayout::new(&full, &draft, &seen, |id| {
                toggled.contains(&(rev.clone(), id))
            });
            Some(Layout {
                lines: Shared::new(layout.lines),
                sections: layout.sections,
                indices: Shared::new(layout.indices),
            })
        },
    ))()
}

#[component]
fn StructuralRows(lines: Lines) -> Element {
    rsx! { DiffRows { lines: lines.to_vec() } }
}

/// Whether a diff of the file is drawn as two pictures rather than lines.
fn is_picture(change: &Change) -> bool {
    FileKind::of(&change.path) == FileKind::Image && !is_text(&change.path)
}

#[component]
pub(crate) fn DiffWindow(
    window: WindowId,
    environment: EnvironmentId,
    worktree: PathBuf,
    spot: Spot,
    commands: ReadSignal<Option<(WindowId, crate::viewers::Command)>>,
) -> Element {
    let app = use_context::<AppCtx>();
    let id = format!("diff-{window}");
    let command = use_memo(move || commands().filter(|(w, _)| *w == window).map(|(_, c)| c));
    let rev = match &spot {
        Spot::Files(rev)
        | Spot::Diff(rev, _)
        | Spot::Lines(rev, _)
        | Spot::Stream(rev)
        | Spot::Whole(rev, _) => rev.clone(),
        Spot::Log | Spot::Branch => Rev::WorkingCopy,
    };
    // The file the tab was opened on, which the stream is brought to.
    let opened = match &spot {
        Spot::Diff(_, change) | Spot::Lines(_, change) => Some(change.path.clone()),
        _ => None,
    };
    let view = app.content.read().diff_views.of(&environment, &worktree);
    let guided = view.mode == DiffMode::Guide;
    let unfolded = app
        .content
        .read()
        .diff_views
        .unfolded(&environment, &worktree);
    let use_structural = view.uses_structural();
    let structural_spot = match (&spot, use_structural) {
        (Spot::Diff(rev, change) | Spot::Lines(rev, change), true) => {
            Some(Spot::Diff(rev.clone(), change.clone()))
        }
        _ => None,
    };
    let previous = use_hook(|| Rc::new(std::cell::RefCell::new(Listings::new())));
    let selected = use_memo(use_reactive(
        (&environment, &worktree, &rev, &structural_spot, &unfolded),
        move |(environment, worktree, rev, structural_spot, unfolded)| {
            let readings = app.readings.read();
            let work = readings.get(&environment);
            let listing = |spot: &Spot| work?.repository(&worktree, spot).map(|r| &r.listing);
            let files = Spot::Files(rev.clone());
            let mut spots = vec![Spot::Stream(rev.clone()), files.clone()];
            spots.extend(structural_spot);
            if let Some(Ok(Listing::Files(changes))) = listing(&files) {
                for path in unfolded {
                    if let Some(change) = changes.iter().find(|c| c.path == path) {
                        spots.push(Spot::Whole(rev.clone(), change.clone()));
                    }
                }
            }
            let mut previous = previous.borrow_mut();
            let mut selected = Listings::new();
            for spot in spots {
                if let Some(value) = snapshot(previous.get(&spot), listing(&spot)) {
                    selected.insert(spot, value);
                }
            }
            previous.clone_from(&selected);
            let merge_base = match listing(&Spot::Branch) {
                Some(Ok(Listing::Branch(b))) => b.comparison.merge_base.clone(),
                _ => None,
            };
            (selected, merge_base)
        },
    ));
    let (listings, merge_base) = selected();
    let files = match listings
        .get(&Spot::Files(rev.clone()))
        .map(std::ops::Deref::deref)
    {
        Some(Ok(Listing::Files(files))) => files.clone(),
        _ => Vec::new(),
    };
    let structural = use_lines(
        structural_spot
            .as_ref()
            .and_then(|spot| listings.get(spot))
            .cloned(),
    );
    let stream = listings.get(&Spot::Stream(rev.clone()));
    let (full, stamp) = use_stream(stream.cloned(), guided, tsumugi_model::review::digest);
    let stream = stream.map(std::ops::Deref::deref);
    // Guide ordinals refer to the original stream, but viewed marks include unfolded files.
    let marks_full = use_memo(use_reactive(
        (&full, &listings, &rev, &unfolded),
        move |(full, listings, rev, unfolded)| {
            let Some(Ok(Listing::Files(files))) = listings
                .get(&Spot::Files(rev.clone()))
                .map(std::ops::Deref::deref)
            else {
                return full;
            };
            if unfolded.is_empty() {
                return full;
            }
            Shared::new(spliced(&listings, &rev, files, &unfolded, full.to_vec()))
        },
    ))();
    use_effect(use_reactive(
        (&environment, &worktree, &rev, &guided, &stamp),
        move |(environment, worktree, rev, _, _)| {
            app.dispatch(Msg::ReadReviewGuide {
                environment,
                worktree,
                rev,
            });
        },
    ));
    let guide_view = if guided {
        app.ai
            .read()
            .review_guide_view(&environment, &worktree, &rev)
            .cloned()
    } else {
        None
    };
    let loading = guide_view.as_ref().is_none_or(|g| g.loading);
    let guide_view = guide_view.unwrap_or_default();
    let generating = guide_view.generating;
    let guide_error = guide_view.error;
    let guide = guide_view.guide;
    // The files marked viewed, as the work host keeps them.
    let mut marks = use_signal(Vec::<tsumugi_model::review::Viewed>::new);
    use_effect(use_reactive(
        (&environment, &worktree),
        move |(environment, worktree)| {
            spawn(async move {
                let ask = tsumugi_protocol::Ask::Viewed { worktree };
                if let tsumugi_protocol::Answer::Viewed { marks: kept } =
                    app.ask_in(&environment, ask).await
                {
                    marks.set(kept);
                }
            });
        },
    ));
    let digests = use_file_digests(&marks_full);
    let seen = use_memo(use_reactive((&digests, &rev), move |(digests, rev)| {
        diff_view::viewed(&digests, &rev, &marks.read())
    }))();
    let toggled = use_signal(HashSet::<(Rev, usize)>::new);
    let mut guide_jump = use_signal(|| None::<usize>);
    let mut guide_jump_path = use_signal(|| None::<String>);
    let guide_active = use_signal(|| None::<usize>);
    // The guide as the review resumes in it; its sections are what a position
    // names.
    let draft = guide.as_ref().map(|g| g.guide.draft.clone());
    let resume_view = if guided {
        app.resume
            .read()
            .of(&environment, &worktree, &rev)
            .cloned()
            .filter(|view| !view.is_blank())
    } else {
        None
    };
    let layout = use_layout(&full, &draft, &seen, &rev, toggled);
    let fold_section = {
        let rev = rev.clone();
        move |id| {
            let section = (rev.clone(), id);
            let mut toggled = toggled;
            let mut toggled = toggled.write();
            if !toggled.remove(&section) {
                toggled.insert(section);
            }
        }
    };
    // The user's own navigation is the one thing that moves the position.
    let open_section = {
        let fold_section = fold_section.clone();
        let (environment, worktree, rev, draft) = (
            environment.clone(),
            worktree.clone(),
            rev.clone(),
            draft.clone(),
        );
        move |(id, folded)| {
            if folded {
                fold_section(id);
            }
            guide_jump.set(Some(id));
            if let Some(position) = draft
                .as_ref()
                .and_then(|draft| review_resume::section_position(draft, id))
            {
                app.dispatch(Msg::MoveReviewPosition {
                    environment: environment.clone(),
                    worktree: worktree.clone(),
                    rev: rev.clone(),
                    position,
                });
            }
        }
    };
    // Where the user chose to continue: the section, unfolded, and the file.
    let folded: Vec<bool> = layout
        .as_ref()
        .map(|l| l.sections.iter().map(|s| s.folded).collect())
        .unwrap_or_default();
    let jump = resume_view.as_ref().and_then(|v| v.jump().cloned());
    use_effect(use_reactive((&jump, &folded), {
        let (environment, worktree, rev) = (environment.clone(), worktree.clone(), rev.clone());
        let fold_section = fold_section.clone();
        move |(jump, folded)| {
            let Some(position) = jump else { return };
            // Wait for the guide laid out.
            if folded.is_empty() {
                return;
            }
            let id = position.section as usize;
            if folded.get(id).copied().unwrap_or(false) {
                fold_section(id);
            }
            guide_jump_path.set(position.path.clone());
            guide_jump.set(Some(id));
            app.dispatch(Msg::ReviewJumped {
                environment: environment.clone(),
                worktree: worktree.clone(),
                rev: rev.clone(),
            });
        }
    }));
    // A file named by what is to be reviewed again is brought to in the guide,
    // and the position moved to it where the guide has it.
    let go_to_file = {
        let (environment, worktree, rev, draft) = (
            environment.clone(),
            worktree.clone(),
            rev.clone(),
            draft.clone(),
        );
        let fold_section = fold_section.clone();
        let folded = folded.clone();
        move |path: String| {
            let position = draft
                .as_ref()
                .and_then(|draft| review_resume::path_position(draft, &path));
            match position {
                Some(position) => app.dispatch(Msg::GoToReview {
                    environment: environment.clone(),
                    worktree: worktree.clone(),
                    rev: rev.clone(),
                    position,
                }),
                // The guide leaves it out: it is read in the section of what
                // the guide does not name, which has no position.
                None => {
                    let id = draft.as_ref().map_or(0, |d| d.sections.len());
                    if folded.get(id).copied().unwrap_or(false) {
                        fold_section(id);
                    }
                    guide_jump_path.set(Some(path));
                    guide_jump.set(Some(id));
                }
            }
        }
    };
    let toggle_section = use_callback(move |id| {
        fold_section(id);
        guide_jump.set(Some(id));
    });
    let generate = {
        let (environment, worktree, rev) = (environment.clone(), worktree.clone(), rev.clone());
        move |()| {
            app.dispatch(Msg::GenerateReviewGuide {
                environment: environment.clone(),
                worktree: worktree.clone(),
                rev: rev.clone(),
            })
        }
    };
    let displayed = use_memo(use_reactive(
        (&marks_full, &seen, &guided),
        |(lines, seen, guided)| {
            if guided || seen.is_empty() {
                lines
            } else {
                Shared::new(diff_view::fold_viewed(&lines, &seen))
            }
        },
    ))();
    let mark_viewed = {
        let (environment, worktree, rev, seen) = (
            environment.clone(),
            worktree.clone(),
            rev.clone(),
            seen.clone(),
        );
        move |path: String| {
            let Some(digest) = digests.get(&path) else {
                return;
            };
            let mark = tsumugi_model::review::Viewed {
                rev: rev.clone(),
                path: path.clone(),
                digest: digest.clone(),
            };
            let ask = tsumugi_protocol::Ask::MarkViewed {
                worktree: worktree.clone(),
                mark,
                viewed: !seen.contains(&path),
            };
            let environment = environment.clone();
            spawn(async move {
                if let tsumugi_protocol::Answer::Viewed { marks: kept } =
                    app.ask_in(&environment, ask).await
                {
                    marks.set(kept);
                }
            });
        }
    };
    let mut choices = diff_view::changes(merge_base.as_deref());
    if !choices.contains(&rev) {
        choices.push(rev.clone());
    }
    let mut comparing = use_signal(|| None::<String>);
    let mut width = use_signal(|| 0.0_f64);
    let mut notice = use_signal(|| None::<String>);
    // The file the cursor is in, which the list marks.
    let current = use_signal(|| opened.clone());
    // The file last opened from the list, and how many times one was, so
    // opening the same file again brings the stream back to it.
    let mut jump = use_signal(|| (None::<String>, 0_u64));
    let next = {
        let at = choices.iter().position(|c| *c == rev).unwrap_or(0);
        let to = choices[(at + 1) % choices.len()].clone();
        let here = current.peek().clone();
        let file = files.iter().find(|f| Some(&f.path) == here.as_ref());
        (to != rev).then(|| match file {
            Some(file) => Spot::Lines(to, file.clone()),
            None => Spot::Files(to),
        })
    };
    // Switching to another change keeps the file in sight where the other
    // change has it too.
    let switch = {
        let (environment, worktree, files) = (environment.clone(), worktree.clone(), files.clone());
        move |to: Rev| {
            let here = current.peek().clone();
            let file = files.iter().find(|f| Some(&f.path) == here.as_ref());
            let spot = match file {
                Some(file) => Spot::Lines(to, file.clone()),
                None => Spot::Files(to),
            };
            app.dispatch(Msg::Show {
                thing: Tab::Diff {
                    environment: environment.clone(),
                    worktree: worktree.clone(),
                    spot: Box::new(spot),
                },
                place: None,
                how: Some(Opening::InWindow(window)),
            })
        }
    };
    let compare = {
        let (environment, worktree, switch) =
            (environment.clone(), worktree.clone(), switch.clone());
        move |text: String| {
            let Some((from, to)) = diff_view::compared(&text) else {
                notice.set(Some("Write two revisions, as main..HEAD".into()));
                return;
            };
            let (environment, worktree, switch) =
                (environment.clone(), worktree.clone(), switch.clone());
            spawn(async move {
                let ask = tsumugi_protocol::Ask::Compare { worktree, from, to };
                match app.ask_in(&environment, ask).await {
                    tsumugi_protocol::Answer::Compared { from, to } => {
                        comparing.set(None);
                        notice.set(None);
                        switch(Rev::Range(from, to));
                    }
                    tsumugi_protocol::Answer::Failed { text } => notice.set(Some(text)),
                    _ => notice.set(Some("The work host did not answer".into())),
                }
            });
        }
    };
    let choose = {
        let (environment, worktree) = (environment.clone(), worktree.clone());
        move |choice| {
            app.dispatch(Msg::DiffView {
                environment: environment.clone(),
                worktree: worktree.clone(),
                choice,
            })
        }
    };
    // Opens in the user's Neovim the file at the path given, on the line
    // given, or the whole change where no file of it is.
    let neovim = {
        let (environment, worktree, rev, files) = (
            environment.clone(),
            worktree.clone(),
            rev.clone(),
            files.clone(),
        );
        move |(path, line): (Option<String>, Option<u32>)| {
            let file = files.iter().find(|f| Some(&f.path) == path.as_ref());
            app.dispatch(Msg::OpenDiff {
                environment: environment.clone(),
                worktree: worktree.clone(),
                spot: match file {
                    Some(file) => Spot::Diff(rev.clone(), file.clone()),
                    None => Spot::Files(rev.clone()),
                },
                neovim: true,
                line: file.and(line),
            })
        }
    };
    // Where the stream draws no cursor, the file in sight is opened.
    let cursorless = if guided {
        layout.is_none()
    } else {
        structural.is_some() || displayed.is_empty()
    };
    let tab = Tab::Diff {
        environment: environment.clone(),
        worktree: worktree.clone(),
        spot: Box::new(spot.clone()),
    };
    let class = if view.wrap {
        "diff-review wrap"
    } else {
        "diff-review"
    };
    let picture = files
        .iter()
        .any(|f| current.read().as_deref() == Some(f.path.as_str()) && is_picture(f));
    let pictures = files
        .iter()
        .filter(|f| is_picture(f))
        .cloned()
        .collect::<Vec<_>>();
    let guide_offer = GuideOffer::for_guide(guide.as_deref());
    rsx! {
        div { class,
            onmousedown: move |_| app.dispatch(Msg::Focus(Area::Console)),
            DiffKeys {
                window,
                environment: environment.clone(),
                worktree: worktree.clone(),
                command: ReadSignal::from(command),
                next,
                comparing,
                cursorless,
                current,
                onneovim: neovim.clone(),
            }
            div { class: "diff-review-toolbar",
                div { class: "diff-changes",
                    for choice in choices {
                        button { key: "{diff_view::called(&choice)}",
                            class: if choice == rev { "on" } else { "" },
                            title: match &choice {
                                Rev::Base(_) => "The worktree against the branch's base, committed or not",
                                Rev::WorkingCopy => "What is not committed",
                                Rev::Branch(_) => "What the branch committed",
                                _ => "",
                            },
                            onclick: { let (switch, choice) = (switch.clone(), choice.clone()); move |_| switch(choice.clone()) },
                            "{diff_view::called(&choice)}"
                        }
                    }
                    if let Some(text) = comparing() {
                        InlineField {
                            class: "diff-compare",
                            value: text,
                            placeholder: "main..HEAD — Enter compares, Escape gives up".to_string(),
                            focus: true,
                            contained: true,
                            oninput: move |text: String| comparing.set(Some(text)),
                            onenter: { let mut compare = compare.clone(); move |()| compare(comparing.peek().clone().unwrap_or_default()) },
                            onescape: move |()| { comparing.set(None); notice.set(None); },
                        }
                    } else {
                        button { title: "Compare two revisions",
                            onclick: move |_| comparing.set(Some(String::new())), "Compare…" }
                    }
                    if let Some(text) = notice() { span { class: "git-error", "{text}" } }
                }
                div { class: "diff-modes", role: "group", aria_label: "Diff mode",
                    button { class: if !guided { "on" } else { "" }, aria_pressed: !guided,
                        title: "Read the diff in file order (g r)",
                        onclick: { let choose = choose.clone(); move |_| if guided { choose(Choice::Mode) } }, "Files" }
                    button { class: if guided { "on" } else { "" }, aria_pressed: guided,
                        title: "Read the diff in guide order (g r)",
                        onclick: { let choose = choose.clone(); move |_| if !guided { choose(Choice::Mode) } }, "Guide" }
                }
                button { class: if view.files { "on" } else { "" }, title: "Show or hide the list (f)",
                    onclick: { let choose = choose.clone(); move |_| choose(Choice::Files) }, "List" }
                button { title: "Draw the lines in two columns where there is room, in one, or in two (|)",
                    onclick: { let choose = choose.clone(); move |_| choose(Choice::Columns) },
                    match view.columns {
                        diff_view::Columns::Auto => "Columns: auto",
                        diff_view::Columns::One => "One column",
                        diff_view::Columns::Two => "Two columns",
                    }
                }
                if opened.is_some() && !guided {
                    button { class: if view.structural { "on" } else { "" }, title: "Show this file as difftastic reads it (D)",
                        onclick: { let choose = choose.clone(); move |_| choose(Choice::Structural) }, "Difftastic" }
                }
                button { class: if view.wrap { "on" } else { "" }, title: "Wrap long lines (w)",
                    onclick: { let choose = choose.clone(); move |_| choose(Choice::Wrap) }, "Wrap" }
                if picture {
                    button { title: "Compare the pictures another way (m)",
                        onclick: { let choose = choose.clone(); move |_| choose(Choice::Pictures) },
                        match view.pictures {
                            Pictures::SideBySide => "Side by side",
                            Pictures::Swipe => "Swipe",
                            Pictures::Onion => "Onion skin",
                        }
                    }
                }
            }
            if guided && guide.is_some() {
                if let GuideOffer::Regenerate(paths) = guide_offer {
                    div { class: "guide-status",
                        role: "status",
                        div {
                            strong { "Diff changed since the guide was made" }
                            ul {
                                for path in paths { li { key: "{path}", "{path}" } }
                            }
                        }
                        GuideGenerate { generating, regenerate: true, ongenerate: generate.clone() }
                    }
                } else if generating {
                    div { class: "guide-status", role: "status", "Generating guide…" }
                }
            }
            if let Some(resume_view) = resume_view {
                ResumePanel {
                    view: resume_view,
                    oncontinue: {
                        let (environment, worktree, rev) = (environment.clone(), worktree.clone(), rev.clone());
                        move |()| app.dispatch(Msg::ContinueReview {
                            environment: environment.clone(),
                            worktree: worktree.clone(),
                            rev: rev.clone(),
                        })
                    },
                    ongo: go_to_file,
                    onchanges: {
                        let (environment, worktree, rev) = (environment.clone(), worktree.clone(), rev.clone());
                        move |open| app.dispatch(Msg::ShowReviewChanges {
                            environment: environment.clone(),
                            worktree: worktree.clone(),
                            rev: rev.clone(),
                            open,
                        })
                    },
                    onconfirm: {
                        let (environment, worktree, rev) = (environment.clone(), worktree.clone(), rev.clone());
                        move |()| app.dispatch(Msg::ConfirmReviewPoint {
                            environment: environment.clone(),
                            worktree: worktree.clone(),
                            rev: rev.clone(),
                        })
                    },
                }
            }
            div { class: "diff-body",
                if view.files && guided {
                    if let Some(layout) = &layout {
                        GuideList {
                            sections: layout.sections.clone(),
                            active: *guide_active.read(),
                            onopen: open_section,
                        }
                    }
                } else if view.files {
                    FileList {
                        current: current.read().clone(),
                        files: files.clone(),
                        viewed: seen.iter().cloned().collect::<Vec<_>>(),
                        onopen: move |path: String| {
                            let times = jump.peek().1 + 1;
                            jump.set((Some(path), times));
                        },
                    }
                }
                div { id, class: "diff-review-scroll",
                    oncontextmenu: menu_opener(app, Target::Lines(tab)),
                    onresize: move |e: Event<ResizeData>| {
                        e.stop_propagation();
                        if let Ok(size) = e.data().get_content_box_size() {
                            width.set(size.width);
                        }
                    },
                    if guided {
                        if let Some(error) = guide_error { div { class: "git-error", role: "status", "{error}" } }
                        if let (Some(guide), Some(layout)) = (guide, layout) {
                            ReviewRows {
                                key: "guide-{window}",
                                window,
                                environment: environment.clone(),
                                worktree: worktree.clone(),
                                path: String::new(),
                                rev: rev.clone(),
                                lines: layout.lines,
                                guide: GuideRows {
                                    summary: guide.guide.draft.summary,
                                    sections: layout.sections,
                                    original: full,
                                    indices: layout.indices,
                                    jump: guide_jump,
                                    jump_path: guide_jump_path,
                                    active: guide_active,
                                    onfold: toggle_section,
                                },
                                command: ReadSignal::from(command),
                                current,
                                pictures,
                                how: view.pictures,
                                two: view.columns.two_at(width()),
                                viewed: seen.iter().cloned().collect::<Vec<_>>(),
                                onviewed: mark_viewed.clone(),
                                onneovim: neovim.clone(),
                            }
                            if let Some(Err(error)) = stream { div { class: "git-error", "{error}" } }
                            else if stream.is_none() { p { "Reading diff…" } }
                        } else {
                            Scrolling { window, id: id.clone(), command: ReadSignal::from(command) }
                            if let Some(Err(error)) = &stream { div { class: "git-error", "{error}" } }
                            div { class: "guide-card",
                                if loading && !generating { span { role: "status", "Reading guide…" } }
                            else { GuideGenerate { generating, regenerate: false, ongenerate: generate } }
                            }
                        }
                    } else if let Some(lines) = structural {
                        Scrolling { window, id: id.clone(), command: ReadSignal::from(command), lines: lines.clone() }
                        StructuralRows { lines }
                    } else {
                    match stream {
                        None => rsx! { p { "Reading…" } },
                        Some(Err(error)) => rsx! { Scrolling { window, id: id.clone(), command: ReadSignal::from(command) } div { class: "git-error", "{error}" } },
                        Some(Ok(Listing::Diff(_))) if displayed.is_empty() => rsx! { Scrolling { window, id: id.clone(), command: ReadSignal::from(command) } p { "No changes" } },
                        Some(Ok(Listing::Diff(_))) => rsx! {
                            ReviewRows {
                                key: "files-{window}",
                                window,
                                environment: environment.clone(),
                                worktree: worktree.clone(),
                                path: opened.clone().unwrap_or_default(),
                                rev: rev.clone(),
                                lines: displayed,
                                command: ReadSignal::from(command),
                                start: jump().0.or(opened.clone()),
                                jumps: jump().1,
                                current,
                                pictures,
                                how: view.pictures,
                                two: view.columns.two_at(width()),
                                viewed: seen.iter().cloned().collect::<Vec<_>>(),
                                onviewed: mark_viewed.clone(),
                                onneovim: neovim.clone(),
                            }
                        },
                        _ => rsx! {},
                    }
                    }
                }
            }
        }
    }
}

/// The guide's table of contents, with the same viewed marks as the files.
#[component]
fn GuideList(
    sections: Vec<GuideHeading>,
    active: Option<usize>,
    onopen: EventHandler<(usize, bool)>,
) -> Element {
    rsx! {
        nav { class: "diff-files", aria_label: "Guide sections",
            for (i, section) in sections.iter().enumerate() {
                div {
                    key: "section-{section.id}",
                    if !guide_group(section.kind).is_empty()
                        && (i == 0 || guide_group(sections[i - 1].kind) != guide_group(section.kind))
                    {
                        div { class: "guide-group", "{guide_group(section.kind)}" }
                    }
                    button {
                        class: if active == Some(section.id) { "diff-file-row guide-section-row selected" } else { "diff-file-row guide-section-row" },
                        aria_current: if active == Some(section.id) { "true" } else { "false" },
                        aria_expanded: !section.folded,
                        onclick: { let section = (section.id, section.folded); move |_| onopen.call(section) },
                        span { class: "guide-section-name", "{section.title}" }
                        span { class: "guide-section-meta",
                            "Files {section.files} · Hunks {section.hunks} · {section.viewed}/{section.files} viewed"
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn GuideGenerate(generating: bool, regenerate: bool, ongenerate: EventHandler<()>) -> Element {
    rsx! {
        button {
            class: "guide-generate",
            disabled: generating,
            onclick: move |_| ongenerate.call(()),
            if generating { "Generating guide…" }
            else if regenerate { "Regenerate" }
            else { "Generate guide" }
        }
    }
}

/// The files of the change, beside the stream of them; opening one brings
/// the stream to it in the same tab rather than opening another.
#[component]
fn FileList(
    current: Option<String>,
    files: Vec<Change>,
    viewed: Vec<String>,
    onopen: EventHandler<String>,
) -> Element {
    let counted = files.iter().filter(|f| viewed.contains(&f.path)).count();
    rsx! {
        div { class: "diff-files",
            if files.is_empty() { div { class: "diff-files-empty", "No changes" } }
            else { div { class: "diff-files-count", "{counted} of {files.len()} viewed" } }
            for file in files {
                button {
                    key: "{file.path}",
                    class: if current.as_deref() == Some(file.path.as_str()) { "diff-file-row selected" } else { "diff-file-row" },
                    title: "{file.shown()}",
                    onclick: { let path = file.path.clone(); move |_| onopen.call(path.clone()) },
                    span { class: "details-file-status", "{file.status}" }
                    span { class: "diff-file-name", "{file.shown()}" }
                    if viewed.contains(&file.path) { span { class: "diff-file-viewed", title: "Viewed", "✓" } }
                }
            }
        }
    }
}

/// What the keys that choose how the diff is drawn do; the stream's own
/// keys move over it.
#[component]
fn DiffKeys(
    window: WindowId,
    environment: EnvironmentId,
    worktree: PathBuf,
    command: ReadSignal<Option<crate::viewers::Command>>,
    /// Where the key that shows the next change goes.
    next: Option<Spot>,
    comparing: Signal<Option<String>>,
    /// No cursor is drawn, so the file in sight is what opens in Neovim.
    cursorless: bool,
    current: Signal<Option<String>>,
    onneovim: EventHandler<(Option<String>, Option<u32>)>,
) -> Element {
    let app = use_context::<AppCtx>();
    let last =
        use_hook(|| std::rc::Rc::new(std::cell::Cell::new(command.peek().map_or(0, |c| c.seq))));
    use_effect(use_reactive(
        (&next, &cursorless),
        move |(next, cursorless)| {
            let Some(c) = command() else { return };
            if last.replace(c.seq) == c.seq {
                return;
            }
            match c.action {
                ViewerAction::Diff(Diff::Choose(choice)) => app.dispatch(Msg::DiffView {
                    environment: environment.clone(),
                    worktree: worktree.clone(),
                    choice,
                }),
                ViewerAction::Diff(Diff::Change) => {
                    if let Some(spot) = next {
                        app.dispatch(Msg::Show {
                            thing: Tab::Diff {
                                environment: environment.clone(),
                                worktree: worktree.clone(),
                                spot: Box::new(spot),
                            },
                            place: None,
                            how: Some(Opening::InWindow(window)),
                        });
                    }
                }
                ViewerAction::Diff(Diff::Compare) => {
                    let mut comparing = comparing;
                    comparing.set(Some(String::new()));
                }
                ViewerAction::Diff(Diff::Neovim) if cursorless => {
                    onneovim.call((current.peek().clone(), None));
                }
                _ => {}
            }
        },
    ));
    rsx! {}
}

/// What the keys scroll in a diff window that has no cursor of its own, and
/// which of its changes they move over when it shows difftastic's text.
#[component]
fn Scrolling(
    window: WindowId,
    id: String,
    command: ReadSignal<Option<crate::viewers::Command>>,
    #[props(default)] lines: Lines,
) -> Element {
    let app = use_context::<AppCtx>();
    let last =
        use_hook(|| std::rc::Rc::new(std::cell::Cell::new(command.peek().map_or(0, |c| c.seq))));
    let mut at = use_signal(|| None::<usize>);
    use_effect(use_reactive((&lines,), move |(lines,)| {
        let Some(c) = command() else { return };
        if last.replace(c.seq) == c.seq {
            return;
        }
        let motion = match c.action {
            ViewerAction::Close => {
                app.dispatch(Msg::Window(tsumugi_core::actions::Action::WindowQuit));
                return;
            }
            ViewerAction::Diff(Diff::Hunk(way)) => {
                let starts = hunk_starts(&lines);
                let Some(to) = hunk_from(&starts, at.peek().as_ref().copied(), way) else {
                    return;
                };
                at.set(Some(to));
                format!(
                    "(document.querySelectorAll('#{id} .diff > div')[{to}]||e).scrollIntoView({{block:'start'}})"
                )
            }
            ViewerAction::ScrollDown => "e.scrollBy(0,24)".into(),
            ViewerAction::ScrollUp => "e.scrollBy(0,-24)".into(),
            ViewerAction::ScrollHalfDown => "e.scrollBy(0,e.clientHeight/2)".into(),
            ViewerAction::ScrollHalfUp => "e.scrollBy(0,-e.clientHeight/2)".into(),
            ViewerAction::ScrollTop => "e.scrollTo(0,0)".into(),
            ViewerAction::ScrollBottom => "e.scrollTo(0,e.scrollHeight)".into(),
            _ => return,
        };
        document::eval(&format!(
            "{{const e=document.getElementById('{id}');if(e){{{motion}}}}}"
        ));
    }));
    rsx! {}
}

/// The two versions of a picture a change makes, compared.
#[component]
pub(crate) fn PictureDiff(
    environment: EnvironmentId,
    worktree: PathBuf,
    rev: Rev,
    change: Change,
    how: Pictures,
) -> Element {
    let app = use_context::<AppCtx>();
    let (old, new) = tsumugi_core::diff_view::versions(&rev, &change);
    let (had, has) = (old.is_some(), new.is_some());
    // None until the work host has answered; Some(None) when it has none.
    let mut shown = use_signal(|| (None::<Option<String>>, None::<Option<String>>));
    let mut at = use_signal(|| 50.0_f64);
    use_effect(use_reactive(
        (&old, &new, &worktree),
        move |(old, new, worktree)| {
            shown.set((None, None));
            for (side, source) in [(0, old), (1, new)] {
                let environment = environment.clone();
                let worktree = worktree.clone();
                spawn(async move {
                    let url = match source {
                        None => None,
                        Some(source) => match app
                            .ask_in(
                                &environment,
                                tsumugi_protocol::Ask::DiffPicture {
                                    worktree,
                                    rev: source.rev,
                                    path: source.path,
                                },
                            )
                            .await
                        {
                            tsumugi_protocol::Answer::Picture { url } => url,
                            _ => None,
                        },
                    };
                    let mut now = shown.write();
                    if side == 0 {
                        now.0 = Some(url);
                    } else {
                        now.1 = Some(url);
                    }
                });
            }
        },
    ));
    let (before, after) = shown.read().clone();
    let (Some(before), Some(after)) = (before, after) else {
        return rsx! { p { "Reading…" } };
    };
    rsx! {
        div { class: "pic-diff",
            match how {
                Pictures::SideBySide => rsx! {
                    div { class: "pic-pair",
                        figure { class: "pic-side",
                            figcaption { if had { "Before" } else { "Not there before" } }
                            if let Some(url) = &before { img { src: "{url}" } } else if had { div { class: "rv-dim", "It cannot be shown" } }
                        }
                        figure { class: "pic-side",
                            figcaption { if has { "After" } else { "Not there after" } }
                            if let Some(url) = &after { img { src: "{url}" } } else if has { div { class: "rv-dim", "It cannot be shown" } }
                        }
                    }
                },
                Pictures::Swipe => rsx! {
                    div { class: "pic-stack",
                        div { class: "pic-layers",
                            if let Some(url) = &after { img { class: "pic-new", src: "{url}" } }
                            if let Some(url) = &before {
                                img { class: "pic-old", src: "{url}", style: "clip-path: inset(0 {100.0 - at()}% 0 0)" }
                            }
                        }
                        input { r#type: "range", min: "0", max: "100", step: "1", value: "{at()}",
                            oninput: move |e| at.set(e.value().parse().unwrap_or(50.0)) }
                        div { class: "rv-dim", "Before on the left of the divider, after on the right" }
                    }
                },
                Pictures::Onion => rsx! {
                    div { class: "pic-stack",
                        div { class: "pic-layers",
                            if let Some(url) = &after { img { class: "pic-new", src: "{url}" } }
                            if let Some(url) = &before {
                                img { class: "pic-old", src: "{url}", style: "opacity: {at() / 100.0}" }
                            }
                        }
                        input { r#type: "range", min: "0", max: "100", step: "1", value: "{at()}",
                            oninput: move |e| at.set(e.value().parse().unwrap_or(50.0)) }
                        div { class: "rv-dim", "The before fades over the after" }
                    }
                },
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn moving_the_cursor_reuses_ten_thousand_lines_and_their_digests() {
        use std::cell::{Cell, RefCell};
        use tsumugi_model::repository::DiffKind;

        #[derive(Default)]
        struct Probe {
            pane: Cell<Option<Signal<tsumugi_core::review::Pane>>>,
            calls: Cell<usize>,
            digests: RefCell<Vec<Shared<HashMap<String, String>>>>,
            draws: RefCell<Vec<(usize, Lines, Lines)>>,
        }
        let probe = Rc::new(Probe::default());
        let mut dom = VirtualDom::new(|| {
            let probe = use_context::<Rc<Probe>>();
            let pane = use_signal(tsumugi_core::review::Pane::default);
            probe.pane.set(Some(pane));
            let source = use_hook(|| {
                let mut lines = vec![
                    DiffLine {
                        kind: DiffKind::Context,
                        text: "line".into()
                    };
                    10_000
                ];
                lines[0].kind = DiffKind::File;
                Shared::new(Ok(Listing::Diff(lines)))
            });
            let counter = probe.clone();
            let (full, stamp) = use_stream(Some(source), true, move |lines| {
                counter.calls.set(counter.calls.get() + 1);
                tsumugi_model::review::digest(lines)
            });
            assert!(stamp.is_some());
            let digests = use_file_digests(&full);
            assert_eq!(digests.len(), 1);
            probe.digests.borrow_mut().push(digests);
            let draft = tsumugi_model::review::GuideDraft {
                summary: String::new(),
                sections: vec![],
            };
            let toggled = use_signal(HashSet::new);
            let layout = use_layout(
                &full,
                &Some(draft),
                &Default::default(),
                &Rev::WorkingCopy,
                toggled,
            )
            .unwrap();
            let reading = tsumugi_core::review::Reading::new(&full, "", &Rev::WorkingCopy, &[]);
            let cursor = pane.read().cursor(&reading);
            probe.draws.borrow_mut().push((cursor, full, layout.lines));
            rsx! {}
        })
        .with_root_context(probe.clone());
        dom.rebuild_in_place();
        let mut pane = probe.pane.get().unwrap();
        dom.in_runtime(|| pane.write().place(42));
        dom.render_immediate(&mut dioxus::core::NoOpMutations);
        let draws = probe.draws.borrow();
        assert_eq!(draws.len(), 2);
        assert_eq!((draws[0].0, draws[1].0), (0, 42));
        assert_eq!(draws[1].1.len(), 10_000);
        assert!(draws[0].1 == draws[1].1);
        assert!(draws[0].2 == draws[1].2);
        assert_eq!(probe.calls.get(), 1);
        let digests = probe.digests.borrow();
        assert!(digests[0] == digests[1]);
    }

    #[test]
    fn unchanged_listings_share_storage_but_replacements_do_not() {
        let first = Shared::new(Ok(Listing::Diff(Vec::new())));
        let equal = (*first).clone();
        let same = snapshot(Some(&first), Some(&equal)).unwrap();
        assert!(same == first);
        let updated = Ok(Listing::Diff(vec![DiffLine {
            kind: tsumugi_model::repository::DiffKind::Context,
            text: "new".into(),
        }]));
        assert_eq!(
            snapshot(Some(&first), Some(&updated)).as_deref(),
            Some(&updated)
        );
        assert!(snapshot(Some(&first), None).is_none());
    }
}
