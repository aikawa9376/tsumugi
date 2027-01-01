use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DisplayPhase {
    pub revision: u64,
    pub foreground: bool,
}

impl Default for DisplayPhase {
    fn default() -> Self {
        Self {
            revision: 0,
            foreground: true,
        }
    }
}

#[derive(Default)]
struct ResumeBarrier {
    asked: u64,
    pending: Option<u64>,
}

impl ResumeBarrier {
    fn request(&mut self) -> Request {
        self.asked += 1;
        self.pending = Some(self.asked);
        Request::WatchBarrier { asked: self.asked }
    }

    fn confirm(&mut self, shown: &mut Shown, asked: u64, seq: Seq) -> Next {
        if self.pending != Some(asked) || shown.syncing {
            return Next::Nothing;
        }
        if seq != shown.work.seq {
            return shown.resync();
        }
        self.pending = None;
        Next::Tell
    }
}

pub(super) async fn read_until(
    deadline: Option<tokio::time::Instant>,
    event: impl Future<Output = Result<Event, LinkError>>,
) -> Result<Event, LinkError> {
    if let Some(deadline) = deadline {
        if tokio::time::Instant::now() >= deadline {
            return Err(LinkError::Lost("the work host did not answer".into()));
        }
        tokio::time::timeout_at(deadline, event)
            .await
            .map_err(|_| LinkError::Lost("the work host did not answer".into()))?
    } else {
        event.await
    }
}

/// Watch the work at `remote` until the connection fails. A sequence gap
/// invalidates the last view until the host sends a new snapshot.
pub async fn watch(
    remote: &Remote,
    identity: &RemoteInfo,
    selection: Receiver<Option<String>>,
    usage: Receiver<bool>,
    session_usage: Receiver<bool>,
    mut tell: impl FnMut(Option<&mut Shown>),
) -> LinkError {
    watch_with_mode(
        remote,
        identity,
        Views {
            selection,
            usage,
            session_usage,
            machine_ports: None,
            task_usage: None,
            earlier: None,
            issue_pulls: None,
            display: None,
        },
        false,
        |shown, _| tell(shown),
    )
    .await
}

pub(crate) struct Views {
    pub selection: Receiver<Option<String>>,
    pub usage: Receiver<bool>,
    pub session_usage: Receiver<bool>,
    pub machine_ports: Option<Receiver<bool>>,
    pub task_usage: Option<Receiver<Option<String>>>,
    pub earlier: Option<Receiver<Option<(String, usize)>>>,
    pub issue_pulls: Option<Receiver<BTreeSet<String>>>,
    pub display: Option<Receiver<DisplayPhase>>,
}

pub(crate) async fn watch_with_mode(
    remote: &Remote,
    identity: &RemoteInfo,
    mut views: Views,
    notifications_only: bool,
    mut tell: impl FnMut(Option<&mut Shown>, u64),
) -> LinkError {
    let opened = async {
        if let Some(display) = views.display.as_mut() {
            tokio::select! {
                biased;
                _ = display.wait_for(|phase| !phase.foreground) => {
                    Err(LinkError::Lost("the display stopped watching".into()))
                }
                opened = Work::open_watch(remote, notifications_only) => opened,
            }
        } else {
            Work::open_watch(remote, notifications_only).await
        }
    }
    .await;
    let (mut work, hello) = match opened {
        Ok(opened) => opened,
        Err(error) => return error,
    };
    if !same_hosts(&hello, identity) {
        return LinkError::Lost("the work or terminal host changed".into());
    }
    if notifications_only && work.version >= SESSION_STATES {
        return watch_session_states(&mut work, |shown| tell(shown, 0)).await;
    }
    watch_patches(&mut work, &hello.speaks, views, notifications_only, tell).await
}

