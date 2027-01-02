//! What the work host answers when a window asks and waits: starting
//! sessions and terminals held until the window has told them the theme,
//! the terminal host's standing and its restart, keeping a pasted image,
//! saving the settings.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::watch;
use tsumugi_model::TerminalProgram;
use tsumugi_model::time::now_ms;
use tsumugi_protocol::{
    Answer, Ask, ConfigFile, FileText, GitOp, HostPath, SessionStart, TerminalStart,
};

use crate::bots::chat::NewChat;
use crate::delegation::app as delegation;
use crate::execution::{COLS, ROWS, StartRequest, TerminalStartRequest, spawn_may_have_happened};
use crate::scratch;
use crate::serve::Asks;
use crate::terminal_host::{self, Judged};
use crate::watch::Watched;
use crate::work_host::tsumugi_program;
use crate::{compose, daemon, held, pasted, programs, sessions, settings};

mod clone;
mod console;
mod logins;
mod mobile_readiness;
mod permission;
mod question;
mod readiness;
mod skills;
mod viewer;

use clone::{clone, cloned};
use logins::{delete_login, login_standing, open_login, usage_profiles};

/// What answers each ask, through `watched` and the terminal host `judged`
/// stands as.
pub(crate) fn asks(watched: Watched, judged: Arc<watch::Sender<Judged>>) -> Asks {
    Arc::new(move |ask| {
        let (watched, judged) = (watched.clone(), judged.clone());
        Box::pin(async move { answer(&watched, &judged, ask).await })
    })
}

