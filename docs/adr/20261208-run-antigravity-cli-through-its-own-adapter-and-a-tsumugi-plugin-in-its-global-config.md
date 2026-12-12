# Run Antigravity CLI through its own adapter and a Tsumugi plugin in its global config

Status: Accepted

## Context

Google Antigravity CLI (`agy`) is a terminal coding agent with its own interactive
interface, model list, account quota report, conversation metadata, JSONL transcripts
and prompt history. Running it only as a command agent leaves Tsumugi blind to its
models, quota, conversations, prompt history and MCP tools.

Unlike Claude Code, Codex, Pi, OpenCode and Cursor CLI, `agy` provides no environment
variable to relocate its login and state from `$HOME/.gemini/`, and takes no per-run
flag to attach an MCP server or a hook. It loads both from plugins under its global
customization root.

Reading what `agy` leaves on disk was not enough. A conversation started in a
folder that is not a Git repository carries no workspace in its metadata, so such
sessions, task folders and the scratch folder among them, never found theirs. And
`agy` has no channel for messages from outside: it cuts every MCP tool call at three
minutes, so a session that waits for other sessions had to loop on `wait`, and every
wake re-reads its whole context, which drains the quota.

## Decision

Antigravity CLI runs through a dedicated adapter that starts `agy`, asks it for its
models, quota and login standing, judges state and dialogs from its screen, and reads
its conversations, transcripts and prompt history from `~/.gemini/antigravity-cli/`.

Tsumugi installs, and keeps current, a plugin of its own in `agy`'s global
customization root, before it starts any Antigravity session. The plugin carries
Tsumugi's MCP server and `agy`'s lifecycle hooks. The hooks tell the work host which
conversation a session holds, and hand the session the messages other sessions sent
it, through the hooks' answers and through `agy`'s own API. An Antigravity agent so
ends its turn to wait for messages instead of looping on a tool. The plugin also
declares the connector proxies of the catalog, since a flag of one run cannot give a
session its bot's connectors; each proxy asks the work host, by the session's
credential, whether its session has the connector, and offers no tools when it has not.

The plugin replaces the entry Tsumugi once wrote into the global MCP configuration,
which Tsumugi removes, and nothing else of the user's. Outside a session Tsumugi
started, the server offers no tools and the hooks do nothing.

A profile for Antigravity always runs in the terminal's own environment and refuses a
separate `home`. A read-only Antigravity session runs in `plan` mode with `--sandbox`.

## Alternatives considered

- Read only what `agy` writes, and keep the server in the global MCP configuration.
  It cannot tell the conversation of a session begun outside a Git repository, and
  it leaves messages to a polling `wait`, which `agy` cuts at three minutes and which
  costs a whole context at each wake.
- Keep the hooks and the server in different places, the server in the user's global
  MCP file. A server named in both would load twice, and Tsumugi would keep editing a
  file of the user's.
- Type incoming messages into `agy`'s terminal as keystrokes. They would race with
  what the user is typing and with dialogs.
- Write the server and hooks into each repository's customization. That would dirty
  working trees and leak machine-specific paths into tracked files.
- Fake per-profile logins by overriding `HOME`. It breaks Git, SSH, shells and every
  tool the agent runs.

## Consequences

- Tsumugi writes into the user's `~/.gemini/config/`. Antigravity runs outside
  Tsumugi load the plugin too, where the server and hooks do nothing.
- Antigravity profiles cannot keep separate per-profile login folders.
- A session's conversation is known exactly once its first hook has run; what `agy`
  records of the last conversation per directory stands in until then.
- An idle session is handed a message through `agy`'s API only when the hooks have
  told Tsumugi where that API is.
- A user who switches the plugin off leaves their sessions without Tsumugi's tools
  and hooks.
- Future `agy` releases that change the hooks, the plugin layout, its `models` and
  `usage --json` output, the transcript layout or the screen wording may require
  updating the adapter or the screen rules.
