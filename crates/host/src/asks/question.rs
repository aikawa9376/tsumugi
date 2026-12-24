//! Answer a confirmed question through the agent's terminal controls.

use tsumugi_model::Agent;
use tsumugi_protocol::{Answer, QuestionAnswer, QuestionReply, Typing};

use crate::{
    daemon,
    questions::{self, Live, Source},
    sessions,
};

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

/// How long the dialog is left to draw a tick or the next question before
/// the next key is pressed.
const MOVE_MS: u64 = 250;

/// The steps that answer every question of a dialog, as `replies` say, and
/// submit it, or why they cannot be pressed.
///
/// A question that takes one option is answered by its number, which moves the
/// dialog on at once; one that takes several has each option ticked by its
/// number and is left by going down past the row for words of one's own to the
/// row that moves on. Only dialogs with several questions end on a review
/// whose first row submits it.
pub(super) fn typings(replies: &[QuestionReply]) -> Result<Vec<Typing>, String> {
    if replies.is_empty() {
        return Err("the answer holds no question".into());
    }
    let mut steps = Vec::new();
    for (at, reply) in replies.iter().enumerate() {
        if at > 0 {
            steps.push(Typing::Pause { ms: MOVE_MS });
        }
        steps.extend(question(reply)?);
    }
    if replies.len() > 1 {
        steps.push(Typing::Pause { ms: MOVE_MS });
        steps.push(Typing::Key { name: "1".into() });
    }
    Ok(steps)
}

fn question(reply: &QuestionReply) -> Result<Vec<Typing>, String> {
    let key = |name: &str| Typing::Key { name: name.into() };
    let options = reply.options;
    if !(1..=8).contains(&options) {
        return Err("a dialog draws one to eight options".into());
    }
    let own = match reply.own.as_deref() {
        Some(text) if text.trim().is_empty() => return Err("the answer is empty".into()),
        own => own,
    };
    let numbered = |number: u8| match number {
        1..=9 => Ok(key(&number.to_string())),
        _ => Err("a dialog numbers its answers from 1 to 9".to_string()),
    };
    if !reply.multiple {
        return match (reply.picked.as_slice(), own) {
            ([number], None) if (1..=options).contains(number) => Ok(vec![numbered(*number)?]),
            ([], Some(text)) => Ok(vec![
                numbered(options + 1)?,
                Typing::Pause { ms: FIELD_MS },
                Typing::Paste { text: text.into() },
                key("Enter"),
            ]),
            _ => Err("a question that takes one option is answered by one or by words".into()),
        };
    }
    let mut picked = reply.picked.clone();
    picked.sort_unstable();
    picked.dedup();
    if picked.iter().any(|number| !(1..=options).contains(number)) {
        return Err("a dialog does not draw that option".into());
    }
    if picked.is_empty() && own.is_none() {
        return Err("a question is answered with nothing".into());
    }
    let mut steps = Vec::new();
    for number in picked {
        steps.push(numbered(number)?);
        // Claude Code can lose ticks when another key arrives before redraw.
        steps.push(Typing::Pause { ms: MOVE_MS });
    }
    let down = |times: usize| std::iter::repeat_n(key("ArrowDown"), times);
    match own {
        Some(text) => {
            steps.extend(down(usize::from(options)));
            steps.push(Typing::Pause { ms: FIELD_MS });
            steps.push(Typing::Paste { text: text.into() });
            steps.extend(down(1));
        }
        None => steps.extend(down(usize::from(options) + 1)),
    }
    steps.push(key("Enter"));
    Ok(steps)
}

/// The steps that answer one question of Antigravity's dialog, or why they
/// cannot be pressed.
///
/// Every row is pressed by its number: a question that takes one option moves
/// the dialog on at once, and one that takes several has each option ticked
/// and is moved on by Enter. The row for the user's own words is the number
/// after the options; it opens a field, which Enter closes, with the ticks
/// kept. The last question's own move submits the dialog.
pub(super) fn antigravity(reply: &QuestionReply) -> Result<Vec<Typing>, String> {
    let key = |name: &str| Typing::Key { name: name.into() };
    let options = reply.options;
    if !(1..=8).contains(&options) {
        return Err("a dialog draws one to eight options".into());
    }
    let own = match reply.own.as_deref() {
        Some(text) if text.trim().is_empty() => return Err("the answer is empty".into()),
        own => own,
    };
    let words = |text: &str| {
        [
            key(&(options + 1).to_string()),
            Typing::Pause { ms: FIELD_MS },
            Typing::Paste { text: text.into() },
            key("Enter"),
        ]
    };
    let mut picked = reply.picked.clone();
    picked.sort_unstable();
    picked.dedup();
    if picked.iter().any(|number| !(1..=options).contains(number)) {
        return Err("a dialog does not draw that option".into());
    }
    if !reply.multiple {
        return match (picked.as_slice(), own) {
            ([number], None) => Ok(vec![key(&number.to_string())]),
            ([], Some(text)) => Ok(words(text).into()),
            _ => Err("a question that takes one option is answered by one or by words".into()),
        };
    }
    if picked.is_empty() && own.is_none() {
        return Err("a question is answered with nothing".into());
    }
    let mut steps: Vec<Typing> = picked.iter().map(|n| key(&n.to_string())).collect();
    match own {
        Some(text) => steps.extend(words(text)),
        None => steps.push(key("Enter")),
    }
    Ok(steps)
}

