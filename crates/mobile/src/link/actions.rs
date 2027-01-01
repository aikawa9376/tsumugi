use super::*;

pub(crate) async fn prompt_history(
    remote: &Remote,
    identity: &RemoteInfo,
    context: &CommandsSight,
    still_current: impl Fn() -> bool,
) -> Result<Vec<String>, LinkError> {
    tokio::time::timeout(STEP, async {
        // The history patch goes to the window that asked. A dedicated Work
        // connection gives each read its own window and request number space.
        let (mut work, hello) = Work::open(remote).await?;
        let changed =
            || LinkError::Lost("The session or connection changed while reading history".into());
        if !same_hosts(&hello, identity) || !still_current() {
            return Err(changed());
        }
        let asked = 1;
        work.send(&history_request(asked, context)).await?;
        loop {
            let reply = history_reply(work.next().await?, asked, &context.dir);
            if !still_current() {
                return Err(changed());
            }
            if let Some(sent) = reply {
                return Ok(sent);
            }
        }
    })
    .await
    .map_err(|_| LinkError::Lost("The work machine took too long to read history".into()))?
}

pub(super) fn history_request(asked: u64, context: &CommandsSight) -> Request {
    Request::History {
        asked,
        agent: context.agent,
        home: context.home.clone(),
        // Like the desktop session prompt, use the session's current cwd.
        project: context.dir.clone(),
    }
}

pub(super) fn history_reply(event: Event, asked: u64, project: &Path) -> Option<Vec<String>> {
    let Event::Patch(patch) = event else {
        return None;
    };
    let read = patch.changes.into_iter().find_map(|change| match change {
        Change::Prompt(PromptChange::History { read })
            if read.asked == asked && read.project == project =>
        {
            Some(read)
        }
        _ => None,
    })?;
    let mut seen = HashSet::new();
    Some(
        read.sent
            .iter()
            .rev()
            .filter(|text| seen.insert(text.as_str()))
            .take(200)
            .cloned()
            .collect(),
    )
}

/// A normal prompt, or a reply naming the wait it answers.
pub(super) fn submit(
    session: &str,
    agent: Agent,
    wait: Option<u64>,
    text: &str,
    images: Vec<PathBuf>,
) -> Request {
    Request::Ask {
        asked: 1,
        ask: Box::new(Ask::SubmitPrompt {
            session: session.into(),
            agent,
            text: text.into(),
            images,
            wait,
        }),
    }
}

async fn prepare_prompt(
    work: &mut Work,
    identity: &RemoteInfo,
    epoch: u64,
    prompt: &OutgoingPrompt,
    mut still_current: impl FnMut() -> bool,
) -> Result<(String, Vec<PathBuf>), Outcome> {
    // Every file is checked before anything is uploaded, so a refusal
    // leaves nothing kept on the work machine.
    check_files(work.version, &prompt.files)?;
    let mut paths = Vec::with_capacity(prompt.images.len());
    for image in &prompt.images {
        check_current(&mut still_current)?;
        let path = keep_image(work, stamp(identity, epoch), image, false).await?;
        paths.push(path);
    }
    check_current(&mut still_current)?;
    let files = keep_files(work, identity, epoch, &prompt.files, false).await?;
    let text = with_references(&prompt.text, &files);
    Ok((text, paths))
}

/// Submit once, to the host whose work the user saw.
pub async fn send_prompt(
    remote: &Remote,
    identity: &RemoteInfo,
    prompt: &OutgoingPrompt,
    agent: Agent,
    mut still_current: impl FnMut() -> bool,
) -> Outcome {
    let applied = async {
        let (mut work, epoch) = open_mutation(remote, identity).await?;
        let (text, paths) =
            prepare_prompt(&mut work, identity, epoch, prompt, &mut still_current).await?;
        let request = submit(&prompt.session, agent, prompt.wait, &text, paths);
        check_current(still_current)?;
        apply(&mut work, stamp(identity, epoch), request)
            .await
            .map_err(unknown)
    }
    .await;
    match applied {
        Ok(status) => settled(status),
        Err(outcome) => outcome,
    }
}

