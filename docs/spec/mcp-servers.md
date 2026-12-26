# MCP servers

The user keeps their MCP servers once, on the work host. Every new session of
an agent that takes MCP servers (Claude, Codex, OpenCode, Pi and Antigravity)
is started with the enabled ones, unless a server is kept for selected bots
([scope](#scope)). The servers of a bot's connectors are a separate catalog
Tsumugi ships and are not listed here.

Tsumugi never writes an agent's own configuration, nor the user's: an agent
is given servers by its launch or by a file of Tsumugi's own. What it keeps is its own
list, on the work host: a definition has a name, whether it is enabled, the
agents it is limited to (none: every agent that takes MCP servers), its
[scope](#scope), and either
a remote server (an address and headers) or a command (program, arguments and
environment). A definition also says where it came from: written by the user,
or added from the official registry. The name is what the agent calls the
server, so its tools are `mcp__<name>__…`. Changes apply to sessions started
afterwards; a running session keeps what it was started with.

## What an agent is given

A new session of Claude, Codex, OpenCode, Pi or Antigravity is started with each enabled,
confirmed and valid server that is not limited to other agents. The agent is
never handed a secret: what it is started with is a local server that is
Tsumugi itself, told only the server's name. That wrapper reads the definition
from the work host's own files when the agent starts it, and refuses, saying
why on its error output, if the server is no longer enabled, confirmed and
valid, or lacks a secret. A command is run with its arguments and its
environment (plain, secret and inherited values); a remote server is reached
with its headers through a bridge that carries the agent's messages to it,
answers a service's approval questions as a connector's proxy does, and ends
with the agent. Whatever is run ends with the wrapper or when the agent closes
its input; none is left behind.

A bot's connector is never replaced by a server of the same name: such a name
is refused when saved. The agents' own configuration is left as it is.

### Scope

A server is for all sessions, the default and what a definition that says
nothing means, or for selected bots only. A server for selected bots is given
to no session but those of a bot it is turned on for
([bots](bots.md#mcp-servers-for-selected-bots)): that bot's Home Chat, the
tasks led as it and the sessions an agent starts as it, also when they are
brought back. A run held to the work machine, such as an event trigger's, is
given neither kind. A scope a newer Tsumugi wrote that this one does not know
is read as selected bots, never as all sessions. A save that says nothing of a
server's scope, as one from a client that does not know scopes, keeps the
scope the work host holds.

Removing a server or making it available to all sessions clears its bot
selection. Restricting it again starts with no bots selected.

For a command restricted to selected bots, Tsumugi's wrapper uses the
session credential to check access. The command cannot inherit that
credential, even when its definition requests it.

Claude, Codex and OpenCode are given them in their launch. Pi is given them
by the extension Tsumugi loads into each of its runs, which registers them
again in each conversation Pi moves to (`/new`, `/resume`) with the same
list the run started with; a server of the same name in Pi's own
configuration takes precedence there. Antigravity takes no server for one
run, so each is declared in Tsumugi's own plugin of it, with the approval
wait of a remote server cut to 150 seconds, under Antigravity's limit of
three minutes on a tool call. The plugin is written when a session of
Antigravity is started from Tsumugi, from the servers then kept: a server
that is disabled, removed, or limited to other agents is no longer declared
from the next such start, and until then the wrapper refuses it. Antigravity
declares them to every session it runs, also one the user starts by hand, and
a session already running may see the plugin change, which Tsumugi has no way to tell.

Antigravity's plugin also declares the servers for selected bots, as it is
shared by every session. The wrapper decides when the agent starts one: it
asks the work host which bot it runs for and starts the server only if it is
turned on for that bot. It refuses, saying why, for a session of no bot or of
another bot, for a run held to the work machine, outside a session of Tsumugi,
and when the work host does not answer.

Cursor and agents run as commands are not given the servers. Cursor takes
servers only from the user's `~/.cursor/mcp.json` and a project's
`.cursor/mcp.json`; its command line has no flag or variable that gives a
server to one run, and Tsumugi does not write the user's files. The list says
which agents are given the servers, so that a client can tell the user before
they start a session that has none.

## Signing in to a remote server

In Settings → MCP servers, save and confirm the remote server, then choose
Sign in. The work host discovers the authorization service and can register
a client automatically. You can supply endpoints, a registered client and
scopes yourself. Review the target and authorization details before opening
the browser. The PC window catches the redirect even for a remote work
machine. If that fails, paste the final address into the window.

The work host keeps the client secret and tokens private. The bridge adds
the bearer token alongside other headers and renews it before expiry when
possible. Saving a static Authorization header replaces OAuth and clears
the registration. A probe using OAuth reports the tool count but omits
server-supplied text. The page shows when to sign in again. Sign out forgets tokens and
any unfinished login. Changing the server address discards the registration
and sign-in. Authorization endpoints are pinned to the review. Changing
them requires a fresh confirmation and sign-in, and never forwards the old
client secret to the new service.

## Probing

The user can ask whether a saved server answers. The work host connects to the
enabled, confirmed server as an agent would, asks for its tools and counts
them, then ends it. The answer is one of: reachable, with the name and version
the server gives and how many tools it lists; needs a sign-in, for a remote
server that answers 401 or 403, with whether a header that could carry one is
set; or failed, with a kind (not found, not enabled, not confirmed, not valid,
a secret missing, unreachable, too late, not MCP, would not start, too large)
and a short text. It never lists what the tools are, and no text of it holds a
secret value. It takes about ten seconds at most, and is made only when the
user asks, never at start or on a timer.

## Finding what other tools have

The user can ask what MCP servers their other tools already have, to add them
here. The work host reads, and never writes, the files of Claude Code, Codex,
Cursor, OpenCode and Antigravity in the home of the work host's user and of
the profiles', and in the repositories it knows; a link in a repository is not
followed. Each find says where it was found,
how it is reached, the names of its headers and environment variables, whether
the file disables it, and whether a server of the same name is kept here. No
value is read into the answer: an address has no credentials or query, a
command line has what looks like a secret in it hidden, and an environment or
header entry is only a name. Tsumugi's own entries, and those that run its wrapper,
are left out. A file that cannot be read or understood is named with a note
and the rest goes on. Finding adds nothing.

## Secrets

A header or an environment variable is a plain value, kept in the definition
and visible to every client; a secret, whose value only the work host holds;
or, for an environment variable, taken from the work host's own environment
by name when a session starts.

A secret value is write-only. A save carries it once, as a password field
does; after that no answer, event, log or error shows it, and a client sees
only the names and whether each is set. Nothing is kept of a value that comes
from the environment. A secret that is not re-entered keeps its value, also
when the address or command changed; the confirmation says so.

## Saving

Saving replaces the list. A save names the revision of the list it was made
from; one made from a list that has changed since, by another window or by a
secret being set, is refused with the list as it is now, and nothing is
written. A definition that is not valid is refused with what is wrong with
each entry. Names are lower-case letters, digits, `_` and `-`, up to 32, and
unique; `tsumugi` and the names of the connectors' servers are refused. A
remote address is https, or http to this machine, with no credentials in it.

## Confirmation

Changing only the scope asks for no new confirmation.

The work host, not the window, makes the user confirm what runs. Saving an
entry as enabled is refused unless it was confirmed as it is: a new entry, or
one whose address, command, arguments, headers, environment or origin
changed, is refused with a review until the save names the fingerprint of
that review. The review says who provides the server (the registry's name,
publisher and repository when it came from there; otherwise that it is
custom), the address or the whole command line, and the name of each header or
environment variable with how it is given. A server that is saved disabled
needs no confirmation until it is enabled. A server that was not confirmed as
it stands is never started, whoever wrote the file.

## Registry search

The user searches the official MCP registry from the work host. A search of
fewer than three characters is answered as too short and asks nothing. A page
lists the servers found, each with the ways it can be run: a remote server, or
a package. An option Tsumugi can run comes with a draft definition to start the
form from; the others are shown with why they cannot be added (a package of an
unsupported kind, a server that needs more than the registry says, a transport
other than streamable HTTP). Finding a server adds nothing. The answer holds
the cursor of the next page, which a client sends back to continue.

A registry that cannot be reached, answers too late, too much, with an error
status or with something else than its listing is answered as that typed
failure.

## In the Settings window

The Settings window's MCP servers page, one of the work machine's pages, lists
the servers kept on the machine it edits, and is where they are added,
changed and removed. It says which agents are given servers and which are not,
and why, that a change applies to sessions started afterwards, and
that a bot's Google and Slack connectors are set up in the bot's sheet, not
here. A work host that does not speak this page's protocol is explained as too
old, and one that cannot be reached shows the offline state of the other work
pages.

What the page does it does at once, not with the window's other settings: a
switch, a save of the form and a delete are each one save of the whole list
from the revision the page last read, so the list has no unsaved state; only
an open form is not saved yet.
A save that the work host asks to be confirmed shows what it asks, as the host
puts it, before anything is sent again: who provides the server, where it
connects or the whole command it runs, and each header or variable with how it
is given, a plain value shown and a secret not, with the secrets kept for a
changed target named. Confirming sends that save again with what was shown;
cancelling leaves the form as it was. The page never confirms for the user.

A secret is typed into a hidden field and dropped when the form closes: a
stored one is shown as set or not set, and a field left empty keeps it.
A list changed elsewhere is read again, and the form being edited stays as it
was typed, with a note that the list changed. What the work host finds wrong with an
entry is shown beside it.

A row shows whether its server is on, off, or on but waiting for
confirmation, and its Check button asks the work host whether it answers, only
when pressed.

Registry search starts at three characters and shows a hint below that without
asking. Results show each server's name, description, version and repository
with the ways to run it; one the work host can run opens the form filled in,
and one it cannot is greyed with why. More results are loaded on request, and
an answer to a search that was typed over is dropped.

The servers other tools have are listed only when asked (Scan), by the tool
and the file they were found in, with the files that could not be read and a
note when not all places were looked in. A found server opens the form as a
template, with its names and no values, and nothing in the other tools' files
is written.

## Work protocol

Hosts that advertise version 91 keep a server's scope and can turn a server on
or off for a bot with `SetBotMcpServer`. A client hides or disables these for
an older host.

Clients that negotiate version 64, and whose host advertises it, can use
`ReadMcpServers`, `SaveMcpServers`, `SearchMcpRegistry`, `ProbeMcpServer` and
`DiscoverMcpServers`. None of them is
journaled as a mutation, so that no secret is kept in a journal. Older peers
continue to work without them. Remote server sign-in requires version 71.
A window connected to an older host explains this and leaves the other
server controls available.

## Tests

- Removing a server clears its grants across bots and leaves other servers alone.
- Changing scope to all sessions and back clears grants, while renaming a server keeps them.
- A failed definition write preserves grants, and a failed grant deletion reports the error and blocks the change.

- The name of a server, its address and its entries are checked, and the
  names Tsumugi uses are refused.
- A secret value never appears in an answer, in a debug print or in the
  definitions' file; the file of values is private.
- A save from a stale revision is refused with the current list and writes
  nothing; setting a secret changes the revision.
- An enabled entry that is new or whose fingerprint changed is refused with a
  review; the fingerprint a client writes into a definition is ignored.
- Renaming, enabling, limiting the agents and changing the scope of an entry
  do not ask again.
- A definition with no scope is for all sessions, and one with an unknown
  scope is for selected bots.
- A save that carries no scope keeps the one held.
- A server for selected bots is launched only into a session of a bot it is
  turned on for, and never into a run held to the work machine.
- The wrapper starts a server for selected bots only for a session of a bot it
  is turned on for.
- A host that does not speak version 91 is sent no scope and offered no
  switch.
- A new address keeps the secrets held and the review says they are kept.
- A launch is given only the enabled, confirmed, valid servers of its agent,
  with secrets and inherited variables resolved, and none for an agent that
  takes no MCP server.
- The wrapper refuses a server that is disabled, not confirmed, not valid or
  missing a secret, and prints no value; a command gets its environment and
  ends with the wrapper, also when the agent closes its input.
- A remote server is reached through the bridge with its headers on every
  request, replies as JSON or as a stream come back, and a connector's proxy
  behaves as before.
- Each of Claude, Codex and OpenCode is launched with the servers together
  with Tsumugi's own and a bot's connectors, no argument holds a secret, and
  Cursor and the command agents are given none.
- Claude, Codex and Pi pass the session credential by reference to the
  wrapper for a command restricted to selected bots.
- A command cannot inherit the session credential by name.
- A Pi launch names the servers, as the arguments that run each by its name,
  in its environment, with a longer limit only for a remote one.
  The extension registers each (apart from Tsumugi's own)
  again in each conversation it loads for.
- Antigravity's plugin declares the servers kept, a remote one waiting 150
  seconds for an approval, never in place of Tsumugi's own or a connector's,
  leaves out one that is no longer kept, and leaves the user's own files as
  they are.
- A probe of each kind of answer, against a command and a remote server that
  are faked, is typed; a secret never appears in its answer; it asks only about
  a server that is enabled and confirmed.
- A discovery of each tool's files finds the servers with only names of
  headers and environment, strips credentials and queries, leaves out
  Tsumugi's own entries, marks the ones kept here, notes a file that is not
  valid, and never contains a value, whatever the file holds.
- A search of fewer than three characters, counted as characters, asks
  nothing.
- A page of the registry is turned into candidates and drafts for npm, PyPI
  and OCI packages and remote servers; what cannot be run says why.
- A registry failure, in each of its kinds, is a typed answer.
- A host that does not advertise version 64 refuses the asks, also when they
  are wrapped in a stamped request, the probe and the discovery included.
- The page waits for a host that has not said its version, explains one that
  does not speak version 64, and shows the offline state of the other work
  pages for one that cannot be reached; none of them asks anything.
- A switch, a save of the form and a delete each save the whole list from the
  revision read, and change one entry.
- A form turns into the definition and secret inputs a save carries: a secret
  left empty is not sent and no stored value is ever filled in, and a typed
  secret never shows in a debug print.
- The form's hints are the model's own problems, plus a name another entry has
  or the host reserves; an entry whose secret has no value says so.
- An answer to a save is one of saved, to confirm, changed elsewhere, invalid
  by entry, or failed; a confirmation names each fingerprint shown and shows
  who provides it, where it goes, how each entry is given and the secrets kept.
- A form read again after a change elsewhere keeps what was typed, and an entry
  that is gone makes it an add.
- A row says whether its server is off, on, or on and waiting for
  confirmation; each probe answer and each registry failure has a text of its
  own.
- A registry search of fewer than three characters, counted as characters,
  asks nothing; typing again drops the answers of the query before; the next
  page is appended without repeating a server.
- A draft and a found server each start a new form, the latter with its names
  and no value; finds are grouped by the file they were found in, in the order
  of the tools, with the files that could not be read.
- The agents that are given the servers and those that are not are named.

### Remote MCP sign-in on Android

After saving a remote server, review its discovered or manual OAuth client
in Settings. Sign in through the browser, returning automatically or by
pasting the redirect. The phone shows when to sign in again and lets you
sign out. Older hosts retain static header management.

Tests

- oauth_uses_the_advertised_plain_route
- oauth_reports_reauthentication
