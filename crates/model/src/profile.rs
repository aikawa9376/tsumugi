//! What a session starts from, as settings.toml names it: a profile, which
//! pins an agent, where the agent keeps its login and how it is launched.

pub mod earlier;

use std::collections::HashSet;
use std::fmt;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::Agent;
use crate::config::{
    AntigravityOptions, CodexOptions, CursorOptions, GenericOptions, Launch, OpenCodeOptions,
    PiOptions, SessionOptions,
};
use crate::usage::ShownLimits;

/// Why a string cannot be an id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidId(String);

impl fmt::Display for InvalidId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "`{}` is not a valid id: use lowercase letters, digits and `-`, starting with a letter or a digit, up to 64 characters",
            self.0
        )
    }
}

impl std::error::Error for InvalidId {}

/// Whether `id` keeps to the characters an id may hold: safe in a file name,
/// a terminal tag and a database column without quoting.
fn valid_id(id: &str) -> bool {
    id.len() <= 64
        && id
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

macro_rules! string_ids {
    ($($(#[$meta:meta])* $name:ident),+ $(,)?) => {$(
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, schemars::JsonSchema)]
        #[serde(try_from = "String", into = "String")]
        pub struct $name(String);

        impl $name {
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl FromStr for $name {
            type Err = InvalidId;

            fn from_str(value: &str) -> Result<Self, Self::Err> {
                if valid_id(value) {
                    Ok(Self(value.to_string()))
                } else {
                    Err(InvalidId(value.to_string()))
                }
            }
        }

        impl TryFrom<String> for $name {
            type Error = InvalidId;

            fn try_from(value: String) -> Result<Self, Self::Error> {
                value.parse()
            }
        }

        impl From<$name> for String {
            fn from(id: $name) -> Self {
                id.0
            }
        }
    )+};
}

string_ids!(
    /// A profile, kept when the profile is renamed.
    ProfileId,
);

impl ProfileId {
    /// The profile tsumugi comes with for `agent`.
    pub fn builtin(agent: Agent) -> Self {
        Self(agent.key().to_string())
    }

    /// How many characters a drawn id has.
    pub const RANDOM_LEN: usize = 8;

    /// The characters a drawn id is made of: lowercase letters and digits
    /// without those read as one another, `0` and `o`, `1`, `i` and `l`.
    pub const ALPHABET: &'static [u8] = b"23456789abcdefghjkmnpqrstuvwxyz";

    /// An id drawn at random, telling nothing of the profile; whether
    /// another profile has it is the caller's to check.
    pub fn random() -> Self {
        let bytes = uuid::Uuid::new_v4().into_bytes();
        let alphabet = Self::ALPHABET;
        Self(
            bytes[..Self::RANDOM_LEN]
                .iter()
                .map(|b| alphabet[usize::from(*b) % alphabet.len()] as char)
                .collect(),
        )
    }
}

/// The profile tsumugi comes with for the agent a session is when nothing says.
impl Default for ProfileId {
    fn default() -> Self {
        Self::builtin(Agent::default())
    }
}

/// How sessions of a profile run, in the terms of its agent alone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentOptions {
    Claude(SessionOptions),
    Codex(CodexOptions),
    Pi(PiOptions),
    OpenCode(OpenCodeOptions),
    Cursor(CursorOptions),
    Antigravity(AntigravityOptions),
    Generic(GenericOptions),
}

impl AgentOptions {
    /// `agent`'s options with nothing chosen.
    pub fn of(agent: Agent) -> Self {
        match agent {
            Agent::Claude => Self::Claude(SessionOptions::default()),
            Agent::Codex => Self::Codex(CodexOptions::default()),
            Agent::Pi => Self::Pi(PiOptions::default()),
            Agent::OpenCode => Self::OpenCode(OpenCodeOptions::default()),
            Agent::Cursor => Self::Cursor(CursorOptions::default()),
            Agent::Antigravity => Self::Antigravity(AntigravityOptions::default()),
            Agent::Generic => Self::Generic(GenericOptions::default()),
        }
    }

    pub fn agent(&self) -> Agent {
        match self {
            Self::Claude(_) => Agent::Claude,
            Self::Codex(_) => Agent::Codex,
            Self::Pi(_) => Agent::Pi,
            Self::OpenCode(_) => Agent::OpenCode,
            Self::Cursor(_) => Agent::Cursor,
            Self::Antigravity(_) => Agent::Antigravity,
            Self::Generic(_) => Agent::Generic,
        }
    }

