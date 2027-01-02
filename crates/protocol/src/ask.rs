//! What a window or a command asks of the work host and waits for: each ask
//! is answered once, by its number, with what came of it or why it failed.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tsumugi_model::github::PullKey;
use tsumugi_model::{Agent, AgentPermissions, TerminalProgram, TerminalSession};

use crate::{DraftChanges, Drafts, HostPath};

/// The most bytes of a file one [`Ask::KeepFile`] carries: in base64 they fit
/// the size a change is admitted at.
pub const MAX_KEPT_FILE_BYTES: u32 = 750 * 1024;

/// The editable fields of a bot, without its identity or other settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotBasics {
    pub name: String,
    pub description: String,
    pub role: Option<String>,
    pub profile: Option<String>,
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
}

impl From<&tsumugi_model::bot::Bot> for BotBasics {
    fn from(bot: &tsumugi_model::bot::Bot) -> Self {
        Self {
            name: bot.name.clone(),
            description: bot.description.clone(),
            role: bot.role.clone(),
            profile: bot.profile.clone(),
            model: bot.model.clone(),
            effort: bot.effort.clone(),
        }
    }
}

/// Replace or clear the default Obsidian Vault on the addressed work host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ObsidianVaultEdit {
    Select { path: PathBuf },
    Clear,
}

/// The host's current assessment of the configured vault directory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObsidianVaultStatus {
    Unset,
    Ready,
    Missing,
    Unmounted,
    PermissionDenied,
    ReadOnly,
    WriteDenied,
    Unavailable,
    Unsupported,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObsidianVault {
    /// The path as selected, including when it cannot currently be resolved.
    pub path: Option<PathBuf>,
    pub status: ObsidianVaultStatus,
}

