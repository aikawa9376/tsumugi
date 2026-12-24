//! Answering the question a session waits on from the window: which question
//! the card shows and the choices made on it, built into the replies the work
//! host presses.

use std::collections::BTreeSet;

use tsumugi_protocol::{ChoiceQuestion, QuestionRead, QuestionReply};

use crate::host::Work;

/// The question `session` waits on, as the work host read it; none while it
/// waits on none, and from a host that does not tell. The card shows while
/// this holds one and goes when the host clears it.
pub fn pending<'a>(work: Option<Work<'a>>, session: &str) -> Option<&'a QuestionRead> {
    work?.details.sessions.get(session)?.question.as_ref()
}

/// What was chosen for one question.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Choice {
    /// The numbers of the options ticked, from 1.
    pub picked: BTreeSet<u8>,
    /// Words of the user's own.
    pub own: String,
}

/// The choices made for the questions of one wait.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Draft {
    pub choices: Vec<Choice>,
}

impl Draft {
    /// Nothing chosen yet for the questions of `read`.
    pub fn new(read: &QuestionRead) -> Self {
        Self {
            choices: vec![Choice::default(); read.questions.len()],
        }
    }

    /// The option `number` of question `at`, from 1: ticked or unticked as a
    /// question that takes several has it, else the only one chosen, in
    /// place of any words of one's own. A number the question has no option
    /// under changes nothing.
    pub fn pick(&mut self, read: &QuestionRead, at: usize, number: u8) {
        let (Some(question), Some(choice)) = (read.questions.get(at), self.choices.get_mut(at))
        else {
            return;
        };
        if number == 0 || usize::from(number) > question.options.len() {
            return;
        }
        if question.multiple {
            if !choice.picked.remove(&number) {
                choice.picked.insert(number);
            }
        } else {
            choice.picked = BTreeSet::from([number]);
            choice.own.clear();
        }
    }

    /// The words of the user's own for question `at`. For a question that
    /// takes one answer, words displace the option chosen.
    pub fn write(&mut self, read: &QuestionRead, at: usize, text: &str) {
        let (Some(question), Some(choice)) = (read.questions.get(at), self.choices.get_mut(at))
        else {
            return;
        };
        if !question.allows_own {
            return;
        }
        choice.own = text.to_owned();
        if !question.multiple && !text.trim().is_empty() {
            choice.picked.clear();
        }
    }

    /// The first question nothing is chosen for, else the last: where the
    /// number keys pick.
    pub fn current(&self, read: &QuestionRead) -> usize {
        self.choices
            .iter()
            .position(|c| !answered(c))
            .unwrap_or(read.questions.len().saturating_sub(1))
    }

    /// Whether every question has an answer.
    pub fn ready(&self, read: &QuestionRead) -> bool {
        self.replies(read).is_ok()
    }

    /// The replies that answer `read` with what was chosen, one for each
    /// question, or why they cannot be sent.
    pub fn replies(&self, read: &QuestionRead) -> Result<Vec<QuestionReply>, String> {
        if read.questions.is_empty() || read.questions.len() != self.choices.len() {
            return Err("the answer does not match the questions asked".into());
        }
        read.questions
            .iter()
            .zip(&self.choices)
            .map(|(question, choice)| reply(question, choice))
            .collect()
    }
}

fn answered(choice: &Choice) -> bool {
    !choice.picked.is_empty() || !choice.own.trim().is_empty()
}

