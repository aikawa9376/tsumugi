use serde::{Deserialize, Serialize};

/// A version of the work protocol, raised only when what is sent changes
/// shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Version(pub u32);

/// The first work protocol with private phone-guided login asks.
pub const PHONE_LOGIN: Version = Version(21);

/// The first work protocol with the ask that answers a question with options.
pub const QUESTION_ANSWER: Version = Version(22);

/// The first work protocol with the ask that lists the profiles whose agent
/// has usage limits.
pub const PROFILE_USAGE: Version = Version(23);

/// The first work protocol with the ask that answers every question of a call,
/// the ones that take several options among them.
pub const QUESTIONS_ANSWER: Version = Version(24);

/// The first work protocol with a passive session-state stream.
pub const SESSION_STATES: Version = Version(25);

/// The first work protocol whose schedules can be a memory tidy. A host sends
/// an older window the rest of the schedules, since it cannot read one.
pub const TIDY_SCHEDULE: Version = Version(26);

/// The first work protocol with the ask that sends a session's queued
/// messages now.
pub const QUEUE_NOW: Version = Version(27);

/// The first work protocol whose issues can be taken off the lists. A host
/// leaves the issues taken off out of the work it sends an older peer, which
/// has no flag to tell them by.
pub const ISSUE_HIDE: Version = Version(28);

/// The first work protocol with the ask that marks an issue done by hand. A
/// host that does not speak it is never sent the ask, which it could not read.
pub const ISSUE_DONE: Version = Version(29);

/// The first work protocol with the ask that turns on and off the switch to a
/// new Home Chat after a tidy. A client that does not speak it is never sent
/// the ask, which a host could not read.
pub const HOME_CHAT_RESET: Version = Version(30);

/// The first work protocol whose issues and the leaders of its tasks name the
/// session that requested the task, and the session that holds its reports.
/// An older host names none, which a client reads as a task nobody requested.
pub const TASK_REQUESTER: Version = Version(31);

/// The first work protocol whose transcripts are sent on by what was added to
/// them, as `DetailsChange::TranscriptAppend` tells. A host sends an older
/// window every transcript whole, which it cannot take an append to.
pub const TRANSCRIPT_APPEND: Version = Version(32);

/// The first work protocol whose windows can ask for the suggested prompts of
/// the sessions they name, which `DetailsChange::Suggestions` tells. A host
/// sends an older window none, which it cannot read.
pub const SUGGESTIONS: Version = Version(33);

/// The first work protocol with a session's turn snapshots and rewind asks.
pub const TURN_SNAPSHOTS: Version = Version(34);

/// The first work protocol with the ask that keeps a file of any kind. A
/// client does not send it to a host that does not speak it, which could not
/// read it.
pub const KEEP_FILE: Version = Version(35);

/// The first work protocol whose details of a session carry the rollup of the
/// sessions and tasks below it, which `DetailsChange::TimelineRollup` tells. A
/// host sends an older window none, which it cannot read.
pub const TIMELINE_ROLLUP: Version = Version(36);

/// The first work protocol whose details of a session carry the request of the
/// permission dialog it waits on, which `DetailsChange::Permission` tells, and
/// with the ask that answers it. A host sends an older window no request, and a
/// client does not send the ask to a host that does not speak it.
pub const PERMISSION_ANSWER: Version = Version(37);

/// The first work protocol with the asks for a change's review guide.
pub const REVIEW_GUIDE: Version = Version(38);

/// The first work protocol whose session details carry active choice questions.
pub const QUESTION_DETAILS: Version = Version(39);

/// The first work protocol whose session-state stream carries active choice questions.
pub const QUESTION_STATES: Version = Version(40);

/// The first work protocol with the Android session review asks.
pub const REVIEW_MOBILE: Version = Version(41);

/// The first work protocol with schedules that address a bot. Older clients
/// receive the schedules they can read.
pub const BOT_SCHEDULE: Version = Version(42);

/// The first version with cache-write counts and the consumption of tasks.
pub const SESSION_USAGE: Version = Version(43);

/// The first work protocol with the read-only gate and review readiness ask.
pub const READINESS: Version = Version(44);

/// The first work protocol with the ask that sets a worktree's pin. An older
/// host's standings still tell a client which worktrees are locked.
pub const WORKTREE_PIN: Version = Version(45);

/// The first work protocol with linked pull requests, their refresh demand
/// and the write to request reviewers.
pub const PULL_REQUEST_HANDOFF: Version = Version(46);

/// The first work protocol with the pull request comment inbox and handoff.
pub const PULL_REQUEST_COMMENTS: Version = Version(47);

/// The first work protocol with the ask that reads a bot's connectors and
/// the script that signs one in.
pub const BOT_CONNECTORS: Version = Version(48);

/// The first work protocol with the ask that tells whether a bot has a Home
/// Chat that runs or would be resumed. A client does not send it to a host
/// that does not speak it, which could not read it.
pub const BOT_HOME_CHAT: Version = Version(49);
/// The first work protocol that checks the baseline of a bot edit.
pub const BOT_EDIT_CHECKED: Version = Version(50);

/// The first work protocol with an ordered display watch acknowledgment.
pub const DISPLAY_WATCH_BARRIER: Version = Version(51);

/// The first work protocol with asks to read and change the default Obsidian Vault.
pub const OBSIDIAN_VAULT: Version = Version(53);

/// Catch Up support must also be advertised explicitly, since version 57
/// shipped before the reserved version 54 was implemented.
pub const CATCH_UP: Version = Version(54);

/// Curated work-machine settings for Android must also be advertised explicitly,
/// since version 57 shipped before the reserved version 55 was implemented.
pub const MOBILE_SETTINGS: Version = Version(55);

/// The first work protocol with concurrent task warnings in readiness.
pub const TASK_OVERLAPS: Version = Version(57);

/// Merge readiness for the Android app must also be advertised explicitly,
/// since version 57 shipped before version 58 was implemented.
pub const MOBILE_READINESS: Version = Version(58);

/// Signing in to a bot's connectors from the window, by asks that keep the
/// client, begin the login and finish it, must also be advertised explicitly,
/// since version 58 shipped before version 59 was implemented.
pub const BOT_CONNECTOR_LOGIN: Version = Version(59);

/// Editing the predecessors of an issue from the window and the phone, with
/// the check that they were not changed elsewhere meanwhile, must also be
/// advertised explicitly, since version 60 is held for another change and 61
/// is spoken without it.
pub const ISSUE_AFTER_EDIT: Version = Version(61);

/// The asks that list, read, install, update, search for, fetch and delete
/// the skills on the work machine. Like 59 and 61 they are used only with a
/// host that advertised this version itself, since a peer that negotiated a
/// newer one without it could not read them.
pub const SKILLS: Version = Version(62);

/// Keeping general MCP servers on the work host, with the asks that read the
/// list, save it and search the registry, must also be advertised explicitly,
/// since version 63 is held for another change and 62 and 61 are spoken
/// without it.
pub const MCP_SERVERS: Version = Version(64);

/// Resuming a review on another device: the shared reading position, the
/// changes since the confirmed review point and the comment history. Used only
/// with a host that advertised this version itself, since version 65 is held
/// for another change and 64 and below are spoken without it.
pub const REVIEW_RESUME: Version = Version(66);