pub(super) async fn watch_patches(
    work: &mut Work<impl AsyncRead + Unpin, impl AsyncWrite + Unpin>,
    speaks: &[Version],
    views: Views,
    notifications_only: bool,
    mut tell: impl FnMut(Option<&mut Shown>, u64),
) -> LinkError {
    let supports_barrier =
        work.version >= DISPLAY_WATCH_BARRIER && speaks.contains(&DISPLAY_WATCH_BARRIER);
    let Views {
        mut selection,
        mut usage,
        mut session_usage,
        mut machine_ports,
        mut task_usage,
        mut earlier,
        mut issue_pulls,
        mut display,
    } = views;
    let mut phase = display
        .as_mut()
        .map(|phase| *phase.borrow_and_update())
        .unwrap_or_default();
    let mut barrier = ResumeBarrier::default();
    let mut deadline = Some(tokio::time::Instant::now() + STEP);
    let mut shown = Shown {
        paused: !phase.foreground,
        review_supported: review::supported(work.version),
        picture_version: Some(work.version),
        bot_edit_supported: work.version >= tsumugi_protocol::BOT_EDIT_CHECKED,
        secrets_supported: work.version >= tsumugi_protocol::PROJECT_SECRETS,
        slack_supported: crate::bots::slack::supported(work.version),
        connector_login_supported: work.version >= tsumugi_protocol::BOT_CONNECTOR_LOGIN
            && speaks.contains(&tsumugi_protocol::BOT_CONNECTOR_LOGIN),
        // The rule of `Hello::supports_bot_cross_project_read`: 76 is
        // advertised explicitly.
        cross_project_read_supported: work.version >= tsumugi_protocol::BOT_CROSS_PROJECT_READ
            && speaks.contains(&tsumugi_protocol::BOT_CROSS_PROJECT_READ),
        // The rule of `Hello::supports_bot_mcp_servers`: 91 is advertised
        // explicitly.
        bot_mcp_supported: work.version >= tsumugi_protocol::BOT_MCP_SERVERS
            && speaks.contains(&tsumugi_protocol::BOT_MCP_SERVERS),
        // The rule of `Hello::supports_event_triggers`: 78 is advertised
        // explicitly.
        event_triggers_supported: work.version >= tsumugi_protocol::EVENT_TRIGGERS
            && speaks.contains(&tsumugi_protocol::EVENT_TRIGGERS),
        // The rule of `Hello::supports_mobile_effort`: 68 is advertised
        // explicitly.
        effort_supported: work.version >= tsumugi_protocol::MOBILE_EFFORT
            && speaks.contains(&tsumugi_protocol::MOBILE_EFFORT),
        // The rule of `Hello::supports_session_console`: 69 is advertised
        // explicitly.
        console_input_supported: work.version >= tsumugi_protocol::SESSION_CONSOLE_INPUT
            && speaks.contains(&tsumugi_protocol::SESSION_CONSOLE)
            && speaks.contains(&tsumugi_protocol::SESSION_CONSOLE_INPUT),
        terminal_console_supported: work.version >= tsumugi_protocol::TERMINAL_CONSOLE
            && speaks.contains(&tsumugi_protocol::TERMINAL_CONSOLE),
        console_supported: work.version >= tsumugi_protocol::SESSION_CONSOLE
            && speaks.contains(&tsumugi_protocol::SESSION_CONSOLE),
        session: selection.borrow_and_update().clone(),
        usage: *usage.borrow_and_update(),
        machine_ports: machine_ports
            .as_mut()
            .is_some_and(|v| *v.borrow_and_update()),
        session_usage: *session_usage.borrow_and_update(),
        task_usage: task_usage
            .as_mut()
            .and_then(|wanted| wanted.borrow_and_update().clone()),
        reads_task_usage: work.version >= tsumugi_protocol::SESSION_USAGE,
        earlier: earlier
            .as_mut()
            .and_then(|wanted| wanted.borrow_and_update().clone()),
        reads_linked_pulls: work.version >= tsumugi_protocol::PULL_REQUEST_HANDOFF,
        reads_pull_feedback: work.version >= tsumugi_protocol::PULL_REQUEST_COMMENTS,
        // The rule of `Hello::supports_issue_after_edit`: 61 is advertised
        // explicitly, as the barrier above is.
        can_edit_predecessors: work.version >= tsumugi_protocol::ISSUE_AFTER_EDIT
            && speaks.contains(&tsumugi_protocol::ISSUE_AFTER_EDIT),
        issue_pulls: issue_pulls
            .as_mut()
            .map(|wanted| wanted.borrow_and_update().clone())
            .unwrap_or_default(),
        notifications_only,
        reply_dismiss_supported: work.version >= tsumugi_protocol::REPLY_WAIT_DISMISS
            && speaks.contains(&tsumugi_protocol::REPLY_WAIT_DISMISS),
        take_queued: actions::can_take_queued(work.version, speaks),
        side_chat_supported: work.version >= tsumugi_protocol::BOT_SIDE_CHAT
            && speaks.contains(&tsumugi_protocol::BOT_SIDE_CHAT),
        auto_nudge_supported: work.version >= tsumugi_protocol::AUTO_NUDGE
            && speaks.contains(&tsumugi_protocol::AUTO_NUDGE),
        reads_questions: work.version >= tsumugi_protocol::QUESTION_DETAILS,
        syncing: true,
        ..Shown::default()
    };
    let mut probe = false;
    // When the patches gathered since `told_at` are told; none while none are.
    let mut due: Option<tokio::time::Instant> = None;
    let mut told_at: Option<tokio::time::Instant> = None;
    loop {
        let mut patched = false;
        let next = tokio::select! {
            biased;
            changed = async {
                match display.as_mut() {
                    Some(display) => display.changed().await,
                    None => std::future::pending().await,
                }
            } => {
                if changed.is_err() {
                    return LinkError::Lost("the phone stopped watching".into());
                }
                phase = *display.as_mut().unwrap().borrow_and_update();
                barrier.pending = None;
                probe = phase.foreground;
                if phase.foreground {
                    if !supports_barrier {
                        return LinkError::Lost("the work host needs a fresh display watch".into());
                    }
                    shown.session = selection.borrow_and_update().clone();
                    shown.usage = *usage.borrow_and_update();
                    shown.machine_ports = machine_ports.as_mut().is_some_and(|v| *v.borrow_and_update());
                    shown.session_usage = *session_usage.borrow_and_update();
                    shown.task_usage = task_usage.as_mut().and_then(|wanted| wanted.borrow_and_update().clone());
                    shown.earlier = earlier.as_mut().and_then(|wanted| wanted.borrow_and_update().clone());
                    shown.issue_pulls = issue_pulls.as_mut().map(|wanted| wanted.borrow_and_update().clone()).unwrap_or_default();
                }
                if !shown.syncing {
                    deadline = None;
                }
                shown.set_paused(!phase.foreground)
            }
            selected = selection.changed() => {
                if selected.is_err() {
                    return LinkError::Lost("the phone stopped watching".into());
                }
                shown.select(selection.borrow_and_update().clone())
            }
            shown_usage = usage.changed() => {
                if shown_usage.is_err() {
                    return LinkError::Lost("the phone stopped watching".into());
                }
                shown.show_usage(*usage.borrow_and_update())
            }
            shown_session_usage = session_usage.changed() => {
                if shown_session_usage.is_err() {
                    return LinkError::Lost("the phone stopped watching".into());
                }
                shown.show_session_usage(*session_usage.borrow_and_update())
            }
            ports_changed = async {
                match machine_ports.as_mut() {
                    Some(wanted) => wanted.changed().await,
                    None => std::future::pending().await,
                }
            } => {
                if ports_changed.is_err() {
                    return LinkError::Lost("the phone stopped watching".into());
                }
                shown.machine_ports = machine_ports.as_mut().is_some_and(|v| *v.borrow_and_update());
                shown.update_sight()
            }
            shown_task = async {
                match task_usage.as_mut() {
                    Some(wanted) => wanted.changed().await,
                    None => std::future::pending().await,
                }
            } => {
                if shown_task.is_err() {
                    return LinkError::Lost("the phone stopped watching".into());
                }
                shown.show_task_usage(task_usage.as_mut().and_then(|wanted| wanted.borrow_and_update().clone()))
            }
            shown_earlier = async {
                match earlier.as_mut() {
                    Some(wanted) => wanted.changed().await,
                    None => std::future::pending().await,
                }
            } => {
                if shown_earlier.is_err() {
                    return LinkError::Lost("the phone stopped watching".into());
                }
                shown.show_earlier(earlier.as_mut().and_then(|wanted| wanted.borrow_and_update().clone()))
            }
            shown_issues = async {
                match issue_pulls.as_mut() {
                    Some(wanted) => wanted.changed().await,
                    None => std::future::pending().await,
                }
            } => {
                if shown_issues.is_err() {
                    return LinkError::Lost("the phone stopped watching".into());
                }
                let issues = issue_pulls.as_mut().map(|wanted| wanted.borrow_and_update().clone()).unwrap_or_default();
                shown.show_issue_pulls(issues)
            }
            () = async {
                match due {
                    Some(due) => tokio::time::sleep_until(due).await,
                    None => std::future::pending().await,
                }
            } => {
                due = None;
                Next::Tell
            }
            event = read_until(deadline, work.next()) => match event {
                Ok(Event::WatchBarrierAck { asked, seq }) => barrier.confirm(&mut shown, asked, seq),
                Ok(event) => {
                    // The notification watch tells what each patch brought, so
                    // only the display's patches are gathered.
                    patched = !notifications_only && matches!(event, Event::Patch(_));
                    shown.take(event)
                }
                Err(error) => return error,
            }
        };
        let changed = next != Next::Nothing;
        if let Next::Ask(request) = next {
            if matches!(*request, Request::Snapshot) {
                tell(None, phase.revision);
                deadline.get_or_insert_with(|| tokio::time::Instant::now() + STEP);
                probe |= barrier.pending.take().is_some();
            }
            if let Err(error) = work.send(&request).await {
                return error;
            }
        }
        if probe && !shown.syncing {
            probe = false;
            deadline.get_or_insert_with(|| tokio::time::Instant::now() + STEP);
            if let Err(error) = work.send(&barrier.request()).await {
                return error;
            }
        }
        if !shown.syncing && barrier.pending.is_none() {
            deadline = None;
            if changed && phase.foreground {
                let now = tokio::time::Instant::now();
                due = told_at
                    .map(|told| told + GATHER)
                    .filter(|due| patched && *due > now);
                if due.is_none() {
                    told_at = Some(now);
                    tell(Some(&mut shown), phase.revision);
                }
            }
        }
    }
}

async fn watch_session_states(
    work: &mut Work,
    mut tell: impl FnMut(Option<&mut Shown>),
) -> LinkError {
    let mut shown = Shown::default();
    let mut have_stream = false;
    let mut feedback = CommentArrivals::default();
    loop {
        let event = if have_stream {
            work.next_with_keepalive().await
        } else {
            work.next_timed().await
        };
        match event {
            Ok(Event::SessionStates { sessions }) => {
                have_stream = true;
                shown.session_states = sessions;
                tell(Some(&mut shown));
            }
            Ok(Event::PullRequestCommentStates { pulls })
                if work.version >= tsumugi_protocol::PULL_REQUEST_COMMENTS =>
            {
                have_stream = true;
                shown.new_pull_feedback = feedback.take(pulls);
                if !shown.new_pull_feedback.is_empty() {
                    tell(Some(&mut shown));
                }
            }
            Ok(_) => {}
            Err(error) => return error,
        }
    }
}
