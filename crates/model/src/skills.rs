//! The skills on a work machine as a window or a phone is told them: where
//! they are, where they came from, and what installing one from a repository
//! would write. Plain data; the work host fills it in.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// What a skill's folder holds, as seen from the skill tsumugi ships.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Standing {
    Absent,
    /// The stub this build ships, and nothing else.
    Current,
    /// A stub an earlier build shipped, and nothing else.
    Released,
    /// The skill, with something changed in it or added to it.
    Edited,
    /// Not a folder of this skill: another skill's, a file or a link.
    Other,
}

/// What a plan does at one skill folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Action {
    Write,
    Keep,
    Update,
    /// Put the stub in the place of a copy that is not tsumugi's, after
    /// moving that copy to a backup.
    Replace,
    Leave,
}

/// What came of one step of a plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Status {
    Applied,
    Unchanged,
    Left,
    /// The folder is not as it was planned, so nothing was written.
    Changed,
    Failed,
}

/// Which folder a place is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaceKind {
    /// The skills folder of a profile's agent.
    Profile,
    /// `~/.agents/skills`, which several agents read.
    Common,
    /// A skills folder of a repository of a project.
    Repository,
    /// The `skills` folder of a bot's home.
    Bot,
}

/// A folder skills are kept in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillPlace {
    /// What asks name the place by; stable while the folder is.
    pub id: String,
    pub kind: PlaceKind,
    /// What the place is called: the profiles, the repository, the bot.
    pub label: String,
    pub folder: PathBuf,
    /// Whether the folder is there; installing makes it.
    pub exists: bool,
    /// The profiles whose agents read it, for a profile's place.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub profiles: Vec<String>,
}

/// Where a skill came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Origin {
    /// Tsumugi's own copy, nobody changed.
    Shipped {
        standing: Standing,
    },
    /// A copy of a shipped skill that was changed or added to.
    EditedShipped,
    /// Installed from a repository, by tsumugi or by the `skills` CLI.
    External {
        /// `owner/repo`.
        source: String,
        /// Who installed it: `tsumugi` or `skills`.
        manager: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        commit: Option<String>,
    },
    /// A link; it is never written through.
    Link {
        target: PathBuf,
        /// Whether what it points to is not there.
        broken: bool,
    },
    Local,
}

/// One skill found in a place.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillEntry {
    /// [`SkillPlace::id`].
    pub place: String,
    /// The skill's folder name in the place, which asks name it by.
    pub name: String,
    pub description: String,
    pub path: PathBuf,
    pub origin: Origin,
    /// Whether tsumugi can bring it up to date.
    pub updatable: bool,
    /// Why it is not, or what updating it does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// How a shipped skill stands in one place.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShippedStanding {
    pub place: String,
    pub standing: Standing,
}

/// A skill this build ships, with its standing in every place it can go.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShippedSkill {
    pub name: String,
    pub description: String,
    pub places: Vec<ShippedStanding>,
}

/// Every skill the work machine has, as of one reading.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SkillInventory {
    pub places: Vec<SkillPlace>,
    /// By place, then name.
    pub entries: Vec<SkillEntry>,
    pub shipped: Vec<ShippedSkill>,
}

/// A skill's `SKILL.md`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillPreview {
    pub text: String,
    /// Whether the file is longer than `text`.
    pub truncated: bool,
    /// The file's size in bytes.
    pub bytes: u64,
}

/// What came of putting a shipped skill into one place.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShippedOutcome {
    pub skill: String,
    /// [`SkillPlace::id`].
    pub place: String,
    pub folder: PathBuf,
    pub standing: Standing,
    pub action: Action,
    pub status: Status,
    /// Why a copy was left alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Where a copy that was replaced was moved to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// One hit of a search for skills other people published.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillSearchResult {
    pub name: String,
    /// Where it is published: `owner/repo` for a GitHub repository.
    pub source: String,
    pub installs: Option<u64>,
    /// Whether `source` is a GitHub repository tsumugi can fetch from.
    pub fetchable: bool,
}

/// A skill folder found in a repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillCandidate {
    /// The folder in the repository; empty for its root.
    pub path: String,
    pub name: String,
}

/// What stands in the way of installing a skill, or is worth knowing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConflictKind {
    /// A folder, a file or a link is at the target; nothing replaces it.
    TargetExists,
    /// The target is a link.
    SymlinkAtTarget,
    /// A link is on the way to the target, below the skills folder.
    SymlinkOnPath,
    /// The skills folder is itself a link; it is written through.
    PlaceIsLink,
    /// Another manager's record names a skill of this name.
    ManagedElsewhere,
    /// A file of the repository is left out: a link or a submodule.
    LeftOut,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Conflict {
    pub kind: ConflictKind,
    /// Whether it refuses the install.
    pub blocking: bool,
    pub message: String,
}

/// A file an install would write.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProposedFile {
    /// Below the skill's folder, with `/`.
    pub path: String,
    pub bytes: u64,
    pub executable: bool,
    /// Written by tsumugi, not from the repository: where it came from.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub generated: bool,
}

/// The installed copy reviewed before a replacement.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillUpdate {
    pub previous: String,
    pub local_digest: String,
    pub edited: bool,
    pub changes: Vec<String>,
}