/// The ask that presses `replies` for the wait `wait` of `session`, in the
/// work protocol `version`, or why that version cannot take them: one that
/// speaks only the first answer takes a single question that takes one option.
pub(super) fn answer(
    version: Version,
    session: &str,
    agent: Agent,
    wait: u64,
    replies: Vec<QuestionReply>,
) -> Result<Request, String> {
    if agent != Agent::Claude && version < tsumugi_protocol::QUESTION_DETAILS {
        return Err("the work machine is too old to answer this dialog from a phone".into());
    }
    let ask = if version >= QUESTIONS_ANSWER {
        Ask::AnswerQuestions {
            session: session.into(),
            agent,
            wait,
            replies,
        }
    } else if version >= QUESTION_ANSWER {
        let answer = match replies.as_slice() {
            [reply] if !reply.multiple => match (reply.picked.as_slice(), &reply.own) {
                ([number], None) => QuestionAnswer::Option { number: *number },
                ([], Some(text)) => QuestionAnswer::Own {
                    number: reply.options.saturating_add(1),
                    text: text.clone(),
                },
                _ => return Err("the answer holds nothing to press".into()),
            },
            _ => {
                return Err(
                    "the work machine is too old to take this answer from a phone; answer at a window"
                        .into(),
                );
            }
        };
        Ask::AnswerQuestion {
            session: session.into(),
            agent,
            wait,
            answer,
        }
    } else {
        return Err(
            "the work machine is too old to take an answer from a phone; answer at a window".into(),
        );
    };
    Ok(Request::Ask {
        asked: 1,
        ask: Box::new(ask),
    })
}

/// The ask that gives `answer` to the permission request `request` of the
/// wait `wait` of `session`, in the work protocol `version`, or why that
/// version cannot take it.
pub(super) fn permission_answer(
    version: Version,
    session: &str,
    agent: Agent,
    wait: u64,
    request: u64,
    answer: PermissionAnswer,
) -> Result<Request, String> {
    if version < PERMISSION_ANSWER {
        return Err(
            "the work machine is too old to take a permission answer from a phone; answer at a window"
                .into(),
        );
    }
    Ok(Request::Ask {
        asked: 1,
        ask: Box::new(Ask::AnswerPermission {
            session: session.into(),
            agent,
            wait,
            request,
            answer,
        }),
    })
}

/// Answer the permission dialog of a session once, to the host whose work the
/// user saw.
pub async fn send_permission(
    remote: &Remote,
    identity: &RemoteInfo,
    ask: (&str, Agent, u64, u64),
    answer: PermissionAnswer,
    still_current: impl FnOnce() -> bool,
) -> Outcome {
    let (session, agent, wait, request) = ask;
    let applied = async {
        let (mut work, epoch) = open_mutation(remote, identity).await?;
        let request = permission_answer(work.version, session, agent, wait, request, answer)
            .map_err(|why| not_sent(&why))?;
        check_current(still_current)?;
        apply(&mut work, stamp(identity, epoch), request)
            .await
            .map_err(unknown)
    }
    .await;
    match applied {
        Ok(status) => settled(status),
        Err(outcome) => outcome,
    }
}

pub(crate) async fn set_auto_nudge(
    remote: &Remote,
    identity: &RemoteInfo,
    ask: Ask,
    still_current: impl FnOnce() -> bool,
) -> Result<(), String> {
    let applied = async {
        let (mut work, epoch, hello) = open_mutation_hello(remote, identity).await?;
        if work.version < tsumugi_protocol::AUTO_NUDGE
            || !hello.speaks.contains(&tsumugi_protocol::AUTO_NUDGE)
        {
            return Err(not_sent("Update the work host to use Auto-nudge"));
        }
        check_current(still_current)?;
        let request = Request::Ask {
            asked: 1,
            ask: Box::new(ask),
        };
        apply(&mut work, stamp(identity, epoch), request)
            .await
            .map_err(unknown)
    }
    .await;
    match applied.map(settled).unwrap_or_else(|outcome| outcome) {
        Outcome::Sent => Ok(()),
        Outcome::Refused { why } | Outcome::NotSent { why } => Err(why),
        Outcome::Unknown { .. } => Err("The work host did not confirm Auto-nudge".into()),
    }
}