/// Choosing a model by what its provider says of it, and the reasoning effort
/// it takes, from the phone: the efforts of each model, of each profile's agent
/// and of a worker tier, and the effort of a Claude profile and of a bot. Used
/// only with a host that advertised this version itself, since version 67 is
/// held for another change and 66 and below are spoken without it.
pub const MOBILE_EFFORT: Version = Version(68);

/// Pausing a working session from the phone and reading the screen of its
/// console, with the few keys that free a session that stands still. Used only
/// with a host that advertised this version itself, since version 67 is held
/// for another change and 66 and below are spoken without it.
pub const SESSION_CONSOLE: Version = Version(69);

/// Reading a review as its uncommitted changes alone, and telling the phone
/// what the worktree's change is compared with. Used only with a host that
/// advertised this version itself, since version 67 is held for another change
/// and 66 and below are spoken without it.
pub const REVIEW_SCOPE: Version = Version(70);

pub const MCP_OAUTH: Version = Version(71);
pub const CI_FAILURES: Version = Version(72);

/// The first work protocol that tells of the starts the usage guard holds and
/// takes their answers. 73 and 74 are held for other changes. A host leaves
/// held starts out of the work it sends an older peer.
pub const HELD_STARTS: Version = Version(75);

/// Letting a bot read how every project stands. Used only with a host that
/// advertised this version itself, since versions below it are
/// spoken without it.
pub const BOT_CROSS_PROJECT_READ: Version = Version(76);

/// Reading the words of a scheduled run's report. Used only with a host that
/// advertised this version itself, since versions below it are
/// spoken without it.
pub const REPORTS: Version = Version(77);

/// Starting a bot on an event from outside. Used only with a host that
/// advertised this version itself, since versions below it are
/// spoken without it.
pub const EVENT_TRIGGERS: Version = Version(78);

/// Correcting what a phone heard with a model on the work host. Used only
/// with a host that advertised this version itself, since versions below it
/// are spoken without it.
pub const VOICE_INPUT: Version = Version(79);

/// Reading the summary of an ended session, and being told which codes in a
/// conversation are of ended ones. Asked only of a host that advertised this
/// version itself, since versions below it are spoken without it.
pub const ENDED_SESSIONS: Version = Version(80);

/// Asking the work host for a summary a model writes of an ended session.
/// Asked only of a host that advertised this version itself, since versions
/// below it are spoken without it.
pub const ENDED_SUMMARIES: Version = Version(81);

/// Settling the lesson candidates Catch Up offers. Used only with a host
/// that advertised this version itself, since versions below it are spoken
/// without it.
pub const LESSONS: Version = Version(82);
pub const USAGE_ESTIMATES: Version = Version(85);
/// Shell activity and requests to end a shell only if it is still idle.
pub const SHELL_ACTIVITY: Version = Version(86);
/// Ordered fallback lists in the machine settings a phone edits.
pub const ORDERED_FALLBACKS: Version = Version(87);
/// The first version with Slack DM settings.
pub const BOT_SLACK: Version = Version(88);
/// The first version with per-project Secrets and Variables.
pub const PROJECT_SECRETS: Version = Version(89);
/// The first version that keeps a server's scope and turns a server on or off
/// for a bot. An older host drops the scope a save carries.
pub const BOT_MCP_SERVERS: Version = Version(91);

/// The first version whose client asks a bot by its address, for a phone's
/// home screen widget, and whose session states name a Home Chat's bot.
pub const BOT_WIDGET: Version = Version(92);
pub const BOT_SIDE_CHAT: Version = Version(93);
pub const AGENT_USAGE_GUARD: Version = Version(94);
pub const REPLY_WAIT_DISMISS: Version = Version(95);
/// The first version whose schedules can be one-time. A host leaves those out
/// of what it sends an older peer, which cannot read their cadence.
pub const ONCE_SCHEDULE: Version = Version(96);
/// The first host that takes SetBotPicture and ReadBotPicture.
pub const BOT_PICTURES: Version = Version(97);
pub const BOT_DRAWING: Version = Version(99);
pub const SESSION_CONSOLE_INPUT: Version = Version(100);
/// Checking and replacing a GitHub skill.
pub const SKILL_UPDATES: Version = Version(101);
/// Taking a single waiting message back from the host.
pub const TAKE_QUEUED: Version = Version(102);
pub const AUTO_NUDGE: Version = Version(103);
/// Named presets in place of worker tiers and the leader's settings.
pub const PRESETS: Version = Version(104);
pub const VIEWER_FILES: Version = Version(105);
/// Moving running shells between tabs and the floating panel.
pub const TERMINAL_FLOATING: Version = Version(106);
pub const TERMINAL_NAMES: Version = Version(107);
pub const LAYOUT_TEMPLATES: Version = Version(108);
/// Windows advertise whether they carry commands in each Watch.
pub const WINDOW_COMMANDS: Version = Version(109);
pub const TERMINAL_CONSOLE: Version = Version(110);
pub const TERMINAL_FOREGROUND: Version = Version(111);
pub const WINDOW_LAYOUT: Version = Version(112);

/// An older host ignores the request to end and may reopen the chat.
pub const TIDY_AND_END: Version = Version(84);

/// The versions this build speaks, oldest first.
pub const SPOKEN: &[Version] = &[
    Version(20),
    PHONE_LOGIN,
    QUESTION_ANSWER,
    PROFILE_USAGE,
    QUESTIONS_ANSWER,
    SESSION_STATES,
    TIDY_SCHEDULE,
    QUEUE_NOW,
    ISSUE_HIDE,
    ISSUE_DONE,
    HOME_CHAT_RESET,
    TASK_REQUESTER,
    TRANSCRIPT_APPEND,
    SUGGESTIONS,
    TURN_SNAPSHOTS,
    KEEP_FILE,
    TIMELINE_ROLLUP,
    PERMISSION_ANSWER,
    REVIEW_GUIDE,
    QUESTION_DETAILS,
    QUESTION_STATES,
    REVIEW_MOBILE,
    BOT_SCHEDULE,
    SESSION_USAGE,
    READINESS,
    WORKTREE_PIN,
    PULL_REQUEST_HANDOFF,
    PULL_REQUEST_COMMENTS,
    BOT_CONNECTORS,
    BOT_HOME_CHAT,
    BOT_EDIT_CHECKED,
    DISPLAY_WATCH_BARRIER,
    OBSIDIAN_VAULT,
    CATCH_UP,
    MOBILE_SETTINGS,
    TASK_OVERLAPS,
    MOBILE_READINESS,
    BOT_CONNECTOR_LOGIN,
    ISSUE_AFTER_EDIT,
    SKILLS,
    MCP_SERVERS,
    REVIEW_RESUME,
    MOBILE_EFFORT,
    SESSION_CONSOLE,
    REVIEW_SCOPE,
    MCP_OAUTH,
    CI_FAILURES,
    HELD_STARTS,
    BOT_CROSS_PROJECT_READ,
    REPORTS,
    EVENT_TRIGGERS,
    VOICE_INPUT,
    ENDED_SESSIONS,
    ENDED_SUMMARIES,
    LESSONS,
    TIDY_AND_END,
    USAGE_ESTIMATES,
    SHELL_ACTIVITY,
    ORDERED_FALLBACKS,
    BOT_SLACK,
    PROJECT_SECRETS,
    BOT_MCP_SERVERS,
    BOT_WIDGET,
    BOT_SIDE_CHAT,
    AGENT_USAGE_GUARD,
    REPLY_WAIT_DISMISS,
    ONCE_SCHEDULE,
    BOT_PICTURES,
    BOT_DRAWING,
    SESSION_CONSOLE_INPUT,
    SKILL_UPDATES,
    TAKE_QUEUED,
    AUTO_NUDGE,
    PRESETS,
    VIEWER_FILES,
    TERMINAL_FLOATING,
    TERMINAL_NAMES,
    LAYOUT_TEMPLATES,
    WINDOW_COMMANDS,
    TERMINAL_CONSOLE,
    TERMINAL_FOREGROUND,
    WINDOW_LAYOUT,
];

