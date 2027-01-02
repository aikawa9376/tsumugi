//! What can happen to the window: what the user does, what the window is
//! told, and what the work host says.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::PathBuf;

use tsumugi_model::{Agent, EnvironmentId, Key, TerminalSession};
use tsumugi_protocol::Event;

use crate::actions::Action;
use crate::chrome::panels::layout::{Layout, Side};
use crate::console::Probe;
use crate::content::{Area, Border, DraftOptions, DropAt, Opening, Tab, WindowId};
use crate::details::{self, Component};
use crate::keymap::Context;
use crate::overlay::confirm::Ask;
use crate::overlay::context_menu::{Reach, Target};
use crate::overlay::rename::Place as RenamePlace;
use crate::prompt::send::Taken;
use crate::tree;
use crate::tree::Place;
use crate::tree::nav::Item;
use crate::zoom;

#[derive(Debug, Clone, PartialEq)]
pub enum Msg {
    SidebarPanel(crate::sidebar::Panel),
    SidebarSelect(crate::sidebar::NodeKey),
    /// The sidebar's cursor rested after the move so counted
    /// ([`crate::effect::Effect::PreviewSoon`]).
    PreviewDue(u64),
    SidebarFold(crate::sidebar::NodeKey),
    SidebarFilter(String),
    SidebarFiltering(bool),
    /// It is now `0` milliseconds since the Unix epoch, which the board
    /// tells how long its cards have been quiet by.
    BoardClock(u64),
    BoardTasks(bool),
    BoardInspect(EnvironmentId, String),
    /// The board is searched for `0`.
    BoardQuery(String),
    /// The board is narrowed to a project, or no longer is.
    BoardProject(String),
    /// The board is narrowed to a lane, or no longer is.
    BoardLane(crate::board::Lane),
    /// The card of a session was pointed at.
    BoardSelect(EnvironmentId, String),
    /// The board's search field took the keys, or gave them back.
    BoardSearching(bool),
    LocalIssuesClose,
    /// The issue of this id is edited from now, or none is: what was attached
    /// to an edit before lets go.
    IssueEdit(Option<String>),
    /// The words of the issue sheet's form as they stand, kept for when the
    /// sheet is opened again.
    IssueDraft {
        id: String,
        title: String,
        body: String,
    },
    /// The words of a project's New Task form as they stand.
    TaskDraft {
        environment: EnvironmentId,
        project: String,
        id: String,
        title: String,
        body: String,
    },
    LocalIssueShow(EnvironmentId, String),
    /// The details followed a row of the dependency tree to another issue,
    /// keeping the one left on the way back.
    LocalIssueVisit(EnvironmentId, String),
    /// The details went back to the issue they were on before the last visit.
    LocalIssueBack,
    /// The new task's request was sent or put away.
    NewTaskClose,
    EditProject(EnvironmentId, String),
    EditBot(EnvironmentId, String, String),
    /// The project's sheet was put away.
    ProjectSheetClose,
    /// The bot's sheet was put away.
    BotSheetClose,
    /// Read the report of a scheduled run, by its id.
    ReportShow(EnvironmentId, u64),
    ReportClose,
    /// Open the sheet of local issues, which lists the schedules.
    SchedulesShow,
    /// Go to the session or the issue the report shown came from.
    ReportFollow,
    /// The lesson candidate's sheet was put away.
    LessonClose,
    /// The lesson candidate `id` was approved or dismissed.
    LessonSettled(EnvironmentId, u64),
    /// Show the session with this code, or its summary once it has ended.
    EndedShow(EnvironmentId, tsumugi_model::SessionCode),
    /// What the work host answered the ask numbered `asked`.
    EndedRead {
        asked: u64,
        answer: Box<tsumugi_protocol::Answer>,
    },
    EndedRetry,
    /// Have a model write a summary of the ended session shown.
    EndedSummarize,
    /// What the work host answered the summary asked for by the sheet
    /// numbered `asked`.
    EndedSummarized {
        asked: u64,
        answer: Box<tsumugi_protocol::Answer>,
    },
    /// Go on with the conversation of the ended session shown.
    EndedResume,
    /// Go to the issue the ended session shown worked on.
    EndedIssue,
    EndedClose,
    /// Put the sheet of resources away.
    ResourcesClose,
    /// The window opened, with the home directory the paths it draws
    /// shorten to `~`.
    Opened {
        home: PathBuf,
        /// The environment the window's work host is.
        environment: EnvironmentId,
    },
    /// The window shows `environment` too, called `name`, or the name of one
    /// it shows changed.
    EnvironmentOpened {
        environment: EnvironmentId,
        name: String,
    },
    /// `environment` is no longer kept, or is archived, so the window no
    /// longer lists it; the environment it was started in stays.
    EnvironmentRemoved(EnvironmentId),
    /// `environment`, one the window shows, is on a work machine rather than
    /// this computer, so its files are not on this computer's disk.
    OnWorkMachine(EnvironmentId),
    /// The window was brought to the front, or sent to the back.
    WindowFocused(bool),
    /// A key asked to zoom.
    Zoom(zoom::Step),
    /// This computer's key bindings file, as the window read it now.
    KeysRead(tsumugi_protocol::ConfigFile),
    /// What this computer makes the details panel of, for every environment.
    PanelChosen(crate::details::DetailsLayout),