pub(crate) async fn delete_schedule(
    remote: &Remote,
    identity: &RemoteInfo,
    id: String,
    still_current: impl FnOnce() -> bool,
) -> Result<(), String> {
    let applied = async {
        let (mut work, epoch) = open_mutation(remote, identity).await?;
        check_current(still_current)?;
        let request = Request::Ask {
            asked: 1,
            ask: Box::new(Ask::DeleteSchedule { id }),
        };
        apply(&mut work, stamp(identity, epoch), request)
            .await
            .map_err(unknown)
    }
    .await;
    match applied.map(settled).unwrap_or_else(|outcome| outcome) {
        Outcome::Sent => Ok(()),
        Outcome::Refused { why } | Outcome::NotSent { why } => Err(why),
        Outcome::Unknown { .. } => Err("The work host did not confirm the removal".into()),
    }
}

pub(crate) async fn dismiss_reply_wait(
    remote: &Remote,
    identity: &RemoteInfo,
    session: String,
    still_current: impl FnOnce() -> bool,
) -> Result<(), String> {
    let applied = async {
        let (mut work, epoch, hello) = open_mutation_hello(remote, identity).await?;
        if !hello.supports_reply_wait_dismiss(work.version) {
            return Err(not_sent("Update the work host to dismiss a reply wait"));
        }
        check_current(still_current)?;
        let request = Request::Ask {
            asked: 1,
            ask: Box::new(Ask::DismissReplyWait { session }),
        };
        apply(&mut work, stamp(identity, epoch), request)
            .await
            .map_err(unknown)
    }
    .await;
    match applied.map(settled).unwrap_or_else(|outcome| outcome) {
        Outcome::Sent => Ok(()),
        Outcome::Refused { why } | Outcome::NotSent { why } => Err(why),
        Outcome::Unknown { .. } => Err("The work host did not confirm dismissal".into()),
    }
}

/// Send the messages waiting in a session's queue now, once, to the host
/// whose work the user saw. A host older than [`QUEUE_NOW`] has no ask for it.
pub async fn send_queued_now(
    remote: &Remote,
    identity: &RemoteInfo,
    session: &str,
    agent: Agent,
    still_current: impl FnOnce() -> bool,
) -> Outcome {
    let applied = async {
        let (mut work, epoch) = open_mutation(remote, identity).await?;
        if work.version < QUEUE_NOW {
            return Err(not_sent(
                "the work machine is too old to send queued messages now; update it",
            ));
        }
        let request = Request::Ask {
            asked: 1,
            ask: Box::new(Ask::SendQueuedNow {
                session: session.into(),
                agent,
            }),
        };
        check_current(still_current)?;
        apply(&mut work, stamp(identity, epoch), request)
            .await
            .map_err(unknown)
    }
    .await;
    match applied {
        Ok(status) => settled(status),
        Err(outcome) => outcome,
    }
}

/// Answer a question once, to the host whose work the user saw.
pub async fn send_answer(
    remote: &Remote,
    identity: &RemoteInfo,
    session: &str,
    agent: Agent,
    wait: u64,
    replies: Vec<QuestionReply>,
    still_current: impl FnOnce() -> bool,
) -> Outcome {
    let applied = async {
        let (mut work, epoch) = open_mutation(remote, identity).await?;
        let request =
            answer(work.version, session, agent, wait, replies).map_err(|why| not_sent(&why))?;
        check_current(still_current)?;
        apply(&mut work, stamp(identity, epoch), request)
            .await
            .map_err(unknown)
    }
    .await;
    match applied {
        Ok(status) => settled(status),
        Err(outcome) => outcome,
    }
}

