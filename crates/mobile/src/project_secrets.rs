use tsumugi_core::project_secrets::{Draft, KINDS, kind_label};
use tsumugi_protocol::{Ask, ProjectSecret, ProjectSecretKind};

#[derive(Clone, Copy, uniffi::Enum)]
pub enum EntryKind {
    Secret,
    Variable,
}

impl From<ProjectSecretKind> for EntryKind {
    fn from(kind: ProjectSecretKind) -> Self {
        match kind {
            ProjectSecretKind::Secret => Self::Secret,
            ProjectSecretKind::Variable => Self::Variable,
        }
    }
}

impl From<EntryKind> for ProjectSecretKind {
    fn from(kind: EntryKind) -> Self {
        match kind {
            EntryKind::Secret => Self::Secret,
            EntryKind::Variable => Self::Variable,
        }
    }
}

#[uniffi::export]
pub fn project_secret_kinds() -> Vec<EntryKind> {
    KINDS.map(Into::into).into()
}

#[uniffi::export]
pub fn entry_kind_label(kind: EntryKind) -> String {
    kind_label(kind.into()).into()
}

#[derive(uniffi::Record)]
pub struct ProjectSecretEntry {
    pub name: String,
    pub kind: EntryKind,
    pub label: String,
    pub description: String,
    pub commands: String,
    pub updated_ms: u64,
    pub variable: Option<String>,
    pub summary: String,
}

pub(crate) fn view(mut entry: ProjectSecret) -> ProjectSecretEntry {
    if entry.kind == ProjectSecretKind::Secret {
        entry.value = None;
    }
    let draft = Draft::of(&entry);
    let count = entry.allowed_commands.len();
    let noun = if count == 1 { "command" } else { "commands" };
    let status = match entry.kind {
        ProjectSecretKind::Secret if entry.set => "Set · ",
        ProjectSecretKind::Secret => "Not set · ",
        ProjectSecretKind::Variable => "",
    };
    ProjectSecretEntry {
        name: draft.name,
        kind: draft.kind.into(),
        label: kind_label(draft.kind).into(),
        description: draft.description,
        commands: draft.commands,
        updated_ms: entry.updated_ms,
        variable: entry.value,
        summary: format!("{status}{count} allowed {noun}"),
    }
}

// Keep the value out of generated data classes and their string representations.
#[derive(Clone, uniffi::Record)]
pub struct ProjectSecretDraft {
    pub name: String,
    pub kind: EntryKind,
    pub kept: Option<EntryKind>,
    pub description: String,
    pub commands: String,
}

impl ProjectSecretDraft {
    pub(crate) fn draft(self, value: String) -> Draft {
        Draft {
            name: self.name,
            kind: self.kind.into(),
            kept: self.kept.map(Into::into),
            description: self.description,
            commands: self.commands,
            value,
        }
    }
}

#[derive(uniffi::Record)]
pub struct ProjectSecretRules {
    pub ready: bool,
    pub keeps_value: bool,
}

#[uniffi::export]
pub fn project_secret_rules(form: ProjectSecretDraft, present: bool) -> ProjectSecretRules {
    // Readiness needs only presence. The actual value crosses the bridge only on save.
    let draft = form.draft(if present { "*".into() } else { String::new() });
    ProjectSecretRules {
        ready: draft.is_ready(),
        keeps_value: draft.keeps_value(),
    }
}

pub(crate) fn list(project: String) -> Ask {
    Ask::ListProjectSecrets { project }
}

pub(crate) fn delete(project: String, name: String) -> Ask {
    Ask::DeleteProjectSecret { project, name }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_protocol::Version;

    #[test]
    fn only_variables_show_values() {
        for kind in KINDS {
            let entry = view(ProjectSecret {
                name: "KEY".into(),
                kind,
                description: String::new(),
                updated_ms: 42,
                set: true,
                value: Some("hidden".into()),
                allowed_commands: vec![vec!["echo".into(), "two words".into()]],
            });
            assert_eq!(
                entry.variable.as_deref(),
                (kind == ProjectSecretKind::Variable).then_some("hidden")
            );
            assert!(entry.summary.contains("1 allowed command"));
            assert!(entry.commands.contains("two words"));
            if kind == ProjectSecretKind::Secret {
                assert!(entry.summary.contains("Set"));
                assert!(!entry.summary.contains("hidden"));
            }
        }
    }

    #[test]
    fn project_asks_need_version_89_and_keep_an_unchanged_secret() {
        let form = ProjectSecretDraft {
            name: "KEY".into(),
            kind: EntryKind::Secret,
            kept: Some(EntryKind::Secret),
            description: String::new(),
            commands: "echo 'two words'".into(),
        };
        let rules = project_secret_rules(form.clone(), false);
        assert!(rules.ready && rules.keeps_value);
        let save = form.draft(String::new()).save("p").unwrap();
        assert!(
            matches!(&save, Ask::SaveProjectSecret{project,name,value:None,allowed_commands,..} if project=="p" && name=="KEY" && allowed_commands[0]==["echo","two words"])
        );
        let read = list("p".into());
        let remove = delete("p".into(), "KEY".into());
        assert!(matches!(&read,Ask::ListProjectSecrets{project} if project=="p"));
        assert!(
            matches!(&remove,Ask::DeleteProjectSecret{project,name} if project=="p" && name=="KEY")
        );
        for ask in [read, save, remove] {
            assert!(!ask.mutates());
            assert!(
                crate::link::check_direct(Version(88), &ask)
                    .unwrap_err()
                    .contains("Secrets")
            );
            assert!(crate::link::check_direct(Version(89), &ask).is_ok());
        }
    }
}
