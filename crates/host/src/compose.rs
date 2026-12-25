//! How a prompt is typed into a session, as its agent takes it: a line it
//! runs as a shell command after `!`, and the images attached as the agent
//! takes them, pasted or named in the prompt.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use tsumugi_model::{Agent, Key};
use tsumugi_protocol::{Composed, Typing};
use tsumugi_term::Input;

pub(crate) fn inputs(steps: &[Typing]) -> Vec<Input> {
    steps
        .iter()
        .map(|step| match step {
            Typing::Text { text } => Input::Text(text.clone()),
            Typing::Paste { text } => Input::Paste(text.clone()),
            Typing::Key { name } => Input::Key(tsumugi_model::Key::new(name)),
            Typing::Pause { ms } => Input::Pause(std::time::Duration::from_millis((*ms).min(5000))),
        })
        .collect()
}

// Protocol key names carry no modifiers. Keep the submit key local.
pub(crate) fn compose_with_submit(agent: Agent, text: &str, key: Key) -> Vec<Input> {
    let mut composed = compose(0, agent, text, &[]);
    composed.typing.pop();
    let mut input = inputs(&composed.typing);
    input.push(Input::Key(key));
    input
}

/// How long a program is left after `!` before the command is pasted, and
/// after the prompt before Enter.
const SETTLE_MS: u64 = 40;

/// How long a program is left after each image pasted.
const IMAGE_MS: u64 = 80;

/// How much longer a program is left after an image pasted for each
/// megabyte of it. Claude Code reads a pasted image while it goes on taking
/// keys, shrinking a large one first: an Enter that comes before it is done
/// sends the message without the image, which stays behind in the input.
const IMAGE_MS_PER_MB: u64 = 250;

/// How long a program is left after `image` is pasted, by its size.
fn image_pause(image: &std::path::Path) -> u64 {
    let bytes = std::fs::metadata(image).map_or(0, |m| m.len());
    IMAGE_MS + bytes * IMAGE_MS_PER_MB / 1_000_000
}

/// How `text`, with `images` attached, is typed into a session of `agent`,
/// for the request numbered `asked`.
pub fn compose(asked: u64, agent: Agent, text: &str, images: &[PathBuf]) -> Composed {
    let adapter = tsumugi_agents::adapter(agent);
    let command =
        tsumugi_agents::claude::shell_line(text).filter(|_| adapter.capabilities().shell_bang);
    let mut typing = match command {
        Some(command) => vec![
            Typing::Text { text: "!".into() },
            Typing::Pause { ms: SETTLE_MS },
            Typing::Paste {
                text: command.into(),
            },
        ],
        None => {
            let pastes = adapter.image_pastes(images);
            let message = if pastes.is_empty() {
                adapter.image_prompt(text, images)
            } else {
                text.to_string()
            };
            let mut typing: Vec<Typing> = pastes
                .into_iter()
                .zip(images)
                .flat_map(|(paste, image)| {
                    [
                        Typing::Paste { text: paste },
                        Typing::Pause {
                            ms: image_pause(image),
                        },
                    ]
                })
                .collect();
            if !message.is_empty() {
                typing.push(Typing::Paste { text: message });
            }
            typing
        }
    };
    typing.extend([
        Typing::Pause { ms: SETTLE_MS },
        Typing::Key {
            name: "Enter".into(),
        },
    ]);
    Composed {
        asked,
        shell: command.is_some(),
        image_missing: images.iter().any(|path| !path.is_file()),
        typing,
    }
}

pub use tsumugi_core::prompt::chips::newest_image_number;

