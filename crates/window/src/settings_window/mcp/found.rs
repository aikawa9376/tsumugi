//! The servers other tools have, grouped by the file they were found in.

use std::collections::BTreeMap;

use tsumugi_protocol::{DiscoveredMcpServer, McpDiscoveryProblem, McpSource};

/// The tool and, where it says, the project of a source, as the page names
/// it.
pub(super) fn source_label(source: &McpSource) -> String {
    match source {
        McpSource::ClaudeUser => "Claude Code · user".into(),
        McpSource::ClaudeProject { project } => format!("Claude Code · project {project}"),
        McpSource::ClaudeRepo { project } => format!("Repository .mcp.json · {project}"),
        McpSource::Codex => "Codex".into(),
        McpSource::CursorUser => "Cursor · user".into(),
        McpSource::CursorRepo { project } => format!("Cursor · repository {project}"),
        McpSource::OpenCodeUser => "OpenCode · user".into(),
        McpSource::OpenCodeRepo { project } => format!("OpenCode · repository {project}"),
        McpSource::Antigravity => "Antigravity".into(),
    }
}

/// Where a source is listed among the others.
fn rank(source: &McpSource) -> u8 {
    match source {
        McpSource::ClaudeUser => 0,
        McpSource::ClaudeProject { .. } => 1,
        McpSource::ClaudeRepo { .. } => 2,
        McpSource::Codex => 3,
        McpSource::CursorUser => 4,
        McpSource::CursorRepo { .. } => 5,
        McpSource::OpenCodeUser => 6,
        McpSource::OpenCodeRepo { .. } => 7,
        McpSource::Antigravity => 8,
    }
}

/// What was found in one file, or what stopped it being read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Group<'a> {
    pub label: String,
    pub path: &'a str,
    pub servers: Vec<&'a DiscoveredMcpServer>,
    pub problem: Option<&'a str>,
}

/// The finds, a group to each file in the order of the tools, and with them
/// the files that could not be read.
pub(super) fn groups<'a>(
    found: &'a [DiscoveredMcpServer],
    problems: &'a [McpDiscoveryProblem],
) -> Vec<Group<'a>> {
    let mut by_file: BTreeMap<(u8, String, &str), Group<'a>> = BTreeMap::new();
    let files = found
        .iter()
        .map(|server| (&server.source, server.path.as_str()))
        .chain(
            problems
                .iter()
                .map(|problem| (&problem.source, problem.path.as_str())),
        );
    for (source, path) in files {
        let label = source_label(source);
        by_file
            .entry((rank(source), label.clone(), path))
            .or_insert_with(|| Group {
                label,
                path,
                servers: Vec::new(),
                problem: None,
            });
    }
    for server in found {
        let key = (
            rank(&server.source),
            source_label(&server.source),
            server.path.as_str(),
        );
        if let Some(group) = by_file.get_mut(&key) {
            group.servers.push(server);
        }
    }
    for problem in problems {
        let key = (
            rank(&problem.source),
            source_label(&problem.source),
            problem.path.as_str(),
        );
        if let Some(group) = by_file.get_mut(&key) {
            group.problem = Some(&problem.problem);
        }
    }
    by_file.into_values().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_protocol::McpTarget;

    fn found(name: &str, source: McpSource, path: &str) -> DiscoveredMcpServer {
        DiscoveredMcpServer {
            name: name.into(),
            target: McpTarget::Remote {
                url: "https://x.example".into(),
            },
            entries: vec![],
            source,
            path: path.into(),
            enabled: None,
            kept: false,
        }
    }

    #[test]
    fn each_source_is_named_by_its_tool_and_its_project() {
        let project = || "/w/app".to_string();
        let labels: Vec<String> = [
            McpSource::ClaudeUser,
            McpSource::ClaudeProject { project: project() },
            McpSource::ClaudeRepo { project: project() },
            McpSource::Codex,
            McpSource::CursorUser,
            McpSource::CursorRepo { project: project() },
            McpSource::OpenCodeUser,
            McpSource::OpenCodeRepo { project: project() },
            McpSource::Antigravity,
        ]
        .iter()
        .map(source_label)
        .collect();
        let mut unique = labels.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), 9);
        assert!(labels[1].contains("/w/app") && labels[1].contains("Claude"));
        assert!(labels[2].contains(".mcp.json"));
    }

    #[test]
    fn finds_are_grouped_by_file_in_the_order_of_the_tools() {
        let all = vec![
            found("c", McpSource::Codex, "/h/.codex/config.toml"),
            found("a", McpSource::ClaudeUser, "/h/.claude.json"),
            found("b", McpSource::ClaudeUser, "/h/.claude.json"),
            found(
                "d",
                McpSource::ClaudeRepo {
                    project: "/w".into(),
                },
                "/w/.mcp.json",
            ),
        ];
        let groups = groups(&all, &[]);
        let shape: Vec<_> = groups
            .iter()
            .map(|g| {
                (
                    g.path,
                    g.servers
                        .iter()
                        .map(|s| s.name.as_str())
                        .collect::<Vec<_>>(),
                )
            })
            .collect();
        assert_eq!(
            shape,
            [
                ("/h/.claude.json", vec!["a", "b"]),
                ("/w/.mcp.json", vec!["d"]),
                ("/h/.codex/config.toml", vec!["c"]),
            ]
        );
    }

    #[test]
    fn a_file_that_could_not_be_read_is_a_group_with_its_problem() {
        let all = vec![found("a", McpSource::Codex, "/h/c.toml")];
        let problems = vec![
            McpDiscoveryProblem {
                source: McpSource::CursorUser,
                path: "/h/.cursor/mcp.json".into(),
                problem: "not valid JSON".into(),
            },
            McpDiscoveryProblem {
                source: McpSource::Codex,
                path: "/h/c.toml".into(),
                problem: "one entry skipped".into(),
            },
        ];
        let groups = groups(&all, &problems);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].problem, Some("one entry skipped"));
        assert_eq!(groups[0].servers.len(), 1);
        assert_eq!(groups[1].problem, Some("not valid JSON"));
        assert!(groups[1].servers.is_empty());
    }
}
