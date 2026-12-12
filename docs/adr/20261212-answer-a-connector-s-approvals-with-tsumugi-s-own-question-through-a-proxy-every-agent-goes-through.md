# Answer a connector's approvals with Tsumugi's own question, through a proxy every agent goes through

Status: Accepted

## Context

Google Workspace's MCP servers ask the user before some actions, such as
moving a file to the trash: a call that needs an approval returns a request
for input instead of a result, and only a client that declared it can answer
such a request is sent one. An agent that does not answer fails the call.
Claude Code does answer, in a dialog in its own terminal, which the user can
answer at a window but not from the phone, and which Tsumugi can only read
from the screen.

Only the agents given a local server of Tsumugi had a place where Tsumugi
could stand between the call and the service; Claude Code and Codex reached
the service directly, and an Antigravity session could not be given a
connector at all, since `agy` takes no server or plugin for one run.

## Decision

Every connector call of every agent goes through Tsumugi's proxy. The proxy
declares to the service that it can answer an approval, answers it itself
with the question of Tsumugi that every window and the phone already show for
an agent's choices, and sends the call again with the user's answer. The
agent sees one call that took a while and returned a result; it never sees the
approval, and no agent's own approval dialog is read from the screen.

The question is held by the work host, not typed into a terminal: while the
proxy waits, its session stands as waiting for an answer, whatever its agent,
and the answer goes back to the waiting proxy. The proxy asks the work host
through the session's own credential and keeps the request open until it is
answered, so the question is withdrawn the moment the proxy, the call or the
agent ends, and nothing polls.

An approval that has no listed choice to answer with is declined, not left
open. An approval nobody answers is cancelled before the agent's own limit on
a tool call ends it, so the agent gets a result instead of a failure.

An Antigravity session cannot be launched with servers of its own, so the
plugin Tsumugi keeps in its global customization declares a proxy for each
server of the catalog, and a proxy serves its session only when the work host
says the session is a bot's with that connector enabled; for any other it
offers no tools.

## Alternatives considered

- **Read each agent's approval dialog from its screen and press its keys.**
  Every agent draws it differently, some draw none, and the answer would
  depend on what the screen looked like; the proxy has the structured request.
- **Keep Claude Code and Codex on their direct connections to the service.**
  The agent would raise the approval itself, which the phone cannot answer,
  and the other agents would still fail it.
- **Answer every approval with "allow" in the proxy.** The approval exists so
  the user decides; the proxy would not be asking the user.
- **Poll the work host for the answer.** Every wait would wake the machine
  and a withdrawn question would linger until the next poll.
- **Declare a different Antigravity server per bot in the working tree.**
  Writing server files into the repository was refused for Antigravity
  (`20261208-run-antigravity-cli-through-its-own-adapter-and-a-tsumugi-plugin-in-its-global-config.md`).

## Consequences

- A call that needs an approval takes as long as the user does to answer, up
  to a limit set below the agent's own, so it is lowered for the agent that
  cuts a tool call soonest.
- Every connector call costs one more hop than a direct connection.
- Approvals reach the user wherever Tsumugi shows a session's question, with
  nothing to build per agent.
- An Antigravity session that is not a bot's still lists the proxies and
  finds them empty.