    // The side panels.
    /// The layout kept from the last run was read.
    PanelsKept(Layout),
    FloatingPlaced(Option<crate::chrome::panels::layout::FloatingRect>),
    /// The window's body was drawn this many pixels wide.
    BodyResized(f64),
    /// Show or hide a side panel.
    PanelToggle(Side),
    /// Show a side panel, if it is hidden.
    PanelShow(Side),
    /// A side panel back at its width as designed.
    PanelReset(Side),
    /// The pointer took a side panel's edge at `x`.
    PanelDragStart {
        side: Side,
        x: f64,
    },
    /// The pointer moved to `x`.
    PanelDragMove {
        x: f64,
    },
    /// The pointer let go, or left the window.
    PanelDragEnd,

    // The status line.
    /// Show this in the status line until something replaces it, or clear it.
    Status(Option<String>),
    BroadcastUnavailable,
    /// Show this in the status line for a while.
    Notice(String),
    /// The notice numbered `notice`, saying `text`, has been shown long enough.
    NoticeLapsed {
        notice: u64,
        text: String,
    },
    /// A source that last failed with `last` now fails with `now`, or reads.
    Failing {
        last: Option<String>,
        now: Option<String>,
    },

    // The keys help.
    /// Show the keys help for these areas, nearest first.
    KeysHelpOpen(Vec<Context>),
    KeysHelpClose,

    /// The work host of `environment` said `event`.
    Host {
        environment: EnvironmentId,
        event: Event,
    },

    // The work.
    /// List the sessions again now, looking afresh at where they run.
    Relist,
    /// When the user last typed into each session of `environment` shown,
    /// by its terminal.
    Typed {
        environment: EnvironmentId,
        inputs: BTreeMap<u128, u64>,
    },
    LayoutOpened {
        batch: Box<crate::content::LayoutBatch>,
        ids: Vec<Option<u128>>,
    },
    /// The window started this terminal in `environment`.
    TerminalOpened {
        environment: EnvironmentId,
        terminal: TerminalSession,
    },
    /// A terminal asked to open as `opening` could not be started.
    TerminalFailed {
        opening: crate::content::Opening,
    },
    /// The pane of a terminal this window started exited, or could not be
    /// attached, before any listing held the terminal.
    TerminalLost {
        environment: EnvironmentId,
        id: u128,
    },
    /// The window ended the terminal by this id in `environment`.
    TerminalClosed {
        environment: EnvironmentId,
        id: u128,
    },

