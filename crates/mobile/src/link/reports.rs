//! A report's words over the paired route, asked only of a host that itself
//! advertised protocol version 77 (`REPORTS`).

use super::*;
use crate::reports::ReportOutcome;
use tsumugi_protocol::Hello;

pub(super) fn supported(hello: &Hello, version: Version) -> bool {
    hello.supports_reports(version)
}

pub(crate) async fn read(remote: &Remote, identity: &RemoteInfo, id: u64) -> ReportOutcome {
    let failed = |why: String| ReportOutcome::Failed { why };
    let (mut work, hello) = match Work::open_ask(remote).await {
        Ok(opened) => opened,
        Err(error) => return failed(error.to_string()),
    };
    if !same_hosts(&hello, identity) {
        return failed("The work or terminal host changed".into());
    }
    if !supported(&hello, work.version) {
        return ReportOutcome::Unsupported;
    }
    match work.ask(Ask::ReadReport { id }).await {
        Ok(Answer::Report(read)) => ReportOutcome::Read {
            report: read.report.into(),
            markdown: read.body,
        },
        Ok(Answer::Failed { text }) => failed(text),
        Ok(_) => failed("The work machine did not return the report".into()),
        Err(error) => failed(error.to_string()),
    }
}
