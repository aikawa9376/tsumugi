//! A bot of a project: a name and a purpose the user gives an agent, kept as
//! a soul and a memory in Markdown files of its home, which every session it
//! leads starts from.
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

mod roles;
pub use roles::{Role, refuse_role, role, roles};

/// The longest a bot's name may be.
pub const MAX_NAME: usize = 64;

/// The file of a bot's home that says who it is: its persona, its tone, its
/// boundaries and what it is for.
pub const SOUL: &str = "SOUL.md";
/// The file of a bot's home that it keeps what it learned in.
pub const MEMORY: &str = "MEMORY.md";

/// The folder of a bot's home that holds its own skills, one folder each.
pub const SKILLS: &str = "skills";
/// The file of a skill's folder that says what it is for and what to do.
pub const SKILL: &str = "SKILL.md";

/// A skill of a bot, as its `SKILL.md` introduces it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skill {
    pub name: String,
    pub description: String,
    pub path: PathBuf,
}

/// The skill `text` of the `SKILL.md` at `path` introduces: its front matter
/// names it and says when to use it; its folder's name stands for a missing
/// name.
pub fn skill(path: &Path, text: &str) -> Option<Skill> {
    let folder = path.parent()?.file_name()?.to_str()?;
    let front = text
        .strip_prefix("---\n")
        .and_then(|rest| rest.split_once("\n---"))
        .map_or("", |(front, _)| front);
    let field = |key: &str| {
        front
            .lines()
            .find_map(|line| line.strip_prefix(key)?.strip_prefix(':'))
            .map(|value| value.trim().trim_matches(['"', '\'']).trim())
            .filter(|value| !value.is_empty())
    };
    Some(Skill {
        name: field("name").unwrap_or(folder).to_owned(),
        description: field("description").unwrap_or_default().to_owned(),
        path: path.to_owned(),
    })
}

/// A bot as the work host keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bot {
    /// Opaque and never changed, whatever the bot is called.
    pub id: String,
    /// The project it belongs to, by its id.
    pub project: String,
    /// Unique in its project, ignoring case.
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// What it is for, by the id of one of [`roles`]; none for a bot made
    /// without one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    /// The agent profile its sessions start from; the default when none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    /// The model its sessions ask for; the profile's own when none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Its home, holding its soul and its memory, where its Home Chat runs;
    /// filled in by the work host that keeps it.
    #[serde(default, skip_serializing_if = "crate::bot::no_home")]
    pub home: PathBuf,
}

fn no_home(home: &Path) -> bool {
    home.as_os_str().is_empty()
}

impl Bot {
    pub fn soul(&self) -> PathBuf {
        self.home.join(SOUL)
    }

    pub fn memory(&self) -> PathBuf {
        self.home.join(MEMORY)
    }

    /// The folder its own skills are in.
    pub fn skills(&self) -> PathBuf {
        self.home.join(SKILLS)
    }

    /// Whether `dir` is this bot's home, where its Home Chat runs.
    pub fn is_home(&self, dir: &Path) -> bool {
        !no_home(&self.home) && dir == self.home
    }
}

/// The home of the bot `bot` of the project `project`, under the folder
/// `projects` the work host keeps the projects in.
pub fn home(projects: &Path, project: &str, bot: &str) -> PathBuf {
    projects.join(project).join("bots").join(bot)
}

/// Whether `path` is a bot's SOUL.md or MEMORY.md in its home, which is for
/// writing in, as a memo is.
pub fn is_bot_file(path: &Path) -> bool {
    let named = path
        .file_name()
        .is_some_and(|name| name == SOUL || name == MEMORY);
    let in_bots = path
        .parent()
        .and_then(Path::parent)
        .and_then(Path::file_name)
        .is_some_and(|name| name == "bots");
    named && in_bots
}

/// A bot's name as given, trimmed, or why it cannot name one.
pub fn name(given: &str) -> Result<&str, &'static str> {
    let name = given.trim();
    if name.is_empty() || name.len() > MAX_NAME || name.chars().any(char::is_control) {
        return Err("A bot needs a name of 1–64 bytes on one line");
    }
    Ok(name)
}

/// Why `description` cannot describe a bot, if it cannot.
pub fn refuse_description(description: &str) -> Option<&'static str> {
    crate::project::refuse_description(description)
}

/// The description a new bot is given: the one typed, else its role's.
pub fn described(given: &str, role_id: Option<&str>) -> String {
    let given = given.trim();
    if !given.is_empty() {
        return given.to_owned();
    }
    role_id
        .and_then(role)
        .map_or_else(String::new, |role| role.description.to_owned())
}

