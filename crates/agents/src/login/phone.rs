//! The browser challenge the agent prints during a phone-guided sign-in.

use std::sync::LazyLock;

use regex::Regex;
use tsumugi_model::Agent;

pub enum PhoneChallenge {
    PasteCode { url: String },
    DeviceCode { url: String, code: String },
}

#[derive(Default)]
pub struct PhonePrompt {
    step: Step,
}

#[derive(Default)]
enum Step {
    #[default]
    Heading,
    Url,
    DeviceHeading(String),
    DeviceCode(String),
    Done,
}

impl PhonePrompt {
    /// Read only the lines that describe the browser challenge.
    pub fn read(&mut self, agent: Agent, line: &[u8]) -> Option<PhoneChallenge> {
        if matches!(self.step, Step::Done) {
            return None;
        }
        static CONTROL: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"\x1b(?:\[[0-?]*[ -/]*[@-~]|\][^\x07\x1b]*(?:\x07|\x1b\\))").unwrap()
        });
        static HTTPS: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"^https://[a-zA-Z0-9.-]+(?::[0-9]+)?(?:[/?#][!-~]*)?$").unwrap()
        });
        static DEVICE_CODE: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"^[A-Z0-9]{3,}-[A-Z0-9]{3,}$").unwrap());
        let line = CONTROL.replace_all(std::str::from_utf8(line).ok()?, "");
        let line = line.trim();
        match (&mut self.step, agent) {
            (Step::Heading, Agent::Claude)
                if matches!(line, "If the browser didn't open, visit:" | "Sign in at:") =>
            {
                self.step = Step::Url
            }
            (Step::Heading, Agent::Codex)
                if line.starts_with("1. Open this link in your browser") =>
            {
                self.step = Step::Url
            }
            (Step::Url, agent) if line.len() <= 4096 && HTTPS.is_match(line) => {
                if agent == Agent::Claude {
                    self.step = Step::Done;
                    return Some(PhoneChallenge::PasteCode {
                        url: line.to_owned(),
                    });
                }
                self.step = Step::DeviceHeading(line.into());
            }
            (Step::DeviceHeading(url), Agent::Codex)
                if line.starts_with("2. Enter this one-time code") =>
            {
                self.step = Step::DeviceCode(std::mem::take(url));
            }
            (Step::DeviceCode(url), Agent::Codex)
                if line.len() <= 32 && DEVICE_CODE.is_match(line) =>
            {
                let url = std::mem::take(url);
                self.step = Step::Done;
                return Some(PhoneChallenge::DeviceCode {
                    url,
                    code: line.to_owned(),
                });
            }
            _ => {}
        }
        None
    }
}
