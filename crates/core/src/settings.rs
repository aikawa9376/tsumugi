//! The window's settings as `settings.toml` writes them: what each one is,
//! what it is when the file does not say, and what is brought within reason.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub use tsumugi_protocol::ThemeKind;

pub use tsumugi_model::Agent;
pub use tsumugi_model::config::CodexOptions;
pub use tsumugi_model::config::{Launch, SessionOptions, ShellLaunch, UsageSettings};
pub use tsumugi_model::profile::{AgentOptions, AgentProfile, ProfileId};

/// What becomes of the sessions and terminals a terminal host took with it
/// when it went: restarted, crashed or with the machine.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum RestoreSessions {
    /// The window offers to bring them back.
    #[default]
    Ask,
    /// They come back at once.
    Always,
    /// They are let go; Resume Conversation still finds each conversation.
    Never,
}

impl RestoreSessions {
    pub fn name(self) -> &'static str {
        match self {
            RestoreSessions::Ask => "ask",
            RestoreSessions::Always => "always",
            RestoreSessions::Never => "never",
        }
    }
}

/// How the tab switcher orders the tabs it lists.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum TabSwitchOrder {
    /// By when each was shown last, the tab shown now first.
    #[default]
    Mru,
    /// In the order of the tabs.
    Sequential,
}

/// Which Option keys count as Alt, sending Meta, in a console; the others type
/// what macOS makes of the key with Option, as `Option-2` typing `™`.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum OptionAsAlt {
    #[default]
    Both,
    Left,
    Right,
    None,
}

impl OptionAsAlt {
    pub fn name(self) -> &'static str {
        match self {
            OptionAsAlt::Both => "both",
            OptionAsAlt::Left => "left",
            OptionAsAlt::Right => "right",
            OptionAsAlt::None => "none",
        }
    }
}

/// Which of the light and the dark theme is drawn.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

impl Appearance {
    pub fn name(self) -> &'static str {
        match self {
            Appearance::System => "system",
            Appearance::Light => "light",
            Appearance::Dark => "dark",
        }
    }
}

/// The theme drawn in a light appearance when the settings name none.
pub const LIGHT_THEME: &str = "Solarized Light";

/// The theme drawn in a dark appearance when the settings name none.
pub const DARK_THEME: &str = "Solarized Dark";

/// How much the details panel reads and shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct DetailsSettings {
    /// The changes Log lists.
    pub log_commits: usize,
    /// The lines of a diff shown before it is cut.
    pub diff_lines: usize,
    /// The links of each kind the overview keeps, the newest, up to 1000.
    pub links_kept: usize,
    /// The links of each kind the overview shows before a row that shows them
    /// all.
    pub links_shown: usize,
    /// The seconds Capture the screen later waits before it captures, from
    /// 1 to 60.
    pub capture_delay_seconds: u32,
}

impl Default for DetailsSettings {
    fn default() -> Self {
        Self {
            log_commits: 50,
            diff_lines: 2000,
            links_kept: 100,
            links_shown: 5,
            capture_delay_seconds: 5,
        }
    }
}

impl DetailsSettings {
    /// How long Capture the screen later waits before it captures.
    pub fn capture_delay(&self) -> std::time::Duration {
        std::time::Duration::from_secs(u64::from(self.capture_delay_seconds.clamp(1, 60)))
    }
}

/// Where web links open and how long a hidden page stays loaded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct BrowserSettings {
    /// Open the web links of conversations, pull requests, issues and
    /// documents in a page of Tsumugi's browser rather than in the system's.
    /// Holding Shift and Ctrl (Shift and Cmd on macOS) while pressing a link
    /// sends that one link to the system's browser.
    pub open_links_in_app: bool,
    /// Let that modifier send a link to the other browser than the one
    /// `open_links_in_app` chooses: with links opening in the system's browser,
    /// it opens that one link in Tsumugi's.
    pub modifier_inverts: bool,
    /// Free the memory of pages that have gone unviewed for
    /// `memory_saver_hours`. A freed page keeps its address, its scroll
    /// position and the address being typed, and loads again when it is
    /// shown. A page an agent is using, or one with unsent input, is kept.
    pub memory_saver: bool,
    /// How many hours a page that is not shown goes unviewed before it is
    /// freed, from 1 to 168.
    pub memory_saver_hours: u32,
}

impl Default for BrowserSettings {
    fn default() -> Self {
        Self {
            open_links_in_app: false,
            modifier_inverts: false,
            memory_saver: true,
            memory_saver_hours: 4,
        }
    }
}

