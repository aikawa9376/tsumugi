# Remote hosts

A work machine serves paired clients from the same work host and terminal
host its own windows and commands use ([the hosts](sessions.md#the-hosts)), so
a session started at the machine and one a paired client started are the same
work, seen and driven from either. Each instance has a persistent identity, and
each host incarnation publishes itself under a new private socket that is never
reused; one started while the host before it still holds that place publishes
itself once the earlier one ends. `tsumugi remote info` describes the currently running pair and refuses
stale discovery. Replacing the work host leaves the terminal host and its
sessions running; replacing the terminal host ends its sessions, and a paired
client never replaces either. What a paired client asks is held to the rules
of remote changes below; what a window or command at the machine asks is not.

When a host stops, it removes its published socket and leaves no empty
instance folder behind. At startup it clears stale sockets and links only
for its own instance, preserving live connections and any endpoints whose
status is uncertain.

`tsumugi remote enable` registers an instance's gateway as the user's service,
a launchd agent on macOS and a systemd user unit on Linux, so it keeps running
without a terminal and starts again with the machine; `--listen` and
`--no-advertise` are passed to it. While it runs, the gateway starts the
instance's hosts whenever none runs, and leaves running ones as they are; the
hosts keep running when the gateway stops. It starts with the PATH the user's
login shell had when it was enabled. Enabling again restarts it when its PATH
or options changed, starts it when it stopped, and otherwise leaves it running.
Enabling also stops and removes the separate host services an earlier release
registered, which ends the sessions those held. On Linux it runs without a
login only when the user has enabled lingering, which `tsumugi remote enable`
reports rather than changes. `tsumugi remote disable` stops and removes the
gateway and its Tailcat service.
On Linux, systemd keeps the gateway running when a child is killed for lack
of memory and treats a normal Tailcat shutdown as successful.
On macOS, enable it with the `tsumugi` inside Tsumugi.app and allow Tsumugi to
find devices on the local network when macOS asks. macOS keeps a bare
executable started by launchd off the local network: its gateway can still be
reached at its address, but it cannot announce itself. macOS asks only while
someone is at the desktop; when it did not ask, enable the service again
from the desktop.

`tsumugi connect` checks the selected execution target. It discovers both hosts
and checks their identities and protocols through the paired work machine's
gateway. Closing this diagnostic closes its connection, never the hosts. A
work machine whose key differs from the paired one, and a client key it does
not know, are refused.

## Machines

Work runs on a **machine**: this computer, or a work machine paired with it.
Each machine's work host holds one body of work, its sessions, agents and work
settings, which every window that reaches it shares, from any computer. A
window connects to every machine this computer keeps when it opens, and to
each one paired while it is open, without restarting. A machine that cannot
be reached stays listed with the work last received from it, the window
keeps trying it, and the other machines stay usable. Work never moves between
machines.

A work machine is paired where a repository on it is first added to a
project ([adding a repository](tree.md#adding-a-repository)), from the
command line ([below](#paired-work-machines)). Machines, in Settings, lists
every work machine kept, to rename one, test its connection or forget it; the
menu of a workspace on one tries it again at once or pairs with it again,
such as when it no longer accepts this computer. Forgetting a machine takes its work
out of the tree, leaves its sessions running there, and keeps the projects
naming its repositories. Pairing with a machine already kept, at another
address too, keeps it once and moves it there. A machine is known by its
key; its name is this computer's alone, the machine's host name unless
another is given.

Settings configures the agents, working directories and programs of the
machine of the selected tree row or the tab shown. Its agent profiles use the
programs installed on that machine, and installation and login checks run
there; they never substitute the client's agents or credentials. Agent launch
changes apply to new sessions, not programs already running. Stale settings
saves are refused so an older window cannot overwrite a newer configuration.
Fonts, zoom, prompt dimensions, notifications, key bindings, the appearance
and local console input preferences are this computer's, for every machine,
and stay editable while a machine cannot be reached; work settings cannot be
saved locally in their place.

This computer keeps its environments, including local ones, in `environments.toml`
beside its `settings.toml`. It has `version = 1`, a `revision` that grows with
every save and is checked before one, and `[[environments]]` entries:

- `id`: a stable identifier, independent of the name.
- `name`: a nonempty name, at most 256 bytes.
- `target`: a table in the [execution target format](#execution-configuration).

Unknown versions, invalid entries and duplicate IDs are refused.

## Execution configuration

Work settings received from a host belong to its machine. Remote paths cannot
be opened by local file tools. An agent's login program runs on the work
machine. A paired phone can guide a [supported profile login](android.md#agent-sign-in)
there using the phone's browser. Display and input preferences and the embedded
prompt and reader Neovims stay on the client computer.

`backend` is `local` or `native`. A local target has no other fields.
A native target names a paired work machine by `address`, a host name or IP
address with its port, and `server`, the lower-case hexadecimal SHA-256
fingerprint of the work machine's key; the profile `tsumugi connect pair` adds
holds both. Unknown backends and fields are errors.

```toml
backend = "native"
address = "ai-box.local:47130"
server = "3f5c0e9a4d1b7c2e8f6a5d3b9c0e1f2a4b6c8d0e2f4a6b8c0d2e4f6a8b0c2d4e"
```

## The remote window

Each work machine a window shows uses its own work host for its work,
filesystem and programs. The window never starts a local host to replace an
unavailable remote one.
The connection state remains visible, including how old the displayed work
is during a disconnect, on the rows of each machine's repositories. A connection that
keeps failing is reported in the status line once, naming its machine, until the
host answers again. Reconnection preserves the terminal host's identity;
a replacement terminal host requires opening a new connection explicitly.
If the window cannot read the host's work or answers, it reports the
incompatibility and stops reconnecting automatically.

Prompts are sent from an open session or draft. Before sending, the window
retains the full draft durably and stops editing the prompt of that
machine's tabs until the outcome is handled. A confirmed send clears only matching text and attachments;
newer drafts are preserved. A lost answer leaves the original draft available
for inspection and recovery. Restarting the window queries the original
operation rather than sending it again.

A remote window types into its consoles while it is connected. Keys typed
before a connection is lost never reach a program after it reconnects.
Local file viewers, external editors, revealing remote paths in Finder,
login terminals and attachments supplied as local file paths are
unavailable for its files; those of this computer that the
same window shows still open locally. A file of a work machine that a viewer
would show opens in Neovim there when it is also text, such as an HTML page,
and otherwise does not open. Image data
pasted into the prompt is stored on the work machine. Native session,
terminal, ports and MCP commands run on the work machine; the client machine
refuses them when a work machine is selected. The ports a session's processes
listen on are read on the work machine, and a port there is reached from
this computer only through a forward over the paired connection to the
gateway, to the work machine's loopback alone; it opens no port on the work
machine's network, and ends when the connection is lost, so none is left
broken after a reconnection.

## Paired work machines

```mermaid
flowchart LR
  subgraph client[This computer]
    W[window]
    N[prompt and reader Neovims]
  end
  subgraph work[Work machine]
    G[gateway]
    WH[work host]
    TH[terminal host]
    S[sessions and terminals]
  end
  W -- "paired keys, over the network" --> G
  G -- work host's socket --> WH
  G -- terminal host's socket --> TH
  WH --> TH --- S
```

`tsumugi remote gateway` on the work machine lets paired clients reach the instance's hosts over the
network, on every interface at port 47130 unless `--listen` names an address.
It starts the hosts when none runs but never stops or replaces one, and it keeps serving across a
replaced work host.

`tsumugi remote tailcat` serves this instance through Tailcat while the
command runs, displaying its address and a QR code. It requires Tailcat
v0.8.0 on PATH and keeps a private, stable Tailcat identity per instance.
If a gateway service is installed, Tailcat waits for it and reconnects after
service restarts. Without a gateway service, it uses a running gateway without
changing its settings or starts and announces one for the lifetime of the command.
Its hosts continue running when the command ends. `--pair` also opens the usual
short-lived pairing window and asks for the client's code in the same terminal.
Pairing is not opened without that option. Keep the displayed Tailcat address
private, and use it in the Android app to connect from the internet or LAN.

`tsumugi remote tailcat enable` keeps serving through Tailcat across logins
and restarts under the same service manager as the gateway. It requires
Tailcat v0.8.0 on the login shell's PATH. Turning it on enables the gateway
with its existing service settings, or enables a gateway with the defaults.
`tsumugi remote tailcat disable` stops the tunnel and leaves the gateway
serving. `tsumugi remote tailcat status` reports whether the service is
enabled and whether the required Tailcat version is available.
`tsumugi host restart` also restarts the installed Tailcat service so it picks
up a newly installed executable.

The service keeps its address and QR code out of new log output. Reveal
them in Accept connections on the serving computer. On Linux, enabling
replaces an existing hand-written
`tsumugi-<instance>-tailcat.service` in the user's service directory.
It keeps the instance's existing Tailcat identity and address.

To pair, run `tsumugi connect pair <address>` on the client. On the work
machine, run `tsumugi remote pair` and type the code the client shows once its
request appears. The client then keeps the work machine.
In the window, pairing lists the work machines announced on the local network,
takes an address typed instead, and shows the code; on the work machine, Accept connections in
Settings turns the gateway on and off, chooses
whether the gateway announces itself, allows pairing, takes the code for each
request, and lists and revokes the paired clients. Turning it on is done once
the gateway answers; when the gateway does not start, the window says what it
reported. Turning it off stops accepting connections while the work paired clients
started there keeps running as the machine's own. Every window manages the same gateway, that of the default
instance, since a machine serves one gateway on its port. A machine can pair
with its own gateway like with any other.

Pairing stays open for a limited time and closes once a client has paired.
Until the work machine allows pairing, the client says so and keeps asking;
it shows its code once the operator can see the request. The operator sees
one request per client: a client asking again replaces its request, and one
that stopped asking leaves the list. A client already paired is shown as such,
and pairing it again keeps it paired. A wrong code pairs nothing, and the
client asks again with a new code. Neither machine sends the code over the
network.

A paired work machine is known by its key, not its address: it stays the same
machine when its address changes, and another machine at its address is
refused. The client keeps one key for all its instances.

The gateway announces itself on the local network with mDNS, under a name
that includes the work machine's host name, unless it was started with
`--no-advertise`. `tsumugi connect discover` lists the work machines heard,
with an address to pair with. When a paired work machine cannot be reached
with its key at the saved address, the client looks for that key on the
local network and connects where it is announced. An announcement is never
trusted by itself: the key is still proved. The gateway's log says when its
announcement cannot leave the machine, and again once it can.

`tsumugi remote devices` lists the paired clients, and `tsumugi remote revoke`
forgets one by the start of its fingerprint and ends its open connections.
Work it already started keeps running. The gateway's log records each pairing
and revocation. A paired client uses the hosts with the
authority of the user the work machine runs as; the gateway only refuses
requests to manage the work host itself, such as stopping it, and closes the
connection that sent one.

## Through ssh

`tsumugi connect ssh <host>` reaches a work machine through `ssh`, for one
that opens no port but ssh or that should not announce itself. `<host>` is
anything `ssh` takes: a name from `~/.ssh/config`, a host name or `user@host`.
It makes a tunnel with the client's own `ssh`, which asks for the host key,
passphrase or password on the terminal as it always does, ending on this
computer's loopback and on the work machine's. It then pairs as `connect pair`
does, keeps the work machine, and leaves the tunnel running
in the background. The work machine is known by its key as over any other
network; the tunnel only carries bytes.

The gateway on the work machine has to listen on its loopback at the port the
tunnel reaches, 47130 unless `--remote-port` says otherwise. `--start` has the
work machine do that first, as `tsumugi remote enable --listen 127.0.0.1:47130
--no-advertise` does, so it opens no port on its network and announces
nothing. Without it, the command assumes a gateway is serving there already.

The tunnel ends in the same port on this computer for the same host, which
`--port` chooses otherwise, so the machine keeps its address; running the
command again makes the tunnel again when it was lost, and uses it while it
answers. A lost tunnel is a lost connection, shown as any other.

The work machine has to run the same version of `tsumugi` as this computer.
The command says so when it has none, or one that says another version.
`--install` sends this computer's `tsumugi` to `~/.local/bin` there over the
same connection instead, when both run the same system and architecture, and
leaves a matching one alone; nothing is sent without it.

The command fails, saying why and pairing nothing, when `ssh` cannot be run
or cannot connect, when the work machine has no matching `tsumugi` and
`--install` was not given or cannot send one, when the tunnel does not come
up, or when no gateway answers through it.

A machine paired this way remembers its ssh destination. The menu of a
workspace or worktree on it then offers Open in editor (Remote-SSH), which opens VS Code, VS Code
Insiders or Cursor through Remote-SSH, or Zed by its ssh address, on that work
machine; `$TSUMUGI_REMOTE_EDITOR` names the editor's program, VS Code's
`code` when it is not set.

## Changes across a lost connection

A remote work host admits changes by an ID bound to its instance and both
hosts' incarnations. Repeating the same ID and payload does not repeat the
change; changing its payload is refused. A client can ask for the outcome
without applying the change again. An accepted change may still finish after
its caller stops waiting.

An outcome can become unknown after retention expires or a host is replaced.
An old ID cannot be reused to apply that change again. An unknown outcome
requires checking the work before initiating another change. A remote CLI
command that loses its answer reports uncertainty and does not retry it.

The window reports failures discovered after reconnecting before removing
the corresponding operations. Operations that need attention and saved
drafts are counted in the header and listed with the connection of the
machine they were sent to, never with another's; nothing is shown while
there are none. Each stays until the user settles it there. Checking an
outcome only queries it. A known failure can restore its draft; a confirmed
send can clear its matching draft. An unknown outcome requires explicitly
checking the work and choosing whether the prompt was sent or should be
restored. Resolving an outcome never reapplies its operation.

Restoring an unsent draft keeps a durable local copy, including drafts whose
tabs do not outlive the window. Saved copies remain available across window
restarts until explicitly deleted or until the matching prompt's confirmed
send has been handled. Restoring a copy preserves a different draft already
in its tab, and leaves the copy among the saved ones. A restored draft that
was to send a pull request's comments sends them again once it is sent.
