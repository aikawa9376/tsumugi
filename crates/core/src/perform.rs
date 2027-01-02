//! What an action does where the keys are now: what a binding runs, and
//! what a click on a row's, a tab's or the menu bar's entry runs.

use std::path::Path;

use tsumugi_model::EnvironmentId;
use tsumugi_model::Key;
use tsumugi_protocol::Request;

use crate::actions::Action;
use crate::chrome::panels::layout::Side;
use crate::console::Probe;
use crate::console::route;
use crate::content::{self, Area, Axis, Opening, Tab, shows_prompt};
use crate::details::{self, Scroll};
use crate::effect::Effect;
use crate::msg::Msg;
use crate::overlay::confirm::Ask;
use crate::overlay::naming::Kind as NamingKind;
use crate::overlay::rename::{Place as RenamePlace, Target as RenameTarget};
use crate::state::ViewState;
use crate::tree::nav::{self, Item};
use crate::tree::{self, Key as TreeKey, Sweep};
use crate::update::step;
use crate::viewers::ViewerAction;
use crate::zoom;

/// The console live again before its keys go to the program.
fn leave_reader(state: &mut ViewState) -> Vec<Effect> {
    if state.console.reading {
        step(state, Msg::ReaderQuit)
    } else {
        Vec::new()
    }
}