impl BrowserSettings {
    /// How long a page goes unviewed before it is freed, none when pages are
    /// not freed.
    pub fn memory_saver_idle(&self) -> Option<std::time::Duration> {
        self.memory_saver.then(|| {
            std::time::Duration::from_secs(u64::from(self.memory_saver_hours.clamp(1, 168)) * 3600)
        })
    }
}

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum Osc52 {
    #[default]
    Write,
    Disabled,
}

impl Osc52 {
    fn is_write(&self) -> bool {
        *self == Self::Write
    }
}

/// How the console is drawn and takes keys.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct ConsoleSettings {
    /// Which Option keys send Alt to what runs there, `both`, `left`, `right` or
    /// `none`, the others typing what macOS makes of the key.
    pub option_as_alt: OptionAsAlt,
    /// Whether the cursor blinks when the program lets it.
    pub cursor_blink: bool,
    /// Show a brief trail behind the console and Neovim cursor when it jumps across cells.
    #[serde(skip_serializing_if = "is_enabled")]
    pub cursor_trail: bool,
    /// Terminal clipboard access in the egui window: `write` (default, text up to 1 MiB) or `disabled`. Never grants reads.
    #[serde(skip_serializing_if = "Osc52::is_write")]
    pub osc52: Osc52,
    /// Enable console ligatures and OpenType features in the egui window (default true).
    #[serde(skip_serializing_if = "is_enabled")]
    pub ligatures: bool,
    /// Four-character OpenType tags, prefixed with `-` to disable. Empty uses `calt` and `liga`.
    #[serde(
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "read_features"
    )]
    pub font_features: Vec<String>,
    /// The least contrast of console text with its background in the egui
    /// window, as a WCAG ratio from 1 to 21: text nearer to it is lightened or
    /// darkened, whatever way its colour was chosen. 1, the default, leaves
    /// every colour alone. Faint text is changed less, and box drawing not at all.
    #[serde(
        skip_serializing_if = "is_any_contrast",
        deserialize_with = "read_contrast"
    )]
    pub minimum_contrast: f64,
    /// Whether the egui window fades the consoles beside the one with the keys
    /// a little, where a tab shows two or more panes (default true).
    #[serde(skip_serializing_if = "is_enabled")]
    pub dim_unfocused: bool,
}

fn is_any_contrast(ratio: &f64) -> bool {
    *ratio == 1.
}

fn read_contrast<'de, D: serde::Deserializer<'de>>(reader: D) -> Result<f64, D::Error> {
    f64::deserialize(reader).map(sane_contrast)
}

fn sane_contrast(ratio: f64) -> f64 {
    if ratio.is_nan() {
        1.
    } else {
        ratio.clamp(1., 21.)
    }
}

fn read_features<'de, D: serde::Deserializer<'de>>(reader: D) -> Result<Vec<String>, D::Error> {
    let mut features = Vec::<String>::deserialize(reader)?;
    check_features(&mut features);
    Ok(features)
}

fn check_features(features: &mut Vec<String>) {
    features.retain_mut(|entry| {
        if entry.trim().len() != entry.len() {
            *entry = entry.trim().to_owned();
        }
        let tag = entry.strip_prefix('-').unwrap_or(entry);
        tag.len() == 4 && tag.bytes().all(|b| b.is_ascii_alphanumeric())
    });
}

impl ConsoleSettings {
    pub fn set_font_features(&mut self, text: &str) {
        self.font_features = text.split([',', ' ']).map(str::to_owned).collect();
        check_features(&mut self.font_features);
    }
}

fn is_enabled(value: &bool) -> bool {
    *value
}

impl Default for ConsoleSettings {
    fn default() -> Self {
        Self {
            option_as_alt: OptionAsAlt::default(),
            cursor_blink: false,
            cursor_trail: true,
            osc52: Osc52::default(),
            ligatures: true,
            font_features: Vec::new(),
            minimum_contrast: 1.,
            dim_unfocused: true,
        }
    }
}

/// Discard obsolete display choices before validating the remaining settings.
pub fn remove_retired_display_settings(table: &mut toml::Table) {
    if let Some(console) = table.get_mut("console").and_then(toml::Value::as_table_mut) {
        for key in ["display", "external_command", "renderer"] {
            console.remove(key);
        }
    }
    if let Some(browser) = table.get_mut("browser").and_then(toml::Value::as_table_mut) {
        browser.remove("engine");
    }
}