/// What is asked of the work host.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Ask {
    SetSessionAutoNudge {
        session: String,
        enabled: bool,
        idle_minutes: u32,
        max_nudges: u32,
    },
    DismissReplyWait {
        session: String,
    },
    /// List the project’s Secrets and Variables without revealing Secret values.
    ListProjectSecrets {
        project: String,
    },
    /// Create or update an entry. Omit the value to keep an existing Secret.
    SaveProjectSecret {
        project: String,
        name: String,
        kind: crate::ProjectSecretKind,
        description: String,
        allowed_commands: Vec<Vec<String>>,
        value: Option<crate::Secret>,
    },
    /// Delete one named entry from the project.
    DeleteProjectSecret {
        project: String,
        name: String,
    },
    /// Read one snapshot without advancing the shared checkpoint.
    ReadCatchUp,
    /// Acknowledge the upper boundary returned with the snapshot.
    AcknowledgeCatchUp {
        through: u64,
    },
    /// Read the words of a scheduled run's report. Only a host that advertises
    /// `REPORTS` reads it.
    ReadReport {
        id: u64,
    },
    /// Write the lesson candidate `id`, as `title` and `lesson`, to
    /// `destination`, answered with `Kept` and the file written to. Only a
    /// host that advertises `LESSONS` reads it.
    ApplyLesson {
        id: u64,
        title: String,
        lesson: String,
        destination: tsumugi_model::LessonDestination,
    },
    /// Drop the lesson candidate `id` without writing it. Only a host that
    /// advertises `LESSONS` reads it.
    DismissLesson {
        id: u64,
    },
    /// Read the summary of the ended session that keeps `code`. Only a host
    /// that advertises `ENDED_SESSIONS` reads it.
    ReadEndedSession {
        code: tsumugi_model::SessionCode,
    },
    /// Ask for a few lines a model writes of the ended session that keeps
    /// `code`, from what [`Ask::ReadEndedSession`] reads of it, in the language
    /// set for the user. Answered with [`Answer::Told`], the summary alone. Not
    /// a mutation: it changes nothing and is never sent again. Only a host that
    /// advertises [`crate::ENDED_SUMMARIES`] is asked.
    SummarizeEndedSession {
        code: tsumugi_model::SessionCode,
    },
    /// Read curated work-machine settings and their revision fingerprint for Android.
    ReadMobileSettings,
    /// Apply a partial patch to work-machine settings if `expected_revision` still matches.
    PatchMobileSettings {
        expected_revision: String,
        patch: Box<crate::MobileSettingsPatch>,
    },
    ReadPullRequestComments {
        pull: PullKey,
    },
    SendPullRequestComments {
        pull: PullKey,
        entries: Vec<crate::PullRequestCommentSelection>,
    },
    RefreshPullRequestComments {
        project: String,
        bot: String,
        pull: PullKey,
    },
    PhoneLogin(crate::PhoneLoginAsk),
    /// What came of the browser command numbered `call`, which the work host
    /// handed this window for a session's agent.
    BrowserResult {
        call: u64,
        result: crate::BrowserResult,
    },
    LayoutResult {
        call: u64,
        result: Result<(), String>,
    },
    CreateLocalIssue(tsumugi_model::NewLocalIssue),
    EditLocalIssue {
        id: String,
        title: Option<String>,
        body: Option<String>,
    },
    /// Change an issue's priority or the issues it follows, each by number or
    /// the start of an id; what is not given stays. `expected_after`, the ids
    /// of the issues the client saw it follow, is checked as a set against
    /// the issue's list in the transaction that saves `after`: a difference
    /// refuses the ask and saves nothing. Only a host that advertises
    /// `ISSUE_AFTER_EDIT` reads it.
    OrderLocalIssue {
        id: String,
        priority: Option<tsumugi_model::Priority>,
        after: Option<Vec<String>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expected_after: Option<Vec<String>>,
    },
    StartLocalIssue {
        id: String,
    },
    /// Queue a saved issue with the choices made in the window.
    StartLocalIssueAs {
        id: String,
        retry: bool,
        launch: tsumugi_model::TryAs,
        worker: tsumugi_model::TryAs,
        /// The bot of its project a task is led as, by id; a task started
        /// anew with none is led by no bot, and one retried keeps its own.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bot: Option<String>,
    },
    /// Save a new project task and queue it with the chosen leader and worker launches.
    StartTask {
        issue: tsumugi_model::NewLocalIssue,
        launch: tsumugi_model::TryAs,
        #[serde(default)]
        worker: tsumugi_model::TryAs,
    },
    /// Start the issue of `id` as one attempt for each of `tries`, each in a
    /// worktree of its own.
    TryLocalIssue {
        id: String,
        tries: Vec<tsumugi_model::TryAs>,
    },
    QueueLocalIssue(tsumugi_model::NewLocalIssue),
    /// Reserved for earlier clients. The host refuses this request.
    StartLeader {
        issues: Vec<String>,
        max_workers: Option<u32>,
    },
    CancelLocalIssue {
        id: String,
    },
    RetryLocalIssue {
        id: String,
    },
    CloseLocalIssue {
        id: String,
    },
    /// Mark an issue done by hand, as finished. Only a work host that speaks
    /// [`crate::ISSUE_DONE`] is asked.
    DoneLocalIssue {
        id: String,
    },
    ReopenLocalIssue {
        id: String,
    },
    DeleteLocalIssue {
        id: String,
    },
    /// Take an issue off the lists, or with `hidden` false put it back. Only
    /// a work host that speaks [`crate::ISSUE_HIDE`] is asked.
    HideLocalIssue {
        id: String,
        hidden: bool,
    },
    /// Keep a command in the project holding `dir`, or keep the command of
    /// `id` anew.
    SaveCommand(tsumugi_model::NewSavedCommand),
    SaveLayoutTemplate {
        dir: PathBuf,
        layout: tsumugi_model::LayoutTemplate,
    },
    DeleteLayoutTemplate {
        id: String,
    },
    ReleaseLayout {
        #[serde(with = "crate::wire::wide_set")]
        ids: std::collections::BTreeSet<u128>,
    },
    StartLayout {
        dir: PathBuf,
        panes: Vec<tsumugi_model::TemplatePane>,
        cols: u16,
        rows: u16,
    },
    /// Keep the saved command of `id` no more.
    DeleteSavedCommand {
        id: String,
    },
    /// Change what the worktree at `worktree` says of how its work stands.
    SetCheckpoint {
        worktree: std::path::PathBuf,
        comment: tsumugi_model::Set<String>,
        status: tsumugi_model::Set<tsumugi_model::WorktreeStatus>,
    },
    /// Restore the files of one of this session's turn snapshots.
    RewindTurn {
        session: String,
        worktree: PathBuf,
        number: u64,
    },
    /// Keep a schedule, disabled.
    SaveSchedule(tsumugi_model::NewSchedule),
    /// Change what the schedule of `id` says.
    EditSchedule {
        id: String,
        edit: tsumugi_model::ScheduleEdit,
    },
    /// Enable the schedule of `id`, which allows its times from now on, or
    /// pause it.
    SetScheduleEnabled {
        id: String,
        enabled: bool,
    },
    /// Queue the request of the schedule of `id` now.
    RunSchedule {
        id: String,
    },
    /// Keep the schedule of `id` no more; what it queued stays.
    DeleteSchedule {
        id: String,
    },
    /// Keep `target`, an address or a path, in the project holding `dir`; a
    /// relative path is one of `dir`. One the project keeps already keeps its
    /// identity and takes the label and note given anew.
    KeepResource {
        dir: PathBuf,
        target: String,
        label: Option<String>,
        note: Option<String>,
    },
    /// Make a new memo called `title`, a Markdown file the work host keeps,
    /// and keep it as a resource of the project holding `dir`. Answered
    /// with the file's path.
    KeepMemo {
        dir: PathBuf,
        title: String,
        note: Option<String>,
    },
    /// Keep the PNG or JPEG `data`, in base64, as a file on the work machine and
    /// keep that file as a resource of the project holding `dir`.
    KeepScreenshot {
        dir: PathBuf,
        data: String,
        label: Option<String>,
        note: Option<String>,
    },
    /// Replace the label and the note of the resource of `id`.
    DescribeResource {
        id: String,
        label: Option<String>,
        note: Option<String>,
    },
    /// Keep the resource of `id` no more.
    DropResource {
        id: String,
    },
    /// Keep a new project of `id`, named `name`, with no repository yet.
    CreateProject {
        id: String,
        name: String,
        description: String,
    },
    /// Name and describe the project of `id` anew.
    EditProject {
        id: String,
        name: String,
        description: String,
    },
    /// Add the repository holding `dir` to the project of `id`, as `alias`
    /// or by its directory's name. With an `environment`, the repository is
    /// in that environment rather than the work host's own, and `dir` is
    /// already its primary checkout, which only that environment can check.
    AddProjectRepository {
        id: String,
        dir: std::path::PathBuf,
        alias: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        environment: Option<String>,
    },
    /// Take the repository known as `alias` out of the project of `id`.
    RemoveProjectRepository {
        id: String,
        alias: String,
    },
    /// Archive the project of `id`, or bring it back.
    ArchiveProject {
        id: String,
        archived: bool,
    },
    /// Keep a new bot of `id` in the project of `project`, with a home
    /// holding a soul to fill in and an empty memory.
    CreateBot {
        id: String,
        project: String,
        name: String,
        description: String,
        /// One of the roles every work host knows; its template fills the
        /// soul and an empty description.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        role: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        profile: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effort: Option<String>,
    },
    /// Name, describe and launch the bot of `id` anew; no profile or model
    /// is the default.
    EditBot {
        id: String,
        name: String,
        description: String,
        /// No role takes the bot's role away; the soul is never changed.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        role: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        profile: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effort: Option<String>,
        /// The fields as read when the editor opened.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        was: Option<BotBasics>,
    },
    /// Turn the connector `connector` on or off for the bot of `id`.
    SetBotConnector {
        id: String,
        connector: String,
        on: bool,
    },
    /// Turn the user's MCP server of id `server` on or off for the bot of
    /// `id`. Only a server for selected bots can be turned on. A host that
    /// advertises [`crate::BOT_MCP_SERVERS`] is asked.
    SetBotMcpServer {
        id: String,
        server: String,
        on: bool,
    },
    /// Let the bot of `id` read how every project stands, or its own alone. A
    /// host that advertises [`crate::BOT_CROSS_PROJECT_READ`] is asked.
    SetBotCrossProjectRead {
        id: String,
        on: bool,
    },
    ReadBotDrawing {
        id: String,
    },
    DrawBotPicture {
        id: String,
        profile: String,
        hint: String,
        previous: Option<String>,
    },
    FinishBotDrawing {
        id: String,
        run: String,
        adopt: bool,
    },
    /// Base64 image bytes, or null to restore the automatic picture.
    SetBotPicture {
        id: String,
        data: Option<String>,
    },
    /// Answered with Picture, by the hash in Bot.picture.
    ReadBotPicture {
        hash: String,
    },
    /// Keep `trigger` as what its event starts in its project, in place of
    /// the one kept for that event. A host that advertises
    /// [`crate::EVENT_TRIGGERS`] is asked.
    SetTrigger {
        trigger: tsumugi_model::Trigger,
    },
    ReadBotSlack {
        project: String,
        bot: String,
    },
    ChangeBotSlack {
        project: String,
        bot: String,
        change: SlackChange,
    },
    /// Keep the OAuth client the user registered for `connector` of the bot
    /// `bot` of the project `project`, replacing the one kept and the tokens
    /// it was given. Not a mutation: it is not journaled, as the secret
    /// would be kept in the journal. A host that speaks
    /// [`crate::BOT_CONNECTOR_LOGIN`] is asked.
    SetBotConnectorClient {
        project: String,
        bot: String,
        connector: String,
        client_id: String,
        client_secret: crate::Secret,
    },
    /// Begin a login to `connector` of a bot with the client kept, answered
    /// with the address to open and the one the service redirects to.
    StartBotConnectorLogin {
        project: String,
        bot: String,
        connector: String,
    },
    /// Finish the login begun, from the address the browser was redirected
    /// to, exchanging its code for tokens that are kept.
    FinishBotConnectorLogin {
        project: String,
        bot: String,
        connector: String,
        redirected: String,
    },
    /// Forget the tokens of `connector` of a bot, keeping its client.
    SignOutBotConnector {
        project: String,
        bot: String,
        connector: String,
    },
    /// Every skill on the work machine, with the places they are kept in and
    /// how the skills tsumugi ships stand in each, as
    /// [`crate::SKILLS`] is asked.
    ListSkills,
    /// The `SKILL.md` of the skill folder `name` in the place `place`.
    PreviewSkill {
        place: String,
        name: String,
    },
    /// Install or update the skills tsumugi ships. Each empty list means
    /// all: every skill; for `update` every place, else every profile's
    /// folder whose agent's state folder exists. An edited copy is left
    /// alone unless `force`, and then moved to a backup first.
    ChangeShippedSkills {
        #[serde(default)]
        skills: Vec<String>,
        #[serde(default)]
        places: Vec<String>,
        /// Only where the skill already is.
        #[serde(default)]
        update: bool,
        #[serde(default)]
        force: bool,
    },
    /// Search skills.sh for skills other people published.
    SearchSkills {
        query: String,
    },
    CheckSkillUpdate {
        place: String,
        name: String,
    },
    /// Read a GitHub repository for a skill to install into `target`, and
    /// answer with what installing it would do, or with the skills to choose
    /// from. Nothing is written. `source` is `owner/repo`, with a folder, or
    /// an address; `skill` picks one among several; `reference` is a branch
    /// or a tag; `name` is the folder name at the target.
    ResolveExternalSkill {
        source: String,
        #[serde(default)]
        skill: Option<String>,
        #[serde(default)]
        reference: Option<String>,
        #[serde(default)]
        name: Option<String>,
        target: String,
    },
    /// Install the skill a proposal showed, once the user confirmed it. The
    /// host reads the commit again and writes only if it gives what was
    /// shown; it never replaces what is there. `confirmed` must be true.
    InstallExternalSkill {
        token: tsumugi_model::skills::ProposalToken,
        confirmed: bool,
    },
    /// Delete the skill `name` of the place `place`: a link is removed
    /// alone, any other skill is moved to a backup.
    DeleteSkill {
        place: String,
        name: String,
    },
    /// Tidy the memory of the bot of `id` now, in a session of its own.
    TidyBot {
        id: String,
        /// Only ask a host advertising [`crate::TIDY_AND_END`] to leave the chat closed.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        end_chat: bool,
    },
    /// Turn the nightly tidy of the bot of `id` on or off.
    SetBotTidy {
        id: String,
        on: bool,
    },
    /// Turn on or off the switch of the bot of `id` to a new Home Chat after
    /// a tidy. A host that speaks [`crate::HOME_CHAT_RESET`] is asked.
    SetBotNewChat {
        id: String,
        on: bool,
    },
    /// Read how the memory of the bot of `id` is tidied.
    ReadBotTidy {
        id: String,
    },
    /// Read the connectors of the bot `bot` of the project `project`: whether
    /// each is on and signed in, and the script that signs it in.
    ReadBotConnectors {
        project: String,
        bot: String,
    },
    /// Read the MCP servers kept on the work host. A host that advertises
    /// [`crate::MCP_SERVERS`] is asked.
    ReadMcpServers,
    /// Replace the list of MCP servers with `servers`, if `expected_revision`
    /// is still the list's. The secret values in it are written once and never
    /// returned. An entry that is new or whose fingerprint changed, and is
    /// enabled, is refused unless `reviewed` names its fingerprint. Not a
    /// mutation: it is not journaled, as the secrets would be kept in the
    /// journal.
    SaveMcpServers {
        expected_revision: String,
        servers: Vec<crate::McpServerEdit>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        reviewed: Vec<crate::McpReviewed>,
    },
    /// Search the official MCP registry from the work host. A query shorter
    /// than [`crate::MCP_SEARCH_MIN`] characters is answered without a
    /// request. `cursor` is the `next_cursor` of the page before.
    SearchMcpRegistry {
        query: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cursor: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        limit: Option<u32>,
    },
    /// Connect to the kept server of `id` as an agent would, list its tools
    /// and say whether it answered; nothing else of it is told, and no value
    /// of its entries. Only an enabled, confirmed server is started, and only
    /// when this is asked: never on its own. Not a mutation.
    ProbeMcpServer {
        id: String,
    },
    McpOAuth {
        id: String,
        action: Box<crate::McpOAuthAction>,
    },
    /// List the MCP servers the user's other tools already have, in files
    /// that are only read, with names and no values. Not a mutation.
    DiscoverMcpServers,
    /// Read whether the Home Chat of the bot of `id` runs or would be
    /// resumed when its row is opened. A host that speaks
    /// [`crate::BOT_HOME_CHAT`] is asked.
    ReadBotChat {
        id: String,
    },
    /// Keep the bot of `id` no more, and remove its home.
    DeleteBot {
        id: String,
    },
    /// Open the Home Chat of the bot of `id`: the one running, else its last
    /// conversation, else a new one; `fresh` switches to a new one: the one
    /// running is ended where it stands still, and the switch is reserved
    /// for the end of its turn where it is in one. Where it waits for the
    /// user it is left and [`Answer::BotChatWaits`] says for what, unless
    /// `force` ends it anyway.
    OpenBotChat {
        id: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        fresh: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        force: bool,
    },
    /// Open or resume the Home Chat at this external address.
    EnterBotChat {
        project: String,
        bot: String,
    },
    /// Read how the Home Chat of the bot at this address stands and what its
    /// agent said last. A host that speaks [`crate::BOT_WIDGET`] is asked.
    ReadBotLatestReply {
        project: String,
        bot: String,
    },
    /// Type the user's own `text` into the Home Chat of the bot at this
    /// address, starting or resuming it when none runs. Where the agent
    /// works, it is queued. A host that speaks [`crate::BOT_WIDGET`] is asked.
    PromptBot {
        project: String,
        bot: String,
        text: String,
    },
    /// Start an independent chat as the session's bot on a host speaking [`crate::BOT_SIDE_CHAT`].
    StartBotSideChat {
        session: String,
        text: String,
        images: Vec<PathBuf>,
    },
    /// Move one waiting host prompt into a side chat on a host speaking [`crate::BOT_SIDE_CHAT`].
    StartBotSideChatFromQueued {
        session: String,
        item: u64,
    },
    /// Sync the main checkouts with the worktrees of the task of `id`, or,
    /// with `on` false, bring them back where they were.
    SyncTask {
        id: String,
        on: bool,
    },
    ReadObsidianVault,
    SetObsidianVault {
        edit: ObsidianVaultEdit,
    },
    PathEntries {
        root: Option<HostPath>,
        typed: String,
    },
    /// Read what the conversation `past` says, from the file its agent keeps
    /// it in. The host finds the conversation itself, by its agent, login,
    /// directory and id; the file the window names, if any, is not read.
    PastPreview {
        past: Box<tsumugi_model::Past>,
    },
    Apply {
        stamp: crate::MutationStamp,
        request: Box<crate::Request>,
    },
    MutationStatus {
        stamp: crate::MutationStamp,
    },
    MutationEpoch,
    /// Type `text`, with `images` attached, into the prompt of `session`,
    /// whose agent is `agent`. Naming `wait`, the session's wait as the
    /// tree's waits number it, it is typed only while the session still
    /// stands in that wait, with its turn ended.
    SubmitPrompt {
        session: String,
        agent: Agent,
        text: String,
        images: Vec<PathBuf>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        wait: Option<u64>,
    },
    HoldQueued {
        session: String,
        item: u64,
    },
    EditQueued {
        session: String,
        item: u64,
        text: String,
    },
    ReleaseQueued {
        session: String,
        item: u64,
    },
    TakeQueued {
        session: String,
        item: u64,
    },
    /// Send now what the user typed that waits in the queue of `session`,
    /// whose agent is `agent`, as the agent's own key for it does: the agent
    /// leaves what it is doing and takes every queued message in, and none
    /// is sent alone. Refused when nothing waits.
    SendQueuedNow {
        session: String,
        agent: Agent,
    },
    /// Answer the question with options that `session`, whose agent is
    /// `agent`, waits on as the tree's waits number it by `wait`. It is
    /// pressed into the session's dialog only while the session still stands
    /// in that wait.
    AnswerQuestion {
        session: String,
        agent: Agent,
        wait: u64,
        answer: crate::QuestionAnswer,
    },
    /// Answer every question of the call that `session`, whose agent is
    /// `agent`, waits on as the tree's waits number it by `wait`, each as its
    /// reply says, and submit the dialog. Like the answer to one question it
    /// is pressed only while the session still stands in that wait.
    AnswerQuestions {
        session: String,
        agent: Agent,
        wait: u64,
        replies: Vec<crate::QuestionReply>,
    },
    /// Save the Secrets that the command of `session` lacks, one value for
    /// each name in the question's [`crate::QuestionRead::secrets`], and let
    /// that command run once. Sent only to a host whose question names some.
    /// Answered [`Answer::Done`] once they are saved.
    AnswerSecrets {
        session: String,
        wait: u64,
        values: std::collections::BTreeMap<String, crate::Secret>,
    },
    /// Answer the permission dialog that `session`, whose agent is `agent`,
    /// waits on as the tree's waits number it by `wait`, and whose hook told
    /// the host the request numbered `request`. It is pressed into the
    /// session's dialog only while the session still stands in that wait and
    /// the dialog on its screen is the request's.
    AnswerPermission {
        session: String,
        agent: Agent,
        wait: u64,
        request: u64,
        answer: crate::PermissionAnswer,
    },
    /// Stop the turn that `session` works on, with the key its agent stops a
    /// turn by. Refused unless the session works, is at no rest and waits on
    /// no dialog, which the key would answer. Answered [`Answer::Done`].
    InterruptSession {
        session: String,
    },
    /// Read the rows of `session`'s console as drawn now, in the size it
    /// has. Answered [`Answer::SessionScreen`].
    ReadSessionScreen {
        session: String,
    },
    /// Send `keys` in order to the console of `session`, which is at no rest.
    /// Answered [`Answer::Done`].
    SendSessionKeys {
        session: String,
        keys: Vec<crate::SessionKey>,
    },
    /// Paste into a live console and optionally press Enter in the same batch.
    SendSessionText {
        session: String,
        text: crate::Secret,
        submit: bool,
    },
    ReadTerminalScreen {
        #[serde(with = "crate::wire::wide")]
        id: u128,
    },
    SendTerminalKeys {
        #[serde(with = "crate::wire::wide")]
        id: u128,
        keys: Vec<crate::SessionKey>,
    },
    SendTerminalText {
        #[serde(with = "crate::wire::wide")]
        id: u128,
        text: crate::Secret,
        submit: bool,
    },
    /// Start a session with its program held back until the session is
    /// released.
    StartSession(Box<SessionStart>),
    /// Start a shell, a Neovim or a command with its program held back until
    /// the terminal is released.
    StartTerminal(Box<TerminalStart>),
    ReadTerminalForeground {
        #[serde(with = "crate::wire::wide")]
        id: u128,
    },
    /// Move a running shell between ordinary tabs and the floating panel.
    SetTerminalFloating {
        #[serde(with = "crate::wire::wide")]
        id: u128,
        floating: bool,
    },
    /// How the terminal host stands against this build.
    TerminalHost,
    /// Replace the terminal host with one of this build, ending every
    /// session it holds.
    RestartTerminalHost,
    /// Keep an image pasted into the prompt, of `mime`, its bytes in base64.
    KeepImage {
        mime: String,
        data: String,
    },
    /// Keep a copy of the image file at `path`, dropped on the prompt.
    KeepImageFile {
        path: PathBuf,
    },
    /// Keep an image attached to a task's request or an issue's
    /// description, of `mime`, its bytes in base64, for as long as the work
    /// host keeps its data.
    KeepAttachment {
        mime: String,
        data: String,
    },
    /// Keep a copy of the image file at `path`, as
    /// [`Ask::KeepAttachment`] keeps one.
    KeepAttachmentFile {
        path: PathBuf,
    },
    /// Keep a file of any kind, its bytes in base64, under a safe form of
    /// `name`, where a file from another machine than the work host's has to
    /// be kept to be named there. `persist` keeps it as
    /// [`Ask::KeepAttachment`] keeps an image, for as long as the work host
    /// keeps its data; otherwise it is kept as [`Ask::KeepImage`] keeps one.
    /// The answer is [`Answer::Kept`]. The bytes may not exceed
    /// [`MAX_KEPT_FILE_BYTES`].
    KeepFile {
        name: String,
        data: String,
        persist: bool,
    },
    /// Make `path`, a directory when `dir` or else an empty file, with the
    /// directories it passes through; one already there is left as it is.
    MakeEntry {
        path: PathBuf,
        dir: bool,
    },
    /// Make the settings those `text` writes in `settings.toml`'s format.
    SaveSettings {
        text: String,
    },
    SaveSettingsChecked {
        text: String,
        expected: crate::FileText,
    },
    /// Make `text` the key bindings over the defaults, as `keys.toml` holds
    /// them.
    SaveKeys {
        text: String,
    },
    /// What is written in the prompts, as kept.
    Drafts,
    /// The review comments kept for a worktree, each judged against its
    /// file's diff as it is now.
    Review {
        worktree: PathBuf,
    },
    /// Read readiness facts of this worktree or task folder from a host that
    /// speaks [`crate::READINESS`].
    Readiness {
        worktree: PathBuf,
    },
    /// Change the review comments kept for a worktree; answered as `Review`
    /// is, after the change.
    ChangeReview {
        worktree: PathBuf,
        change: Box<tsumugi_model::review::Change>,
    },
    /// The review threads on lines of the open pull request of the branch a
    /// worktree has checked out, read from GitHub through `gh`. Reads only.
    LineThreads {
        worktree: PathBuf,
    },
    /// The files of a worktree's changes marked viewed.
    Viewed {
        worktree: PathBuf,
    },
    /// The lines of a worktree's files its sessions' agents wrote, as the
    /// files read now.
    Written {
        worktree: PathBuf,
    },
    /// Mark the file of `mark` viewed, or not; answered as `Viewed` is.
    MarkViewed {
        worktree: PathBuf,
        mark: tsumugi_model::review::Viewed,
        viewed: bool,
    },
    /// Read the guide for this change, judged against its current diff.
    ReviewGuide {
        worktree: PathBuf,
        rev: tsumugi_model::repository::Rev,
    },
    /// Check and keep a guide for this change, replacing any prior guide.
    KeepReviewGuide {
        worktree: PathBuf,
        rev: tsumugi_model::repository::Rev,
        draft: Box<tsumugi_model::review::GuideDraft>,
    },
    /// Delete the guide of this change; answered as `ReviewGuide` is.
    DeleteReviewGuide {
        worktree: PathBuf,
        rev: tsumugi_model::repository::Rev,
    },
    /// Run the recipe's agent once, then check and keep its guide.
    GenerateReviewGuide {
        worktree: PathBuf,
        rev: tsumugi_model::repository::Rev,
        profile: Option<tsumugi_model::profile::ProfileId>,
        args: Vec<String>,
        template: String,
    },
    /// Read the merge readiness of a worktree or a task folder, as the
    /// window judges it. Needs version 58 advertised.
    ReadMobileReadiness {
        path: PathBuf,
    },
    /// Read the selected session's branch review at the requested level, of
    /// `range`. A range other than the default needs version 70 advertised.
    ReadMobileReview {
        session: String,
        read: crate::MobileReviewRead,
        #[serde(default, skip_serializing_if = "crate::ReviewRange::is_default")]
        range: crate::ReviewRange,
    },
    /// Where the shared guided review is read to. Reads only; needs version 66
    /// advertised, as do the asks below to `ReadReviewCommentHistory`.
    ReadReviewResume {
        scope: crate::ReviewScope,
    },
    /// Move the position, on the user's own navigation only. Accepted when
    /// `based_on` is the revision last read and `guide` the guide's version;
    /// answered as `ReviewPositionMoved`.
    MoveReviewPosition {
        scope: crate::ReviewScope,
        guide: String,
        based_on: u64,
        position: tsumugi_model::review_resume::ReviewPosition,
    },
    /// What changed since the confirmed review point. Reads only.
    ReadReviewSince {
        scope: crate::ReviewScope,
    },
    /// Confirm the review point the `token` of a `ReviewSince` names;
    /// answered as `ReviewConfirmed`.
    ConfirmReviewPoint {
        scope: crate::ReviewScope,
        token: String,
    },
    /// The comments of the change with the lines around them as they were
    /// and as they read now. Reads only.
    ReadReviewCommentHistory {
        scope: crate::ReviewScope,
    },
    /// Start the work host's configured review recipe for this change.
    StartMobileReviewGuide {
        session: String,
        scope: crate::ReviewScope,
        #[serde(default, skip_serializing_if = "crate::ReviewRange::is_default")]
        range: crate::ReviewRange,
    },
    /// Send a preview if it still represents every unresolved comment.
    SendMobileReview {
        session: String,
        scope: crate::ReviewScope,
        preview: String,
        #[serde(default, skip_serializing_if = "crate::ReviewRange::is_default")]
        range: crate::ReviewRange,
    },
    /// Keep what a window changed of what is written in the prompts.
    KeepDrafts(Box<DraftChanges>),
    ConsumeDraft {
        key: String,
        text: String,
        images: Vec<PathBuf>,
    },
    ViewerChunk {
        entry: PathBuf,
        relative: PathBuf,
        offset: u64,
    },
    /// The image file at `path` as a `data:` URL: whole, or as the small copy
    /// a list draws.
    Picture {
        path: PathBuf,
        whole: bool,
    },
    /// One version of a picture a diff compares, as a `data:` URL: the file
    /// `path` of the worktree as Git has it in `rev`, or the worktree's own
    /// file when `rev` is none. Answered as `Picture` is.
    DiffPicture {
        worktree: PathBuf,
        rev: Option<String>,
        path: String,
    },
    /// The text of one version of a file a diff compares, named as
    /// `DiffPicture` names it, to colour its lines by.
    DiffFile {
        worktree: PathBuf,
        rev: Option<String>,
        path: String,
    },
    /// The commits the revisions `from` and `to` name in `worktree`'s
    /// repository, to compare the later against the earlier; a name that is
    /// not of a commit is refused.
    Compare {
        worktree: PathBuf,
        from: String,
        to: String,
    },
    /// Whether the profile `profile` is logged in, as the CLI it starts says
    /// where it runs it, asked once the terminal `after`, when one is named,
    /// has ended.
    LoginStanding {
        profile: tsumugi_model::profile::ProfileId,
        #[serde(default, with = "crate::wire::wide_opt")]
        after: Option<u128>,
    },
    /// The profiles whose agent has usage limits, each with the login its
    /// limits are of and how that login stands. The limits are in the work.
    UsageProfiles,
    /// Start a terminal that runs the CLI's own login where the profile
    /// `profile` runs it.
    OpenLogin {
        profile: tsumugi_model::profile::ProfileId,
        cols: u16,
        rows: u16,
    },
    /// Delete the folder of its own the profile `profile` keeps its login
    /// in, as the settings say now: one tsumugi made, in which no session
    /// runs.
    DeleteLogin {
        profile: tsumugi_model::profile::ProfileId,
    },
    /// Bring back what the terminal host took with it, chosen by the
    /// daemon ids it ran as.
    BringBack {
        ids: Vec<String>,
    },
    /// Let go of what the terminal host took with it, chosen by the daemon
    /// ids it ran as, so it is offered no more.
    LetGo {
        ids: Vec<String>,
    },
    /// Clone the repository `typed` names with `ghq get` in a terminal held
    /// back until it is released, which goes on showing what the clone
    /// wrote once it ends.
    Clone {
        typed: String,
        cols: u16,
        rows: u16,
    },
    /// Where ghq keeps the repository at `path` under its roots, asked once
    /// the terminal `after` that cloned it has ended.
    Cloned {
        path: String,
        #[serde(with = "crate::wire::wide")]
        after: u128,
    },
    /// Make a worktree of the repository at `repository` that starts at the
    /// head of its pull request `number` on GitHub.
    PullWorktree {
        repository: PathBuf,
        number: u64,
    },
    /// Where a worktree of the repository at `repository` may start: its
    /// checkout's commit and its branches.
    WorktreeStarts {
        repository: PathBuf,
    },
    /// Make the worktree `new` asks for in the repository at `repository`.
    CreateWorktree {
        repository: PathBuf,
        new: tsumugi_model::NewWorktree,
    },
    /// Set up the worktree made at `worktree` of the repository at
    /// `repository`: give it the ignored files and directories the primary
    /// checkout lists, and run its setup script as `choice` and the
    /// repository's run policy say. Asked again with a choice once a person was
    /// asked what an answer of `Asked` held.
    SetupWorktree {
        repository: PathBuf,
        worktree: PathBuf,
        choice: tsumugi_model::SetupChoice,
    },
    /// Put to sleep the sessions with these ids: their programs stop and
    /// their rows and tabs stay, as when they are left alone.
    Sleep {
        ids: Vec<String>,
    },
    /// How the worktree at `path` stands, as far as deleting it loses work.
    WorktreeStanding {
        path: PathBuf,
    },
    /// The worktrees of the repository at `repository` that a cleanup lists,
    /// the main checkout left out, with what is weighed before deleting each.
    CleanupEntries {
        repository: PathBuf,
    },
    /// Set or remove Tsumugi's Git lock on a linked worktree. A client can
    /// ask this of a host that speaks [`crate::WORKTREE_PIN`].
    SetWorktreePinned {
        path: PathBuf,
        pinned: bool,
    },
    /// Delete the worktree at `path`; one with changes only when `force`,
    /// and its branch as `branch` says.
    DeleteWorktree {
        path: PathBuf,
        force: bool,
        branch: tsumugi_model::BranchFate,
    },
    /// How merging the branch of the worktree at `path` into the main
    /// checkout stands. Reads only.
    MergeStanding {
        path: PathBuf,
    },
    /// Merge the branch of the worktree at `path` into the main checkout,
    /// as `changes` says to treat the main checkout's own changes, with
    /// `message` for the merge commit when given, and, with `close_issue`,
    /// close the local issue the worktree's session works on.
    MergeWorktree {
        path: PathBuf,
        changes: tsumugi_model::MainChanges,
        message: Option<String>,
        close_issue: bool,
    },
    /// Bring the main checkout's branch into the branch of the worktree at
    /// `path` and start a session there to resolve what conflicts, leaving
    /// the main checkout as it is.
    ResolveMerge {
        path: PathBuf,
    },
    /// Make `op` in the Git worktree at `worktree`.
    Git {
        worktree: PathBuf,
        op: GitOp,
    },
    /// Switch the checkout at `worktree` to the branch `to` names, refused
    /// while an agent works there.
    SwitchBranch {
        worktree: PathBuf,
        to: tsumugi_model::StartPoint,
    },
    /// Read the pull request or the issue `number` of the repository at
    /// `repository` whole, with what was said on it and the images shown.
    GitHubThread {
        repository: PathBuf,
        listing: tsumugi_model::github::Listing,
        number: u64,
    },
    /// Read afresh the commit the pull request `number` of the repository at
    /// `repository` ends at, and, with `checks`, its checks that failed or
    /// still run, the failed ones with the end of their logs. Reads only.
    GitHubFixContext {
        repository: PathBuf,
        number: u64,
        checks: bool,
    },
    /// Read the log of the Actions job `job` of the repository at
    /// `repository`, as far as it can be read. Reads only.
    GitHubCheckLog {
        repository: PathBuf,
        job: u64,
    },
    /// Write `write` on the pull request or the issue `number` of the
    /// repository at `repository`, as the login `gh` uses there.
    GitHubWrite {
        repository: PathBuf,
        listing: tsumugi_model::github::Listing,
        number: u64,
        write: tsumugi_model::github::Write,
    },
    /// Run the agent of `profile`, the default profile when none, once in the
    /// worktree on the prompt `template` makes for `action` from what the
    /// worktree holds, with `args` added, and answer with the text it printed
    /// as [`Answer::Told`]. Reads and runs the agent only: nothing is
    /// committed, pushed or sent.
    GenerateText {
        worktree: PathBuf,
        action: tsumugi_model::AiAction,
        profile: Option<tsumugi_model::profile::ProfileId>,
        args: Vec<String>,
        template: String,
    },
    /// Correct `raw_text`, what a phone heard its user say to `session`, a
    /// stretch of speech to a line, with a model run once that knows the
    /// session's project and conversation. `existing_text` is what the draft
    /// held before. Answered with [`Answer::Told`], the corrected words
    /// alone. Not a mutation: it changes nothing and is never sent again. A
    /// host that advertises [`crate::VOICE_INPUT`] is asked.
    RefineVoiceInput {
        session: String,
        raw_text: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        existing_text: String,
    },
    /// Run the command `tsumugi <args>` as run in `cwd`, with `input` on its
    /// standard input.
    Run {
        args: Vec<String>,
        cwd: PathBuf,
        input: Option<String>,
    },
}