pub(super) async fn keep_image(
    work: &mut Work,
    stamp: MutationStamp,
    image: &crate::PromptImage,
    persist: bool,
) -> Result<PathBuf, Outcome> {
    if !matches!(image.mime.as_str(), "image/png" | "image/jpeg") || image.bytes.is_empty() {
        return Err(not_sent("The attachment is not a prepared image"));
    }
    if image.bytes.len() > MAX_PROMPT_IMAGE_BYTES as usize {
        return Err(not_sent("The attachment is too large to upload"));
    }
    let mime = image.mime.clone();
    let data = base64::engine::general_purpose::STANDARD.encode(&image.bytes);
    let ask = if persist {
        Ask::KeepAttachment { mime, data }
    } else {
        Ask::KeepImage { mime, data }
    };
    keep(work, stamp, ask, "image").await
}

/// Why none of `files` can be uploaded to a work host speaking `version`:
/// one before [`KEEP_FILE`] cannot read the ask, and a file beyond the limit
/// does not fit in one.
pub(crate) fn check_files(version: Version, files: &[PromptFile]) -> Result<(), Outcome> {
    if files.is_empty() {
        return Ok(());
    }
    if version < KEEP_FILE {
        return Err(not_sent("Update the work machine to attach files"));
    }
    match files
        .iter()
        .find(|file| file.bytes.len() > MAX_PROMPT_FILE_BYTES as usize)
    {
        Some(file) => Err(not_sent(format!(
            "{} is larger than the {} KiB limit for attached files",
            file.name,
            MAX_PROMPT_FILE_BYTES / 1024
        ))),
        None => Ok(()),
    }
}

/// Keep each of `files` on the work machine, in order, for as long as the
/// prompt lasts or, with `persist`, as long as the work host keeps its data,
/// and answer where each was kept.
pub(crate) async fn keep_files(
    work: &mut Work,
    identity: &RemoteInfo,
    epoch: u64,
    files: &[PromptFile],
    persist: bool,
) -> Result<Vec<PathBuf>, Outcome> {
    check_files(work.version, files)?;
    let mut paths = Vec::with_capacity(files.len());
    for file in files {
        let ask = Ask::KeepFile {
            name: file.name.clone(),
            data: base64::engine::general_purpose::STANDARD.encode(&file.bytes),
            persist,
        };
        paths.push(keep(work, stamp(identity, epoch), ask, "file").await?);
    }
    Ok(paths)
}

/// Send an ask that keeps something, and read where it was kept.
async fn keep(
    work: &mut Work,
    stamp: MutationStamp,
    ask: Ask,
    what: &str,
) -> Result<PathBuf, Outcome> {
    let request = Request::Ask {
        asked: 1,
        ask: Box::new(ask),
    };
    let status = apply(work, stamp, request)
        .await
        .map_err(|error| not_sent(format!("Could not upload the {what}: {error}")))?;
    match status {
        MutationState::Result { answer } => match *answer {
            Answer::Kept { path } => return Ok(path),
            Answer::Failed { text } => return Err(not_sent(text)),
            _ => {}
        },
        MutationState::Rejected { text } => return Err(not_sent(text)),
        _ => {}
    }
    Err(not_sent(format!(
        "The work machine did not confirm the {what} upload"
    )))
}

pub(crate) async fn read_pull_feedback(
    remote: &Remote,
    identity: &RemoteInfo,
    pull: PullKey,
) -> Result<PullFeedback, String> {
    let (mut work, hello) = Work::open_ask(remote)
        .await
        .map_err(|error| error.to_string())?;
    if work.version < tsumugi_protocol::PULL_REQUEST_COMMENTS || !same_hosts(&hello, identity) {
        return Err("Review comments are unavailable on this connection".into());
    }
    work.ask_with_timeout(Ask::ReadPullRequestComments { pull }, OUTCOME)
        .await
        .map_err(|error| error.to_string())?
        .try_into()
}