/// Run `action`, which `key` ran, or a click when none, with what the
/// window knows of its programs now. From the sidebar and the details
/// panel an action is on the selected row; from elsewhere, on what the
/// console shows.
pub(crate) fn perform(
    state: &mut ViewState,
    action: Action,
    key: Option<Key>,
    probe: &Probe,
) -> Vec<Effect> {
    // A console has no list to filter; the key searches it. Chosen by name,
    // the action still filters.
    let action = if action == Action::Filter && key.is_some() && searchable(state, probe) {
        Action::ConsoleSearch
    } else {
        action
    };
    crate::floating::leave_for(state, &action);
    let area = state.content.focus;
    let pane = probe.pane
        && matches!(area, Area::Console | Area::Prompt)
        && !state.content.reading_conversation();
    let prompt_runs = state.console.prompt_runs;
    if let Some(effects) = crate::board::act(state, &action) {
        return effects;
    }
    if let Some(effects) = crate::sidebar::press(state, &action) {
        return effects;
    }
    let cur = crate::sidebar::selected(state);
    // The session actions on a bot's row act on its lone Home Chat.
    let chat_cur = cur
        .as_ref()
        .map(|row| tree::folded_chat(&state.hosts, row).unwrap_or_else(|| row.clone()));
    let on_list = matches!(area, Area::Sidebar | Area::Details);
    // In the console, the scroll actions move its view back through what
    // scrolled off instead.
    let on_console = area == Area::Console && pane;
    let half = i32::from((probe.rows / 2).max(1));
    let thing = state.content.active().cloned();
    if action == Action::GithubReviewers
        && !matches!(&thing, Some(Tab::GitHub { environment, listing: tsumugi_model::github::Listing::Pulls, .. })
            if crate::pull_change::supports_handoff(&state.hosts, environment))
    {
        return Vec::new();
    }
    // Reading the work again reads again the pull request, issue or check
    // log shown.
    if area == Area::Console
        && action == Action::Refresh
        && let Some(tab @ (Tab::GitHub { .. } | Tab::CheckLog { .. } | Tab::Board(_))) = &thing
        && let Some(window) = state.content.windows.focused_window()
    {
        let mut effects = vec![Effect::Viewer {
            environment: tab.environment().clone(),
            window,
            action: ViewerAction::Reload,
        }];
        effects.extend(step(state, Msg::Relist));
        return effects;
    }
    // The focused window's viewer takes the viewer's actions.
    if area == Area::Console
        && let Some(tab) = &thing
        && (matches!(
            tab,
            Tab::Viewer(_, _)
                | Tab::Drawn { .. }
                | Tab::GitHub { .. }
                | Tab::CheckLog { .. }
                | Tab::Board(_)
                | Tab::Diff { .. }
        ) || state.content.conversation(tab))
        && let Some(action) = ViewerAction::of(&action)
        && let Some(window) = state.content.windows.focused_window()
    {
        return vec![Effect::Viewer {
            environment: tab.environment().clone(),
            window,
            action,
        }];
    }
    match action {
        Action::ReviewGuide if area == Area::Console => crate::ai::generate_active_guide(state),
        Action::ReviewGuide => Vec::new(),
        Action::SidebarNext => {
            let panel = match state.sidebar.panel {
                crate::sidebar::Panel::Tree => crate::sidebar::Panel::Agents,
                crate::sidebar::Panel::Agents => crate::sidebar::Panel::Tree,
            };
            crate::sidebar::switch(state, panel)
        }
        Action::AgentsExpand | Action::AgentsCollapse | Action::AgentsReveal => Vec::new(),
        Action::None => Vec::new(),
        Action::KeysHelp => step(
            state,
            Msg::KeysHelpOpen(crate::sidebar::contexts(
                state.sidebar.panel,
                area,
                route::filing(
                    route::help_contexts(area, thing.as_ref()),
                    area,
                    matches!(cur, Some(Item::File { .. })),
                ),
            )),
        ),
        Action::ViewerZoomIn
        | Action::ViewerZoomOut
        | Action::ViewerZoomFit
        | Action::ViewerPageNext
        | Action::ViewerPagePrev
        | Action::ViewerPlay
        | Action::ViewerBack
        | Action::ViewerForward
        | Action::ViewerCopyPath
        | Action::ReviewComment
        | Action::ReviewSelect
        | Action::ReviewEdit
        | Action::ReviewDelete
        | Action::ReviewResolve
        | Action::ReviewSend
        | Action::ReviewDraft
        | Action::ReviewTake
        | Action::DiffNextHunk
        | Action::DiffPrevHunk
        | Action::DiffNextFile
        | Action::DiffPrevFile
        | Action::DiffWrap
        | Action::DiffChange
        | Action::DiffCompare
        | Action::DiffColumns
        | Action::DiffAligned
        | Action::DiffStructural
        | Action::DiffStage
        | Action::DiffUnstage
        | Action::DiffDiscard
        | Action::DiffSearch
        | Action::DiffSearchNext
        | Action::DiffSearchPrev
        | Action::DiffUnfold
        | Action::DiffViewed
        | Action::DiffNextNote
        | Action::DiffPrevNote
        | Action::DiffFiles
        | Action::DiffGuide
        | Action::DiffPictures
        | Action::DiffNeovim
        | Action::GithubNext
        | Action::GithubPrev
        | Action::GithubComment
        | Action::GithubReply
        | Action::GithubResolve
        | Action::GithubReact
        | Action::GithubReview
        | Action::GithubFixChecks
        | Action::GithubFixThreads
        | Action::GithubMerge
        | Action::GithubMergeSquash
        | Action::GithubMergeCommit
        | Action::GithubMergeRebase
        | Action::GithubAutoMerge
        | Action::GithubClose
        | Action::GithubReady
        | Action::GithubReviewers
        | Action::CheckRerun
        | Action::BoardOpen
        | Action::BoardLeft
        | Action::BoardRight
        | Action::BoardDown
        | Action::BoardUp
        | Action::BoardFirst
        | Action::BoardLast
        | Action::BoardEnter
        | Action::BoardIdle
        | Action::BoardGroup
        | Action::BoardExpand
        | Action::BoardProject
        | Action::BoardState
        | Action::BoardClear
        | Action::BoardSearch
        | Action::OverlayClose
        | Action::OverlayDown
        | Action::OverlayUp
        | Action::OverlayChoose => Vec::new(),
        Action::FloatingToggle
        | Action::FloatingMove
        | Action::FloatingNew
        | Action::FloatingCloseTab
        | Action::FloatingNext
        | Action::FloatingPrev => step(state, Msg::Window(action)),
        Action::LightboxNext
        | Action::LightboxPrev
        | Action::LightboxZoomIn
        | Action::LightboxZoomOut
        | Action::LightboxZoomFit
        | Action::LightboxPanLeft
        | Action::LightboxPanRight
        | Action::LightboxPanUp
        | Action::LightboxPanDown
        | Action::LightboxClose => step(state, Msg::LightboxAction(action)),
        Action::AnnotationUndo
        | Action::AnnotationRedo
        | Action::AnnotationSave
        | Action::AnnotationCancel => state
            .overlays
            .annotation
            .then_some(Effect::Annotation(action))
            .into_iter()
            .collect(),
        Action::WindowLeft
        | Action::WindowDown
        | Action::WindowUp
        | Action::WindowRight
        | Action::WindowNext
        | Action::WindowPrev
        | Action::WindowTop
        | Action::WindowBottom
        | Action::WindowBack
        | Action::WindowSplit
        | Action::WindowVsplit
        | Action::WindowNew
        | Action::WindowQuit
        | Action::WindowOnly
        | Action::WindowMoveLeft
        | Action::WindowMoveDown
        | Action::WindowMoveUp
        | Action::WindowMoveRight
        | Action::WindowExchange
        | Action::WindowRotate
        | Action::WindowJump
        | Action::WindowLayoutTall
        | Action::WindowLayoutFat
        | Action::WindowLayoutGrid
        | Action::WindowEqualize
        | Action::WindowWider
        | Action::WindowNarrower
        | Action::WindowTaller
        | Action::WindowShorter
        | Action::WindowMaximizeWidth
        | Action::WindowZoomToggle
        | Action::WindowMaximizeHeight
        | Action::WindowToTab
        | Action::WindowEdit
        | Action::TabMerge(_)
        | Action::TabMergeLast
        | Action::TabGo(_)
        | Action::TabLast
        | Action::TabMovePrev
        | Action::TabMoveNext
        | Action::TabNext
        | Action::TabPrev
        | Action::TabRecent
        | Action::TabRecentPrev
        | Action::TabNextSame
        | Action::TabPrevSame
        | Action::TabCloseFiles
        | Action::TabClose => step(state, Msg::Window(action)),
        Action::ConsoleSend(chord) if state.floating.focused => chord
            .map(|c| c.key())
            .or(key)
            .map(Effect::FloatingKey)
            .into_iter()
            .collect(),
        // The key pressed is Neovim's while the prompt has no agent to send
        // it to.
        Action::ConsoleSend(None)
            if area == Area::Prompt
                && prompt_runs
                && !pane
                && let Some(key) = key.clone() =>
        {
            vec![Effect::PromptKey(key)]
        }
        Action::ConsoleSend(chord) => match chord.map(|c| c.key()).or(key) {
            Some(key) if pane => {
                let mut effects = vec![Effect::PaneKey(key)];
                // Control keys fill the input too: Up brings back an earlier
                // prompt, Ctrl-_ undoes a clear.
                effects.extend(step(state, Msg::ConsoleTyped));
                effects
            }
            _ => Vec::new(),
        },
        Action::ConsoleSendNext => {
            let mut effects = leave_reader(state);
            effects.extend(step(state, Msg::ConsoleSendNext));
            effects
        }
        // A conversation shown in the console's place, or a session not
        // started, is written to in the prompt.
        Action::ConsolePassEveryKey if !pane || state.content.reading_conversation() => {
            perform(state, Action::PromptWrite, key, probe)
        }
        Action::ConsolePassEveryKey => {
            let mut effects = leave_reader(state);
            effects.extend(step(state, Msg::ConsolePassEveryKey));
            effects
        }
        Action::ConsoleHints | Action::ConsoleHintsCopy | Action::ConsoleHintsInsert => {
            use crate::effect::HintAction;
            if !matches!(thing, Some(Tab::Terminal(..) | Tab::Session(..)))
                || state.content.reading_conversation()
                || state.console.reading
            {
                return Vec::new();
            }
            let mut effects = step(state, Msg::Focus(Area::Console));
            effects.push(Effect::ConsoleHints(match action {
                Action::ConsoleHintsCopy => HintAction::Copy,
                Action::ConsoleHintsInsert => HintAction::Insert,
                _ => HintAction::Open,
            }));
            effects
        }
        Action::ConsoleBroadcastToggle => crate::content::broadcast::toggle(state),
        Action::ConsoleSearch if state.floating.focused => vec![Effect::ConsoleSearch],
        Action::ConsoleSearch => {
            if !matches!(thing, Some(Tab::Terminal(..) | Tab::Session(..)))
                || state.content.reading_conversation()
            {
                return Vec::new();
            }
            let mut effects = leave_reader(state);
            effects.extend(step(state, Msg::Focus(Area::Console)));
            effects.push(Effect::ConsoleSearch);
            effects
        }
        Action::ConsoleRead if pane => {
            let mut effects = match area {
                Area::Prompt => step(state, Msg::Focus(Area::Console)),
                _ => Vec::new(),
            };
            effects.push(Effect::ReadConsole(Vec::new()));
            effects
        }
        Action::ConsoleRead
        | Action::ConsolePrevPrompt
        | Action::ConsoleNextPrompt
        | Action::ConsoleCopyLastOutput
        | Action::ConsoleReadLastOutput => Vec::new(),
        Action::PromptFocus
        | Action::PromptWrite
        | Action::PromptSend
        | Action::PromptImages
        | Action::PromptTakeSuggestion
        | Action::HistoryPrev
        | Action::HistoryNext
            if !shows_prompt(thing.as_ref()) =>
        {
            Vec::new()
        }
        Action::PromptFocus => step(state, Msg::Focus(Area::Prompt)),
        Action::PromptWrite => {
            let mut effects = step(state, Msg::Focus(Area::Prompt));
            // The same key starts writing there, as in Vim.
            if !probe.inserting
                && let Some(key) = key
            {
                effects.push(Effect::PromptKey(key));
            }
            effects
        }
        Action::PromptSideChat => {
            thing.map_or_else(Vec::new, |tab| step(state, Msg::SideChat(tab, None)))
        }
        Action::PromptSend => step(state, Msg::PromptSend),
        Action::PromptTakeSuggestion if prompt_runs => {
            let hands_back = state.console.answers
                && matches!(&thing, Some(Tab::Session(environment, id))
                    if state.hosts.session(environment, id)
                        .is_some_and(|(_, s)| s.tsumugi_editor));
            vec![Effect::TakeSuggestion {
                key: key.unwrap_or_else(|| Key::new("Tab")),
                session: pane,
                hands_back,
                no_images: state.prompt.images.is_empty(),
                tab: thing,
            }]
        }
        Action::PromptTakeSuggestion => Vec::new(),
        Action::PromptImages => step(state, Msg::ImagesChoose),
        Action::AttachMenu => crate::attach::menu(state),
        Action::AttachScreenshot => crate::attach::screenshot(state, std::time::Duration::ZERO),
        Action::AttachScreenshotLater => {
            let delay = state.details.shown.settings.capture_delay();
            crate::attach::screenshot(state, delay)
        }
        Action::AttachScreenClip => crate::attach::screen_clip(state),
        Action::AttachFile => crate::attach::file(state),
        Action::AttachBrowse => crate::attach::browse(state),
        Action::AttachLink => crate::attach::link(state),
        Action::AttachIssue => crate::attach::issue(state),
        Action::HistoryPrev | Action::HistoryNext => {
            let agent = content::agent_of(state, thing.as_ref());
            let back = action == Action::HistoryPrev;
            let mut effects = step(state, Msg::Recall { back, agent });
            effects.extend(step(state, Msg::Focus(Area::Prompt)));
            effects
        }
        Action::SessionResume => step(state, Msg::ResumeOpen),
        Action::CatchUpOpen => step(state, Msg::CatchUpOpen),
        Action::NoticesOpen => step(state, Msg::NoticesOpen),
        Action::SessionBringBack => {
            let environment = content::focused_environment(state);
            step(state, Msg::InterruptedOpen(environment))
        }
        Action::SessionRestart => {
            match crate::unread::session_of(chat_cur.as_ref(), on_list, thing.as_ref()) {
                Some((environment, id))
                    if content::rest_of(
                        &state.hosts,
                        &Tab::Session(environment.clone(), id.clone()),
                    )
                    .is_some() =>
                {
                    vec![Effect::BringBack {
                        environment,
                        ids: vec![id],
                    }]
                }
                _ => Vec::new(),
            }
        }
        Action::SessionProfileNext => switch_profile(state, true),
        Action::SessionProfilePrev => switch_profile(state, false),
        Action::SessionStop => step(
            state,
            Msg::ConfirmStop {
                selection: area == Area::Sidebar,
            },
        ),
        Action::TerminalStop => {
            let selection = on_list
                && cur
                    .as_ref()
                    .is_some_and(|row| matches!(row.own(), Item::Terminal(..)));
            if selection || matches!(thing, Some(Tab::Terminal(..))) {
                step(state, Msg::ConfirmStop { selection })
            } else {
                Vec::new()
            }
        }
        Action::FileNew | Action::DirectoryNew => match cur.filter(|_| on_list) {
            Some(row) => {
                let kind = if action == Action::FileNew {
                    NamingKind::File
                } else {
                    NamingKind::Directory
                };
                step(state, Msg::NamingStart { row, kind })
            }
            None => Vec::new(),
        },
        Action::SessionDismissReplyWait => {
            match crate::unread::session_of(chat_cur.as_ref(), on_list, thing.as_ref()) {
                Some((environment, id)) => {
                    step(state, Msg::SessionDismissReplyWait { environment, id })
                }
                None => Vec::new(),
            }
        }
        Action::SessionMarkUnread => {
            match crate::unread::session_of(chat_cur.as_ref(), on_list, thing.as_ref()) {
                Some((environment, id)) => step(state, Msg::SessionMarkUnread { environment, id }),
                None => Vec::new(),
            }
        }
        Action::NotificationsMute => {
            match crate::unread::place_of(state, cur.as_ref(), on_list, thing.as_ref()) {
                Some((environment, path)) => {
                    step(state, Msg::NotificationsMute { environment, path })
                }
                None => Vec::new(),
            }
        }
        Action::TabRename => {
            let Some(tab) = state.content.windows.current() else {
                return Vec::new();
            };
            let Some(id) = RenameTarget::strip(tab) else {
                return Vec::new();
            };
            let environment = tab.focused().shows.environment().clone();
            step(
                state,
                Msg::RenameStart {
                    environment,
                    id,
                    place: RenamePlace::Tab,
                },
            )
        }
        Action::TerminalRename | Action::SessionRename => {
            let row = match cur.as_ref().map(Item::own) {
                Some(Item::Session(e, id) | Item::Waiting(e, id)) => {
                    Some((e.clone(), RenameTarget::Session(id.clone())))
                }
                Some(Item::Terminal(e, id)) => Some((e.clone(), RenameTarget::Terminal(*id))),
                None if state.sidebar.panel == crate::sidebar::Panel::Agents => None,
                _ => match &thing {
                    Some(Tab::Session(e, id)) => {
                        Some((e.clone(), RenameTarget::Session(id.clone())))
                    }
                    _ => None,
                },
            };
            let (environment, id, place) = if state.floating.focused {
                let Some(Tab::Terminal(env, id)) = crate::floating::shown(state) else {
                    return Vec::new();
                };
                (env, RenameTarget::Terminal(id), RenamePlace::Floating)
            } else if on_list
                && (action == Action::SessionRename || key.is_none() && area == Area::Sidebar)
            {
                let Some((env, id)) = row else {
                    return Vec::new();
                };
                (env, id, RenamePlace::Sidebar)
            } else {
                let Some(tab) = thing else { return Vec::new() };
                let Some(id) = RenameTarget::pane(&tab) else {
                    return Vec::new();
                };
                let split = state
                    .content
                    .windows
                    .current()
                    .is_some_and(|t| t.windows().len() > 1);
                (
                    tab.environment().clone(),
                    id,
                    if split {
                        RenamePlace::Pane
                    } else {
                        RenamePlace::Tab
                    },
                )
            };
            step(
                state,
                Msg::RenameStart {
                    environment,
                    id,
                    place,
                },
            )
        }
        Action::ScrollDown if on_console => vec![Effect::PaneWheel(-1)],
        Action::ScrollUp if on_console => vec![Effect::PaneWheel(1)],
        Action::ScrollHalfDown if on_console => vec![Effect::PaneWheel(-half)],
        Action::ScrollHalfUp if on_console => vec![Effect::PaneWheel(half)],
        Action::ScrollTop if on_console => vec![Effect::PaneWheel(i32::MAX)],
        Action::ScrollBottom if on_console => vec![Effect::PaneWheel(i32::MIN)],
        Action::ScrollDown => vec![Effect::ScrollDetails(Scroll::Down)],
        Action::ScrollUp => vec![Effect::ScrollDetails(Scroll::Up)],
        Action::ScrollHalfDown => vec![Effect::ScrollDetails(Scroll::HalfDown)],
        Action::ScrollHalfUp => vec![Effect::ScrollDetails(Scroll::HalfUp)],
        Action::ScrollTop => vec![Effect::ScrollDetails(Scroll::Top)],
        Action::ScrollBottom => vec![Effect::ScrollDetails(Scroll::Bottom)],
        Action::DetailsStage if area == Area::Details => {
            step(state, Msg::DetailsKey(details::Key::Stage))
        }
        Action::DetailsStageAll if area == Area::Details => {
            step(state, Msg::DetailsKey(details::Key::StageAll))
        }
        Action::DetailsDiscard if area == Area::Details => {
            step(state, Msg::DetailsKey(details::Key::Discard))
        }
        Action::DetailsCommit if area == Area::Details => {
            step(state, Msg::DetailsKey(details::Key::Commit))
        }
        Action::DetailsAmend if area == Area::Details => {
            step(state, Msg::DetailsKey(details::Key::Amend))
        }
        Action::DetailsPull if area == Area::Details => {
            step(state, Msg::DetailsKey(details::Key::Pull))
        }
        Action::DetailsPush if area == Area::Details => {
            step(state, Msg::DetailsKey(details::Key::Push))
        }
        Action::DetailsForcePush if area == Area::Details => {
            step(state, Msg::DetailsKey(details::Key::ForcePush))
        }
        Action::DetailsCreatePull if area == Area::Details => {
            step(state, Msg::DetailsKey(details::Key::CreatePull))
        }
        Action::DetailsDraftPull if area == Area::Details => {
            step(state, Msg::DetailsKey(details::Key::DraftPull))
        }
        Action::DetailsGenerateCommit if area == Area::Details => {
            step(state, Msg::DetailsKey(details::Key::GenerateCommit))
        }
        Action::DetailsFixCommit if area == Area::Details => {
            step(state, Msg::DetailsKey(details::Key::FixCommit))
        }
        Action::DetailsAbort if area == Area::Details => {
            step(state, Msg::DetailsKey(details::Key::Abort))
        }
        Action::DetailsResume if area == Area::Details => {
            step(state, Msg::DetailsKey(details::Key::Resume))
        }
        Action::DetailsBase if area == Area::Details => {
            step(state, Msg::DetailsKey(details::Key::Base))
        }
        Action::DetailsResolve if area == Area::Details => {
            step(state, Msg::DetailsKey(details::Key::Resolve))
        }
        Action::DetailsNeovim if area == Area::Details => {
            step(state, Msg::DetailsKey(details::Key::Neovim))
        }
        Action::DetailsOpenDiff if area == Area::Details => {
            step(state, Msg::DetailsKey(details::Key::OpenDiff))
        }
        Action::LogCopyHash if area == Area::Details => {
            step(state, Msg::DetailsKey(details::Key::LogCopyHash))
        }
        Action::LogOpenRemote if area == Area::Details => {
            step(state, Msg::DetailsKey(details::Key::LogOpenRemote))
        }
        Action::LogExplain if area == Area::Details => {
            step(state, Msg::DetailsKey(details::Key::LogExplain))
        }
        Action::LogBranch if area == Area::Details => {
            step(state, Msg::DetailsKey(details::Key::LogBranch))
        }
        Action::LogWorktree if area == Area::Details => {
            step(state, Msg::DetailsKey(details::Key::LogWorktree))
        }
        Action::LogCherryPick if area == Area::Details => {
            step(state, Msg::DetailsKey(details::Key::LogCherryPick))
        }
        Action::LogRevert if area == Area::Details => {
            step(state, Msg::DetailsKey(details::Key::LogRevert))
        }
        Action::LogCopyHash
        | Action::LogOpenRemote
        | Action::LogExplain
        | Action::LogBranch
        | Action::LogWorktree
        | Action::LogCherryPick
        | Action::LogRevert => Vec::new(),
        Action::DetailsStage
        | Action::DetailsStageAll
        | Action::DetailsDiscard
        | Action::DetailsCommit
        | Action::DetailsAmend
        | Action::DetailsPull
        | Action::DetailsPush
        | Action::DetailsForcePush
        | Action::DetailsCreatePull
        | Action::DetailsDraftPull
        | Action::DetailsGenerateCommit
        | Action::DetailsFixCommit
        | Action::DetailsAbort
        | Action::DetailsResume
        | Action::DetailsBase
        | Action::DetailsResolve
        | Action::DetailsNeovim
        | Action::DetailsOpenDiff => Vec::new(),
        Action::CursorDown
        | Action::CursorUp
        | Action::CursorFirst
        | Action::CursorLast
        | Action::CursorGo
        | Action::CursorSplit
        | Action::CursorVsplit
        | Action::CursorTab
        | Action::CursorClose
        | Action::CursorFold
        | Action::CursorCopy
        | Action::CursorReveal
            if area == Area::Details =>
        {
            // In the details panel, the cursor moves through a list shown
            // and scrolls anything else.
            match details_key(action) {
                Some(key) => step(state, Msg::DetailsKey(key)),
                None => Vec::new(),
            }
        }
        Action::CursorDown => step(state, Msg::TreeKey(TreeKey::Down)),
        Action::CursorUp => step(state, Msg::TreeKey(TreeKey::Up)),
        Action::CursorFirst => step(state, Msg::TreeKey(TreeKey::First)),
        Action::CursorLast => step(state, Msg::TreeKey(TreeKey::Last)),
        Action::CursorGo | Action::CursorSplit | Action::CursorVsplit | Action::CursorTab => {
            let Some(item) = cur else {
                return Vec::new();
            };
            let how = match action {
                Action::CursorSplit => Opening::Split(Axis::Column),
                Action::CursorVsplit => Opening::Split(Axis::Row),
                Action::CursorTab => Opening::Tab,
                _ => Opening::Existing,
            };
            open(state, item, Some(how), true)
        }
        Action::CursorFold => step(state, Msg::TreeKey(TreeKey::Fold)),
        // On the tree's files, the filer's actions are the tree's own.
        Action::FilerDown => perform(state, Action::CursorDown, key, probe),
        Action::FilerUp => perform(state, Action::CursorUp, key, probe),
        Action::FilerInto => match cur {
            // A row that only folds, or one folded, is gone into: what it
            // holds is what there is to go to.
            Some(item)
                if matches!(
                    nav::opens(
                        &item,
                        state.tree.narrowed(item.environment()),
                        tree::terminals(state.hosts.work(item.environment())),
                        state.hosts.is_local(item.environment())
                    ),
                    nav::Opens::Fold
                ) || nav::unfolds(&item, &state.tree.folds) =>
            {
                step(state, Msg::TreeKey(TreeKey::Into))
            }
            Some(_) => perform(state, Action::CursorGo, key, probe),
            None => Vec::new(),
        },
        Action::FilerOut => perform(state, Action::CursorFold, key, probe),
        Action::FilerOpen => perform(state, Action::CursorGo, key, probe),
        Action::FilerHidden => step(state, Msg::TreeKey(TreeKey::Hidden)),
        // A worktree that failed to be made has its row put away.
        Action::CursorClose if on_list && matches!(cur, Some(Item::Pending(..))) => {
            let Some(Item::Pending(_, _, id)) = cur else {
                return Vec::new();
            };
            step(state, Msg::WorktreeDismiss(id))
        }
        Action::CursorClose => step(state, Msg::Window(action)),
        Action::CursorCopy => {
            let copied = cur.as_ref().and_then(|item| {
                let terminals = tree::terminals(state.hosts.work(item.environment()));
                nav::copied(item, state.tree.narrowed(item.environment()), terminals)
            });
            let (text, what) = match copied {
                Some(nav::Copied::Path(p)) => (p.display().to_string(), "path"),
                Some(nav::Copied::Name(n)) => (n, "name"),
                None => return Vec::new(),
            };
            let done = format!("Copied the {what} {text}");
            vec![Effect::Copy { text, done }]
        }
        Action::CursorBrowse => {
            // In the console, the pull request or issue shown; elsewhere, the
            // row selected.
            let shown = match (area, &thing) {
                (
                    Area::Console,
                    Some(Tab::GitHub {
                        environment,
                        repository,
                        listing,
                        number,
                    }),
                ) => Some((environment.clone(), repository.clone(), *listing, *number)),
                _ => match cur {
                    Some(Item::GitHubItem(environment, root, listing, number)) => {
                        Some((environment, root, listing, number))
                    }
                    _ => None,
                },
            };
            match shown {
                Some((environment, root, listing, number)) => {
                    tree::github_page(state.hosts.work(&environment), &root, listing, number)
                        .map(|target| Effect::Open {
                            environment,
                            target,
                        })
                        .into_iter()
                        .collect()
                }
                None => Vec::new(),
            }
        }
        // Only the overview's files are revealed.
        Action::CursorReveal => Vec::new(),
        Action::WaitingNext | Action::WaitingPrev => {
            crate::tree::go_round(state, action == Action::WaitingNext)
        }
        Action::SessionPick => step(state, Msg::PickerOpen),
        Action::WorkspaceAdd => step(state, Msg::PickerAddOpen),
        Action::LocalIssues => crate::local_issues::open(state),
        Action::LayoutsOpen => step(state, Msg::LayoutsOpen),
        Action::SavedCommands => step(state, Msg::CommandsOpen),
        // On a project's row, its Resources or one of them, the resource is
        // the project's own.
        Action::ResourceAdd
            if on_list
                && let Some(
                    Item::Project(environment, id)
                    | Item::ProjectPart(environment, id, _)
                    | Item::Resource(environment, id, _),
                ) = cur.clone() =>
        {
            crate::resources::add_to_project(state, &environment, &id, false)
        }
        Action::MemoAdd
            if on_list
                && let Some(
                    Item::Project(environment, id)
                    | Item::ProjectPart(environment, id, _)
                    | Item::Resource(environment, id, _),
                ) = cur.clone() =>
        {
            crate::resources::add_to_project(state, &environment, &id, true)
        }
        Action::ResourceRemove
            if on_list && let Some(Item::Resource(environment, _, id)) = cur.clone() =>
        {
            vec![Effect::DropResource { environment, id }]
        }
        Action::ResourceAdd => crate::resources::add(state),
        Action::MemoAdd => crate::resources::add_memo(state),
        Action::ResourceEdit => crate::resources::edit(state),
        Action::ResourceRemove => crate::resources::remove(state),
        Action::ResourceKeep => crate::resources::keep(state),
        Action::ResourceCapture => crate::capture::start(state, std::time::Duration::ZERO),
        Action::ResourceCaptureLater => {
            let delay = state.details.shown.settings.capture_delay();
            crate::capture::start(state, delay)
        }
        Action::ResourceRecordClip => crate::capture::record(state),
        // A project holds no directory to start in: where the shell or the
        // Neovim works is picked among its repositories. Its new session is
        // a task instead, which the content asks.
        Action::ShellOpen if on_list && matches!(cur, Some(Item::Project(..))) => {
            crate::picker::open(state, crate::picker::Purpose::Shell)
        }
        Action::NeovimOpen if on_list && matches!(cur, Some(Item::Project(..))) => {
            crate::picker::open(state, crate::picker::Purpose::Neovim)
        }
        Action::SessionScratch => {
            let mut effects = step(state, Msg::PickerClose);
            effects.extend(step(state, Msg::Window(action)));
            effects
        }
        Action::SessionNext
        | Action::SessionPrev
        | Action::WorkspaceNext
        | Action::WorkspacePrev
        | Action::PlaceNext
        | Action::PlacePrev
        | Action::PlaceLast
        | Action::SessionNew
        | Action::ShellOpen
        | Action::ShellVsplit
        | Action::ShellSplit
        | Action::BrowserOpen
        | Action::NeovimOpen => step(state, Msg::Window(action)),
        Action::Refresh => step(state, Msg::Relist),
        Action::DetailsTab(n) => {
            let mut effects = step(state, Msg::DetailsTab(usize::from(n.saturating_sub(1))));
            effects.extend(step(state, Msg::PanelShow(Side::Details)));
            effects
        }
        Action::WorktreesToggle => step(state, Msg::TreeEveryWorktree),
        Action::SettingsOpen => vec![Effect::OpenSettings(content::focused_environment(state))],
        Action::DaemonRestart => {
            let environment = content::focused_environment(state);
            step(
                state,
                Msg::Confirm(Box::new(Ask::RestartDaemon(environment))),
            )
        }
        Action::WindowClose => vec![Effect::CloseWindow],
        Action::WindowOpen => vec![Effect::OpenWindow],
        Action::MachineAdd => step(state, Msg::AddingOpen),
        Action::MachineRetry => {
            vec![Effect::RetryEnvironment(content::focused_environment(
                state,
            ))]
        }
        Action::MachinePair => vec![Effect::PairAgain(content::focused_environment(state))],
        Action::MachineEditor => vec![Effect::OpenRemoteEditor(content::focused_environment(
            state,
        ))],
        Action::WorkspaceRemove => match cur.filter(|_| on_list).as_ref().map(Item::own) {
            // Under a named project, the row goes with the project's
            // reference alone: nothing ends, and it is listed as a project of
            // its own.
            Some(Item::Workspace(environment, root))
                if let Some(project) = state.tree.named_project() =>
            {
                leave_project(state, environment, root, project)
            }
            Some(Item::Workspace(environment, root)) => {
                let (environment, root) = (environment.clone(), root.clone());
                let tree = tree::listed(state.hosts.work(&environment));
                let Some(ws) = tree.workspaces.iter().find(|ws| ws.root == root) else {
                    return Vec::new();
                };
                let sessions: Vec<_> = ws.sessions().cloned().collect();
                let terminals: Vec<_> = ws
                    .worktrees
                    .iter()
                    .flat_map(|w| w.terminals.iter().map(|t| t.id))
                    .collect();
                // Nothing ends, so there is nothing to ask.
                if sessions.is_empty() && terminals.is_empty() {
                    return vec![Effect::Host {
                        environment,
                        request: Request::DropWorkspace {
                            root,
                            project: None,
                        },
                    }];
                }
                let ask = Ask::RemoveWorkspace {
                    name: ws.name.clone(),
                    root,
                    sessions,
                    terminals,
                    environment,
                };
                step(state, Msg::Confirm(Box::new(ask)))
            }
            _ => Vec::new(),
        },
        Action::WorktreeClose => match cur.filter(|_| on_list) {
            Some(Item::Worktree(environment, path)) => {
                let tree = tree::listed(state.hosts.work(&environment));
                let Some(w) = tree.worktrees().find(|w| w.worktree.path == path) else {
                    return Vec::new();
                };
                // Nothing runs, so nothing holds the row up.
                if w.sessions.is_empty() && w.terminals.is_empty() {
                    return Vec::new();
                }
                let name = w.worktree.branch.clone().unwrap_or_else(|| {
                    path.file_name().map_or_else(
                        || path.display().to_string(),
                        |f| f.to_string_lossy().into_owned(),
                    )
                });
                let ask = Ask::CloseWorktree {
                    name,
                    sessions: w.sessions.clone(),
                    terminals: w.terminals.iter().map(|t| t.id).collect(),
                    environment,
                };
                step(state, Msg::Confirm(Box::new(ask)))
            }
            _ => Vec::new(),
        },
        Action::ProjectNew => {
            state.overlays.menu = None;
            state.overlays.project_sheet = Some(crate::overlay::ProjectSheet {
                environment: state.hosts.environment.clone(),
                project: None,
                seed: None,
            });
            Vec::new()
        }
        Action::ProjectOpen => {
            let selected = cur.filter(|_| on_list);
            let project = selected
                .as_ref()
                .and_then(|row| state.tree.project_of(row))
                .and_then(|row| match row {
                    Item::Project(_, id) => Some(id.clone()),
                    _ => None,
                });
            // On a project of its own, or a row under it, a new project is
            // made of its repository.
            let seed = match (&project, selected.as_ref().map(Item::own)) {
                (None, Some(row)) => state.tree.top_of(row).and_then(|top| match top {
                    Item::Workspace(environment, root) => Some((environment.clone(), root.clone())),
                    _ => None,
                }),
                _ => None,
            };
            state.overlays.menu = None;
            state.overlays.project_sheet = Some(crate::overlay::ProjectSheet {
                environment: state.hosts.environment.clone(),
                project,
                seed,
            });
            Vec::new()
        }
        Action::BotAdd => {
            let project = cur
                .filter(|_| on_list)
                .as_ref()
                .and_then(|row| state.tree.project_of(row))
                .and_then(|row| match row {
                    Item::Project(environment, id) => Some((environment.clone(), id.clone())),
                    _ => None,
                });
            let Some((environment, project)) = project else {
                return step(
                    state,
                    Msg::Notice("Choose a project in the tree to make a bot of".into()),
                );
            };
            state.overlays.menu = None;
            state.overlays.bot_sheet = Some(crate::overlay::BotSheet {
                environment,
                project,
                bot: None,
            });
            Vec::new()
        }
        Action::BotEdit => match bot_here(state, cur.filter(|_| on_list)) {
            Some((environment, project, bot)) => {
                step(state, Msg::EditBot(environment, project, bot))
            }
            None => Vec::new(),
        },
        Action::BotReset => match bot_here(state, cur.filter(|_| on_list)) {
            Some((environment, project, id)) => {
                let name = crate::tree::listed_bot(state.hosts.work(&environment), &project, &id)
                    .map_or_else(|| "the bot".to_owned(), |bot| bot.name.clone());
                vec![Effect::NewBotChat {
                    environment,
                    id,
                    name,
                    force: false,
                }]
            }
            None => Vec::new(),
        },
        Action::BotTidy | Action::BotTidyEnd => {
            let Some((environment, project, id)) = bot_here(state, cur.filter(|_| on_list)) else {
                return Vec::new();
            };
            let end_chat = action == Action::BotTidyEnd;
            let work = state.hosts.work(&environment);
            if end_chat
                && !tree::listed_bot(work, &project, &id)
                    .is_some_and(|bot| tree::running_home_chat(work, bot))
            {
                return Vec::new();
            }
            vec![Effect::ChangeProject {
                environment,
                ask: tsumugi_protocol::Ask::TidyBot { id, end_chat },
            }]
        }
        Action::BotDelete => match bot_here(state, cur.filter(|_| on_list)) {
            Some((environment, project, id)) => {
                let name = crate::tree::listed_bot(state.hosts.work(&environment), &project, &id)
                    .map_or_else(|| "the bot".to_owned(), |bot| bot.name.clone());
                let ask = crate::overlay::confirm::Ask::DeleteBot {
                    environment,
                    id,
                    name,
                };
                step(state, Msg::Confirm(Box::new(ask)))
            }
            None => Vec::new(),
        },
        Action::TaskSync => match cur.filter(|_| on_list) {
            Some(Item::Task(environment, id)) => {
                let on = !crate::tree::listed_syncs(state.hosts.work(&environment))
                    .iter()
                    .any(|s| s.task == id);
                vec![Effect::SyncTask {
                    environment,
                    id,
                    on,
                }]
            }
            _ => Vec::new(),
        },
        Action::TaskStart => match cur.filter(|_| on_list) {
            Some(Item::Task(environment, id) | Item::LocalIssue(environment, _, id)) => {
                crate::local_issues::show_issue(state, environment, id)
            }
            _ => Vec::new(),
        },
        Action::TaskStop => match cur.filter(|_| on_list) {
            Some(Item::Task(environment, id)) => stop_task(state, environment, &id),
            _ => Vec::new(),
        },
        Action::TaskHide
        | Action::IssueEdit
        | Action::IssueDone
        | Action::IssueClose
        | Action::IssueReopen => crate::local_issues::act(state, cur.filter(|_| on_list), action),
        Action::WorktreeNew => match cur.filter(|_| on_list) {
            Some(row) => step(state, Msg::ComposerOpen(row)),
            None => Vec::new(),
        },
        Action::WorktreeDelete => match cur.filter(|_| on_list) {
            Some(row) => crate::worktree::delete(state, &row),
            None => Vec::new(),
        },
        Action::WorktreeMerge => match cur.filter(|_| on_list) {
            Some(row) => crate::worktree::merge(state, &row),
            None => Vec::new(),
        },
        Action::WorkspacePin => match cur.filter(|_| on_list) {
            Some(row) => crate::tree::pin(state, &row),
            None => Vec::new(),
        },
        Action::TreeMenu => {
            if area == Area::Sidebar && state.sidebar.panel == crate::sidebar::Panel::Tree {
                cur.into_iter().map(Effect::OpenTreeMenu).collect()
            } else {
                Vec::new()
            }
        }
        Action::TreeSort => crate::tree::sort_worktrees(state),
        Action::TreeHideSleeping => {
            crate::tree::hide_worktrees(state, crate::tree::Filter::Sleeping)
        }
        Action::TreeHideIdle => crate::tree::hide_worktrees(state, crate::tree::Filter::Idle),
        Action::TreeHideMain => crate::tree::hide_worktrees(state, crate::tree::Filter::Main),
        Action::TreeRevealCurrent => crate::tree::reveal_current(state),
        Action::TreeFoldOthers => crate::tree::fold_top(&mut state.tree, Sweep::Others),
        Action::TreeFoldAll => crate::tree::fold_top(&mut state.tree, Sweep::All),
        Action::TreeUnfoldAll => crate::tree::fold_top(&mut state.tree, Sweep::Unfold),
        Action::WorktreeSleep => match cur.filter(|_| on_list) {
            Some(row) => crate::worktree::sleep(state, &row),
            None => Vec::new(),
        },
        Action::WorktreeWake => match cur.filter(|_| on_list) {
            Some(row) => crate::worktree::wake(state, &row),
            None => Vec::new(),
        },
        Action::WorktreeStatusTodo
        | Action::WorktreeStatusInProgress
        | Action::WorktreeStatusInReview
        | Action::WorktreeStatusCompleted
        | Action::WorktreeStatusClear => {
            match (cur.filter(|_| on_list), crate::worktree::status_of(&action)) {
                (Some(row), Some(status)) => crate::worktree::set_status(state, &row, status),
                _ => Vec::new(),
            }
        }
        Action::WorktreeDiff => match cur.filter(|_| on_list) {
            Some(row) => crate::worktree::branch_diff(state, &row),
            None => Vec::new(),
        },
        Action::WorktreeBranch => {
            // The row selected in the tree, else the worktree shown, so the
            // picker's actions reach it too.
            let row = cur.filter(|_| on_list).and_then(|row| match row.own() {
                crate::tree::nav::Item::Worktree(environment, path)
                | crate::tree::nav::Item::Workspace(environment, path) => {
                    Some(crate::tree::Place::at(environment, path.clone()))
                }
                _ => None,
            });
            match row.or_else(|| state.content.place.clone()) {
                Some(place) => crate::picker::open_branches(state, place),
                None => Vec::new(),
            }
        }
        Action::WorktreeReview | Action::WorktreeExplain | Action::WorktreeNotes => {
            match cur.filter(|_| on_list) {
                Some(row) => crate::worktree::branch_draft(state, &row, &action),
                None => Vec::new(),
            }
        }
        Action::WorktreeCleanup => match cur.filter(|_| on_list) {
            Some(row) => crate::worktree::cleanup_open(state, &row),
            None => Vec::new(),
        },
        Action::TreeToggle => step(state, Msg::PanelToggle(Side::Sidebar)),
        Action::SidebarFocus => crate::sidebar::switch(state, state.sidebar.panel),
        Action::TreeFocus => crate::sidebar::switch(state, crate::sidebar::Panel::Tree),
        Action::DetailsToggle => step(state, Msg::PanelToggle(Side::Details)),
        Action::ZoomIn => step(state, Msg::Zoom(zoom::Step::In)),
        Action::ZoomOut => step(state, Msg::Zoom(zoom::Step::Out)),
        Action::ZoomReset => step(state, Msg::Zoom(zoom::Step::Reset)),
        Action::BrowserFind => crate::browser::find(state),
        Action::BrowserReopen => crate::browser::reopen(state),
        // A browser page has no list to filter; the key searches the page.
        Action::Filter if crate::browser::has_the_keys(state) => crate::browser::find(state),
        Action::Filter => {
            let mut effects = step(state, Msg::Focus(Area::Sidebar));
            let message = if state.sidebar.panel == crate::sidebar::Panel::Agents {
                Msg::SidebarFilter(String::new())
            } else {
                Msg::TreeFilter(String::new())
            };
            effects.extend(step(state, message));
            effects.push(Effect::FilterFocus(true));
            effects
        }
    }
}