/// The SOUL.md a new bot called `name` is given: its role's sections when it
/// has a role, with the description typed above the role's purpose, else
/// headings for the user to fill in.
pub fn starter_soul(name: &str, description: &str, role_id: Option<&str>) -> String {
    let description = description.trim();
    if let Some(role) = role_id.and_then(role) {
        let mut soul = role.soul.to_owned();
        if !description.is_empty() && description != role.description {
            soul = soul.replacen(
                "## Purpose\n\n",
                &format!("## Purpose\n\n{description}\n\n"),
                1,
            );
        }
        return format!("# {name}\n\n{soul}");
    }
    let purpose = if description.is_empty() {
        "<What this bot is for, and what it is not for.>".to_owned()
    } else {
        description.to_owned()
    };
    format!(
        "# {name}\n\n\
         ## Purpose\n\n{purpose}\n\n\
         ## Persona and tone\n\n<How it speaks and works with you.>\n\n\
         ## Boundaries\n\n<What it never does, and what it asks before doing.>\n"
    )
}

/// The MEMORY.md a new bot is given: empty but for its heading.
pub fn starter_memory(name: &str) -> String {
    format!("# What {name} remembers\n")
}

/// What a session started as `bot` is told before anything else: who it is,
/// from `soul`, what it remembers, from `memory`, where both files are, and
/// how to keep its memory. `writable` says whether it can write its home,
/// which a session kept from writing may not.
pub fn instructions(bot: &Bot, soul: &str, memory: &str, writable: bool) -> String {
    let mut told = format!(
        "You are the bot \"{}\" of this project. Your soul says who you are; follow it.\n\n\
         <soul path=\"{}\">\n{}\n</soul>\n\n\
         <memory path=\"{}\">\n{}\n</memory>\n\n",
        bot.name,
        bot.soul().display(),
        soul.trim_end(),
        bot.memory().display(),
        memory.trim_end(),
    );
    told.push_str(
        "Keep your memory curated: when you learn a durable fact, a decision, a preference of the \
         user or a lesson, write it into your MEMORY.md. Keep it short: rewrite and merge entries \
         rather than appending forever, and drop what no longer holds. Change your SOUL.md only \
         when the user asks you to.",
    );
    if writable {
        told.push_str(
            " Your session may be kept from writing elsewhere, and your editing tools may be \
             off; your home is writable all the same, so write MEMORY.md through your shell \
             when you cannot edit it.",
        );
    } else {
        told.push_str(
            " This session cannot write your home: tell the user what to add to your memory \
             instead.",
        );
    }
    told
}