/// What names a proposal: enough to read the same commit again and check it
/// is the same.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProposalToken {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update: Option<Box<SkillUpdate>>,
    /// `owner/repo`.
    pub source: String,
    /// The commit that was read, 40 hex digits.
    pub commit: String,
    /// The skill's folder in the repository; empty for its root.
    pub path: String,
    /// The skill's folder name at the target.
    pub name: String,
    /// [`SkillPlace::id`] it would go to.
    pub target: String,
    /// Of the files that would be written.
    pub digest: String,
}

/// What installing a skill from a repository would do. Nothing is written
/// until it is confirmed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillProposal {
    pub token: ProposalToken,
    /// What was asked for as the branch or tag, when one was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    pub description: String,
    /// The folder that would be made.
    pub folder: PathBuf,
    /// The whole `SKILL.md`.
    pub skill_md: String,
    pub files: Vec<ProposedFile>,
    pub total_bytes: u64,
    pub conflicts: Vec<Conflict>,
    /// Whether no conflict is blocking.
    pub installable: bool,
}

/// What naming a skill in a repository came to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ExternalSkill {
    /// The repository holds several skills, and none was chosen.
    Choose {
        source: String,
        commit: String,
        candidates: Vec<SkillCandidate>,
    },
    Proposal {
        proposal: Box<SkillProposal>,
    },
}

/// What an install wrote.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillInstalled {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup: Option<PathBuf>,
    pub folder: PathBuf,
    pub files: u32,
    pub bytes: u64,
}

/// What a delete did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillDeleted {
    pub path: PathBuf,
    /// Whether it was a link, of which only the link was removed.
    pub link: bool,
    /// Where the skill was moved to, when it was kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup: Option<PathBuf>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip<T>(value: &T)
    where
        T: Serialize + for<'de> Deserialize<'de> + PartialEq + std::fmt::Debug,
    {
        let text = serde_json::to_string(value).unwrap();
        assert_eq!(&serde_json::from_str::<T>(&text).unwrap(), value, "{text}");
    }

    fn token() -> ProposalToken {
        ProposalToken {
            update: None,
            source: "o/r".into(),
            commit: "a".repeat(40),
            path: "skills/x".into(),
            name: "x".into(),
            target: "common:/h/.agents/skills".into(),
            digest: "d".into(),
        }
    }

    #[test]
    fn an_origin_is_told_by_its_type_whatever_its_fields_are_called() {
        for origin in [
            Origin::Shipped {
                standing: Standing::Released,
            },
            Origin::EditedShipped,
            Origin::External {
                source: "o/r".into(),
                manager: "skills".into(),
                commit: None,
            },
            Origin::Link {
                target: "/t".into(),
                broken: true,
            },
            Origin::Local,
        ] {
            round_trip(&origin);
        }
        assert_eq!(
            serde_json::to_string(&Origin::Local).unwrap(),
            r#"{"type":"local"}"#
        );
    }

    #[test]
    fn every_skills_value_round_trips() {
        round_trip(&SkillInventory {
            places: vec![SkillPlace {
                id: "profile:/h/.claude/skills".into(),
                kind: PlaceKind::Profile,
                label: "claude".into(),
                folder: "/h/.claude/skills".into(),
                exists: true,
                profiles: vec!["claude".into()],
            }],
            entries: vec![SkillEntry {
                place: "p".into(),
                name: "n".into(),
                description: "d".into(),
                path: "/p/n".into(),
                origin: Origin::Local,
                updatable: false,
                note: Some("why".into()),
            }],
            shipped: vec![ShippedSkill {
                name: "n".into(),
                description: "d".into(),
                places: vec![ShippedStanding {
                    place: "p".into(),
                    standing: Standing::Absent,
                }],
            }],
        });
        round_trip(&SkillPreview {
            text: "t".into(),
            truncated: true,
            bytes: 9,
        });
        round_trip(&ShippedOutcome {
            skill: "s".into(),
            place: "p".into(),
            folder: "/f".into(),
            standing: Standing::Edited,
            action: Action::Replace,
            status: Status::Applied,
            reason: None,
            backup: Some("/b".into()),
            error: None,
        });
        round_trip(&SkillSearchResult {
            name: "n".into(),
            source: "o/r".into(),
            installs: Some(3),
            fetchable: true,
        });
        let proposal = SkillProposal {
            token: token(),
            reference: Some("main".into()),
            description: "d".into(),
            folder: "/h/.agents/skills/x".into(),
            skill_md: "---\n---\n".into(),
            files: vec![ProposedFile {
                path: "SKILL.md".into(),
                bytes: 8,
                executable: false,
                generated: false,
            }],
            total_bytes: 8,
            conflicts: vec![Conflict {
                kind: ConflictKind::TargetExists,
                blocking: true,
                message: "m".into(),
            }],
            installable: false,
        };
        round_trip(&proposal);
        round_trip(&ExternalSkill::Proposal {
            proposal: Box::new(proposal),
        });
        round_trip(&ExternalSkill::Choose {
            source: "o/r".into(),
            commit: "c".into(),
            candidates: vec![SkillCandidate {
                path: "a".into(),
                name: "a".into(),
            }],
        });
        round_trip(&SkillInstalled {
            backup: None,
            folder: "/f".into(),
            files: 2,
            bytes: 3,
        });
        round_trip(&SkillDeleted {
            path: "/p".into(),
            link: true,
            backup: None,
        });
    }
}
