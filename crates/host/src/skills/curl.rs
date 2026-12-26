//! Reading the network for skills with `curl`, which the work host already
//! needs for connectors, so neither Node nor a package manager is. The
//! pages are bounded, and only the hosts skills are fetched from are reached.

use std::io::Read;
use std::process::{Command, Stdio};

use tsumugi_agents::skills::external::{Fetch, FetchError, Get};

/// The hosts a skill is searched on or read from.
const HOSTS: [&str; 3] = ["api.github.com", "raw.githubusercontent.com", "skills.sh"];

/// What `curl` is asked for, with a name of its own as the client.
pub(crate) struct Curl;

/// Whether `url` is an address on one of the [`HOSTS`], over https.
fn allowed(url: &str) -> bool {
    url.strip_prefix("https://")
        .and_then(|rest| rest.split(['/', '?']).next())
        .is_some_and(|host| HOSTS.contains(&host))
        && !url.chars().any(|c| c.is_control() || c == ' ')
}

/// What a reply says, from the body curl printed followed by a new line and
/// the status it was answered with.
fn interpret(printed: &[u8]) -> Result<Vec<u8>, FetchError> {
    let at = printed
        .iter()
        .rposition(|b| *b == b'\n')
        .ok_or_else(|| FetchError::Failed("The answer was cut short".into()))?;
    let (body, status) = (&printed[..at], &printed[at + 1..]);
    let status: u16 = String::from_utf8_lossy(status)
        .trim()
        .parse()
        .map_err(|_| FetchError::Failed("The answer has no status".into()))?;
    match status {
        200..=299 => Ok(body.to_vec()),
        404 | 410 | 422 => Err(FetchError::NotFound),
        403 | 429 => Err(FetchError::Failed(
            "GitHub is limiting requests from this machine; try again later".into(),
        )),
        other => Err(FetchError::Failed(format!("The server answered {other}"))),
    }
}

impl Fetch for Curl {
    fn get(&self, request: &Get) -> Result<Vec<u8>, FetchError> {
        if !allowed(&request.url) {
            return Err(FetchError::Failed(
                "That address is not one skills are read from".into(),
            ));
        }
        tsumugi_sys::spawned::count(tsumugi_sys::spawned::Kind::Other);
        let mut child = Command::new("curl")
            .args([
                "--silent",
                "--show-error",
                "--location",
                "--proto",
                "=https",
                "--proto-redir",
                "=https",
                "--max-redirs",
                "3",
                "--max-time",
                "30",
                "--max-filesize",
                &request.limit.to_string(),
                "--header",
                &format!("Accept: {}", request.accept),
                "--header",
                "User-Agent: tsumugi-skills",
                "--header",
                "X-GitHub-Api-Version: 2022-11-28",
                "--write-out",
                "\n%{http_code}",
                "--url",
                &request.url,
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| {
                FetchError::Failed(format!("Cannot run curl, which fetching skills needs: {e}"))
            })?;
        // curl cannot always tell the size beforehand, so the bound is kept
        // here too, with room for the status after the body.
        let mut printed = Vec::new();
        let room = request.limit as u64 + 16;
        let mut stdout = child
            .stdout
            .take()
            .ok_or_else(|| FetchError::Failed("no output".into()))?;
        let read = (&mut stdout).take(room).read_to_end(&mut printed);
        let over = printed.len() as u64 >= room;
        if over {
            let _ = child.kill();
        }
        let done = child
            .wait_with_output()
            .map_err(|e| FetchError::Failed(e.to_string()))?;
        if over {
            return Err(FetchError::TooLarge);
        }
        read.map_err(|e| FetchError::Failed(e.to_string()))?;
        if done.status.code() == Some(63) {
            return Err(FetchError::TooLarge);
        }
        if !done.status.success() {
            return Err(FetchError::Failed(format!(
                "curl failed: {}",
                String::from_utf8_lossy(&done.stderr).trim()
            )));
        }
        interpret(&printed).and_then(|body| {
            if body.len() > request.limit {
                Err(FetchError::TooLarge)
            } else {
                Ok(body)
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_https_addresses_of_the_hosts_skills_come_from_are_reached() {
        for url in [
            "https://api.github.com/repos/a/b/commits/HEAD",
            "https://raw.githubusercontent.com/a/b/c/SKILL.md",
            "https://skills.sh/api/search?q=x",
        ] {
            assert!(allowed(url), "{url}");
        }
        for url in [
            "http://api.github.com/x",
            "https://api.github.com.evil.example/x",
            "https://evil.example/https://api.github.com/",
            "https://api.github.com@evil.example/x",
            "https://skills.sh/a b",
            "file:///etc/passwd",
            "https://",
            "",
        ] {
            assert!(!allowed(url), "{url}");
        }
    }

    #[test]
    fn a_reply_is_its_body_when_the_status_is_good_and_a_clear_error_when_not() {
        assert_eq!(interpret(b"hello\n200").unwrap(), b"hello");
        assert_eq!(interpret(b"line1\nline2\n200").unwrap(), b"line1\nline2");
        assert_eq!(interpret(b"\n200").unwrap(), b"");
        assert_eq!(interpret(b"{}\n404").unwrap_err(), FetchError::NotFound);
        assert!(
            matches!(interpret(b"x\n403"), Err(FetchError::Failed(m)) if m.contains("limiting"))
        );
        assert!(matches!(interpret(b"x\n500"), Err(FetchError::Failed(m)) if m.contains("500")));
        assert!(interpret(b"no status").is_err());
        assert!(interpret(b"x\nabc").is_err());
    }
}
