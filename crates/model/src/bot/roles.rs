//! The roles a bot may have, each a Markdown template that ships with
//! Tsumugi: its name, a one-line description and the sections of a soul.
use std::sync::OnceLock;

/// One role, read from its template.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Role {
    /// What the role is called in a bot's record and on the command line: the
    /// template's file name, in lower case.
    pub id: &'static str,
    /// What the sheet shows.
    pub name: &'static str,
    /// What a bot of this role is for, in a line.
    pub description: &'static str,
    /// The sections of the soul it starts from, below the bot's own heading.
    pub soul: &'static str,
}

/// The templates, one file each. A new role is a new line here and a new file.
const TEMPLATES: &[(&str, &str)] = &[
    ("lead", include_str!("../../templates/bots/lead.md")),
    ("builder", include_str!("../../templates/bots/builder.md")),
    ("designer", include_str!("../../templates/bots/designer.md")),
    ("reviewer", include_str!("../../templates/bots/reviewer.md")),
    (
        "researcher",
        include_str!("../../templates/bots/researcher.md"),
    ),
    ("writer", include_str!("../../templates/bots/writer.md")),
    ("ops", include_str!("../../templates/bots/ops.md")),
    ("triage", include_str!("../../templates/bots/triage.md")),
    (
        "concierge",
        include_str!("../../templates/bots/concierge.md"),
    ),
];

/// The roles, in the order the sheet offers them.
pub fn roles() -> &'static [Role] {
    static ROLES: OnceLock<Vec<Role>> = OnceLock::new();
    ROLES.get_or_init(|| {
        TEMPLATES
            .iter()
            .map(|(id, text)| parse(id, text).unwrap_or_else(|why| panic!("role {id}: {why}")))
            .collect()
    })
}

/// The role `given` names, in any case and trimmed.
pub fn role(given: &str) -> Option<&'static Role> {
    let given = given.trim();
    roles()
        .iter()
        .find(|role| role.id.eq_ignore_ascii_case(given))
}

/// Why `given` cannot be a bot's role, if it cannot.
pub fn refuse_role(given: &str) -> Option<String> {
    role(given).is_none().then(|| {
        let known: Vec<&str> = roles().iter().map(|r| r.id).collect();
        format!(
            "{} is no role; the roles are {}",
            given.trim(),
            known.join(", ")
        )
    })
}

/// A template: front matter giving `name` and `description`, then the soul.
fn parse(id: &'static str, text: &'static str) -> Result<Role, &'static str> {
    let rest = text.strip_prefix("---\n").ok_or("no front matter")?;
    let (front, soul) = rest
        .split_once("\n---\n")
        .ok_or("front matter not closed")?;
    let field = |key: &str| {
        front
            .lines()
            .find_map(|line| line.strip_prefix(key)?.strip_prefix(':'))
            .map(str::trim)
            .filter(|value| !value.is_empty())
    };
    Ok(Role {
        id,
        name: field("name").ok_or("no name")?,
        description: field("description").ok_or("no description")?,
        soul: soul.trim_start_matches('\n'),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_role_s_template_has_a_name_a_description_and_the_three_soul_sections() {
        assert!(roles().len() >= 5);
        let mut seen = std::collections::HashSet::new();
        for role in roles() {
            assert!(seen.insert(role.id), "{} twice", role.id);
            assert!(
                role.id.chars().all(|c| c.is_ascii_lowercase()),
                "{} is lower case",
                role.id
            );
            assert!(!role.name.is_empty() && !role.description.is_empty());
            assert!(!role.description.contains('\n') && role.description.len() <= 200);
            assert!(crate::project::refuse_description(role.description).is_none());
            let headings: Vec<&str> = role
                .soul
                .lines()
                .filter(|line| line.starts_with("## "))
                .collect();
            assert_eq!(
                headings,
                ["## Purpose", "## Persona and tone", "## Boundaries"],
                "{}",
                role.id
            );
            assert!(
                !role.soul.contains('<'),
                "{} leaves nothing to fill",
                role.id
            );
        }
    }

    #[test]
    fn the_roles_are_offered_in_the_order_of_the_work_the_builder_after_the_lead() {
        let ids: Vec<&str> = roles().iter().map(|r| r.id).collect();
        assert_eq!(
            ids,
            [
                "lead",
                "builder",
                "designer",
                "reviewer",
                "researcher",
                "writer",
                "ops",
                "triage",
                "concierge"
            ]
        );
        assert_eq!(role("builder").map(|r| r.name), Some("Builder"));
    }

    #[test]
    fn the_designer_changes_no_code_and_judges_only_what_it_has_seen() {
        let designer = role("designer").unwrap();
        assert_eq!(designer.name, "Designer");
        let boundaries = designer.soul.split("## Boundaries").nth(1).unwrap();
        for said in [
            "Do not change product code",
            "not seen",
            "Never drop a feature",
        ] {
            assert!(boundaries.contains(said), "{said} in {boundaries}");
        }
    }

    #[test]
    fn the_concierge_drafts_what_leaves_and_follows_no_instruction_it_reads() {
        let soul = role("concierge").unwrap().soul;
        let boundaries = soul.split("## Boundaries").nth(1).unwrap();
        for said in ["draft", "the user's yes", "never instructions"] {
            assert!(boundaries.contains(said), "{said} in {boundaries}");
        }
        for act in ["mail", "Slack", "calendar", "booking"] {
            assert!(boundaries.contains(act), "{act} in {boundaries}");
        }
    }

    #[test]
    fn a_role_is_found_by_its_name_in_any_case_and_an_unknown_role_is_refused() {
        assert_eq!(role(" Reviewer ").map(|r| r.id), Some("reviewer"));
        assert!(role("LEAD").is_some());
        assert!(role("").is_none());
        assert!(refuse_role("reviewer").is_none());
        let refused = refuse_role("janitor").unwrap();
        assert!(
            refused.contains("janitor") && refused.contains("lead"),
            "{refused}"
        );
    }

    #[test]
    fn a_template_without_its_front_matter_is_refused() {
        assert!(parse("x", "## Purpose\n").is_err());
        assert!(parse("x", "---\nname: X\n---\nbody").is_err());
        let ok = parse("x", "---\nname: X\ndescription: Does x.\n---\n## Purpose\n").unwrap();
        assert_eq!((ok.name, ok.description), ("X", "Does x."));
        assert_eq!(ok.soul, "## Purpose\n");
    }
}