pub(crate) async fn send_pull_feedback(
    remote: &Remote,
    identity: &RemoteInfo,
    pull: PullKey,
    entries: Vec<PullFeedbackSelection>,
    still_current: impl FnOnce() -> bool,
) -> PullFeedbackDelivery {
    let applied = async {
        let (mut work, epoch) = open_mutation(remote, identity).await?;
        if work.version < tsumugi_protocol::PULL_REQUEST_COMMENTS {
            return Err(not_sent("The work host does not support review comments"));
        }
        check_current(still_current)?;
        let request = Request::Ask {
            asked: 1,
            ask: Box::new(Ask::SendPullRequestComments {
                pull,
                entries: entries.into_iter().map(Into::into).collect(),
            }),
        };
        apply(&mut work, stamp(identity, epoch), request)
            .await
            .map_err(unknown)
    }
    .await;
    match applied {
        Ok(MutationState::Result { answer }) => match *answer {
            Answer::PullRequestCommentsSent { delivery } => delivery.into(),
            Answer::Failed { text } => PullFeedbackDelivery::Failed { why: text },
            Answer::Unconfirmed { text } => PullFeedbackDelivery::Unconfirmed { why: text },
            _ => PullFeedbackDelivery::Unconfirmed {
                why: "The work host did not say where the comments went".into(),
            },
        },
        Ok(status) => settled(status).into(),
        Err(outcome) => outcome.into(),
    }
}

pub async fn open_bot(
    remote: &Remote,
    identity: &RemoteInfo,
    project: String,
    bot: String,
    still_current: impl FnOnce() -> bool,
) -> Result<String, String> {
    let applied = async {
        let (mut work, epoch) = open_mutation(remote, identity).await?;
        let request = Request::Ask {
            asked: 1,
            ask: Box::new(Ask::EnterBotChat { project, bot }),
        };
        check_current(still_current)?;
        apply(&mut work, stamp(identity, epoch), request)
            .await
            .map_err(unknown)
    }
    .await;
    chat_result(applied, "the Home Chat opened")
}

pub async fn start_side_chat(
    remote: &Remote,
    identity: &RemoteInfo,
    prompt: &OutgoingPrompt,
    item: Option<u64>,
    mut still_current: impl FnMut() -> bool,
) -> Result<String, String> {
    let applied = async {
        let (mut work, epoch, hello) = open_mutation_hello(remote, identity).await?;
        if !hello.supports_bot_side_chat(work.version) {
            return Err(not_sent("The work machine does not support side chats"));
        }
        let session = prompt.session.clone();
        let ask = if let Some(item) = item {
            Ask::StartBotSideChatFromQueued { session, item }
        } else {
            let (text, images) =
                prepare_prompt(&mut work, identity, epoch, prompt, &mut still_current).await?;
            Ask::StartBotSideChat {
                session,
                text,
                images,
            }
        };
        check_current(still_current)?;
        apply(
            &mut work,
            stamp(identity, epoch),
            Request::Ask {
                asked: 1,
                ask: Box::new(ask),
            },
        )
        .await
        .map_err(unknown)
    }
    .await;
    chat_result(applied, "the side chat started")
}

fn chat_result(
    applied: Result<MutationState, Outcome>,
    confirmation: &str,
) -> Result<String, String> {
    let outcome = match applied {
        Ok(MutationState::Result { answer }) => match *answer {
            Answer::BotChat { session } => return Ok(session),
            Answer::Failed { text } => return Err(text),
            _ => {
                return Err(format!(
                    "The work machine did not confirm that {confirmation}"
                ));
            }
        },
        Ok(status) => settled(status),
        Err(outcome) => outcome,
    };
    Err(match outcome {
        Outcome::NotSent { why } | Outcome::Refused { why } => why,
        Outcome::Sent | Outcome::Unknown { .. } => {
            format!("The work machine did not confirm that {confirmation}")
        }
    })
}

