# Tsumugi from another MCP client

Programs that are not sessions of Tsumugi, such as Claude Desktop, Cursor or
the local tunnel of a hosted agent, can use a safe part of Tsumugi's tools
through `tsumugi mcp --client`. It talks MCP over standard input and output and
reaches the work host of the same user on the same machine: no port is opened,
no API key is used and no credential is configured.

```console
$ tsumugi mcp --client [--read-only | --allow-start] [--instance <name>]
```

What the client may do is chosen when it is configured:

| Option | The client may |
| --- | --- |
| `--read-only` | read only |
| (none) | read, file local issues and talk to bots |
| `--allow-start` | the same, and start tasks |

`--read-only` and `--allow-start` do not go together. Without `--client`,
`tsumugi mcp` is unchanged: outside a session Tsumugi started it offers no
tools. `--instance` names the instance whose work host the client reaches.

## Configuring a client

Claude Desktop, Cursor and other clients that read an `mcpServers` object take
the same entry, in their own configuration file:

```json
{
  "mcpServers": {
    "tsumugi": {
      "command": "tsumugi",
      "args": ["mcp", "--client", "--read-only"]
    }
  }
}
```

Leave `--read-only` out to let the client file issues and talk to bots, and add
`--allow-start` to let it start tasks. The program must be the `tsumugi` of the
machine that runs the work host.

## The tools

The tools are Tsumugi's own, with the same arguments and the same answers as
[a session has them](opening-sessions.md#what-a-session-can-do); the client is
offered only these.

- Reading: `sessions`, `usage_stats`, `local_issues`, `local_issue`, `bots`, `resources`,
  `models`, `projects` (the projects with their repositories) and `catch_up`
  (what happened since the user last caught up, read without marking anything
  as seen).
- Writing: `create_local_issue`, and `bot_chat`, which opens a bot's Home Chat
  and sends it a message.
- Starting: `start_local_issue` and `start_task`.

Nothing else is offered or served, whatever a client asks for: no tool that
belongs to a session (reporting, asking the opener, waiting, renaming,
the timeline, the browser), no tool that closes, merges, cleans up, publishes
or removes, and no tool that changes a setting. A call outside what the client
was given fails with a message that says so, and changes nothing. The work
host refuses it as well as the client, so a client that skips its own list is
refused all the same.

A client is no session, so it has no directory and no project of its own: it
names a `project`, or an absolute `dir`, where a session may leave them out,
and a bot by its project or by its whole id. A task it starts has no requester
to be told how it ended; the user sees it in Tsumugi.

What a client sends is outside input, not the user's word. `bot_chat` delivers
its message to the Home Chat as an external message, which the
[bot](bots.md#from-an-external-mcp-client) treats as it treats other
external input, and an issue it files begins by saying it came from an
external MCP client. A client cannot switch a Home Chat to a new one.

Answers carry no credential of a session, no secret and no address of a
remote connection.

## When it cannot work

The server answers `initialize` and `tools/list` whether or not the work host
runs, so a client does not show it as broken; a call then fails with a message
that says the work host is not running, and which instance was tried. A work host
that does not serve external clients, because it is older than this Tsumugi,
or speaks another protocol version, is named in the message too, with what to
do: restart the work host or update Tsumugi. Arguments a tool does not take
fail as they do for a session.

The same-user private socket is the boundary. A program that runs as the same
user could ask for any grant, as it could run `tsumugi issue` itself; the
grant restrains what a configured client does, not what that user's other
programs can.

## Tests

- without `--client` and outside a session, `tools/list` is empty and a call
  is refused, as before
- the client answers `initialize`, `ping` and `tools/list` with only the tools
  its grant allows: reading alone with `--read-only`, writing without it, and
  starting only with `--allow-start`
- no listed tool belongs to a session or destroys or reconfigures
- a call of a tool outside the grant, of an unknown tool and of a writing tool
  under `--read-only` fails with a message and reaches the work host as none
- the work host answers a request of a client only for a command its grant
  allows, however the request came: a session's command, a writing command
  under reading, and starting under writing are all refused
- as a client, `sessions`, `local_issues`, `local_issue`, `bots`, `resources`,
  `models` and `projects` answer, and none of their answers holds a session's
  credential
- as a client, `create_local_issue` saves an issue that says where it came
  from, and refuses to guess a directory it has none of
- as a client, `bot_chat` refuses `new` and a bot named without a project or
  whole id, and delivers the message as an external one
- `--read-only` with `--allow-start`, and an unknown option, are usage errors
- with no work host running, `initialize` and `tools/list` still answer and a
  call says that the work host is not running
