# Keep general MCP servers on the work host and give them to every new session

Status: Accepted

## Context

Orca has one place, Settings → MCP servers, where the user adds a server once
and every agent they start uses it. Tsumugi drives several agents, each with
its own MCP configuration in its own file, so a server the user wants
everywhere has to be set up three times, and set up again for each agent
added later. The connectors of a bot
(`20261205-give-a-bot-its-connectors-as-mcp-servers-of-every-session-it-starts-and-keep-their-sign-ins-on-the-work-host.md`)
are a different thing: a catalog Tsumugi ships, signed in per bot by OAuth.
What the user wants here is their own list: any server, with the API key or
header it takes, for every session.

## Decision

The user manages general MCP servers once, on the work host, and every new
session of an agent that takes MCP servers is started with the enabled ones.
Tsumugi's definitions are the source: the agents' own configuration files are
never written by Tsumugi, only read for listing.

The work host keeps the definitions in a file of its own data, and the values
of secrets in another, private one. The definitions are not kept in the
settings, which are sent to every window and phone. A definition is a name
that becomes the agent's tool prefix, whether it is enabled, the agents it is
limited to, and either a remote server (address and headers) or a local
command (program, arguments and environment). Names Tsumugi's own servers and
the connectors' servers use are refused.

Secret values are write-only. A save may carry a new value, which crosses the
connection once, like a password field, and is kept in the private file;
nothing the work host answers, tells, logs or prints holds one, so a client
sees only names and whether a value is set. Tsumugi resolves them only inside
its own processes. A session's launch holds no value: the agent is given a
local server that is `tsumugi` run with the server's name, which reads the
definition when the agent starts it, runs the command or bridges the remote
server with the headers, and ends with the agent. An agent is given them only
by a way that leaves its own and the user's files alone: its launch, or the
extension or plugin Tsumugi owns for it. Claude, Codex and OpenCode take them
in the launch, Pi through the extension Tsumugi loads into each run, and
Antigravity through Tsumugi's own plugin. An agent with no such way, today
Cursor, is not given them, and Tsumugi says so.

A client changes the list as it read it: a save names the revision it was
made from, and one that is stale is refused with the list as it is now.

The work host, not the window, makes the user confirm what runs. An entry that
is new or whose address or command, arguments, environment names, header names
or origin changed is not enabled by a save unless the save names the
fingerprint the user reviewed. The confirmation is a summary the host
produces, of who provides the server and exactly what it connects to or runs.

Servers are found in the official MCP registry, searched from the work host.
A result is a candidate that is converted to a draft definition the user
reviews; nothing is added by searching.

Changes apply to sessions started afterwards, not to running ones.

## Alternatives considered

- **Write each agent's own configuration file.** It would own files Tsumugi
  does not define, each agent's format and scopes change under it, and a
  user's hand-made entries could be overwritten or lost. Tsumugi's list also
  could not tell which entries are its own.
- **Keep the definitions in the settings.** The settings text is sent to every
  window and phone, which must never receive a secret, and a rejected edit of
  the text would put a user's API keys at stake in a file they edit by hand.
- **Enter secrets only in a terminal on the work machine, as the connectors'
  sign-in does** (`20261205-…`). One OAuth client secret is typed once; API
  keys for many servers are typed in a form, and a terminal step per key
  would make the page unusable. Write-only values keep the same promise that
  nothing returns a secret.
- **Put the values in the agent's launch.** Arguments and environment of a
  launch are visible to every process of the user and reach logs, so a secret
  is resolved in the process the agent starts instead.
- **Write the other agents' own files to reach them.** Cursor takes servers
  only from `~/.cursor/mcp.json` and a project's `.cursor/mcp.json`, and no
  flag or variable gives it a server for one run, as its users' reports
  say; its `--plugin-dir` is not known to carry servers. Reaching it would
  mean writing the user's files, so it is left without the servers until it
  takes them another way.
- **Leave the confirmation to the window.** Another client, or a window with
  a bug, would then enable a command that runs on the work machine with one
  call.
- **OAuth for remote servers now.** It needs the connectors' client
  registration and token machinery per server and is left to a later decision;
  a remote server here takes no authentication or static headers.

## Consequences

- A user sees the same servers in every agent without editing any agent's
  files, and the agents' own entries stay theirs.
- Anything that lists the definitions answers names and set flags only; a
  secret that was typed and lost has to be typed again.
- An agent that loads a plugin of Tsumugi's for every session, as
  Antigravity does, is declared the servers kept when its last session was
  started, and sessions it runs outside Tsumugi are declared them too.
- A client that does not speak the protocol of this version never sends these
  asks, so a phone is unaffected.