pub(crate) async fn direct_ask(
    remote: &Remote,
    identity: &RemoteInfo,
    ask: Ask,
    still_current: impl FnOnce() -> bool,
) -> Result<Answer, String> {
    let (mut work, hello) = Work::open_ask(remote)
        .await
        .map_err(|error| error.to_string())?;
    if !same_hosts(&hello, identity) || !still_current() {
        return Err("The selection or connection changed".into());
    }
    check_direct(work.version, &ask)?;
    work.ask(ask).await.map_err(|error| error.to_string())
}

pub(crate) fn check_direct(version: Version, ask: &Ask) -> Result<(), String> {
    // Only a host that asks for missing names can receive this answer.
    if matches!(ask, Ask::AnswerSecrets { .. }) {
        return Ok(());
    }
    if matches!(
        ask,
        Ask::ListProjectSecrets { .. }
            | Ask::SaveProjectSecret { .. }
            | Ask::DeleteProjectSecret { .. }
    ) {
        return if version >= tsumugi_protocol::PROJECT_SECRETS {
            Ok(())
        } else {
            Err("Update Tsumugi on the work machine to manage Secrets and Variables".into())
        };
    }
    let needed = if matches!(
        ask,
        Ask::ReadBotDrawing { .. } | Ask::DrawBotPicture { .. } | Ask::FinishBotDrawing { .. }
    ) {
        tsumugi_protocol::BOT_DRAWING
    } else if matches!(ask, Ask::ReadBotPicture { .. } | Ask::SetBotPicture { .. }) {
        tsumugi_protocol::BOT_PICTURES
    } else if matches!(ask, Ask::ReadBotSlack { .. } | Ask::ChangeBotSlack { .. }) {
        tsumugi_protocol::BOT_SLACK
    } else if matches!(ask, Ask::ReadBotChat { .. }) {
        tsumugi_protocol::BOT_HOME_CHAT
    } else {
        tsumugi_protocol::BOT_CONNECTORS
    };
    if version < needed {
        return Err("Update Tsumugi on the work machine to read these bot settings".into());
    }
    Ok(())
}

pub(crate) async fn change_project(
    remote: &Remote,
    identity: &RemoteInfo,
    change: crate::projects::ProjectChange,
    still_current: impl FnOnce() -> bool,
) -> crate::projects::ProjectOutcome {
    let applied = async {
        let ask = change.ask().map_err(not_sent)?;
        let (mut work, epoch) = open_mutation(remote, identity).await?;
        check_current(still_current)?;
        apply(
            &mut work,
            stamp(identity, epoch),
            Request::Ask {
                asked: 1,
                ask: Box::new(ask),
            },
        )
        .await
        .map_err(unknown)
    }
    .await;
    match applied {
        Ok(status) => settled(status),
        Err(outcome) => outcome,
    }
    .into()
}