/// What is made in a Git worktree, each over the files `git status` listed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum GitOp {
    /// Put these changes in the index.
    Stage {
        changes: Vec<tsumugi_model::repository::Change>,
    },
    /// Take these changes out of the index.
    Unstage {
        changes: Vec<tsumugi_model::repository::Change>,
    },
    /// Lose these changes, staged or not.
    Discard {
        changes: Vec<tsumugi_model::repository::Change>,
    },
    /// Put every change of the worktree in the index.
    StageAll,
    /// Apply `patch`, a unified diff of one file's lines, to the index when
    /// `index`, else to the worktree; backwards when `reverse`.
    Apply {
        patch: String,
        index: bool,
        reverse: bool,
    },
    /// Commit what is staged, or with `amend` replace the last commit.
    Commit { message: String, amend: bool },
    /// Push the branch, overwriting the remote's only if it has not moved
    /// since it was fetched when `lease` is set.
    Push { lease: bool },
    /// Pull the branch's upstream.
    Pull,
    /// Give up the merge, rebase, cherry-pick or revert in progress.
    Abort,
    /// Go on with the operation in progress once its conflicts are resolved.
    Resume,
    /// Compare the branch with `base` from now on, or with the one found
    /// when none is given.
    ChooseBase { base: Option<String> },
    /// Apply the commit `commit`, by its full id, to the branch as a commit
    /// of its own.
    CherryPick { commit: String },
    /// Undo the commit `commit`, by its full id, in a commit of its own.
    Revert { commit: String },
    /// Make the branch `name` at the commit `commit`, by its full id,
    /// without checking it out.
    CreateBranch { name: String, commit: String },
    /// Push the branch and open a pull request for it on GitHub, into `base`
    /// or the repository's default branch.
    CreatePull {
        base: Option<String>,
        title: String,
        body: String,
        draft: bool,
    },
}

