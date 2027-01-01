use super::*;

/// What the work host shows, as the phone keeps it.
#[derive(Debug, Default)]
pub struct Shown {
    pub(crate) review_supported: bool,
    pub(crate) picture_version: Option<tsumugi_protocol::Version>,
    pub(crate) bot_edit_supported: bool,
    pub(crate) connector_login_supported: bool,
    pub(crate) slack_supported: bool,
    pub(crate) secrets_supported: bool,
    pub(crate) cross_project_read_supported: bool,
    pub(crate) bot_mcp_supported: bool,
    pub(crate) event_triggers_supported: bool,
    pub(crate) effort_supported: bool,
    pub(crate) terminal_console_supported: bool,
    pub(super) terminals_changed: bool,
    pub(crate) console_supported: bool,
    pub(crate) console_input_supported: bool,
    pub(crate) reads_linked_pulls: bool,
    pub(crate) reads_pull_feedback: bool,
    pub(crate) can_edit_predecessors: bool,
    pub(crate) new_pull_feedback: Vec<PullRequest>,
    pub(super) work: WorkSnapshot,
    pub(super) session_states: Option<Vec<SessionState>>,
    pub(super) session: Option<String>,
    /// How many of its last messages are wanted of a conversation scrolled
    /// back in, by its session, while that is open.
    pub(super) earlier: Option<(String, usize)>,
    pub(super) asked: Option<Sight>,
    /// Whether the Overview is in sight, with its usage and linked pull requests.
    pub(super) usage: bool,
    pub(super) issue_pulls: BTreeSet<String>,
    /// Whether the open session's details sheet shows its account's usage.
    pub(super) session_usage: bool,
    pub(crate) machine_ports: bool,
    pub(super) task_usage: Option<String>,
    pub(super) reads_task_usage: bool,
    pub(super) notifications_only: bool,
    pub(super) auto_nudge_supported: bool,
    pub(super) reads_questions: bool,
    pub(super) reply_dismiss_supported: bool,
    pub(super) side_chat_supported: bool,
    pub(super) take_queued: bool,
    pub(super) syncing: bool,
    pub(super) paused: bool,
    pub(super) detail_changed: bool,
    pub(super) board_changed: bool,
}

#[derive(Debug, PartialEq)]
pub enum Next {
    Nothing,
    Tell,
    Ask(Box<Request>),
}

impl Shown {
    pub fn take(&mut self, event: Event) -> Next {
        match event {
            Event::Snapshot(work) => {
                self.work = *work;
                self.syncing = false;
                self.terminals_changed = true;
                self.board_changed = true;
                self.detail_changed = true;
            }
            Event::Patch(_) if self.syncing => return Next::Nothing,
            Event::Patch(patch) if patch.seq == self.work.seq.next() => {
                let before = self.conversation_id().map(str::to_owned);
                let standing = self.selected_session().map(sessions::detail_standing);
                let command_context = self.selected_session().map(sessions::command_sight);
                for change in patch.changes {
                    self.terminals_changed |= matches!(&change, Change::Tree(_));
                    self.board_changed |= matches!(
                        &change,
                        Change::Tree(_)
                            | Change::PullRequestInbox(_)
                            | Change::Details(DetailsChange::TaskUsage { .. })
                    );
                    self.detail_changed |= match &change {
                        Change::Details(
                            DetailsChange::Transcript { session, .. }
                            | DetailsChange::TranscriptAppend { session, .. }
                            | DetailsChange::Context { session, .. }
                            | DetailsChange::Ports { session, .. }
                            | DetailsChange::Timeline { session, .. }
                            | DetailsChange::TimelineRollup { session, .. }
                            | DetailsChange::Suggestions { session, .. }
                            | DetailsChange::EndedCodes { session, .. }
                            | DetailsChange::SessionLeft { session },
                        ) => self.session.as_ref() == Some(session),
                        Change::Details(DetailsChange::Conversation {
                            session,
                            conversation,
                        }) => {
                            self.session.as_ref() == Some(session)
                                && self
                                    .work
                                    .details
                                    .sessions
                                    .get(session)
                                    .and_then(|read| read.conversation.as_ref())
                                    .is_none_or(|read| {
                                        read.id != conversation.id
                                            || read.stats.tokens != conversation.stats.tokens
                                            || read.stats.context != conversation.stats.context
                                            || read.stats.context_used
                                                != conversation.stats.context_used
                                            || read.stats.model != conversation.stats.model
                                            || read.stats.effort != conversation.stats.effort
                                            || read.stats.token_pricing
                                                != conversation.stats.token_pricing
                                    })
                        }
                        Change::Details(DetailsChange::Links { session, links }) => {
                            self.session.as_ref() == Some(session)
                                && links.agents
                                    != self
                                        .work
                                        .details
                                        .sessions
                                        .get(session)
                                        .and_then(|read| read.links.as_ref())
                                        .map(|links| links.agents.as_slice())
                                        .unwrap_or_default()
                        }
                        Change::Prompt(PromptChange::Commands { .. }) => self.session.is_some(),
                        _ => false,
                    };
                    self.work.apply(change);
                }
                self.detail_changed |=
                    standing != self.selected_session().map(sessions::detail_standing);
                self.detail_changed |= before.as_deref() != self.conversation_id();
                self.detail_changed |=
                    command_context != self.selected_session().map(sessions::command_sight);
                self.work.seq = patch.seq;
            }
            Event::Patch(patch) if patch.seq <= self.work.seq => return Next::Nothing,
            Event::Patch(_) => return self.resync(),
            _ => return Next::Nothing,
        }
        self.update_sight()
    }