// `remote = "Self"` turns the derives into the inherent `Settings::serialize`
// and `Settings::deserialize`, which read and write these fields alone; the
// trait impls below wrap them, so a file and a launch the work host kept are
// read, and checked, the one way, through what `earlier` takes out first.
// Call `<Settings as Deserialize>::deserialize`, never the inherent one.
// `default` stays for the reference, which takes each setting's default
// from it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(remote = "Self", default, deny_unknown_fields)]
#[schemars(rename = "Settings")]
pub struct Settings {
    /// The profile a new session starts from, by id, when it names neither a
    /// profile nor an agent; left out, the first profile. A
    /// session not started yet can be switched to another agent for the
    /// current run of the window.
    pub profile: ProfileId,
    /// The profiles sessions start from, each `[[profiles]]` table one of them
    /// ([settings](settings.md#profiles)). An agent's default profile is the
    /// default profile when that starts the agent, else the agent's first
    /// profile.
    pub profiles: Vec<AgentProfile>,
    /// The profiles that a file written with connections had
    /// share one with a profile before them, and that run in their agent's
    /// own environment since; read to say so, never written.
    #[serde(skip)]
    #[schemars(skip)]
    pub unshared: Vec<ProfileId>,
    /// How sessions opened by sessions run.
    pub delegation: DelegationSettings,
    /// The user's zoom adjustment, multiplied by the display scale when automatic scaling is enabled.
    pub zoom: f64,
    /// Adapt window scale to the current display.
    pub auto_scale: bool,
    /// The fewest lines the prompt shows.
    pub prompt_min_rows: usize,
    /// The most lines the prompt grows to before it scrolls inside.
    pub prompt_max_rows: usize,
    /// The font the console and the prompt are drawn in, as the system names its
    /// family; empty for Tsumugi's own, JetBrainsMono Nerd Font Mono. Tsumugi's own
    /// stands behind any other, so Nerd Font glyphs draw whatever font is chosen,
    /// and a Japanese font behind that. A line is as tall as the font asks, as in
    /// a terminal.
    pub font_family: String,
    /// The font's size, in points, from 8 to 32.
    pub font_size: f64,
    /// The font's weight, from 100 to 900; Tsumugi's own comes in regular and bold,
    /// and draws other weights in the nearer of them.
    pub font_weight: u16,
    /// Which of the two themes colours the console and the window: `system`
    /// follows macOS as it switches between light and dark, `light` and `dark`
    /// keep to one. The Settings window chooses it, and the two themes, once
    /// for every environment and writes them here.
    pub appearance: Appearance,
    /// The theme drawn while the appearance is light, by name: one tsumugi comes
    /// with, or one in `themes/` beside `settings.toml`.
    pub light_theme: String,
    /// The theme drawn while the appearance is dark, named as the light one is.
    pub dark_theme: String,
    /// The one theme files written before themes followed the appearance
    /// name; read to keep their look, never written.
    #[serde(skip_serializing)]
    #[schemars(skip)]
    pub theme: Option<String>,
    /// Keep the Mac from idle sleep while a session or a shell runs, the window
    /// open or not; the display still sleeps.
    pub keep_awake: bool,
    /// Show a notification when a session starts waiting on you while the window
    /// is not in front; with several windows open, the one holding the lowest
    /// number tells.
    pub notify_waiting: bool,
    /// Show a notification when a session fails while the window is not in
    /// front, as `notify_waiting` does.
    pub notify_failed: bool,
    /// Show a notification when a session finishes its turn while the window
    /// is not in front, as `notify_waiting` does.
    pub notify_done: bool,
    /// Show a notification when a limit of an agent account passes 80%
    /// used while the window is not in front, as `notify_waiting` does.
    pub notify_usage: bool,
    /// Show how much of each usage limit is left; off, how much is used.
    pub usage_left: bool,
    /// Show the icon of its agent beside each session in the tree; off, the
    /// row keeps its room for the session's name.
    pub agent_in_tree: bool,
    /// Let a session's agent name its session once it has answered the first
    /// prompt, and again when the work turns to something else; a name given
    /// by hand, above the prompt or by renaming, is kept all the same.
    pub rename_sessions: bool,
    /// Whether the sessions and terminals a terminal host took with it, as it
    /// restarted, crashed or went with the machine, come back: offered by the
    /// window to bring back, at once, or never.
    pub restore_sessions: RestoreSessions,
    /// How many minutes a session whose turn is done waits, out of view and
    /// left alone, before Tsumugi stops its program to spare the machine and
    /// keeps its row and tabs; focusing it or sending to it wakes it with its
    /// conversation. 0, the default, never does. One that works, waits on a
    /// dialog or has sessions it opened still running is never stopped.
    pub hibernate_after: u32,
    /// How the tab switcher, which Ctrl+Tab opens, orders its tabs: `mru`,
    /// by when each was shown last, or `sequential`, in the order of the tabs.
    pub tab_switch_order: TabSwitchOrder,
    /// Glide the selection highlight smoothly when moving through lists and tabs.
    #[serde(skip_serializing_if = "is_enabled")]
    pub smooth_selection: bool,
    /// Show a brief trail when keyboard focus moves between panels, split panes or the prompt.
    #[serde(skip_serializing_if = "is_enabled")]
    pub focus_trail: bool,
    /// Default to independent line heights in two-column file diffs.
    #[serde(skip_serializing_if = "is_enabled")]
    pub diff_aligned: bool,
    /// Colour the code of diffs, files and Markdown's code blocks, with the
    /// Tree-sitter parsers of this computer's Neovim where it has them.
    #[serde(skip_serializing_if = "is_enabled")]
    pub syntax_highlighting: bool,
    /// Close a command's tabs and splits when it finishes successfully; its
    /// output stays available from the tree. Off, its windows stay open too.
    pub close_successful_commands: bool,
    /// How a shell tab's shell starts.
    pub shell: ShellLaunch,
    /// How a Neovim tab's Neovim starts, as an agent does; an empty command
    /// runs `nvim`.
    pub neovim: Launch,
    /// Where scratch sessions run, `~` standing for your home folder; empty for
    /// Tsumugi's own folder.
    pub scratch_dir: String,
    /// Where the picker looks for directories to start a session in.
    pub picker: PickerSettings,
    /// The shell that floats over the window.
    pub floating_terminal: FloatingTerminalSettings,
    /// How the console takes keys and draws its cursor.
    pub console: ConsoleSettings,
    /// Where web links open and when hidden pages are freed.
    pub browser: BrowserSettings,
    /// How much the details panel reads and shows.
    pub details: DetailsSettings,
    /// Machine resources sampled for a window that does not say which it
    /// shows; the Settings window chooses them once for every environment.
    pub usage: UsageSettings,
    /// What the details panel is made of, chosen once for every environment;
    /// see [details](details.md#components).
    pub panel: crate::details::DetailsLayout,
    /// Whether the setup script a repository lists runs in its new worktrees.
    pub worktree_setup: WorktreeSetupSettings,
    /// The agents asked for commit messages, pull requests, review guides,
    /// hook failures and conflicts, and how.
    pub ai_actions: AiActionsSettings,
    /// What sessions may use of the work machine: how many run at once, how
    /// their builds share, how large worktrees may grow.
    pub governor: GovernorSettings,
    /// The command that gates each repository, run once at a time on the work
    /// host for the sessions that ask.
    pub gate: GateSettings,
    /// How repositories and project tasks deliver work, by default merging.
    pub finish: FinishSettings,
    /// Output language for summaries, AI actions and sessions. Leave empty for the environment locale.
    pub language: String,
    /// Named configurations for new sessions.
    pub presets: Vec<AgentPreset>,
    /// The prompts suggested to the Android app, and the agent asked for more
    /// than the agent's own.
    pub suggestions: SuggestionsSettings,
    /// The agent that corrects what is dictated in the Android app.
    pub voice_input: VoiceInputSettings,
    /// The lessons the work host offers from the work's end.
    pub lessons: LessonsSettings,
}