/// A session to start.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionStart {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pull_request_comments_draft: Option<crate::PullRequestCommentsDraftClaim>,
    pub agent: Agent,
    /// The profile it starts from, which has to start `agent`; `agent`'s
    /// default profile when none is named.
    #[serde(default)]
    pub profile: Option<tsumugi_model::profile::ProfileId>,
    pub name: String,
    /// Whether the person starting it gave the name, which its agent then
    /// never changes; a name made from the prompt is the agent's to change.
    #[serde(default)]
    pub name_given: bool,
    /// Where it runs, or the draft's place a new folder is made under when
    /// it is the scratch folder.
    pub cwd: HostPath,
    /// Made from a draft, whose place may be the scratch folder.
    pub draft: bool,
    pub model: Option<String>,
    /// The reasoning effort it starts at; its profile's own when none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    pub permissions: AgentPermissions,
    pub prompt: String,
    pub images: Vec<PathBuf>,
    /// The conversation it continues, by its id.
    pub resume: Option<String>,
    /// Whether it continues a copy of `resume`'s conversation, which its
    /// agent makes, and leaves the conversation itself as it was.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fork: bool,
    /// The folder of a profile's own that keeps the conversation it
    /// continues, which it has to run in; none for its agent's own
    /// environment.
    #[serde(default)]
    pub home: Option<PathBuf>,
    pub cols: u16,
    pub rows: u16,
}