    pub(super) fn resync(&mut self) -> Next {
        self.syncing = true;
        Next::Ask(Box::new(Request::Snapshot))
    }

    pub fn select(&mut self, session: Option<String>) -> Next {
        // A watch can coalesce closing and reopening the same session. The
        // phone has already cleared its detail even if the id is unchanged.
        self.session = session;
        self.detail_changed = true;
        if self.syncing {
            return Next::Nothing;
        }
        self.update_sight()
    }

    /// Declare whether the Overview is reading agent and system usage.
    pub fn show_usage(&mut self, shown: bool) -> Next {
        if self.usage == shown {
            return Next::Nothing;
        }
        self.usage = shown;
        if self.syncing {
            return Next::Nothing;
        }
        self.update_sight()
    }

    pub(super) fn show_issue_pulls(&mut self, issues: BTreeSet<String>) -> Next {
        if !self.reads_linked_pulls || self.issue_pulls == issues {
            return Next::Nothing;
        }
        self.issue_pulls = issues;
        if self.syncing {
            return Next::Nothing;
        }
        self.update_sight()
    }

    /// Declare whether the open session's details sheet is reading the usage
    /// of the account the session runs in.
    pub fn show_session_usage(&mut self, shown: bool) -> Next {
        if self.session_usage == shown {
            return Next::Nothing;
        }
        self.session_usage = shown;
        if self.syncing {
            return Next::Nothing;
        }
        self.update_sight()
    }

    /// Read a conversation from further back: how many of its last messages
    /// are wanted, with its session.
    pub(super) fn show_earlier(&mut self, earlier: Option<(String, usize)>) -> Next {
        if self.earlier == earlier {
            return Next::Nothing;
        }
        self.earlier = earlier;
        if self.syncing {
            return Next::Nothing;
        }
        self.update_sight()
    }

    pub(super) fn show_task_usage(&mut self, task: Option<String>) -> Next {
        if !self.reads_task_usage || self.task_usage == task {
            return Next::Nothing;
        }
        self.task_usage = task;
        if self.syncing {
            return Next::Nothing;
        }
        self.update_sight()
    }

    /// The account the open session runs in, when its agent has usage limits
    /// to tell.
    pub(crate) fn session_account(&self) -> Option<Account> {
        let session = self.selected_session()?;
        self.work
            .agents
            .of(session.agent)
            .is_some_and(|facts| facts.usage_limits)
            .then(|| Account {
                agent: session.agent,
                home: session.home.clone(),
            })
    }

    pub(super) fn set_paused(&mut self, paused: bool) -> Next {
        self.paused = paused;
        self.board_changed |= !paused;
        self.detail_changed = true;
        if self.syncing {
            return Next::Nothing;
        }
        self.update_sight()
    }