/// The version two peers work in: the newest both speak, or none.
pub fn agree(ours: &[Version], theirs: &[Version]) -> Option<Version> {
    ours.iter().filter(|v| theirs.contains(v)).max().copied()
}

/// What a work host says first on every connection, before it is asked
/// anything. Its shape is the same in every version, so any window can judge
/// any work host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
    pub speaks: Vec<Version>,
    pub build: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoint: Option<crate::RemoteEndpoint>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal: Option<crate::RemoteEndpoint>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mutation_epoch: Option<u64>,
}

impl Hello {
    pub fn supports_window_layout(&self, negotiated: Version) -> bool {
        negotiated >= WINDOW_LAYOUT && self.speaks.contains(&WINDOW_LAYOUT)
    }

    pub fn supports_terminal_names(&self, negotiated: Version) -> bool {
        negotiated >= TERMINAL_NAMES && self.speaks.contains(&TERMINAL_NAMES)
    }

    pub fn supports_terminal_foreground(&self, negotiated: Version) -> bool {
        negotiated >= TERMINAL_FOREGROUND && self.speaks.contains(&TERMINAL_FOREGROUND)
    }

    pub fn supports_layout_templates(&self, negotiated: Version) -> bool {
        negotiated >= LAYOUT_TEMPLATES && self.speaks.contains(&LAYOUT_TEMPLATES)
    }

    pub fn supports_terminal_floating(&self, negotiated: Version) -> bool {
        negotiated >= TERMINAL_FLOATING && self.speaks.contains(&TERMINAL_FLOATING)
    }

    pub fn supports_bot_mcp_servers(&self, negotiated: Version) -> bool {
        negotiated >= BOT_MCP_SERVERS && self.speaks.contains(&BOT_MCP_SERVERS)
    }

    pub fn supports_bot_side_chat(&self, negotiated: Version) -> bool {
        negotiated >= BOT_SIDE_CHAT && self.speaks.contains(&BOT_SIDE_CHAT)
    }

    pub fn supports_reply_wait_dismiss(&self, negotiated: Version) -> bool {
        negotiated >= REPLY_WAIT_DISMISS && self.speaks.contains(&REPLY_WAIT_DISMISS)
    }

    pub fn supports_bot_widget(&self, negotiated: Version) -> bool {
        negotiated >= BOT_WIDGET && self.speaks.contains(&BOT_WIDGET)
    }

    pub fn supports_tidy_and_end(&self, negotiated: Version) -> bool {
        negotiated >= TIDY_AND_END && self.speaks.contains(&TIDY_AND_END)
    }

    pub fn supports_catch_up(&self, negotiated: Version) -> bool {
        negotiated >= CATCH_UP && self.speaks.contains(&CATCH_UP)
    }

    pub fn supports_mobile_settings(&self, negotiated: Version) -> bool {
        negotiated >= MOBILE_SETTINGS && self.speaks.contains(&MOBILE_SETTINGS)
    }

    pub fn supports_mobile_readiness(&self, negotiated: Version) -> bool {
        negotiated >= MOBILE_READINESS && self.speaks.contains(&MOBILE_READINESS)
    }

    pub fn supports_issue_after_edit(&self, negotiated: Version) -> bool {
        negotiated >= ISSUE_AFTER_EDIT && self.speaks.contains(&ISSUE_AFTER_EDIT)
    }

    pub fn supports_skills(&self, negotiated: Version) -> bool {
        negotiated >= SKILLS && self.speaks.contains(&SKILLS)
    }

    pub fn supports_mcp_oauth(&self, negotiated: Version) -> bool {
        negotiated >= MCP_OAUTH && self.speaks.contains(&MCP_OAUTH)
    }

    pub fn supports_mcp_servers(&self, negotiated: Version) -> bool {
        negotiated >= MCP_SERVERS && self.speaks.contains(&MCP_SERVERS)
    }

    pub fn supports_review_resume(&self, negotiated: Version) -> bool {
        negotiated >= REVIEW_RESUME && self.speaks.contains(&REVIEW_RESUME)
    }

    pub fn supports_mobile_effort(&self, negotiated: Version) -> bool {
        negotiated >= MOBILE_EFFORT && self.speaks.contains(&MOBILE_EFFORT)
    }

    pub fn supports_session_console_input(&self, negotiated: Version) -> bool {
        self.supports_session_console(negotiated)
            && negotiated >= SESSION_CONSOLE_INPUT
            && self.speaks.contains(&SESSION_CONSOLE_INPUT)
    }

    pub fn supports_terminal_console(&self, negotiated: Version) -> bool {
        negotiated >= TERMINAL_CONSOLE && self.speaks.contains(&TERMINAL_CONSOLE)
    }

    pub fn supports_session_console(&self, negotiated: Version) -> bool {
        negotiated >= SESSION_CONSOLE && self.speaks.contains(&SESSION_CONSOLE)
    }

    pub fn supports_review_scope(&self, negotiated: Version) -> bool {
        negotiated >= REVIEW_SCOPE && self.speaks.contains(&REVIEW_SCOPE)
    }

    pub fn supports_bot_cross_project_read(&self, negotiated: Version) -> bool {
        negotiated >= BOT_CROSS_PROJECT_READ && self.speaks.contains(&BOT_CROSS_PROJECT_READ)
    }

    pub fn supports_reports(&self, negotiated: Version) -> bool {
        negotiated >= REPORTS && self.speaks.contains(&REPORTS)
    }

    pub fn supports_event_triggers(&self, negotiated: Version) -> bool {
        negotiated >= EVENT_TRIGGERS && self.speaks.contains(&EVENT_TRIGGERS)
    }

    pub fn supports_ended_sessions(&self, negotiated: Version) -> bool {
        negotiated >= ENDED_SESSIONS && self.speaks.contains(&ENDED_SESSIONS)
    }

    pub fn supports_ended_summaries(&self, negotiated: Version) -> bool {
        negotiated >= ENDED_SUMMARIES && self.speaks.contains(&ENDED_SUMMARIES)
    }

    pub fn supports_lessons(&self, negotiated: Version) -> bool {
        negotiated >= LESSONS && self.speaks.contains(&LESSONS)
    }

    pub fn supports_voice_input(&self, negotiated: Version) -> bool {
        negotiated >= VOICE_INPUT && self.speaks.contains(&VOICE_INPUT)
    }

    pub fn supports_bot_connector_login(&self, negotiated: Version) -> bool {
        negotiated >= BOT_CONNECTOR_LOGIN && self.speaks.contains(&BOT_CONNECTOR_LOGIN)
    }
}

/// What a window does with the work host listening.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkHost {
    /// None listens: start one.
    Absent,
    /// Of this build and speaking a version the window does.
    Keep,
    /// One the window cannot work with, of another build, or one that says
    /// nothing: replace it, which ends no session.
    Replace,
}

