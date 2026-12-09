//! How a prompt with images is typed into Claude Code so that each image is
//! in before the words and Enter follow: Claude Code reads a pasted image
//! while it goes on taking keys, and an Enter pressed before it shows the
//! image's chip, `[Image #7]`, sends the prompt without it, leaving the chip
//! in the input for the next prompt.

use tsumugi_model::Agent;
use tsumugi_protocol::Typing;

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
/// the steps that paste each of `pastes` images, a paste and its pause each,
/// and the rest. Only Claude Code is known to draw a chip when it takes an
/// image in; waiting on another that draws none would only delay it.
pub fn image_steps(
    agent: Agent,
    shell: bool,
    pastes: usize,
    typing: &[Typing],
) -> (Vec<&[Typing]>, &[Typing]) {
    if shell || agent != Agent::Claude || pastes == 0 {
        return (Vec::new(), typing);
    }
    let (images, rest) = typing.split_at((pastes * 2).min(typing.len()));
    (images.chunks(2).collect(), rest)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(lines: &[&str]) -> Vec<String> {
        lines.iter().map(|l| (*l).to_string()).collect()
    }

    #[test]
    fn the_newest_image_chip_on_a_screen_is_found() {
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
    fn claude_s_image_pastes_are_waited_on_one_by_one_and_nothing_else_is() {
        let typing = vec![
            Typing::Paste {
                text: "\"/a.png\"".into(),
            },
            Typing::Pause { ms: 80 },
            Typing::Paste {
                text: "\"/b.png\"".into(),
            },
            Typing::Pause { ms: 80 },
            Typing::Paste {
                text: "look".into(),
            },
            Typing::Key {
                name: "Enter".into(),
            },
        ];
        let (pastes, rest) = image_steps(Agent::Claude, false, 2, &typing);
        assert_eq!(pastes, [&typing[0..2], &typing[2..4]]);
        assert_eq!(rest, &typing[4..]);
        for (agent, shell) in [(Agent::Codex, false), (Agent::Claude, true)] {
            let (pastes, rest) = image_steps(agent, shell, 2, &typing);
            assert!(pastes.is_empty());
            assert_eq!(rest, &typing[..]);
        }
    }
}