    /// The model sessions start with, in the agent's own terms; empty for
    /// the agent's own choice.
    pub fn model(&self) -> &str {
        match self {
            Self::Claude(options) => &options.model,
            Self::Codex(options) => &options.model,
            Self::Pi(options) => &options.model,
            Self::OpenCode(options) => &options.model,
            Self::Cursor(options) => &options.model,
            Self::Antigravity(options) => &options.model,
            Self::Generic(options) => &options.model,
        }
    }

    pub fn model_mut(&mut self) -> &mut String {
        match self {
            Self::Claude(options) => &mut options.model,
            Self::Codex(options) => &mut options.model,
            Self::Pi(options) => &mut options.model,
            Self::OpenCode(options) => &mut options.model,
            Self::Cursor(options) => &mut options.model,
            Self::Antigravity(options) => &mut options.model,
            Self::Generic(options) => &mut options.model,
        }
    }

    /// The reasoning effort sessions start with, under the name the agent
    /// gives it; none for an agent with no effort option of its own.
    pub fn effort_mut(&mut self) -> Option<&mut String> {
        match self {
            Self::Claude(options) => Some(&mut options.effort),
            Self::Codex(options) => Some(&mut options.reasoning_effort),
            Self::Pi(options) => Some(&mut options.thinking),
            Self::Antigravity(options) => Some(&mut options.effort),
            Self::OpenCode(_) | Self::Cursor(_) | Self::Generic(_) => None,
        }
    }

    /// Claude Code's options; none for another agent's.
    pub fn claude(&self) -> Option<&SessionOptions> {
        match self {
            Self::Claude(options) => Some(options),
            _ => None,
        }
    }

    pub fn claude_mut(&mut self) -> Option<&mut SessionOptions> {
        match self {
            Self::Claude(options) => Some(options),
            _ => None,
        }
    }

    /// Codex's options; none for another agent's.
    pub fn codex(&self) -> Option<&CodexOptions> {
        match self {
            Self::Codex(options) => Some(options),
            _ => None,
        }
    }

    pub fn codex_mut(&mut self) -> Option<&mut CodexOptions> {
        match self {
            Self::Codex(options) => Some(options),
            _ => None,
        }
    }

    /// Pi's options; none for another agent's.
    pub fn pi(&self) -> Option<&PiOptions> {
        match self {
            Self::Pi(options) => Some(options),
            _ => None,
        }
    }

    pub fn pi_mut(&mut self) -> Option<&mut PiOptions> {
        match self {
            Self::Pi(options) => Some(options),
            _ => None,
        }
    }

    /// OpenCode's options; none for another agent's.
    pub fn opencode(&self) -> Option<&OpenCodeOptions> {
        match self {
            Self::OpenCode(options) => Some(options),
            _ => None,
        }
    }

    pub fn opencode_mut(&mut self) -> Option<&mut OpenCodeOptions> {
        match self {
            Self::OpenCode(options) => Some(options),
            _ => None,
        }
    }

    /// Cursor CLI's options; none for another agent's.
    pub fn cursor(&self) -> Option<&CursorOptions> {
        match self {
            Self::Cursor(options) => Some(options),
            _ => None,
        }
    }

    pub fn cursor_mut(&mut self) -> Option<&mut CursorOptions> {
        match self {
            Self::Cursor(options) => Some(options),
            _ => None,
        }
    }

    /// Antigravity's options; none for another agent's.
    pub fn antigravity(&self) -> Option<&AntigravityOptions> {
        match self {
            Self::Antigravity(options) => Some(options),
            _ => None,
        }
    }

    pub fn antigravity_mut(&mut self) -> Option<&mut AntigravityOptions> {
        match self {
            Self::Antigravity(options) => Some(options),
            _ => None,
        }
    }

    /// A command agent's options; none for another agent's.
    pub fn generic(&self) -> Option<&GenericOptions> {
        match self {
            Self::Generic(options) => Some(options),
            _ => None,
        }
    }

    pub fn generic_mut(&mut self) -> Option<&mut GenericOptions> {
        match self {
            Self::Generic(options) => Some(options),
            _ => None,
        }
    }
}