/// How the work host stands against `build`, from what it said: `said` is
/// `None` where none listens, and `Some(None)` where one listens but says
/// nothing it can be judged by.
pub fn judge(said: Option<Option<&Hello>>, build: &str) -> WorkHost {
    match said {
        None => WorkHost::Absent,
        Some(Some(hello)) if agree(SPOKEN, &hello.speaks).is_some() && hello.build == build => {
            WorkHost::Keep
        }
        Some(_) => WorkHost::Replace,
    }
}

#[cfg(test)]
fn hello(speaks: &[Version], build: &str) -> Hello {
    Hello {
        speaks: speaks.to_vec(),
        build: build.into(),
        endpoint: None,
        terminal: None,
        mutation_epoch: None,
    }
}

#[cfg(test)]
fn peer(speaks: &[Version]) -> Hello {
    hello(speaks, "x")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peers_work_in_the_newest_version_both_speak() {
        let v = Version;
        let cases: &[(&[Version], &[Version], Option<Version>)] = &[
            (&[v(1)], &[v(1)], Some(v(1))),
            (&[v(1), v(2)], &[v(1), v(2), v(3)], Some(v(2))),
            (&[v(2), v(1)], &[v(1), v(2)], Some(v(2))),
            (&[v(1)], &[v(2)], None),
            (&[v(1)], &[], None),
        ];
        for (ours, theirs, want) in cases {
            assert_eq!(agree(ours, theirs), *want, "{ours:?} with {theirs:?}");
        }
    }

    #[test]
    fn a_work_host_of_this_build_speaking_a_shared_version_is_kept() {
        let mut speaks = SPOKEN.to_vec();
        speaks.push(Version(u32::MAX));
        assert_eq!(
            judge(Some(Some(&hello(&speaks, "0.3.0"))), "0.3.0"),
            WorkHost::Keep
        );
    }

    #[test]
    fn a_work_host_of_another_build_or_sharing_no_version_is_replaced() {
        assert_eq!(
            judge(Some(Some(&hello(SPOKEN, "0.2.0"))), "0.3.0"),
            WorkHost::Replace
        );
        assert_eq!(
            judge(Some(Some(&hello(&[Version(u32::MAX)], "0.3.0"))), "0.3.0"),
            WorkHost::Replace
        );
        assert_eq!(judge(Some(None), "0.3.0"), WorkHost::Replace);
    }

    #[test]
    fn where_no_work_host_listens_one_is_started() {
        assert_eq!(judge(None, "0.3.0"), WorkHost::Absent);
    }

    #[test]
    fn a_hello_is_written_as_a_work_host_before_versions_were_shared_wrote_it() {
        assert_eq!(
            crate::encode(&hello(&[Version(1)], "0.3.0")),
            "{\"speaks\":[1],\"build\":\"0.3.0\"}\n"
        );
    }

    #[test]
    fn this_build_speaks_at_least_one_version() {
        assert_eq!(agree(SPOKEN, SPOKEN), SPOKEN.iter().max().copied());
        assert!(agree(SPOKEN, SPOKEN).is_some());
    }
}

#[cfg(test)]
#[test]
fn clients_without_phone_login_can_still_speak_to_the_work_host() {
    assert_eq!(agree(SPOKEN, &[Version(20)]), Some(Version(20)));
    assert_eq!(
        agree(SPOKEN, &[Version(20), PHONE_LOGIN]),
        Some(PHONE_LOGIN)
    );
    assert!(PHONE_LOGIN > Version(20));
}

#[cfg(test)]
#[test]
fn clients_without_question_answers_can_still_speak_to_the_work_host() {
    assert_eq!(
        agree(SPOKEN, &[Version(20), PHONE_LOGIN]),
        Some(PHONE_LOGIN)
    );
    assert_eq!(
        agree(SPOKEN, &[PHONE_LOGIN, QUESTION_ANSWER]),
        Some(QUESTION_ANSWER)
    );
    assert!(QUESTION_ANSWER > PHONE_LOGIN);
}

#[cfg(test)]
#[test]
fn clients_without_the_answer_to_several_questions_can_still_speak_to_the_work_host() {
    assert_eq!(
        agree(SPOKEN, &[QUESTION_ANSWER, PROFILE_USAGE]),
        Some(PROFILE_USAGE)
    );
    assert_eq!(
        agree(SPOKEN, &[PROFILE_USAGE, QUESTIONS_ANSWER]),
        Some(QUESTIONS_ANSWER)
    );
    assert!(QUESTIONS_ANSWER > PROFILE_USAGE);
}

#[cfg(test)]
#[test]
fn clients_without_the_queue_ask_can_still_speak_to_the_work_host() {
    assert_eq!(agree(SPOKEN, &[TIDY_SCHEDULE]), Some(TIDY_SCHEDULE));
    assert!(QUEUE_NOW > TIDY_SCHEDULE);
}

#[cfg(test)]
#[test]
fn clients_without_the_profiles_ask_can_still_speak_to_the_work_host() {
    assert_eq!(
        agree(SPOKEN, &[PHONE_LOGIN, QUESTION_ANSWER]),
        Some(QUESTION_ANSWER)
    );
    assert_eq!(
        agree(SPOKEN, &[QUESTION_ANSWER, PROFILE_USAGE]),
        Some(PROFILE_USAGE)
    );
    assert!(PROFILE_USAGE > QUESTION_ANSWER);
}

#[cfg(test)]
#[test]
fn clients_without_the_new_chat_switch_can_still_speak_to_the_work_host() {
    assert_eq!(agree(SPOKEN, &[ISSUE_DONE]), Some(ISSUE_DONE));
    assert_eq!(
        agree(SPOKEN, &[ISSUE_DONE, HOME_CHAT_RESET]),
        Some(HOME_CHAT_RESET)
    );
    assert!(HOME_CHAT_RESET > ISSUE_DONE);
}

#[cfg(test)]
#[test]
fn clients_without_the_task_requester_can_still_speak_to_the_work_host() {
    assert_eq!(agree(SPOKEN, &[HOME_CHAT_RESET]), Some(HOME_CHAT_RESET));
    assert_eq!(
        agree(SPOKEN, &[HOME_CHAT_RESET, TASK_REQUESTER]),
        Some(TASK_REQUESTER)
    );
    assert!(TASK_REQUESTER > HOME_CHAT_RESET);
}

#[cfg(test)]
#[test]
fn clients_without_transcript_appends_can_still_speak_to_the_work_host() {
    assert_eq!(agree(SPOKEN, &[TASK_REQUESTER]), Some(TASK_REQUESTER));
    assert_eq!(
        agree(SPOKEN, &[TASK_REQUESTER, TRANSCRIPT_APPEND]),
        Some(TRANSCRIPT_APPEND)
    );
    assert!(TRANSCRIPT_APPEND > TASK_REQUESTER);
}

#[cfg(test)]
#[test]
fn clients_without_the_timeline_rollup_can_still_speak_to_the_work_host() {
    assert_eq!(agree(SPOKEN, &[KEEP_FILE]), Some(KEEP_FILE));
    assert_eq!(
        agree(SPOKEN, &[KEEP_FILE, TIMELINE_ROLLUP]),
        Some(TIMELINE_ROLLUP)
    );
    assert!(TIMELINE_ROLLUP > KEEP_FILE);
}