pub(crate) async fn change_bot(
    remote: &Remote,
    identity: &RemoteInfo,
    ask: Ask,
    still_current: impl FnOnce() -> bool,
) -> crate::BotEditOutcome {
    use crate::BotEditOutcome;

    let applied = async {
        let (mut work, epoch, hello) = open_mutation_hello(remote, identity).await?;
        if work.version < tsumugi_protocol::BOT_EDIT_CHECKED {
            return Err(not_sent("Update Tsumugi on the work machine to edit bots"));
        }
        if matches!(
            ask,
            Ask::SetBotPicture { .. } | Ask::DrawBotPicture { .. } | Ask::FinishBotDrawing { .. }
        ) {
            check_direct(work.version, &ask).map_err(not_sent)?;
        }
        if matches!(ask, Ask::SetBotCrossProjectRead { .. })
            && !hello.supports_bot_cross_project_read(work.version)
        {
            return Err(not_sent(
                "Update Tsumugi on the work machine to let a bot read all projects",
            ));
        }
        if matches!(ask, Ask::SetBotMcpServer { .. })
            && !hello.supports_bot_mcp_servers(work.version)
        {
            return Err(not_sent(
                "Update Tsumugi on the work machine to choose a bot's MCP servers",
            ));
        }
        if matches!(ask, Ask::TidyBot { end_chat: true, .. })
            && !hello.supports_tidy_and_end(work.version)
        {
            return Err(not_sent(
                "Update Tsumugi on the work machine to use Tidy & end",
            ));
        }
        if matches!(ask, Ask::SetTrigger { .. }) && !hello.supports_event_triggers(work.version) {
            return Err(not_sent(
                "Update Tsumugi on the work machine to start a bot on an event",
            ));
        }
        check_current(still_current)?;
        apply(
            &mut work,
            stamp(identity, epoch),
            Request::Ask {
                asked: 1,
                ask: Box::new(ask),
            },
        )
        .await
        .map_err(unknown)
    }
    .await;
    match applied {
        Ok(MutationState::Result { answer }) => match *answer {
            Answer::Done => BotEditOutcome::Done,
            Answer::BotChatReserved => BotEditOutcome::Reserved,
            Answer::BotChatWaits { what } => BotEditOutcome::Waits { what },
            Answer::Failed { text } => BotEditOutcome::Failed { why: text },
            Answer::Unconfirmed { text } => BotEditOutcome::Unknown { why: text },
            _ => BotEditOutcome::Unknown {
                why: "The work machine did not confirm the bot change".into(),
            },
        },
        Ok(MutationState::Retired | MutationState::Unknown | MutationState::Accepted) => {
            BotEditOutcome::Unknown {
                why: "The work machine did not confirm the bot change".into(),
            }
        }
        Ok(status) => settled(status).into(),
        Err(outcome) => outcome.into(),
    }
}

/// Ask the paired host directly. Login secrets do not enter the mutation path.
pub async fn phone_login(
    remote: &Remote,
    identity: &RemoteInfo,
    request: PhoneLoginAsk,
    still_current: impl FnOnce() -> bool,
) -> Result<Option<Answer>, String> {
    let (mut work, hello) = Work::open_ask(remote)
        .await
        .map_err(|error| error.to_string())?;
    if hello.endpoint.as_ref() != Some(&identity.work) || !still_current() {
        return Err("The connection changed before contacting the login program".into());
    }
    if work.version < PHONE_LOGIN {
        return Ok(None);
    }
    work.ask(Ask::PhoneLogin(request))
        .await
        .map(Some)
        .map_err(|error| error.to_string())
}

/// The profiles whose agent has usage limits, as the work host lists them;
/// none from a work host that predates the ask.
pub async fn usage_profiles(
    remote: &Remote,
    identity: &RemoteInfo,
    still_current: impl FnOnce() -> bool,
) -> Result<Option<Vec<tsumugi_protocol::UsageProfile>>, String> {
    let (mut work, hello) = Work::open_ask(remote)
        .await
        .map_err(|error| error.to_string())?;
    if hello.endpoint.as_ref() != Some(&identity.work) || !still_current() {
        return Err("The connection changed before listing the profiles".into());
    }
    if work.version < PROFILE_USAGE {
        return Ok(None);
    }
    match work.ask(Ask::UsageProfiles).await {
        Ok(Answer::UsageProfiles { profiles }) => Ok(Some(profiles)),
        Ok(Answer::Failed { text }) => Err(text),
        Ok(_) => Err("The work machine did not list its profiles".into()),
        Err(error) => Err(error.to_string()),
    }
}

/// The bytes of a `data:` URL the work host made of an image, with its kind.
pub(crate) fn from_data_url(url: &str) -> Option<Vec<u8>> {
    let (head, data) = url.strip_prefix("data:")?.split_once(',')?;
    if !head.ends_with(";base64") {
        return None;
    }
    base64::engine::general_purpose::STANDARD.decode(data).ok()
}