impl Serialize for Settings {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        Settings::serialize(self, serializer)
    }
}

impl<'de> Deserialize<'de> for Settings {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let file = earlier::File::deserialize(deserializer)?;
        Settings::from_file(file).map_err(serde::de::Error::custom)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct DelegationSettings {
    /// Whether sessions may open sessions beside them. Off, a start is refused
    /// without ending those already running; it is off while the file cannot be
    /// read.
    pub enabled: bool,
    /// Whether supervised workers and task leaders with a requester consult
    /// their opener before asking you ([opening-sessions](opening-sessions.md#settings)).
    pub ask_opener: bool,
    /// Turns allowed before a supervised worker or task leader waits for continuation. Zero disables it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worker_max_turns: Option<u64>,
    /// Reported input and output tokens allowed before continuation. Zero disables it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worker_max_tokens: Option<u64>,
    /// Estimated US dollars allowed before continuation, for priced models with reported tokens. Zero disables it.
    #[serde(
        default,
        deserialize_with = "nonnegative_cost",
        skip_serializing_if = "Option::is_none"
    )]
    pub worker_max_cost_usd: Option<f64>,
}

fn nonnegative_cost<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Option<f64>, D::Error> {
    let value = Option::<f64>::deserialize(input)?;
    if value.is_some_and(|cost| !cost.is_finite() || cost < 0.0) {
        return Err(serde::de::Error::custom(
            "the cost limit must be finite and nonnegative",
        ));
    }
    Ok(value)
}

impl Default for DelegationSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            ask_opener: true,
            worker_max_turns: None,
            worker_max_tokens: None,
            worker_max_cost_usd: None,
        }
    }
}