/// A shell, a Neovim or a command to start.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalStart {
    pub name: String,
    pub cwd: HostPath,
    pub program: TerminalProgram,
    /// The text of the shell command a command terminal runs, given to the
    /// shell as one argument; none for any other terminal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script: Option<String>,
    /// A repository review opened after the user's Neovim configuration loads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diff: Option<tsumugi_model::repository::Spot>,
    /// The line of the review's file, on its new side, Neovim puts its
    /// cursor on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    /// The file Neovim starts on.
    pub file: Option<PathBuf>,
    /// For a floating shell, `cwd` is the active pane's suggested directory.
    /// The work host decides whether to follow it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub floating: bool,
    pub cols: u16,
    pub rows: u16,
}

/// How the terminal host stands against the work host's build.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TerminalHostStanding {
    /// None listens.
    Absent,
    /// It speaks a version of the terminal protocol this build does.
    Works,
    /// It speaks none: of the build it says, or none when it is too old to
    /// say which versions it speaks.
    Old { build: Option<String> },
}

impl Ask {
    /// Whether answering it waits on something that may take as long as the
    /// user likes, so the answer is worth nothing once the one who asked has
    /// hung up; every other ask is answered whether or not it is waited for.
    pub fn waits(&self) -> bool {
        match self {
            Self::LoginStanding { after, .. } => after.is_some(),
            Self::Cloned { .. } => true,
            Self::Run { args, .. } => {
                matches!(args.as_slice(), [terminal, wait, ..] if terminal == "terminal" && wait == "wait")
            }
            _ => false,
        }
    }
}

