//! The Skills page of the Settings window: how the skills of a work machine
//! are narrowed and grouped, what its words say, and the steps of adding a
//! skill other people published, up to the confirmation that alone installs
//! it. The window draws these and sends the asks they make.

use tsumugi_model::skills::{
    Action, ConflictKind, ExternalSkill, Origin, PlaceKind, ProposedFile, ShippedOutcome,
    SkillCandidate, SkillDeleted, SkillEntry, SkillInstalled, SkillInventory, SkillPlace,
    SkillProposal, SkillSearchResult, Standing, Status,
};
use tsumugi_protocol::{Answer, Ask, SKILLS};

use crate::host::Link;

/// Whether the work host answers the skills asks: it negotiated protocol 62.
/// The window advertises every version it speaks, so a host that negotiated
/// it advertised it too.
pub fn supported(link: Option<&Link>) -> bool {
    matches!(link, Some(Link::Ready { version }) if *version >= SKILLS)
}

pub fn updates_supported(link: Option<&Link>) -> bool {
    matches!(link, Some(Link::Ready { version }) if *version >= tsumugi_protocol::SKILL_UPDATES)
}

pub fn update_summary(proposal: &SkillProposal) -> Option<String> {
    let update = proposal.token.update.as_ref()?;
    let mut lines = vec![format!("Installed commit: {}", update.previous)];
    if update.previous == proposal.token.commit {
        lines.push("Up to date".into());
    } else {
        lines.push("The previous copy will be backed up.".into());
    }
    if update.edited {
        lines.push("Local changes detected or the installed copy could not be verified.".into());
    }
    if update.changes.is_empty() {
        lines.push("No file changes".into());
    } else {
        lines.extend(update.changes.iter().cloned());
    }
    Some(lines.join("\n"))
}

pub fn confirm_label(proposal: &SkillProposal) -> &'static str {
    match proposal.token.update.as_deref() {
        None => "Install",
        Some(u) if u.previous == proposal.token.commit => "Up to date",
        Some(u) if u.edited => "Replace local edits",
        Some(_) => "Update",
    }
}

/// What to say of an answer that is not the one an ask waited for.
fn unexpected(answer: Answer) -> String {
    match answer {
        Answer::Failed { text } => text,
        other => format!("the work host answered {other:?}"),
    }
}

/// Which skills the list shows by where they came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OriginFilter {
    #[default]
    All,
    Shipped,
    /// A shipped skill that was changed.
    Edited,
    External,
    Link,
    Local,
}

impl OriginFilter {
    pub const EVERY: [OriginFilter; 6] = [
        Self::All,
        Self::Shipped,
        Self::Edited,
        Self::External,
        Self::Link,
        Self::Local,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All origins",
            Self::Shipped => "Shipped",
            Self::Edited => "Shipped, changed",
            Self::External => "From a repository",
            Self::Link => "Links",
            Self::Local => "Your own",
        }
    }

    /// What a choice of the filter is told by.
    pub fn key(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Shipped => "shipped",
            Self::Edited => "edited",
            Self::External => "external",
            Self::Link => "link",
            Self::Local => "local",
        }
    }

    pub fn from_key(key: &str) -> Self {
        Self::EVERY
            .into_iter()
            .find(|f| f.key() == key)
            .unwrap_or_default()
    }

    pub fn matches(self, origin: &Origin) -> bool {
        match self {
            Self::All => true,
            Self::Shipped => matches!(origin, Origin::Shipped { .. }),
            Self::Edited => matches!(origin, Origin::EditedShipped),
            Self::External => matches!(origin, Origin::External { .. }),
            Self::Link => matches!(origin, Origin::Link { .. }),
            Self::Local => matches!(origin, Origin::Local),
        }
    }
}

/// What narrows the list: all of it must hold.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Filter {
    pub origin: OriginFilter,
    /// [`SkillPlace::id`] of the one place shown.
    pub place: Option<String>,
    /// Words, each of which is in the name or the description.
    pub words: String,
}

impl Filter {
    pub fn keeps(&self, entry: &SkillEntry) -> bool {
        self.origin.matches(&entry.origin)
            && self.place.as_ref().is_none_or(|p| *p == entry.place)
            && {
                let name = entry.name.to_lowercase();
                let description = entry.description.to_lowercase();
                self.words
                    .split_whitespace()
                    .map(str::to_lowercase)
                    .all(|w| name.contains(&w) || description.contains(&w))
            }
    }

    /// Whether anything narrows the list.
    pub fn narrows(&self) -> bool {
        self.origin != OriginFilter::All || self.place.is_some() || !self.words.trim().is_empty()
    }
}

/// The skills of one place that the filter keeps.
#[derive(Debug, PartialEq)]
pub struct Group<'a> {
    pub place: &'a SkillPlace,
    pub entries: Vec<&'a SkillEntry>,
}