async fn answer(watched: &Watched, judged: &watch::Sender<Judged>, ask: Ask) -> Answer {
    if matches!(
        &ask,
        Ask::StartSession(_)
            | Ask::StartTerminal(_)
            | Ask::StartLayout { .. }
            | Ask::OpenLogin { .. }
            | Ask::Clone { .. }
            | Ask::BringBack { .. }
            | Ask::OpenBotChat { .. }
            | Ask::TidyBot { .. }
            | Ask::EnterBotChat { .. }
            | Ask::PromptBot { .. }
            | Ask::StartBotSideChat { .. }
            | Ask::StartBotSideChatFromQueued { .. }
            | Ask::Run { .. }
    ) {
        let prepared = terminal_host::judged(judged.subscribe()).await;
        let starts = match &ask {
            // A queued issue is started by the host once it can be.
            Ask::Run { args, .. } => {
                let command = args.first().map(String::as_str);
                let verb = args.get(1).map(String::as_str);
                (command != Some("issue") && verb == Some("start"))
                    || (command == Some("bot") && verb == Some("prompt"))
            }
            _ => true,
        };
        // Existing terminals can be used even when preparing terminfo failed.
        if starts && let Err(text) = prepared {
            return Answer::Failed { text };
        }
    }
    let answered = match ask {
        ask @ (Ask::ListProjectSecrets { .. }
        | Ask::SaveProjectSecret { .. }
        | Ask::DeleteProjectSecret { .. }) => crate::project_secrets::answer(ask).await,
        Ask::SetSessionAutoNudge {
            session,
            enabled,
            idle_minutes,
            max_nudges,
        } => crate::watch::auto_nudge::set(&session, enabled, idle_minutes, max_nudges)
            .await
            .map(|()| Answer::Done),
        Ask::DismissReplyWait { session } => crate::replies::dismiss(watched, &session)
            .await
            .map(|()| Answer::Done),
        Ask::ReadCatchUp => crate::catch_up::read(watched).await,
        Ask::AcknowledgeCatchUp { through } => crate::catch_up::acknowledge(through).await,
        Ask::ReadReport { id } => crate::reports::read(id).await,
        Ask::ApplyLesson {
            id,
            title,
            lesson,
            destination,
        } => crate::lessons::apply(watched, id, title, lesson, destination).await,
        Ask::DismissLesson { id } => crate::lessons::dismiss(id).await,
        Ask::ReadEndedSession { code } => crate::ended::read(code).await,
        Ask::SummarizeEndedSession { code } => crate::ended::summarize(code).await,
        Ask::ReadMobileSettings => crate::mobile_settings::read(watched),
        Ask::ReadMobileReadiness { path } => mobile_readiness::read(watched, path).await,
        Ask::PatchMobileSettings {
            expected_revision,
            patch,
        } => crate::mobile_settings::patch(watched, expected_revision, *patch),
        Ask::LayoutResult { call, result } => {
            watched.host().layout.answered(call, result);
            Ok(Answer::Done)
        }
        Ask::BrowserResult { call, result } => {
            watched.browsed(call, result);
            Ok(Answer::Done)
        }
        Ask::QueueLocalIssue(issue) => crate::local_issues::queue(watched, issue).await,
        Ask::CreateLocalIssue(issue) => crate::local_issues::create(watched, issue).await,
        Ask::EditLocalIssue { id, title, body } => {
            crate::local_issues::edit_saved(watched, id, title, body).await
        }
        Ask::OrderLocalIssue {
            id,
            priority,
            after,
            expected_after,
        } => crate::local_issues::order_saved(watched, id, priority, after, expected_after).await,
        Ask::StartLeader { .. } => {
            Err("Leader mode has been retired. Start a bot or a session instead.".into())
        }
        Ask::StartLocalIssue { id } => crate::local_issues::start_saved(watched, id).await,
        Ask::StartLocalIssueAs {
            id,
            retry,
            launch,
            worker,
            bot,
        } => crate::local_issues::start_saved_as(watched, id, retry, launch, worker, bot).await,
        Ask::StartTask {
            issue,
            launch,
            worker,
        } => crate::local_issues::start_task(watched, issue, launch, worker).await,
        Ask::TryLocalIssue { id, tries } => crate::local_issues::try_as(watched, id, tries)
            .await
            .map(|_| Answer::Done),
        Ask::CancelLocalIssue { id } => crate::local_issues::change(watched, id, false).await,
        Ask::RetryLocalIssue { id } => crate::local_issues::change(watched, id, true).await,
        Ask::CloseLocalIssue { id } => crate::local_issues::close(watched, id).await,
        Ask::DoneLocalIssue { id } => crate::local_issues::done(watched, id).await,
        Ask::ReopenLocalIssue { id } => crate::local_issues::reopen(watched, id).await,
        Ask::DeleteLocalIssue { id } => crate::local_issues::delete(watched, id).await,
        Ask::HideLocalIssue { id, hidden } => crate::local_issues::hide(watched, id, hidden).await,
        Ask::SaveLayoutTemplate { dir, layout } => {
            crate::layout_templates::save(watched, dir, layout).await
        }
        Ask::DeleteLayoutTemplate { id } => crate::layout_templates::delete(watched, id).await,
        Ask::StartLayout {
            dir,
            panes,
            cols,
            rows,
        } => start_layout(watched, dir, panes, cols, rows).await,
        Ask::ReleaseLayout { ids } => {
            for id in ids {
                held::release(id).await;
            }
            Ok(Answer::Done)
        }
        Ask::SaveCommand(new) => crate::saved_commands::save(watched, new).await,
        Ask::DeleteSavedCommand { id } => crate::saved_commands::delete(watched, id).await,
        Ask::SetCheckpoint {
            worktree,
            comment,
            status,
        } => crate::checkpoints::set(watched, worktree, comment, status).await,
        Ask::RewindTurn {
            session,
            worktree,
            number,
        } => crate::turn_snapshots::rewind(watched, &session, &worktree, number).await,
        Ask::SaveSchedule(new) => crate::schedules::save(watched, new).await,
        Ask::EditSchedule { id, edit } => crate::schedules::edit(watched, id, edit).await,
        Ask::SetScheduleEnabled { id, enabled } => {
            crate::schedules::enable(watched, id, enabled).await
        }
        Ask::RunSchedule { id } => crate::schedules::run_now(watched, id).await,
        Ask::DeleteSchedule { id } => crate::schedules::delete(watched, id).await,
        Ask::KeepResource {
            dir,
            target,
            label,
            note,
        } => crate::resources::keep(watched, &dir, &target, label, note).await,
        Ask::KeepMemo { dir, title, note } => {
            crate::resources::keep_memo(watched, &dir, &title, note).await
        }
        Ask::KeepScreenshot {
            dir,
            data,
            label,
            note,
        } => crate::resources::keep_screenshot(watched, &dir, &data, label, note).await,
        Ask::DescribeResource { id, label, note } => {
            crate::resources::describe(watched, id, label, note).await
        }
        Ask::DropResource { id } => crate::resources::drop(watched, id).await,
        Ask::CreateProject {
            id,
            name,
            description,
        } => crate::projects::create(watched, id, name, description)
            .await
            .map(|_| Answer::Done)
            .map_err(|error| error.message),
        Ask::EditProject {
            id,
            name,
            description,
        } => crate::projects::change(watched, id, move |store, id| {
            store.describe_project(id, Some(&name), Some(&description))
        })
        .await
        .map(|_| Answer::Done)
        .map_err(|error| error.message),
        Ask::AddProjectRepository {
            id,
            dir,
            alias,
            environment,
        } => crate::projects::add_repository(watched, id, &dir, alias, environment)
            .await
            .map(|_| Answer::Done)
            .map_err(|error| error.message),
        Ask::RemoveProjectRepository { id, alias } => {
            crate::projects::change(watched, id, move |store, id| {
                store.remove_project_repository(id, &alias)
            })
            .await
            .map(|_| Answer::Done)
            .map_err(|error| error.message)
        }
        Ask::ArchiveProject { id, archived } => {
            crate::projects::change(watched, id, move |store, id| {
                store.archive_project(id, archived)
            })
            .await
            .map(|_| Answer::Done)
            .map_err(|error| error.message)
        }
        Ask::CreateBot {
            id,
            project,
            name,
            description,
            role,
            profile,
            model,
            effort,
        } => crate::bots::create(
            watched,
            id,
            project,
            name,
            description,
            role,
            profile,
            model,
            effort,
        )
        .await
        .map(|_| Answer::Done)
        .map_err(|error| error.message),
        Ask::EditBot {
            id,
            name,
            description,
            role,
            profile,
            model,
            effort,
            was,
        } => crate::bots::edit(
            watched,
            id,
            tsumugi_protocol::BotBasics {
                name,
                description,
                role,
                profile,
                model,
                effort,
            },
            was,
        )
        .await
        .map(|_| Answer::Done)
        .map_err(|error| error.message),
        Ask::ReadBotChat { id } => crate::bots::has_chat(id)
            .await
            .map(|exists| Answer::BotHomeChat { exists })
            .map_err(|error| error.message),
        Ask::ReadBotDrawing { id } => crate::bots::drawing::read(id).await,
        Ask::DrawBotPicture {
            id,
            profile,
            hint,
            previous,
        } => crate::bots::drawing::start(id, profile, hint, previous).await,
        Ask::FinishBotDrawing { id, run, adopt } => {
            crate::bots::drawing::finish(watched, id, run, adopt).await
        }
        Ask::ReadBotPicture { hash } => crate::bots::picture(hash)
            .await
            .map(|url| Answer::Picture { url })
            .map_err(|error| error.message),
        Ask::SetBotPicture { id, data } => crate::bots::set_picture(watched, id, data)
            .await
            .map(|()| Answer::Done)
            .map_err(|error| error.message),
        Ask::SetBotConnector { id, connector, on } => {
            crate::bots::set_connector(watched, id, connector, on)
                .await
                .map(|_| Answer::Done)
                .map_err(|error| error.message)
        }
        Ask::SetBotMcpServer { id, server, on } => {
            crate::bots::set_mcp_server(watched, id, server, on)
                .await
                .map(|_| Answer::Done)
                .map_err(|error| error.message)
        }
        Ask::SetBotCrossProjectRead { id, on } => crate::bots::change(
            watched,
            id,
            crate::delegation::store::BotChange {
                cross_project_read: Some(on),
                ..Default::default()
            },
        )
        .await
        .map(|_| Answer::Done)
        .map_err(|error| error.message),
        Ask::SetTrigger { trigger } => crate::triggers::set(watched, trigger)
            .await
            .map(|()| Answer::Done)
            .map_err(|error| error.message),
        Ask::TidyBot { id, end_chat } => crate::bots::tidy::start(watched, id, None, end_chat)
            .await
            .map(|_| Answer::Done)
            .map_err(|error| error.message),
        Ask::SetBotTidy { id, on } => crate::bots::set_nightly_tidy(watched, id, on)
            .await
            .map(|()| Answer::Done)
            .map_err(|error| error.message),
        Ask::SetBotNewChat { id, on } => crate::bots::set_new_chat(id, on)
            .await
            .map(|()| Answer::Done)
            .map_err(|error| error.message),
        Ask::ReadBotConnectors { project, bot } => crate::bots::editor_bot(project, bot)
            .await
            .map(|found| Answer::BotConnectors {
                connectors: crate::connector_sign_in::read(
                    &crate::connectors::root(),
                    &tsumugi_program(),
                    &found,
                ),
            })
            .map_err(|error| error.message),
        Ask::ReadBotSlack { project, bot } => {
            crate::bots::slack::answer(watched, project, bot, None).await
        }
        Ask::ChangeBotSlack {
            project,
            bot,
            change,
        } => crate::bots::slack::answer(watched, project, bot, Some(change)).await,
        ask @ (Ask::SetBotConnectorClient { .. }
        | Ask::StartBotConnectorLogin { .. }
        | Ask::FinishBotConnectorLogin { .. }
        | Ask::SignOutBotConnector { .. }) => crate::connector_login::answer(ask).await,
        ask @ (Ask::ReadMcpServers
        | Ask::SaveMcpServers { .. }
        | Ask::SearchMcpRegistry { .. }
        | Ask::McpOAuth { .. }
        | Ask::ProbeMcpServer { .. }) => {
            let result = crate::mcp_servers::answer(ask).await;
            if matches!(result, Ok(Answer::McpServersSaved(_)))
                && let Err(error) = crate::projects::publish(watched).await
            {
                tracing::warn!(%error, "Could not refresh bot access after saving MCP servers");
            }
            result
        }
        Ask::DiscoverMcpServers => crate::mcp_servers::discovery::answer(watched).await,
        Ask::ReadBotTidy { id } => crate::bots::tidy_state(id)
            .await
            .map(|tidy| Answer::BotTidy { tidy })
            .map_err(|error| error.message),
        Ask::DeleteBot { id } => crate::bots::delete(watched, id)
            .await
            .map(|_| Answer::Done)
            .map_err(|error| error.message),
        Ask::OpenBotChat {
            id,
            fresh: true,
            force,
        } => match crate::bots::chat::new_chat(watched, id, None, force).await {
            Ok(NewChat::Opened(_)) => Ok(Answer::Done),
            Ok(NewChat::Reserved) => Ok(Answer::BotChatReserved),
            Ok(NewChat::Waits(what)) => Ok(Answer::BotChatWaits { what }),
            Err(error) if error.code == crate::delegation::Code::Unconfirmed => {
                Ok(Answer::Unconfirmed {
                    text: error.message,
                })
            }
            Err(error) => Err(error.message),
        },
        Ask::OpenBotChat { id, .. } => crate::bots::open_chat(watched, id, false, None)
            .await
            .map(|_| Answer::Done)
            .map_err(|error| error.message),
        Ask::EnterBotChat { project, bot } => crate::bots::enter_chat(watched, project, bot)
            .await
            .map_err(|error| error.message)
            .and_then(|chat| {
                let terminal = chat
                    .terminal
                    .ok_or("The Home Chat has no active terminal")?;
                Ok(Answer::BotChat {
                    session: sessions::hex(terminal),
                })
            }),
        Ask::ReadBotLatestReply { project, bot } => {
            crate::bots::latest_reply(watched, project, bot)
                .await
                .map(|read| Answer::BotLatestReply(Box::new(read)))
                .map_err(|error| error.message)
        }
        Ask::StartBotSideChat {
            session,
            text,
            images,
        } => crate::bots::side_chat(watched, &session, text, images).await,
        Ask::StartBotSideChatFromQueued { session, item } => {
            crate::queue::side_chat(watched, &session, item).await
        }
        Ask::PromptBot { project, bot, text } => {
            crate::bots::prompt_user(watched, project, bot, &text).await
        }
        Ask::SyncTask { id, on: true } => crate::syncs::start(watched, id)
            .await
            .map(|synced| match synced.iter().find_map(|s| s.error.clone()) {
                Some(error) => Answer::Failed { text: error },
                None => Answer::Done,
            })
            .map_err(|error| error.message),
        Ask::SyncTask { id, on: false } => crate::syncs::stop(watched, id)
            .await
            .map(|left| match left.is_empty() {
                true => Answer::Done,
                false => Answer::Failed {
                    text: left.join("; "),
                },
            })
            .map_err(|error| error.message),
        Ask::ReadObsidianVault => crate::obsidian_vault::read()
            .await
            .map(|vault| Answer::ObsidianVault { vault }),
        Ask::SetObsidianVault { edit } => crate::obsidian_vault::set(edit)
            .await
            .map(|vault| Answer::ObsidianVault { vault }),
        Ask::PathEntries { root, typed } => crate::completion::read(root, typed)
            .await
            .map(|entries| Answer::PathEntries { entries }),
        Ask::PastPreview { past } => Ok(Answer::PastPreview {
            preview: crate::watch::past_preview(*past).await,
        }),
        Ask::Apply { .. } | Ask::MutationStatus { .. } | Ask::MutationEpoch => {
            Err("mutation admission belongs to the work connection".into())
        }
        Ask::SubmitPrompt {
            session,
            agent,
            text,
            images,
            wait,
        } => crate::queue::submit(&session, agent, &text, &images, wait).await,
        Ask::HoldQueued { .. } | Ask::EditQueued { .. } | Ask::ReleaseQueued { .. } => {
            Err("Queue editing requires a live connection".into())
        }
        Ask::TakeQueued { session, item } => crate::queue::withdraw(&session, item),
        Ask::SendQueuedNow { session, agent } => send_queued_now(&session, agent).await,
        Ask::AnswerQuestion {
            session,
            agent,
            wait,
            answer,
        } => question::answer_question(&session, agent, wait, &answer).await,
        Ask::AnswerQuestions {
            session,
            wait,
            replies,
            ..
        } if tsumugi_protocol::HeldStart::is_id(&session) => {
            let root = crate::delegation::app::root();
            crate::usage_guard::answer(watched, &root, &session, wait, &replies)
                .await
                .map(|()| Answer::Done)
                .map_err(|error| error.message)
        }
        Ask::AnswerQuestions {
            session,
            agent,
            wait,
            replies,
        } => question::answer_questions(&session, agent, wait, &replies).await,
        Ask::AnswerSecrets {
            session,
            wait,
            values,
        } => question::answer_secrets(session, wait, values).await,
        Ask::AnswerPermission {
            session,
            agent,
            wait,
            request,
            answer,
        } => permission::answer_permission(&session, agent, wait, request, answer).await,
        Ask::InterruptSession { session } => console::interrupt_session(&session).await,
        Ask::ReadSessionScreen { session } => console::read_screen(&session).await,
        Ask::SendSessionText {
            session,
            text,
            submit,
        } => console::send_text(console::Target::Session(&session), text, submit).await,
        Ask::SendSessionKeys { session, keys } => {
            console::send_keys(console::Target::Session(&session), &keys).await
        }
        Ask::ReadTerminalScreen { id } => console::read_terminal(id).await,
        Ask::SendTerminalKeys { id, keys } => {
            console::send_keys(console::Target::Terminal(id), &keys).await
        }
        Ask::SendTerminalText { id, text, submit } => {
            console::send_text(console::Target::Terminal(id), text, submit).await
        }
        Ask::StartSession(start) => start_session(watched, *start).await,
        Ask::ReadPullRequestComments { pull } => {
            crate::pull_request_comments::read(watched, pull).await
        }
        Ask::SendPullRequestComments { pull, entries } => {
            crate::pull_request_comments::send(watched, pull, entries).await
        }
        Ask::RefreshPullRequestComments { project, bot, pull } => {
            crate::pull_request_comments::refresh_hint(watched, project, bot, pull).await
        }
        Ask::ReadTerminalForeground { id } => Ok(Answer::TerminalForeground {
            name: daemon::daemon().foreground(id).await.unwrap_or_default(),
        }),
        Ask::SetTerminalFloating { id, floating } => {
            return crate::jobs::move_shell(watched, id, floating).await;
        }
        Ask::StartTerminal(start) => start_terminal(watched, *start, false).await,
        Ask::TerminalHost => terminal_host::judged(judged.subscribe())
            .await
            .map(|standing| Answer::TerminalHost { standing }),
        Ask::RestartTerminalHost => {
            let restarted = terminal_host::restart(judged).await;
            watched.relist();
            restarted.map(|standing| Answer::TerminalHost { standing })
        }
        Ask::KeepImage { mime, data } => keep_image(&mime, &data),
        Ask::KeepImageFile { path } => blocking(move || keep_image_file(&path)).await,
        Ask::KeepAttachment { mime, data } => {
            blocking(move || crate::attachments::keep(&mime, &data)).await
        }
        Ask::KeepAttachmentFile { path } => {
            blocking(move || crate::attachments::keep_file(&path)).await
        }
        Ask::KeepFile {
            name,
            data,
            persist,
        } => {
            blocking(move || {
                if persist {
                    crate::attachments::keep_bytes(&name, &data)
                } else {
                    keep_file(&name, &data)
                }
            })
            .await
        }
        Ask::MakeEntry { path, dir } => {
            let made = blocking(move || crate::making::make(&path, dir)).await;
            // The listing shows what was made without waiting on the disk's watch.
            watched.read_again();
            made.map(|()| Answer::Done)
        }
        Ask::PullWorktree { repository, number } => {
            tsumugi_vcs::github::pull_worktree(&repository, number)
                .await
                .map(|path| Answer::Worktree { path })
        }
        Ask::WorktreeStarts { repository } => tsumugi_vcs::worktree::starts(&repository)
            .await
            .map(|starts| Answer::WorktreeStarts { starts }),
        Ask::CreateWorktree { repository, new } => {
            let made = crate::worktrees::make(&repository, &new).await;
            watched.read_again();
            made.map(|path| Answer::Worktree { path })
        }
        Ask::SetupWorktree {
            repository,
            worktree,
            choice,
        } => {
            let settings = settings::current();
            let done = crate::worktree_setup::set_up(
                &daemon::daemon(),
                &settings,
                &repository,
                &worktree,
                choice,
                true,
            )
            .await;
            // The listing shows what was given without waiting on the disk's watch.
            watched.read_again();
            done.map(|setup| Answer::WorktreeSetup { setup })
        }
        Ask::Sleep { ids } => {
            let slept = crate::hibernation::sleep_now(&ids).await;
            watched.relist();
            slept.map(|(count, left)| Answer::Slept { count, left })
        }
        Ask::CleanupEntries { repository } => {
            // GitHub's word on each branch is asked only where it can be
            // had; without it the entries are listed all the same.
            let pulls = match tsumugi_vcs::github::remote(&repository).await {
                Some(remote) if tsumugi_vcs::github::installed().await => {
                    tsumugi_vcs::github::pull_refs_of(&repository, &remote.slug)
                        .await
                        .unwrap_or_default()
                }
                _ => Vec::new(),
            };
            crate::cleanup::entries(&repository, &crate::gate::folder(), &pulls)
                .await
                .map(|entries| Answer::CleanupEntries { entries })
        }
        Ask::SetWorktreePinned { path, pinned } => tsumugi_vcs::worktree::set_pinned(&path, pinned)
            .await
            .map(|()| Answer::Done),
        Ask::WorktreeStanding { path } => tsumugi_vcs::worktree::standing(&path)
            .await
            .map(|standing| Answer::WorktreeStanding { standing }),
        Ask::DeleteWorktree {
            path,
            force,
            branch,
        } => {
            let removed = tsumugi_vcs::worktree::delete(&path, force, branch).await;
            watched.relist();
            watched.read_again();
            removed.map(|removed| Answer::WorktreeRemoved { removed })
        }
        Ask::MergeStanding { path } => crate::integrate::standing(&path)
            .await
            .map(|standing| Answer::MergeStanding { standing }),
        Ask::MergeWorktree {
            path,
            changes,
            message,
            close_issue,
        } => {
            let merged =
                crate::integrate::merge(&path, changes, message.as_deref(), close_issue).await;
            if matches!(&merged, Ok(tsumugi_model::Merged::Done { .. })) {
                // The merge marks the worktree completed.
                let _ = crate::checkpoints::publish(watched).await;
            }
            if matches!(
                &merged,
                Ok(tsumugi_model::Merged::Done {
                    closed: Some(_),
                    ..
                })
            ) {
                // The windows show the issue closed without waiting for the next pass.
                let _ = crate::local_issues::publish(watched).await;
            }
            watched.relist();
            watched.read_again();
            merged.map(|merged| Answer::Merged { merged })
        }
        Ask::ResolveMerge { path } => {
            let resolved = crate::integrate::resolve(Some(watched), &path).await;
            watched.read_again();
            resolved.map(|text| Answer::Told { text })
        }
        Ask::SwitchBranch { worktree, to } => {
            let busy = {
                let host = watched.host();
                working_in(host.work().tree().sessions(), &worktree).map(|s| s.name.clone())
            };
            let switched = match busy {
                Some(name) => Err(format!(
                    "{name} is working in this worktree; switch once it is done"
                )),
                None => tsumugi_vcs::branch::switch(&worktree, &to).await,
            };
            watched.read_again();
            switched.map(|()| Answer::Done)
        }
        Ask::Git { worktree, op } => {
            let made = git_op(&worktree, op).await;
            // The listing shows what was made without waiting on the disk's watch.
            watched.read_again();
            made.map_err(|e| e.to_string())
        }
        Ask::GitHubThread {
            repository,
            listing,
            number,
        } => {
            let started = std::time::Instant::now();
            let read = tsumugi_vcs::github::thread(&repository, listing, number).await;
            if listing == tsumugi_model::github::Listing::Pulls {
                watched.read_pull_thread(&repository, number, read.as_ref().ok(), started);
            }
            read.map(|thread| Answer::Thread {
                thread: Box::new(thread),
            })
        }
        Ask::GitHubFixContext {
            repository,
            number,
            checks,
        } => tsumugi_vcs::github::fix_context(&repository, number, checks)
            .await
            .map(|context| Answer::FixContext { context }),
        Ask::GitHubCheckLog { repository, job } => Ok(Answer::CheckLog {
            log: tsumugi_vcs::github::job_log(&repository, job).await,
        }),
        Ask::GitHubWrite {
            repository,
            listing,
            number,
            write,
        } => {
            use tsumugi_model::github::Write;
            let told = tsumugi_vcs::github::write(&repository, listing, number, &write).await;
            if told.is_ok()
                && matches!(
                    write,
                    Write::Draft { .. }
                        | Write::Reviewers { .. }
                        | Write::Review { .. }
                        | Write::Close { .. }
                        | Write::Merge { .. }
                )
            {
                watched.pull_changed(&repository, number);
            }
            told.map(|text| Answer::Told { text })
        }
        Ask::GenerateText {
            worktree,
            action,
            profile,
            args,
            template,
        } => crate::generate::generate(worktree, action, profile, args, template).await,
        Ask::RefineVoiceInput {
            session,
            raw_text,
            existing_text,
        } => crate::voice_input::refine(watched, &session, &raw_text, &existing_text).await,
        Ask::ReadMobileReview {
            session,
            read,
            range,
        } => crate::review_mobile::read(watched, &session, read, range).await,
        Ask::StartMobileReviewGuide {
            session,
            scope,
            range,
        } => crate::review_mobile::start_guide(watched, &session, scope, range).await,
        Ask::SendMobileReview {
            session,
            scope,
            preview,
            range,
        } => crate::review_mobile::send(watched, &session, scope, &preview, range).await,
        Ask::GenerateReviewGuide {
            worktree,
            rev,
            profile,
            args,
            template,
        } => crate::generate::review_guide(worktree, rev, profile, args, template).await,
        Ask::SaveSettings { text } => save_settings(text),
        Ask::SaveSettingsChecked { text, expected } => save_settings_checked(text, expected),
        Ask::SaveKeys { text } => save_keys(&text),
        Ask::Drafts => {
            let dir = crate::paths::instance_state();
            blocking(move || crate::drafts::load(&dir))
                .await
                .map(|drafts| Answer::Drafts(Box::new(drafts)))
        }
        Ask::KeepDrafts(changes) => {
            let dir = crate::paths::instance_state();
            blocking(move || crate::drafts::change(&dir, *changes))
                .await
                .map(|()| Answer::Done)
        }
        Ask::Review { worktree } => {
            let (dir, kept) = (crate::paths::instance_state(), worktree.clone());
            match blocking(move || crate::review_comments::load(&dir, &kept)).await {
                Ok(comments) => Ok(Answer::Review {
                    comments: crate::review_comments::judge(&worktree, comments).await,
                }),
                Err(text) => Err(text),
            }
        }
        Ask::Readiness { worktree } => {
            Ok(Answer::Readiness(readiness::read(watched, worktree).await))
        }
        Ask::LineThreads { worktree } => tsumugi_vcs::github::line_threads(&worktree)
            .await
            .map(|threads| Answer::LineThreads { threads }),
        Ask::Viewed { worktree } => {
            let dir = crate::paths::instance_state();
            blocking(move || crate::viewed_files::load(&dir, &worktree))
                .await
                .map(|marks| Answer::Viewed { marks })
        }
        Ask::ReviewGuide { worktree, rev } => {
            match crate::review_guides::current(worktree.clone(), rev).await {
                Ok(Some(guide)) => Ok(Answer::ReviewGuide {
                    guide: Some(Box::new(
                        crate::review_guides::judge(&worktree, guide).await,
                    )),
                }),
                Ok(None) => Ok(Answer::ReviewGuide { guide: None }),
                Err(text) => Err(text),
            }
        }
        Ask::KeepReviewGuide {
            worktree,
            rev,
            draft,
        } => crate::review_guides::keep_draft(worktree, rev, *draft).await,
        Ask::DeleteReviewGuide { worktree, rev } => {
            let dir = crate::paths::instance_state();
            blocking(move || crate::review_guides::delete(&dir, &worktree, &rev))
                .await
                .map(|()| Answer::ReviewGuide { guide: None })
        }
        Ask::Written { worktree } => {
            let dir = crate::paths::instance_state();
            blocking(move || {
                crate::written_lines::load(&dir, &worktree, |path| {
                    std::fs::read(worktree.join(path)).ok()
                })
            })
            .await
            .map(|files| Answer::Written { files })
        }
        Ask::MarkViewed {
            worktree,
            mark,
            viewed,
        } => {
            let dir = crate::paths::instance_state();
            blocking(move || crate::viewed_files::set(&dir, &worktree, mark, viewed))
                .await
                .map(|marks| Answer::Viewed { marks })
        }
        Ask::ReadReviewResume { scope } => {
            crate::review_resume::read_resume(&crate::paths::instance_state(), &scope).await
        }
        Ask::MoveReviewPosition {
            scope,
            guide,
            based_on,
            position,
        } => {
            crate::review_resume::move_position(
                &crate::paths::instance_state(),
                &scope,
                guide,
                based_on,
                position,
            )
            .await
        }
        Ask::ReadReviewSince { scope } => {
            crate::review_resume::read_since(&crate::paths::instance_state(), &scope).await
        }
        Ask::ConfirmReviewPoint { scope, token } => {
            crate::review_resume::confirm(
                &crate::paths::instance_state(),
                &scope,
                &token,
                tsumugi_model::time::now_ms(),
                crate::review_since::CAPS,
            )
            .await
        }
        Ask::ReadReviewCommentHistory { scope } => {
            crate::review_resume::comment_history(&crate::paths::instance_state(), &scope).await
        }
        Ask::ChangeReview { worktree, change } => {
            let dir = crate::paths::instance_state();
            match crate::review_resume::change_review(&dir, worktree.clone(), *change).await {
                Ok(comments) => Ok(Answer::Review {
                    comments: crate::review_comments::judge(&worktree, comments).await,
                }),
                Err(text) => Err(text),
            }
        }
        Ask::ConsumeDraft { key, text, images } => {
            let dir = crate::paths::instance_state();
            blocking(move || crate::drafts::consume(&dir, &key, &text, &images))
                .await
                .map(|cleared| Answer::DraftConsumed { cleared })
        }
        Ask::ViewerChunk {
            entry,
            relative,
            offset,
        } => {
            blocking(move || {
                viewer::read(&entry, &relative, offset)
                    .ok_or_else(|| "Viewer file unavailable".into())
            })
            .await
        }
        Ask::Picture { path, whole } => Ok(picture(path, whole).await),
        Ask::DiffPicture {
            worktree,
            rev,
            path,
        } => Ok(diff_picture(&worktree, rev.as_deref(), path).await),
        Ask::DiffFile {
            worktree,
            rev,
            path,
        } => {
            let bytes =
                tsumugi_vcs::file_version(&worktree, rev.as_deref(), &path, DIFF_FILE_BYTES).await;
            Ok(Answer::DiffFile {
                text: bytes.and_then(|bytes| String::from_utf8(bytes).ok()),
            })
        }
        Ask::Compare { worktree, from, to } => {
            let id = |rev: String| {
                let worktree = worktree.clone();
                async move {
                    tsumugi_vcs::git::commit_id(&worktree, rev.trim())
                        .await
                        .map_err(|e| e.to_string())
                }
            };
            match (id(from).await, id(to).await) {
                (Ok(from), Ok(to)) => Ok(Answer::Compared { from, to }),
                (Err(text), _) | (_, Err(text)) => Err(text),
            }
        }
        Ask::Run { args, cwd, input } => Ok(match args.split_first() {
            Some((command, rest)) if command == "project" => {
                crate::project_cli::run(watched, rest, &cwd)
                    .await
                    .answer(crate::remote::active())
            }
            Some((command, rest)) if command == "bot" => crate::bot_cli::run(watched, rest, input)
                .await
                .answer(crate::remote::active()),
            Some((command, rest)) if command == "issue" => {
                crate::issue_cli::run(watched, rest, &cwd, input)
                    .await
                    .answer(crate::remote::active())
            }
            Some((command, rest)) if command == "worktree" => {
                if matches!(rest.first().map(String::as_str), Some("set" | "show")) {
                    crate::checkpoints::run(watched, rest, &cwd)
                        .await
                        .answer(crate::remote::active())
                } else {
                    crate::worktree_cli::run(watched, rest, &cwd)
                        .await
                        .answer(crate::remote::active())
                }
            }
            Some((command, rest)) if command == "schedule" => {
                crate::schedule_cli::run(watched, rest, &cwd, input)
                    .await
                    .answer(crate::remote::active())
            }
            Some((command, rest)) if command == "gate" || command == "cleanup" => {
                crate::gate_cli::run(watched, command, rest, &cwd)
                    .await
                    .answer(crate::remote::active())
            }
            _ => run(Some(watched), &args, &cwd, input).await,
        }),
        Ask::PhoneLogin(_) => Err("phone login requires a paired connection".into()),
        Ask::LoginStanding { profile, after } => {
            if let Some(terminal) = after {
                ended(terminal).await;
            }
            login_standing(&profile).await
        }
        ask @ (Ask::ListSkills
        | Ask::PreviewSkill { .. }
        | Ask::ChangeShippedSkills { .. }
        | Ask::SearchSkills { .. }
        | Ask::CheckSkillUpdate { .. }
        | Ask::ResolveExternalSkill { .. }
        | Ask::InstallExternalSkill { .. }
        | Ask::DeleteSkill { .. }) => skills::answer(ask).await,
        Ask::UsageProfiles => usage_profiles().await,
        Ask::OpenLogin {
            profile,
            cols,
            rows,
        } => open_login(watched, &profile, cols, rows).await,
        Ask::DeleteLogin { profile } => delete_login(&profile).await,
        Ask::Clone { typed, cols, rows } => clone(watched, &typed, cols, rows).await,
        Ask::Cloned { path, after } => cloned(&path, after).await,
        Ask::BringBack { ids } => {
            let outcomes = crate::restore::bring_back(ids).await;
            watched.relist();
            outcomes.map(|outcomes| Answer::BroughtBack { outcomes })
        }
        Ask::LetGo { ids } => {
            let gone = crate::restore::let_go(ids).await;
            watched.relist();
            gone.map(|()| Answer::Done)
        }
    };
    answered.unwrap_or_else(|text| Answer::Failed { text })
}