/// Whether a live console, its prompt or the floating terminal has the keys.
fn searchable(state: &ViewState, probe: &Probe) -> bool {
    state.floating.focused
        || (probe.pane
            && matches!(state.content.focus, Area::Console | Area::Prompt)
            && matches!(
                state.content.active(),
                Some(Tab::Terminal(..) | Tab::Session(..))
            )
            && !state.content.reading_conversation())
}

/// The key on the details panel's list `action` presses: the tree's ways of
/// opening a row open its row the same ways.
fn details_key(action: Action) -> Option<details::Key> {
    let key = match action {
        Action::CursorDown => details::Key::Down,
        Action::CursorUp => details::Key::Up,
        Action::CursorFirst => details::Key::First,
        Action::CursorLast => details::Key::Last,
        Action::CursorGo => details::Key::Open,
        Action::CursorSplit => details::Key::OpenIn(Opening::Split(Axis::Column)),
        Action::CursorVsplit => details::Key::OpenIn(Opening::Split(Axis::Row)),
        Action::CursorTab => details::Key::OpenIn(Opening::Tab),
        Action::CursorFold => details::Key::Fold,
        Action::CursorCopy => details::Key::Copy,
        Action::CursorReveal => details::Key::Reveal,
        _ => return None,
    };
    Some(key)
}

