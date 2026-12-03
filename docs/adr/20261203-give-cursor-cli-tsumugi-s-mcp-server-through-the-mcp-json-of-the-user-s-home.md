# Give Cursor CLI Tsumugi's MCP server through the mcp.json of the user's home

Status: Accepted

## Context

Every session reaches Tsumugi and other sessions through Tsumugi's MCP server,
which the other agents are handed for one run. Cursor CLI takes no server for
one run: it loads only those named in the `mcp.json` of the user's home or of
the project, and the one in its home is the same file Cursor's editor reads.
Its ask and plan modes take MCP tools away.

## Decision

Before starting a Cursor session, once Cursor's program is found, Tsumugi puts
its server in the `mcp.json` of the user's home, keeping whatever else the file
holds, and starts Cursor approving the servers it names. Outside a session
Tsumugi started, the server offers no tools. A read-only Cursor session runs in
agent mode within its sandbox.

## Alternatives considered

- Write the server into the project's `mcp.json`. It would show in the
  repository as a change of the user's, and a project whose file is in Git
  would carry Tsumugi's path to everyone who clones it.
- Move Cursor's home for each session. Its login and settings live there too,
  so every session would lose them.
- Leave the entry to the user. A Cursor session would have none of Tsumugi's
  tools until the user learnt to add it, and the path to Tsumugi can change
  with each install.
- Keep read-only sessions in ask mode. They would lose the tools a project's
  leader hands its work on through.

## Consequences

- Cursor's editor and Cursor runs outside Tsumugi list a `tsumugi` server
  with no tools.
- A file that is not a JSON object is left alone, and the session runs without
  Tsumugi's tools.
- A read-only Cursor session is kept by its sandbox alone and can still edit
  within its directory.