/// Whether the setup script a repository's `tsumugi.toml` lists runs in its
/// new worktrees. A repository cannot say so itself: a file in it never runs
/// anything by being there.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct WorktreeSetupSettings {
    /// What a repository with no `[[worktree_setup.repositories]]` table of
    /// its own gets: `run`, `ask` to show the script and run it when you say
    /// so, or `skip`.
    pub run_policy: tsumugi_model::SetupRunPolicy,
    /// The repositories that differ, each `[[worktree_setup.repositories]]`
    /// table one of them.
    pub repositories: Vec<RepositorySetup>,
}

impl WorktreeSetupSettings {
    /// The policy of the repository whose primary checkout is `primary`.
    pub fn policy_for(&self, primary: &Path) -> tsumugi_model::SetupRunPolicy {
        self.repositories
            .iter()
            .find(|repository| Path::new(&repository.path) == primary)
            .map_or(self.run_policy, |repository| repository.run_policy)
    }
}

/// How one repository's new worktrees are set up.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct RepositorySetup {
    /// The repository's primary checkout, the directory holding its `.git`.
    pub path: String,
    /// What its new worktrees' setup script does.
    pub run_policy: tsumugi_model::SetupRunPolicy,
}

/// The fonts the console falls back to: tsumugi's own first, for the Nerd Font
/// glyphs a chosen font may lack, and a Japanese one for what a monospace
/// font leaves out.
pub const MONO: &str = r#""JetBrainsMono Nerd Font Mono", "SF Mono", Menlo, ui-monospace, "Hiragino Kaku Gothic ProN", monospace"#;

impl Default for Settings {
    fn default() -> Self {
        Self {
            profile: ProfileId::builtin(Agent::Claude),
            profiles: Agent::BUILTIN.map(AgentProfile::builtin).to_vec(),
            unshared: Vec::new(),
            delegation: DelegationSettings::default(),
            zoom: 1.0,
            auto_scale: true,
            prompt_min_rows: 3,
            prompt_max_rows: 12,
            font_family: String::new(),
            font_size: 15.0,
            font_weight: 400,
            appearance: Appearance::System,
            light_theme: LIGHT_THEME.into(),
            dark_theme: DARK_THEME.into(),
            theme: None,
            keep_awake: true,
            notify_waiting: true,
            notify_failed: true,
            notify_done: true,
            notify_usage: true,
            usage_left: true,
            agent_in_tree: false,
            rename_sessions: true,
            restore_sessions: RestoreSessions::Ask,
            hibernate_after: 0,
            tab_switch_order: TabSwitchOrder::Mru,
            smooth_selection: true,
            focus_trail: true,
            diff_aligned: true,
            syntax_highlighting: true,
            close_successful_commands: true,
            shell: ShellLaunch::default(),
            neovim: Launch::default(),
            scratch_dir: String::new(),
            picker: PickerSettings::default(),
            floating_terminal: FloatingTerminalSettings::default(),
            console: ConsoleSettings::default(),
            browser: BrowserSettings::default(),
            details: DetailsSettings::default(),
            usage: UsageSettings::default(),
            panel: crate::details::DetailsLayout::default(),
            worktree_setup: WorktreeSetupSettings::default(),
            ai_actions: AiActionsSettings::default(),
            governor: GovernorSettings::default(),
            gate: GateSettings::default(),
            finish: FinishSettings::default(),
            language: String::new(),
            presets: vec![],
            suggestions: SuggestionsSettings::default(),
            voice_input: VoiceInputSettings::default(),
            lessons: LessonsSettings::default(),
        }
    }
}

/// The floating terminal: a shell over the window that every worktree shares.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct FloatingTerminalSettings {
    /// The folder its shells start in, `~` standing for the home folder of the
    /// machine they run on; empty for that home folder.
    pub directory: String,
    /// Start new floating shells in the active pane's folder on this machine
    /// when it exists, falling back to the floating terminal folder.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub follow_cwd: bool,
}

impl Default for FloatingTerminalSettings {
    fn default() -> Self {
        Self {
            directory: "~".into(),
            follow_cwd: false,
        }
    }
}

/// Where the picker looks for directories to start a session in, beside where
/// sessions run and Claude Code has been used, and what else it searches.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct PickerSettings {
    /// Offer the repositories ghq keeps, and its roots in the file tree.
    pub ghq: bool,
    /// Folders whose folders are offered, and which the file tree lists, `~`
    /// standing for your home folder.
    pub roots: Vec<String>,
    /// What the picker searches, each `[[picker.scopes]]` table one mix of
    /// sources: the first is where it opens, `Ctrl+g` steps through the
    /// others, and a scope with a `prefix` is entered by typing it first.
    /// Writing any replaces those the picker starts with
    /// ([picker](../tree.md#searching-more-than-sessions-and-directories)).
    #[serde(skip_serializing_if = "PickerScope::is_default_set")]
    pub scopes: Vec<PickerScope>,
}