    // The content.
    /// The window opened, with the content as it last closed and where a
    /// session started with nothing open runs.
    ContentOpened {
        kept: crate::content::Kept<String>,
        scratch: PathBuf,
    },
    /// The keys go to this area.
    Focus(Area),
    /// Show `thing` where the user is, or as `how` says, in the worktree
    /// `place` when one is given.
    Show {
        thing: Tab,
        place: Option<Place>,
        how: Option<Opening>,
    },
    /// Show the session by this id of this environment wherever it runs,
    /// and select its row.
    ShowSession(EnvironmentId, String),
    /// Show a new session's draft in this worktree; `write` gives the keys
    /// to the prompt to write its first prompt.
    Draft {
        worktree: PathBuf,
        write: bool,
    },
    /// Open what a row stands for, where `how` says; `take_keys` gives the
    /// keys to what opened.
    OpenRow {
        item: Item,
        how: Option<Opening>,
        take_keys: bool,
    },
    /// Open a new session's draft in `worktree` of `environment` with
    /// `prompt` written in it, the keys in the prompt.
    DraftWritten {
        environment: EnvironmentId,
        worktree: PathBuf,
        prompt: String,
    },
    OpenPullRequestDraft {
        environment: EnvironmentId,
        pull: tsumugi_model::github::PullKey,
        draft: tsumugi_protocol::PullRequestCommentsDraft,
    },
    RestorePullRequestDraftClaim {
        draft: Tab,
        claim: tsumugi_protocol::PullRequestCommentsDraftClaim,
    },
    /// Edit the file at this path in a Neovim started in its folder in the
    /// environment, or in the one already on it; the keys go to that Neovim.
    EditFile(EnvironmentId, PathBuf),
    /// Open the file at this path of the environment as its row in the tree
    /// opens, in the worktree it lies in or else its own folder: a document
    /// shown links to it.
    OpenFile(EnvironmentId, PathBuf),
    OpenFileAt {
        environment: EnvironmentId,
        path: PathBuf,
        line: Option<u32>,
        col: Option<u32>,
    },
    /// [`Msg::OpenFile`] where `how` says: in a tab or a split of its own.
    OpenFileIn(EnvironmentId, PathBuf, crate::content::Opening),
    /// Review this repository spot in a dedicated tab or the user's Neovim,
    /// which puts its cursor on `line` of the file, on its new side.
    OpenDiff {
        environment: EnvironmentId,
        worktree: PathBuf,
        spot: tsumugi_model::repository::Spot,
        neovim: bool,
        line: Option<u32>,
    },
    /// A key chose how the diff tabs of the worktree are drawn; kept for the
    /// worktree.
    DiffView {
        environment: EnvironmentId,
        worktree: PathBuf,
        choice: crate::diff_view::Choice,
    },
    /// The file `path` of the worktree's diff tabs is shown whole, or as
    /// its hunks again.
    DiffUnfold {
        environment: EnvironmentId,
        worktree: PathBuf,
        path: String,
    },
    /// A row was clicked: it opens as `cursor.go` opens it.
    RowClicked(Item),
    /// Move the tree cursor to a visible row without opening it.
    TreeCursor(Item),
    /// A key or a menu asked the content to do this.
    Window(Action),
    /// A web link pressed in a conversation, a pull request, an issue or a
    /// document of `environment`; `modifier` when it was pressed with the
    /// keys that send one link the other way than the settings do.
    OpenLink {
        environment: EnvironmentId,
        url: String,
        modifier: bool,
    },
    /// A window was clicked.
    WindowFocus(WindowId),
    /// A tab was clicked, by its place counted from 0.
    TabShow(usize),
    ConversationEarlier {
        tab: Tab,
        messages: usize,
    },
    SessionConversation {
        tab: Tab,
        shown: bool,
    },
    /// A menu was opened on the tab of a window showing this.
    TabReveal(Tab),
    /// `from` shows as `to` from now on, as a draft does once it starts.
    Replace {
        from: Tab,
        to: Tab,
    },
    /// The shell by this id of `environment` closed.
    ShellClosed {
        environment: EnvironmentId,
        id: u128,
    },
    /// The pointer took a border between windows at `from` along its axis,
    /// the split it divides drawn `px` long.
    WindowDragStart {
        border: Border,
        from: f64,
        px: f64,
    },
    /// The pointer moved to `pos` along the border's axis.
    WindowDragMove(f64),
    /// The pointer let go, or left the window.
    WindowDragEnd,
    /// The pointer pressed a window's strip, or the tab at `tab` for its
    /// focused window, at `x`, `y`, to drag it.
    WindowMoveStart {
        window: WindowId,
        tab: Option<usize>,
        x: f64,
        y: f64,
    },
    /// The pointer moved to `x`, `y`, over where a window dragged would go,
    /// if anywhere.
    WindowMoveOver {
        x: f64,
        y: f64,
        over: Option<DropAt>,
    },
    /// The pointer let a window go, or left the window.
    WindowMoveEnd,
    /// Open a terminal running the CLI's own login where this profile runs
    /// it.
    OpenLogin {
        environment: EnvironmentId,
        profile: tsumugi_model::profile::ProfileId,
    },
    /// A repository chosen in the picker was cloned into `dir`, to be taken
    /// for `then` as its row was chosen.
    Cloned {
        environment: EnvironmentId,
        dir: PathBuf,
        then: crate::picker::Then,
    },
    /// The profile chosen for this draft, or for the next one.
    DraftProfile {
        tab: Option<Tab>,
        profile: tsumugi_model::profile::ProfileId,
    },
    /// The options chosen for this draft, or for the next one.
    DraftOptions {
        tab: Option<Tab>,
        options: DraftOptions,
    },
    /// The sessions shown live here, or being attached to, each by its
    /// environment and its id.
    PanesLive(BTreeSet<(EnvironmentId, String)>),
    TerminalSignal {
        title: Option<String>,
        tab: Tab,
        cwd: Option<String>,
        machine: Option<String>,
        attention: bool,
    },

