use super::*;
use crate::host::Revision;
use std::collections::BTreeSet;
use tsumugi_model::github::Listing as GhListing;

#[derive(Debug, Clone, PartialEq)]
pub(super) enum TabId {
    Named(String, usize),
    Status(usize),
}

impl Shown {
    // Count equal titles in the arrangement, including siblings currently hidden.
    fn tab_ids(&self, key: (Subject, bool)) -> Vec<TabId> {
        let surface = self.arrangement(key);
        let mut counts = HashMap::new();
        surface
            .tabs
            .iter()
            .enumerate()
            .filter_map(|(i, tab)| {
                let count = counts.entry(&tab.title).or_insert(0);
                *count += 1;
                self.visible(i, tab)
                    .then(|| TabId::Named(tab.title.clone(), *count))
            })
            .collect()
    }

    pub(super) fn tab_id(&self, key: (Subject, bool), at: usize) -> Option<TabId> {
        let ids = self.tab_ids(key);
        if at < ids.len() {
            return Some(ids[at].clone());
        }
        (key.0 != Subject::Environment).then(|| TabId::Status(at - ids.len()))
    }

    pub(super) fn index_of(&self, id: &TabId) -> Option<usize> {
        let ids = self.tab_ids(self.tab_key());
        match id {
            TabId::Status(offset) => (*offset
                < self.layout.surface(Subject::Environment).tabs.len())
            .then_some(ids.len() + *offset),
            TabId::Named(..) => ids.iter().position(|t| t == id),
        }
    }
}

fn keep_tab(details: &mut Details, change: impl FnOnce(&mut Shown)) {
    let id = details
        .shown
        .tab_id(details.shown.tab_key(), details.drill.tab());
    change(&mut details.shown);
    if let Some(at) = id.and_then(|id| details.shown.index_of(&id)) {
        details.drill.tab = at;
    } else {
        details.drill = Drill::default();
        details.refreshed = None;
    }
}

// Replaying a journal and looking for related sessions need only happen
// when the host reports a change or the panel describes something else.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Inputs {
    revision: Option<Revision>,
    environment: EnvironmentId,
    session: Option<String>,
    worktree: Option<PathBuf>,
    resource_context: Option<PathBuf>,
    drawn: bool,
    issue: bool,
}

pub(crate) fn settle_tabs(details: &mut Details, work: Option<(Revision, &WorkSnapshot)>) {
    let shown = &details.shown;
    let inputs = Inputs {
        revision: work.map(|(revision, _)| revision),
        environment: shown.environment.clone(),
        session: shown.session.clone(),
        worktree: shown.worktree.clone(),
        resource_context: shown.resource_context.clone(),
        drawn: !shown.drawn.is_empty(),
        issue: matches!(
            shown.selected,
            Some(Item::GitHubItem(_, _, GhListing::Issues, _))
        ),
    };
    if details.tab_inputs.as_ref() == Some(&inputs) {
        return;
    }
    let absent = inputs.absent(work.map(|(_, w)| w));
    details.tab_inputs = Some(inputs);
    if details.shown.absent != absent {
        keep_tab(details, |shown| shown.absent = absent);
    }
}

impl Inputs {
    fn absent(&self, work: Option<&WorkSnapshot>) -> BTreeSet<Component> {
        use Component as C;
        let mut absent = BTreeSet::new();
        if self.issue {
            absent.insert(C::GithubFiles);
        }
        let Some(work) = work.filter(|w| w.tree.listed.is_some()) else {
            return absent;
        };
        let tree = crate::tree::listed(Some(work));
        if !self
            .worktree
            .as_ref()
            .and_then(|dir| tree.workspace_of(dir))
            .is_some_and(|ws| ws.git)
        {
            absent.extend([C::TurnSnapshots, C::Changes, C::Log]);
        }
        // History is fetched only after the user selects it.
        if self.worktree.is_none() {
            absent.insert(C::History);
        }
        let pinned = self
            .resource_context
            .as_ref()
            .or(self.worktree.as_ref())
            .is_some_and(|dir| {
                let owner = crate::resources::owner(work, dir);
                work.tree.resources.iter().any(|r| r.project == owner)
            });
        if !pinned {
            absent.insert(C::Pinned);
        }

        let read = self
            .session
            .as_ref()
            .and_then(|id| work.details.sessions.get(id));
        let links = read.and_then(|r| r.links.as_ref());
        let below = read
            .and_then(|r| r.rollup.as_ref())
            .is_some_and(|r| r.show_summary() || !r.nodes.is_empty() || r.cut > 0);
        if !below && timeline_of(read).tasks().is_empty() {
            absent.insert(C::Timeline);
        }
        let related = self
            .session
            .as_ref()
            .and_then(|id| tree.find(id))
            .is_some_and(|(_, _, s)| {
                links.is_some_and(|l| {
                    l.peers
                        .iter()
                        .any(|p| p.name != s.name && (p.sent || p.received))
                }) || ((s.parent.is_some() || s.delegation.is_some())
                    && tree.sessions().any(|(_, other)| {
                        other.id != s.id
                            && ((s.parent.is_some() && other.delegation == s.parent)
                                || (s.delegation.is_some() && other.parent == s.delegation))
                    }))
            });
        if !related {
            absent.insert(C::Sessions);
        }
        if !self.drawn
            && !links.is_some_and(|l| {
                l.images
                    .iter()
                    .any(|image| read.is_some_and(|r| r.thumbs.contains_key(&image.path)))
            })
        {
            absent.insert(C::Images);
        }
        // A custom overview may not request links until one of these tabs opens.
        if self.session.is_none() || links.is_some() {
            for (component, empty) in [
                (C::Prompts, links.is_none_or(|l| l.prompts.is_empty())),
                (
                    C::Messages,
                    read.and_then(|r| r.notes.as_ref())
                        .is_none_or(Vec::is_empty),
                ),
                (C::Subagents, links.is_none_or(|l| l.agents.is_empty())),
                (C::Artifacts, links.is_none_or(|l| l.artifacts.is_empty())),
                (C::Links, links.is_none_or(|l| l.urls.is_empty())),
                (C::Files, links.is_none_or(|l| l.files.is_empty())),
            ] {
                if empty {
                    absent.insert(component);
                }
            }
        }
        absent
    }
}