/// How the memory of a bot is tidied.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotTidy {
    /// Whether its nightly tidy is on.
    pub nightly: bool,
    /// Whether a tidy that ended well is followed by a switch to a new Home
    /// Chat.
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub new_chat: bool,
    /// Whether a tidy of it runs.
    pub running: bool,
    /// How the last tidy ended; none before the first.
    pub last: Option<BotTidyLast>,
    /// What the last tidy changed, as a diff; empty when nothing.
    pub diff: String,
}

/// One connector of a bot, as the bot sheet shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotConnector {
    pub id: String,
    pub label: String,
    /// Whether the bot's sessions are given its tools.
    pub enabled: bool,
    /// Whether the OAuth client's id and secret are kept.
    pub client: bool,
    pub signed_in: bool,
    /// A shell script, to run in a terminal on the work machine, that signs
    /// the bot in. It holds no secret.
    pub sign_in: String,
}

/// How a tidy of a bot's memory ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotTidyLast {
    pub started_ms: u64,
    pub ended_ms: u64,
    /// Whether the memory is not what it was.
    pub changed: bool,
    /// Whether the soul had to be put back.
    pub soul_restored: bool,
    /// When the bot was switched to a new Home Chat after it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat_switched_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub chat_ended: bool,
    /// Whether the Home Chat was left alone to preserve work, a reply or input.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub chat_left: bool,
}