    // The tree.
    /// Select this row, or none.
    TreeSelect(Option<Item>),
    /// A key was pressed on the tree.
    TreeKey(tree::Key),
    /// Show the rows under `row`, or hide them.
    TreeFold {
        row: Item,
        open: bool,
    },
    TreeFoldToggle(Item),
    /// The filter now holds this.
    TreeFilter(String),
    /// The filter's field took the keys, or gave them up.
    TreeFiltering(bool),
    /// List every worktree, or only those where something runs.
    TreeEveryWorktree,
    /// List only the work that runs, waits or failed, or the whole tree.
    TreeActiveOnly,

    // The details panel.
    /// What the window tells the details panel that the tree does not.
    DetailsShown(Box<details::Told>),
    /// The tab at this place, from 0, was chosen.
    DetailsTab(usize),
    /// The tab this far along was asked for.
    DetailsTabStep(isize),
    /// The tab that shows this component was asked for.
    DetailsShowComponent(Component),
    /// Open Cleanup for the repository that holds the worktree.
    OpenWorktreeCleanup {
        environment: EnvironmentId,
        path: PathBuf,
    },
    /// A key was pressed on the panel.
    DetailsKey(details::Key),
    /// A row of the overview was clicked.
    DetailsClick(usize),
    /// A row of the changes or the log was clicked.
    DetailsOpenRow(usize),
    /// The title of a node of the timeline's rollup was clicked: its session
    /// is shown.
    DetailsJump(usize),
    /// A row of the overview was picked to open a menu on.
    DetailsSelect(usize),
    /// Back out of the row opened.
    DetailsBack,
    /// What the panel shows changed by the window's hand; read it again now.
    DetailsReadAgain,

    // The picker.
    /// Open the picker that goes to a session or starts one.
    PickerOpen,
    /// Open the picker on the directories alone, to add one to the tree.
    PickerAddOpen,
    /// Open the list of past conversations on where the focused window
    /// works.
    ResumeOpen,
    /// Open the list of what the terminal host of the environment took
    /// with it, to choose what comes back.
    InterruptedOpen(EnvironmentId),
    /// Open the list of what needed the user.
    NoticesOpen,
    CatchUpOpen,
    CatchUpConnection {
        view: u64,
        connection: Option<crate::catch_up::Connection>,
    },
    CatchUpRefresh,
    CatchUpAcknowledge(crate::catch_up::Confirmation),
    CatchUpResult {
        view: u64,
        epoch: u64,
        operation: crate::catch_up::Operation,
        answer: tsumugi_protocol::Answer,
        at_ms: u64,
    },
    CatchUpOpenDestination(crate::catch_up::Destination),
    /// What the window read of the notices when it last closed.
    ReadsRestored(crate::notices::Reads),
    /// What the window silenced when it last closed.
    MutesRestored(crate::notices::Mutes),
    /// What the window arranged of the tree when it last closed.
    OrganizeRestored(crate::tree::Organize),
    SessionDismissReplyWait {
        environment: EnvironmentId,
        id: String,
    },
    /// Mark a session unread, as if it had finished out of view.
    SessionMarkUnread {
        environment: EnvironmentId,
        id: String,
    },
    /// Silence the notifications of a workspace or a worktree, or let them
    /// be told again.
    NotificationsMute {
        environment: EnvironmentId,
        path: std::path::PathBuf,
    },
    PickerClose,
    /// Its query field now holds this.
    PickerQuery(String),
    /// A key its query field does not type with, or any key in its
    /// directory tree.
    PickerKey(Key),
    /// A row was chosen, by its place among those drawn.
    PickerChoose(usize),
    /// A scope of the picker going to a session was clicked, by its place
    /// counted from 0.
    PickerScope(usize),
    /// A directory was chosen in the directory tree.
    PickerDir(PathBuf),
    PickerFolder {
        row: crate::picker::filer::Row,
        toggle: bool,
    },
    /// List every directory's conversations, or the directory's again.
    PickerEvery,
    /// Open the list of the commands the project keeps.
    CommandsOpen,
    LayoutsOpen,
    LayoutName(String),
    /// Open `0` in a tab behind the one shown, the keys staying where they
    /// are.
    OpenBehind(Tab),
    /// Text typed into the command being written.
    CommandsTyped(crate::picker::commands::Typed),

    /// Run `action`, which `key` ran or a click when none, where the keys
    /// are now, with what the window knows of its programs then.
    Perform {
        action: Action,
        key: Option<Key>,
        probe: Box<Probe>,
    },