pub(super) async fn answer_questions(
    session: &str,
    agent: Agent,
    wait: u64,
    replies: &[QuestionReply],
) -> Result<Answer, String> {
    let (id, live) = ready(session, Some(agent)).await?;
    let mut steps = match live.active.source {
        Source::Form => {
            live.validate(replies)?;
            let [n] = replies[0].picked.as_slice() else {
                return Err("choose one option".into());
            };
            take(session, wait, &live)?;
            return Ok(match questions::form::answer(id, &live, *n).await {
                Ok(()) => Answer::Done,
                Err(text) => Answer::Unconfirmed { text },
            });
        }
        Source::ClaudeCall(_) => {
            live.validate(replies)?;
            typings(replies)?
        }
        Source::AntigravityCall(_) => {
            live.validate(replies)?;
            // Nothing is pressed unless every question can be answered.
            for reply in replies {
                antigravity(reply)?;
            }
            antigravity(&replies[0])?
        }
        Source::CodexCall(_) | Source::CodexRateLimit => live.codex_typing(replies)?,
        Source::ConnectorProxy(..) => {
            // The waiting proxy is answered; no key is typed.
            let (question, picked) = live.approval_pick(replies)?;
            take(session, wait, &live)?;
            crate::approvals::answer(session, &question, picked)?;
            return Ok(Answer::Done);
        }
    };
    take(session, wait, &live)?;
    if let Err(text) = super::type_prompt(id, &steps).await {
        return Ok(Answer::Unconfirmed { text });
    }
    if matches!(live.active.source, Source::CodexCall(_)) {
        for (at, reply) in replies.iter().enumerate().skip(1) {
            steps = match questions::codex_next(id, &live, at, reply).await {
                Ok(steps) => steps,
                Err(text) => return Ok(Answer::Unconfirmed { text }),
            };
            if let Err(text) = super::type_prompt(id, &steps).await {
                return Ok(Answer::Unconfirmed { text });
            }
        }
    }
    if matches!(live.active.source, Source::AntigravityCall(_)) {
        for (at, reply) in replies.iter().enumerate().skip(1) {
            if let Err(text) = questions::antigravity_next(id, &live, at).await {
                return Ok(Answer::Unconfirmed { text });
            }
            steps = antigravity(reply)?;
            if let Err(text) = super::type_prompt(id, &steps).await {
                return Ok(Answer::Unconfirmed { text });
            }
        }
    }
    Ok(Answer::Done)
}

pub(super) async fn answer_question(
    session: &str,
    agent: Agent,
    wait: u64,
    answer: &QuestionAnswer,
) -> Result<Answer, String> {
    let (id, live) = ready(session, Some(agent)).await?;
    if live.active.source == Source::Form {
        let QuestionAnswer::Option { number } = answer else {
            return Err("choose one option".into());
        };
        return answer_questions(
            session,
            agent,
            wait,
            &[QuestionReply {
                multiple: false,
                options: live.active.questions[0].options.len() as u8,
                picked: vec![*number],
                own: None,
            }],
        )
        .await;
    }
    let [question] = live.active.questions.as_slice() else {
        return Err("the session asks more than one question".into());
    };
    if !matches!(
        live.active.source,
        Source::ClaudeCall(_) | Source::AntigravityCall(_)
    ) || question.multiple
    {
        return Err("this dialog takes the answer to all its questions".into());
    }
    let options = question.options.len();
    let valid = match answer {
        QuestionAnswer::Option { number } => (1..=options).contains(&usize::from(*number)),
        QuestionAnswer::Own { number, .. } => {
            question.allows_own && usize::from(*number) == options + 1
        }
    };
    if !valid {
        return Err("the dialog does not draw that option".into());
    }
    let steps = typing(answer)?;
    take(session, wait, &live)?;
    match super::type_prompt(id, &steps).await {
        Ok(()) => Ok(Answer::Done),
        Err(text) => Ok(Answer::Unconfirmed { text }),
    }
}

