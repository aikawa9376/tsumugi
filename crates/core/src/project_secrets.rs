//! The form that keeps a Secret or a Variable of a project, as the window
//! and the phone both show it. What a name or a value may be is the work
//! host's to refuse.

use tsumugi_model::config::{format_command, parse_command};
use tsumugi_protocol::{Ask, ProjectSecret, ProjectSecretKind, Secret};

/// What is typed into the form. It has no `Debug`: a value may be in it.
#[derive(Clone, PartialEq, Eq)]
pub struct Draft {
    pub name: String,
    pub kind: ProjectSecretKind,
    pub description: String,
    /// The commands that may run again without asking, one a line.
    pub commands: String,
    pub value: String,
    /// Whether the entry is kept already, and as what.
    pub kept: Option<ProjectSecretKind>,
}

impl Default for Draft {
    fn default() -> Self {
        Self {
            name: String::new(),
            kind: ProjectSecretKind::Secret,
            description: String::new(),
            commands: String::new(),
            value: String::new(),
            kept: None,
        }
    }
}

impl Draft {
    /// The form for changing `entry`. The value of a Secret is not known
    /// here, so its field starts empty.
    pub fn of(entry: &ProjectSecret) -> Self {
        Self {
            name: entry.name.clone(),
            kind: entry.kind,
            description: entry.description.clone(),
            commands: entry
                .allowed_commands
                .iter()
                .map(|command| format_command(command))
                .collect::<Vec<_>>()
                .join("\n"),
            value: entry.value.clone().unwrap_or_default(),
            kept: Some(entry.kind),
        }
    }

    /// Whether saving with an empty value keeps the one the host has.
    pub fn keeps_value(&self) -> bool {
        self.kind == ProjectSecretKind::Secret && self.kept == Some(self.kind)
    }

    pub fn is_ready(&self) -> bool {
        let valued = self.kind == ProjectSecretKind::Variable || !self.value.is_empty();
        !self.name.trim().is_empty() && (valued || self.keeps_value())
    }

    /// What the work host is asked to keep for `project`.
    pub fn save(&self, project: &str) -> Result<Ask, String> {
        let secret = self.kind == ProjectSecretKind::Secret;
        // A paste often brings a space or a line end nobody sees behind the dots.
        if secret && self.value.trim() != self.value {
            return Err("The value starts or ends with a space or a line end".into());
        }
        Ok(Ask::SaveProjectSecret {
            project: project.to_owned(),
            // Capitals are slow to type on a phone, and no name has others.
            name: self.name.trim().to_ascii_uppercase(),
            kind: self.kind,
            description: self.description.trim().to_owned(),
            allowed_commands: commands(&self.commands)?,
            value: (!self.keeps_value() || !self.value.is_empty())
                .then(|| Secret::new(self.value.clone())),
        })
    }
}

/// The answer to a question that names the Secrets `names` a command lacks,
/// from the value typed for each in the same order.
pub fn answer(session: &str, wait: u64, names: &[String], typed: &[String]) -> Result<Ask, String> {
    if names.len() != typed.len() || typed.iter().any(String::is_empty) {
        return Err("Every key needs a value".into());
    }
    if typed.iter().any(|value| value.trim() != value) {
        return Err("The value starts or ends with a space or a line end".into());
    }
    if typed.iter().any(|value| value.len() < 4) {
        return Err("A Secret needs at least four bytes".into());
    }
    Ok(Ask::AnswerSecrets {
        session: session.to_owned(),
        wait,
        values: names
            .iter()
            .cloned()
            .zip(typed.iter().map(|value| Secret::new(value.clone())))
            .collect(),
    })
}

/// The commands `text` holds, one a line; a quote left open at a line's end
/// goes on in the next.
fn commands(text: &str) -> Result<Vec<Vec<String>>, String> {
    let mut found = Vec::new();
    let mut open = String::new();
    for line in text.lines() {
        if !open.is_empty() {
            open.push('\n');
        }
        open.push_str(line);
        if let Some(command) = parse_command(&open) {
            if !command.is_empty() {
                found.push(command);
            }
            open.clear();
        }
    }
    if open.is_empty() {
        Ok(found)
    } else {
        Err("A command has a quote that is not closed".into())
    }
}