fn reply(question: &ChoiceQuestion, choice: &Choice) -> Result<QuestionReply, String> {
    let own = Some(choice.own.trim())
        .filter(|text| !text.is_empty())
        .map(String::from);
    if own.is_some() && !question.allows_own {
        return Err(format!("choose a listed option for \"{}\"", question.text));
    }
    let chosen = choice.picked.len() + usize::from(own.is_some());
    if chosen == 0 {
        return Err(format!("choose an answer to \"{}\"", question.text));
    }
    if !question.multiple && chosen > 1 {
        return Err(format!("\"{}\" takes one answer", question.text));
    }
    let options = u8::try_from(question.options.len()).map_err(|_| "too many options")?;
    if choice
        .picked
        .iter()
        .any(|number| *number == 0 || *number > options)
    {
        return Err(format!("\"{}\" has no such option", question.text));
    }
    Ok(QuestionReply {
        multiple: question.multiple,
        options,
        picked: choice.picked.iter().copied().collect(),
        own,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_protocol::{ChoiceOption, DetailsChange, DetailsWork, WorkSnapshot};

    fn question(multiple: bool, allows_own: bool) -> ChoiceQuestion {
        ChoiceQuestion {
            header: "Route".into(),
            text: "Which way?".into(),
            options: ["Fast", "Slow", "Scenic"]
                .map(|label| ChoiceOption {
                    label: label.into(),
                    about: String::new(),
                })
                .to_vec(),
            multiple,
            allows_own,
        }
    }

    fn read(questions: Vec<ChoiceQuestion>) -> QuestionRead {
        QuestionRead {
            wait: 7,
            questions,
            secrets: Vec::new(),
        }
    }

    #[test]
    fn a_question_that_takes_one_answer_keeps_the_last_option_picked() {
        let read = read(vec![question(false, true)]);
        let mut draft = Draft::new(&read);
        draft.pick(&read, 0, 1);
        draft.pick(&read, 0, 3);
        let replies = draft.replies(&read).unwrap();
        assert_eq!(
            replies,
            vec![QuestionReply {
                multiple: false,
                options: 3,
                picked: vec![3],
                own: None
            }]
        );
    }

    #[test]
    fn a_question_that_takes_several_ticks_and_unticks_in_number_order() {
        let read = read(vec![question(true, false)]);
        let mut draft = Draft::new(&read);
        draft.pick(&read, 0, 3);
        draft.pick(&read, 0, 1);
        draft.pick(&read, 0, 2);
        draft.pick(&read, 0, 2);
        assert_eq!(draft.replies(&read).unwrap()[0].picked, vec![1, 3]);
    }

    #[test]
    fn own_words_displace_the_option_of_a_question_that_takes_one_answer() {
        let read = read(vec![question(false, true)]);
        let mut draft = Draft::new(&read);
        draft.pick(&read, 0, 2);
        draft.write(&read, 0, "  by the river ");
        let reply = &draft.replies(&read).unwrap()[0];
        assert!(reply.picked.is_empty());
        assert_eq!(reply.own.as_deref(), Some("by the river"));
        // Picking an option again takes the words away.
        draft.pick(&read, 0, 1);
        let reply = &draft.replies(&read).unwrap()[0];
        assert_eq!(reply.picked, vec![1]);
        assert_eq!(reply.own, None);
    }

    #[test]
    fn own_words_go_beside_the_options_of_a_question_that_takes_several() {
        let read = read(vec![question(true, true)]);
        let mut draft = Draft::new(&read);
        draft.pick(&read, 0, 1);
        draft.write(&read, 0, "and rest");
        let reply = &draft.replies(&read).unwrap()[0];
        assert!(reply.multiple);
        assert_eq!(reply.picked, vec![1]);
        assert_eq!(reply.own.as_deref(), Some("and rest"));
    }

    #[test]
    fn words_a_question_does_not_allow_are_left_out() {
        let read = read(vec![question(false, false)]);
        let mut draft = Draft::new(&read);
        draft.write(&read, 0, "no");
        assert!(draft.replies(&read).is_err());
        assert!(!draft.ready(&read));
    }

    #[test]
    fn the_replies_are_refused_until_every_question_has_an_answer() {
        let read = read(vec![question(false, false), question(true, false)]);
        let mut draft = Draft::new(&read);
        assert!(draft.replies(&read).is_err());
        draft.pick(&read, 0, 2);
        assert!(!draft.ready(&read));
        draft.pick(&read, 1, 1);
        let replies = draft.replies(&read).unwrap();
        assert_eq!(replies.len(), 2);
        assert_eq!(replies[0].picked, vec![2]);
        assert!(replies[1].multiple);
    }

    #[test]
    fn a_number_the_question_has_no_option_under_picks_nothing() {
        let read = read(vec![question(false, false)]);
        let mut draft = Draft::new(&read);
        draft.pick(&read, 0, 0);
        draft.pick(&read, 0, 4);
        draft.pick(&read, 5, 1);
        assert_eq!(draft, Draft::new(&read));
    }

    #[test]
    fn a_draft_for_other_questions_than_the_ones_read_sends_nothing() {
        let asked = read(vec![question(false, false)]);
        let mut draft = Draft::new(&asked);
        draft.pick(&asked, 0, 1);
        let changed = read_two();
        assert!(draft.replies(&changed).is_err());
    }

    fn read_two() -> QuestionRead {
        read(vec![question(false, false), question(false, false)])
    }

    #[test]
    fn the_number_keys_pick_for_the_first_question_left_unanswered() {
        let read = read_two();
        let mut draft = Draft::new(&read);
        assert_eq!(draft.current(&read), 0);
        draft.pick(&read, 0, 1);
        assert_eq!(draft.current(&read), 1);
        draft.pick(&read, 1, 2);
        assert_eq!(draft.current(&read), 1);
    }

    #[test]
    fn the_card_shows_while_the_host_tells_a_question_and_goes_when_it_clears_it() {
        let work = WorkSnapshot::default();
        let mut details = DetailsWork::default();
        let shown = |details: &DetailsWork, session: &str| {
            pending(Some(Work::new(&work, details)), session).map(|q| q.wait)
        };
        assert_eq!(shown(&details, "s"), None);
        let change = |question| DetailsChange::Question {
            session: "s".into(),
            question,
        };
        details.apply(change(Some(read(vec![question(false, false)]))));
        assert_eq!(shown(&details, "s"), Some(7));
        assert_eq!(shown(&details, "other"), None);
        let mut next = read(vec![question(false, false)]);
        next.wait = 8;
        details.apply(change(Some(next)));
        assert_eq!(shown(&details, "s"), Some(8));
        details.apply(change(None));
        assert_eq!(shown(&details, "s"), None);
        assert!(pending(None, "s").is_none());
    }
}