/// How the typing of a prompt divides where the program is to be waited on:
/// the steps that paste each image, and the rest.
pub fn image_pastes<'a>(
    agent: Agent,
    shell: bool,
    images: &[PathBuf],
    typing: &'a [Typing],
) -> (Vec<&'a [Typing]>, &'a [Typing]) {
    let pastes = tsumugi_agents::adapter(agent).image_pastes(images).len();
    tsumugi_core::prompt::chips::image_steps(agent, shell, pastes, typing)
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum QueueSendNow {
    Keys(Vec<Input>),
    ScrolledUp,
    Unavailable(&'static str),
    Hidden,
}

/// What the current Claude Code screen offers for sending its queue.
pub(crate) fn queue_send_now(screen: &[String]) -> QueueSendNow {
    let ctrl = |name| Input::Key(Key::new(name).ctrl());
    for line in screen.iter().rev() {
        let line = line.trim();
        let hint = line.strip_prefix('⎿').map_or(line, str::trim_start);
        let queued = hint.strip_prefix("Queued · ");
        let keys = match queued.unwrap_or(hint) {
            "ctrl+enter to send now" => vec![ctrl("Enter")],
            "ctrl+x ctrl+s to send now" => vec![ctrl("x"), ctrl("s")],
            "held" if queued.is_some() => {
                return QueueSendNow::Unavailable("Claude Code is holding the queued messages");
            }
            "click to send now" => {
                return QueueSendNow::Unavailable(
                    "Claude Code requires a click to send these queued messages",
                );
            }
            _ if queued.is_some() => {
                return QueueSendNow::Unavailable("Claude Code's Send now shortcut is unavailable");
            }
            _ => continue,
        };
        return QueueSendNow::Keys(keys);
    }
    // In fullscreen, the queue scrolls with the transcript while the prompt
    // still tells us it is there. Use only a scroll shortcut Claude shows.
    let can_scroll = screen.iter().any(|line| {
        line.rsplit_once("Jump to bottom ")
            .is_some_and(|(_, hint)| hint.trim_end().eq_ignore_ascii_case("(ctrl+end) ↓"))
    });
    let can_edit = screen.iter().any(|line| {
        line.trim_start()
            .strip_prefix('❯')
            .is_some_and(|prompt| prompt.trim() == "Press up to edit queued messages")
    });
    if can_scroll && can_edit {
        QueueSendNow::ScrolledUp
    } else {
        QueueSendNow::Hidden
    }
}

/// How long an image pasted is waited for to show as a chip before the
/// prompt goes on without it.
pub const CHIP_WAIT: Duration = Duration::from_secs(10);

/// Wait until `screen` shows an image numbered above `above`, which the
/// program has then taken in: Enter pressed before that sends the prompt
/// without the image, which stays in the input for the next one. The number
/// shown, or none when none showed within `limit`.
pub async fn wait_for_chip<Read>(
    mut screen: impl FnMut() -> Read,
    above: Option<u32>,
    limit: Duration,
) -> Option<u32>
where
    Read: Future<Output = Vec<String>>,
{
    let started = Instant::now();
    loop {
        let shown = newest_image_number(&screen().await);
        if shown > above {
            return shown;
        }
        if started.elapsed() >= limit {
            return None;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn queue_submit_preserves_modifiers() {
        let key = Key::new("m").alt();
        let input = compose_with_submit(Agent::Antigravity, "hello", key.clone());
        assert!(
            matches!(input.as_slice(), [Input::Paste(text), Input::Pause(_), Input::Key(last)] if text == "hello" && last == &key)
        );
    }

    use super::*;

    fn paste(text: &str) -> Typing {
        Typing::Paste { text: text.into() }
    }

    fn enter() -> [Typing; 2] {
        [
            Typing::Pause { ms: SETTLE_MS },
            Typing::Key {
                name: "Enter".into(),
            },
        ]
    }

    #[test]
    fn claude_runs_a_line_after_a_bang_as_a_shell_command_and_codex_takes_it_as_a_message() {
        let claude = compose(1, Agent::Claude, "!ls -a", &[]);
        assert!(claude.shell);
        assert_eq!(
            claude.typing[..3],
            [
                Typing::Text { text: "!".into() },
                Typing::Pause { ms: SETTLE_MS },
                paste("ls -a"),
            ]
        );
        assert_eq!(claude.typing[3..], enter());
        let codex = compose(2, Agent::Codex, "!ls -a", &[]);
        assert!(!codex.shell);
        assert_eq!(codex.typing[0], paste("!ls -a"));
        assert_eq!(codex.asked, 2);
    }

    #[test]
    fn each_image_is_pasted_on_its_own_before_the_words() {
        let images = vec![
            PathBuf::from("/tmp/my shot.png"),
            PathBuf::from("/tmp/two.png"),
        ];
        for agent in [Agent::Claude, Agent::Codex] {
            let composed = compose(1, agent, "look", &images);
            assert_eq!(
                composed.typing[..5],
                [
                    paste("\"/tmp/my shot.png\""),
                    Typing::Pause { ms: IMAGE_MS },
                    paste("\"/tmp/two.png\""),
                    Typing::Pause { ms: IMAGE_MS },
                    paste("look"),
                ],
                "{agent:?}"
            );
            assert_eq!(composed.typing[5..], enter(), "{agent:?}");
            let only_images = compose(1, agent, "", &images);
            assert_eq!(
                only_images.typing.len(),
                6,
                "{agent:?}: no empty message is pasted"
            );
        }
    }

    #[test]
    fn a_larger_image_is_given_longer_to_be_read_before_what_follows() {
        let dir = tempfile::tempdir().unwrap();
        let small = dir.path().join("small.png");
        let large = dir.path().join("large.png");
        std::fs::write(&small, vec![0; 1_000]).unwrap();
        std::fs::write(&large, vec![0; 3_000_000]).unwrap();
        let pause = |image: &PathBuf| {
            let typing = compose(1, Agent::Claude, "look", std::slice::from_ref(image)).typing;
            let Typing::Pause { ms } = typing[1] else {
                panic!("no pause after the image: {typing:?}")
            };
            ms
        };
        assert_eq!(pause(&small), IMAGE_MS);
        // Claude Code took half a second to read a 3 MB screenshot.
        assert!(pause(&large) >= 750, "{}", pause(&large));
    }

    #[test]
    fn a_queued_message_is_told_by_the_key_claude_code_draws_for_it() {
        let keys = QueueSendNow::Keys(vec![Input::Key(Key::new("Enter").ctrl())]);
        for hint in [
            "  ⎿  Queued · ctrl+enter to send now",
            "  ctrl+enter to send now",
        ] {
            let screen = ["❯ say one", hint].map(str::to_owned);
            assert_eq!(queue_send_now(&screen), keys);
        }
        for line in [
            "❯ Press up to edit queued messages",
            "❯ Explain ctrl+enter to send now",
        ] {
            assert_eq!(queue_send_now(&[line.to_owned()]), QueueSendNow::Hidden);
        }
    }

    #[test]
    fn a_foreground_bash_queue_can_show_the_send_now_chord() {
        let screen = [
            "  Printing start marker, sleeping 105 seconds, printing end marker · 2s",
            "  ⎿  $ printf \"ALTERNATE_START\\n\"; sleep 105; printf \"ALTERNATE_END\\n\" (3s · 1 line)",
            "",
            "❯ Queued alternate binding. Reply only QUEUE_ALTERNATE.",
            "  ⎿  Queued · ctrl+x ctrl+s to send now",
            "",
            "❯\u{a0}Press up to edit queued messages",
        ]
        .map(str::to_owned);
        assert_eq!(
            queue_send_now(&screen),
            QueueSendNow::Keys(vec![
                Input::Key(Key::new("x").ctrl()),
                Input::Key(Key::new("s").ctrl()),
            ])
        );
    }

    #[test]
    fn a_fullscreen_queue_can_be_scrolled_out_of_view() {
        let screen = [
            "  36",
            "  37                                           Jump to bottom (ctrl+end) ↓",
            "",
            "────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────",
            "❯\u{a0}Press up to edit queued messages",
            "────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────",
            "  ⏵⏵ bypass permissions on (shift+tab to cycle) · esc to interrupt",
        ]
        .map(str::to_owned);
        assert_eq!(queue_send_now(&screen), QueueSendNow::ScrolledUp);
        assert_eq!(queue_send_now(&screen[..3]), QueueSendNow::Hidden);
    }

    #[test]
    fn a_held_or_click_only_message_still_waits_in_claude_code_s_queue() {
        for (hint, reason) in [
            (
                "Queued · held",
                "Claude Code is holding the queued messages",
            ),
            (
                "Queued · click to send now",
                "Claude Code requires a click to send these queued messages",
            ),
        ] {
            let screen = ["❯ reply later".to_owned(), format!("  ⎿  {hint}")];
            assert_eq!(queue_send_now(&screen), QueueSendNow::Unavailable(reason));
        }
    }

    #[test]
    fn the_steps_that_paste_images_are_told_apart_from_the_rest() {
        let images = vec![PathBuf::from("/tmp/a.png"), PathBuf::from("/tmp/b.png")];
        let composed = compose(1, Agent::Claude, "look", &images);
        let (pastes, rest) = image_pastes(Agent::Claude, composed.shell, &images, &composed.typing);
        assert_eq!(pastes.len(), 2);
        assert_eq!(pastes[1][0], paste("\"/tmp/b.png\""));
        assert_eq!(rest[0], paste("look"));
        // Only Claude Code is known to draw a chip, and words alone have none.
        let (pastes, rest) = image_pastes(Agent::Codex, false, &images, &composed.typing);
        assert!(pastes.is_empty());
        assert_eq!(rest.len(), composed.typing.len());
        let (pastes, _) = image_pastes(Agent::Claude, false, &[], &composed.typing);
        assert!(pastes.is_empty());
    }

    #[tokio::test]
    async fn enter_waits_until_the_image_pasted_shows_as_a_chip() {
        let calls = std::cell::Cell::new(0);
        let shown = wait_for_chip(
            || {
                calls.set(calls.get() + 1);
                let chip = if calls.get() < 3 {
                    "[Image #6]"
                } else {
                    "[Image #7]"
                };
                std::future::ready(vec![format!("> {chip}")])
            },
            Some(6),
            Duration::from_secs(5),
        )
        .await;
        assert_eq!(shown, Some(7));
        assert_eq!(calls.get(), 3);
        let never = wait_for_chip(
            || std::future::ready(vec!["> [Image #6]".to_string()]),
            Some(6),
            Duration::from_millis(120),
        )
        .await;
        assert_eq!(never, None, "the prompt goes on when no chip shows");
    }

    #[test]
    fn an_image_no_longer_on_disk_is_told_of() {
        let dir = tempfile::tempdir().unwrap();
        let kept = dir.path().join("kept.png");
        std::fs::write(&kept, b"png").unwrap();
        let gone = dir.path().join("gone.png");
        assert!(!compose(1, Agent::Claude, "see", std::slice::from_ref(&kept)).image_missing);
        assert!(compose(1, Agent::Claude, "see", &[kept, gone]).image_missing);
    }
}
