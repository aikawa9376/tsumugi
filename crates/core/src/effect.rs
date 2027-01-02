//! What an update asks the world to do, as values the window runs.

use std::time::Duration;

use tsumugi_protocol::{Request, Typing};

use std::collections::BTreeSet;
use std::path::PathBuf;

use tsumugi_model::{EnvironmentId, Key};

use crate::actions::Action;
use crate::chrome::panels::layout::Layout;
use crate::content::{Opening, Tab, TerminalAsk, WindowId};
use crate::details::Scroll;
use crate::prompt::send::{Start, Taken};
use crate::viewers::ViewerAction;

#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// Send `request` to the work host of `environment`.
    Host {
        environment: EnvironmentId,
        request: Request,
    },
    /// Draw the window at this zoom.
    Zoom(f64),
    /// Come back with [`crate::msg::Msg::PreviewDue`] once the sidebar's
    /// cursor has rested a moment after this move.
    PreviewSoon(u64),

    // The details panel.
    /// Open `target`, an address or a file of `environment`, in the app
    /// macOS opens it with.
    Open {
        environment: EnvironmentId,
        target: String,
    },
    /// Open the web page served on `port` of `environment`'s work machine,
    /// which `url` names as that machine's own `localhost` does.
    OpenPort {
        environment: EnvironmentId,
        port: u16,
        url: String,
    },
    /// Open `path` of `environment` in the content as `how` says, as its row
    /// in the tree opens: in its viewer, or in Neovim.
    OpenFile {
        environment: EnvironmentId,
        path: PathBuf,
        how: Opening,
    },
    /// Open `url` in a new page of the browser of `environment`, hung under
    /// `worktree`, as `how` says.
    OpenAddress {
        environment: EnvironmentId,
        worktree: PathBuf,
        url: String,
        how: Opening,
    },
    /// Ask the work host of `environment` to keep `target`, an address or a
    /// path, in the project holding `dir`, under `label` when one is given.
    KeepResource {
        environment: EnvironmentId,
        dir: PathBuf,
        target: String,
        label: Option<String>,
    },
    /// Capture a part of the window's machine's desktop, selected on it where
    /// the system lets it before `delay` goes by, and tell what came of it:
    /// [`crate::msg::Msg::CaptureShot`] for the part, or
    /// [`crate::msg::Msg::CaptureTaken`] for a still of each screen taken
    /// whole, or [`crate::msg::Msg::CaptureFailed`]. A countdown is told with
    /// [`crate::msg::Msg::CaptureCounting`] and
    /// [`crate::msg::Msg::CaptureCounted`].
    CaptureScreen {
        id: u64,
        delay: std::time::Duration,
    },
    /// Select a part of the window's machine's desktop and record it, telling
    /// how it goes with [`crate::msg::Msg::CaptureRecording`],
    /// [`crate::msg::Msg::CaptureComposing`] and
    /// [`crate::msg::Msg::CaptureComposed`]; where the part is chosen on a
    /// still, with [`crate::msg::Msg::CaptureTaken`] first.
    RecordScreen {
        id: u64,
    },
    /// Record `part` of screen `screen`, chosen on its still, and let the
    /// stills go.
    RecordRegion {
        id: u64,
        screen: usize,
        part: [u32; 4],
    },
    /// End the recording of capture `id` and build its sheet.
    StopRecording {
        id: u64,
    },
    /// Keep the sheet built of a recording as `keeping` says.
    KeepClip {
        keeping: crate::capture::Keeping,
        tab: Option<Tab>,
    },
    /// Keep `part` of the still of screen `screen`, its left, top, width and
    /// height in pixels, as `keeping` says, and let the stills go.
    KeepCapture {
        keeping: crate::capture::Keeping,
        tab: Option<Tab>,
        screen: usize,
        part: [u32; 4],
    },
    /// Open the right-click menu beside the selected tree row.
    OpenTreeMenu(crate::tree::nav::Item),
    /// Open the `+` menu of `0` at its button, telling where with
    /// [`crate::msg::Msg::MenuOpen`].
    OpenAttachMenu(crate::attach::Input),
    InsertIssue(crate::attach::Input, String),
    /// Attach these to the prompt written for `tab`, as a pasted image is
    /// once kept.
    PromptAttach {
        tab: Option<Tab>,
        paths: Vec<PathBuf>,
    },
    /// Ask the work host of the form `into` to keep the image pasted, of
    /// `mime`, its bytes in base64, where it keeps attachments for good, and
    /// attach the copy with [`crate::msg::Msg::Attach`].
    KeepAttachment {
        into: crate::attach::Input,
        mime: String,
        data: String,
    },
    /// Open the operating system's file chooser for `0`, which takes several
    /// files, and tell the window what was chosen with
    /// [`crate::msg::Msg::FilesChosen`]; nothing when it is cancelled.
    BrowseFiles(crate::attach::Input),
    /// Read each of these files, chosen on this computer for `into` whose work
    /// host is on another, and upload them there: an image as a pasted
    /// image is kept, any other file as a file of any kind is, and the path
    /// each was kept at attached in this order.
    UploadFiles {
        into: crate::attach::Input,
        paths: Vec<PathBuf>,
    },
    /// Ask the work host of the form `into` to keep a copy of each of these
    /// image files, in this order, as [`Effect::KeepAttachment`] keeps one.
    KeepAttachmentFiles {
        into: crate::attach::Input,
        paths: Vec<PathBuf>,
    },
    /// Let the stills of the screens captured go, keeping none.
    DropCapture,
    /// Open the search bar of the browser page the window by this id shows.
    FindInPage(WindowId),
    /// Open again the page of the browser of `environment` closed last
    /// under `worktree`, or say there is none.
    ReopenPage {
        environment: EnvironmentId,
        worktree: PathBuf,
    },
    /// Ask the work host of `environment` to sync the task of `id` with the
    /// main checkouts, or, with `on` false, to stop.
    SyncTask {
        environment: EnvironmentId,
        id: String,
        on: bool,
    },
    /// Ask the work host of `environment`, which keeps the projects, to
    /// change one as `ask` says, telling only what went wrong.
    ChangeProject {
        environment: EnvironmentId,
        ask: tsumugi_protocol::Ask,
    },
    /// Ask the work host of `environment` for a new Home Chat of the bot of
    /// `id` by this name, to take the place of the one running. One that
    /// waits for the user is left and asked about, unless `force` ends it.
    NewBotChat {
        environment: EnvironmentId,
        id: String,
        name: String,
        force: bool,
    },
    SessionDismissReplyWait {
        environment: EnvironmentId,
        id: String,
    },
    /// Ask the work host of `environment` to keep the resource of `id` no
    /// more.
    DropResource {
        environment: EnvironmentId,
        id: String,
    },
    /// Show the file at `path` of `environment` in the Finder.
    Reveal {
        environment: EnvironmentId,
        path: String,
    },
    /// Put `text` on the clipboard and say `done`.
    Copy {
        text: String,
        done: String,
    },
    /// Scroll the details panel's sheet.
    ScrollDetails(Scroll),
    /// Give the turn snapshot list the keys from its heading in Details.
    FocusTurnSnapshots,
    /// Show the session by this id of this environment in the middle.
    ShowSession(EnvironmentId, String),
    /// Open the report of a scheduled run in its sheet.
    ShowReport(EnvironmentId, u64),
    /// Open the sheet of the bot of this id of this project.
    EditBot(EnvironmentId, String, String),
    /// Open the sheet that lists the environment's schedules.
    ShowSchedules,
    ScrollReport(crate::viewers::Scroll),
    /// Show the session with this code, or its summary once it has ended.
    ShowEnded(EnvironmentId, tsumugi_model::SessionCode),
    /// Read the summary of an ended session, answered under `asked`.
    AskEnded {
        environment: EnvironmentId,
        code: tsumugi_model::SessionCode,
        asked: u64,
    },
    /// Have the work host write a summary of an ended session, answered under
    /// `asked`.
    AskEndedSummary {
        environment: EnvironmentId,
        code: tsumugi_model::SessionCode,
        asked: u64,
    },
    ScrollEnded(crate::viewers::Scroll),
    /// Show `thing` in the content as `how` says, the keys staying where
    /// they are.
    Show {
        thing: Tab,
        how: Opening,
    },
    /// Look at the image `thing` in the lightbox over the window.
    Lightbox(Tab),
    /// Run a bound action in the draft image editor.
    Annotation(crate::actions::Action),
    /// Tell the user this in the status line.
    Notice(String),
    /// Ask the work host of `environment` to make `path` in `worktree`, a
    /// directory when `dir`, with the directories it passes through.
    MakeEntry {
        environment: EnvironmentId,
        worktree: PathBuf,
        path: PathBuf,
        dir: bool,
    },

    /// Ask the work host of `environment` where a worktree of `repository`
    /// may start, for the dialog asking for one.
    WorktreeStarts {
        environment: EnvironmentId,
        repository: PathBuf,
    },
    /// Ask the work host of `environment` to switch the checkout at
    /// `worktree` to the branch `to` names.
    SwitchBranch {
        environment: EnvironmentId,
        worktree: PathBuf,
        to: tsumugi_model::StartPoint,
    },
    /// Ask the work host of `environment` to make `new` in `repository`, as
    /// the step of the pending worktree `id`.
    WorktreeCreate {
        environment: EnvironmentId,
        repository: PathBuf,
        id: u64,
        new: tsumugi_model::NewWorktree,
    },
    /// Ask the work host of `environment` to set up the worktree at
    /// `worktree` of `repository`, as the setup step of the pending worktree
    /// `id`, running its script as `choice` says.
    WorktreeSetup {
        environment: EnvironmentId,
        repository: PathBuf,
        worktree: PathBuf,
        id: u64,
        choice: tsumugi_model::SetupChoice,
    },
    /// Ask the work host of `environment` to set the status of the worktree
    /// at `worktree`, leaving what it says besides.
    SetCheckpoint {
        environment: EnvironmentId,
        worktree: PathBuf,
        status: tsumugi_model::Set<tsumugi_model::WorktreeStatus>,
    },
    /// Ask the work host of `environment` to put the sessions with these ids
    /// to sleep.
    Sleep {
        environment: EnvironmentId,
        ids: Vec<String>,
    },
    /// Ask the work host of `environment` to list the worktrees of the
    /// repository at `repository` for a cleanup.
    CleanupScan {
        environment: EnvironmentId,
        repository: PathBuf,
    },
    /// Set a worktree's pin on the work host.
    CleanupSetPinned {
        environment: EnvironmentId,
        path: PathBuf,
        pinned: bool,
    },
    /// Ask the work host of `environment` how the worktree at `path` stands,
    /// before the person is asked to delete it.
    WorktreeInspect {
        environment: EnvironmentId,
        path: PathBuf,
    },
    /// Ask the work host of `environment`, once `after` has passed, whether
    /// the directory at `path`, which browser pages hang under, is there.
    LookForPageHome {
        environment: EnvironmentId,
        path: PathBuf,
        after: Duration,
    },
    /// Ask the work host of `environment` how merging the branch of the
    /// worktree at `path` into the main checkout stands, before the person
    /// is asked to merge it.
    WorktreeMergeInspect {
        environment: EnvironmentId,
        path: PathBuf,
    },
    /// Ask the work host of `environment` to merge the branch of the
    /// worktree at `path` into the main checkout, treating that checkout's
    /// changes as `changes` says, and marking done the issue its session works on
    /// with `close_issue`.
    WorktreeMerge {
        environment: EnvironmentId,
        path: PathBuf,
        changes: tsumugi_model::MainChanges,
        close_issue: bool,
    },
    /// Ask the work host of `environment` to bring the main checkout's branch
    /// into the branch of the worktree at `path` and start a session there
    /// to resolve what conflicts.
    WorktreeResolve {
        environment: EnvironmentId,
        path: PathBuf,
    },
    /// Ask the work host of `environment` to delete the worktree at `path`,
    /// with its changes only when `force`, and its branch as `branch` says.
    WorktreeDelete {
        environment: EnvironmentId,
        path: PathBuf,
        force: bool,
        branch: tsumugi_model::BranchFate,
    },

    /// Draw the consoles in these colours.
    Palette(tsumugi_protocol::Colours),

    // The chrome.
    /// Keep this layout of the side panels for the next run.
    KeepLayout(Layout),
    /// Scroll the keys help by this many lines, down when positive.
    ScrollKeysHelp(i32),
    /// Tell the window with [`crate::msg::Msg::NoticeLapsed`], `after` this
    /// long, that the notice numbered `notice` saying `text` was shown.
    LapseNotice {
        notice: u64,
        text: String,
        after: Duration,
    },

    // The content.
    /// Start a shell or a Neovim as asked.
    StartTerminal(TerminalAsk),
    /// Start a normally configured editor on the work machine for this diff.
    StartDiffEditor {
        place: crate::tree::Place,
        spot: tsumugi_model::repository::Spot,
        /// The line of the file, on its new side, the cursor is put on.
        line: Option<u32>,
    },
    /// Make a worktree of the repository at `repository` of `environment`
    /// that starts at the head of its pull request `number`,
    /// then open a draft there with `prompt` written in it.
    PullWorktree {
        environment: EnvironmentId,
        repository: PathBuf,
        number: u64,
        prompt: String,
    },
    /// Make `op` in the Git worktree at `worktree` of `environment`, and
    /// say why when it cannot be made.
    ///
    /// With `prompt`, it is the prompt's text being sent, which is put back
    /// if it failed: the window tells the update with
    /// [`crate::msg::Msg::PromptWent`].
    Git {
        environment: EnvironmentId,
        worktree: PathBuf,
        op: tsumugi_protocol::GitOp,
        prompt: bool,
    },
    /// Write `write` on the pull request or issue `number` of the repository
    /// at `repository`, as the work host's `gh` login. With `prompt`, it is
    /// the prompt's text being sent, put back if it failed: the window
    /// tells the update with [`crate::msg::Msg::PromptWent`]; and either
    /// way it tells [`crate::msg::Msg::GitHubWritten`] once it is done.
    GitHubWrite {
        environment: EnvironmentId,
        repository: PathBuf,
        listing: tsumugi_model::github::Listing,
        number: u64,
        write: tsumugi_model::github::Write,
        prompt: bool,
    },
    /// Read afresh from the work host of `environment` the head of the pull
    /// request `number` of the repository at `repository` and, with
    /// `checks`, its failed checks' logs, then tell
    /// [`crate::msg::Msg::GitHubFixRead`] with `fix`. Reads only.
    GitHubFixContext {
        environment: EnvironmentId,
        repository: PathBuf,
        number: u64,
        checks: bool,
        fix: Box<crate::prompt::fix_request::Fix>,
    },
    /// Run the agent of `profile` once in `worktree` of `environment` for
    /// the text `action` asks for, made from `template` and what the worktree
    /// holds, then tell [`crate::msg::Msg::GeneratedText`]. Commits, pushes
    /// and sends nothing.
    GenerateText {
        environment: EnvironmentId,
        worktree: PathBuf,
        action: tsumugi_model::AiAction,
        profile: Option<tsumugi_model::profile::ProfileId>,
        args: Vec<String>,
        template: String,
    },
    /// Read the guide or generate it once with the resolved recipe.
    ReviewGuide {
        environment: EnvironmentId,
        worktree: PathBuf,
        rev: tsumugi_model::repository::Rev,
        request: u64,
        generation: Option<crate::settings::Resolved>,
    },
    /// Read where a guided review was left, what changed since it was
    /// confirmed, or the history of its comments; answered as
    /// [`Msg::ReviewResumeAnswered`](crate::msg::Msg::ReviewResumeAnswered).
    ReadReview {
        environment: EnvironmentId,
        worktree: PathBuf,
        rev: tsumugi_model::repository::Rev,
        what: crate::review_resume::Read,
    },
    /// Write where the guide is read, based on the revision last read.
    MoveReviewPosition {
        environment: EnvironmentId,
        worktree: PathBuf,
        rev: tsumugi_model::repository::Rev,
        guide: String,
        based_on: u64,
        position: tsumugi_model::review_resume::ReviewPosition,
    },
    /// Confirm the review point the token of the changes shown names.
    ConfirmReviewPoint {
        environment: EnvironmentId,
        worktree: PathBuf,
        rev: tsumugi_model::repository::Rev,
        token: String,
    },
    /// Open a terminal running the CLI's own login where this profile runs
    /// it, and show it.
    OpenLogin {
        environment: EnvironmentId,
        profile: tsumugi_model::profile::ProfileId,
    },
    /// Clone `target` with ghq where `environment` runs, in a terminal shown
    /// with the keys; once it is cloned, the window is told
    /// [`Msg::Cloned`](crate::msg::Msg::Cloned) with `then`.
    Clone {
        environment: EnvironmentId,
        target: tsumugi_model::CloneTarget,
        then: crate::picker::Then,
    },
    /// The prompt's text for a draft no window shows any longer goes to
    /// what the focused window shows now, or to nothing open.
    PromptClose(Option<Tab>),
    /// Start writing in the prompt, whatever mode it was left in.
    StartWriting,
    /// Keep the content as this for the next run, each window by the name
    /// its tab is kept by.
    KeepContent(crate::content::Kept<String>),
    /// Keep the panes and the images drawn of `environment` only of these
    /// sessions and terminals.
    KeepPanes {
        environment: EnvironmentId,
        sessions: BTreeSet<String>,
        terminals: BTreeSet<u128>,
    },
    /// Run, keep or delete a command a project keeps.
    SavedCommand(crate::picker::commands::Do),
    Layout(crate::picker::layouts::Do),
    /// Bring back what the terminal host of `environment` took with it, by
    /// the daemon ids it ran as.
    BringBack {
        environment: EnvironmentId,
        ids: Vec<String>,
    },
    /// Let go of what the terminal host of `environment` took with it, by
    /// the daemon ids it ran as.
    LetGo {
        environment: EnvironmentId,
        ids: Vec<String>,
    },
    /// Continue this conversation, which an agent of `environment` kept, in
    /// a new session there.
    Resume {
        environment: EnvironmentId,
        past: tsumugi_model::Past,
    },
    /// Continue a copy of this conversation, which an agent of `environment`
    /// kept, in a new session there; the conversation itself stays as it
    /// was.
    Fork {
        environment: EnvironmentId,
        past: tsumugi_model::Past,
    },
    /// Tell the user, outside the window, that these sessions started
    /// waiting, each by its name and what it waits for.
    NotifyWaiting(Vec<(String, String)>),
    /// Tell the user, outside the window, of these sessions that failed or
    /// finished, each by its name and what happened.
    NotifyNotices(Vec<(String, String)>),
    CatchUpAsk {
        view: u64,
        environment: EnvironmentId,
        epoch: u64,
        operation: crate::catch_up::Operation,
    },
    /// Keep what the window has read of the notices, for when it opens
    /// again.
    KeepReads(crate::notices::Reads),
    /// Keep which workspaces and worktrees the window silenced, for when it
    /// opens again.
    KeepMutes(crate::notices::Mutes),
    /// Keep how the tree is arranged, for when the window opens again.
    KeepOrganize(crate::tree::Organize),

    // The tree.
    /// Give the filter's field the keys, or take them from it.
    FilterFocus(bool),
    /// Give the board's search field the keys, or take them from it.
    BoardSearch(bool),

    // The console.
    /// Send this key to the focused window's program.
    PaneKey(Key),
    /// Send this key, which scrolls what it shows, to the focused window's
    /// program, and draw it again.
    PaneScrollKey(Key),
    /// Type or paste this into the focused window's program.
    PaneText {
        text: String,
        pasted: bool,
    },
    /// Turn the wheel over the focused window's program this many lines,
    /// back when positive, and draw it again.
    PaneWheel(i32),
    /// Give this key to the console's reader.
    ReaderKey(Key),
    /// Start reading the console, giving the reader these keys, the ones that
    /// started it.
    ReadConsole(Vec<Key>),
    ConsoleHints(HintAction),
    /// Search the live console that has the keys, the floating one too.
    ConsoleSearch,
    /// The console shown live again: a program that scrolls itself is
    /// returned to its latest output.
    ConsoleLive,
    /// Give this key to the prompt's Neovim.
    PromptKey(Key),
    /// Type or paste this into the prompt.
    PromptText {
        text: String,
        pasted: bool,
    },
    /// Keep an image pasted, of the type `mime`, its bytes in base64, for the
    /// prompt.
    KeepImage {
        mime: String,
        data: String,
    },
    /// Keep a copy of each of these image files, in this order, for the
    /// prompt.
    KeepImageFiles(Vec<PathBuf>),
    /// Run `action`, which `key` ran, where the keys are now.
    PerformKey(Action, Key),
    TakeQueued(Tab, u64),
    AppendQueued(Tab, String),
    SideChat(Tab, Option<u64>),
    /// Ask the host of `tab` to send what waits for its session now, and
    /// tell the update with [`crate::msg::Msg::QueuedNowAnswered`].
    SendQueuedNow {
        tab: Tab,
        session: String,
        agent: tsumugi_model::Agent,
    },
    /// Ask the session in this tab for its input with `Ctrl-g`.
    AskInput(Tab),
    /// Tell the window with [`crate::msg::Msg::AskInput`] after this long.
    AskInputAfter(Duration),
    /// Tell the window with [`crate::msg::Msg::PullLapsed`] after this long
    /// that the request numbered `pull` lapsed.
    LapsePull {
        pull: u64,
        after: Duration,
    },
    /// Tell the window with [`crate::msg::Msg::ComposeLapsed`] after this long
    /// that the host was asked to compose the prompt numbered `asked`.
    LapseCompose {
        asked: u64,
        after: Duration,
    },

    // The prompt.
    /// Put the prompt sent one before, or one after when not `back`, among
    /// those `sent`, oldest first, in the prompt, if it still shows `tab`.
    PromptRecall {
        tab: Option<Tab>,
        back: bool,
        sent: Vec<String>,
    },
    /// The prompt shows what is written for this tab, or for nothing open.
    PromptShow(Option<Tab>),
    /// Take this image away from the prompt shown.
    RemoveImage(PathBuf),
    /// Take what is written from the prompt to send it, telling the window
    /// with [`crate::msg::Msg::PromptTaken`], or
    /// [`crate::msg::Msg::PromptEmpty`] when it holds nothing.
    TakePrompt,
    /// Send this to the session it was written for, telling the window with
    /// [`crate::msg::Msg::PromptWent`] whether it went.
    SendPrompt(Box<Taken>),
    /// Start a session from a draft with its first prompt, telling the
    /// window with [`crate::msg::Msg::PromptWent`] whether it started.
    StartDraft(Box<Start>),
    /// Offer these after `@` in the prompt.
    PromptOffer(Vec<crate::complete::Offer>),
    PromptIssues(Vec<(String, String)>),
    /// Walk a path after `@` in the prompt from this worktree, or from
    /// nowhere.
    PromptRoot(Option<PathBuf>),
    /// Offer these after `/` in the prompt.
    PromptCommands(Vec<tsumugi_model::Command>),
    /// A prompt went: stepping through those sent starts again from the
    /// newest.
    PromptSent,
    /// Put back what could not be sent, for the tab it was written for.
    PromptRestore {
        tab: Option<Tab>,
        text: String,
        images: Vec<PathBuf>,
    },

    // The actions.
    /// Hand this action to the viewer of the window by this id, which shows
    /// a file of `environment`.
    Viewer {
        environment: EnvironmentId,
        window: WindowId,
        action: ViewerAction,
    },
    /// Tab pressed in the prompt as `key`: to Neovim, or to the session for
    /// the prompt it suggests, once the window knows whether the prompt is
    /// empty. `session` while a session's pane can take the key,
    /// `hands_back` while that session hands its input back, `no_images`
    /// while none is attached; `tab` is what the focused window shows.
    TakeSuggestion {
        key: Key,
        session: bool,
        hands_back: bool,
        no_images: bool,
        tab: Option<Tab>,
    },
    /// A session's agent of `environment` gave a command to the browser pages
    /// of its worktree, which the window renders; it answers the host with
    /// `Ask::BrowserResult`.
    Browser {
        environment: EnvironmentId,
        call: tsumugi_protocol::BrowserCall,
    },
    LayoutResult {
        environment: EnvironmentId,
        call: u64,
        result: Result<(), String>,
    },
    /// Type this into the program of the session `tab` shows, attaching to
    /// it if need be.
    TypeInto {
        tab: Tab,
        typing: Vec<Typing>,
    },
    SetTerminalFloating {
        environment: EnvironmentId,
        id: u128,
        floating: bool,
    },
    /// Ask the work host of `environment` for a floating shell, and tell the
    /// window by `Msg::FloatingStarted` or `Msg::FloatingFailed`.
    StartFloating {
        environment: EnvironmentId,
    },
    /// Send this key to the shell the floating terminal shows.
    FloatingKey(Key),
    /// Type or paste this into the shell the floating terminal shows.
    FloatingText {
        text: String,
        pasted: bool,
    },
    /// End the shell by this id of `environment` and close its windows.
    EndShell {
        environment: EnvironmentId,
        id: u128,
    },
    /// Open the Settings window, on the work settings of `environment`.
    OpenSettings(EnvironmentId),
    /// Close the window.
    CloseWindow,
    /// Open another window of the instance.
    OpenWindow,
    /// The window no longer lists `environment`: its link goes.
    EnvironmentClosed(EnvironmentId),
    /// Try to reach the work machine of `environment` again now.
    RetryEnvironment(EnvironmentId),
    /// Open the sheet adding an environment on pairing again with the work
    /// machine of `environment`.
    PairAgain(EnvironmentId),
    /// Open an editor on the work machine of `environment`, which was
    /// reached through ssh.
    OpenRemoteEditor(EnvironmentId),

    // The overlays.
    /// Run `action` where the keys are now.
    Perform(Action),
    /// Replace the sessions' daemon of the environment with one of this
    /// build.
    RestartDaemon(EnvironmentId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HintAction {
    Open,
    Copy,
    Insert,
}