fn yes() -> bool {
    true
}

fn is_yes(on: &bool) -> bool {
    *on
}

/// What a widget reads of a bot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotLatestReply {
    /// Kept separate so a client never announces an old reply as new.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous: Option<tsumugi_model::catch_up::PreviousReply>,
    /// Its Home Chat as the notification stream tells of a session; none
    /// while none is listed.
    pub chat: Option<crate::SessionState>,
    /// The latest thing the agent said there; none where it cannot be read.
    pub reply: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LayoutTerminal(#[serde(with = "crate::wire::terminal")] pub TerminalSession);

/// What came of an ask.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Answer {
    QueuedTaken {
        text: String,
        images: Vec<PathBuf>,
    },
    /// A run without a base64 PNG or an error is still drawing.
    BotDrawing {
        profiles: Vec<(String, String)>,
        run: Option<String>,
        png: Option<String>,
        error: Option<String>,
    },
    BotLatestReply(Box<BotLatestReply>),
    /// The entries after a list, save or delete. Only Variables include values.
    ProjectSecrets {
        entries: Vec<crate::ProjectSecret>,
    },
    CatchUp(tsumugi_model::catch_up::Snapshot),
    CatchUpAcknowledged(tsumugi_model::catch_up::Acknowledged),
    Report(tsumugi_model::ReportRead),
    EndedSession(Box<tsumugi_model::EndedSession>),
    MobileSettings(Box<crate::MobileSettingsSnapshot>),
    /// The merge readiness of a path.
    MobileReadiness(Box<crate::MobileReadiness>),
    MobileSettingsSaved(Box<crate::MobileSettingsSnapshot>),
    MobileSettingsConflict {
        message: String,
        current: Box<crate::MobileSettingsSnapshot>,
    },
    PullRequestComments {
        pending: Vec<crate::PullRequestComment>,
        draft: Option<crate::PullRequestCommentsDraft>,
        projects: Vec<String>,
        stale: bool,
        send_unavailable: Option<String>,
    },
    PullRequestCommentsSent {
        delivery: crate::PullRequestCommentDelivery,
    },
    PhoneLogin(crate::PhoneLoginProgress),
    Readiness(ReadinessRead),
    PhoneLoginProfiles {
        profiles: Vec<crate::PhoneLoginProfile>,
    },
    Unconfirmed {
        text: String,
    },
    /// The screen of a session's console.
    SessionScreen {
        screen: crate::SessionScreen,
    },
    TerminalScreen {
        screen: crate::TerminalScreen,
    },
    DraftConsumed {
        cleared: bool,
    },
    ObsidianVault {
        vault: ObsidianVault,
    },
    PathEntries {
        entries: Vec<crate::PathEntry>,
    },
    /// What the conversation says; none when the host cannot read it.
    PastPreview {
        preview: Option<tsumugi_model::Preview>,
    },
    /// How a bot's memory is tidied.
    BotTidy {
        tidy: BotTidy,
    },
    BotSlack {
        state: SlackState,
    },
    /// The connectors of a bot, in the order of the catalog.
    BotConnectors {
        connectors: Vec<BotConnector>,
    },
    /// The MCP servers kept on the work host.
    McpServers(Box<crate::McpServerList>),
    /// The list was saved; this is it as it stands.
    McpServersSaved(Box<crate::McpServerList>),
    /// The list was not saved, and why.
    McpServersRefused(Box<crate::McpRefused>),
    /// A page of the registry.
    McpRegistry(Box<crate::McpRegistryPage>),
    /// The registry gave no page.
    McpRegistryFailed {
        error: crate::McpRegistryError,
    },
    McpOAuth(Box<crate::McpOAuthStatus>),
    McpOAuthLogin {
        authorize_url: String,
        redirect_uri: String,
    },
    /// What probing the kept server of `id` found.
    McpProbed {
        id: String,
        status: crate::McpProbeStatus,
    },
    /// The servers other tools have. `problems` names the files that could
    /// not be read, and `truncated` says that more directories were known
    /// than were looked in.
    McpDiscovered {
        found: Vec<crate::DiscoveredMcpServer>,
        problems: Vec<crate::McpDiscoveryProblem>,
        truncated: bool,
    },
    /// A login to a bot's connector begun: where to send the user, and the
    /// address the service redirects to, which the login's state is read from.
    BotConnectorLogin {
        authorize_url: String,
        redirect_uri: String,
    },
    /// Every skill the work machine has.
    Skills(tsumugi_model::skills::SkillInventory),
    /// A skill's `SKILL.md`.
    SkillPreview(tsumugi_model::skills::SkillPreview),
    /// What came of each place a shipped skill went to.
    ShippedSkills {
        outcomes: Vec<tsumugi_model::skills::ShippedOutcome>,
    },
    /// What skills.sh found.
    SkillSearch {
        results: Vec<tsumugi_model::skills::SkillSearchResult>,
    },
    /// What naming a skill in a repository came to: the proposal, or the
    /// skills to choose from.
    ExternalSkill {
        skill: Box<tsumugi_model::skills::ExternalSkill>,
    },
    /// What an install of an external skill wrote.
    SkillInstalled(tsumugi_model::skills::SkillInstalled),
    /// What a delete did.
    SkillDeleted(tsumugi_model::skills::SkillDeleted),
    /// Whether a bot's Home Chat runs or would be resumed.
    BotHomeChat {
        exists: bool,
    },
    Mutation {
        status: crate::MutationState,
    },
    MutationEpoch {
        epoch: u64,
    },
    /// The session started, by its id, held until released.
    Session {
        id: String,
    },
    /// The daemon session to select after opening a bot's Home Chat or side chat.
    BotChat {
        session: String,
    },
    /// A new Home Chat was asked for while the one running is in a turn: the
    /// switch is made when the turn ends.
    BotChatReserved,
    /// A new Home Chat was asked for while the one running waits for the
    /// user, for what `what` says; it was left as it is.
    BotChatWaits {
        what: String,
    },
    /// The terminal started, held until released.
    Terminal {
        #[serde(with = "crate::wire::terminal")]
        terminal: TerminalSession,
    },
    LayoutStarted {
        results: Vec<Result<LayoutTerminal, String>>,
    },
    TerminalForeground {
        name: Option<String>,
    },
    TerminalHost {
        standing: TerminalHostStanding,
    },
    /// The image was kept here.
    Kept {
        path: PathBuf,
    },
    /// What Git told of a commit, push or pull that went through.
    Told {
        text: String,
    },
    /// The pull request that was opened.
    PullCreated {
        number: u64,
        url: String,
    },
    /// The worktree was made here.
    Worktree {
        path: PathBuf,
    },
    /// What came of setting up a worktree.
    WorktreeSetup {
        setup: tsumugi_model::WorktreeSetup,
    },
    /// Where a worktree may start.
    WorktreeStarts {
        starts: Vec<tsumugi_model::StartChoice>,
    },
    /// How a worktree stands.
    WorktreeStanding {
        standing: tsumugi_model::WorktreeStanding,
    },
    /// How merging a worktree's branch into the main checkout stands.
    MergeStanding {
        standing: tsumugi_model::MergeStanding,
    },
    /// What came of merging a worktree's branch into the main checkout.
    Merged {
        merged: tsumugi_model::Merged,
    },
    /// How many sessions slept, and the names of those that could not be woken
    /// again and so run on.
    Slept {
        count: usize,
        left: Vec<String>,
    },
    /// The worktrees a cleanup lists.
    CleanupEntries {
        entries: Vec<tsumugi_model::CleanupEntry>,
    },
    /// The worktree was deleted, with what became of its branch.
    WorktreeRemoved {
        removed: tsumugi_model::WorktreeRemoved,
    },
    /// The pull request or the issue asked for, read whole.
    Thread {
        thread: Box<tsumugi_model::github::Thread>,
    },
    /// What a request to fix a pull request needs, read afresh.
    FixContext {
        context: tsumugi_model::github::FixContext,
    },
    /// A check's job log, as far as it could be read.
    CheckLog {
        log: tsumugi_model::github::CheckLog,
    },
    ViewerChunk {
        total: u64,
        data: String,
    },
    /// The image asked for, or none when it cannot be read or shown.
    Picture {
        url: Option<String>,
    },
    /// The file asked for, or none when it is not there, is not UTF-8 text or
    /// is over 256 KB.
    DiffFile {
        text: Option<String>,
    },
    /// The review threads on lines of a branch's pull request.
    LineThreads {
        threads: Vec<tsumugi_model::github::LineThread>,
    },
    /// The files of a worktree's changes marked viewed.
    Viewed {
        marks: Vec<tsumugi_model::review::Viewed>,
    },
    /// The guide of the requested change, if one is kept.
    ReviewGuide {
        guide: Option<Box<tsumugi_model::review::JudgedGuide>>,
    },
    ReviewResume {
        resume: Box<tsumugi_model::review_resume::ReviewResume>,
    },
    /// The answer to a move: whether it was written, and the position as it
    /// stands after it, which is the current one when it was refused.
    ReviewPositionMoved {
        accepted: bool,
        resume: Box<tsumugi_model::review_resume::ReviewResume>,
    },
    ReviewSince {
        since: Box<tsumugi_model::review_resume::ReviewSince>,
    },
    /// The answer to a confirmation: whether the point was set, and the
    /// changes since as they stand after it.
    ReviewConfirmed {
        confirmed: bool,
        since: Box<tsumugi_model::review_resume::ReviewSince>,
    },
    ReviewCommentHistory {
        comments: Vec<tsumugi_model::review_resume::CommentHistory>,
    },
    MobileReviewCount {
        count: Option<u32>,
    },
    MobileReviewOverview {
        overview: Box<crate::MobileReviewOverview>,
    },
    MobileReviewPatch {
        patch: Box<crate::MobileReviewPatch>,
    },
    /// The lines of a worktree's files its sessions' agents wrote.
    Written {
        files: Vec<tsumugi_model::review::Written>,
    },
    /// The commits two revisions compared name, by their full ids.
    Compared {
        from: String,
        to: String,
    },
    /// What the command wrote, and its exit status.
    Ran {
        stdout: String,
        stderr: String,
        code: i32,
    },
    /// Whether a profile is logged in, as the CLI it starts said.
    LoginStanding {
        standing: tsumugi_model::profile::LoginStanding,
    },
    /// The profiles whose agent has usage limits.
    UsageProfiles {
        profiles: Vec<crate::UsageProfile>,
    },
    /// What came of bringing back each one chosen.
    BroughtBack {
        outcomes: Vec<tsumugi_model::BroughtBack>,
    },
    /// Where ghq keeps the repository cloned, or none when it keeps none
    /// there: the clone failed.
    Cloned {
        dir: Option<PathBuf>,
    },
    /// What is written in the prompts, as kept.
    Drafts(Box<Drafts>),
    /// The review comments of a worktree, in the order they were made.
    Review {
        comments: Vec<tsumugi_model::review::Judged>,
    },
    Done,
    /// It failed, for this reason, said to the user.
    Failed {
        text: String,
    },
}