/// What a session is started from: an agent, where it keeps its login, how
/// it is launched and the agent's own options.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(try_from = "ProfileEntry", into = "ProfileEntry")]
pub struct AgentProfile {
    pub id: ProfileId,
    pub name: String,
    /// The folder of the profile's own its agent keeps its login, history and
    /// settings in; none for the agent's own environment, shared with the
    /// terminal.
    pub home: Option<PathBuf>,
    pub launch: Launch,
    pub options: AgentOptions,
    /// Whether the account's usage limits are asked of the agent; off, the
    /// account is never queried, and the usage view says so.
    pub poll_usage: bool,
    /// Which of the account's usage limits the details panel shows for this
    /// profile.
    pub usage_limits: ShownLimits,
}

impl AgentProfile {
    /// The profile tsumugi comes with for `agent`: the CLI's own environment,
    /// started as its own settings say.
    pub fn builtin(agent: Agent) -> Self {
        Self {
            id: ProfileId::builtin(agent),
            name: agent.label().to_string(),
            home: None,
            launch: Launch::default(),
            options: AgentOptions::of(agent),
            poll_usage: true,
            usage_limits: ShownLimits::ALL,
        }
    }

    pub fn agent(&self) -> Agent {
        self.options.agent()
    }

    /// What the user calls the profile: its name, or its id when it has none.
    pub fn label(&self) -> &str {
        match self.name.trim() {
            "" => self.id.as_str(),
            name => name,
        }
    }

    /// Claude Code's options, for a Claude Code profile.
    pub fn claude(&self) -> Option<&SessionOptions> {
        self.options.claude()
    }

    pub fn claude_mut(&mut self) -> Option<&mut SessionOptions> {
        self.options.claude_mut()
    }

    /// Codex's options, for a Codex profile.
    pub fn codex(&self) -> Option<&CodexOptions> {
        self.options.codex()
    }

    pub fn codex_mut(&mut self) -> Option<&mut CodexOptions> {
        self.options.codex_mut()
    }

    /// Pi's options, for a Pi profile.
    pub fn pi(&self) -> Option<&PiOptions> {
        self.options.pi()
    }

    pub fn pi_mut(&mut self) -> Option<&mut PiOptions> {
        self.options.pi_mut()
    }

    /// OpenCode's options, for an OpenCode profile.
    pub fn opencode(&self) -> Option<&OpenCodeOptions> {
        self.options.opencode()
    }

    pub fn opencode_mut(&mut self) -> Option<&mut OpenCodeOptions> {
        self.options.opencode_mut()
    }

    /// Antigravity's options, for an Antigravity profile.
    pub fn antigravity(&self) -> Option<&AntigravityOptions> {
        self.options.antigravity()
    }

    pub fn antigravity_mut(&mut self) -> Option<&mut AntigravityOptions> {
        self.options.antigravity_mut()
    }
}

