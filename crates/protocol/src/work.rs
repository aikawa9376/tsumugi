use serde::{Deserialize, Serialize};

use crate::{
    AgentsWork, ConfigChange, ConfigWork, ConsoleChange, ConsoleWork, DetailsChange, DetailsWork,
    PastChange, PastWork, PickChange, PickWork, PlaceChange, PlaceWork, PromptChange, PromptWork,
    TreeChange, TreeWork,
};

/// Where an event stands in the order the host made its changes: each patch
/// is one past the one before it, and a snapshot carries the number of the
/// last change it holds.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct Seq(pub u64);

impl Seq {
    /// The number of the change after this one.
    pub fn next(self) -> Seq {
        Seq(self.0 + 1)
    }
}

/// Everything the host holds of the work, as of `seq`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct WorkSnapshot {
    pub seq: Seq,
    pub agents: AgentsWork,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub profile_models: Vec<tsumugi_model::ProfileModels>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pull_request_inbox: Vec<crate::PullRequestCommentSummary>,
    pub details: DetailsWork,
    pub tree: TreeWork,
    pub past: PastWork,
    pub pick: PickWork,
    pub place: PlaceWork,
    pub prompt: PromptWork,
    pub config: ConfigWork,
    pub console: ConsoleWork,
}

/// A change to the work since the patch numbered one less.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkPatch {
    pub seq: Seq,
    pub changes: Vec<Change>,
}

/// One change a patch makes to the work, by the part of the work it is in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    ProfileModels(Vec<tsumugi_model::ProfileModels>),
    PullRequestInbox(Vec<crate::PullRequestCommentSummary>),
    Details(DetailsChange),
    Tree(TreeChange),
    Past(PastChange),
    Pick(PickChange),
    Place(PlaceChange),
    Prompt(PromptChange),
    Config(ConfigChange),
    Console(ConsoleChange),
}

impl WorkSnapshot {
    /// The work with `change` made; whether that changed it.
    pub fn apply(&mut self, change: Change) -> bool {
        match change {
            Change::ProfileModels(models) => set(&mut self.profile_models, models),
            Change::PullRequestInbox(pulls) => set(&mut self.pull_request_inbox, pulls),
            Change::Details(change) => self.details.apply(change),
            Change::Tree(change) => self.tree.apply(change),
            Change::Past(change) => self.past.apply(change),
            Change::Pick(change) => self.pick.apply(change),
            Change::Place(change) => self.place.apply(change),
            Change::Prompt(change) => self.prompt.apply(change),
            Change::Config(change) => self.config.apply(change),
            Change::Console(change) => self.console.apply(change),
        }
    }
}

impl WorkSnapshot {
    /// The work without what the host read for the details: those parts of
    /// it that change when the user does something, not every second.
    ///
    /// Every field is named, so a part added to the work is placed on one
    /// side or the other here.
    pub fn without_details(&self) -> WorkSnapshot {
        let WorkSnapshot {
            seq,
            agents,
            profile_models,
            pull_request_inbox,
            details: _,
            tree,
            past,
            pick,
            place,
            prompt,
            config,
            console,
        } = self;
        WorkSnapshot {
            seq: *seq,
            agents: agents.clone(),
            profile_models: profile_models.clone(),
            pull_request_inbox: pull_request_inbox.clone(),
            details: DetailsWork::default(),
            tree: tree.clone(),
            past: past.clone(),
            pick: pick.clone(),
            place: place.clone(),
            prompt: prompt.clone(),
            config: config.clone(),
            console: console.clone(),
        }
    }

    /// Whether `held`, a copy made by [`Self::without_details`], still tells
    /// what this work does besides its details. The number of the last
    /// change is not among them: a patch of the details alone moves it.
    pub fn same_but_details(&self, held: &WorkSnapshot) -> bool {
        let WorkSnapshot {
            seq: _,
            agents,
            profile_models,
            pull_request_inbox,
            details: _,
            tree,
            past,
            pick,
            place,
            prompt,
            config,
            console,
        } = self;
        *agents == held.agents
            && *profile_models == held.profile_models
            && *pull_request_inbox == held.pull_request_inbox
            && *tree == held.tree
            && *past == held.past
            && *pick == held.pick
            && *place == held.place
            && *prompt == held.prompt
            && *config == held.config
            && *console == held.console
    }
}

