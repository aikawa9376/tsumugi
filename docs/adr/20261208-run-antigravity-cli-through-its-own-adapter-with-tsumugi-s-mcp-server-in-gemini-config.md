# Run Antigravity CLI through its own adapter with Tsumugi's MCP server in Gemini config

Status: Accepted

## Context

Google Antigravity CLI (`agy`) is a terminal coding agent with its own interactive
interface, model list (`agy models`), account quota report (`agy usage --json`),
conversation metadata (`~/.gemini/antigravity-cli/cache/conversation_metadata.json`),
JSONL transcripts (`~/.gemini/antigravity-cli/brain/<id>/.system_generated/logs/transcript.jsonl`),
and prompt history (`~/.gemini/antigravity-cli/history.jsonl`). Running it only as a
command agent leaves Tsumugi blind to its models, quota, conversations, prompt
history, and MCP tools.

Unlike Claude Code, Codex, Pi, OpenCode and Cursor CLI, `agy`'s interactive interface
provides no environment variable to relocate its login and state directory from
`$HOME/.gemini/`, and takes no per-run flag to attach an MCP server: it loads MCP
servers from `~/.gemini/config/mcp_config.json` and project configuration.

## Decision

Antigravity CLI runs through a dedicated adapter (`Agent::Antigravity`) that starts
`agy`, asks `agy models` for models and `agy usage --json` for account quota and login
standing, launches `agy acp --login` for interactive sign-in, judges state and dialogs
from its screen via bundled screen rules, and reads past conversations, live
transcripts, token usage and prompt history from `~/.gemini/antigravity-cli/`.

A profile for Antigravity always runs in the terminal's own environment and refuses a
separate `home`. Before starting an Antigravity session, once `agy` is found, Tsumugi
registers its `tsumugi` MCP server in `~/.gemini/config/mcp_config.json`, preserving
other servers and leaving non-JSON files untouched; outside a session Tsumugi started,
the server offers no tools. A read-only Antigravity session runs in `plan` mode with
`--sandbox`.

## Alternatives considered

- Keep Antigravity in the command-agent catalog alone. Users could start `agy`, but
  would get no model list, quota usage, conversation viewer, past conversation resume,
  prompt history, read-only mode, or Tsumugi MCP tools.
- Fake per-profile logins by overriding `HOME`. Changing `HOME` breaks Git, SSH,
  shells and every tool the agent runs in its terminal.
- Write Tsumugi's MCP server into each repository's configuration. That would dirty
  working trees and leak machine-specific Tsumugi paths into tracked files.
- Load custom Antigravity hooks or plugins to report state. `agy`'s screen rules and
  transcript files already supply state, dialogs, tool calls and token metrics without
  mutating the user's hooks or plugin configuration.

## Consequences

- Antigravity profiles cannot keep separate per-profile login folders; all profiles
  share the terminal's `~/.gemini/` login.
- Antigravity runs outside Tsumugi also see the `tsumugi` entry in
  `~/.gemini/config/mcp_config.json`, where the server exposes no tools.
- A non-JSON `mcp_config.json` is left untouched and the session starts without
  Tsumugi's MCP tools.
- Two Antigravity sessions begun in the same directory at the same time leave their
  conversations undiscovered until one is unambiguous.
- Future `agy` releases that change `models`, `usage --json`, transcript layout, or
  screen wording may require updating the parser or screen rules.
