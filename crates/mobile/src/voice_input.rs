//! What came of asking the work machine to correct dictated words.

use crate::manage::Reached;
use tsumugi_protocol::Answer;

/// The corrected words, or why the words stay as they were heard.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum VoiceInputOutcome {
    Refined { text: String },
    Kept { why: String },
}

pub(crate) fn finish(reached: Reached) -> VoiceInputOutcome {
    let why = match reached {
        Reached::Answer(Answer::Told { text }) if !text.trim().is_empty() => {
            return VoiceInputOutcome::Refined { text };
        }
        Reached::Answer(Answer::Failed { text }) => text,
        Reached::Answer(_) => "The work machine answered something else".into(),
        Reached::Unsupported => {
            "The work machine's Tsumugi is too old to correct dictation; update it".into()
        }
        Reached::Failed(why) | Reached::Lost(why) => why,
    };
    VoiceInputOutcome::Kept { why }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_words_from_the_work_machine_replace_those_heard() {
        let told = |text: &str| Reached::Answer(Answer::Told { text: text.into() });
        assert_eq!(
            finish(told("worktree")),
            VoiceInputOutcome::Refined {
                text: "worktree".into()
            }
        );
        for kept in [
            told(" "),
            Reached::Answer(Answer::Done),
            Reached::Unsupported,
            Reached::Failed("offline".into()),
            Reached::Lost("cut".into()),
        ] {
            let VoiceInputOutcome::Kept { why } = finish(kept) else {
                panic!("the words heard were replaced")
            };
            assert!(!why.is_empty());
        }
        assert_eq!(
            finish(Reached::Answer(Answer::Failed {
                text: "no login".into()
            })),
            VoiceInputOutcome::Kept {
                why: "no login".into()
            }
        );
    }
}
