use crate::standing::{self, Standing, Tone};
use std::collections::{HashMap, HashSet};
use tsumugi_model::{
    LocalIssue, Rest, Session,
    bot::{Bot, running_as},
};
use tsumugi_protocol::WorkSnapshot;

pub struct IssueAgent<'a> {
    pub session_id: &'a str,
    pub name: &'a str,
    pub code: Option<&'a str>,
    pub standing: Standing,
    pub is_leader: bool,
    pub bot: Option<&'a Bot>,
    pub depth: usize,
    pub parent_name: Option<&'a str>,
}

impl IssueAgent<'_> {
    fn priority(&self) -> u8 {
        if self.is_leader {
            return 0;
        }
        match self.standing.tone {
            Tone::Attention => 1,
            Tone::Error => 2,
            Tone::Working => 3,
            _ if self.standing.word == "hibernated" => 5,
            _ => 4,
        }
    }
}

#[derive(Default)]
pub struct IssueAgents<'a> {
    pub agents: Vec<IssueAgent<'a>>,
    pub requester_live: Option<IssueAgent<'a>>,
}

impl<'a> IssueAgents<'a> {
    pub fn of(issue: &LocalIssue, work: &'a WorkSnapshot) -> Self {
        let leader = issue.session.as_deref();
        let holder = issue.requester.as_ref().and_then(|r| r.holder);
        let agent = |s: &'a Session| IssueAgent {
            session_id: &s.id,
            name: &s.name,
            code: s.code.as_ref().map(|c| c.as_str()),
            standing: standing::of(s, crate::tree::replies(Some(work))),
            is_leader: leader == Some(s.id.as_str()),
            bot: running_as(&work.tree.projects, &work.tree.local_issues, s),
            depth: 0,
            parent_name: None,
        };
        let mut sessions = Vec::new();
        let mut identities = HashMap::new();
        let mut children = HashMap::<_, Vec<usize>>::new();
        let mut pending = Vec::new();
        let mut ids = HashSet::new();
        for (_, s) in crate::tree::listed(Some(work)).sessions() {
            if s.rest == Some(Rest::Exited) || !ids.insert(&s.id) {
                continue;
            }
            let i = sessions.len();
            sessions.push(s);
            if let Some(id) = s.delegation {
                identities
                    .entry(id)
                    .and_modify(|slot| *slot = None)
                    .or_insert(Some(i));
            }
            let by = s.requester.as_ref().and_then(|r| r.holder);
            for parent in [s.parent, by].into_iter().flatten() {
                children.entry(parent).or_default().push(i);
            }
            let under =
                |dir: &std::path::Path| !dir.as_os_str().is_empty() && s.cwd.starts_with(dir);
            if leader == Some(&s.id)
                || (issue.project.is_some() && under(&issue.dir))
                || issue.attempts.iter().any(|a| {
                    a.session.as_ref() == Some(&s.id)
                        || (issue.project.is_none() && a.worktree.as_deref().is_some_and(under))
                })
            {
                pending.push(i);
            }
        }
        let resolve = |id| identities.get(&id).copied().flatten();
        let requester = holder.and_then(resolve);
        let mut reached = std::collections::BTreeSet::new();
        while let Some(i) = pending.pop() {
            let s = sessions[i];
            if (Some(i) == requester && leader != Some(&s.id)) || !reached.insert(i) {
                continue;
            }
            if let Some(id) = s.delegation
                && resolve(id) == Some(i)
                && let Some(kids) = children.get(&id)
            {
                pending.extend(kids);
            }
        }
        let mut nodes = HashMap::new();
        let mut branches = HashMap::<_, Vec<usize>>::new();
        let mut roots = Vec::new();
        for &i in &reached {
            let s = sessions[i];
            let node = agent(s);
            let parent = [s.parent, s.requester.as_ref().and_then(|r| r.holder)]
                .into_iter()
                .flatten()
                .filter_map(resolve)
                .find(|p| reached.contains(p) && *p != i);
            if !node.is_leader
                && let Some(p) = parent
            {
                branches.entry(p).or_default().push(i);
            } else {
                roots.push(i);
            }
            nodes.insert(i, node);
        }
        let order = |&i: &usize| (nodes[&i].priority(), i);
        roots.sort_unstable_by_key(order);
        for kids in branches.values_mut() {
            kids.sort_unstable_by_key(order);
        }
        // Components with only a cycle have no root. Visit their first remaining node last.
        let mut agents = Vec::with_capacity(nodes.len());
        for root in roots.into_iter().chain(reached) {
            if !nodes.contains_key(&root) {
                continue;
            }
            let mut stack = vec![(root, 0, None)];
            while let Some((i, depth, parent)) = stack.pop() {
                let Some(mut node) = nodes.remove(&i) else {
                    continue;
                };
                node.depth = depth;
                node.parent_name = parent;
                if let Some(kids) = branches.get(&i) {
                    stack.extend(kids.iter().rev().map(|&k| (k, depth + 1, Some(node.name))));
                }
                agents.push(node);
            }
        }
        Self {
            agents,
            requester_live: requester.map(|i| agent(sessions[i])),
        }
    }

    pub fn visible(&self, expanded: bool) -> Vec<&IssueAgent<'a>> {
        let all = &self.agents;
        if expanded || all.len() <= 7 {
            return all.iter().collect();
        }
        let mut path = Vec::new();
        let mut parents = Vec::new();
        for (i, node) in all.iter().enumerate() {
            path.truncate(node.depth);
            parents.push(path.last().copied());
            path.push(i);
        }
        let mut order: Vec<_> = (0..all.len()).collect();
        order.sort_by_key(|&i| all[i].priority());
        let mut keep = HashSet::<usize>::new();
        for i in order {
            let urgent = all[i].priority() <= 2;
            if !urgent && keep.len() >= 6 {
                break;
            }
            let chain =
                std::iter::successors(Some(i), |&n| parents[n]).take_while(|n| !keep.contains(n));
            let add: Vec<_> = chain
                .take(if urgent { usize::MAX } else { 7 - keep.len() })
                .collect();
            if urgent || keep.len() + add.len() <= 6 {
                keep.extend(add);
            }
        }
        all.iter()
            .enumerate()
            .filter_map(|(i, a)| keep.contains(&i).then_some(a))
            .collect()
    }
}