/// What `work` gives, run on a blocking thread; a thread that failed to give
/// it fails with its text.
pub(crate) async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    crate::environment::spawn_blocking(work)
        .await
        .map_err(|e| e.to_string())
        .and_then(|done| done)
}

/// An agent's session working in the worktree at `worktree`, whose files a
/// switch of its branch would change under it.
fn working_in<'a>(
    sessions: &'a [tsumugi_model::Session],
    worktree: &std::path::Path,
) -> Option<&'a tsumugi_model::Session> {
    sessions
        .iter()
        .find(|s| s.state == tsumugi_model::State::Working && s.cwd.starts_with(worktree))
}

pub(crate) async fn submit_prompt(
    session: &str,
    agent: tsumugi_model::Agent,
    text: &str,
    images: &[PathBuf],
    wait: Option<u64>,
    external: bool,
) -> Result<Answer, String> {
    submit_checked_prompt(session, agent, text, images, wait, external, false, None).await
}

/// [`submit_prompt`], only while the screen shows the agent at its prompt.
pub(crate) async fn submit_at_prompt(
    session: &str,
    agent: tsumugi_model::Agent,
    text: &str,
    images: &[PathBuf],
) -> Result<Answer, String> {
    submit_checked_prompt(session, agent, text, images, None, false, true, None).await
}