/// The skills the filter keeps, by place in the order the places are listed,
/// and in a place as the host sorted them. A place with none shown is left
/// out.
pub fn grouped<'a>(inventory: &'a SkillInventory, filter: &Filter) -> Vec<Group<'a>> {
    inventory
        .places
        .iter()
        .filter_map(|place| {
            let entries: Vec<&SkillEntry> = inventory
                .entries
                .iter()
                .filter(|e| e.place == place.id && filter.keeps(e))
                .collect();
            (!entries.is_empty()).then_some(Group { place, entries })
        })
        .collect()
}

/// The place `id` names.
pub fn place_of<'a>(inventory: &'a SkillInventory, id: &str) -> Option<&'a SkillPlace> {
    inventory.places.iter().find(|p| p.id == id)
}

/// What a place is called where it is chosen among others.
pub fn place_label(place: &SkillPlace) -> String {
    let kind = match place.kind {
        PlaceKind::Profile => "profile",
        PlaceKind::Common => "common",
        PlaceKind::Repository => "repository",
        PlaceKind::Bot => "bot",
    };
    format!("{} ({kind})", place.label)
}

/// Where a skill added without choosing goes: the first folder that is
/// there, else the first place.
pub fn default_target(inventory: &SkillInventory) -> Option<&SkillPlace> {
    inventory
        .places
        .iter()
        .find(|p| p.exists)
        .or(inventory.places.first())
}

/// Where a skill came from, in words.
pub fn origin_label(origin: &Origin) -> String {
    match origin {
        Origin::Shipped { .. } => "Shipped".into(),
        Origin::EditedShipped => "Shipped, changed".into(),
        Origin::External { source, .. } => format!("From {source}"),
        Origin::Link { broken: true, .. } => "Broken link".into(),
        Origin::Link { .. } => "Link".into(),
        Origin::Local => "Your own".into(),
    }
}

/// What styles a skill's badge: one word for each kind of origin.
pub fn origin_kind(origin: &Origin) -> &'static str {
    match origin {
        Origin::Shipped { .. } => "shipped",
        Origin::EditedShipped => "edited",
        Origin::External { .. } => "external",
        Origin::Link { broken: true, .. } => "broken",
        Origin::Link { .. } => "link",
        Origin::Local => "local",
    }
}

/// The rest of what is known of where a skill came from.
pub fn origin_detail(origin: &Origin) -> Option<String> {
    match origin {
        Origin::External {
            source,
            manager,
            commit,
        } => Some(match commit {
            Some(commit) => format!("Installed from {source} at {commit} by {manager}."),
            None => format!("Installed from {source} by {manager}."),
        }),
        Origin::Link { target, broken } => Some(format!(
            "A link to {}{}.",
            target.display(),
            if *broken { ", which is not there" } else { "" }
        )),
        Origin::Shipped { standing } => Some(format!(
            "The copy tsumugi ships{}.",
            match standing {
                Standing::Released => ", from an earlier version",
                _ => "",
            }
        )),
        Origin::EditedShipped => Some("A copy of a shipped skill that was changed.".into()),
        Origin::Local => None,
    }
}

/// How a shipped skill stands in a place, in words.
pub fn standing_label(standing: Standing) -> &'static str {
    match standing {
        Standing::Absent => "Not installed",
        Standing::Current => "Current",
        Standing::Released => "Older version",
        Standing::Edited => "Changed",
        Standing::Other => "Another skill's folder",
    }
}

/// What deleting `entry` does, which the question before it says.
pub fn delete_consequence(entry: &SkillEntry) -> String {
    match &entry.origin {
        Origin::Link { target, .. } => format!(
            "Only the link is removed; {} it points to is left as it is.",
            if target.as_os_str().is_empty() {
                "what".to_string()
            } else {
                target.display().to_string()
            }
        ),
        Origin::Shipped { .. } => {
            "Tsumugi's own copy is removed; installing it again brings it back.".into()
        }
        _ => "It is moved to a backup first, whose place is told afterwards.".into(),
    }
}

/// A size as a person reads it.
pub fn size_label(bytes: u64) -> String {
    const KIB: u64 = 1024;
    match bytes {
        b if b < KIB => format!("{b} B"),
        b if b < KIB * KIB => format!("{:.1} KiB", b as f64 / KIB as f64),
        b => format!("{:.1} MiB", b as f64 / (KIB * KIB) as f64),
    }
}

/// A file of a proposal as one line: its path, its size, and what is special
/// of it.
pub fn file_line(file: &ProposedFile) -> String {
    let mut line = format!("{}  {}", file.path, size_label(file.bytes));
    if file.executable {
        line.push_str("  executable");
    }
    if file.generated {
        line.push_str("  written by tsumugi");
    }
    line
}

/// The ask that installs the shipped skill `skill` into `places`; none when
/// no place is chosen, which the host would read as every one.
pub fn install_ask(skill: &str, places: &[String]) -> Option<Ask> {
    (!places.is_empty()).then(|| Ask::ChangeShippedSkills {
        skills: vec![skill.to_string()],
        places: places.to_vec(),
        update: false,
        force: false,
    })
}

/// The ask that brings every shipped skill that is already in a place up to
/// date, changing no copy that is not tsumugi's.
pub fn update_all_ask() -> Ask {
    Ask::ChangeShippedSkills {
        skills: Vec::new(),
        places: Vec::new(),
        update: true,
        force: false,
    }
}