    // The console.
    /// A key pressed where no field of the window's own takes it, with what
    /// the window knows of its programs then.
    Key {
        key: Key,
        probe: Box<Probe>,
    },
    /// Text typed, or pasted, where the keys are.
    Text {
        text: String,
        pasted: bool,
    },
    /// Files dropped on the focused window's console or prompt.
    FilesDropped(Vec<PathBuf>),
    /// An image pasted, of the type `mime`, its bytes in base64.
    ImagePasted {
        mime: String,
        data: String,
    },
    /// A key went to the session shown as it is.
    ConsoleTyped,
    /// The input of the session this tab shows may hold text: a pane just
    /// attached to it, or a key may have typed there.
    InputMayHold(Tab),
    /// A sequence of keys begun is given up, as a menu bar entry runs.
    SequenceDropped,
    /// The next key goes to the session as it is.
    ConsoleSendNext,
    /// Every key goes to the session as it is, until Escape.
    ConsolePassEveryKey,
    /// The reader shows the console and takes its keys.
    ReadingStarted,
    /// The reader's Neovim quit, and the console is shown live until it
    /// runs again.
    ReaderQuit,
    /// The prompt's Neovim runs, or quit.
    PromptRuns(bool),
    /// The window answers the editor's requests, and so is handed a
    /// session's input.
    EditorAnswers,
    /// Ask the session shown for its input, if it may hold text.
    AskInput,
    /// The session in this tab was asked for its input.
    InputAsked(Tab),
    /// The request for a session's input numbered so lapsed.
    PullLapsed(u64),
    /// The session's input was taken, or the request declined.
    InputTaken,

    // The prompt.
    /// Step back through the prompts `agent` kept as sent where the shown
    /// tab's are, or forth.
    Recall {
        back: bool,
        agent: Agent,
    },
    /// A `/` was typed in the prompt: the commands it offers are asked for
    /// again if they are old.
    CommandsWanted,
    /// Neovim's mode, as the class the footer draws it with and its word.
    PromptMode(&'static str, &'static str),
    /// What is written is a shell line for the session, or no longer.
    PromptShell(bool),
    /// The images attached to the prompt shown.
    PromptImages(Vec<PathBuf>),
    /// The tabs with something written for them kept aside.
    Drafted(HashSet<Tab>),
    /// Select this image attached, or none, the keys going to the prompt.
    ImageSelect(Option<PathBuf>),
    /// Select the first image attached, where text goes to the prompt.
    ImagesChoose,
    /// Send what is written in the prompt.
    PromptSend,
    TakeQueued(Tab, u64),
    AppendQueued(Tab, String),
    SideChat(Tab, Option<u64>),
    SideChatAnswered(Result<Tab, String>),
    /// The prompt held nothing to send.
    PromptEmpty,
    /// This was taken from the prompt to send.
    PromptTaken(Box<Taken>),
    /// The prompt handed over to send went, or did not.
    PromptWent(bool),
    /// The work host opened pull request `number` for the branch of
    /// `worktree`.
    PullCreated {
        environment: tsumugi_model::EnvironmentId,
        worktree: std::path::PathBuf,
        number: u64,
    },
    /// Write in the prompt under the GitHub tab shown for `aim`.
    GitHubCompose(crate::prompt::github_write::Aim),
    /// Write `write` on what the GitHub tab shown shows, at once.
    GitHubWrite(tsumugi_model::github::Write),
    /// Ask the user whether to do `write` on the pull request the GitHub tab
    /// shown shows: a merge, a close or a change of its draft state.
    GitHubAsk(tsumugi_model::github::Write),
    /// The text an agent was asked once to write for `action` in `worktree`:
    /// a commit message or a pull request, or why there is none.
    GeneratedText {
        environment: tsumugi_model::EnvironmentId,
        worktree: std::path::PathBuf,
        action: tsumugi_model::AiAction,
        result: Result<String, String>,
    },
    /// Read the saved guide and its freshness for the change in the tab.
    ReadReviewGuide {
        environment: EnvironmentId,
        worktree: PathBuf,
        rev: tsumugi_model::repository::Rev,
    },
    /// Ask the review recipe's agent to write or replace the saved guide.
    GenerateReviewGuide {
        environment: EnvironmentId,
        worktree: PathBuf,
        rev: tsumugi_model::repository::Rev,
    },
    ReviewGuideRead {
        environment: EnvironmentId,
        worktree: PathBuf,
        rev: tsumugi_model::repository::Rev,
        request: u64,
        result: Result<Option<Box<tsumugi_model::review::JudgedGuide>>, String>,
    },
    /// What the work host answered to one of the asks that resume a guided
    /// review, or why it could not.
    ReviewResumeAnswered {
        environment: EnvironmentId,
        worktree: PathBuf,
        rev: tsumugi_model::repository::Rev,
        result: Result<crate::review_resume::Answered, String>,
    },
    /// The user went to a section or file of the guide: the only message that
    /// writes where the review was left.
    MoveReviewPosition {
        environment: EnvironmentId,
        worktree: PathBuf,
        rev: tsumugi_model::repository::Rev,
        position: tsumugi_model::review_resume::ReviewPosition,
    },
    /// The user chose a section or file of what is to be reviewed again: the
    /// guide goes there and the position is moved to it.
    GoToReview {
        environment: EnvironmentId,
        worktree: PathBuf,
        rev: tsumugi_model::repository::Rev,
        position: tsumugi_model::review_resume::ReviewPosition,
    },
    /// The user took the offer to continue where the review was left, here or
    /// on another device. Nothing is written.
    ContinueReview {
        environment: EnvironmentId,
        worktree: PathBuf,
        rev: tsumugi_model::repository::Rev,
    },
    /// The guide was brought to the position the offer named.
    ReviewJumped {
        environment: EnvironmentId,
        worktree: PathBuf,
        rev: tsumugi_model::repository::Rev,
    },
    /// Open or close the list of what changed since the confirmed point.
    ShowReviewChanges {
        environment: EnvironmentId,
        worktree: PathBuf,
        rev: tsumugi_model::repository::Rev,
        open: bool,
    },
    /// "Reviewed up to here": confirm the changes shown.
    ConfirmReviewPoint {
        environment: EnvironmentId,
        worktree: PathBuf,
        rev: tsumugi_model::repository::Rev,
    },
    /// The commit of `message` in `worktree` was refused, saying `output`.
    CommitRefused {
        environment: tsumugi_model::EnvironmentId,
        worktree: std::path::PathBuf,
        message: String,
        output: String,
    },
    /// A commit was made in `worktree`.
    CommitMade {
        environment: tsumugi_model::EnvironmentId,
        worktree: std::path::PathBuf,
    },
    /// A request to fix a pull request was made in the GitHub tab shown.
    GitHubFix(Box<crate::prompt::fix_request::Fix>),
    /// What the work host read afresh for a request to fix a pull request.
    GitHubFixRead {
        environment: tsumugi_model::EnvironmentId,
        repository: std::path::PathBuf,
        fix: Box<crate::prompt::fix_request::Fix>,
        result: Result<tsumugi_model::github::FixContext, String>,
    },
    /// A write on the pull request or issue `number` of the repository was
    /// done by the work host.
    GitHubWritten {
        environment: tsumugi_model::EnvironmentId,
        repository: std::path::PathBuf,
        listing: tsumugi_model::github::Listing,
        number: u64,
    },
    /// A send ended while its original text stayed in the prompt.
    PromptRetained,
    /// Send what waits in the queue of the session this tab shows now.
    SendQueuedNow(Tab),
    /// The host answered that: nothing, or why it failed.
    QueuedNowAnswered {
        tab: Tab,
        failed: Option<String>,
    },
    /// The host has been asked long enough to compose the prompt numbered so.
    ComposeLapsed(u64),