/// Open a row where `how` says, or as anything else opens a thing when it
/// says nothing; `take_keys` gives the keys to what opened. Typing stops
/// going to the filter once a row is taken; what it narrowed to stays.
fn open(state: &mut ViewState, item: Item, how: Option<Opening>, take_keys: bool) -> Vec<Effect> {
    let mut effects = Vec::new();
    if state.tree.filtering {
        effects.push(Effect::FilterFocus(false));
    }
    effects.extend(step(
        state,
        Msg::OpenRow {
            item,
            how,
            take_keys,
        },
    ));
    effects
}

/// The profile a new session can start from after the one chosen, or
/// before it, in the order Settings lists them: a session started already
/// keeps its own.
fn switch_profile(state: &mut ViewState, forward: bool) -> Vec<Effect> {
    let tab = state.content.active().cloned();
    if !content::draft::can_choose(tab.as_ref()) {
        return step(
            state,
            Msg::Notice("Only a session not started yet can change its profile".into()),
        );
    }
    let environment = state.hosts.environment_of(tab.as_ref());
    let offered =
        crate::profiles::offered(state.hosts.settings(environment, &state.config.settings));
    let now = content::profile_of(state, tab.as_ref());
    let Some(at) = offered.iter().position(|p| p.id == now) else {
        return Vec::new();
    };
    let len = offered.len();
    let to = if forward {
        (at + 1) % len
    } else {
        (at + len - 1) % len
    };
    let profile = offered[to].id.clone();
    step(state, Msg::DraftProfile { tab, profile })
}