/// What an outcome says, as one line.
pub fn outcome_line(outcome: &ShippedOutcome, inventory: &SkillInventory) -> String {
    let place = place_of(inventory, &outcome.place).map_or(outcome.place.clone(), place_label);
    let what = match outcome.status {
        Status::Applied => match outcome.action {
            Action::Write => "installed",
            Action::Replace => "replaced",
            _ => "updated",
        },
        Status::Unchanged => "already current",
        Status::Left => "left alone",
        Status::Changed => "changed meanwhile, nothing written",
        Status::Failed => "failed",
    };
    let mut line = format!("{}: {place}: {what}", outcome.skill);
    if let Some(why) = outcome.error.as_ref().or(outcome.reason.as_ref()) {
        line.push_str(" — ");
        line.push_str(why);
    }
    if let Some(backup) = &outcome.backup {
        line.push_str(&format!(
            " (the copy that was there is in {})",
            backup.display()
        ));
    }
    line
}

/// Whether an outcome went wrong, for the colour it is shown in.
pub fn outcome_failed(outcome: &ShippedOutcome) -> bool {
    matches!(outcome.status, Status::Failed | Status::Changed)
}

/// The asks that replace the copies a run left alone, one for each skill
/// with its places, each with `force`: they go only after the user confirmed
/// that the copy is moved to a backup first.
pub fn force_asks(outcomes: &[ShippedOutcome]) -> Vec<Ask> {
    let mut by_skill: Vec<(String, Vec<String>)> = Vec::new();
    for o in outcomes.iter().filter(|o| o.status == Status::Left) {
        match by_skill.iter_mut().find(|(skill, _)| *skill == o.skill) {
            Some((_, places)) => {
                if !places.contains(&o.place) {
                    places.push(o.place.clone());
                }
            }
            None => by_skill.push((o.skill.clone(), vec![o.place.clone()])),
        }
    }
    by_skill
        .into_iter()
        .map(|(skill, places)| Ask::ChangeShippedSkills {
            skills: vec![skill],
            places,
            update: false,
            force: true,
        })
        .collect()
}

/// What a delete did, told once it is done.
pub fn deleted_notice(done: &SkillDeleted) -> String {
    let path = done.path.display();
    match (&done.backup, done.link) {
        (_, true) => format!("Removed the link {path}; what it pointed to was left as it was."),
        (Some(backup), false) => format!("Deleted {path}; a copy is kept in {}.", backup.display()),
        (None, false) => format!("Deleted {path}."),
    }
}

/// The report of a run once the copies it left alone were replaced: what
/// the first run reported, with the pairs of skill and place the second
/// touched told as the second told them.
pub fn after_force(
    previous: &[ShippedOutcome],
    forced: Vec<ShippedOutcome>,
) -> Vec<ShippedOutcome> {
    let mut report: Vec<ShippedOutcome> = previous
        .iter()
        .filter(|p| {
            !forced
                .iter()
                .any(|f| f.skill == p.skill && f.place == p.place)
        })
        .cloned()
        .collect();
    report.extend(forced);
    report
}

/// What is typed to name a skill to add.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Form {
    /// `owner/repo`, with a folder or `@skill`, or an address.
    pub source: String,
    /// The skill among several in the repository.
    pub skill: Option<String>,
    /// [`SkillPlace::id`] it goes to.
    pub target: String,
    /// The folder's name when it is not the skill's own.
    pub name: String,
}

impl Form {
    /// What is wrong with the form, if anything.
    pub fn problem(&self) -> Option<&'static str> {
        if self.source.trim().is_empty() {
            Some("Name a skill: owner/repo, or the address of a GitHub repository")
        } else if self.target.is_empty() {
            Some("Choose where the skill goes")
        } else {
            None
        }
    }

    fn ask(&self) -> Ask {
        Ask::ResolveExternalSkill {
            source: self.source.trim().to_string(),
            skill: self.skill.clone().filter(|s| !s.is_empty()),
            reference: None,
            name: Some(self.name.trim().to_string()).filter(|n| !n.is_empty()),
            target: self.target.clone(),
        }
    }

    /// Take the skill a search found, which only one tsumugi can fetch is.
    pub fn pick(&mut self, result: &SkillSearchResult) -> Result<(), String> {
        if !result.fetchable {
            return Err(format!(
                "{} is not on GitHub, so tsumugi cannot fetch it",
                result.source
            ));
        }
        self.source = result.source.clone();
        self.skill = Some(result.name.clone());
        Ok(())
    }
}

/// The step of adding a skill other people published. Nothing is written
/// until [`Add::confirm`] is taken from the confirmation.
#[derive(Debug, Clone, PartialEq)]
pub enum Add {
    /// Naming the skill and where it goes.
    Naming {
        form: Form,
        error: Option<String>,
    },
    /// The repository is being read.
    Resolving {
        form: Form,
    },
    /// The repository holds several skills.
    Choosing {
        form: Form,
        source: String,
        commit: String,
        candidates: Vec<SkillCandidate>,
    },
    /// What installing would do, shown to confirm.
    Reviewing {
        form: Form,
        proposal: Box<SkillProposal>,
        error: Option<String>,
    },
    /// The confirmed install is under way.
    Installing {
        form: Form,
        proposal: Box<SkillProposal>,
    },
    Installed(SkillInstalled),
}