#[cfg(test)]
#[test]
fn clients_without_the_permission_answer_can_still_speak_to_the_work_host() {
    assert_eq!(agree(SPOKEN, &[TIMELINE_ROLLUP]), Some(TIMELINE_ROLLUP));
    assert_eq!(
        agree(SPOKEN, &[TIMELINE_ROLLUP, PERMISSION_ANSWER]),
        Some(PERMISSION_ANSWER)
    );
    assert!(PERMISSION_ANSWER > TIMELINE_ROLLUP);
}

#[cfg(test)]
#[test]
fn clients_without_question_details_can_still_speak_to_the_work_host() {
    assert_eq!(agree(SPOKEN, &[REVIEW_GUIDE]), Some(REVIEW_GUIDE));
    assert_eq!(
        agree(SPOKEN, &[REVIEW_GUIDE, QUESTION_DETAILS]),
        Some(QUESTION_DETAILS)
    );
    assert!(QUESTION_DETAILS > REVIEW_GUIDE);
}

#[cfg(test)]
#[test]
fn session_state_subscribers_can_agree_with_and_without_questions() {
    assert_eq!(
        agree(SPOKEN, &[QUESTION_DETAILS, QUESTION_STATES]),
        Some(QUESTION_STATES)
    );
    assert_eq!(agree(SPOKEN, &[QUESTION_DETAILS]), Some(QUESTION_DETAILS));
    assert!(QUESTION_STATES > QUESTION_DETAILS);
}

#[cfg(test)]
#[test]
fn hosts_and_phones_without_mobile_review_can_still_connect() {
    let old = &[QUESTION_DETAILS, QUESTION_STATES];
    assert_eq!(agree(SPOKEN, old), Some(QUESTION_STATES));
    assert_eq!(agree(old, SPOKEN), Some(QUESTION_STATES));
    assert_eq!(
        agree(SPOKEN, &[QUESTION_STATES, REVIEW_MOBILE]),
        Some(REVIEW_MOBILE)
    );
    assert_eq!(REVIEW_MOBILE, Version(41));
    assert!(
        SPOKEN
            .windows(2)
            .any(|pair| pair == [QUESTION_STATES, REVIEW_MOBILE])
    );
}

#[cfg(test)]
#[test]
fn peers_without_consumption_can_still_speak_to_the_work_host() {
    let old = &[
        REVIEW_GUIDE,
        QUESTION_DETAILS,
        QUESTION_STATES,
        REVIEW_MOBILE,
        BOT_SCHEDULE,
    ];
    assert_eq!(BOT_SCHEDULE, Version(42));
    assert_eq!(agree(SPOKEN, old), Some(BOT_SCHEDULE));
    assert_eq!(agree(old, SPOKEN), Some(BOT_SCHEDULE));
    assert_eq!(
        agree(SPOKEN, &[BOT_SCHEDULE, SESSION_USAGE]),
        Some(SESSION_USAGE)
    );
    assert_eq!(SESSION_USAGE, Version(43));
    assert!(
        SPOKEN
            .windows(2)
            .any(|pair| pair == [BOT_SCHEDULE, SESSION_USAGE])
    );
}

#[cfg(test)]
#[test]
fn readiness_and_worktree_pins_extend_the_consumption_protocol() {
    assert_eq!(READINESS, Version(44));
    assert_eq!(WORKTREE_PIN, Version(45));
    let supported = [
        BOT_SCHEDULE,
        SESSION_USAGE,
        READINESS,
        WORKTREE_PIN,
        PULL_REQUEST_HANDOFF,
        PULL_REQUEST_COMMENTS,
        BOT_CONNECTORS,
        BOT_HOME_CHAT,
        BOT_EDIT_CHECKED,
    ];
    assert!(
        SPOKEN
            .windows(supported.len())
            .any(|versions| versions == supported)
    );
    let consumption = &[BOT_SCHEDULE, SESSION_USAGE];
    assert_eq!(agree(SPOKEN, consumption), Some(SESSION_USAGE));
    assert_eq!(agree(consumption, SPOKEN), Some(SESSION_USAGE));
    assert_eq!(agree(SPOKEN, &[SESSION_USAGE, READINESS]), Some(READINESS));
    assert_eq!(agree(SPOKEN, &[WORKTREE_PIN]), Some(WORKTREE_PIN));
    assert_eq!(
        agree(SPOKEN, &[PULL_REQUEST_HANDOFF]),
        Some(PULL_REQUEST_HANDOFF)
    );
    assert_eq!(
        agree(SPOKEN, &[PULL_REQUEST_COMMENTS]),
        Some(PULL_REQUEST_COMMENTS)
    );
    assert_eq!(BOT_CONNECTORS, Version(48));
    assert_eq!(BOT_HOME_CHAT, Version(49));
    assert_eq!(agree(SPOKEN, &[BOT_CONNECTORS]), Some(BOT_CONNECTORS));
    assert_eq!(agree(SPOKEN, &[BOT_HOME_CHAT]), Some(BOT_HOME_CHAT));
    assert_eq!(BOT_EDIT_CHECKED, Version(50));
    assert_eq!(agree(SPOKEN, &[BOT_EDIT_CHECKED]), Some(BOT_EDIT_CHECKED));
}

#[cfg(test)]
#[test]
fn an_ordered_display_watch_barrier_requires_version_51() {
    assert_eq!(DISPLAY_WATCH_BARRIER, Version(51));
    assert_eq!(
        agree(SPOKEN, &[BOT_EDIT_CHECKED, DISPLAY_WATCH_BARRIER]),
        Some(DISPLAY_WATCH_BARRIER)
    );
}

#[cfg(test)]
#[test]
fn obsidian_vault_asks_extend_the_protocol_without_displacing_older_peers() {
    assert_eq!(OBSIDIAN_VAULT, Version(53));
    assert_eq!(agree(SPOKEN, &[BOT_EDIT_CHECKED]), Some(BOT_EDIT_CHECKED));
    assert_eq!(
        agree(SPOKEN, &[BOT_EDIT_CHECKED, OBSIDIAN_VAULT]),
        Some(OBSIDIAN_VAULT)
    );
}

#[cfg(test)]
#[test]
fn catch_up_requires_an_exact_advertisement_even_if_both_peers_speak_57() {
    let old = hello(&[TASK_OVERLAPS], "old");
    assert_eq!(agree(SPOKEN, &old.speaks), Some(TASK_OVERLAPS));
    assert!(!old.supports_catch_up(TASK_OVERLAPS));
    let new = Hello {
        speaks: SPOKEN.to_vec(),
        ..old
    };
    assert!(new.supports_catch_up(TASK_OVERLAPS));
    assert!(new.supports_catch_up(CATCH_UP));
    assert!(!new.supports_catch_up(OBSIDIAN_VAULT));
}

#[cfg(test)]
#[test]
fn mobile_settings_requires_an_exact_advertisement_even_if_both_peers_speak_57() {
    let old = hello(&[CATCH_UP, TASK_OVERLAPS], "old");
    assert_eq!(agree(SPOKEN, &old.speaks), Some(TASK_OVERLAPS));
    assert!(!old.supports_mobile_settings(TASK_OVERLAPS));
    let new = Hello {
        speaks: SPOKEN.to_vec(),
        ..old
    };
    assert_eq!(MOBILE_SETTINGS, Version(55));
    assert!(new.supports_mobile_settings(TASK_OVERLAPS));
    assert!(new.supports_mobile_settings(MOBILE_SETTINGS));
    assert!(!new.supports_mobile_settings(CATCH_UP));
}