impl Default for PickerSettings {
    fn default() -> Self {
        Self {
            ghq: true,
            roots: Vec::new(),
            scopes: PickerScope::defaults(),
        }
    }
}

/// Where the picker's rows come from: `sessions`, `terminals`, `projects`, `directories`,
/// `worktrees`, `resources`, `files`, `actions`, `branches`,
/// `conversations` or `bots`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum PickerSource {
    // The sessions, and the scratch session.
    Sessions,
    Terminals,
    Projects,
    // The directories to start a session in, and repositories to clone.
    Directories,
    // Every worktree the tree lists.
    Worktrees,
    // What the projects keep as resources.
    Resources,
    // The files of the project shown, those git tracks or would track.
    Files,
    // Every action Tsumugi runs, as the keys and menus name them.
    Actions,
    // The branches of the repository of the project shown.
    Branches,
    // What was said in the conversations the agents kept, searched for the
    // words typed.
    Conversations,
    // The bots of the projects, and their souls and memories.
    Bots,
}

impl PickerSource {
    /// The group heading its rows are listed under.
    pub fn heading(self) -> &'static str {
        match self {
            PickerSource::Sessions => "Sessions",
            PickerSource::Terminals => "Terminals",
            PickerSource::Projects => "Projects",
            PickerSource::Directories => "Start in",
            PickerSource::Worktrees => "Worktrees",
            PickerSource::Resources => "Resources",
            PickerSource::Files => "Files",
            PickerSource::Actions => "Actions",
            PickerSource::Branches => "Branches",
            PickerSource::Conversations => "Conversations",
            PickerSource::Bots => "Bots",
        }
    }
}

/// One mix of sources the picker searches at once.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct PickerScope {
    /// What the scope is called where the picker shows it.
    pub name: String,
    /// What is typed first to enter the scope instead of stepping to it;
    /// none when empty. What follows it is what is searched for.
    pub prefix: String,
    /// The sources it mixes, their rows listed in this order.
    pub sources: Vec<PickerSource>,
    /// Limit sessions, terminals, bots, worktrees, resources and files to the current project or workspace.
    #[serde(default)]
    pub current_project: bool,
}

impl PickerScope {
    fn of(name: &str, prefix: &str, sources: &[PickerSource]) -> Self {
        Self {
            name: name.into(),
            prefix: prefix.into(),
            sources: sources.to_vec(),
            current_project: false,
        }
    }

    /// The sources offered when attaching to an input.
    pub fn attachable() -> Vec<Self> {
        use PickerSource::*;
        vec![
            Self::of("Files", ";", &[Files]),
            Self::of("Resources", "*", &[Resources]),
        ]
    }

    /// Whether `scopes` are what the picker started with in an earlier
    /// version. Saving any setting wrote them out, so they are no choice of
    /// the user's.
    fn were_defaults(scopes: &[Self]) -> bool {
        use PickerSource::*;
        let full = [
            Self::of("Go", "", &[Sessions, Bots, Directories]),
            Self::of("Actions", ">", &[Actions]),
            Self::of("Files", ";", &[Files]),
            Self::of("Resources", "*", &[Resources]),
            Self::of("Worktrees", ":", &[Worktrees]),
            Self::of("Branches", "@", &[Branches]),
            Self::of("Conversations", "#", &[Conversations]),
            Self::of("Project", "&", &[Worktrees, Resources, Files]),
            Self::of("Bots", "%", &[Bots]),
        ];
        let without = |absent: &[&str]| -> Vec<Self> {
            let mut kept = full.to_vec();
            kept.retain(|scope| !absent.contains(&scope.name.as_str()));
            kept[0].sources.retain(|source| *source != Bots);
            kept
        };
        scopes == Self::before_terminals()
            || scopes == full
            || scopes == without(&["Bots"])
            || scopes == without(&["Bots", "Conversations"])
            || scopes == without(&["Bots", "Conversations", "Branches"])
    }

    fn before_terminals() -> Vec<Self> {
        use PickerSource::*;
        vec![
            Self::of("Go", "", &[Sessions, Projects, Bots, Directories]),
            Self::of("Actions", ">", &[Actions]),
            Self::of("Files", ";", &[Files]),
            Self::of("Resources", "*", &[Resources]),
            Self::of("Worktrees", ":", &[Worktrees]),
            Self::of("Branches", "!", &[Branches]),
            Self::of("Conversations", "#", &[Conversations]),
            Self {
                current_project: true,
                ..Self::of(
                    "Project",
                    "&",
                    &[Sessions, Bots, Worktrees, Resources, Files],
                )
            },
            Self::of("Bots", "%", &[Bots]),
        ]
    }

    fn is_default_set(scopes: &[Self]) -> bool {
        scopes == Self::defaults()
    }