#[cfg(test)]
mod tests;

/// Take the repository at `root` of `environment` out of `project`: the
/// work host of the environment keeping the projects is asked, and only the
/// reference goes.
fn leave_project(
    state: &ViewState,
    environment: &EnvironmentId,
    root: &Path,
    project: String,
) -> Vec<Effect> {
    let keeper = &state.hosts.environment;
    if environment == keeper {
        return vec![Effect::Host {
            environment: environment.clone(),
            request: Request::DropWorkspace {
                root: root.to_path_buf(),
                project: Some(project),
            },
        }];
    }
    let alias = tree::listed_projects(state.hosts.own().work.as_ref())
        .iter()
        .find(|p| p.id == project)
        .and_then(|p| {
            p.repositories
                .iter()
                .find(|m| m.path == root && m.is_in(environment, keeper))
        })
        .map(|m| m.alias.clone());
    match alias {
        Some(alias) => vec![Effect::ChangeProject {
            environment: keeper.clone(),
            ask: tsumugi_protocol::Ask::RemoveProjectRepository { id: project, alias },
        }],
        None => Vec::new(),
    }
}

/// Ask, then end, what runs for the task `id`: the sessions and terminals of
/// its folder and of every worktree made in it.
/// The bot `row` is, or whose Home Chat it is, by its environment, its
/// project and its id.
fn bot_here(state: &ViewState, row: Option<Item>) -> Option<(EnvironmentId, String, String)> {
    let row = row?;
    let bot = match row.own() {
        Item::Bot(..) => row.own().clone(),
        _ => state.tree.parent(&row)?,
    };
    match bot {
        Item::Bot(environment, project, id) => Some((environment, project, id)),
        _ => None,
    }
}

fn stop_task(state: &mut ViewState, environment: EnvironmentId, id: &str) -> Vec<Effect> {
    let work = state.hosts.work(&environment);
    let Some(task) = work.and_then(|w| w.tree.local_issues.iter().find(|i| i.id == id)) else {
        return Vec::new();
    };
    let mine = |path: &std::path::Path| path.starts_with(&task.dir);
    let tree = tree::listed(work);
    let sessions: Vec<_> = tree
        .worktrees()
        .filter(|w| mine(&w.worktree.path))
        .flat_map(|w| w.sessions.iter().cloned())
        .collect();
    let terminals: Vec<_> = tree::terminals(work)
        .iter()
        .filter(|t| mine(&t.cwd))
        .map(|t| t.id)
        .collect();
    // Nothing runs, so there is nothing to stop.
    if sessions.is_empty() && terminals.is_empty() {
        return step(state, Msg::Notice("Nothing runs for this task".into()));
    }
    let ask = crate::overlay::confirm::Ask::StopTask {
        name: task.title.clone(),
        sessions,
        terminals,
        environment,
    };
    step(state, Msg::Confirm(Box::new(ask)))
}