#[cfg(test)]
#[test]
fn mobile_readiness_requires_an_exact_advertisement_even_if_both_peers_speak_57() {
    let old = hello(&[CATCH_UP, MOBILE_SETTINGS, TASK_OVERLAPS], "old");
    assert_eq!(MOBILE_READINESS, Version(58));
    assert!(SPOKEN.contains(&MOBILE_READINESS));
    assert_eq!(agree(SPOKEN, &old.speaks), Some(TASK_OVERLAPS));
    assert!(!old.supports_mobile_readiness(TASK_OVERLAPS));
    assert!(!old.supports_mobile_readiness(MOBILE_READINESS));
    let new = Hello {
        speaks: SPOKEN.to_vec(),
        ..old
    };
    assert_eq!(agree(SPOKEN, &new.speaks), SPOKEN.last().copied());
    assert!(new.supports_mobile_readiness(MOBILE_READINESS));
    assert!(!new.supports_mobile_readiness(TASK_OVERLAPS));
}

#[cfg(test)]
#[test]
fn bot_connector_login_requires_an_exact_advertisement_even_if_both_peers_speak_58() {
    let old = hello(
        &[CATCH_UP, MOBILE_SETTINGS, TASK_OVERLAPS, MOBILE_READINESS],
        "old",
    );
    assert_eq!(BOT_CONNECTOR_LOGIN, Version(59));
    assert!(SPOKEN.contains(&BOT_CONNECTOR_LOGIN));
    assert_eq!(agree(SPOKEN, &old.speaks), Some(MOBILE_READINESS));
    assert!(!old.supports_bot_connector_login(MOBILE_READINESS));
    assert!(!old.supports_bot_connector_login(BOT_CONNECTOR_LOGIN));
    let new = Hello {
        speaks: SPOKEN.to_vec(),
        ..old
    };
    assert_eq!(agree(SPOKEN, &new.speaks), SPOKEN.last().copied());
    assert!(new.supports_bot_connector_login(BOT_CONNECTOR_LOGIN));
    assert!(!new.supports_bot_connector_login(MOBILE_READINESS));
}

#[cfg(test)]
#[test]
fn editing_predecessors_requires_an_exact_advertisement_even_if_both_peers_speak_59() {
    let old = hello(
        &[
            CATCH_UP,
            MOBILE_SETTINGS,
            TASK_OVERLAPS,
            BOT_CONNECTOR_LOGIN,
        ],
        "old",
    );
    assert_eq!(ISSUE_AFTER_EDIT, Version(61));
    assert!(SPOKEN.contains(&ISSUE_AFTER_EDIT));
    assert_eq!(agree(SPOKEN, &old.speaks), Some(BOT_CONNECTOR_LOGIN));
    assert!(!old.supports_issue_after_edit(BOT_CONNECTOR_LOGIN));
    assert!(!old.supports_issue_after_edit(ISSUE_AFTER_EDIT));
    let new = Hello {
        speaks: SPOKEN.to_vec(),
        ..old
    };
    assert_eq!(agree(SPOKEN, &new.speaks), SPOKEN.last().copied());
    assert!(new.supports_issue_after_edit(ISSUE_AFTER_EDIT));
    assert!(!new.supports_issue_after_edit(BOT_CONNECTOR_LOGIN));
}

#[cfg(test)]
#[test]
fn managing_skills_requires_an_exact_advertisement_even_if_both_peers_speak_61() {
    let old = hello(&[BOT_CONNECTOR_LOGIN, ISSUE_AFTER_EDIT], "old");
    assert_eq!(SKILLS, Version(62));
    assert!(SPOKEN.contains(&SKILLS));
    assert_eq!(agree(SPOKEN, &old.speaks), Some(ISSUE_AFTER_EDIT));
    assert!(!old.supports_skills(ISSUE_AFTER_EDIT));
    assert!(!old.supports_skills(SKILLS));
    let new = Hello {
        speaks: SPOKEN.to_vec(),
        ..old
    };
    assert!(new.supports_skills(SKILLS));
    assert!(!new.supports_skills(ISSUE_AFTER_EDIT));
}

#[cfg(test)]
#[test]
fn mcp_servers_require_an_exact_advertisement_even_if_both_peers_speak_62() {
    let old = hello(&[BOT_CONNECTOR_LOGIN, ISSUE_AFTER_EDIT, SKILLS], "old");
    assert_eq!(MCP_SERVERS, Version(64));
    assert!(SPOKEN.contains(&MCP_SERVERS));
    assert_eq!(agree(SPOKEN, &old.speaks), Some(SKILLS));
    assert!(old.supports_skills(SKILLS));
    assert!(!old.supports_mcp_servers(SKILLS));
    assert!(!old.supports_mcp_servers(MCP_SERVERS));
    let new = Hello {
        speaks: SPOKEN.to_vec(),
        ..old
    };
    assert_eq!(agree(SPOKEN, &new.speaks), SPOKEN.last().copied());
    assert!(new.supports_mcp_servers(MCP_SERVERS));
    assert!(new.supports_skills(MCP_SERVERS));
    assert!(!new.supports_mcp_servers(SKILLS));
}

#[cfg(test)]
#[test]
fn review_resume_requires_an_exact_advertisement_even_if_both_peers_speak_64() {
    let old = hello(&[ISSUE_AFTER_EDIT, SKILLS, MCP_SERVERS], "old");
    assert_eq!(REVIEW_RESUME, Version(66));
    assert!(SPOKEN.contains(&REVIEW_RESUME));
    assert_eq!(agree(SPOKEN, &old.speaks), Some(MCP_SERVERS));
    assert!(!old.supports_review_resume(MCP_SERVERS));
    assert!(!old.supports_review_resume(REVIEW_RESUME));
    let new = Hello {
        speaks: SPOKEN.to_vec(),
        ..old
    };
    assert_eq!(agree(SPOKEN, &new.speaks), SPOKEN.last().copied());
    assert!(new.supports_review_resume(REVIEW_RESUME));
    assert!(!new.supports_review_resume(MCP_SERVERS));
}

#[cfg(test)]
#[test]
fn mobile_efforts_require_an_exact_advertisement_even_if_both_peers_speak_66() {
    let old = hello(&[SKILLS, MCP_SERVERS, REVIEW_RESUME], "old");
    assert_eq!(MOBILE_EFFORT, Version(68));
    assert!(SPOKEN.contains(&MOBILE_EFFORT));
    assert_eq!(agree(SPOKEN, &old.speaks), Some(REVIEW_RESUME));
    assert!(!old.supports_mobile_effort(REVIEW_RESUME));
    assert!(!old.supports_mobile_effort(MOBILE_EFFORT));
    let new = Hello {
        speaks: SPOKEN.to_vec(),
        ..old
    };
    assert_eq!(agree(SPOKEN, &new.speaks), SPOKEN.last().copied());
    assert!(new.supports_mobile_effort(MOBILE_EFFORT));
    assert!(!new.supports_mobile_effort(REVIEW_RESUME));
}

