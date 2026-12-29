//! What a search of a page found.

use serde::Deserialize;

/// What a search found.
#[derive(Debug, Default, Deserialize, PartialEq, Eq)]
pub struct Outcome {
    found: bool,
    total: usize,
    ordinal: usize,
}

impl Outcome {
    /// What the bar says of it.
    pub fn label(&self) -> String {
        match (self.found, self.total, self.ordinal) {
            (_, 0, _) | (false, ..) => "No matches".into(),
            (true, total, 0) => format!("{total} matches"),
            (true, total, at) => format!("{at} of {total}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outcome(found: bool, total: usize, ordinal: usize) -> Outcome {
        Outcome {
            found,
            total,
            ordinal,
        }
    }

    #[test]
    fn the_bar_says_how_far_through_the_matches_the_one_shown_is() {
        assert_eq!(outcome(true, 12, 3).label(), "3 of 12");
        assert_eq!(outcome(true, 12, 0).label(), "12 matches");
        assert_eq!(outcome(false, 0, 0).label(), "No matches");
        assert_eq!(outcome(false, 4, 0).label(), "No matches");
    }

    #[test]
    fn what_the_script_answers_is_read() {
        let answer = r#"{"found":true,"total":5,"ordinal":2}"#;
        assert_eq!(
            serde_json::from_str::<Outcome>(answer).unwrap(),
            outcome(true, 5, 2)
        );
    }
}