/// An image on the work machine, as its bytes: whole, or as the small copy a
/// list draws. None when the host cannot read or show it.
pub async fn picture(
    remote: &Remote,
    identity: &RemoteInfo,
    path: std::path::PathBuf,
    whole: bool,
    still_current: impl FnOnce() -> bool,
) -> Result<Option<Vec<u8>>, String> {
    let (mut work, hello) = Work::open_ask(remote)
        .await
        .map_err(|error| error.to_string())?;
    if hello.endpoint.as_ref() != Some(&identity.work) || !still_current() {
        return Err("The connection changed before the picture was read".into());
    }
    match work.ask(Ask::Picture { path, whole }).await {
        Ok(Answer::Picture { url }) => Ok(url.as_deref().and_then(from_data_url)),
        Ok(Answer::Failed { text }) => Err(text),
        Ok(_) => Err("The work machine did not send the picture".into()),
        Err(error) => Err(error.to_string()),
    }
}

pub(super) fn can_take_queued(version: Version, speaks: &[Version]) -> bool {
    version >= tsumugi_protocol::TAKE_QUEUED && speaks.contains(&tsumugi_protocol::TAKE_QUEUED)
}

async fn queue_answer(work: &mut Work, ask: Ask) -> Result<(), String> {
    match work.ask(ask).await.map_err(|e| e.to_string())? {
        Answer::Done => Ok(()),
        Answer::Failed { text } => Err(text),
        _ => Err("The host did not confirm the queue edit".into()),
    }
}

pub(crate) async fn hold_queued(
    remote: &Remote,
    identity: &RemoteInfo,
    session: String,
    item: u64,
    current: impl FnOnce() -> bool,
) -> Result<Work, String> {
    let (mut work, hello) = Work::open_ask(remote).await.map_err(|e| e.to_string())?;
    if !same_hosts(&hello, identity) || !can_take_queued(work.version, &hello.speaks) || !current()
    {
        return Err("The connection changed or cannot edit queued messages".into());
    }
    queue_answer(&mut work, Ask::HoldQueued { session, item }).await?;
    Ok(work)
}

pub(crate) async fn finish_queued(
    mut work: Work,
    session: String,
    item: u64,
    text: Option<String>,
) -> Result<(), String> {
    let ask = match text {
        Some(text) => Ask::EditQueued {
            session,
            item,
            text,
        },
        None => Ask::ReleaseQueued { session, item },
    };
    queue_answer(&mut work, ask).await
}

pub(crate) async fn cancel_queued(
    remote: &Remote,
    identity: &RemoteInfo,
    session: String,
    item: u64,
    current: impl FnOnce() -> bool,
) -> Result<(), String> {
    let result = async {
        let (mut work, epoch, hello) = open_mutation_hello(remote, identity).await?;
        if !can_take_queued(work.version, &hello.speaks) {
            return Err(not_sent("The work machine cannot cancel queued messages"));
        }
        check_current(current)?;
        let request = Request::Ask {
            asked: 1,
            ask: Box::new(Ask::TakeQueued { session, item }),
        };
        apply(&mut work, stamp(identity, epoch), request)
            .await
            .map_err(unknown)
    }
    .await;
    match result {
        Ok(MutationState::Result { answer }) if matches!(*answer, Answer::QueuedTaken { .. }) => {
            Ok(())
        }
        Ok(status) => match settled(status) {
            Outcome::Sent => Ok(()),
            Outcome::Refused { why } | Outcome::Unknown { why } | Outcome::NotSent { why } => {
                Err(why)
            }
        },
        Err(Outcome::NotSent { why } | Outcome::Unknown { why } | Outcome::Refused { why }) => {
            Err(why)
        }
        Err(Outcome::Sent) => Err("The host did not confirm cancellation".into()),
    }
}