#[cfg(test)]
#[test]
fn the_session_console_requires_an_exact_advertisement_even_if_both_peers_speak_68() {
    let old = hello(&[SKILLS, MCP_SERVERS, REVIEW_RESUME, MOBILE_EFFORT], "old");
    assert_eq!(SESSION_CONSOLE, Version(69));
    assert!(SPOKEN.contains(&SESSION_CONSOLE));
    assert_eq!(agree(SPOKEN, &old.speaks), Some(MOBILE_EFFORT));
    assert!(!old.supports_session_console(MOBILE_EFFORT));
    assert!(!old.supports_session_console(SESSION_CONSOLE));
    let new = Hello {
        speaks: SPOKEN.to_vec(),
        ..old
    };
    assert!(SPOKEN.contains(&SESSION_CONSOLE));
    assert!(new.supports_session_console(SESSION_CONSOLE));
    assert!(!new.supports_session_console(MOBILE_EFFORT));
}

#[cfg(test)]
#[test]
fn the_review_scope_requires_an_exact_advertisement_even_if_both_peers_speak_69() {
    let old = hello(
        &[
            SKILLS,
            MCP_SERVERS,
            REVIEW_RESUME,
            MOBILE_EFFORT,
            SESSION_CONSOLE,
        ],
        "old",
    );
    assert_eq!(REVIEW_SCOPE, Version(70));
    assert!(SPOKEN.contains(&REVIEW_SCOPE));
    assert_eq!(agree(SPOKEN, &old.speaks), Some(SESSION_CONSOLE));
    assert!(!old.supports_review_scope(SESSION_CONSOLE));
    assert!(!old.supports_review_scope(REVIEW_SCOPE));
    assert!(!old.supports_mcp_oauth(MCP_OAUTH));
    let new = Hello {
        speaks: SPOKEN.to_vec(),
        ..old
    };
    assert_eq!(agree(SPOKEN, &new.speaks), SPOKEN.last().copied());
    assert!(new.supports_mcp_oauth(MCP_OAUTH));
    assert!(!new.supports_mcp_oauth(REVIEW_SCOPE));
    assert!(new.supports_review_scope(REVIEW_SCOPE));
    assert!(!new.supports_review_scope(SESSION_CONSOLE));
}

#[cfg(test)]
#[test]
fn reading_every_project_as_a_bot_requires_an_exact_advertisement_even_if_both_peers_speak_72() {
    let old = hello(&[REVIEW_SCOPE, MCP_OAUTH, CI_FAILURES], "old");
    assert_eq!(BOT_CROSS_PROJECT_READ, Version(76));
    assert_eq!(agree(SPOKEN, &old.speaks), Some(CI_FAILURES));
    assert!(!old.supports_bot_cross_project_read(CI_FAILURES));
    assert!(!old.supports_bot_cross_project_read(BOT_CROSS_PROJECT_READ));
    let new = Hello {
        speaks: SPOKEN.to_vec(),
        ..old
    };
    assert!(new.supports_bot_cross_project_read(BOT_CROSS_PROJECT_READ));
    assert!(!new.supports_bot_cross_project_read(CI_FAILURES));
}

#[cfg(test)]
#[test]
fn a_host_that_speaks_76_still_speaks_75_with_a_peer_that_stops_there() {
    assert_eq!(HELD_STARTS, Version(75));
    let host = hello(SPOKEN, "new");
    let until = |last| {
        let spoken = SPOKEN.iter().copied();
        spoken
            .filter(|version| *version <= last)
            .collect::<Vec<_>>()
    };
    assert_eq!(agree(&until(HELD_STARTS), &host.speaks), Some(HELD_STARTS));
    assert!(!host.supports_bot_cross_project_read(HELD_STARTS));
    assert_eq!(agree(&until(CI_FAILURES), &host.speaks), Some(CI_FAILURES));
    assert_eq!(
        agree(&until(BOT_CROSS_PROJECT_READ), &host.speaks),
        Some(BOT_CROSS_PROJECT_READ)
    );
}

#[cfg(test)]
#[test]
fn reports_require_an_exact_advertisement_even_if_both_peers_speak_72() {
    let later = Version(REPORTS.0 + 1);
    assert_eq!(REPORTS, Version(77));
    assert!(!peer(&[CI_FAILURES, later]).supports_reports(later));
    assert!(peer(&[CI_FAILURES, REPORTS]).supports_reports(REPORTS));
    assert!(!peer(&[CI_FAILURES, REPORTS]).supports_reports(CI_FAILURES));
}

#[cfg(test)]
#[test]
fn event_triggers_require_an_exact_advertisement_even_if_both_peers_speak_76() {
    let old = hello(&[CI_FAILURES, BOT_CROSS_PROJECT_READ], "old");
    assert_eq!(EVENT_TRIGGERS, Version(78));
    assert_eq!(agree(SPOKEN, &old.speaks), Some(BOT_CROSS_PROJECT_READ));
    assert!(!old.supports_event_triggers(BOT_CROSS_PROJECT_READ));
    assert!(!old.supports_event_triggers(EVENT_TRIGGERS));
    let new = Hello {
        speaks: SPOKEN.to_vec(),
        ..old
    };
    assert!(new.supports_event_triggers(EVENT_TRIGGERS));
    assert!(!new.supports_event_triggers(BOT_CROSS_PROJECT_READ));
}

#[cfg(test)]
#[test]
fn correcting_dictation_requires_an_exact_advertisement() {
    let later = Version(VOICE_INPUT.0 + 1);
    assert_eq!(VOICE_INPUT, Version(79));
    assert!(!peer(&[EVENT_TRIGGERS, later]).supports_voice_input(later));
    assert!(peer(SPOKEN).supports_voice_input(VOICE_INPUT));
    assert!(!peer(SPOKEN).supports_voice_input(EVENT_TRIGGERS));
}

#[cfg(test)]
#[test]
fn reading_an_ended_session_requires_an_exact_advertisement() {
    let later = Version(ENDED_SESSIONS.0 + 1);
    assert_eq!(ENDED_SESSIONS, Version(80));
    assert!(!peer(&[VOICE_INPUT, later]).supports_ended_sessions(later));
    assert!(peer(SPOKEN).supports_ended_sessions(ENDED_SESSIONS));
    assert!(!peer(SPOKEN).supports_ended_sessions(VOICE_INPUT));
}

#[cfg(test)]
#[test]
fn summarizing_an_ended_session_requires_an_exact_advertisement() {
    let later = Version(ENDED_SUMMARIES.0 + 1);
    assert_eq!(ENDED_SUMMARIES, Version(81));
    assert!(!peer(&[ENDED_SESSIONS, later]).supports_ended_summaries(later));
    assert!(peer(SPOKEN).supports_ended_summaries(ENDED_SUMMARIES));
    assert!(!peer(SPOKEN).supports_ended_summaries(ENDED_SESSIONS));
}

#[cfg(test)]
#[test]
fn version_82_requires_an_explicit_advertisement_even_when_both_peers_speak_81() {
    let later = Version(LESSONS.0 + 1);
    assert_eq!(LESSONS, Version(82));
    assert!(!peer(&[ENDED_SESSIONS, ENDED_SUMMARIES, later]).supports_lessons(later));
    assert!(peer(SPOKEN).supports_lessons(LESSONS));
    assert!(!peer(SPOKEN).supports_lessons(ENDED_SUMMARIES));
    assert!(!peer(SPOKEN).supports_lessons(ENDED_SESSIONS));
}

#[test]
fn usage_estimates_require_version_85() {
    assert_eq!(USAGE_ESTIMATES, Version(85));
    assert_eq!(agree(SPOKEN, &[USAGE_ESTIMATES]), Some(USAGE_ESTIMATES));
}

