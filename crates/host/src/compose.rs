//! How a prompt is typed into a session, as its agent takes it: a line it
//! runs as a shell command after `!`, and the images attached as the agent
//! takes them, pasted or named in the prompt.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use tsumugi_model::Agent;
use tsumugi_protocol::{Composed, Typing};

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

/// The number of the newest image the screen of a session shows as a chip,
/// `[Image #7]`, which Claude Code gives each image it takes in.
pub fn newest_image_number(screen: &[String]) -> Option<u32> {
    screen
        .iter()
        .flat_map(|line| line.split("[Image #").skip(1))
        .filter_map(|rest| rest.split(']').next()?.parse::<u32>().ok())
        .max()
}

/// How the typing of a prompt divides where the program is to be waited on:
/// the steps that paste each image, and the rest. Only Claude Code is known
/// to draw a chip when it takes an image in; waiting on another that draws
/// none would only delay it.
pub fn image_pastes<'a>(
    agent: Agent,
    shell: bool,
    images: &[PathBuf],
    typing: &'a [Typing],
) -> (Vec<&'a [Typing]>, &'a [Typing]) {
    if shell || agent != Agent::Claude {
        return (Vec::new(), typing);
    }
    let pastes = tsumugi_agents::adapter(agent).image_pastes(images).len();
    let (images, rest) = typing.split_at((pastes * 2).min(typing.len()));
    (images.chunks(2).collect(), rest)
}

/// Whether the screen of Claude Code shows a message waiting in its queue,
/// which it marks with the key that sends it now.
pub fn queue_waits(screen: &[String]) -> bool {
    screen
        .iter()
        .any(|line| line.contains("ctrl+enter to send now"))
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
        let screen = |lines: &[&str]| lines.iter().map(|l| l.to_string()).collect::<Vec<_>>();
        assert!(queue_waits(&screen(&[
            "❯ say one",
            "  ⎿  Queued · ctrl+enter to send now"
        ])));
        assert!(!queue_waits(&screen(&[
            "❯ Press up to edit queued messages"
        ])));
    }

    #[test]
    fn the_newest_image_chip_on_a_screen_is_found() {
        let screen = |lines: &[&str]| lines.iter().map(|l| l.to_string()).collect::<Vec<_>>();
        assert_eq!(newest_image_number(&screen(&["> hello"])), None);
        assert_eq!(
            newest_image_number(&screen(&["> [Image #6] [Image #12]look", "  [Image #7]"])),
            Some(12)
        );
        assert_eq!(
            newest_image_number(&screen(&["[Image #x]", "[Image #"])),
            None
        );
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