/// Save the Secrets the session's command waits for and let it run.
pub(super) async fn answer_secrets(
    session: String,
    wait: u64,
    values: std::collections::BTreeMap<String, tsumugi_protocol::Secret>,
) -> Result<Answer, String> {
    let (_, live) = ready(&session, None).await?;
    tokio::task::spawn_blocking(move || {
        let Source::ConnectorProxy(id, _) = &live.active.source else {
            return Err("no command waits for a Secret".into());
        };
        crate::approvals::save(&session, id, values, || take(&session, wait, &live))?;
        Ok(Answer::Done)
    })
    .await
    .map_err(|_| "Cannot save project secrets")?
}

/// Read the question again just before a wait can be reserved.
async fn ready(session: &str, agent: Option<Agent>) -> Result<(u128, Live), String> {
    let id = sessions::id_of(session).ok_or("invalid session ID")?;
    let listed = daemon::daemon()
        .sessions()
        .await
        .map_err(|e| e.to_string())?;
    let actual = sessions::agents(&listed)
        .find(|s| s.id == session)
        .ok_or("the question's session no longer exists")?;
    if agent.is_some_and(|agent| actual.agent != agent) {
        return Err("the answer's agent does not match the session".into());
    }
    let live = questions::confirm(actual, id)
        .await
        .ok_or("the session no longer shows an answerable question; answer at a window")?;
    Ok((id, live))
}

