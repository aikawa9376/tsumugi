//! The phone's connection to a work machine's work host, through the
//! gateway and over TLS that pins the machine's key: the hello and the
//! versions, the work watched as snapshot and patches, and a reply applied
//! once under its own stamp.

use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use base64::Engine;
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt, BufReader, ReadHalf, WriteHalf};
use tokio::net::TcpStream;
use tokio::sync::watch::Receiver;
use tokio_rustls::client::TlsStream;
use tsumugi_model::config::UsageSettings;
use tsumugi_model::github::PullKey;
use tsumugi_model::{Agent, Session};
use tsumugi_net::{Channel, Remote};
use tsumugi_protocol::client::Frames;
use tsumugi_protocol::{
    Account, Answer, Ask, BotLatestReply, Change, CommandsSight, DISPLAY_WATCH_BARRIER,
    DetailsChange, Event, Hello, KEEP_FILE, MAX_KEPT_FILE_BYTES, MutationStamp, MutationState,
    PERMISSION_ANSWER, PHONE_LOGIN, PROFILE_USAGE, PermissionAnswer, PhoneLoginAsk, PromptChange,
    QUESTION_ANSWER, QUESTIONS_ANSWER, QUEUE_NOW, QuestionAnswer, QuestionReply, RemoteInfo,
    Request, SESSION_STATES, SPOKEN, Seq, SessionState, Sight, Version, WorkSnapshot, agree,
    decode, encode,
};

mod actions;
pub(crate) mod catch_up;
pub(crate) mod connector_login;
pub(crate) mod console;
pub(crate) mod ended;
mod issues;
pub(crate) mod lessons;
pub(crate) mod manage;
pub(crate) mod mcp_servers;
pub(crate) mod readiness;
pub(crate) mod reports;
pub(crate) mod resources;
pub(crate) mod review;
pub(crate) mod settings;
mod shown;
pub(crate) mod skills;
mod transport;
pub(crate) mod voice_input;
mod watch;
pub(crate) mod widget;

#[cfg(test)]
pub(crate) use actions::check_direct;
pub(crate) use actions::from_data_url;
use actions::keep_image;
#[cfg(test)]
use actions::{answer, history_reply, history_request, permission_answer, submit};
pub(crate) use actions::{
    cancel_queued, change_bot, change_project, check_files, delete_schedule, direct_ask,
    dismiss_reply_wait, finish_queued, hold_queued, keep_files, prompt_history, read_pull_feedback,
    send_pull_feedback, set_auto_nudge,
};
pub use actions::{
    open_bot, phone_login, picture, send_answer, send_permission, send_prompt, send_queued_now,
    start_side_chat, usage_profiles,
};
pub use issues::{create_issue, edit_issue, hide_issue, move_issue, order_issue, set_predecessors};
pub(crate) use shown::TAIL;
#[cfg(test)]
use shown::sight;
pub use shown::{Next, Shown};
pub use transport::{LinkError, Work, info, versions};
use transport::{
    apply, check_current, mutation_epoch, not_sent, open_mutation, open_mutation_hello, same_hosts,
    stamp, unknown,
};
#[cfg(test)]
use transport::{greeting, hello, read, read_info};
pub use watch::watch;
pub(crate) use watch::{DisplayPhase, Views, watch_with_mode};
#[cfg(test)]
use watch::{read_until, watch_patches};

use tsumugi_model::references::with_references;

use crate::issues::{Board, PullRequest};
use crate::pull_comments::{
    CommentArrivals, PullFeedback, PullFeedbackDelivery, PullFeedbackSelection,
};
use crate::reply::{Outcome, settled};
use crate::sessions::{self, SessionDetail, SessionEntry};
use crate::{OutgoingPrompt, PromptFile};

/// How long a work host has to say hello, or to answer what it is asked.
const STEP: Duration = Duration::from_secs(10);
/// Probe a quiet notification stream to detect a silently dropped route.
const NOTIFICATION_IDLE: Duration = Duration::from_secs(300);
/// How long a reply's outcome is asked after, before it is told unknown.
const OUTCOME: Duration = Duration::from_secs(30);
/// How long the patches after one told are gathered before they are told
/// together. Each telling hands the phone its whole view, which it draws anew,
/// and a session at work sends many patches a second.
const GATHER: Duration = Duration::from_millis(100);
// Base64 and the inner request envelope must fit the host's 1 MiB mutation limit.
pub(crate) const MAX_PROMPT_IMAGE_BYTES: u32 = 750 * 1024;
/// The most bytes of a file one upload carries: what the work host keeps.
pub(crate) const MAX_PROMPT_FILE_BYTES: u32 = MAX_KEPT_FILE_BYTES;

#[cfg(test)]
mod tests {
    use super::*;

    mod connector_login_gateway;
    mod console_gateway;
    mod ended_gateway;
    #[cfg(unix)]
    mod files;
    #[cfg(unix)]
    mod images;
    mod issues;
    mod lessons_gateway;
    #[cfg(unix)]
    mod mcp_servers_gateway;
    #[cfg(unix)]
    mod projects_gateway;
    mod readiness_gateway;
    mod reports_gateway;
    mod resources_gateway;
    #[cfg(unix)]
    mod review_gateway;
    mod review_resume_gateway;
    mod settings_gateway;
    mod shown;
    #[cfg(unix)]
    mod skills_gateway;
    mod voice_input_gateway;
    mod watch;
    use tsumugi_model::State;
    use tsumugi_model::testing::session;
    use tsumugi_protocol::testing::{listed, patch, snapshot};
    use tsumugi_protocol::{Seq, SystemUsage, TreeChange};

    use crate::usage::system_resources;
}
