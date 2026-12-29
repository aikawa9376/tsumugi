//! Read the source image and keep the edited PNG on the draft's work machine.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use dioxus::prelude::ReadableExt;
use tsumugi_core::attach::Input;
use tsumugi_model::EnvironmentId;
use tsumugi_protocol::{Answer, Ask};
use tsumugi_window_shared::annotation::{decode_data_url, remote_save_ask, write_temp_png};

use crate::bridge::AppCtx;

pub(super) async fn attachment_bytes(
    app: AppCtx,
    environment: &EnvironmentId,
    path: &Path,
) -> Result<Arc<[u8]>, String> {
    let path = path.to_path_buf();
    if app.hosts.peek().is_local(environment) {
        return tokio::task::spawn_blocking(move || std::fs::read(path).map(Arc::from))
            .await
            .map_err(|error| error.to_string())?
            .map_err(|error| error.to_string());
    }
    match app
        .ask_in(environment, Ask::Picture { path, whole: true })
        .await
    {
        Answer::Picture { url: Some(url) } => decode_data_url(&url),
        Answer::Failed { text } | Answer::Unconfirmed { text } => Err(text),
        _ => Err("The work machine could not read the attached image".into()),
    }
}

pub(super) async fn save_png(
    app: AppCtx,
    environment: &EnvironmentId,
    input: Input,
    png: Vec<u8>,
) -> Result<PathBuf, String> {
    let answer = if app.hosts.peek().is_local(environment) {
        let file = tokio::task::spawn_blocking(move || write_temp_png(&png))
            .await
            .map_err(|error| error.to_string())?
            .map_err(|error| error.to_string())?;
        let path = file.path().to_path_buf();
        let ask = match input {
            Input::Prompt => Ask::KeepImageFile { path },
            _ => Ask::KeepAttachmentFile { path },
        };
        app.ask_in(environment, ask).await
    } else {
        let ask = remote_save_ask(input, &png)?;
        app.ask_in(environment, ask).await
    };
    match answer {
        Answer::Kept { path } => Ok(path),
        Answer::Failed { text } | Answer::Unconfirmed { text } => Err(text),
        answer => Err(format!("The work host answered {answer:?}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_protocol::MAX_KEPT_FILE_BYTES;

    #[test]
    fn a_remote_save_keeps_a_png_in_the_draft_inputs_storage() {
        let png = b"png";
        assert_eq!(
            remote_save_ask(Input::Prompt, png),
            Ok(Ask::KeepImage {
                mime: "image/png".into(),
                data: "cG5n".into(),
            }),
        );
        for input in [Input::NewTask, Input::LocalIssue, Input::IssueEdit] {
            assert_eq!(
                remote_save_ask(input, png),
                Ok(Ask::KeepAttachment {
                    mime: "image/png".into(),
                    data: "cG5n".into(),
                }),
            );
        }
    }

    #[test]
    fn a_remote_save_refuses_a_png_over_the_upload_budget() {
        let limit = MAX_KEPT_FILE_BYTES as usize;
        assert!(remote_save_ask(Input::Prompt, &vec![0; limit + 1]).is_err());
        let ask = remote_save_ask(Input::Prompt, &vec![0; limit]).unwrap();
        let frame = tsumugi_protocol::encode(&tsumugi_protocol::Request::Ask {
            asked: u64::MAX,
            ask: Box::new(ask),
        });
        assert!(frame.len() < 1024 * 1024);
        assert!(frame.len() <= tsumugi_protocol::client::MAX_FRAME);
    }
}