fn take(session: &str, wait: u64, live: &Live) -> Result<(), String> {
    if !crate::waits::take_question(session, wait, &live.active) {
        return Err("the session no longer waits for this answer".into());
    }
    Ok(())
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

    fn reply(multiple: bool, options: u8, picked: &[u8], own: Option<&str>) -> QuestionReply {
        QuestionReply {
            multiple,
            options,
            picked: picked.to_vec(),
            own: own.map(String::from),
        }
    }

    fn key(name: &str) -> Typing {
        Typing::Key { name: name.into() }
    }

    fn down(times: usize) -> Vec<Typing> {
        vec![key("ArrowDown"); times]
    }

    fn without_pauses(steps: Vec<Typing>) -> Vec<Typing> {
        steps
            .into_iter()
            .filter(|step| !matches!(step, Typing::Pause { .. }))
            .collect()
    }

    #[test]
    fn choosing_every_option_sends_them_all_without_typing_into_the_next_prompt() {
        let multi = reply(true, 4, &[1, 2, 3, 4], None);
        let mut expected = Vec::new();
        for number in 1..=4 {
            expected.push(key(&number.to_string()));
            expected.push(Typing::Pause { ms: MOVE_MS });
        }
        expected.extend(down(5));
        expected.push(key("Enter"));
        assert_eq!(typings(std::slice::from_ref(&multi)).unwrap(), expected);

        expected.extend([
            Typing::Pause { ms: MOVE_MS },
            key("2"),
            Typing::Pause { ms: MOVE_MS },
            key("1"),
        ]);
        assert_eq!(
            typings(&[multi, reply(false, 2, &[2], None)]).unwrap(),
            expected
        );
    }

    #[test]
    fn a_question_that_takes_several_options_is_answered_by_ticking_each_and_moving_on() {
        let steps = without_pauses(typings(&[reply(true, 3, &[3, 1], None)]).unwrap());
        let mut want = vec![key("1"), key("3")];
        // Past the options and the row for words of one's own, to the row
        // that moves on, which here submits the question's tab.
        want.extend(down(4));
        want.push(key("Enter"));
        assert_eq!(steps, want);
    }

    #[test]
    fn the_words_of_ones_own_in_a_question_that_takes_several_options_are_written_on_the_row_after_them()
     {
        let steps = typings(&[reply(true, 2, &[2], Some("teal\nblue"))]).unwrap();
        let mut want = vec![key("2")];
        want.extend(down(2));
        let at = steps
            .iter()
            .position(|step| matches!(step, Typing::Paste { .. }))
            .unwrap();
        assert_eq!(without_pauses(steps[..at].to_vec()), want);
        assert_eq!(
            steps[at],
            Typing::Paste {
                text: "teal\nblue".into()
            }
        );
        // The words alone may be the answer; the row that moves on is one
        // below the words'.
        let words = without_pauses(typings(&[reply(true, 2, &[], Some("x"))]).unwrap());
        assert_eq!(
            words,
            [
                down(2),
                vec![
                    Typing::Paste { text: "x".into() },
                    key("ArrowDown"),
                    key("Enter")
                ]
            ]
            .concat()
        );
    }

    #[test]
    fn a_dialog_with_several_questions_is_answered_question_by_question_and_submitted_after_the_last()
     {
        let steps = typings(&[
            reply(false, 2, &[2], None),
            reply(true, 2, &[1], None),
            reply(false, 2, &[], Some("huge")),
        ])
        .unwrap();
        let mut want = vec![key("2"), key("1")];
        want.extend(down(3));
        want.push(key("Enter"));
        want.extend([
            key("3"),
            Typing::Paste {
                text: "huge".into(),
            },
            key("Enter"),
            key("1"),
        ]);
        assert_eq!(without_pauses(steps.clone()), want);
        // The dialog gets time to draw the next question before it is pressed.
        assert!(matches!(steps[1], Typing::Pause { .. }));
    }

    #[test]
    fn a_single_question_that_takes_one_option_is_answered_without_a_submit() {
        assert_eq!(typings(&[reply(false, 4, &[3], None)]).unwrap(), [key("3")]);
        let own = without_pauses(typings(&[reply(false, 4, &[], Some("so"))]).unwrap());
        assert_eq!(
            own,
            [key("5"), Typing::Paste { text: "so".into() }, key("Enter")]
        );
    }

    #[test]
    fn an_answer_with_no_question_a_question_answered_with_nothing_or_twice_and_a_number_not_drawn_are_refused()
     {
        let refused = |replies: &[QuestionReply]| typings(replies).is_err();
        assert!(refused(&[]));
        assert!(refused(&[reply(false, 2, &[], None)]));
        assert!(refused(&[reply(true, 2, &[], None)]));
        assert!(refused(&[reply(false, 2, &[1], Some("both"))]));
        assert!(refused(&[reply(false, 2, &[1, 2], None)]));
        assert!(refused(&[reply(true, 2, &[3], None)]));
        assert!(refused(&[reply(true, 2, &[0], None)]));
        assert!(refused(&[reply(false, 9, &[], Some("no row 10"))]));
        assert!(refused(&[reply(true, 2, &[1], Some("  "))]));
        assert!(refused(&[reply(false, 0, &[1], None)]));
    }

    #[test]
    fn an_antigravity_question_is_answered_by_numbers_with_a_tick_row_left_by_enter() {
        // One option is pressed by its number, which moves the dialog on.
        assert_eq!(
            without_pauses(antigravity(&reply(false, 3, &[2], None)).unwrap()),
            [key("2")]
        );
        // Several are ticked by number and left by Enter, however they were given.
        assert_eq!(
            without_pauses(antigravity(&reply(true, 3, &[3, 1, 3], None)).unwrap()),
            [key("1"), key("3"), key("Enter")]
        );
        // Words go in the row after the options, under its number, ticks kept.
        let words = antigravity(&reply(true, 2, &[2], Some("teal\nblue"))).unwrap();
        assert!(
            words
                .iter()
                .any(|step| matches!(step, Typing::Pause { .. }))
        );
        assert_eq!(
            without_pauses(words),
            [
                key("2"),
                key("3"),
                Typing::Paste {
                    text: "teal\nblue".into()
                },
                key("Enter")
            ]
        );
        assert_eq!(
            without_pauses(antigravity(&reply(false, 4, &[], Some("so"))).unwrap()),
            [key("5"), Typing::Paste { text: "so".into() }, key("Enter")]
        );
    }

    #[test]
    fn an_antigravity_answer_that_names_no_row_the_dialog_draws_is_refused() {
        let refused = |reply: QuestionReply| antigravity(&reply).is_err();
        assert!(refused(reply(false, 2, &[], None)));
        assert!(refused(reply(true, 2, &[], None)));
        assert!(refused(reply(false, 2, &[1, 2], None)));
        assert!(refused(reply(false, 2, &[1], Some("both"))));
        assert!(refused(reply(true, 2, &[3], None)));
        assert!(refused(reply(true, 2, &[0], None)));
        assert!(refused(reply(false, 9, &[1], None)));
        assert!(refused(reply(false, 0, &[1], None)));
        assert!(refused(reply(true, 2, &[1], Some("  "))));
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