#[test]
fn tidy_and_end_needs_protocol_84_advertised_and_negotiated() {
    let mut host = peer(SPOKEN);
    assert_eq!(TIDY_AND_END, Version(84));
    assert!(host.supports_tidy_and_end(TIDY_AND_END));
    assert!(!host.supports_tidy_and_end(LESSONS));
    host.speaks.retain(|v| *v != TIDY_AND_END);
    assert!(!host.supports_tidy_and_end(Version(85)));
}

#[test]
fn shell_activity_is_agreed_only_with_a_capable_peer() {
    assert_eq!(SHELL_ACTIVITY, Version(86));
    assert_eq!(
        agree(SPOKEN, &[USAGE_ESTIMATES, SHELL_ACTIVITY]),
        Some(SHELL_ACTIVITY)
    );
    assert_eq!(agree(SPOKEN, &[USAGE_ESTIMATES]), Some(USAGE_ESTIMATES));
}

#[test]
fn the_mcp_servers_of_a_bot_need_version_91_advertised_and_negotiated() {
    let mut host = peer(SPOKEN);
    assert_eq!(BOT_MCP_SERVERS, Version(91));
    assert!(host.supports_bot_mcp_servers(BOT_MCP_SERVERS));
    assert!(!host.supports_bot_mcp_servers(PROJECT_SECRETS));
    host.speaks.retain(|v| *v != BOT_MCP_SERVERS);
    assert!(!host.supports_bot_mcp_servers(BOT_MCP_SERVERS));
}

#[test]
fn talking_to_a_bot_needs_an_explicit_advertisement() {
    let mut host = peer(SPOKEN);
    let mut peer = host.clone();
    assert_eq!(BOT_SIDE_CHAT, Version(93));
    assert!(peer.supports_bot_side_chat(BOT_SIDE_CHAT));
    assert!(!peer.supports_bot_side_chat(BOT_WIDGET));
    peer.speaks.retain(|v| *v != BOT_SIDE_CHAT);
    assert!(!peer.supports_bot_side_chat(BOT_SIDE_CHAT));
    assert_eq!(BOT_WIDGET, Version(92));
    assert!(host.supports_bot_widget(BOT_WIDGET));
    assert!(!host.supports_bot_widget(PROJECT_SECRETS));
    host.speaks.retain(|v| *v != BOT_WIDGET);
    assert!(!host.supports_bot_widget(BOT_WIDGET));
}

#[test]
fn per_agent_reserves_are_spoken_at_version_94() {
    assert_eq!(AGENT_USAGE_GUARD, Version(94));
    assert!(SPOKEN.contains(&AGENT_USAGE_GUARD));
}

#[test]
fn dismissing_a_reply_wait_needs_version_95_and_an_advertisement() {
    let mut host = peer(SPOKEN);
    assert_eq!(REPLY_WAIT_DISMISS, Version(95));
    assert!(host.supports_reply_wait_dismiss(REPLY_WAIT_DISMISS));
    assert!(!host.supports_reply_wait_dismiss(AGENT_USAGE_GUARD));
    host.speaks.retain(|v| *v != REPLY_WAIT_DISMISS);
    assert!(!host.supports_reply_wait_dismiss(REPLY_WAIT_DISMISS));
}

#[cfg(test)]
#[test]
fn one_time_schedules_are_spoken_at_version_96() {
    assert_eq!(ONCE_SCHEDULE, Version(96));
    assert!(SPOKEN.contains(&ONCE_SCHEDULE));
}

#[cfg(test)]
#[test]
fn console_input_needs_version_100_and_an_advertisement() {
    let mut host = peer(SPOKEN);
    assert_eq!(SESSION_CONSOLE_INPUT, Version(100));
    assert!(host.supports_session_console_input(SESSION_CONSOLE_INPUT));
    assert!(!host.supports_session_console_input(BOT_DRAWING));
    host.speaks.retain(|v| *v != SESSION_CONSOLE_INPUT);
    assert!(!host.supports_session_console_input(SESSION_CONSOLE_INPUT));
    assert!(host.supports_session_console(SESSION_CONSOLE_INPUT));
}

#[cfg(test)]
#[test]
fn moving_a_terminal_requires_version_106_and_an_advertisement() {
    assert!(peer(SPOKEN).supports_terminal_floating(TERMINAL_FLOATING));
    assert!(!peer(SPOKEN).supports_terminal_floating(VIEWER_FILES));
    assert!(!peer(&[VIEWER_FILES]).supports_terminal_floating(TERMINAL_FLOATING));
    let request = crate::Request::SetTerminalFloating {
        id: u128::MAX,
        floating: true,
    };
    assert!(request.mutates());
    assert_eq!(
        crate::decode::<crate::Request>(&crate::encode(&request)).unwrap(),
        request
    );
}

#[cfg(test)]
#[test]
fn terminal_names_require_version_107_and_an_advertisement() {
    assert!(peer(SPOKEN).supports_terminal_names(TERMINAL_NAMES));
    assert!(!peer(SPOKEN).supports_terminal_names(TERMINAL_FLOATING));
    assert!(!peer(&[TERMINAL_FLOATING]).supports_terminal_names(TERMINAL_NAMES));
    for name in [None, Some("開発".into())] {
        let request = crate::Request::RenameTerminal {
            id: u128::MAX,
            name,
        };
        assert!(request.mutates());
        assert_eq!(
            crate::decode::<crate::Request>(&crate::encode(&request)).unwrap(),
            request
        );
    }
}

#[cfg(test)]
#[test]
fn layout_templates_require_108_and_an_advertisement() {
    assert!(peer(SPOKEN).supports_layout_templates(LAYOUT_TEMPLATES));
    assert!(!peer(SPOKEN).supports_layout_templates(TERMINAL_FLOATING));
    assert!(!peer(&[TERMINAL_FLOATING]).supports_layout_templates(LAYOUT_TEMPLATES));
}

#[cfg(test)]
#[test]
fn terminal_console_needs_both_advertisement_and_agreement() {
    assert_eq!(TERMINAL_CONSOLE, Version(110));
    assert!(peer(SPOKEN).supports_terminal_console(TERMINAL_CONSOLE));
    assert!(!peer(SPOKEN).supports_terminal_console(WINDOW_COMMANDS));
    assert!(!peer(&[WINDOW_COMMANDS]).supports_terminal_console(TERMINAL_CONSOLE));
}

#[cfg(test)]
#[test]
fn terminal_foreground_requires_111_and_an_advertisement() {
    assert!(peer(SPOKEN).supports_terminal_foreground(TERMINAL_FOREGROUND));
    assert!(!peer(SPOKEN).supports_terminal_foreground(LAYOUT_TEMPLATES));
    assert!(!peer(&[LAYOUT_TEMPLATES]).supports_terminal_foreground(TERMINAL_FOREGROUND));
    assert!(!crate::Ask::ReadTerminalForeground { id: u128::MAX }.mutates());
}

#[cfg(test)]
#[test]
fn window_layout_requires_112_and_an_advertisement() {
    assert!(peer(SPOKEN).supports_window_layout(WINDOW_LAYOUT));
    assert!(!peer(SPOKEN).supports_window_layout(WINDOW_COMMANDS));
    assert!(!peer(&[WINDOW_COMMANDS]).supports_window_layout(WINDOW_LAYOUT));
}
