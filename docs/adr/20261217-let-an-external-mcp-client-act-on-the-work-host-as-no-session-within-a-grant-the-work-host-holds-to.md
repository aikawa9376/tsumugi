# Let an external MCP client act on the work host as no session, within a grant the work host holds it to

Status: Accepted

## Context

`tsumugi mcp` is the `tsumugi` MCP server every session carries, and it acts
as the session whose credential its environment holds. Run anywhere else it
offers no tools, so that an agent the user started outside Tsumugi is not
shown tools that cannot work. Other local MCP clients, such as Claude Desktop,
Cursor or a hosted agent's local tunnel, are not sessions and hold no
credential, yet the user wants them to check progress, file issues and consult
a bot through the same tools, with no API billing and no open port.

## Decision

An explicit mode of `tsumugi mcp` serves such a client over standard input and
output, and the work host of the same user answers it. The default is
unchanged: without the mode and without a session's credential the server
still offers no tools.

The client acts as no session. It holds no credential and none is minted for
it. Each request names a grant, one of reading, writing and starting work, and
the work host answers it only for the commands that grant allows, from a list
kept on the work host. The work host refuses everything else, whatever the
client's own tool list showed; hiding a tool is a courtesy, not the boundary.
No tool that belongs to a session (its report, its questions, its timeline, its
browser, ending a session) is on the list, and neither is any tool that
destroys or reconfigures: closing, merging, cleaning up, publishing and
removing stay with sessions and the user.

The boundary is the private socket of the user's own work host. What the grant
restrains is the client, not a program that runs as the same user and asks for
a wider grant: such a program could already run `tsumugi issue` or
`tsumugi bot` itself.

What a client causes counts as outside input, not as the user's word: a
message to a bot reaches its Home Chat as an external message that says so,
and an issue it files says where it came from. Starting work is a grant of its
own that the user turns on by naming it when they configure the client.

## Alternatives considered

- **Mint a long-lived credential for the client**, kept in a file the client's
  configuration names. A second secret would protect nothing the same-user
  socket does not already, and could leak through that configuration.
- **Record the client as a session.** Every session-bound tool then works for
  it, and the session list, the supervisor and the schema would all have to
  tell it from an agent.
- **Run the command-line verbs on its behalf.** They are a second surface with
  their own wording, so the tool descriptions would no longer be written once.
- **Serve it over HTTP now.** Remote clients need their own authentication and
  are a separate decision; this one leaves the allow-list on the work host so
  that a later transport can reuse it.

## Consequences

- Tool descriptions, their arguments and the work host's handling are those of
  the session tools; the client mode only filters them.
- A client names a project or a directory where a session would have meant
  its own, since it has none.
- A task the client starts has no requester to be told how it ended.
- The grant is chosen when the client is configured, so a monitoring client can
  be given reading alone.
