//! The entries as the panel draws them: grouped under their
//! headings, each with its icon, label and tag.

use std::path::Path;
use std::sync::Arc;

use tsumugi_model::links::{Kind as LinkKind, Touch};
use tsumugi_model::subagents::Standing;

use super::{Entry, Group, Source, Tie, shown_agent, shown_link, shown_shot};
use crate::icons::Icon;

/// How a subagent is marked, by how it stands: the class that colours its
/// icon as a session's in the same standing is, and the icon.
pub fn agent_glyph(standing: Standing) -> (&'static str, Icon) {
    match standing {
        Standing::Running => ("state-glyph run", Icon::Loader),
        Standing::Done => ("state-glyph done", Icon::Check),
        Standing::Failed => ("state-glyph fail", Icon::AlertTriangle),
        Standing::Stopped => ("state-glyph idle", Icon::PlayerStop),
    }
}

/// An entry as the panel draws it.
#[derive(Debug, Clone, PartialEq)]
pub struct LinkRow {
    /// Its place among the entries.
    pub at: usize,
    pub icon: Icon,
    /// The class that colours its icon; empty for the panel's own colour.
    pub tone: &'static str,
    pub label: String,
    /// A chip after its label, as a subagent's kind.
    pub badge: Option<String>,
    pub tag: String,
    pub target: String,
    pub file: bool,
    /// Whether it is a resource the project keeps.
    pub pinned: bool,
    /// A small copy of an image, drawn in place of the icon.
    pub thumb: Option<Arc<str>>,
    /// The conversation a row of History is, whose ending the panel reads
    /// and draws beneath it.
    pub past: Option<tsumugi_model::Past>,
}

impl LinkRow {
    /// A row in the panel's own colour, with no badge, file or small copy.
    fn plain(at: usize, icon: Icon, label: String, tag: String, target: String) -> LinkRow {
        LinkRow {
            at,
            icon,
            tone: "",
            label,
            badge: None,
            tag,
            target,
            file: false,
            pinned: false,
            thumb: None,
            past: None,
        }
    }
}

/// What a conversation of History says beside its title: whether a session
/// holds it, its agent and when it was last talked in.
fn past_tag(row: &super::PastRow, now_ms: u64) -> String {
    let when = tsumugi_model::time::ago(now_ms.saturating_sub(row.past.at_ms));
    let open = if row.session.is_some() {
        "open · "
    } else {
        ""
    };
    format!("{open}{} · {when}", row.past.agent.label())
}

/// A group of entries as drawn: its heading, at its place among the
/// entries, and the rows shown under it.
#[derive(Debug, Clone, PartialEq)]
pub struct LinkSection {
    pub group: Group,
    pub at: usize,
    pub count: usize,
    pub folded: bool,
    pub rows: Vec<LinkRow>,
    /// The row for the links not shown: its place and how many they are.
    pub more: Option<(usize, usize)>,
}