pub(crate) async fn submit_feedback_prompt(
    session: &str,
    agent: tsumugi_model::Agent,
    text: &str,
    worktree: &std::path::Path,
) -> Result<Answer, String> {
    submit_checked_prompt(session, agent, text, &[], None, true, true, Some(worktree)).await
}

#[expect(clippy::too_many_arguments)]
async fn submit_checked_prompt(
    session: &str,
    agent: tsumugi_model::Agent,
    text: &str,
    images: &[PathBuf],
    wait: Option<u64>,
    external: bool,
    at_prompt: bool,
    worktree: Option<&std::path::Path>,
) -> Result<Answer, String> {
    let id = sessions::id_of(session).ok_or("invalid session ID")?;
    let daemon = daemon::daemon();
    let listed = daemon.sessions().await.map_err(|e| e.to_string())?;
    let actual = sessions::agents(&listed)
        .find(|s| s.id == session)
        .ok_or("the prompt's session no longer exists")?;
    if actual.agent != agent {
        return Err("the prompt's agent does not match the session".into());
    }
    if let Some(worktree) = worktree
        && (!crate::pull_request_comments::destination::writable(&actual)
            || !tsumugi_vcs::inspect(&actual.cwd)
                .await
                .is_some_and(|git| git.path == worktree))
    {
        return Err("the feedback session no longer works in the pull request's worktree".into());
    }
    if worktree.is_some() && crate::replies::holds_for_feedback(&actual).await {
        return Err("the feedback session is waiting for the user's reply".into());
    }
    let screen = daemon.visible(id).await.map_err(|e| e.to_string())?;
    check_prompt(agent, &actual.state, &screen, external)?;
    if at_prompt
        && !tsumugi_agents::adapter(agent)
            .screen_state(&screen)
            .as_ref()
            .is_some_and(crate::bots::accepts_external_prompt)
    {
        return Err("the prompt must wait for the agent's idle prompt".into());
    }
    let composed = crate::compose::compose(0, agent, text, images);
    if composed.image_missing {
        return Err("a prompt attachment is missing on the work machine".into());
    }
    // Taken before it is typed, so a second prompt for the same wait is
    // refused however soon it follows; one that names none answers it too.
    match wait {
        Some(wait) if !crate::waits::take(session, wait) => {
            return Err("the session no longer waits for this answer".into());
        }
        Some(_) => {}
        None => crate::waits::answered(session),
    }
    // A phone sends a prompt as soon as its images are kept, and Claude Code
    // reads each one after it is pasted: the words and Enter follow only once
    // it shows it took the image in, or the image would join the next prompt.
    let (pastes, rest) =
        crate::compose::image_pastes(agent, composed.shell, images, &composed.typing);
    let mut taken = compose::newest_image_number(&screen);
    for paste in pastes {
        if let Err(text) = type_prompt(id, paste).await {
            return Ok(Answer::Unconfirmed { text });
        }
        let shown = compose::wait_for_chip(
            || async { daemon.visible(id).await.unwrap_or_default() },
            taken,
            compose::CHIP_WAIT,
        )
        .await;
        taken = shown.or(taken);
    }
    match type_prompt(id, rest).await {
        Ok(()) => Ok(Answer::Done),
        Err(text) => Ok(Answer::Unconfirmed { text }),
    }
}

