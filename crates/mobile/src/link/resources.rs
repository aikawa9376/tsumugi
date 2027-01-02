//! The words of a file a project keeps, read over the paired route.

use super::*;
use crate::resources::{ResourceOutcome, shown};
use base64::Engine;

pub(crate) async fn read(remote: &Remote, identity: &RemoteInfo, path: &str) -> ResourceOutcome {
    let failed = |why: String| ResourceOutcome::Failed { why };
    let (mut work, hello) = match Work::open_ask(remote).await {
        Ok(opened) => opened,
        Err(error) => return failed(error.to_string()),
    };
    if !same_hosts(&hello, identity) {
        return failed("The work or terminal host changed".into());
    }
    // A work machine of Windows parts its paths by either.
    let separators: &[char] = if path.starts_with('/') {
        &['/']
    } else {
        &['/', '\\']
    };
    let name = path.rsplit(separators).next().unwrap_or_default();
    let ask = Ask::ViewerChunk {
        entry: path.into(),
        relative: name.into(),
        offset: 0,
    };
    match work.ask(ask).await {
        Ok(Answer::ViewerChunk { total, data }) => {
            match base64::engine::general_purpose::STANDARD.decode(data) {
                Ok(bytes) => shown(path, bytes, total),
                Err(_) => failed("The work machine did not return the file".into()),
            }
        }
        Ok(Answer::Failed { .. }) => {
            failed("The work machine has no file to show here. It may be a folder or gone.".into())
        }
        Ok(_) => failed("The work machine did not return the file".into()),
        Err(error) => failed(error.to_string()),
    }
}