    /// The scopes used when the settings list none.
    pub fn defaults() -> Vec<Self> {
        let mut scopes = Self::before_terminals();
        for scope in &mut scopes {
            if scope.sources.first() == Some(&PickerSource::Sessions) {
                scope.sources.insert(1, PickerSource::Terminals);
            }
        }
        scopes
    }

    /// The scope made sensible: its words trimmed, a source listed once.
    fn sane(mut self) -> Option<Self> {
        self.name = self.name.trim().to_string();
        self.prefix = self.prefix.trim().to_string();
        let mut seen = Vec::new();
        self.sources.retain(|s| {
            let new = !seen.contains(s);
            seen.push(*s);
            new
        });
        (!self.name.is_empty() && !self.sources.is_empty()).then_some(self)
    }
}

impl PickerSettings {
    /// The roots as paths, `~` standing for `home`.
    pub fn root_paths(&self, home: &std::path::Path) -> Vec<PathBuf> {
        self.roots
            .iter()
            .map(|r| r.trim())
            .filter(|r| !r.is_empty())
            .map(|r| expand(r, home))
            .collect()
    }
}

/// `path` with a leading `~` standing for `home`.
pub(crate) fn expand(path: &str, home: &std::path::Path) -> PathBuf {
    match path.strip_prefix('~') {
        Some(rest) => home.join(rest.trim_start_matches('/')),
        None => PathBuf::from(path),
    }
}

impl Settings {
    /// The settings made sensible: rows of at least one and the most no fewer
    /// than the fewest, a zoom among the levels' range.
    pub fn sane(mut self) -> Self {
        self.prompt_min_rows = self.prompt_min_rows.clamp(1, 40);
        self.prompt_max_rows = self.prompt_max_rows.clamp(self.prompt_min_rows, 60);
        let (least, most) = (
            crate::zoom::LEVELS[0],
            crate::zoom::LEVELS[crate::zoom::LEVELS.len() - 1],
        );
        self.zoom = self.zoom.clamp(least, most);
        self.font_family = match self.font_family.trim() {
            crate::fonts::FAMILY => String::new(),
            family => family.to_string(),
        };
        // Earlier versions offered a theme of tsumugi's own as "Tsumugi", in
        // Nightfox's colours on a darker ground.
        let named = |name: &str, otherwise: &str| match name.trim() {
            "" => otherwise.to_string(),
            "Tsumugi" => "Nightfox".to_string(),
            name => name.to_string(),
        };
        self.light_theme = named(&self.light_theme, LIGHT_THEME);
        self.dark_theme = named(&self.dark_theme, DARK_THEME);
        self.theme = self
            .theme
            .filter(|t| !t.trim().is_empty())
            .map(|t| named(&t, DARK_THEME));
        self.font_size = self.font_size.clamp(8.0, 32.0);
        check_features(&mut self.console.font_features);
        self.font_weight = (self.font_weight.clamp(100, 900) + 50) / 100 * 100;
        let words = |c: Vec<String>| -> Vec<String> {
            c.into_iter()
                .map(|w| w.trim().to_string())
                .filter(|w| !w.is_empty())
                .collect()
        };
        self.shell.command = words(self.shell.command);
        for profile in &mut self.profiles {
            profile.launch.command = words(std::mem::take(&mut profile.launch.command));
        }
        self.neovim.command = words(self.neovim.command);
        self.language = self.language.trim().to_string();
        self.suggestions.normalise();
        self.voice_input.normalise();
        self.governor.usage_guard.normalise();
        let d = &mut self.details;
        d.log_commits = d.log_commits.clamp(1, 1000);
        d.diff_lines = d.diff_lines.clamp(1, 100_000);
        d.links_kept = d.links_kept.clamp(1, tsumugi_model::links::KEPT);
        d.links_shown = d.links_shown.max(1);
        self.picker.scopes = std::mem::take(&mut self.picker.scopes)
            .into_iter()
            .filter_map(PickerScope::sane)
            .collect();
        if self.picker.scopes.is_empty() || PickerScope::were_defaults(&self.picker.scopes) {
            self.picker.scopes = PickerScope::defaults();
        }
        self
    }

    /// The theme in force while the system's appearance is `system`.
    pub fn theme_in(&self, system: ThemeKind) -> &str {
        let kind = match self.appearance {
            Appearance::System => system,
            Appearance::Light => ThemeKind::Light,
            Appearance::Dark => ThemeKind::Dark,
        };
        match kind {
            ThemeKind::Light => &self.light_theme,
            ThemeKind::Dark => &self.dark_theme,
        }
    }