/// What a session started as `bot` is told of the bot's own `skills`, or
/// nothing when it has none.
pub fn skills_note(bot: &Bot, skills: &[Skill]) -> String {
    if skills.is_empty() {
        return String::new();
    }
    let mut note = format!(
        "\n\nYou have skills of your own, procedures the user keeps in {}. When your work fits \
         one, read its SKILL.md and follow it:\n",
        bot.skills().display()
    );
    for skill in skills {
        note.push_str(&format!(
            "- {}: {} ({})\n",
            skill.name,
            skill.description,
            skill.path.display()
        ));
    }
    note
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bot() -> Bot {
        Bot {
            id: "b1".into(),
            project: "p1".into(),
            name: "Reviewer".into(),
            description: String::new(),
            role: None,
            profile: None,
            model: None,
            home: "/data/projects/p1/bots/b1".into(),
        }
    }

    #[test]
    fn a_bot_s_home_is_in_its_project_s_folder() {
        assert_eq!(
            home(Path::new("/data/projects"), "p1", "b1"),
            PathBuf::from("/data/projects/p1/bots/b1")
        );
        assert_eq!(
            bot().memory(),
            PathBuf::from("/data/projects/p1/bots/b1/MEMORY.md")
        );
        assert!(bot().is_home(Path::new("/data/projects/p1/bots/b1")));
        assert!(!bot().is_home(Path::new("/data/projects/p1")));
        let homeless = Bot {
            home: PathBuf::new(),
            ..bot()
        };
        assert!(!homeless.is_home(Path::new("")));
    }

    #[test]
    fn a_bot_s_soul_and_memory_are_told_from_other_markdown_files() {
        assert!(is_bot_file(&bot().soul()));
        assert!(is_bot_file(&bot().memory()));
        assert!(!is_bot_file(Path::new(
            "/data/projects/p1/bots/b1/notes.md"
        )));
        assert!(!is_bot_file(Path::new("/src/api/MEMORY.md")));
    }

    #[test]
    fn a_bot_s_name_is_one_short_line() {
        assert_eq!(name("  Reviewer "), Ok("Reviewer"));
        assert!(name("   ").is_err());
        assert!(name("two\nlines").is_err());
        assert!(name(&"x".repeat(65)).is_err());
        assert_eq!(name(&"x".repeat(64)).map(str::len), Ok(64));
    }

    #[test]
    fn a_new_bot_s_soul_has_headings_to_fill_and_its_purpose() {
        let soul = starter_soul("Reviewer", "Reviews pull requests", None);
        for heading in [
            "# Reviewer",
            "## Purpose",
            "## Persona and tone",
            "## Boundaries",
        ] {
            assert!(soul.contains(heading), "{heading} in {soul}");
        }
        assert!(soul.contains("Reviews pull requests"));
        assert!(starter_memory("Reviewer").starts_with("# "));
    }

    #[test]
    fn a_new_bot_with_a_role_starts_from_its_template_s_soul_and_description() {
        let soul = starter_soul("Rev", "", Some("reviewer"));
        assert!(soul.starts_with("# Rev\n\n## Purpose\n\n"), "{soul}");
        assert!(soul.contains("## Persona and tone") && soul.contains("## Boundaries"));
        assert!(!soul.contains('<'));
        let reviewer = role("reviewer").unwrap();
        assert_eq!(described("", Some("reviewer")), reviewer.description);
        assert_eq!(described("  Mine ", Some("reviewer")), "Mine");
        assert_eq!(described("", None), "");
        assert_eq!(described("", Some("unknown")), "");
    }

    #[test]
    fn a_typed_description_is_kept_above_the_template_s_purpose() {
        let soul = starter_soul("Rev", "Reviews the API repo", Some("reviewer"));
        let typed = soul.find("Reviews the API repo").unwrap();
        let template = soul.find("Review changes before they land").unwrap();
        assert!(soul.find("## Purpose").unwrap() < typed && typed < template);
        let same = starter_soul(
            "Rev",
            role("reviewer").unwrap().description,
            Some("reviewer"),
        );
        assert_eq!(same, starter_soul("Rev", "", Some("reviewer")));
    }

    #[test]
    fn a_bot_made_without_a_role_keeps_the_blank_headings() {
        let soul = starter_soul("Rev", "", None);
        assert!(soul.contains("<What this bot is for"), "{soul}");
        assert_eq!(starter_soul("Rev", "", Some("unknown")), soul);
    }

    #[test]
    fn a_skill_is_introduced_by_its_front_matter_or_its_folder() {
        let path = Path::new("/h/skills/release/SKILL.md");
        let full = skill(
            path,
            "---\nname: cut-release\ndescription: \"Cuts a release\"\n---\nSteps",
        )
        .unwrap();
        assert_eq!(full.name, "cut-release");
        assert_eq!(full.description, "Cuts a release");
        let bare = skill(path, "Just steps").unwrap();
        assert_eq!(
            (bare.name.as_str(), bare.description.as_str()),
            ("release", "")
        );
        assert_eq!(
            bot().skills(),
            PathBuf::from("/data/projects/p1/bots/b1/skills")
        );
    }

    #[test]
    fn a_bot_is_told_which_skills_it_has_and_where_they_lie() {
        assert_eq!(skills_note(&bot(), &[]), "");
        let skills = [skill(
            Path::new("/data/projects/p1/bots/b1/skills/release/SKILL.md"),
            "---\nname: release\ndescription: Cuts a release\n---\n",
        )
        .unwrap()];
        let told = skills_note(&bot(), &skills);
        for said in [
            "skills of your own",
            "release: Cuts a release",
            "/data/projects/p1/bots/b1/skills/release/SKILL.md",
        ] {
            assert!(told.contains(said), "{said} in {told}");
        }
    }

    #[test]
    fn a_bot_is_told_its_soul_then_its_memory_their_paths_and_to_keep_its_memory_curated() {
        let told = instructions(&bot(), "Be terse.\n", "The user prefers tabs.", true);
        let soul = told.find("Be terse.").unwrap();
        let memory = told.find("The user prefers tabs.").unwrap();
        assert!(soul < memory, "the soul comes first");
        for said in [
            "/data/projects/p1/bots/b1/SOUL.md",
            "/data/projects/p1/bots/b1/MEMORY.md",
            "curated",
            "rewrite",
            "only when the user asks",
            "through your shell",
        ] {
            assert!(told.contains(said), "{said} in {told}");
        }
        let unwritable = instructions(&bot(), "", "", false);
        assert!(unwritable.contains("cannot write your home"));
        assert!(!unwritable.contains("through your shell"));
    }
}
