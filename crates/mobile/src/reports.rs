//! What scheduled runs reported, as the phone lists and reads it.

use tsumugi_model::Report;

/// A report as a list names it; its words are read apart, by its id.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ReportEntry {
    pub id: u64,
    /// Its place in the activity Catch Up acknowledges.
    pub sequence: u64,
    pub title: String,
    pub bot: Option<String>,
    pub at_ms: u64,
    pub unread: bool,
    /// The code of the session that wrote it, which may no longer be listed.
    pub session_code: Option<String>,
    /// The issue it came from, which may be gone.
    pub issue: Option<String>,
}

impl From<Report> for ReportEntry {
    fn from(report: Report) -> Self {
        Self {
            id: report.id,
            sequence: report.sequence,
            title: report.title,
            bot: report.bot,
            at_ms: report.at_ms,
            unread: report.unread,
            session_code: report.session,
            issue: report.issue,
        }
    }
}

/// What reading a report came to.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ReportOutcome {
    /// The work machine does not offer reports.
    Unsupported,
    Failed {
        why: String,
    },
    Read {
        report: ReportEntry,
        markdown: String,
    },
}
