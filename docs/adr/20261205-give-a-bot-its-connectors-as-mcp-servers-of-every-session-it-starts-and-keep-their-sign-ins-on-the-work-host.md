# Give a bot its connectors as MCP servers of every session it starts and keep their sign-ins on the work host

Status: Accepted

## Context

Orca's bots have a Connectors tab: the user turns Slack or Google on for one
bot, and what that bot does in those apps then goes through its own sign-in.
Slack and Google both publish remote MCP servers of their own, which accept
only an OAuth client the user registered (they take no dynamic client
registration), and the OAuth clients agents carry cannot be handed a client
secret for one launch: Claude Code takes it only once, into its own store,
when a server is added for good.

## Decision

A connector is an entry of a catalog Tsumugi ships: an outside service and
the official remote MCP servers it is reached through. The user enables
connectors per bot. Every session started as that bot is launched with the
servers of its connectors added, so the bot has the same tools wherever it
runs.

The work host, not the agent, holds the sign-in. The user registers an OAuth
client of their own with the service and gives its id and secret to the work
host, which keeps them with the tokens in its private data. The agent is
handed only the way to ask the work host for the current access token, never
the secret or the token itself in its launch, its prompt or its logs.

A bot with no connector starts as it did. A connector reaches every agent
that takes an MCP server; for the others it is not given, and Tsumugi says so
rather than starting them without it.

The token is asked for each time it is used, so the sign-in outlasts any one
token. Every agent is given a local server of Tsumugi, a proxy, instead of the
remote one; it carries the agent's messages to the remote server with the
token as it is then, and is where a service's own questions are answered
(`20261212-answer-a-connector-s-approvals-with-tsumugi-s-own-question-through-a-proxy-every-agent-goes-through.md`).

The sign-in is made where the secrets stay: the window never holds the
client's secret or the tokens. It opens a terminal on the work machine that
runs the work host's own commands, so the secret travels from the user's
keyboard to the work host's private file and through nothing else.

## Alternatives considered

- **Let each agent run the OAuth login itself.** The official servers need a
  client secret that Claude Code can only be given when a server is added
  for good, which would put the servers into every session of the user, not
  the bot's.
- **Community servers run locally with tokens in their environment.** They
  put long-lived tokens in a process environment and are kept by people
  other than the services' owners; the official servers are maintained by
  the services themselves.
- **Keep the secrets in the bot's home with its soul and memory.** The bot's
  sessions write that folder and the user edits it; a secret there would end
  up in a conversation.
- **Write the token into the headers of an agent that cannot ask again.**
  The token would be in its launch, which the decision keeps it out of, and
  would end within the hour in a session that lasts longer.
- **Take the client's secret in a form of the window.** It would cross the
  window's connection to the work host and sit in the window's memory; a
  terminal on the work machine keeps it out of both.
- **Run Orca's way: a cloud relays the sign-in.** Tsumugi has no cloud, and
  the user's own computer reaching the service directly is the property
  Orca's Google connector has.

## Consequences

- The user needs an OAuth client of their own in Slack and Google, as in
  Orca's Google connector.
- Tokens refresh without the user once signed in, as long as the service
  honours the refresh token.
- The secret and tokens are as private as the work host's account: an agent
  with unrestricted access to that account can read them, as with any
  credential file there.
- A local server of Tsumugi stands between every agent and the service, and
  ends with the agent.
- More connectors, or more agents, are added to the catalog and the launch
  without a change in how a bot, its sign-in or its sessions work.