impl Add {
    pub fn start(target: String) -> Self {
        Self::Naming {
            form: Form {
                target,
                ..Form::default()
            },
            error: None,
        }
    }

    /// Whether an ask is in flight, so nothing else can be done.
    pub fn busy(&self) -> bool {
        matches!(self, Self::Resolving { .. } | Self::Installing { .. })
    }

    /// Read the repository the form names.
    pub fn resolve(self) -> (Self, Option<Ask>) {
        match self {
            Self::Naming { form, .. } => match form.problem() {
                Some(problem) => (
                    Self::Naming {
                        form,
                        error: Some(problem.into()),
                    },
                    None,
                ),
                None => {
                    let ask = form.ask();
                    (Self::Resolving { form }, Some(ask))
                }
            },
            other => (other, None),
        }
    }

    /// Take `candidate`, of those the repository holds, and read it.
    pub fn choose(self, candidate: &SkillCandidate) -> (Self, Option<Ask>) {
        match self {
            Self::Choosing { mut form, .. } => {
                // A skill at the repository's root has no folder to name it by.
                form.skill = Some(if candidate.path.is_empty() {
                    candidate.name.clone()
                } else {
                    candidate.path.clone()
                });
                let ask = form.ask();
                (Self::Resolving { form }, Some(ask))
            }
            other => (other, None),
        }
    }

    /// What reading the repository answered.
    pub fn resolved(self, answer: Answer) -> Self {
        let Self::Resolving { form } = self else {
            return self;
        };
        match answer {
            Answer::ExternalSkill { skill } => match *skill {
                ExternalSkill::Proposal { proposal } => Self::Reviewing {
                    form,
                    proposal,
                    error: None,
                },
                ExternalSkill::Choose {
                    source,
                    commit,
                    candidates,
                } => Self::Choosing {
                    form,
                    source,
                    commit,
                    candidates,
                },
            },
            other => Self::Naming {
                form,
                error: Some(unexpected(other)),
            },
        }
    }

    /// Install what the confirmation showed; only a proposal nothing blocks
    /// is, and only once.
    pub fn confirm(self) -> (Self, Option<Ask>) {
        match self {
            Self::Reviewing { form, proposal, .. } if can_confirm(&proposal) => {
                let ask = Ask::InstallExternalSkill {
                    token: proposal.token.clone(),
                    confirmed: true,
                };
                (Self::Installing { form, proposal }, Some(ask))
            }
            other => (other, None),
        }
    }

    /// What installing answered.
    pub fn installed(self, answer: Answer) -> Self {
        let Self::Installing { form, proposal } = self else {
            return self;
        };
        match answer {
            Answer::SkillInstalled(done) => Self::Installed(done),
            other => Self::Reviewing {
                form,
                proposal,
                error: Some(unexpected(other)),
            },
        }
    }

    /// One step back, or `None` where there is none: the flow is left. Not
    /// while an ask is in flight.
    pub fn back(self) -> Option<Self> {
        match self {
            Self::Resolving { .. } | Self::Installing { .. } => Some(self),
            Self::Naming { .. } | Self::Installed(_) => None,
            Self::Choosing { form, .. } | Self::Reviewing { form, .. } => Some(Self::Naming {
                form: Form {
                    skill: None,
                    ..form
                },
                error: None,
            }),
        }
    }
}

/// Whether nothing stands in the way of installing `proposal`.
pub fn can_confirm(proposal: &SkillProposal) -> bool {
    proposal.installable && !proposal.conflicts.iter().any(|c| c.blocking)
}