/// Readiness facts that live on the work host and are read on demand.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadinessRead {
    /// None when the repository has no gate or its status could not be read.
    pub gate: Option<GateRead>,
    /// None when the local review could not be read.
    pub local_review: Option<LocalReview>,
    /// The task's worktrees with commits ahead of their bases, when known.
    pub unmerged_worktrees: Option<Vec<UnmergedWorktree>>,
    /// Concurrent changes to paths this task shares with other active tasks.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub task_overlaps: Vec<TaskOverlap>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskOverlap {
    pub path: String,
    pub level: TaskOverlapLevel,
    pub reason: TaskOverlapReason,
    pub sides: [TaskOverlapSide; 2],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskOverlapLevel {
    File,
    Lines,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskOverlapReason {
    Path,
    NoCommonBase,
    NoTextPatch,
    SeparateLines,
    TouchingLines,
    Unread,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskOverlapSide {
    pub number: u64,
    pub worktree: PathBuf,
    pub rev: tsumugi_model::repository::Rev,
    pub change: tsumugi_model::repository::Change,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnmergedWorktree {
    pub path: PathBuf,
    pub repository: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GateRead {
    pub commit: String,
    pub status: GateStatus,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalReview {
    pub open: usize,
    /// The change the first open comment belongs to, if there is one.
    pub first: Option<tsumugi_model::repository::Rev>,
}

/// How the latest gate run of the worktree's current commit stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GateStatus {
    NeverRun,
    Queued,
    Running,
    Passed,
    Failed {
        terminal: Option<tsumugi_model::TerminalResourceId>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SlackChange {
    Connect {
        app_token: crate::Secret,
        bot_token: crate::Secret,
    },
    Remove,
    Enabled(bool),
    Allow(String),
    Ignore(String),
    Revoke(String),
    AutoReply(bool),
}
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SlackStatus {
    #[default]
    Off,
    Connecting,
    Connected,
    Failed(String),
}
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlackState {
    pub status: SlackStatus,
    pub retrying: bool,
    pub workspace: Option<String>,
    pub enabled: bool,
    pub allowed: Vec<String>,
    pub pending: Vec<SlackPending>,
    pub names: std::collections::BTreeMap<String, String>,
    pub automatic_replies: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlackPending {
    pub member: String,
    pub channel: String,
    pub received_ms: i64,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(words: &[&str]) -> Ask {
        Ask::Run {
            args: words.iter().map(|w| w.to_string()).collect(),
            cwd: "/src".into(),
            input: None,
        }
    }

    #[test]
    fn waiting_for_a_clone_ends_with_the_one_who_asked() {
        assert!(
            Ask::Cloned {
                path: "github.com/o/r".into(),
                after: 1
            }
            .waits()
        );
    }

    #[test]
    fn waiting_for_a_terminal_s_output_ends_with_the_one_who_asked() {
        assert!(run(&["terminal", "wait", "--terminal", "x", "--text", "ready"]).waits());
        assert!(!run(&["terminal", "screen", "--terminal", "x"]).waits());
        assert!(!run(&["wait"]).waits());
        assert!(!run(&[]).waits());
    }
}