    // The overlays.
    /// A key while something drawn over the window holds the keys.
    HeldKey(Key),
    /// A right click opened a menu at `x`, `y` on `target`.
    MenuOpen {
        x: f64,
        y: f64,
        target: Target,
        /// Where the environment of a heading it is on works.
        reach: Reach,
    },
    MenuClose,
    /// Run `action` on `target`, as its key would there.
    MenuRun {
        target: Target,
        action: Action,
    },
    /// `paths` attached to `into`: screenshots and files kept for it, files
    /// chosen, links typed.
    Attach {
        into: crate::attach::Input,
        paths: Vec<PathBuf>,
    },
    /// `paths` attached to the prompt written for `tab`, shown or not: what
    /// was asked to be kept while it was shown.
    PromptAttach {
        tab: Option<Tab>,
        paths: Vec<PathBuf>,
    },
    /// Files chosen in the operating system's file chooser opened for
    /// `into`, each with its size on this computer's disk.
    FilesChosen {
        into: crate::attach::Input,
        files: Vec<crate::attach::Chosen>,
    },
    /// `path` taken away from what is attached to `from`.
    Detach {
        from: crate::attach::Input,
        path: PathBuf,
    },
    /// What is attached to a form let go, once the form is saved.
    AttachClear(crate::attach::Input),
    /// The field taking a link or a path is put away, attaching nothing.
    LinkClose,
    /// Capture `id` counts down `length` before it is taken, `region` the
    /// part selected, none where the screens are taken whole.
    CaptureCounting {
        id: u64,
        length: std::time::Duration,
        region: Option<crate::capture::CaptureRegion>,
    },
    /// The countdown of capture `id` is over.
    CaptureCounted {
        id: u64,
    },
    /// The part selected for capture `id` was captured, of this size in
    /// pixels.
    CaptureShot {
        id: u64,
        size: [u32; 2],
    },
    /// The part of capture `id` is recording, for at most `length`.
    CaptureRecording {
        id: u64,
        length: std::time::Duration,
    },
    /// The recording of capture `id` is over and its sheet is being built.
    CaptureComposing {
        id: u64,
    },
    /// The sheet of the recording of capture `id` is built.
    CaptureComposed {
        id: u64,
    },
    /// The recording under way is over, what it holds kept.
    CaptureStop,
    /// The screens asked for were captured, each a still of this size in
    /// pixels.
    CaptureTaken(Vec<[u32; 2]>),
    /// The screens asked for could not be captured, for this reason.
    CaptureFailed(String),
    /// The capture under way is given up, keeping nothing.
    CaptureCancel,
    /// A drag over the still of the screen shown, from `from` to `to` in its
    /// pixels; `done` once it is let go.
    CaptureDrag {
        from: [f64; 2],
        to: [f64; 2],
        done: bool,
    },
    /// Look at the image `Tab` in the lightbox over the window, holding the
    /// keys until it closes.
    LightboxOpen(Tab),
    /// The draft image editor opened or closed.
    AnnotationOpen(bool),
    /// Replace the image still at the opened slot of a form.
    AnnotationReplace {
        input: crate::attach::Input,
        slot: crate::annotation::Slot,
        path: PathBuf,
    },
    /// Run the lightbox's action.
    LightboxAction(Action),
    /// Move the lightbox's image by shares of its width and height.
    LightboxPan {
        dx: f64,
        dy: f64,
    },
    /// The modifier keys that opened the tab switcher were let go: the tab
    /// moved to is shown.
    SwitcherRelease,
    /// The panel of floating shells has the keys: it was clicked.
    FloatingFocus,
    /// The floating terminal was closed with its own button, its shells left
    /// running.
    FloatingClose,
    /// Something outside the floating terminal was clicked: it keeps open and
    /// gives up the keys.
    FloatingBlur,
    /// The tab of the floating shell by this id, in `environment`, was
    /// clicked.
    FloatingSelect {
        environment: EnvironmentId,
        id: u128,
    },
    FloatingDock,
    TerminalMoved {
        environment: EnvironmentId,
        id: u128,
        floating: bool,
    },
    /// The work host started the floating shell by this id for `environment`.
    FloatingStarted {
        environment: EnvironmentId,
        id: u128,
    },
    /// The work host could not start a floating shell for `environment`.
    FloatingFailed {
        environment: EnvironmentId,
    },
    /// Open the sheet pairing with a work machine, holding the keys until it
    /// closes.
    AddingOpen,
    /// Close the sheet pairing with a work machine, whether one was paired
    /// or not.
    AddingClose,
    /// A work machine was paired from the sheet, which closes.
    AddingPaired,
    /// Ask this, holding the keys until it is answered.
    Confirm(Box<Ask>),
    /// Ask to end the selected row's session, from the tree, or else the
    /// one shown.
    ConfirmStop {
        selection: bool,
    },
    /// The question answered yes or no.
    ConfirmAnswer(bool),
    /// The choice the question holds besides yes and no flipped.
    ConfirmToggle,
    /// Open the dialog asking for a new worktree from the tree's row `row`.
    ComposerOpen(crate::tree::nav::Item),
    /// The dialog's field now holds `text`.
    ComposerText {
        field: crate::worktree::Field,
        text: String,
    },
    /// The dialog's field has the keys.
    ComposerFocus(crate::worktree::Field),
    /// A key the dialog's fields do not type with.
    ComposerKey(Key),
    /// The place to start from in row `n` of the dialog's list chosen.
    ComposerCursor(usize),
    /// The work host put sessions to sleep: how many, and the names of those
    /// that run on; or why it could not.
    Slept {
        result: Result<(usize, Vec<String>), String>,
    },
    /// A key while the list of worktrees to clean up holds the keys.
    CleanupKey(Key),
    /// The worktree in this row of the list is chosen, or unchosen.
    CleanupToggle(usize),
    /// The pin control of this row of the list was used.
    CleanupPin(usize),
    /// What came of setting the pin for this worktree.
    CleanupPinned {
        environment: EnvironmentId,
        path: PathBuf,
        result: Result<bool, String>,
    },
    /// The work host listed the worktrees of `repository` to clean up, or
    /// said why it could not.
    CleanupRead {
        environment: EnvironmentId,
        repository: PathBuf,
        result: Result<Vec<tsumugi_model::CleanupEntry>, String>,
    },
    /// The work host listed where a worktree of `repository` may start, or
    /// why it could not.
    WorktreeStarts {
        environment: EnvironmentId,
        repository: PathBuf,
        result: Result<Vec<tsumugi_model::StartChoice>, String>,
    },
    /// The work host answered switching a checkout to the branch `to`:
    /// done, or why it was refused.
    BranchSwitched {
        to: String,
        result: Result<(), String>,
    },
    /// The work host answered the step of the pending worktree `id`: where
    /// the worktree is, or why it could not be made.
    WorktreeMade {
        id: u64,
        result: Result<PathBuf, String>,
    },
    /// The work host answered the setup step of the pending worktree `id`:
    /// what came of it, or why it failed.
    WorktreeSetUp {
        id: u64,
        result: Result<tsumugi_model::WorktreeSetup, String>,
    },
    /// Put away the row of the pending worktree `id` that failed.
    WorktreeDismiss(u64),
    /// The work host said how the worktree at `path` stands.
    WorktreeInspected {
        environment: EnvironmentId,
        path: PathBuf,
        result: Result<tsumugi_model::WorktreeStanding, String>,
    },
    /// Discard the worktree at `path`, an attempt at an issue, as deleting
    /// its row in the tree does: the host is asked first how it stands.
    WorktreeDiscard {
        environment: EnvironmentId,
        path: PathBuf,
    },
    /// The work host was asked whether the directory at `path`, which browser
    /// pages hang under, is there; none when that could not be told.
    PageHomeLookedFor {
        environment: EnvironmentId,
        path: PathBuf,
        there: Option<bool>,
    },
    /// The work host answered deleting the worktree at `path`.
    WorktreeDeleted {
        environment: EnvironmentId,
        path: PathBuf,
        result: Result<tsumugi_model::WorktreeRemoved, String>,
    },
    /// The work host said how merging the branch of the worktree at `path`
    /// into the main checkout stands.
    WorktreeMergeInspected {
        environment: EnvironmentId,
        path: PathBuf,
        result: Result<tsumugi_model::MergeStanding, String>,
    },
    /// The work host answered merging the branch of the worktree at `path`.
    WorktreeMerged {
        environment: EnvironmentId,
        path: PathBuf,
        result: Result<tsumugi_model::Merged, String>,
    },
    /// The work host answered resolving the conflicts of the branch of the
    /// worktree at `path` in the branch.
    WorktreeResolved {
        path: PathBuf,
        result: Result<String, String>,
    },
    /// Start typing a new name for the session `id` of `environment` where
    /// `place` shows it.
    RenameStart {
        environment: EnvironmentId,
        id: crate::overlay::rename::Target,
        place: RenamePlace,
    },
    /// The field for the session `id` of `environment` where `place` shows it
    /// now holds `text`.
    RenameText {
        environment: EnvironmentId,
        id: crate::overlay::rename::Target,
        place: RenamePlace,
        text: String,
    },
    /// The field left, the name typed kept or given up.
    RenameEnd {
        environment: EnvironmentId,
        id: crate::overlay::rename::Target,
        place: RenamePlace,
        commit: bool,
    },
    /// Start typing the name of a new entry of `kind` in the tree's files,
    /// from the row `row`.
    NamingStart {
        row: crate::tree::nav::Item,
        kind: crate::overlay::naming::Kind,
    },
    /// The field naming a new entry now holds `text`.
    NamingText(String),
    /// The field naming a new entry left, the name typed kept or given up.
    NamingEnd {
        commit: bool,
    },
    /// The work host made `path` in `worktree` of `environment`, a directory
    /// when `dir`.
    EntryMade {
        environment: EnvironmentId,
        worktree: PathBuf,
        path: PathBuf,
        dir: bool,
    },
    /// How the sessions' daemon of the environment stands, as the banner
    /// would say it.
    DaemonStanding {
        environment: EnvironmentId,
        note: Option<String>,
    },
    /// The daemon of the environment was restarted, and now stands so.
    DaemonRestarted {
        environment: EnvironmentId,
        note: Option<String>,
    },
    /// The banner was put away.
    BannerClose,
    /// Bring back everything the banner offers.
    BringBackAll,
    /// Let go of everything the banner offers.
    LetGoAll,
    /// Put the banner offering what the terminal host took away until more
    /// is taken.
    InterruptedLater,
    /// What came of bringing back what the terminal host of the environment
    /// took with it.
    BroughtBack {
        environment: EnvironmentId,
        outcomes: Vec<tsumugi_model::BroughtBack>,
    },
}