/// What a conflict is, in a word, for those the confirmation lists.
pub fn conflict_label(kind: ConflictKind) -> &'static str {
    match kind {
        ConflictKind::TargetExists => "Already there",
        ConflictKind::SymlinkAtTarget => "A link is there",
        ConflictKind::SymlinkOnPath => "A link on the way",
        ConflictKind::PlaceIsLink => "The skills folder is a link",
        ConflictKind::ManagedElsewhere => "Managed by another tool",
        ConflictKind::LeftOut => "Left out",
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use tsumugi_model::skills::{Conflict, ProposalToken};
    use tsumugi_protocol::Version;

    use super::*;

    fn place(id: &str, kind: PlaceKind) -> SkillPlace {
        SkillPlace {
            id: id.into(),
            kind,
            label: id.into(),
            folder: format!("/{id}").into(),
            exists: true,
            profiles: Vec::new(),
        }
    }

    fn entry(place: &str, name: &str, description: &str, origin: Origin) -> SkillEntry {
        SkillEntry {
            place: place.into(),
            name: name.into(),
            description: description.into(),
            path: format!("/{place}/{name}").into(),
            origin,
            updatable: false,
            note: None,
        }
    }

    fn inventory() -> SkillInventory {
        SkillInventory {
            places: vec![
                place("claude", PlaceKind::Profile),
                place("common", PlaceKind::Common),
                place("empty", PlaceKind::Bot),
            ],
            entries: vec![
                entry(
                    "claude",
                    "start-session",
                    "Open a session beside the user's",
                    Origin::Shipped {
                        standing: Standing::Current,
                    },
                ),
                entry(
                    "claude",
                    "pdf",
                    "Read and write PDF files",
                    Origin::External {
                        source: "acme/skills".into(),
                        manager: "tsumugi".into(),
                        commit: Some("abc".into()),
                    },
                ),
                entry(
                    "common",
                    "pdf",
                    "A link to a checkout",
                    Origin::Link {
                        target: "/dotfiles/pdf".into(),
                        broken: false,
                    },
                ),
                entry("common", "notes", "My own notes", Origin::Local),
            ],
            shipped: Vec::new(),
        }
    }

    fn names(groups: &[Group<'_>]) -> Vec<(String, Vec<String>)> {
        groups
            .iter()
            .map(|g| {
                (
                    g.place.id.clone(),
                    g.entries.iter().map(|e| e.name.clone()).collect(),
                )
            })
            .collect()
    }

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn the_skills_of_the_list_narrow_by_origin_by_place_and_by_words_of_the_name_or_description() {
        let inv = inventory();
        let all = grouped(&inv, &Filter::default());
        assert_eq!(
            names(&all),
            [
                ("claude".into(), strings(&["start-session", "pdf"])),
                ("common".into(), strings(&["pdf", "notes"])),
            ]
        );
        let by = |origin| {
            names(&grouped(
                &inv,
                &Filter {
                    origin,
                    ..Filter::default()
                },
            ))
        };
        assert_eq!(
            by(OriginFilter::External),
            [("claude".into(), strings(&["pdf"]))]
        );
        assert_eq!(
            by(OriginFilter::Link),
            [("common".into(), strings(&["pdf"]))]
        );
        assert_eq!(
            by(OriginFilter::Local),
            [("common".into(), strings(&["notes"]))]
        );
        assert!(by(OriginFilter::Edited).is_empty());
        let one_place = Filter {
            place: Some("common".into()),
            ..Filter::default()
        };
        assert_eq!(
            names(&grouped(&inv, &one_place)),
            [("common".into(), strings(&["pdf", "notes"]))]
        );
        // Every word is in the name or the description, whatever its case.
        let words = |w: &str| {
            names(&grouped(
                &inv,
                &Filter {
                    words: w.into(),
                    ..Filter::default()
                },
            ))
        };
        assert_eq!(words("PDF write"), [("claude".into(), strings(&["pdf"]))]);
        assert_eq!(
            words("  beside "),
            [("claude".into(), strings(&["start-session"]))]
        );
        assert!(words("pdf nothing").is_empty());
        // Together.
        let together = Filter {
            origin: OriginFilter::Link,
            place: Some("common".into()),
            words: "checkout".into(),
        };
        assert_eq!(names(&grouped(&inv, &together)).len(), 1);
        assert!(
            grouped(
                &inv,
                &Filter {
                    place: Some("claude".into()),
                    ..together
                }
            )
            .is_empty()
        );
    }

    #[test]
    fn the_entries_are_grouped_by_place_in_the_order_the_places_are_listed() {
        let mut inv = inventory();
        inv.places.reverse();
        let order: Vec<_> = grouped(&inv, &Filter::default())
            .iter()
            .map(|g| g.place.id.clone())
            .collect();
        assert_eq!(order, ["common", "claude"]);
    }

    #[test]
    fn a_filter_that_changes_nothing_does_not_narrow() {
        assert!(!Filter::default().narrows());
        let blank = Filter {
            words: "  ".into(),
            ..Filter::default()
        };
        assert!(!blank.narrows());
        let words = Filter {
            words: "pdf".into(),
            ..Filter::default()
        };
        assert!(words.narrows());
        let place = Filter {
            place: Some("x".into()),
            ..Filter::default()
        };
        assert!(place.narrows());
    }

    #[test]
    fn every_origin_and_standing_is_named_in_words_and_a_link_says_whether_it_is_broken() {
        for (origin, label, kind) in [
            (
                Origin::Shipped {
                    standing: Standing::Current,
                },
                "Shipped",
                "shipped",
            ),
            (Origin::EditedShipped, "Shipped, changed", "edited"),
            (
                Origin::External {
                    source: "o/r".into(),
                    manager: "skills".into(),
                    commit: None,
                },
                "From o/r",
                "external",
            ),
            (Origin::Local, "Your own", "local"),
        ] {
            assert_eq!(origin_label(&origin), label);
            assert_eq!(origin_kind(&origin), kind);
        }
        let link = |broken| Origin::Link {
            target: "/t".into(),
            broken,
        };
        assert_eq!(origin_label(&link(false)), "Link");
        assert_eq!(origin_label(&link(true)), "Broken link");
        assert_eq!(origin_detail(&link(false)).unwrap(), "A link to /t.");
        assert!(origin_detail(&link(true)).unwrap().contains("not there"));
        let external = Origin::External {
            source: "o/r".into(),
            manager: "tsumugi".into(),
            commit: Some("abc".into()),
        };
        assert_eq!(
            origin_detail(&external).unwrap(),
            "Installed from o/r at abc by tsumugi."
        );
        let mut standings: Vec<_> = [
            Standing::Absent,
            Standing::Current,
            Standing::Released,
            Standing::Edited,
            Standing::Other,
        ]
        .map(standing_label)
        .into();
        standings.sort_unstable();
        standings.dedup();
        assert_eq!(standings.len(), 5);
        for f in OriginFilter::EVERY {
            assert_eq!(OriginFilter::from_key(f.key()), f);
        }
    }

    #[test]
    fn a_work_host_older_than_protocol_62_is_told_to_update_and_a_newer_one_is_not() {
        let ready = |version| Link::Ready { version };
        assert!(supported(Some(&ready(SKILLS))));
        assert!(supported(Some(&ready(Version(SKILLS.0 + 1)))));
        assert!(!supported(Some(&ready(Version(SKILLS.0 - 1)))));
        assert!(!supported(Some(&Link::Opening)));
        assert!(!supported(Some(&Link::Refused { versions: vec![] })));
        assert!(!supported(None));
    }

    #[test]
    fn deleting_says_a_link_alone_is_removed_and_a_copy_is_moved_to_a_backup() {
        let inv = inventory();
        let said = |i: usize| delete_consequence(&inv.entries[i]);
        assert!(said(2).starts_with("Only the link is removed"));
        assert!(said(2).contains("/dotfiles/pdf"));
        assert!(said(3).contains("moved to a backup"));
        assert!(said(1).contains("moved to a backup"));
        assert!(said(0).contains("installing it again brings it back"));
    }

    fn file(path: &str, bytes: u64) -> ProposedFile {
        ProposedFile {
            path: path.into(),
            bytes,
            executable: false,
            generated: false,
        }
    }

    fn proposal(conflicts: Vec<Conflict>) -> SkillProposal {
        SkillProposal {
            token: ProposalToken {
                update: None,
                source: "acme/skills".into(),
                commit: "c".repeat(40),
                path: "pdf".into(),
                name: "pdf".into(),
                target: "claude".into(),
                digest: "d".into(),
            },
            reference: None,
            description: "PDF".into(),
            folder: "/claude/pdf".into(),
            skill_md: "# PDF".into(),
            files: vec![file("SKILL.md", 5)],
            total_bytes: 5,
            installable: !conflicts.iter().any(|c| c.blocking),
            conflicts,
        }
    }

    fn conflict(kind: ConflictKind, blocking: bool) -> Conflict {
        Conflict {
            kind,
            blocking,
            message: "m".into(),
        }
    }

    fn proposed(p: SkillProposal) -> Answer {
        Answer::ExternalSkill {
            skill: Box::new(ExternalSkill::Proposal {
                proposal: Box::new(p),
            }),
        }
    }

    fn named(source: &str) -> Add {
        match Add::start("claude".into()) {
            Add::Naming { mut form, error } => {
                form.source = source.into();
                Add::Naming { form, error }
            }
            other => other,
        }
    }

    #[test]
    fn adding_a_skill_goes_from_naming_it_through_choosing_among_several_to_a_confirmation_and_back_out_of_any_step()
     {
        // Nothing named, nothing asked.
        let (flow, ask) = Add::start("claude".into()).resolve();
        assert!(ask.is_none());
        assert!(matches!(&flow, Add::Naming { error: Some(_), .. }));
        // No place chosen.
        let unplaced = Add::Naming {
            form: Form {
                source: "a/b".into(),
                ..Form::default()
            },
            error: None,
        };
        let (flow, ask) = unplaced.resolve();
        assert!(ask.is_none() && matches!(flow, Add::Naming { error: Some(_), .. }));

        let (flow, ask) = named("  acme/skills  ").resolve();
        assert_eq!(
            ask,
            Some(Ask::ResolveExternalSkill {
                source: "acme/skills".into(),
                skill: None,
                reference: None,
                name: None,
                target: "claude".into(),
            })
        );
        assert!(flow.busy());
        // Not while reading: back keeps the flow where it is.
        assert!(matches!(flow.clone().back(), Some(Add::Resolving { .. })));

        let several = Answer::ExternalSkill {
            skill: Box::new(ExternalSkill::Choose {
                source: "acme/skills".into(),
                commit: "c".repeat(40),
                candidates: vec![
                    SkillCandidate {
                        path: "skills/pdf".into(),
                        name: "pdf".into(),
                    },
                    SkillCandidate {
                        path: String::new(),
                        name: "root".into(),
                    },
                ],
            }),
        };
        let flow = flow.resolved(several);
        let Add::Choosing { candidates, .. } = &flow else {
            panic!("{flow:?}")
        };
        let (second, root) = (candidates[0].clone(), candidates[1].clone());
        // The folder picks one, the name does where there is no folder.
        let (reading, ask) = flow.clone().choose(&second);
        assert!(matches!(
            ask,
            Some(Ask::ResolveExternalSkill { skill: Some(s), .. }) if s == "skills/pdf"
        ));
        assert!(reading.busy());
        let (_, ask) = flow.clone().choose(&root);
        assert!(matches!(
            ask,
            Some(Ask::ResolveExternalSkill { skill: Some(s), .. }) if s == "root"
        ));

        let flow = reading.resolved(proposed(proposal(Vec::new())));
        assert!(matches!(&flow, Add::Reviewing { error: None, .. }));
        // Back from the confirmation names the skill again, forgetting the choice.
        let Some(Add::Naming { form, error: None }) = flow.clone().back() else {
            panic!()
        };
        // What was typed is kept as it was typed.
        assert_eq!(form.source, "  acme/skills  ");
        assert_eq!(form.skill, None);
        // And out of the flow from naming.
        assert_eq!(Add::start("x".into()).back(), None);
        // A read that failed returns to naming with what the host said.
        let (reading, _) = named("nope").resolve();
        let flow = reading.resolved(Answer::Failed {
            text: "Only GitHub repositories can be fetched".into(),
        });
        assert!(matches!(
            flow,
            Add::Naming { error: Some(e), .. } if e.contains("GitHub")
        ));
    }

    #[test]
    fn a_proposal_with_a_blocking_conflict_cannot_be_confirmed_and_one_with_only_a_warning_can() {
        let blocked = proposal(vec![conflict(ConflictKind::TargetExists, true)]);
        let warned = proposal(vec![conflict(ConflictKind::PlaceIsLink, false)]);
        assert!(!can_confirm(&blocked));
        assert!(can_confirm(&warned));
        assert!(can_confirm(&proposal(Vec::new())));
        // Whatever the host says of `installable`, a blocking conflict blocks.
        let mut lying = proposal(vec![conflict(ConflictKind::SymlinkAtTarget, true)]);
        lying.installable = true;
        assert!(!can_confirm(&lying));

        let (reading, _) = named("acme/skills").resolve();
        let flow = reading.resolved(proposed(blocked));
        let (flow, ask) = flow.confirm();
        assert!(ask.is_none());
        assert!(matches!(flow, Add::Reviewing { .. }));

        let (reading, _) = named("acme/skills").resolve();
        let flow = reading.resolved(proposed(warned.clone()));
        let (flow, ask) = flow.confirm();
        assert_eq!(
            ask,
            Some(Ask::InstallExternalSkill {
                token: warned.token,
                confirmed: true,
            })
        );
        assert!(flow.busy());
    }

    #[test]
    fn a_confirmation_is_not_sent_twice_and_a_failed_install_returns_to_it_with_the_reason() {
        let (reading, _) = named("acme/skills").resolve();
        let flow = reading.resolved(proposed(proposal(Vec::new())));
        let (installing, first) = flow.confirm();
        assert!(first.is_some());
        let (installing, second) = installing.confirm();
        assert!(second.is_none());
        let flow = installing.installed(Answer::Failed {
            text: "The skill changed since it was shown".into(),
        });
        let Add::Reviewing {
            error: Some(error), ..
        } = &flow
        else {
            panic!("{flow:?}")
        };
        assert!(error.contains("changed"));
        // It can be confirmed again once it is shown again.
        let (installing, again) = flow.confirm();
        assert!(again.is_some());
        let done = SkillInstalled {
            backup: None,
            folder: "/claude/pdf".into(),
            files: 1,
            bytes: 5,
        };
        let flow = installing.installed(Answer::SkillInstalled(done.clone()));
        assert_eq!(flow, Add::Installed(done));
        // A late answer changes nothing.
        assert_eq!(flow.clone().resolved(Answer::Done), flow);
        assert_eq!(flow.clone().installed(Answer::Done), flow);
    }

    #[test]
    fn the_confirmation_lists_the_files_with_their_sizes() {
        assert_eq!(file_line(&file("SKILL.md", 5)), "SKILL.md  5 B");
        assert_eq!(file_line(&file("a/big.txt", 2048)), "a/big.txt  2.0 KiB");
        assert_eq!(size_label(3 * 1024 * 1024), "3.0 MiB");
        let script = ProposedFile {
            executable: true,
            ..file("run.sh", 10)
        };
        assert!(file_line(&script).ends_with("executable"));
        let made = ProposedFile {
            generated: true,
            ..file(".source", 10)
        };
        assert!(file_line(&made).contains("written by tsumugi"));
    }

    #[test]
    fn a_search_result_that_cannot_be_fetched_cannot_be_chosen() {
        let result = |fetchable| SkillSearchResult {
            name: "pdf".into(),
            source: "acme/skills".into(),
            installs: Some(3),
            fetchable,
        };
        let mut form = Form::default();
        assert!(form.pick(&result(false)).is_err());
        assert_eq!(form, Form::default());
        form.pick(&result(true)).unwrap();
        assert_eq!(form.source, "acme/skills");
        assert_eq!(form.skill.as_deref(), Some("pdf"));
    }

    #[test]
    fn another_folder_name_is_asked_only_when_one_is_typed() {
        let form = Form {
            source: "a/b".into(),
            target: "t".into(),
            name: " pdf-2 ".into(),
            ..Form::default()
        };
        assert!(matches!(
            form.ask(),
            Ask::ResolveExternalSkill { name: Some(n), .. } if n == "pdf-2"
        ));
        let form = Form {
            name: "  ".into(),
            ..form
        };
        assert!(matches!(
            form.ask(),
            Ask::ResolveExternalSkill { name: None, .. }
        ));
    }

    fn outcome(skill: &str, place: &str, status: Status, action: Action) -> ShippedOutcome {
        ShippedOutcome {
            skill: skill.into(),
            place: place.into(),
            folder: format!("/{place}/{skill}").into(),
            standing: Standing::Edited,
            action,
            status,
            reason: None,
            backup: None,
            error: None,
        }
    }

    #[test]
    fn an_outcome_that_failed_or_was_left_says_why_and_one_that_replaced_a_copy_says_where_the_backup_is()
     {
        let inv = inventory();
        let left = ShippedOutcome {
            reason: Some("you changed it".into()),
            ..outcome("start-session", "claude", Status::Left, Action::Leave)
        };
        assert_eq!(
            outcome_line(&left, &inv),
            "start-session: claude (profile): left alone — you changed it"
        );
        let failed = ShippedOutcome {
            error: Some("permission denied".into()),
            ..outcome("start-session", "common", Status::Failed, Action::Write)
        };
        assert!(outcome_line(&failed, &inv).ends_with("failed — permission denied"));
        assert!(outcome_failed(&failed));
        assert!(!outcome_failed(&left));
        let replaced = ShippedOutcome {
            backup: Some(PathBuf::from("/state/backups/x")),
            ..outcome("start-session", "claude", Status::Applied, Action::Replace)
        };
        let line = outcome_line(&replaced, &inv);
        assert!(line.contains("replaced") && line.contains("/state/backups/x"));
        let kept = outcome("s", "claude", Status::Unchanged, Action::Keep);
        assert!(outcome_line(&kept, &inv).contains("already current"));
    }

    #[test]
    fn installing_names_the_places_chosen_and_updating_names_none() {
        assert_eq!(install_ask("s", &[]), None);
        assert_eq!(
            install_ask("s", &["a".into()]),
            Some(Ask::ChangeShippedSkills {
                skills: vec!["s".into()],
                places: vec!["a".into()],
                update: false,
                force: false,
            })
        );
        assert_eq!(
            update_all_ask(),
            Ask::ChangeShippedSkills {
                skills: vec![],
                places: vec![],
                update: true,
                force: false,
            }
        );
    }

    #[test]
    fn forcing_a_replacement_is_asked_apart_for_the_copies_that_were_left_alone_only() {
        let outcomes = [
            outcome("a", "p1", Status::Left, Action::Leave),
            outcome("a", "p2", Status::Applied, Action::Update),
            outcome("a", "p3", Status::Left, Action::Leave),
            outcome("b", "p2", Status::Left, Action::Leave),
            outcome("b", "p1", Status::Failed, Action::Update),
        ];
        assert_eq!(
            force_asks(&outcomes),
            [
                Ask::ChangeShippedSkills {
                    skills: vec!["a".into()],
                    places: vec!["p1".into(), "p3".into()],
                    update: false,
                    force: true,
                },
                Ask::ChangeShippedSkills {
                    skills: vec!["b".into()],
                    places: vec!["p2".into()],
                    update: false,
                    force: true,
                },
            ]
        );
        assert!(force_asks(&outcomes[1..2]).is_empty());
    }

    #[test]
    fn a_skill_is_added_to_the_first_folder_that_is_there() {
        let mut inv = inventory();
        inv.places[0].exists = false;
        assert_eq!(default_target(&inv).unwrap().id, "common");
        inv.places.iter_mut().for_each(|p| p.exists = false);
        assert_eq!(default_target(&inv).unwrap().id, "claude");
        assert!(default_target(&SkillInventory::default()).is_none());
    }

    #[test]
    fn a_delete_is_told_as_a_link_removed_or_a_copy_kept_in_a_backup() {
        let done = |link, backup: Option<&str>| SkillDeleted {
            path: "/p/pdf".into(),
            link,
            backup: backup.map(PathBuf::from),
        };
        assert!(deleted_notice(&done(true, None)).starts_with("Removed the link /p/pdf"));
        assert!(deleted_notice(&done(false, Some("/b/x"))).ends_with("kept in /b/x."));
        assert_eq!(deleted_notice(&done(false, None)), "Deleted /p/pdf.");
    }

    #[test]
    fn replacing_what_was_left_alone_changes_the_report_of_those_copies_only() {
        let first = [
            outcome("a", "p1", Status::Left, Action::Leave),
            outcome("a", "p2", Status::Applied, Action::Update),
        ];
        let forced = vec![outcome("a", "p1", Status::Applied, Action::Replace)];
        let report = after_force(&first, forced);
        assert_eq!(report.len(), 2);
        assert_eq!(report[0].place, "p2");
        assert_eq!(report[1].status, Status::Applied);
        assert_eq!(report[1].action, Action::Replace);
    }
}
