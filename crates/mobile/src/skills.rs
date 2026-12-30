//! The Skills page of the phone's Settings: what the work host says of the
//! skills on its machine, made into records the screen draws, and every
//! verdict the page needs (what may be installed, what a confirmation says,
//! what a delete does, whether the list is out of date). The screen decides
//! none of them.
//!
//! The rules are those of the desktop's Skills page, which lives in
//! `tsumugi_core::skills_page`; this module wraps them for the bindings and
//! holds what the page must not let the screen make up: the proposals it was
//! shown, by an opaque id, and the copies a run left alone.

use tsumugi_core::skills_page as page;
use tsumugi_model::skills::{
    ExternalSkill, Origin, PlaceKind, ProposedFile, SkillEntry, SkillInventory, SkillPlace,
    SkillProposal, Standing, Status,
};
use tsumugi_protocol::{Answer, Ask};

use crate::manage::Reached;

/// What the page says when the work host does not speak the skills asks.
pub(crate) const TOO_OLD: &str =
    "The work machine does not speak skills management (protocol 62); update Tsumugi there.";

/// The most proposals held; a newer one pushes out the oldest.
const PROPOSALS_HELD: usize = 4;

// ---------------------------------------------------------------- records

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SkillPlaceKind {
    Profile,
    Common,
    Repository,
    Bot,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SkillPlaceView {
    /// What asks name the place by.
    pub id: String,
    pub kind: SkillPlaceKind,
    pub label: String,
    /// The label with the kind, as a place is named among others.
    pub title: String,
    pub folder: String,
    pub exists: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SkillOriginKind {
    Shipped,
    EditedShipped,
    External,
    Link,
    BrokenLink,
    Local,
}

/// What deleting a skill does, which the question before it says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SkillDeleteKind {
    /// Only the link is removed.
    Link,
    /// Tsumugi's own copy is removed outright.
    Shipped,
    /// Moved to a backup first.
    Backup,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SkillDeleteView {
    pub kind: SkillDeleteKind,
    pub title: String,
    pub consequence: String,
    pub confirm_label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SkillEntryView {
    pub place: String,
    pub name: String,
    pub description: String,
    pub path: String,
    pub origin: SkillOriginKind,
    pub origin_label: String,
    pub origin_detail: Option<String>,
    /// `owner/repo`, of an external skill.
    pub repository: Option<String>,
    pub commit: Option<String>,
    /// What a link points to.
    pub link_target: Option<String>,
    /// Whether tsumugi can bring it up to date.
    pub updatable: bool,
    pub note: Option<String>,
    pub delete: SkillDeleteView,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SkillStanding {
    Absent,
    Current,
    Released,
    Edited,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ShippedStandingView {
    pub place: String,
    pub place_title: String,
    pub standing: SkillStanding,
    pub label: String,
    /// Whether installing writes here.
    pub can_install: bool,
    /// Whether updating writes here.
    pub can_update: bool,
    /// Whether a copy is there that installing and updating leave alone.
    pub left_alone: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ShippedSkillView {
    pub name: String,
    pub description: String,
    pub places: Vec<ShippedStandingView>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SkillsPage {
    pub places: Vec<SkillPlaceView>,
    /// By place, in the order of `places`, then by name.
    pub entries: Vec<SkillEntryView>,
    pub shipped: Vec<ShippedSkillView>,
    /// Where a skill added without choosing goes.
    pub default_target: Option<String>,
    /// Whether any shipped copy is behind, so that updating all does something.
    pub can_update_all: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum SkillsReadOutcome {
    Loaded { page: SkillsPage },
    Unsupported { why: String },
    Failed { why: String },
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum SkillPreviewOutcome {
    Loaded {
        text: String,
        truncated: bool,
        bytes: u64,
        /// Says the text is cut, when it is.
        notice: Option<String>,
    },
    Unsupported {
        why: String,
    },
    Failed {
        why: String,
    },
}

/// Install or update shipped skills. Replacing a copy that was changed is not
/// asked here: see `replace_left_skills`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ShippedChange {
    /// An install names its skills; an update with none updates every one.
    pub skills: Vec<String>,
    /// An install names its places; an update with none updates every place.
    pub places: Vec<String>,
    pub update: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ShippedStatus {
    Applied,
    Unchanged,
    Left,
    Changed,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ShippedResultView {
    pub skill: String,
    pub place: String,
    pub place_title: String,
    pub status: ShippedStatus,
    pub failed: bool,
    /// What came of it, as one line.
    pub line: String,
    pub backup: Option<String>,
}

/// A copy that a run left alone because it is not tsumugi's as it stands.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct LeftCopyView {
    pub skill: String,
    pub place: String,
    pub place_title: String,
    pub reason: Option<String>,
}

/// Which left copy the user chose to replace.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct LeftCopyRef {
    pub skill: String,
    pub place: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ShippedChangeOutcome {
    Done {
        results: Vec<ShippedResultView>,
        /// The copies left because they were changed; replacing them is a
        /// separate step the user confirms.
        left: Vec<LeftCopyView>,
        /// The question to confirm before replacing them, when any were left.
        replace_question: Option<String>,
        list_stale: bool,
    },
    Unsupported {
        why: String,
    },
    Failed {
        why: String,
    },
    /// The change may have been made; read the list again.
    Unknown {
        why: String,
        list_stale: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SkillHitView {
    pub name: String,
    /// Where it is published: `owner/repo` for GitHub.
    pub source: String,
    pub installs: Option<u64>,
    /// Whether tsumugi can fetch it.
    pub fetchable: bool,
    /// Why it cannot be taken, when it cannot.
    pub unfetchable: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum SkillSearchOutcome {
    Found { hits: Vec<SkillHitView> },
    Unsupported { why: String },
    Failed { why: String },
}

/// What is typed to name a skill to add.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ExternalSkillForm {
    /// `owner/repo`, with a folder, or an address.
    pub source: String,
    /// The skill among several in the repository.
    pub skill: Option<String>,
    /// A branch or a tag.
    pub reference: Option<String>,
    /// The folder's name when it is not the skill's own.
    pub name: String,
    /// `SkillPlaceView::id` it goes to.
    pub target: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SkillCandidateView {
    pub name: String,
    pub path: String,
    /// What to put in the form's `skill` to take it.
    pub pick: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ProposedFileView {
    pub path: String,
    pub bytes: u64,
    pub size: String,
    /// The file as one line: path, size, and what is special of it.
    pub line: String,
    pub executable: bool,
    pub generated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SkillConflictView {
    pub label: String,
    pub message: String,
    pub blocking: bool,
}

/// What the user confirms before a skill is installed.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct InstallConfirmation {
    pub title: String,
    pub repository: String,
    pub commit: String,
    pub reference: Option<String>,
    pub destination: String,
    pub folder: String,
    pub files: Vec<ProposedFileView>,
    pub total: String,
    pub conflicts: Vec<SkillConflictView>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SkillProposalView {
    pub update_summary: Option<String>,
    pub confirm_label: String,
    /// What `install_external_skill` is given; the core holds the rest.
    pub proposal_id: String,
    pub name: String,
    pub description: String,
    /// The whole `SKILL.md`.
    pub skill_md: String,
    pub confirmation: InstallConfirmation,
    /// Whether the install may be confirmed.
    pub can_install: bool,
    /// Why not, when it may not.
    pub blocked: Option<String>,
}

// The proposal is the one large case, and the one the page waits for.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ExternalSkillOutcome {
    Proposal {
        proposal: SkillProposalView,
    },
    /// The repository holds several skills; resolve again with one `pick`.
    Choose {
        repository: String,
        commit: String,
        candidates: Vec<SkillCandidateView>,
    },
    Unsupported {
        why: String,
    },
    Failed {
        why: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum SkillInstallOutcome {
    Done {
        notice: String,
        folder: String,
        files: u32,
        bytes: u64,
        list_stale: bool,
    },
    Unsupported {
        why: String,
    },
    Failed {
        why: String,
    },
    Unknown {
        why: String,
        list_stale: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum SkillDeleteOutcome {
    Done {
        notice: String,
        backup: Option<String>,
        link: bool,
        list_stale: bool,
    },
    Unsupported {
        why: String,
    },
    Failed {
        why: String,
    },
    Unknown {
        why: String,
        list_stale: bool,
    },
}

// ------------------------------------------------------------------ state

/// What the page holds between asks.
#[derive(Default)]
pub(crate) struct SkillsState {
    inventory: Option<SkillInventory>,
    proposals: Vec<(String, SkillProposal)>,
    /// What the last change of shipped skills came to.
    outcomes: Vec<tsumugi_model::skills::ShippedOutcome>,
}

fn unexpected(answer: Answer) -> String {
    match answer {
        Answer::Failed { text } => text,
        _ => "The work machine did not answer as expected".into(),
    }
}

fn place_title(inventory: Option<&SkillInventory>, id: &str) -> String {
    inventory
        .and_then(|inventory| page::place_of(inventory, id))
        .map_or_else(|| id.to_owned(), page::place_label)
}

fn place_view(place: &SkillPlace) -> SkillPlaceView {
    SkillPlaceView {
        id: place.id.clone(),
        kind: match place.kind {
            PlaceKind::Profile => SkillPlaceKind::Profile,
            PlaceKind::Common => SkillPlaceKind::Common,
            PlaceKind::Repository => SkillPlaceKind::Repository,
            PlaceKind::Bot => SkillPlaceKind::Bot,
        },
        label: place.label.clone(),
        title: page::place_label(place),
        folder: place.folder.display().to_string(),
        exists: place.exists,
    }
}

fn entry_view(entry: &SkillEntry) -> SkillEntryView {
    let (kind, repository, commit, link_target) = match &entry.origin {
        Origin::Shipped { .. } => (SkillOriginKind::Shipped, None, None, None),
        Origin::EditedShipped => (SkillOriginKind::EditedShipped, None, None, None),
        Origin::External { source, commit, .. } => (
            SkillOriginKind::External,
            Some(source.clone()),
            commit.clone(),
            None,
        ),
        Origin::Link { target, broken } => (
            if *broken {
                SkillOriginKind::BrokenLink
            } else {
                SkillOriginKind::Link
            },
            None,
            None,
            Some(target.display().to_string()),
        ),
        Origin::Local => (SkillOriginKind::Local, None, None, None),
    };
    SkillEntryView {
        place: entry.place.clone(),
        name: entry.name.clone(),
        description: entry.description.clone(),
        path: entry.path.display().to_string(),
        origin: kind,
        origin_label: page::origin_label(&entry.origin),
        origin_detail: page::origin_detail(&entry.origin),
        repository,
        commit,
        link_target,
        updatable: entry.updatable,
        note: entry.note.clone(),
        delete: SkillDeleteView {
            kind: match &entry.origin {
                Origin::Link { .. } => SkillDeleteKind::Link,
                Origin::Shipped { .. } => SkillDeleteKind::Shipped,
                _ => SkillDeleteKind::Backup,
            },
            title: format!("Delete {}?", entry.name),
            consequence: page::delete_consequence(entry),
            confirm_label: "Delete".into(),
        },
    }
}

fn standing(standing: Standing) -> SkillStanding {
    match standing {
        Standing::Absent => SkillStanding::Absent,
        Standing::Current => SkillStanding::Current,
        Standing::Released => SkillStanding::Released,
        Standing::Edited => SkillStanding::Edited,
        Standing::Other => SkillStanding::Other,
    }
}

fn page_of(inventory: &SkillInventory) -> SkillsPage {
    // The host sorts a place's skills; the places are in the order it lists.
    let entries = inventory
        .places
        .iter()
        .flat_map(|place| inventory.entries.iter().filter(|e| e.place == place.id))
        .map(entry_view)
        .collect();
    let shipped: Vec<ShippedSkillView> = inventory
        .shipped
        .iter()
        .map(|skill| ShippedSkillView {
            name: skill.name.clone(),
            description: skill.description.clone(),
            places: skill
                .places
                .iter()
                .map(|s| ShippedStandingView {
                    place: s.place.clone(),
                    place_title: place_title(Some(inventory), &s.place),
                    standing: standing(s.standing),
                    label: page::standing_label(s.standing).into(),
                    can_install: s.standing == Standing::Absent,
                    can_update: s.standing == Standing::Released,
                    left_alone: matches!(s.standing, Standing::Edited | Standing::Other),
                })
                .collect(),
        })
        .collect();
    let can_update_all = shipped
        .iter()
        .any(|skill| skill.places.iter().any(|place| place.can_update));
    SkillsPage {
        places: inventory.places.iter().map(place_view).collect(),
        entries,
        shipped,
        default_target: page::default_target(inventory).map(|place| place.id.clone()),
        can_update_all,
    }
}

fn status(status: Status) -> ShippedStatus {
    match status {
        Status::Applied => ShippedStatus::Applied,
        Status::Unchanged => ShippedStatus::Unchanged,
        Status::Left => ShippedStatus::Left,
        Status::Changed => ShippedStatus::Changed,
        Status::Failed => ShippedStatus::Failed,
    }
}

/// Whether anything of a run may have been written, so that the list is out
/// of date.
fn wrote(outcomes: &[tsumugi_model::skills::ShippedOutcome]) -> bool {
    outcomes
        .iter()
        .any(|o| !matches!(o.status, Status::Unchanged | Status::Left))
}

pub(crate) fn unsupported<T>(make: impl FnOnce(String) -> T) -> T {
    make(TOO_OLD.into())
}

// ------------------------------------------------------------ the asks

/// The ask that installs or updates shipped skills, or why none.
pub(crate) fn change_ask(change: &ShippedChange) -> Result<Ask, String> {
    if !change.update {
        if change.skills.is_empty() {
            return Err("Choose a skill to install".into());
        }
        if change.places.is_empty() {
            return Err("Choose where to install it".into());
        }
    }
    Ok(Ask::ChangeShippedSkills {
        skills: change.skills.clone(),
        places: change.places.clone(),
        update: change.update,
        force: false,
    })
}

pub(crate) fn search_ask(query: &str) -> Option<Ask> {
    let query = query.trim();
    (!query.is_empty()).then(|| Ask::SearchSkills {
        query: query.to_owned(),
    })
}

/// The ask that reads the repository the form names, or what is wrong with
/// the form.
pub(crate) fn resolve_ask(form: &ExternalSkillForm) -> Result<Ask, String> {
    let typed = page::Form {
        source: form.source.clone(),
        skill: form.skill.clone(),
        target: form.target.clone(),
        name: form.name.clone(),
    };
    if let Some(problem) = typed.problem() {
        return Err(problem.into());
    }
    Ok(Ask::ResolveExternalSkill {
        source: form.source.trim().to_owned(),
        skill: form.skill.clone().filter(|s| !s.is_empty()),
        reference: form.reference.clone().filter(|r| !r.trim().is_empty()),
        name: Some(form.name.trim().to_owned()).filter(|n| !n.is_empty()),
        target: form.target.clone(),
    })
}

impl SkillsState {
    pub(crate) fn finish_read(&mut self, reached: Reached) -> SkillsReadOutcome {
        match reached {
            Reached::Unsupported => unsupported(|why| SkillsReadOutcome::Unsupported { why }),
            Reached::Failed(why) | Reached::Lost(why) => SkillsReadOutcome::Failed { why },
            Reached::Answer(Answer::Skills(inventory)) => {
                let loaded = page_of(&inventory);
                self.inventory = Some(inventory);
                // What was held of the list before is out of date with it.
                self.proposals.clear();
                SkillsReadOutcome::Loaded { page: loaded }
            }
            Reached::Answer(other) => SkillsReadOutcome::Failed {
                why: unexpected(other),
            },
        }
    }

    pub(crate) fn finish_change(&mut self, reached: Reached) -> ShippedChangeOutcome {
        match reached {
            Reached::Answer(Answer::ShippedSkills { outcomes }) => {
                let done = self.shipped_done(outcomes.clone(), wrote(&outcomes));
                self.outcomes = outcomes;
                done
            }
            other => shipped_failure(other, false),
        }
    }

    fn shipped_done(
        &self,
        outcomes: Vec<tsumugi_model::skills::ShippedOutcome>,
        stale: bool,
    ) -> ShippedChangeOutcome {
        let inventory = self.inventory.as_ref();
        let titled = |id: &str| place_title(inventory, id);
        let results = outcomes
            .iter()
            .map(|o| ShippedResultView {
                skill: o.skill.clone(),
                place: o.place.clone(),
                place_title: titled(&o.place),
                status: status(o.status),
                failed: page::outcome_failed(o),
                line: match inventory {
                    Some(inventory) => page::outcome_line(o, inventory),
                    None => format!("{}: {}: {:?}", o.skill, o.place, o.status),
                },
                backup: o.backup.as_ref().map(|b| b.display().to_string()),
            })
            .collect();
        let left: Vec<LeftCopyView> = outcomes
            .iter()
            .filter(|o| o.status == Status::Left)
            .map(|o| LeftCopyView {
                skill: o.skill.clone(),
                place: o.place.clone(),
                place_title: titled(&o.place),
                reason: o.reason.clone(),
            })
            .collect();
        let replace_question = (!left.is_empty()).then(|| {
            format!(
                "{} not tsumugi's as they stand and were left alone. Replace {}? Each is moved to a backup first.",
                plural(left.len(), "copy is", "copies are"),
                if left.len() == 1 { "it" } else { "them" },
            )
        });
        ShippedChangeOutcome::Done {
            results,
            left,
            replace_question,
            list_stale: stale,
        }
    }

    /// The asks that replace the copies the user chose, which the last run
    /// left alone; one for each skill. A copy that run did not leave is
    /// refused.
    pub(crate) fn replace_asks(&self, chosen: &[LeftCopyRef]) -> Result<Vec<Ask>, String> {
        if chosen.is_empty() {
            return Err("Choose the copies to replace".into());
        }
        let mut left = Vec::new();
        for copy in chosen {
            let found = self.outcomes.iter().find(|o| {
                o.status == Status::Left && o.skill == copy.skill && o.place == copy.place
            });
            match found {
                Some(outcome) => left.push(outcome.clone()),
                None => {
                    return Err(format!(
                        "{} in {} was not left alone by the last run; install or update again",
                        copy.skill, copy.place
                    ));
                }
            }
        }
        Ok(page::force_asks(&left))
    }

    /// What replacing came to, from what each of its asks reached, in order;
    /// the last one reached is the one that stopped it, if any did.
    pub(crate) fn finish_replace(&mut self, reached: Vec<Reached>) -> ShippedChangeOutcome {
        let mut forced = Vec::new();
        let mut replaced = false;
        for reached in reached {
            match reached {
                Reached::Answer(Answer::ShippedSkills { outcomes }) => {
                    replaced |= wrote(&outcomes);
                    forced.extend(outcomes);
                }
                other => {
                    let stale = replaced;
                    return shipped_failure(other, stale);
                }
            }
        }
        let report = page::after_force(&self.outcomes, forced);
        let done = self.shipped_done(report.clone(), replaced);
        self.outcomes = report;
        done
    }

    pub(crate) fn finish_resolve(&mut self, reached: Reached) -> ExternalSkillOutcome {
        match reached {
            Reached::Unsupported => unsupported(|why| ExternalSkillOutcome::Unsupported { why }),
            Reached::Failed(why) | Reached::Lost(why) => ExternalSkillOutcome::Failed { why },
            Reached::Answer(Answer::ExternalSkill { skill }) => match *skill {
                ExternalSkill::Proposal { proposal } => {
                    let id = uuid::Uuid::new_v4().simple().to_string();
                    let view = self.proposal_view(&id, &proposal);
                    self.proposals.push((id, *proposal));
                    if self.proposals.len() > PROPOSALS_HELD {
                        self.proposals.remove(0);
                    }
                    ExternalSkillOutcome::Proposal { proposal: view }
                }
                ExternalSkill::Choose {
                    source,
                    commit,
                    candidates,
                } => ExternalSkillOutcome::Choose {
                    repository: source,
                    commit,
                    candidates: candidates
                        .into_iter()
                        .map(|c| SkillCandidateView {
                            pick: if c.path.is_empty() {
                                c.name.clone()
                            } else {
                                c.path.clone()
                            },
                            name: c.name,
                            path: c.path,
                        })
                        .collect(),
                },
            },
            Reached::Answer(other) => ExternalSkillOutcome::Failed {
                why: unexpected(other),
            },
        }
    }

    fn proposal_view(&self, id: &str, proposal: &SkillProposal) -> SkillProposalView {
        let name = proposal.token.name.clone();
        let can_install = page::can_confirm(proposal);
        let blocked = (!can_install).then(|| {
            if proposal
                .token
                .update
                .as_ref()
                .is_some_and(|u| u.previous == proposal.token.commit)
            {
                return "Up to date".into();
            }
            proposal.conflicts.iter().find(|c| c.blocking).map_or_else(
                || "Nothing can be installed here".into(),
                |c| c.message.clone(),
            )
        });
        let files = proposal.files.iter().map(file_view).collect();
        SkillProposalView {
            update_summary: page::update_summary(proposal),
            confirm_label: page::confirm_label(proposal).into(),
            proposal_id: id.to_owned(),
            name: name.clone(),
            description: proposal.description.clone(),
            skill_md: proposal.skill_md.clone(),
            confirmation: InstallConfirmation {
                title: if proposal.token.update.is_some() {
                    format!("Update {name}?")
                } else {
                    format!("Install {name}?")
                },
                repository: proposal.token.source.clone(),
                commit: proposal.token.commit.clone(),
                reference: proposal.reference.clone(),
                destination: place_title(self.inventory.as_ref(), &proposal.token.target),
                folder: proposal.folder.display().to_string(),
                files,
                total: page::size_label(proposal.total_bytes),
                conflicts: proposal
                    .conflicts
                    .iter()
                    .map(|c| SkillConflictView {
                        label: page::conflict_label(c.kind).into(),
                        message: c.message.clone(),
                        blocking: c.blocking,
                    })
                    .collect(),
            },
            can_install,
            blocked,
        }
    }

    /// The ask that installs the proposal `id` showed, once the user has
    /// confirmed it; only a proposal the core holds, that nothing blocks.
    pub(crate) fn install_ask(&self, id: &str, confirmed: bool) -> Result<Ask, String> {
        if !confirmed {
            return Err("Installing needs the user's confirmation".into());
        }
        let Some((_, proposal)) = self.proposals.iter().find(|(held, _)| held == id) else {
            return Err("That proposal is no longer held; read the skill again".into());
        };
        if !page::can_confirm(proposal) {
            return Err(proposal.conflicts.iter().find(|c| c.blocking).map_or_else(
                || "Nothing can be installed here".into(),
                |c| c.message.clone(),
            ));
        }
        Ok(Ask::InstallExternalSkill {
            token: proposal.token.clone(),
            confirmed: true,
        })
    }

    pub(crate) fn finish_install(&mut self, id: &str, reached: Reached) -> SkillInstallOutcome {
        match reached {
            Reached::Unsupported => unsupported(|why| SkillInstallOutcome::Unsupported { why }),
            Reached::Failed(why) => SkillInstallOutcome::Failed { why },
            Reached::Lost(why) => SkillInstallOutcome::Unknown {
                why,
                list_stale: true,
            },
            Reached::Answer(Answer::SkillInstalled(done)) => {
                self.proposals.retain(|(held, _)| held != id);
                let folder = done.folder.display().to_string();
                SkillInstallOutcome::Done {
                    notice: if let Some(path) = done.backup {
                        format!(
                            "Updated {folder}. Previous copy saved at {}",
                            path.display()
                        )
                    } else {
                        format!(
                            "Installed {} file{} ({}) into {folder}",
                            done.files,
                            if done.files == 1 { "" } else { "s" },
                            page::size_label(done.bytes)
                        )
                    },
                    folder,
                    files: done.files,
                    bytes: done.bytes,
                    list_stale: true,
                }
            }
            Reached::Answer(Answer::Unconfirmed { text }) => SkillInstallOutcome::Unknown {
                why: text,
                list_stale: true,
            },
            Reached::Answer(Answer::Failed { text }) => SkillInstallOutcome::Failed { why: text },
            Reached::Answer(_) => SkillInstallOutcome::Unknown {
                why: "The work machine did not confirm whether the skill was installed".into(),
                list_stale: true,
            },
        }
    }

    /// The ask that deletes a skill of the list the page shows.
    pub(crate) fn delete_ask(
        &self,
        place: &str,
        name: &str,
        confirmed: bool,
    ) -> Result<Ask, String> {
        if !confirmed {
            return Err("Deleting needs the user's confirmation".into());
        }
        let listed = self
            .inventory
            .as_ref()
            .is_some_and(|i| i.entries.iter().any(|e| e.place == place && e.name == name));
        if !listed {
            return Err("The list is out of date; read it again".into());
        }
        Ok(Ask::DeleteSkill {
            place: place.to_owned(),
            name: name.to_owned(),
        })
    }

    pub(crate) fn finish_delete(
        &mut self,
        place: &str,
        name: &str,
        reached: Reached,
    ) -> SkillDeleteOutcome {
        match reached {
            Reached::Unsupported => unsupported(|why| SkillDeleteOutcome::Unsupported { why }),
            Reached::Failed(why) => SkillDeleteOutcome::Failed { why },
            Reached::Lost(why) => SkillDeleteOutcome::Unknown {
                why,
                list_stale: true,
            },
            Reached::Answer(Answer::SkillDeleted(done)) => {
                if let Some(inventory) = self.inventory.as_mut() {
                    inventory
                        .entries
                        .retain(|e| !(e.place == place && e.name == name));
                }
                SkillDeleteOutcome::Done {
                    notice: page::deleted_notice(&done),
                    backup: done.backup.as_ref().map(|b| b.display().to_string()),
                    link: done.link,
                    list_stale: true,
                }
            }
            Reached::Answer(Answer::Unconfirmed { text }) => SkillDeleteOutcome::Unknown {
                why: text,
                list_stale: true,
            },
            Reached::Answer(Answer::Failed { text }) => SkillDeleteOutcome::Failed { why: text },
            Reached::Answer(_) => SkillDeleteOutcome::Unknown {
                why: "The work machine did not confirm whether the skill was deleted".into(),
                list_stale: true,
            },
        }
    }
}

/// A change of shipped skills that did not come to an answer of outcomes.
/// `partly` says that an earlier step of the same request was made.
fn shipped_failure(reached: Reached, partly: bool) -> ShippedChangeOutcome {
    match reached {
        Reached::Unsupported => unsupported(|why| ShippedChangeOutcome::Unsupported { why }),
        Reached::Failed(why) if partly => ShippedChangeOutcome::Unknown {
            why: format!("Part of it was made: {why}"),
            list_stale: true,
        },
        Reached::Failed(why) => ShippedChangeOutcome::Failed { why },
        Reached::Lost(why) => ShippedChangeOutcome::Unknown {
            why,
            list_stale: true,
        },
        Reached::Answer(Answer::Failed { text }) if !partly => {
            ShippedChangeOutcome::Failed { why: text }
        }
        Reached::Answer(Answer::Failed { text }) => ShippedChangeOutcome::Unknown {
            why: format!("Part of it was made: {text}"),
            list_stale: true,
        },
        Reached::Answer(Answer::Unconfirmed { text }) => ShippedChangeOutcome::Unknown {
            why: text,
            list_stale: true,
        },
        Reached::Answer(_) => ShippedChangeOutcome::Unknown {
            why: "The work machine did not confirm what was done".into(),
            list_stale: true,
        },
    }
}

fn file_view(file: &ProposedFile) -> ProposedFileView {
    ProposedFileView {
        path: file.path.clone(),
        bytes: file.bytes,
        size: page::size_label(file.bytes),
        line: page::file_line(file),
        executable: file.executable,
        generated: file.generated,
    }
}

fn plural(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

pub(crate) fn finish_preview(reached: Reached) -> SkillPreviewOutcome {
    match reached {
        Reached::Unsupported => unsupported(|why| SkillPreviewOutcome::Unsupported { why }),
        Reached::Failed(why) | Reached::Lost(why) => SkillPreviewOutcome::Failed { why },
        Reached::Answer(Answer::SkillPreview(preview)) => SkillPreviewOutcome::Loaded {
            notice: preview.truncated.then(|| {
                format!(
                    "Only the start is shown; the file is {}.",
                    page::size_label(preview.bytes)
                )
            }),
            text: preview.text,
            truncated: preview.truncated,
            bytes: preview.bytes,
        },
        Reached::Answer(other) => SkillPreviewOutcome::Failed {
            why: unexpected(other),
        },
    }
}

pub(crate) fn finish_search(reached: Reached) -> SkillSearchOutcome {
    match reached {
        Reached::Unsupported => unsupported(|why| SkillSearchOutcome::Unsupported { why }),
        Reached::Failed(why) | Reached::Lost(why) => SkillSearchOutcome::Failed { why },
        Reached::Answer(Answer::SkillSearch { results }) => SkillSearchOutcome::Found {
            hits: results
                .into_iter()
                .map(|hit| SkillHitView {
                    unfetchable: (!hit.fetchable).then(|| {
                        format!(
                            "{} is not on GitHub, so tsumugi cannot fetch it",
                            hit.source
                        )
                    }),
                    name: hit.name,
                    source: hit.source,
                    installs: hit.installs,
                    fetchable: hit.fetchable,
                })
                .collect(),
        },
        Reached::Answer(other) => SkillSearchOutcome::Failed {
            why: unexpected(other),
        },
    }
}

#[cfg(test)]
mod tests;
