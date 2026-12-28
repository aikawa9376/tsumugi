//! What the bot sheet shows of a bot's connectors and the script that signs
//! one in: an interactive shell script for a terminal on the work machine, so
//! that the client's secret goes from the user's keyboard to the work host's
//! private file and through no window.
use std::path::Path;

use tsumugi_model::bot::Bot;
use tsumugi_model::connector::{CATALOG, Connector, REDIRECT_URI};
use tsumugi_protocol::BotConnector;

/// `text` as one word of a POSIX shell, however it is spelled.
fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

/// What the sheet shows of each connector of `bot`: whether it is on, its
/// client is kept and it is signed in, with the script that signs it in by
/// `program`, the work host's own executable, for the project the bot is of.
pub(crate) fn read(dir: &Path, program: &Path, bot: &Bot) -> Vec<BotConnector> {
    CATALOG
        .iter()
        .map(|found| {
            let status = crate::connectors::status(dir, &bot.id, found.id);
            BotConnector {
                id: found.id.to_owned(),
                label: found.label.to_owned(),
                enabled: bot.connectors.iter().any(|on| on == found.id),
                client: status.client,
                signed_in: status.signed_in,
                sign_in: sign_in_script(program, &bot.id, &bot.project, found, status.client),
            }
        })
        .collect()
}

/// The script that signs the bot `bot` of the project `project` in to
/// `found`: it asks for the client unless the one kept is reused, runs the
/// work host's `login`, takes the address the browser ended on and finishes
/// the login with it, stopping at the first step that fails. The secret is
/// read without being shown and handed over on standard input only.
fn sign_in_script(
    program: &Path,
    bot: &str,
    project: &str,
    found: &Connector,
    client_kept: bool,
) -> String {
    let hint = if found.id == "google" {
        "\nprintf '%s\\n' \"If Google's servers answer 401 invalid_token though you are signed in, the OAuth client lacks \\\"Use this client for an AI-powered agent\\\" or the MCP and product APIs are not enabled in its Google Cloud project.\""
    } else {
        ""
    };
    format!(
        r#"#!/bin/sh
tsumugi={program}
bot={bot}
project={project}
connector={connector}
label={label}
redirect={redirect}
registration={registration}
kept={kept}

stop() {{
    printf '\n%s\n' "$1" >&2
    exit 1
}}

printf 'Signing in %s for this bot\n\n' "$label"
printf 'Register an OAuth client at:\n  %s\nand add this redirect address to it:\n  %s\n\n' "$registration" "$redirect"

reuse=n
if [ "$kept" = y ]; then
    printf 'A client is already kept. Reuse it? [Y/n] '
    read -r answer
    case "$answer" in
        n | N | no | No | NO) ;;
        *) reuse=y ;;
    esac
fi

if [ "$reuse" != y ]; then
    printf 'Client id: '
    read -r client_id
    [ -n "$client_id" ] || stop 'A client needs an id.'
    printf 'Client secret (not shown): '
    saved=$(stty -g 2>/dev/null)
    stty -echo 2>/dev/null
    trap '[ -n "$saved" ] && stty "$saved" 2>/dev/null' EXIT INT TERM
    read -r secret
    [ -n "$saved" ] && stty "$saved" 2>/dev/null
    trap - EXIT INT TERM
    printf '\n'
    [ -n "$secret" ] || stop 'A client needs a secret.'
    printf '%s\n' "$secret" | "$tsumugi" bot connector client "$bot" "$connector" --project "$project" --client-id "$client_id" || stop 'The client was not kept.'
    secret=
fi