    pub(super) fn update_sight(&mut self) -> Next {
        if self.notifications_only {
            return Next::Tell;
        }
        if self.paused {
            return self.watch_sight(Sight::default());
        }
        let mut wanted = sight(
            self.session.clone(),
            sessions::conversations(&self.work),
            self.usage,
        );
        if self.machine_ports {
            wanted.all_ports = true;
            wanted.details = true;
            wanted.system.get_or_insert(UsageSettings::NONE);
        }
        if let Some((session, messages)) = &self.earlier
            && let Some(tail) = wanted.tails.get_mut(session)
            && self.session.as_ref() == Some(session)
        {
            *tail = *messages.max(tail);
        }
        wanted.commands = self.selected_session().map(sessions::command_sight);
        if self.reads_task_usage {
            wanted.task_usage.clone_from(&self.task_usage);
        }
        if self.reads_linked_pulls {
            wanted.linked_pulls.overview = self.usage;
            wanted.linked_pulls.pulls = self
                .issue_pulls
                .iter()
                .filter_map(|id| self.work.tree.linked_pulls.get(id))
                .flatten()
                .map(|pull| pull.key.clone())
                .collect();
        }
        // Only this account is read, not every login the Overview lists.
        wanted.usage = self.session_usage.then(|| self.session_account()).flatten();
        self.watch_sight(wanted)
    }

    fn watch_sight(&mut self, wanted: Sight) -> Next {
        if self.asked.as_ref() == Some(&wanted) {
            return Next::Tell;
        }
        self.asked = Some(wanted.clone());
        Next::Ask(Box::new(Request::Watch(Box::new(wanted))))
    }

    pub(crate) fn selected_session(&self) -> Option<&Session> {
        self.session
            .as_deref()
            .and_then(|id| sessions::find(&self.work, id))
    }

    fn conversation_id(&self) -> Option<&str> {
        self.selected_session()
            .map(|session| session.session_id.as_str())
    }

    pub fn work(&self) -> &WorkSnapshot {
        &self.work
    }

    pub(crate) fn entries(&self) -> Vec<SessionEntry> {
        let mut entries = sessions::sessions_with_questions(&self.work, self.reads_questions);
        if self.auto_nudge_supported {
            for entry in &mut entries {
                entry.can_auto_nudge =
                    entry.code.is_some() && entry.state != "sleeping" && entry.state != "exited";
            }
        }
        entries
    }

    pub fn notification_sessions(&self) -> Option<Vec<SessionEntry>> {
        if let Some(states) = &self.session_states {
            Some(sessions::notification_sessions(states))
        } else {
            self.work.tree.listed.as_ref().map(|_| self.entries())
        }
    }

    pub(crate) fn board(&self) -> Board {
        let mut board = crate::issues::board(
            &self.work,
            self.reads_linked_pulls,
            self.reads_pull_feedback,
            self.can_edit_predecessors,
        );
        if !self.reply_dismiss_supported {
            for need in &mut board.overview.needs_you {
                need.can_dismiss_reply = false;
            }
        }
        board
    }

    pub(crate) fn take_terminals(
        &mut self,
        previous: Option<&[sessions::TerminalEntry]>,
    ) -> Option<Vec<sessions::TerminalEntry>> {
        if !self.terminal_console_supported
            || (!std::mem::take(&mut self.terminals_changed) && previous.is_some())
        {
            return None;
        }
        let entries = sessions::terminals(&self.work);
        (previous != Some(entries.as_slice())).then_some(entries)
    }

    pub(crate) fn take_board(&mut self) -> Option<Board> {
        std::mem::take(&mut self.board_changed).then(|| self.board())
    }

    /// An absent detail after a change clears a session no longer listed.
    pub fn take_detail(&mut self) -> Option<Option<SessionDetail>> {
        std::mem::take(&mut self.detail_changed).then(|| {
            self.session.as_deref().and_then(|id| {
                let mut detail = sessions::detail(&self.work, id, self.side_chat_supported)?;
                detail.editable_ids = sessions::editable_ids(&self.work, id, self.take_queued);
                Some(detail)
            })
        })
    }
}

/// How many of the last messages of a conversation the phone first reads.
pub(crate) const TAIL: usize = 200;

pub(super) fn sight(
    session: Option<String>,
    mut conversations: BTreeSet<String>,
    usage: bool,
) -> Sight {
    conversations.extend(session.iter().cloned());
    // Suggested prompts are asked for the sessions whose conversation is read;
    // a host that does not know them reads the sight as it did before.
    let suggestions = conversations.clone();
    // Hosts sample system usage only with details open. A session alone
    // needs its details without sampling the machine's resources.
    let details = session.is_some() || usage;
    Sight {
        details,
        ports: session.is_some(),
        subagents: session.is_some(),
        session,
        tails: conversations.iter().map(|id| (id.clone(), TAIL)).collect(),
        conversations,
        suggestions,
        agents: usage,
        system: details.then(|| {
            if usage {
                UsageSettings::default()
            } else {
                UsageSettings::NONE
            }
        }),
        ..Sight::default()
    }
}