/// A profile as settings.toml writes it.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct ProfileEntry {
    /// The profile's id, a key kept when it is renamed and never shown:
    /// lowercase letters, digits and `-`; drawn at random for a new profile.
    id: ProfileId,
    /// What the profile is called; empty for its id.
    #[serde(default)]
    name: String,
    /// The agent it starts, `claude`, `codex`, `pi`, `opencode`, `cursor`,
    /// `antigravity` or `generic`, any other command-line agent, whose program
    /// is `launch.command`.
    agent: Agent,
    /// The folder of its own its agent keeps its login, history and settings
    /// in, as an absolute path without `~`, `.` or `..` and with no `/`
    /// doubled or at its end, which no other profile names; it is fixed when
    /// the login is made, since the CLIs tell logins apart by it as it is
    /// written. Left out, the agent runs in its own environment, shared with
    /// the terminal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    home: Option<PathBuf>,
    /// The connection files written before profiles owned their logins name;
    /// read by [`earlier`] alone.
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    connection: Option<String>,
    /// How its agent is started; an empty command runs the agent's own program.
    #[serde(default)]
    launch: Launch,
    /// Whether the account's usage limits are asked of the agent; `false`
    /// stops every query for this login. Left out, they are asked.
    #[serde(default = "polled", skip_serializing_if = "is_polled")]
    poll_usage: bool,
    /// Which of the account's usage limits the details panel shows for this
    /// profile; left out, every limit reported is shown.
    #[serde(default, skip_serializing_if = "ShownLimits::is_all")]
    usage_limits: ShownLimits,
    /// Claude Code's model, permission mode and tools denied, for a `claude`
    /// profile; what is left empty is Claude Code's own choice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    claude: Option<SessionOptions>,
    /// Codex's model and reasoning effort, approval policy and sandbox, for a
    /// `codex` profile; empty values leave Codex's own settings in effect.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    codex: Option<CodexOptions>,
    /// Pi's model as `provider/id`, thinking level and tools, for a `pi`
    /// profile; empty values leave Pi's own settings in effect.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pi: Option<PiOptions>,
    /// OpenCode's model as `provider/model`, the agent it starts as, its
    /// permission rules and whether it approves on its own, for an `opencode`
    /// profile; empty values leave OpenCode's own settings in effect.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    opencode: Option<OpenCodeOptions>,
    /// Cursor CLI's model, mode and sandbox, for a `cursor` profile; empty
    /// values leave Cursor's own settings in effect.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cursor: Option<CursorOptions>,
    /// Antigravity's model, reasoning effort, mode and sandbox, for an
    /// `antigravity` profile; empty values leave Antigravity's own settings in
    /// effect.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    antigravity: Option<AntigravityOptions>,
    /// How the first prompt reaches a command agent, for a `generic`
    /// profile, which names its program in `launch.command`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    generic: Option<GenericOptions>,
    /// Whether files written while profiles were archived rather than
    /// deleted kept it for the sessions that ran from it alone; read by
    /// [`earlier`] alone.
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    archived: bool,
}

fn polled() -> bool {
    true
}

fn is_polled(polled: &bool) -> bool {
    *polled
}

impl TryFrom<ProfileEntry> for AgentProfile {
    type Error = String;

    fn try_from(entry: ProfileEntry) -> Result<Self, Self::Error> {
        match entry.connection {
            Some(connection) => Err(format!(
                "profile `{}` names connection `{connection}`, which settings name no more; give it a `home` of its own, or leave it out for its agent's own environment",
                entry.id
            )),
            None => entry.profile(),
        }
    }
}

impl ProfileEntry {
    /// The profile as written, whatever connection it names.
    fn profile(self) -> Result<AgentProfile, String> {
        let agent = self.agent;
        if agent == Agent::Generic && self.home.is_some() {
            return Err(format!(
                "profile `{}` starts a command agent, which keeps no login of its own: leave `home` out",
                self.id
            ));
        }
        if agent == Agent::Antigravity && self.home.is_some() {
            return Err(format!(
                "profile `{}` starts Antigravity, which keeps no login of its own: leave `home` out",
                self.id
            ));
        }
        let held = [
            (Agent::Claude, self.claude.is_some()),
            (Agent::Codex, self.codex.is_some()),
            (Agent::Pi, self.pi.is_some()),
            (Agent::OpenCode, self.opencode.is_some()),
            (Agent::Cursor, self.cursor.is_some()),
            (Agent::Antigravity, self.antigravity.is_some()),
            (Agent::Generic, self.generic.is_some()),
        ];
        if let Some((other, _)) = held.iter().find(|(a, held)| *held && *a != agent) {
            return Err(format!(
                "profile `{}` starts {} and cannot hold options for {}",
                self.id,
                agent.label(),
                other.label()
            ));
        }
        let options = match agent {
            Agent::Claude => AgentOptions::Claude(self.claude.unwrap_or_default()),
            Agent::Codex => AgentOptions::Codex(self.codex.unwrap_or_default()),
            Agent::Pi => AgentOptions::Pi(self.pi.unwrap_or_default()),
            Agent::OpenCode => AgentOptions::OpenCode(self.opencode.unwrap_or_default()),
            Agent::Cursor => AgentOptions::Cursor(self.cursor.unwrap_or_default()),
            Agent::Antigravity => AgentOptions::Antigravity(self.antigravity.unwrap_or_default()),
            Agent::Generic => AgentOptions::Generic(self.generic.unwrap_or_default()),
        };
        Ok(AgentProfile {
            home: self.home,
            id: self.id,
            name: self.name,
            launch: self.launch,
            options,
            poll_usage: self.poll_usage,
            usage_limits: self.usage_limits,
        })
    }
}

