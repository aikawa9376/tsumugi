//! Answering a question with options that a session of Claude Code waits on,
//! by pressing the number its dialog draws for the answer.

use tsumugi_model::{Agent, State, Wait};
use tsumugi_protocol::{Answer, QuestionAnswer, Typing};

use crate::{daemon, sessions};

/// How long the dialog is left to open its text field before the user's own
/// words are pasted into it.
const FIELD_MS: u64 = 400;

/// The steps that press `answer`, or why it cannot be pressed.
pub(super) fn typing(answer: &QuestionAnswer) -> Result<Vec<Typing>, String> {
    let key = |number: u8| match number {
        1..=9 => Ok(Typing::Key {
            name: number.to_string(),
        }),
        _ => Err("a dialog numbers its answers from 1 to 9".to_string()),
    };
    match answer {
        QuestionAnswer::Option { number } => Ok(vec![key(*number)?]),
        QuestionAnswer::Own { number, text } => {
            if text.trim().is_empty() {
                return Err("the answer is empty".into());
            }
            Ok(vec![
                key(*number)?,
                Typing::Pause { ms: FIELD_MS },
                Typing::Paste { text: text.clone() },
                Typing::Key {
                    name: "Enter".into(),
                },
            ])
        }
    }
}

pub(super) async fn answer_question(
    session: &str,
    agent: Agent,
    wait: u64,
    answer: &QuestionAnswer,
) -> Result<Answer, String> {
    if agent != Agent::Claude {
        return Err("only Claude Code's questions can be answered from a phone".into());
    }
    let steps = typing(answer)?;
    let id = sessions::id_of(session).ok_or("invalid session ID")?;
    let listed = daemon::daemon()
        .sessions()
        .await
        .map_err(|e| e.to_string())?;
    let actual = sessions::agents(&listed)
        .find(|s| s.id == session)
        .ok_or("the question's session no longer exists")?;
    if actual.agent != agent {
        return Err("the answer's agent does not match the session".into());
    }
    if actual.rest.is_some() || actual.state != State::Waiting(Wait::Input) {
        return Err("the session no longer asks a question".into());
    }
    // Taken before it is pressed, so a second answer to the same wait is
    // refused however soon it follows.
    if !crate::waits::take_question(session, wait) {
        return Err("the session no longer waits for this answer".into());
    }
    match super::type_prompt(id, &steps).await {
        Ok(()) => Ok(Answer::Done),
        Err(text) => Ok(Answer::Unconfirmed { text }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_option_is_pressed_by_its_number_alone() {
        assert_eq!(
            typing(&QuestionAnswer::Option { number: 3 }).unwrap(),
            [Typing::Key { name: "3".into() }]
        );
    }

    #[test]
    fn the_users_own_words_are_pasted_under_the_number_drawn_for_them_and_entered() {
        let steps = typing(&QuestionAnswer::Own {
            number: 4,
            text: "neither\nof them".into(),
        })
        .unwrap();
        assert_eq!(steps[0], Typing::Key { name: "4".into() });
        assert!(matches!(steps[1], Typing::Pause { .. }));
        assert_eq!(
            steps[2],
            Typing::Paste {
                text: "neither\nof them".into()
            }
        );
        assert_eq!(
            steps[3],
            Typing::Key {
                name: "Enter".into()
            }
        );
    }

    #[test]
    fn a_number_a_dialog_does_not_draw_and_empty_words_are_refused() {
        for number in [0, 10] {
            assert!(typing(&QuestionAnswer::Option { number }).is_err());
        }
        assert!(
            typing(&QuestionAnswer::Own {
                number: 2,
                text: "  \n".into()
            })
            .is_err()
        );
    }
}