impl From<DetailsChange> for Change {
    fn from(change: DetailsChange) -> Self {
        Change::Details(change)
    }
}

impl From<TreeChange> for Change {
    fn from(change: TreeChange) -> Self {
        Change::Tree(change)
    }
}

impl From<PastChange> for Change {
    fn from(change: PastChange) -> Self {
        Change::Past(change)
    }
}

impl From<PlaceChange> for Change {
    fn from(change: PlaceChange) -> Self {
        Change::Place(change)
    }
}

impl From<PromptChange> for Change {
    fn from(change: PromptChange) -> Self {
        Change::Prompt(change)
    }
}

impl From<PickChange> for Change {
    fn from(change: PickChange) -> Self {
        Change::Pick(change)
    }
}

impl From<ConfigChange> for Change {
    fn from(change: ConfigChange) -> Self {
        Change::Config(change)
    }
}

impl From<ConsoleChange> for Change {
    fn from(change: ConsoleChange) -> Self {
        Change::Console(change)
    }
}

/// `slot` holding `value`; whether it held something else.
pub(crate) fn set<T: PartialEq>(slot: &mut T, value: T) -> bool {
    if *slot == value {
        return false;
    }
    *slot = value;
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SystemUsage;

    fn metered(cpu: f32) -> SystemUsage {
        SystemUsage {
            cpu: Some(cpu),
            gpu: None,
            memory: None,
            storage: None,
            cpu_note: String::new(),
            gpu_note: String::new(),
            memory_note: String::new(),
            storage_note: String::new(),
            host_processes: None,
        }
    }

    #[test]
    fn a_copy_without_the_details_is_the_work_with_them_left_empty() {
        let mut work = WorkSnapshot {
            seq: Seq(7),
            ..WorkSnapshot::default()
        };
        work.details.system = Some(metered(0.5));
        work.tree.failing = Some("gone".into());

        let copy = work.without_details();

        assert_eq!(copy.details, DetailsWork::default());
        assert_eq!(copy.seq, Seq(7));
        assert_eq!(copy.tree, work.tree);
    }

    #[test]
    fn work_that_differs_only_in_its_details_and_its_number_is_the_same_but_for_them() {
        let mut work = WorkSnapshot::default();
        let held = work.without_details();

        work.details.system = Some(metered(0.5));
        work.seq = work.seq.next();

        assert!(work.same_but_details(&held));
    }

    #[test]
    fn work_that_differs_in_any_other_part_is_not_the_same_but_for_its_details() {
        let held = WorkSnapshot::default().without_details();
        let mut changed = WorkSnapshot::default();
        changed.tree.failing = Some("gone".into());

        assert!(!changed.same_but_details(&held));
    }

    #[test]
    fn setting_a_slot_to_what_it_holds_changes_nothing() {
        let mut slot = Some(1);

        let changed = set(&mut slot, Some(1));

        assert!(!changed);
        assert_eq!(slot, Some(1));
    }

    #[test]
    fn setting_a_slot_to_something_else_replaces_it() {
        let mut slot = None;

        let changed = set(&mut slot, Some(1));

        assert!(changed);
        assert_eq!(slot, Some(1));
    }
}
#[test]
fn a_pull_request_inbox_round_trips_and_can_be_cleared_by_a_patch() {
    let row = serde_json::json!({
        "pull": {
            "key": { "repository": "owner/repo", "number": 42 },
            "title": "Fix parsing",
            "url": "https://github.com/owner/repo/pull/42",
            "stage": "draft"
        },
        "pending": 2, "latest": 7, "draft_ready": true
    });
    let mut work = WorkSnapshot::default();
    let change = serde_json::from_value(serde_json::json!({
        "pull_request_inbox": [row]
    }))
    .unwrap();
    assert!(work.apply(change));
    assert_eq!(
        serde_json::to_value(&work).unwrap()["pull_request_inbox"][0],
        row
    );
    assert_eq!(
        serde_json::from_value::<WorkSnapshot>(serde_json::to_value(&work).unwrap()).unwrap(),
        work
    );
    assert!(work.apply(Change::PullRequestInbox(Vec::new())));
    assert!(
        serde_json::to_value(&work)
            .unwrap()
            .get("pull_request_inbox")
            .is_none()
    );
}