impl From<AgentProfile> for ProfileEntry {
    fn from(profile: AgentProfile) -> Self {
        let agent = profile.agent();
        let (mut claude, mut codex, mut pi, mut opencode, mut cursor, mut antigravity, mut generic) =
            (None, None, None, None, None, None, None);
        match profile.options {
            AgentOptions::Claude(options) => claude = Some(options),
            AgentOptions::Codex(options) => codex = Some(options),
            AgentOptions::Pi(options) => pi = Some(options),
            AgentOptions::OpenCode(options) => opencode = Some(options),
            AgentOptions::Cursor(options) => cursor = Some(options),
            AgentOptions::Antigravity(options) => antigravity = Some(options),
            AgentOptions::Generic(options) => generic = Some(options),
        }
        Self {
            id: profile.id,
            name: profile.name,
            agent,
            home: profile.home,
            connection: None,
            launch: profile.launch,
            poll_usage: profile.poll_usage,
            usage_limits: profile.usage_limits,
            claude,
            codex,
            pi,
            opencode,
            cursor,
            antigravity,
            generic,
            archived: false,
        }
    }
}

/// Whether a profile's CLI says it is logged in where the profile runs it,
/// as it answered when asked; tsumugi never takes a login for granted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LoginStanding {
    LoggedIn,
    LoggedOut,
    /// The CLI answered in a way that tells neither.
    Unknown,
    /// The CLI is not installed where it is started from.
    Missing,
}

impl LoginStanding {
    pub fn label(self) -> &'static str {
        match self {
            Self::LoggedIn => "Logged in",
            Self::LoggedOut => "Not logged in",
            Self::Unknown => "Unknown",
            Self::Missing => "CLI not found",
        }
    }
}

/// Whether `profiles` hold together, with `default` naming the profile a
/// session starts from when nothing else is named; why not otherwise.
pub fn check(default: &ProfileId, profiles: &[AgentProfile]) -> Result<(), String> {
    let mut seen = HashSet::new();
    for profile in profiles {
        if !seen.insert(&profile.id) {
            return Err(format!("profile `{}` is defined twice", profile.id));
        }
    }
    for (at, profile) in profiles.iter().enumerate() {
        let Some(home) = &profile.home else {
            continue;
        };
        if !plain_absolute(home) {
            return Err(format!(
                "profile `{}` needs an absolute path as its home, written without `~`, `.` or `..` and with no `/` doubled or at its end",
                profile.id
            ));
        }
        if let Some(other) = profiles[..at]
            .iter()
            .find(|p| p.home.as_ref() == Some(home))
        {
            return Err(format!(
                "profiles `{}` and `{}` both keep their login in {}; each profile needs a home of its own",
                other.id,
                profile.id,
                home.display()
            ));
        }
    }
    if profiles.iter().any(|p| &p.id == default) {
        Ok(())
    } else {
        Err(format!("profile `{default}` is not defined"))
    }
}

