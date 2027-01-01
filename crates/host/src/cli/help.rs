//! Local help, shared with the parsers' usage errors.

use std::fmt::Write;

pub(crate) struct Operation {
    pub(crate) name: &'static str,
    pub(crate) line: &'static str,
    pub(crate) arguments: &'static str,
    pub(crate) refusals: &'static str,
}

pub(crate) struct Guide {
    pub(crate) noun: &'static str,
    pub(crate) scope: &'static str,
    pub(crate) operations: &'static [Operation],
}

impl Guide {
    pub(crate) fn accepts(&self, verb: &str) -> bool {
        self.operations.iter().any(|op| op.name == verb)
    }

    #[cfg(test)]
    pub(crate) fn check_examples(&self, examples: &[&str], parses: impl Fn(&[String]) -> bool) {
        let mut names = std::collections::BTreeSet::new();
        for example in examples {
            let args: Vec<_> = example.split_whitespace().map(String::from).collect();
            assert!(parses(&args), "{example}");
            assert!(names.insert(args[0].clone()));
            let detail = self.render(Some(&args[0])).unwrap();
            assert!(detail.contains("Refused"), "{detail}");
        }
        assert_eq!(names.len(), self.operations.len());
        for op in self.operations {
            assert!(names.contains(op.name), "{}", op.name);
        }
    }

    fn render(&self, verb: Option<&str>) -> Option<String> {
        let noun = self.noun;
        let mut out = String::new();
        if let Some(name) = verb.or_else(|| self.accepts("").then_some("")) {
            let op = self.operations.iter().find(|op| op.name == name)?;
            let command = format!("{noun} {name}");
            writeln!(
                out,
                "usage: tsumugi {} {}\n\n{}\nRefused when {}",
                command.trim_end(),
                op.arguments,
                op.line,
                op.refusals
            )
            .unwrap();
        } else {
            writeln!(out, "usage: tsumugi {noun} <operation> [arguments]\n").unwrap();
            for op in self.operations {
                writeln!(out, "  {:16} {}", op.name, op.line).unwrap();
            }
            writeln!(
                out,
                "\nRun tsumugi {noun} <operation> --help for arguments."
            )
            .unwrap();
        }
        out.push_str(self.scope);
        Some(out)
    }
}

// Keep the usage available as a static string on both sides of the host socket.
macro_rules! operations {
    ($usage:ident, $noun:literal, $scope:literal, $(($name:literal, $line:literal, $args:literal, $refused:literal)),+ $(,)?) => {
        pub const $usage: &str = concat!("usage:", $(" tsumugi ", $noun, " ", $name, " ", $args, "\n",)+);
        pub(crate) const HELP: $crate::cli::help::Guide = $crate::cli::help::Guide {
            noun: $noun,
            scope: $scope,
            operations: &[$($crate::cli::help::Operation {
                name: $name, line: $line, arguments: $args, refusals: $refused,
            }),+],
        };
    };
}
pub(crate) use operations;

/// Answer before instance selection, routing or any host startup.
pub fn help(args: &[String]) -> Option<String> {
    let noun = args.first()?.as_str();
    if noun == "editor" {
        return None;
    }
    let at = args
        .iter()
        .take_while(|s| *s != "--")
        .position(|s| matches!(s.as_str(), "-h" | "--help"))?;
    if at == 0 {
        return Some(super::USAGE.to_string());
    }
    // After an option it is that option's value, as in `--text --help`.
    if args[at - 1].starts_with('-') {
        return None;
    }
    let guide = match noun {
        "browser" => crate::browser_cli::HELP,
        "terminal" => crate::terminals::HELP,
        "issue" => crate::issue_cli::HELP,
        "session" => crate::start::HELP,
        "worktree" => crate::worktree_cli::HELP,
        "gate" => crate::gate_cli::HELP,
        "ports" => crate::ports::HELP,
        _ => return usage(noun, args).map(String::from),
    };
    let verb = args[1..at]
        .first()
        .map(String::as_str)
        .filter(|s| !s.starts_with('-'));
    guide.render(verb)
}

fn usage(noun: &str, args: &[String]) -> Option<&'static str> {
    Some(match noun {
        "skills" => crate::skills::USAGE,
        "bot" if args.get(1).is_some_and(|word| word == "connector") => {
            crate::bot_connector_cli::USAGE
        }
        "bot" => crate::bot_cli::USAGE,
        "project" => crate::project_cli::USAGE,
        "schedule" => crate::schedule_cli::USAGE,
        "cleanup" => crate::gate_cli::CLEANUP_USAGE,
        "mcp" => crate::delegation::bridge::USAGE,
        "mcp-server" => crate::mcp_servers::run::USAGE,
        "metrics" => "usage: tsumugi metrics [--days N] [--json]",
        "daemon" => "usage: tsumugi daemon [stop | restart] [--force]",
        "host" => "usage: tsumugi host [stop | restart] [--force]",
        "connect" => {
            "usage: tsumugi connect [--check | discover | pair <address> [--name <name>] | ssh <host> [--port <port>] [--remote-port <port>] [--start] [--install] [--name <name>]]"
        }
        "remote" => {
            "usage: tsumugi remote <daemon|host|info|gateway [--listen <address>] [--no-advertise]|tailcat [--pair|enable|disable|status]|pair|devices|revoke <fingerprint>|publish-apk <apk> <build-tools-dir>|enable [--listen <address>] [--no-advertise]|disable> [--instance <name>]"
        }
        _ => return None,
    })
}