pub fn kind_label(kind: ProjectSecretKind) -> &'static str {
    match kind {
        ProjectSecretKind::Secret => "Secret",
        ProjectSecretKind::Variable => "Variable",
    }
}

/// The kinds a form offers, the usual first.
pub const KINDS: [ProjectSecretKind; 2] = [ProjectSecretKind::Secret, ProjectSecretKind::Variable];

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(kind: ProjectSecretKind, value: Option<&str>) -> ProjectSecret {
        ProjectSecret {
            name: "TOKEN".into(),
            kind,
            description: "For the blog".into(),
            allowed_commands: vec![
                vec!["python3".into(), "publish it.py".into()],
                vec!["sh".into(), "-c".into(), "a\nb".into()],
            ],
            updated_ms: 1,
            set: true,
            value: value.map(str::to_owned),
        }
    }

    fn sent(draft: &Draft) -> (Vec<Vec<String>>, Option<String>) {
        let Ok(Ask::SaveProjectSecret {
            project,
            allowed_commands,
            value,
            ..
        }) = draft.save("p")
        else {
            panic!("not saved")
        };
        assert_eq!(project, "p");
        (allowed_commands, value.map(|v| v.expose().to_owned()))
    }

    #[test]
    fn a_kept_secret_shows_no_value_and_keeps_it_until_another_is_typed() {
        let kept = entry(ProjectSecretKind::Secret, None);
        let mut draft = Draft::of(&kept);
        assert!(draft.value.is_empty() && draft.is_ready());
        assert_eq!(sent(&draft), (kept.allowed_commands, None));
        draft.value = "another".into();
        assert_eq!(sent(&draft).1.as_deref(), Some("another"));
    }

    #[test]
    fn a_new_secret_and_one_that_was_a_variable_need_a_value() {
        let mut draft = Draft {
            name: "TOKEN".into(),
            ..Draft::default()
        };
        assert!(!draft.is_ready());
        draft.value = "typed".into();
        assert!(draft.is_ready());
        let mut changed = Draft::of(&entry(ProjectSecretKind::Variable, Some("")));
        assert!(changed.is_ready());
        changed.kind = ProjectSecretKind::Secret;
        assert!(!changed.is_ready());
    }

    #[test]
    fn a_variable_is_sent_with_the_value_it_shows() {
        let draft = Draft::of(&entry(ProjectSecretKind::Variable, Some("visible")));
        assert_eq!(draft.value, "visible");
        assert_eq!(sent(&draft).1.as_deref(), Some("visible"));
    }

    #[test]
    fn a_secret_pasted_with_a_space_around_it_is_told_and_not_sent() {
        let draft = Draft {
            name: "TOKEN".into(),
            value: "typed ".into(),
            ..Draft::default()
        };
        assert!(draft.save("p").is_err());
    }

    #[test]
    fn a_name_typed_in_small_letters_is_kept_in_capitals() {
        let draft = Draft {
            name: " blog_token".into(),
            value: "typed".into(),
            ..Draft::default()
        };
        let Ok(Ask::SaveProjectSecret { name, .. }) = draft.save("p") else {
            panic!("not saved")
        };
        assert_eq!(name, "BLOG_TOKEN");
    }

    #[test]
    fn commands_are_read_one_a_line_and_an_open_quote_is_refused() {
        assert_eq!(
            commands("\npython3 'publish it.py'\n\nmake post\n").unwrap(),
            [vec!["python3", "publish it.py"], vec!["make", "post"]]
        );
        assert!(commands("make 'post").is_err());
        assert!(commands("").unwrap().is_empty());
    }

    #[test]
    fn missing_secrets_are_answered_only_with_a_usable_value_for_each() {
        let names = ["FIRST".to_owned(), "SECOND".to_owned()];
        let typed = |a: &str, b: &str| answer("s", 7, &names, &[a.to_owned(), b.to_owned()]);
        let Ok(Ask::AnswerSecrets {
            wait: 7, values, ..
        }) = typed("abcd", "efgh")
        else {
            panic!("not answered");
        };
        assert_eq!(values["FIRST"].expose(), "abcd");
        assert_eq!(values["SECOND"].expose(), "efgh");
        assert!(typed("abcd", "").is_err());
        assert!(typed("abc", "efgh").is_err());
        assert!(typed("abcd ", "efgh").is_err());
        assert!(answer("s", 7, &names, &["abcd".to_owned()]).is_err());
    }
}