/// Whether `home` is an absolute path written the one way: the agents' programs
/// tell logins apart by the directory's name as it is written, so any other
/// spelling of the same directory would be another login.
pub(crate) fn plain_absolute(home: &Path) -> bool {
    let Some(text) = home.to_str() else {
        return false;
    };
    // A Windows path starts at its drive, and either slash parts it.
    let (text, separator): (&str, fn(char) -> bool) = if cfg!(windows) {
        let past_drive = match text.as_bytes() {
            [drive, b':', ..] if drive.is_ascii_alphabetic() => &text[2..],
            _ => text,
        };
        (past_drive, |c| c == '/' || c == '\\')
    } else {
        (text, |c| c == '/')
    };
    text.len() > 1
        && text.starts_with(separator)
        && !text.ends_with(separator)
        && !text.contains('~')
        && text[1..]
            .split(separator)
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::profile;

    fn id(text: &str) -> ProfileId {
        text.parse().unwrap()
    }

    #[test]
    fn an_agent_s_options_are_handed_out_only_for_that_agent() {
        let mut pi = AgentOptions::of(Agent::Pi);
        assert!(pi.pi().is_some());
        assert!(pi.claude().is_none() && pi.codex().is_none() && pi.opencode().is_none());
        pi.pi_mut().unwrap().model = "ollama/qwen3".into();
        assert_eq!(pi.model(), "ollama/qwen3");
        assert!(pi.claude_mut().is_none() && pi.codex_mut().is_none());
        assert!(pi.opencode_mut().is_none());
        for agent in Agent::ALL {
            let options = AgentOptions::of(agent);
            let held = [
                options.claude().is_some(),
                options.codex().is_some(),
                options.pi().is_some(),
                options.opencode().is_some(),
                options.cursor().is_some(),
                options.antigravity().is_some(),
                options.generic().is_some(),
            ];
            assert_eq!(held.iter().filter(|h| **h).count(), 1, "{agent:?}");
        }
    }

    #[test]
    fn a_drawn_id_is_a_short_valid_key_that_tells_nothing_and_is_no_agent_s() {
        let drawn: HashSet<ProfileId> = (0..200).map(|_| ProfileId::random()).collect();
        assert_eq!(drawn.len(), 200);
        for id in &drawn {
            assert_eq!(id.as_str().len(), ProfileId::RANDOM_LEN, "{id}");
            assert!(id.as_str().parse::<ProfileId>().is_ok(), "{id}");
            assert!(Agent::parse(id.as_str()).is_none(), "{id}");
            assert!(
                id.as_str()
                    .bytes()
                    .all(|b| ProfileId::ALPHABET.contains(&b)),
                "{id}"
            );
        }
    }

    #[test]
    fn an_id_is_lowercase_letters_digits_and_hyphens_starting_with_a_letter_or_digit() {
        for good in ["claude", "claude-work", "2nd", "a"] {
            assert!(good.parse::<ProfileId>().is_ok(), "{good}");
        }
        for bad in [
            "",
            "Claude",
            "-work",
            "a_b",
            "a b",
            "a/b",
            "ü",
            &"a".repeat(65),
        ] {
            assert!(bad.parse::<ProfileId>().is_err(), "{bad}");
        }
        let error = "Work".parse::<ProfileId>().unwrap_err().to_string();
        assert!(error.contains("`Work` is not a valid id"), "{error}");
    }

    #[test]
    fn a_built_in_profile_starts_its_agent_in_its_own_environment_as_the_cli_says() {
        let codex = AgentProfile::builtin(Agent::Codex);
        assert_eq!(codex.id.as_str(), "codex");
        assert_eq!(codex.label(), "Codex");
        assert_eq!(codex.home, None);
        assert_eq!(codex.codex(), Some(&CodexOptions::default()));
        assert_eq!(codex.claude(), None);
        assert_eq!(codex.launch, Launch::default());
    }

    #[test]
    fn a_profile_left_unnamed_is_called_by_its_id() {
        let unnamed = AgentProfile {
            name: " ".into(),
            ..profile("review", Agent::Codex).build()
        };
        assert_eq!(unnamed.label(), "review");
    }

    #[test]
    fn a_profile_holds_options_for_its_own_agent_only() {
        let read = |text: &str| serde_json::from_str::<AgentProfile>(text);
        let claude = read(r#"{"id":"p","agent":"claude","claude":{"model":"opus"}}"#).unwrap();
        assert_eq!(claude.claude().unwrap().model, "opus");
        // Options left out are the agent's with nothing chosen.
        let codex = read(r#"{"id":"p","agent":"codex"}"#).unwrap();
        assert_eq!(codex.codex(), Some(&CodexOptions::default()));
        let error = read(r#"{"id":"p","agent":"claude","codex":{"model":"x"}}"#)
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("profile `p` starts Claude Code and cannot hold options for Codex"),
            "{error}"
        );
        assert!(read(r#"{"id":"p","agent":"claude","colour":"red"}"#).is_err());
    }

    #[test]
    fn an_opencode_profile_holds_its_model_agent_permission_rules_and_auto_approval() {
        use crate::config::{OpenCodeOptions, OpenCodeRule};
        let read = |text: &str| serde_json::from_str::<AgentProfile>(text);
        let opencode = read(
            r#"{"id":"o","agent":"opencode","opencode":{"model":"ollama/qwen3:8b","agent":"plan","auto":true,
                "permissions":[{"action":"bash","resource":"git *","effect":"allow"}]}}"#,
        )
        .unwrap();
        assert_eq!(
            opencode.opencode(),
            Some(&OpenCodeOptions {
                model: "ollama/qwen3:8b".into(),
                agent: "plan".into(),
                permissions: vec![OpenCodeRule {
                    action: "bash".into(),
                    resource: "git *".into(),
                    effect: "allow".into(),
                }],
                auto: true,
            })
        );
        assert_eq!(opencode.options.model(), "ollama/qwen3:8b");
        assert_eq!(opencode.pi(), None);
        let written = serde_json::to_value(&opencode).unwrap();
        assert_eq!(written["opencode"]["agent"], "plan");
        assert_eq!(written.get("pi"), None);
        assert_eq!(
            serde_json::from_value::<AgentProfile>(written).unwrap(),
            opencode
        );
        let error = read(r#"{"id":"o","agent":"opencode","pi":{}}"#)
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("profile `o` starts OpenCode and cannot hold options for Pi"),
            "{error}"
        );
        assert!(read(r#"{"id":"o","agent":"opencode","opencode":{"tools":[]}}"#).is_err());
        let builtin = AgentProfile::builtin(Agent::OpenCode);
        assert_eq!(
            (builtin.id.as_str(), builtin.label()),
            ("opencode", "OpenCode")
        );
        assert_eq!(builtin.opencode(), Some(&OpenCodeOptions::default()));
    }

    #[test]
    fn a_pi_profile_holds_its_model_thinking_and_tools() {
        let read = |text: &str| serde_json::from_str::<AgentProfile>(text);
        let pi = read(
            r#"{"id":"p","agent":"pi","pi":{"model":"ollama/qwen3","thinking":"high","tools":["read","grep"]}}"#,
        )
        .unwrap();
        assert_eq!(
            pi.pi(),
            Some(&PiOptions {
                model: "ollama/qwen3".into(),
                thinking: "high".into(),
                tools: vec!["read".into(), "grep".into()],
            })
        );
        assert_eq!(pi.claude(), None);
        assert_eq!(pi.codex(), None);
        let written = serde_json::to_value(&pi).unwrap();
        assert_eq!(written["pi"]["model"], "ollama/qwen3");
        assert_eq!(written.get("codex"), None);
        assert_eq!(serde_json::from_value::<AgentProfile>(written).unwrap(), pi);
        let error = read(r#"{"id":"p","agent":"pi","codex":{"model":"x"}}"#)
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("profile `p` starts Pi and cannot hold options for Codex"),
            "{error}"
        );
        let error = read(r#"{"id":"p","agent":"codex","pi":{}}"#)
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("profile `p` starts Codex and cannot hold options for Pi"),
            "{error}"
        );
        assert!(read(r#"{"id":"p","agent":"pi","pi":{"approval_policy":"never"}}"#).is_err());
        let builtin = AgentProfile::builtin(Agent::Pi);
        assert_eq!((builtin.id.as_str(), builtin.label()), ("pi", "Pi"));
        assert_eq!(builtin.pi(), Some(&PiOptions::default()));
    }

    #[test]
    fn an_antigravity_profile_holds_its_model_effort_mode_and_sandbox_with_no_home() {
        let read = |text: &str| serde_json::from_str::<AgentProfile>(text);
        let agy = read(
            r#"{"id":"a","agent":"antigravity","antigravity":{"model":"gemini-4-neon-high","effort":"high","mode":"plan","sandbox":true}}"#,
        )
        .unwrap();
        assert_eq!(
            agy.antigravity(),
            Some(&AntigravityOptions {
                model: "gemini-4-neon-high".into(),
                effort: "high".into(),
                mode: "plan".into(),
                sandbox: true,
            })
        );
        assert_eq!(agy.options.model(), "gemini-4-neon-high");
        assert_eq!(agy.claude(), None);
        let written = serde_json::to_value(&agy).unwrap();
        assert_eq!(written["antigravity"]["effort"], "high");
        assert_eq!(written["antigravity"]["sandbox"], true);
        assert_eq!(written.get("cursor"), None);
        assert_eq!(
            serde_json::from_value::<AgentProfile>(written).unwrap(),
            agy
        );
        let error = read(r#"{"id":"a","agent":"antigravity","home":"/w"}"#)
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("profile `a` starts Antigravity, which keeps no login of its own"),
            "{error}"
        );
        let error = read(r#"{"id":"a","agent":"antigravity","cursor":{}}"#)
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("profile `a` starts Antigravity and cannot hold options for Cursor"),
            "{error}"
        );
        let builtin = AgentProfile::builtin(Agent::Antigravity);
        assert_eq!(
            (builtin.id.as_str(), builtin.label()),
            ("antigravity", "Antigravity")
        );
        assert_eq!(builtin.antigravity(), Some(&AntigravityOptions::default()));
    }

    #[test]
    fn a_profile_in_its_agent_s_own_environment_is_written_without_a_home() {
        let own = profile("p", Agent::Claude).build();
        let written = serde_json::to_value(&own).unwrap();
        assert_eq!(written.get("home"), None);
        assert_eq!(written.get("connection"), None);
        assert_eq!(written.get("archived"), None);
        assert_eq!(
            serde_json::from_value::<AgentProfile>(written).unwrap(),
            own
        );
        let apart = profile("p", Agent::Claude).home("/w").build();
        let written = serde_json::to_value(&apart).unwrap();
        assert_eq!(written["home"], "/w");
        assert_eq!(
            serde_json::from_value::<AgentProfile>(written).unwrap(),
            apart
        );
    }

    #[test]
    fn a_profile_shows_all_usage_limits_by_default_and_writes_them_only_when_filtered() {
        let builtin = AgentProfile::builtin(Agent::Claude);
        assert_eq!(builtin.usage_limits, ShownLimits::ALL);
        let written = serde_json::to_value(&builtin).unwrap();
        assert_eq!(written.get("usage_limits"), None);

        let filtered: AgentProfile =
            serde_json::from_str(r#"{"id":"p","agent":"claude","usage_limits":{"models":false}}"#)
                .unwrap();
        assert_eq!(
            filtered.usage_limits,
            ShownLimits {
                session: true,
                week: true,
                models: false,
            }
        );
        let written = serde_json::to_value(&filtered).unwrap();
        assert_eq!(
            written["usage_limits"],
            serde_json::json!({"session": true, "week": true, "models": false})
        );
        assert_eq!(
            serde_json::from_value::<AgentProfile>(written).unwrap(),
            filtered
        );
    }

    #[test]
    fn profiles_that_hold_together_pass() {
        let profiles = [
            AgentProfile::builtin(Agent::Claude),
            profile("claude-work", Agent::Claude).home("/w").build(),
            profile("codex-review", Agent::Codex).home("/c").build(),
        ];
        assert_eq!(check(&id("claude-work"), &profiles), Ok(()));
    }

    #[test]
    fn profiles_that_do_not_hold_together_say_why() {
        let claude = || profile("claude", Agent::Claude);
        let refused = |default: &str, profiles: Vec<AgentProfile>, why: &str| {
            let error = check(&id(default), &profiles).unwrap_err();
            assert!(error.contains(why), "{error} does not say {why}");
        };
        refused(
            "claude",
            vec![claude().build(), claude().build()],
            "profile `claude` is defined twice",
        );
        for home in [
            "",
            "/",
            "relative/dir",
            "~/claude",
            "/Users/me/~work",
            "/Users/me/work/",
            "/Users/me//work",
            "/Users/me/./work",
            "/Users/me/../me/work",
        ] {
            refused(
                "claude",
                vec![claude().home(home).build()],
                "profile `claude` needs an absolute path as its home",
            );
        }
        // Whatever agent, no two share a login.
        refused(
            "claude",
            vec![
                claude().home("/w").build(),
                profile("codex", Agent::Codex).home("/w").build(),
            ],
            "profiles `claude` and `codex` both keep their login in /w",
        );
        refused(
            "other",
            vec![claude().build()],
            "profile `other` is not defined",
        );
    }

    #[cfg(windows)]
    #[test]
    fn on_windows_a_home_may_start_at_its_drive_with_either_slash() {
        for home in [r"C:\Users\me\work", "C:/Users/me/work", r"d:\work"] {
            assert!(plain_absolute(Path::new(home)), "{home}");
        }
        for home in [
            r"C:\",
            "C:",
            "C:work",
            r"C:\Users\me\",
            r"C:\Users\me\\work",
            r"C:\Users/\me",
            r"C:\Users\.\me",
            r"C:\Users\..\me",
            r"C:\Users\me\~work",
            r"\\server\share\me",
        ] {
            assert!(!plain_absolute(Path::new(home)), "{home}");
        }
    }
}