    /// The settings with the one theme an earlier version named, of `kind`,
    /// taken as the theme of that kind and that appearance chosen, so the
    /// look stays as it was; settings without one as they are.
    pub fn migrated(mut self, kind: ThemeKind) -> Self {
        if let Some(theme) = self.theme.take() {
            match kind {
                ThemeKind::Light => {
                    self.light_theme = theme;
                    self.appearance = Appearance::Light;
                }
                ThemeKind::Dark => {
                    self.dark_theme = theme;
                    self.appearance = Appearance::Dark;
                }
            }
        }
        self
    }

    /// Where scratch sessions run, `~` standing for `home`, tsumugi's own
    /// folder being under `data`.
    pub fn scratch_folder(&self, home: &Path, data: &Path) -> PathBuf {
        match self.scratch_dir.trim() {
            "" => data.join("tsumugi").join("scratch"),
            dir => expand(dir, home),
        }
    }

    /// Where the floating terminal's shells start, `~` standing for `home`;
    /// `home` itself when no directory is chosen.
    pub fn floating_dir(&self, home: &Path) -> PathBuf {
        match self.floating_terminal.directory.trim() {
            "" => home.to_path_buf(),
            dir => expand(dir, home),
        }
    }

    /// The console's fonts as CSS names them: the chosen one first.
    pub fn console_font(&self) -> String {
        if self.font_family.is_empty() {
            return MONO.to_string();
        }
        let quoted = self.font_family.replace('\\', "\\\\").replace('"', "\\\"");
        format!("\"{quoted}\", {MONO}")
    }

    /// The settings `file` holds, as designed when there is none, or why
    /// they cannot be had, naming the file.
    pub fn read(file: &tsumugi_protocol::ConfigFile) -> Result<Self, String> {
        use tsumugi_protocol::FileText;
        let path = file.path.display();
        match &file.text {
            FileText::Missing => Ok(Settings::default()),
            FileText::Read { text } => {
                Settings::parse(text).map_err(|error| format!("Cannot load {path}: {error}"))
            }
            FileText::Unreadable { error } => Err(format!("Cannot read {path}: {error}")),
        }
    }

    /// The settings in `text`; what it does not name is as designed.
    pub fn parse(text: &str) -> Result<Self, toml::de::Error> {
        let file = earlier::File::deserialize(text.parse::<toml::Table>()?)?;
        Ok(Settings::from_file(file)?.sane())
    }

    /// The settings `file` holds, its profiles checked.
    fn from_file(file: earlier::File) -> Result<Self, toml::de::Error> {
        let (profiles, mut rest) = file.split().map_err(serde::de::Error::custom)?;
        rest.remove("leader");
        let legacy = rest.remove("worker_tiers");
        let mut settings = Settings::deserialize(rest)?;
        if let Some(value) = legacy {
            let mut tiers: toml::Table = value.try_into()?;
            for name in ["light", "standard", "heavy"] {
                if let Some(value) = tiers.remove(name) {
                    let mut preset: AgentPreset = value.try_into()?;
                    preset.name = name.into();
                    settings.presets.push(preset);
                }
            }
            if !tiers.is_empty() {
                return Err(serde::de::Error::custom("unknown worker tier"));
            }
        }
        let mut names = std::collections::HashSet::new();
        for preset in &mut settings.presets {
            preset.name = preset.name.trim().to_owned();
            preset.model = preset.model.trim().to_owned();
            if preset.name.is_empty()
                || !names.insert(preset.name.clone())
                || preset.description.contains(['\r', '\n'])
            {
                return Err(serde::de::Error::custom(
                    "presets need unique nonempty names and single-line descriptions",
                ));
            }
        }
        Ok(Settings {
            profile: profiles.profile,
            profiles: profiles.profiles,
            unshared: profiles.unshared,
            ..settings
        })
    }
}

/// The settings `text`, the file read again, holds when it reads and differs
/// from `current`; `None` otherwise, so a file half written or one tsumugi just
/// wrote itself changes nothing.
pub fn reread(current: &Settings, text: &str) -> Option<Settings> {
    Settings::parse(text).ok().filter(|s| s != current)
}

mod ai_actions;
mod earlier;
mod finish;
mod governor;
mod lessons;
mod presets;
mod suggestions;
mod voice_input;
pub use ai_actions::{AiActionsSettings, Recipe, RepositoryRecipe, Resolved};
pub use finish::{Finish, FinishSettings, ProjectFinish, RepositoryFinish};
pub use governor::{
    AgentUsageGuard, BuildCache, GateSettings, GovernorSettings, RepositoryGate, UsageGuardSettings,
};
pub use lessons::LessonsSettings;
pub use presets::{
    AgentPreset, WorkerTierFallback, language, language_instructions, language_name,
};
pub use suggestions::{Suggester, SuggestionsSettings};
pub use tsumugi_model::usage::GuardAction;
pub use voice_input::{Refiner, VoiceInputSettings};

#[cfg(test)]
pub(crate) mod tests;