"$tsumugi" bot connector login "$bot" "$connector" --project "$project" || stop 'The login did not start.'
printf '\nAfter you allow access, paste the whole address the browser ended on: '
read -r redirected
[ -n "$redirected" ] || stop 'No address was pasted.'
printf '%s\n' "$redirected" | "$tsumugi" bot connector login "$bot" "$connector" --project "$project" --finish || stop 'The sign-in did not finish.'
printf '\nDone. Press Refresh in the bot sheet to see it.\n'{hint}
"#,
        program = quoted(&program.to_string_lossy()),
        bot = quoted(bot),
        project = quoted(project),
        connector = quoted(found.id),
        label = quoted(found.label),
        redirect = quoted(REDIRECT_URI),
        registration = quoted(found.registration),
        kept = if client_kept { "y" } else { "n" },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bot(connectors: &[&str]) -> Bot {
        Bot {
            id: "b1".into(),
            project: "p1".into(),
            name: "Reviewer".into(),
            description: String::new(),
            role: None,
            profile: None,
            model: None,
            effort: None,
            connectors: connectors.iter().map(|c| c.to_string()).collect(),
            mcp_servers: Vec::new(),
            picture: None,
            cross_project_read: false,
            home: std::path::PathBuf::new(),
        }
    }

    fn script(program: &str, kept: bool) -> String {
        let google = tsumugi_model::connector::find("google").unwrap();
        sign_in_script(Path::new(program), "b1", "p1", google, kept)
    }

    #[test]
    fn a_connector_is_read_with_whether_it_is_on_and_how_far_its_sign_in_is() {
        let dir = tempfile::tempdir().unwrap();
        crate::connectors::set_client(dir.path(), "b1", "google", "id", "secret").unwrap();
        let rows = read(dir.path(), Path::new("/bin/tsumugi"), &bot(&["slack"]));
        let by = |id: &str| rows.iter().find(|row| row.id == id).unwrap();
        assert_eq!(
            rows.iter().map(|row| row.id.as_str()).collect::<Vec<_>>(),
            ["slack", "google"]
        );
        assert!(by("slack").enabled && !by("slack").client && !by("slack").signed_in);
        assert!(!by("google").enabled && by("google").client && !by("google").signed_in);
        assert!(by("google").sign_in.contains("kept=y"));
        assert!(by("slack").sign_in.contains("kept=n"));
    }

    #[test]
    fn what_is_read_holds_no_secret_or_token() {
        let dir = tempfile::tempdir().unwrap();
        crate::connectors::set_client(dir.path(), "b1", "google", "the-client-id", "the-secret")
            .unwrap();
        let rows = read(dir.path(), Path::new("/bin/tsumugi"), &bot(&[]));
        let all = serde_json::to_string(&rows).unwrap();
        assert!(!all.contains("the-secret"), "{all}");
        assert!(!all.contains("the-client-id"), "{all}");
    }

    #[test]
    fn the_script_names_the_registration_page_and_the_redirect_address() {
        let script = script("/bin/tsumugi", false);
        assert!(
            script.contains(
                tsumugi_model::connector::find("google")
                    .unwrap()
                    .registration
            )
        );
        assert!(script.contains(REDIRECT_URI));
        assert!(script.contains("invalid_token"), "the 401 hint of google");
        let slack = sign_in_script(
            Path::new("/bin/tsumugi"),
            "b1",
            "p1",
            tsumugi_model::connector::find("slack").unwrap(),
            false,
        );
        assert!(!slack.contains("invalid_token"));
    }

    #[test]
    fn the_script_quotes_the_program_and_the_names_it_runs() {
        let script = sign_in_script(
            Path::new("/opt/it's here/$(tsumugi)"),
            "b 1;rm",
            "p'1",
            tsumugi_model::connector::find("slack").unwrap(),
            true,
        );
        assert!(script.contains(r"tsumugi='/opt/it'\''s here/$(tsumugi)'"));
        assert!(script.contains("bot='b 1;rm'"));
        assert!(script.contains(r"project='p'\''1'"));
        assert!(script.contains(r#""$tsumugi" bot connector login "$bot""#));
    }

    #[test]
    fn the_script_reads_the_secret_unshown_and_hands_it_over_on_standard_input_only() {
        let script = script("/bin/tsumugi", false);
        assert!(script.contains("stty -echo"));
        assert!(
            script.contains(r#"printf '%s\n' "$secret" | "$tsumugi" bot connector client"#),
            "{script}"
        );
        assert!(
            !script.contains("--client-secret")
                && !script
                    .lines()
                    .any(|line| line.trim_start().starts_with("echo")),
            "the secret is no argument and is never echoed"
        );
    }

    #[test]
    fn the_script_stops_at_the_first_step_that_fails() {
        let script = script("/bin/tsumugi", true);
        for step in ["client", "login", "--finish"] {
            let line = script
                .lines()
                .find(|line| line.contains("bot connector") && line.contains(step))
                .unwrap_or_else(|| panic!("no {step} step"));
            assert!(line.contains("|| stop "), "{line}");
        }
        assert!(script.contains("Reuse it? [Y/n]"));
    }

    /// Runs the script with `input` typed to it and a stand-in for tsumugi
    /// that records what each call was given; answers the record and the
    /// script's exit status.
    #[cfg(unix)]
    fn run(input: &str, kept: bool, failing: Option<&str>) -> (String, bool) {
        use std::io::Write;
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("log");
        let fake = dir.path().join("tsumugi");
        std::fs::write(
            &fake,
            format!(
                "#!/bin/sh\necho \"call: $*\" >> '{log}'\ncase \"$*\" in *' client '*|*--finish) while read -r line; do echo \"stdin: $line\" >> '{log}'; done;; esac\n[ \"$*\" = '{failing}' ] && exit 1\nexit 0\n",
                log = log.display(),
                failing = failing.unwrap_or("-"),
            ),
        )
        .unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut child = std::process::Command::new("/bin/sh")
            .arg("-c")
            .arg(script(&fake.to_string_lossy(), kept))
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        let ok = child.wait().unwrap().success();
        (std::fs::read_to_string(&log).unwrap_or_default(), ok)
    }

    #[test]
    #[cfg(unix)]
    fn the_secret_typed_reaches_the_client_command_on_standard_input_and_not_as_an_argument() {
        let (log, ok) = run(
            "my-id\nmy-secret\nhttp://localhost:47293/callback?code=c\n",
            false,
            None,
        );
        assert!(ok, "{log}");
        assert!(
            log.contains("call: bot connector client b1 google --project p1 --client-id my-id\n")
        );
        assert!(log.contains("stdin: my-secret\n"));
        assert!(!log.contains(
            "call: bot connector client b1 google --project p1 --client-id my-id my-secret"
        ));
        assert!(log.contains("call: bot connector login b1 google --project p1\n"));
        assert!(log.contains("call: bot connector login b1 google --project p1 --finish\nstdin: http://localhost:47293/callback?code=c\n"));
        for line in log.lines().filter(|line| line.starts_with("call:")) {
            assert!(!line.contains("my-secret"), "{line}");
        }
    }

    #[test]
    #[cfg(unix)]
    fn a_kept_client_is_reused_unless_the_user_declines_it() {
        let paste = "http://localhost:47293/callback?code=c\n";
        let (log, ok) = run(&format!("\n{paste}"), true, None);
        assert!(ok && !log.contains("connector client"), "{log}");
        let (log, ok) = run(&format!("n\nid\ns\n{paste}"), true, None);
        assert!(ok && log.contains("connector client"), "{log}");
    }

    #[test]
    #[cfg(unix)]
    fn the_script_ends_at_the_step_that_failed_and_goes_no_further() {
        let (log, ok) = run(
            "id\ns\nhttp://x\n",
            false,
            Some("bot connector login b1 google --project p1"),
        );
        assert!(!ok);
        assert!(log.contains("connector client"));
        assert!(!log.contains("--finish"), "{log}");
    }

    #[test]
    fn the_script_is_valid_posix_shell() {
        #[cfg(unix)]
        for kept in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("sign-in.sh");
            std::fs::write(&file, script("/bin/tsumugi", kept)).unwrap();
            let checked = std::process::Command::new("/bin/sh")
                .arg("-n")
                .arg(&file)
                .output()
                .unwrap();
            assert!(
                checked.status.success(),
                "{}",
                String::from_utf8_lossy(&checked.stderr)
            );
        }
    }
}