/// Send every message in `session`'s queue: with the shortcut Claude Code
/// shows, or from the host's queue for another agent.
async fn send_queued_now(session: &str, agent: tsumugi_model::Agent) -> Result<Answer, String> {
    use compose::QueueSendNow;
    use tsumugi_term::{Input, Key};

    if agent != tsumugi_model::Agent::Claude {
        return crate::queue::send_now(session, agent).await;
    }
    let id = sessions::id_of(session).ok_or("invalid session ID")?;
    let daemon = daemon::daemon();
    let listed = daemon.sessions().await.map_err(|e| e.to_string())?;
    let actual = sessions::agents(&listed)
        .find(|s| s.id == session)
        .ok_or("the session no longer exists")?;
    if actual.agent != agent {
        return Err("the session's agent does not match".into());
    }
    let screen = daemon.visible(id).await.map_err(|e| e.to_string())?;
    let mut send = compose::queue_send_now(&screen);
    if send == QueueSendNow::ScrolledUp {
        daemon
            .input(id, &[Input::Key(Key::new("End").ctrl())])
            .await
            .map_err(|e| format!("could not show Claude Code's queue: {e}"))?;
        // The input fence confirms the key reached the terminal, so give
        // Claude Code time to redraw the queue before looking for its shortcut.
        for _ in 0..6 {
            let screen = daemon.visible(id).await.map_err(|e| e.to_string())?;
            send = compose::queue_send_now(&screen);
            if matches!(send, QueueSendNow::Keys(_) | QueueSendNow::Unavailable(_)) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
    let keys = match send {
        QueueSendNow::Keys(keys) => keys,
        QueueSendNow::Unavailable(reason) => return Err(reason.into()),
        QueueSendNow::ScrolledUp | QueueSendNow::Hidden => {
            // The phone lists what Claude Code last wrote to its transcript.
            // A missing shortcut alone does not say the queue was taken in.
            let reason = match crate::watch::conversation::still_has_queued(&actual).await {
                Some(false) => "no message waits in the queue any more",
                _ => "Claude Code's Send now shortcut is not visible",
            };
            return Err(reason.into());
        }
    };
    match daemon.input(id, &keys).await {
        Ok(()) => Ok(Answer::Done),
        Err(error) => Ok(Answer::Unconfirmed {
            text: error.to_string(),
        }),
    }
}

fn check_prompt(
    agent: tsumugi_model::Agent,
    reported: &tsumugi_model::State,
    screen: &[String],
    external: bool,
) -> Result<(), &'static str> {
    use tsumugi_model::State;
    let adapter = tsumugi_agents::adapter(agent);
    let seen = adapter.screen_state(screen);
    // Before the agent reports a state, the screen can already show its input.
    let state = if *reported == State::Starting {
        seen.as_ref().unwrap_or(reported)
    } else {
        reported
    };
    if external && !crate::bots::accepts_external_prompt(state) {
        return Err("the Home Chat is no longer ready for an external message");
    }
    if matches!(reported, State::Waiting(_))
        || adapter.dialog_open(screen)
        || seen.as_ref().is_some_and(State::takes_every_key)
        || (*reported == State::Starting && seen.is_none())
    {
        return Err("answer the session at a window before sending a prompt");
    }
    Ok(())
}

fn failed_spawn(error: tsumugi_term::Error, context: &str) -> Result<Answer, String> {
    let text = format!("{context}: {error}");
    if crate::remote::active() && spawn_may_have_happened(&error) {
        Ok(Answer::Unconfirmed { text })
    } else {
        Err(text)
    }
}

pub(crate) async fn type_prompt(
    id: u128,
    steps: &[tsumugi_protocol::Typing],
) -> Result<(), String> {
    let input = crate::compose::inputs(steps);
    daemon::daemon()
        .input(id, &input)
        .await
        .map_err(|e| e.to_string())
}

/// The command `tsumugi <args>` run as in `cwd` with `input` on its standard
/// input: what it wrote, and its exit status.
async fn run(
    watched: Option<&Watched>,
    args: &[String],
    cwd: &std::path::Path,
    input: Option<String>,
) -> Answer {
    let output = match args.split_first() {
        Some((command, rest)) if command == "session" => {
            crate::start::run(watched, rest, cwd, input).await
        }
        Some((command, rest)) if command == "ports" => crate::ports::run(rest, cwd).await,
        Some((command, rest)) if command == "terminal" => {
            return crate::terminals::run(watched, rest, cwd).await;
        }
        _ => crate::command::Output {
            wrote: Err(format!("the work host runs no command {args:?}")),
            code: 2,
            effects_possible: false,
        },
    };
    output.answer(crate::remote::active())
}

/// The path of `place`, which has to be on this host's own machine: no
/// other host can be reached yet.
fn here(place: HostPath) -> Result<PathBuf, String> {
    match place.on_local() {
        Some(path) => Ok(path.to_path_buf()),
        None => Err(format!(
            "{} is on {}, which cannot be reached",
            place.path.display(),
            place.host.0
        )),
    }
}

/// Start the session `start` asks for, held, as the delegation store records
/// it: a draft's in the scratch folder, made if need be, when it is there.
async fn start_session(watched: &Watched, mut start: SessionStart) -> Result<Answer, String> {
    let Some(claim) = start.pull_request_comments_draft.take() else {
        return start_session_inner(watched, start, false).await;
    };
    if start.resume.is_some() || start.prompt.trim().is_empty() {
        return Err("A pull request draft requires a new session and a prompt".into());
    }
    let cwd = here(start.cwd.clone())?;
    crate::pull_request_comments::start_from_draft(
        watched,
        claim,
        cwd,
        start_session_inner(watched, start, true),
    )
    .await
}

async fn start_session_inner(
    watched: &Watched,
    mut start: SessionStart,
    feedback_draft: bool,
) -> Result<Answer, String> {
    let settings = settings::current();
    if let Some(name) = &start.preset {
        if start.profile.is_some() || start.model.is_some() || start.resume.is_some() {
            return Err("Choose a preset or a direct launch".into());
        }
        let p = crate::start::resolve_preset(watched, &settings, name, start.effort.take()).await?;
        start.profile = p.profile.clone();
        start.agent = crate::programs::starting(&settings, None, start.profile.as_ref())?.agent();
        start.model = (!p.model.is_empty()).then_some(p.model.clone());
        start.effort = (!p.effort.is_empty()).then_some(p.effort.clone());
        start.prompt = p.instructions(&start.prompt);
    }
    let verb = if start.resume.is_some() && start.fork {
        "fork"
    } else if start.resume.is_some() {
        "resume"
    } else {
        "start"
    };
    let name = start.name;
    let at = here(start.cwd).map_err(|e| format!("cannot {verb} {name}: {e}"))?;
    let cwd = if start.draft {
        let root = settings::scratch_folder(&settings, &crate::paths::home());
        scratch::start_dir(&at, &root)
            .map_err(|e| format!("cannot make the scratch folder for {name}: {e}"))?
    } else {
        at
    };
    let request = StartRequest {
        agent: start.agent,
        profile: start.profile,
        name: name.clone(),
        name_given: start.name_given,
        cwd,
        model: start.model,
        effort: start.effort,
        permissions: start.permissions,
        prompt: start.prompt,
        images: start.images,
        resume: start.resume,
        fork: start.fork,
        home: start.home,
        env: daemon::agent_env(),
        started_ms: now_ms(),
        ..Default::default()
    };
    let resumed = verb != "start";
    let (resolved, recorded) = delegation::prepare(
        &delegation::root(),
        &settings,
        request,
        None,
        &tsumugi_program(),
        None,
    )
    .await
    .map_err(|e| {
        if resumed {
            format!("cannot {verb} {name}: {e}")
        } else {
            e
        }
    })?;
    let mut spawn = resolved.spawn;
    (spawn.cols, spawn.rows) = size(start.cols, start.rows);
    let terminal_host = daemon::daemon();
    let id = match terminal_host.spawn_held(spawn).await {
        Ok(id) => id,
        Err(e) => {
            if (feedback_draft || crate::remote::active()) && spawn_may_have_happened(&e) {
                return Ok(Answer::Unconfirmed {
                    text: format!("cannot confirm starting {name}: {e}"),
                });
            }
            recorded.failed().await;
            return Err(format!("cannot {verb} {name}: {e}"));
        }
    };
    if let Err(e) = recorded.attach(&terminal_host, id).await {
        let ended = terminal_host.end(id).await;
        if crate::remote::active() || feedback_draft && ended.is_err() {
            return Ok(Answer::Unconfirmed {
                text: format!("cannot confirm starting {name}: {e}"),
            });
        }
        return Err(format!("cannot {verb} {name}: {e}"));
    }
    held::hold(id).await;
    watched.relist();
    Ok(Answer::Session {
        id: sessions::hex(id),
    })
}

/// Only the work machine knows whether the pane's folder is still there.
fn terminal_dir(
    start: &TerminalStart,
    settings: &settings::Settings,
    home: &std::path::Path,
) -> Result<PathBuf, String> {
    if start.floating {
        if settings.floating_terminal.follow_cwd
            && let Some(path) = start.cwd.on_local()
            && !path.as_os_str().is_empty()
            && path.is_dir()
        {
            return Ok(path.to_owned());
        }
        return Ok(settings.floating_dir(home));
    }
    here(start.cwd.clone())
}

// The remote journal admits one mutation at a time. Keep every start in
// that mutation, and join in layout order regardless of completion order.
async fn start_layout(
    watched: &Watched,
    dir: PathBuf,
    panes: Vec<tsumugi_model::TemplatePane>,
    cols: u16,
    rows: u16,
) -> Result<Answer, String> {
    if !(1..=16).contains(&panes.len()) {
        return Err("A layout needs one to sixteen panes".into());
    }
    let mut tasks = Vec::new();
    for pane in panes {
        let (watched, dir) = (watched.clone(), dir.clone());
        tasks.push(crate::environment::spawn(async move {
            let (cwd, file) = crate::layout_templates::paths(&dir, &pane)?;
            let start = TerminalStart {
                name: pane
                    .name
                    .unwrap_or_else(|| tsumugi_model::base_name(pane.program, &[])),
                cwd: HostPath::local(cwd),
                program: pane.program,
                script: pane.script,
                file,
                cols,
                rows,
                ..Default::default()
            };
            match start_terminal(&watched, start, pane.name_given).await? {
                Answer::Terminal { terminal } => Ok(tsumugi_protocol::LayoutTerminal(terminal)),
                Answer::Unconfirmed { text } | Answer::Failed { text } => Err(text),
                _ => Err("Terminal startup unconfirmed".into()),
            }
        }));
    }
    let mut results = Vec::new();
    for task in tasks {
        results.push(task.await.unwrap_or_else(|e| Err(e.to_string())));
    }
    Ok(Answer::LayoutStarted { results })
}

/// Start the shell, Neovim or command `start` asks for, held, and list it at
/// once.
async fn start_terminal(
    watched: &Watched,
    start: TerminalStart,
    name_given: bool,
) -> Result<Answer, String> {
    let settings = settings::current();
    let cwd = terminal_dir(&start, &settings, &crate::paths::home())
        .map_err(|e| format!("cannot open {}: {e}", start.name))?;
    let mut resolved = crate::execution::resolve_terminal(
        &settings,
        TerminalStartRequest {
            name_given,
            name: start.name,
            cwd,
            program: start.program,
            floating: start.floating,
            // Not `agent_env`: a shell or Neovim keeps the user's own editor.
            env: daemon::terminal_env(),
            file: start.file,
            diff: start.diff,
            line: start.line,
            command: start
                .script
                .map(|script| {
                    tsumugi_model::shell_line(
                        &settings.shell.program(&programs::login_shell()),
                        &script,
                    )
                })
                .unwrap_or_default(),
            opener: None,
            show: false,
            restored_from: None,
        },
        &programs::login_shell(),
    );
    crate::execution::prepare_terminal(&resolved.terminal)?;
    (resolved.spawn.cols, resolved.spawn.rows) = size(start.cols, start.rows);
    let id = match daemon::daemon().spawn_held(resolved.spawn).await {
        Ok(id) => id,
        Err(error) => return failed_spawn(error, "cannot start the terminal"),
    };
    held::hold(id).await;
    resolved.terminal.id = id;
    keep_terminal(&resolved.terminal).await;
    watched.terminal_opened(resolved.terminal.clone());
    Ok(Answer::Terminal {
        terminal: resolved.terminal,
    })
}

pub(crate) async fn keep_terminal(terminal: &tsumugi_model::TerminalSession) {
    // A command is not run again unasked, so only a shell or a Neovim is
    // kept to be opened again after the terminal host goes.
    if terminal.program != TerminalProgram::Command {
        let record = terminal.clone();
        let generation = daemon::daemon().generation();
        let kept = delegation::with_store(&delegation::root(), move |store| {
            store.open_terminal(&record, generation, now_ms())
        })
        .await;
        if let Err(e) = kept {
            tracing::warn!(
                terminal = %terminal.name,
                error = %e,
                "cannot keep a terminal to open again"
            );
        }
    }
}

/// Once the terminal `id` has ended: its program exited, or it is gone; or
/// once a login left open has been waited for long enough. The terminal
/// host tells no one when a program exits, so it is looked at until then.
async fn ended(id: u128) {
    const LONGEST: std::time::Duration = std::time::Duration::from_secs(30 * 60);
    let until = tokio::time::Instant::now() + LONGEST;
    while tokio::time::Instant::now() < until {
        let gone = match daemon::daemon().sessions().await {
            Ok(sessions) => !sessions.iter().any(|s| s.id == id && !s.exited),
            Err(_) => true,
        };
        if gone {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    }
}

fn size(cols: u16, rows: u16) -> (u16, u16) {
    (
        if cols == 0 { COLS } else { cols },
        if rows == 0 { ROWS } else { rows },
    )
}

/// Keep a pasted image where the prompt's images are kept, dropping those
/// kept too long.
fn keep_image(mime: &str, data: &str) -> Result<Answer, String> {
    let dir = pasted::dir();
    let now = std::time::SystemTime::now();
    pasted::prune(&dir, now);
    pasted::save(&dir, mime, data, now)
        .map(|path| Answer::Kept { path })
        .map_err(|e| e.to_string())
}

/// Keep a file of any kind where the prompt's images are kept, dropping
/// those kept too long.
fn keep_file(name: &str, data: &str) -> Result<Answer, String> {
    let dir = pasted::dir();
    let now = std::time::SystemTime::now();
    pasted::prune(&dir, now);
    pasted::save_file(&dir, name, data, now)
        .map(|path| Answer::Kept { path })
        .map_err(|e| e.to_string())
}

/// Keep a copy of a dropped image file where the prompt's images are kept,
/// dropping those kept too long.
fn keep_image_file(from: &std::path::Path) -> Result<Answer, String> {
    let dir = pasted::dir();
    let now = std::time::SystemTime::now();
    pasted::prune(&dir, now);
    pasted::copy(&dir, from, now)
        .map(|path| Answer::Kept { path })
        .map_err(|e| e.to_string())
}

/// Make the settings `text` writes the settings, kept for the next run.
fn save_settings(text: String) -> Result<Answer, String> {
    let next = settings::read(&ConfigFile {
        path: settings::path(),
        text: FileText::Read { text },
    })?;
    settings::set(next)?;
    Ok(Answer::Done)
}

/// The image file at `path`, whole or as its small copy.
async fn picture(path: std::path::PathBuf, whole: bool) -> Answer {
    let url = crate::environment::spawn_blocking(move || {
        if whole {
            crate::pictures::file_shown(&path)
        } else {
            crate::pictures::file_thumb(&path)
        }
    })
    .await
    .ok()
    .flatten();
    Answer::Picture {
        url: url.map(|u| u.to_string()),
    }
}

/// The most bytes of a file sent to colour a diff by, as many as a window
/// gives a parser.
const DIFF_FILE_BYTES: usize = 256 * 1024;

/// One version of a picture a diff compares, or none when it is not there.
async fn diff_picture(worktree: &std::path::Path, rev: Option<&str>, path: String) -> Answer {
    let bytes = tsumugi_vcs::picture_version(worktree, rev, &path).await;
    let url = match bytes {
        Some(bytes) => crate::environment::spawn_blocking(move || {
            crate::pictures::shown_bytes(std::path::Path::new(&path), &bytes)
        })
        .await
        .ok()
        .flatten(),
        None => None,
    };
    Answer::Picture {
        url: url.map(|u| u.to_string()),
    }
}

/// What a keys file made without a binding in it starts with.
const KEYS_STARTER: &str = "# Key bindings over the defaults, area by area.\n";

/// Make `text` the key bindings, read again at once.
fn save_keys(text: &str) -> Result<Answer, String> {
    let path = crate::paths::keys_path();
    let text = if text.trim().is_empty() && !path.exists() {
        KEYS_STARTER
    } else {
        text
    };
    crate::config::write(&path, text)
        .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    let _ = settings::CHANGED.send(());
    Ok(Answer::Done)
}

fn save_settings_checked(text: String, expected: FileText) -> Result<Answer, String> {
    let path = settings::path();
    std::fs::create_dir_all(path.parent().ok_or("Settings path has no parent")?)
        .map_err(|e| e.to_string())?;
    use tsumugi_sys::fs::OpenOptionsExt;
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .mode(0o600)
        .open(path.with_extension("lock"))
        .map_err(|e| e.to_string())?;
    lock.lock().map_err(|e| e.to_string())?;
    if crate::config::file(&path).text != expected {
        return Err("Settings changed in another window; reload before saving".into());
    }
    save_settings(text)
}

/// Make `op` in the Git worktree at `worktree`.
async fn git_op(worktree: &std::path::Path, op: GitOp) -> Result<Answer, tsumugi_vcs::Error> {
    use tsumugi_vcs::write;
    let told = |text| Answer::Told { text };
    match op {
        GitOp::Stage { changes } => write::stage(worktree, &changes)
            .await
            .map(|()| Answer::Done),
        GitOp::Unstage { changes } => write::unstage(worktree, &changes)
            .await
            .map(|()| Answer::Done),
        GitOp::Discard { changes } => write::discard(worktree, &changes)
            .await
            .map(|()| Answer::Done),
        GitOp::StageAll => write::stage_all(worktree).await.map(|()| Answer::Done),
        GitOp::Apply {
            patch,
            index,
            reverse,
        } => write::apply_patch(worktree, &patch, index, reverse)
            .await
            .map(|()| Answer::Done),
        GitOp::Commit { message, amend } => {
            write::commit(worktree, &message, amend).await.map(told)
        }
        GitOp::Push { lease } => write::push(worktree, lease).await.map(told),
        GitOp::Pull => write::pull(worktree).await.map(told),
        GitOp::Abort => write::abort(worktree).await.map(told),
        GitOp::Resume => write::resume(worktree).await.map(told),
        GitOp::ChooseBase { base } => write::choose_base(worktree, base.as_deref())
            .await
            .map(|()| Answer::Done),
        GitOp::CherryPick { commit } => write::cherry_pick(worktree, &commit).await.map(told),
        GitOp::Revert { commit } => write::revert(worktree, &commit).await.map(told),
        GitOp::CreateBranch { name, commit } => write::create_branch(worktree, &name, &commit)
            .await
            .map(|()| Answer::Done),
        GitOp::CreatePull {
            base,
            title,
            body,
            draft,
        } => {
            let new = tsumugi_vcs::github::NewPull {
                base,
                title,
                body,
                draft,
            };
            tsumugi_vcs::github::create(worktree, &new)
                .await
                .map(|made| Answer::PullCreated {
                    number: made.number,
                    url: made.url,
                })
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_prompt_is_refused_when_the_screen_or_session_status_holds_the_keys() {
        use tsumugi_model::{Agent, State, Wait};
        let permission: Vec<_> = include_str!("../../agents/tests/screens/opencode-permission.txt")
            .lines()
            .map(str::to_owned)
            .collect();
        assert!(check_prompt(Agent::OpenCode, &State::Working, &permission, false).is_err());
        assert!(
            check_prompt(
                Agent::Generic,
                &State::Waiting(Wait::Permission),
                &[],
                false
            )
            .is_err()
        );
        assert!(check_prompt(Agent::Generic, &State::Idle, &[], false).is_ok());
    }

    #[test]
    fn a_codex_picker_blocks_external_prompts_until_it_closes() {
        use tsumugi_model::{Agent, State};

        let picker = ["› 1. Alpha".to_owned(), "  2. Beta".to_owned()];
        let composer = ["› Ask Codex".to_owned()];
        for reported in [State::Done, State::Idle] {
            assert!(check_prompt(Agent::Codex, &reported, &picker, true).is_err());
            assert!(check_prompt(Agent::Codex, &reported, &composer, true).is_ok());
        }
    }

    #[test]
    fn a_scheduled_first_prompt_uses_the_composer_when_no_status_was_reported() {
        use tsumugi_model::{Agent, State};

        let composer = ["› Ask Codex".to_owned(), "? for shortcuts".to_owned()];
        assert!(check_prompt(Agent::Codex, &State::Starting, &composer, true).is_ok());
        assert!(check_prompt(Agent::Codex, &State::Starting, &[], true).is_err());
        assert!(check_prompt(Agent::Codex, &State::Working, &composer, true).is_err());
    }

    use super::*;

    #[test]
    fn a_branch_switch_waits_on_an_agent_working_in_the_worktree_or_below_it() {
        use tsumugi_model::testing::session;
        let sessions = [
            session("idle").cwd("/w").build(),
            session("deep").cwd("/w/sub").working().build(),
            session("elsewhere").cwd("/v").working().build(),
        ];
        assert_eq!(
            working_in(&sessions, "/w".as_ref()).map(|s| s.id.as_str()),
            Some("deep")
        );
        assert_eq!(working_in(&sessions[..1], "/w".as_ref()), None);
        assert_eq!(working_in(&sessions, "/u".as_ref()), None);
    }

    #[test]
    fn a_session_or_terminal_starts_on_this_host_alone() {
        assert_eq!(here(HostPath::local("/w")), Ok(PathBuf::from("/w")));
        let away = HostPath {
            host: tsumugi_protocol::HostName("build-box".into()),
            path: "/w".into(),
        };
        assert_eq!(
            here(away),
            Err("/w is on build-box, which cannot be reached".into())
        );
    }

    #[test]
    fn a_floating_terminal_starts_where_the_settings_say_whatever_directory_is_asked() {
        let home = std::path::Path::new("/h");
        let start = |floating| TerminalStart {
            cwd: HostPath::local("/w"),
            floating,
            ..TerminalStart::default()
        };
        let settings =
            settings::Settings::parse("[floating_terminal]\ndirectory = \"~/src\"\n").unwrap();
        assert_eq!(
            terminal_dir(&start(true), &settings, home),
            Ok(PathBuf::from("/h/src"))
        );
        assert_eq!(
            terminal_dir(&start(false), &settings, home),
            Ok(PathBuf::from("/w"))
        );
        assert_eq!(
            terminal_dir(&start(true), &settings::Settings::default(), home),
            Ok(PathBuf::from("/h"))
        );
    }

    #[test]
    fn floating_cwd_is_checked_on_the_work_machine_only_when_enabled() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let pane = home.join("pane");
        std::fs::create_dir(&pane).unwrap();
        let mut settings = settings::Settings::default();
        let mut start = TerminalStart {
            floating: true,
            cwd: HostPath::local(&pane),
            ..Default::default()
        };
        assert_eq!(terminal_dir(&start, &settings, home).unwrap(), home);
        settings.floating_terminal.follow_cwd = true;
        assert_eq!(terminal_dir(&start, &settings, home).unwrap(), pane);
        std::fs::remove_dir(&pane).unwrap();
        assert_eq!(terminal_dir(&start, &settings, home).unwrap(), home);
        std::fs::write(&pane, "file").unwrap();
        assert_eq!(terminal_dir(&start, &settings, home).unwrap(), home);
        start.cwd = HostPath::default();
        assert_eq!(terminal_dir(&start, &settings, home).unwrap(), home);
    }

    #[tokio::test]
    async fn a_command_is_run_by_its_name_and_one_unknown_or_misspoken_is_refused_as_misused() {
        let cwd = std::path::Path::new("/");
        for args in [
            vec!["daemon".to_string()],
            vec![],
            vec!["terminal".into(), "nonsense".into()],
            vec!["session".into(), "stop".into()],
        ] {
            let Answer::Ran {
                stdout,
                stderr,
                code,
            } = run(None, &args, cwd, None).await
            else {
                panic!("{args:?} ran nothing");
            };
            assert_eq!((stdout.as_str(), code), ("", 2), "{args:?}");
            assert!(!stderr.is_empty(), "{args:?}");
        }
    }
}
