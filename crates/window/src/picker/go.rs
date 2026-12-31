//! The picker that goes to a session or starts one.

use dioxus::prelude::*;
use tsumugi_core::msg::Msg;
use tsumugi_core::picker::fuzzy::Query;
use tsumugi_core::picker::{GoPicker, Mark, Mode, Narrowing, Purpose, go_lines, short, tree_rows};

use super::{PickerKeys, QueryField};
use crate::bridge::AppCtx;

use crate::components::{Dialog, FileLook, FileRow, Hue, ListRow, PlaceMark};
use crate::icons::Icon;

/// `text` with what `query` marked in it drawn as matched.
fn marked(query: &Query, text: &str) -> Element {
    rsx! {
        for (j, s) in query.highlight_path(text).into_iter().enumerate() {
            if s.matched {
                span { key: "{j}", class: "picker-match", "{s.text}" }
            } else {
                span { key: "{j}", "{s.text}" }
            }
        }
    }
}

#[component]
pub(super) fn Go(picker: GoPicker) -> Element {
    let app = use_context::<AppCtx>();
    let home = app.picker.read().home.clone();
    let hosts = app.hosts.read();
    let tree = app.tree.read();
    let work = hosts.work(&picker.environment);
    let directories_only = picker.purpose.directories_only();
    let title = match picker.purpose {
        Purpose::Go => "Search sessions, directories and more",
        Purpose::Add => "Add a directory to the tree",
        Purpose::Shell => "Open a shell in a directory",
        Purpose::Neovim => "Open Neovim in a directory",
        Purpose::Attach(_) => "Attach a file of the worktree or a resource",
        Purpose::AttachIssue(_) => "Insert an issue",
    };
    rsx! {
        Dialog { kind: "picker-dialog", onclose: move |_| app.dispatch(Msg::PickerClose), title: "{title}",
            match picker.mode {
                Mode::List => {
                    let query = Query::new(&Narrowing::new(picker.aim().query).text);
                    let rows = go_lines(&picker, &home, &hosts, &tree);
                    let aim = picker.aim();
                    rsx! {
                        div { class: "filter-field",
                            QueryField { query: picker.list.query.clone() }
                        }
                        if !directories_only && picker.scopes.len() > 1 {
                            div { class: "picker-scopes",
                                for (i, scope) in picker.scopes.iter().enumerate() {
                                    button {
                                        key: "{i}",
                                        class: if i == aim.scope { "picker-scope selected" } else { "picker-scope" },
                                        title: "{scope.prefix}",
                                        onmousedown: move |e| e.prevent_default(),
                                        onclick: move |_| app.dispatch(Msg::PickerScope(i)),
                                        "{scope.name}"
                                    }
                                }
                            }
                        }
                        if aim.sources.contains(&tsumugi_core::settings::PickerSource::Branches) {
                            div { class: "picker-hint", "Enter goes to the branch's worktree, made where it has none · Ctrl+o switches this worktree to it" }
                        }
                        if aim.sources.contains(&tsumugi_core::settings::PickerSource::Conversations) {
                            div { class: "picker-hint", "Searches what was said in every conversation the agents kept · Enter resumes it, or shows the session that holds it" }
                        }
                        div { class: "list-rows",
                            if rows.is_empty() {
                                ListRow { kind: "dim", "Nothing matches" }
                            }
                            for (i, line) in rows.iter().enumerate() {
                                Fragment { key: "{i}:{line.name}",
                                    if let Some(heading) = line.heading {
                                        div { class: "picker-heading", "{heading}" }
                                    }
                                    ListRow {
                                        kind: if matches!(line.mark, Mark::Directory | Mark::Clone | Mark::File) { "mono" } else { "" },
                                        selected: i == picker.list.cursor,
                                        onclick: move |_| app.dispatch(Msg::PickerChoose(i)),
                                        if let Some(offer) = &line.bot {
                                            {crate::bot_picture::picture(&offer.environment, &offer.bot, crate::bot_picture::ROW)}
                                        } else {
                                            PlaceMark { icon: match line.mark { Mark::Scratch => Icon::Notes, Mark::Session => Icon::Message, Mark::Directory => Icon::Folder, Mark::Clone => Icon::FolderDown, Mark::Owner => Icon::BrandGithub, Mark::Help => Icon::InfoCircle, Mark::Worktree => Icon::GitBranch, Mark::NewWorktree => Icon::FolderPlus, Mark::Issue(_) => Icon::FileText, Mark::Resource => Icon::Link, Mark::File => Icon::File, Mark::Action => Icon::Keyboard, Mark::Branch => Icon::GitBranch, Mark::Conversation => Icon::Search, Mark::Project => Icon::LayoutDashboard, Mark::Bot => Icon::Message, Mark::BotFile => Icon::FileText, Mark::Pair => Icon::Server }, hue: mark_hue(line.mark) }
                                        }
                                        span { class: "list-row-name",
                                            {marked(&query, &line.name)}
                                            if let Some(place) = &line.place {
                                                span { class: "picker-place", {marked(&query, place)} }
                                            }
                                        }
                                        span { class: "list-row-meta", "{line.badge}" }
                                    }
                                }
                            }
                        }
                    }
                }
                Mode::Tree => rsx! {
                    div { class: "list-rows",
                        for r in tree_rows(&picker, work) {
                            FileRow {
                                key: "{r.root.display()}:{r.path.display()}",
                                path: r.path.clone(),
                                depth: r.depth,
                                look: FileLook {
                                    dir: true,
                                    back: tsumugi_model::files::is_hidden(&r.path),
                                    ..FileLook::default()
                                },
                                open: picker.filer.is_expanded(&r),
                                label: (r.depth == 0).then(|| short(&r.path, &picker.home)),
                                selected: picker.filer.cursor() == Some(&r),
                                onclick: {
                                    let path = r.path.clone();
                                    move |_| app.dispatch(Msg::PickerDir(path.clone()))
                                },
                            }
                        }
                    }
                },
            }
            PickerKeys {}
        }
    }
}

/// The kind whose colour a row's mark is drawn in, as the tree draws the
/// same things; an action, a file and what is looked up on GitHub stay grey.
fn mark_hue(mark: Mark) -> Option<Hue> {
    match mark {
        Mark::Session => Some(Hue::Session),
        Mark::Directory | Mark::Clone | Mark::Worktree | Mark::NewWorktree | Mark::Branch => {
            Some(Hue::Repo)
        }
        Mark::Project => Some(Hue::Project),
        Mark::Bot => Some(Hue::Bot),
        Mark::Issue(_) | Mark::Resource => Some(Hue::Port),
        Mark::Scratch
        | Mark::Owner
        | Mark::Help
        | Mark::File
        | Mark::Action
        | Mark::Conversation
        | Mark::BotFile
        | Mark::Pair => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picked_row_s_mark_takes_the_colour_the_tree_gives_its_kind() {
        for (mark, hue) in [
            (Mark::Session, Some(Hue::Session)),
            (Mark::Directory, Some(Hue::Repo)),
            (Mark::Worktree, Some(Hue::Repo)),
            (Mark::Branch, Some(Hue::Repo)),
            (Mark::Project, Some(Hue::Project)),
            (Mark::Bot, Some(Hue::Bot)),
            (Mark::Resource, Some(Hue::Port)),
            (Mark::Action, None),
            (Mark::File, None),
        ] {
            assert_eq!(mark_hue(mark), hue, "{mark:?}");
        }
    }
}