/// The `entries` as groups under their headings, or as one group without a
/// heading where a tab lists nothing else, paths shown from `worktree` or
/// `home`, times told at `now_ms`.
pub fn link_sections(
    entries: &[Entry],
    worktree: &Path,
    home: &Path,
    now_ms: u64,
) -> Vec<LinkSection> {
    let mut out: Vec<LinkSection> = Vec::new();
    for (at, entry) in entries.iter().enumerate() {
        let row = match entry {
            // The timeline's rows are drawn as cards and bars, and the
            // repository's as its files and its graph, not as links.
            Entry::Completed { .. }
            | Entry::Tree(_)
            | Entry::Task(_)
            | Entry::Below(_)
            | Entry::Changed(_)
            | Entry::Compared(_)
            | Entry::Branch(_)
            | Entry::Operation(_)
            | Entry::Commit(_)
            | Entry::TurnSnapshots => None,
            Entry::More { hidden, .. } => {
                if let Some(section) = out.last_mut() {
                    section.more = Some((at, *hidden));
                }
                None
            }
            Entry::Heading {
                group,
                count,
                folded,
            } => {
                out.push(LinkSection {
                    group: *group,
                    at,
                    count: *count,
                    folded: *folded,
                    rows: Vec::new(),
                    more: None,
                });
                None
            }
            Entry::Overview(r) => {
                let mut row =
                    LinkRow::plain(at, r.icon, r.label.clone(), r.tag.clone(), r.key.clone());
                row.tone = r.tone;
                Some(row)
            }
            Entry::Session(r) => {
                let icon = if r
                    .ties
                    .iter()
                    .any(|t| matches!(t, Tie::Opened | Tie::OpenedBy))
                {
                    Icon::MessagePlus
                } else {
                    Icon::Message
                };
                let mut tag: Vec<&str> = r.ties.iter().map(|t| t.word()).collect();
                if r.id.is_none() {
                    tag.push("not running");
                }
                tag.extend(r.state.as_deref());
                tag.extend(r.message.as_deref());
                Some(LinkRow::plain(
                    at,
                    icon,
                    r.name.clone(),
                    tag.join(" · "),
                    r.name.clone(),
                ))
            }
            Entry::Image(shot) => {
                let (label, tag) = shown_shot(shot, worktree, home);
                let (target, file) = match &shot.source {
                    Source::File { path, .. } => (path.clone(), true),
                    Source::Console { .. } => (label.clone(), false),
                };
                Some(LinkRow {
                    file,
                    thumb: shot.thumb.clone(),
                    ..LinkRow::plain(at, Icon::Photo, label, tag, target)
                })
            }
            Entry::Process(p) => Some(LinkRow {
                tone: if p.zombie { "state-glyph fail" } else { "" },
                ..LinkRow::plain(
                    at,
                    Icon::Terminal2,
                    p.name.clone(),
                    format!(
                        "{} · {:.0} MiB{}",
                        p.pid,
                        p.memory as f64 / (1024.0 * 1024.0),
                        if p.zombie { " · zombie" } else { "" }
                    ),
                    format!("PID {} · {}", p.pid, p.command),
                )
            }),
            Entry::Listener(p, owner) => Some(LinkRow::plain(
                at,
                Icon::Server,
                p.port.to_string(),
                format!("{} · {} · {}", owner.name, p.process.name, p.process.pid),
                p.address(),
            )),
            Entry::Port(p) => Some(LinkRow::plain(
                at,
                Icon::Server,
                p.port.to_string(),
                format!("{} · {}", p.process.name, p.process.pid),
                p.address(),
            )),
            Entry::Fact(f) => Some(LinkRow::plain(
                at,
                Icon::InfoCircle,
                f.label.to_string(),
                f.value.clone(),
                f.value.clone(),
            )),
            Entry::Message(n) => Some(LinkRow::plain(
                at,
                Icon::Message,
                n.summary().to_owned(),
                n.tag(now_ms),
                n.body.clone(),
            )),
            Entry::Schedule(s) => {
                let mut row =
                    LinkRow::plain(at, s.icon, s.name.clone(), s.tag.clone(), s.tip.clone());
                row.tone = s.tone();
                Some(row)
            }
            Entry::Past(r) => Some(LinkRow {
                past: Some(r.past.clone()),
                ..LinkRow::plain(
                    at,
                    if r.session.is_some() {
                        Icon::Message
                    } else {
                        Icon::Restore
                    },
                    r.past.title.clone(),
                    past_tag(r, now_ms),
                    format!("{} · {}", r.past.cwd.display(), r.past.id),
                )
            }),
            Entry::Prompt(p) => Some(LinkRow::plain(
                at,
                Icon::Message,
                p.summary().to_owned(),
                p.prompt
                    .at_ms
                    .map(|at_ms| tsumugi_model::time::ago(now_ms.saturating_sub(at_ms)))
                    .unwrap_or_default(),
                p.prompt.text.clone(),
            )),
            Entry::Agent(a) => {
                let (label, tag) = shown_agent(a, now_ms);
                let (tone, icon) = agent_glyph(a.standing);
                // Under their own heading only the kind is news.
                let badge = match out.last() {
                    Some(section) if section.group == Group::Agents => a.kind.clone(),
                    _ => Some(super::subagent::badge(a.kind.as_deref())),
                };
                Some(LinkRow {
                    tone,
                    badge,
                    ..LinkRow::plain(at, icon, label, tag, a.call.clone())
                })
            }
            Entry::Pinned(resource) => {
                let path = resource.reach() == tsumugi_model::Reach::Path;
                let tag = resource.note.clone().unwrap_or_else(|| {
                    if path {
                        let parent = Path::new(&resource.target)
                            .parent()
                            .unwrap_or(Path::new(""));
                        match parent.strip_prefix(home) {
                            Ok(rel) => format!("~/{}", rel.display()),
                            Err(_) => parent.display().to_string(),
                        }
                    } else {
                        let bare = resource
                            .target
                            .split_once("://")
                            .map_or(&*resource.target, |(_, rest)| rest);
                        bare.split(['/', '?', '#'])
                            .next()
                            .unwrap_or_default()
                            .to_owned()
                    }
                });
                Some(LinkRow {
                    file: path,
                    pinned: true,
                    ..LinkRow::plain(
                        at,
                        if path { Icon::File } else { Icon::Link },
                        resource.title(),
                        tag,
                        resource.target.clone(),
                    )
                })
            }
            Entry::Link(link) => {
                let icon = match link.kind {
                    LinkKind::Artifact => Icon::AppWindow,
                    LinkKind::Url => Icon::Link,
                    LinkKind::File(Touch::Edited) => Icon::FilePencil,
                    LinkKind::File(_) => Icon::File,
                };
                let (label, tag) = shown_link(link, worktree, home);
                Some(LinkRow {
                    file: matches!(link.kind, LinkKind::File(_)),
                    ..LinkRow::plain(at, icon, label, tag, link.target.clone())
                })
            }
        };
        let Some(row) = row else { continue };
        // A component alone in its tab lists its rows without a heading.
        if out.is_empty() {
            let group = entry.group();
            out.push(LinkSection {
                group,
                at,
                count: entries
                    .iter()
                    .map(|e| match e {
                        Entry::More { hidden, .. } => *hidden,
                        e => usize::from(e.group() == group),
                    })
                    .sum(),
                folded: false,
                rows: Vec::new(),
                more: None,
            });
        }
        if let Some(section) = out.last_mut() {
            section.rows.push(row);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use tsumugi_model::links::Link;

    use super::*;
    use crate::details::{Fact, Related, Shot, about, agents, resources};

    fn related_to(name: &str, id: Option<&str>, ties: &[Tie]) -> Related {
        Related {
            name: name.into(),
            id: id.map(str::to_string),
            ties: ties.to_vec(),
            ..Default::default()
        }
    }

    fn link(kind: LinkKind, target: &str) -> Link {
        Link {
            kind,
            target: target.into(),
            title: None,
            line: None,
        }
    }

    #[test]
    fn resources_head_each_group_of_links_and_mark_a_file_edited() {
        let rows = [
            link(LinkKind::Artifact, "https://claude.ai/artifact/a"),
            link(LinkKind::Url, "https://a.dev"),
            link(LinkKind::Url, "https://b.dev"),
            link(LinkKind::File(Touch::Edited), "/w/a.rs"),
            link(LinkKind::File(Touch::Read), "/w/b.rs"),
        ];
        let drawn = |folded: &HashSet<Group>| -> Vec<_> {
            link_sections(
                &resources(&rows, &[], folded, &HashSet::new(), usize::MAX),
                Path::new("/w"),
                Path::new("/h"),
                0,
            )
            .into_iter()
            .map(|s| {
                let rows: Vec<_> = s.rows.iter().map(|r| (r.at, r.icon)).collect();
                (s.group, s.at, s.count, s.folded, rows)
            })
            .collect()
        };
        assert_eq!(
            drawn(&HashSet::new()),
            [
                (Group::Artifacts, 0, 1, false, vec![(1, Icon::AppWindow)]),
                (
                    Group::Links,
                    2,
                    2,
                    false,
                    vec![(3, Icon::Link), (4, Icon::Link)]
                ),
                (
                    Group::Files,
                    5,
                    2,
                    false,
                    vec![(6, Icon::FilePencil), (7, Icon::File)]
                ),
            ]
        );
        assert_eq!(
            drawn(&HashSet::from([Group::Links])),
            [
                (Group::Artifacts, 0, 1, false, vec![(1, Icon::AppWindow)]),
                (Group::Links, 2, 2, true, vec![]),
                (
                    Group::Files,
                    3,
                    2,
                    false,
                    vec![(4, Icon::FilePencil), (5, Icon::File)]
                ),
            ]
        );
    }

    #[test]
    fn rows_listed_without_a_heading_are_drawn_too() {
        let past = |id: &str| {
            Entry::Past(crate::details::PastRow::new(
                tsumugi_model::Past {
                    id: id.into(),
                    title: id.into(),
                    ..Default::default()
                },
                None,
            ))
        };
        let more = Entry::More {
            group: Group::History,
            hidden: 3,
        };
        let drawn = link_sections(
            &[past("a"), past("b"), more],
            Path::new("/w"),
            Path::new("/h"),
            0,
        );
        assert_eq!(drawn.len(), 1);
        assert_eq!((drawn[0].group, drawn[0].count), (Group::History, 5));
        let rows: Vec<_> = drawn[0].rows.iter().map(|r| (r.at, &*r.label)).collect();
        assert_eq!(rows, [(0, "a"), (1, "b")]);
        assert_eq!(drawn[0].more, Some((2, 3)));
    }

    #[test]
    fn an_image_row_shows_its_small_copy_in_place_of_the_icon() {
        let thumb: Arc<str> = "data:image/png;base64,AA==".into();
        let shots = [
            Shot::console(7, 64, 32, 2, Some(thumb.clone())),
            Shot::file("/w/a.heic", Touch::Read, Some(1), None),
        ];
        let none = HashSet::new();
        let drawn = link_sections(
            &resources(&[], &shots, &none, &none, 5),
            Path::new("/w"),
            Path::new("/h"),
            0,
        );
        assert_eq!(drawn[0].group, Group::Images);
        let rows: Vec<_> = drawn[0]
            .rows
            .iter()
            .map(|r| (r.label.as_str(), r.tag.as_str(), r.file, r.thumb.clone()))
            .collect();
        assert_eq!(
            rows,
            [
                ("Image 64 × 32", "drawn", false, Some(thumb)),
                ("a.heic", "read", true, None),
            ]
        );
        assert_eq!(drawn[0].rows[1].icon, Icon::Photo);
    }

    #[test]
    fn a_subagent_row_says_it_is_one_except_under_their_own_heading() {
        use tsumugi_model::subagents::{Agent, Standing};
        let agent = |title: Option<&str>, kind: Option<&str>| Agent {
            call: format!("toolu_{}", kind.unwrap_or("none")),
            id: None,
            description: "Persistent hover panel".into(),
            title: title.map(str::to_string),
            kind: kind.map(str::to_string),
            prompt: String::new(),
            standing: Standing::Running,
            started_ms: None,
            ended_ms: None,
            steps: Vec::new(),
        };
        let subagents = [
            agent(Some("Rename hover to detail"), Some("code-writer")),
            agent(None, None),
        ];
        let none = HashSet::new();
        let drawn = link_sections(
            &crate::details::running(&[], &subagents, &[], &none, &none, usize::MAX),
            Path::new("/w"),
            Path::new("/h"),
            0,
        );
        let shown: Vec<_> = drawn[0]
            .rows
            .iter()
            .map(|r| (r.label.as_str(), r.badge.as_deref(), r.tag.as_str()))
            .collect();
        assert_eq!(
            shown,
            [
                (
                    "Rename hover to detail",
                    Some("subagent · code-writer"),
                    "running"
                ),
                ("Persistent hover panel", Some("subagent"), "running"),
            ]
        );
        let own = link_sections(
            &agents(&[], &[], &subagents, &none, &none, usize::MAX),
            Path::new("/w"),
            Path::new("/h"),
            0,
        );
        let badges: Vec<_> = own[0].rows.iter().map(|r| r.badge.as_deref()).collect();
        assert_eq!(badges, [Some("code-writer"), None]);
    }

    #[test]
    fn a_session_row_says_how_it_is_tied_and_whether_it_still_runs() {
        let rows = [
            related_to("tests", Some("3"), &[Tie::Opened, Tie::Received]),
            related_to("gone", None, &[Tie::Sent]),
        ];
        let drawn = link_sections(
            &agents(
                &rows,
                &[],
                &[],
                &HashSet::new(),
                &HashSet::new(),
                usize::MAX,
            ),
            Path::new("/w"),
            Path::new("/h"),
            0,
        );
        let shown: Vec<_> = drawn[0]
            .rows
            .iter()
            .map(|r| (r.icon, r.label.as_str(), r.tag.as_str()))
            .collect();
        assert_eq!(drawn[0].group, Group::Sessions);
        assert_eq!(
            shown,
            [
                (Icon::MessagePlus, "tests", "opened · heard from"),
                (Icon::Message, "gone", "messaged · not running"),
            ]
        );
    }

    #[test]
    fn a_worker_is_drawn_with_how_it_stands_and_what_it_last_said() {
        let mut asking = related_to("web", Some("3"), &[Tie::Opened]);
        asking.state = Some("waiting".into());
        asking.message = Some("which of the two?".into());
        let mut building = related_to("api", Some("2"), &[Tie::Opened]);
        building.state = Some("working".into());
        let rows = [asking, building];
        let drawn = link_sections(
            &agents(
                &rows,
                &[],
                &[],
                &HashSet::new(),
                &HashSet::new(),
                usize::MAX,
            ),
            Path::new("/w"),
            Path::new("/h"),
            0,
        );
        let tags: Vec<_> = drawn[0].rows.iter().map(|r| r.tag.as_str()).collect();
        assert_eq!(
            tags,
            ["opened · waiting · which of the two?", "opened · working"]
        );
    }

    #[test]
    fn a_fact_row_is_named_by_its_label_and_shows_its_value() {
        let facts = [Fact {
            label: "Worktree",
            value: "/w/x".into(),
            tone: None,
            note: None,
        }];
        let drawn = link_sections(
            &about(&facts, &HashSet::new()),
            Path::new("/w"),
            Path::new("/h"),
            0,
        );
        assert_eq!(drawn[0].group, Group::About);
        let row = &drawn[0].rows[0];
        assert_eq!(
            (row.at, row.label.as_str(), row.tag.as_str(), row.file),
            (1, "Worktree", "/w/x", false)
        );
    }

    #[test]
    fn a_subagent_is_marked_in_the_colour_a_session_in_the_same_standing_is() {
        assert_eq!(
            agent_glyph(Standing::Running),
            ("state-glyph run", Icon::Loader)
        );
        assert_eq!(
            agent_glyph(Standing::Done),
            ("state-glyph done", Icon::Check)
        );
        assert_eq!(
            agent_glyph(Standing::Failed),
            ("state-glyph fail", Icon::AlertTriangle)
        );
        assert_eq!(
            agent_glyph(Standing::Stopped),
            ("state-glyph idle", Icon::PlayerStop)
        );
    }
}
