# Sessions

Every session Tsumugi starts, and every terminal, runs in a host of Tsumugi's
own, not in the window ([the hosts](#the-hosts)). Closing the window leaves
them running, their scrollback kept; opening it again lists them as they are
and shows each one from where it stands, starting with what it showed when it
closed, if that still runs.

## Agents

A session runs Claude Code, Codex CLI, Pi, OpenCode, Cursor CLI, Antigravity or any other
command-line agent ([command agents](#command-agents)) in its own terminal interface. Each
session is given its profile, and with it its agent and login
([settings](settings.md#profiles)), while it is still a
draft, before its first prompt is sent. The empty window and drafts offer
the profile alone, which decides the agent: every profile, and Tsumugi's own
for an agent that has none, so every agent can be started. Each is named by
its agent and its name, as a running session's details name it, with a mark
when it has a login of its own. `session.profile_next` and
`session.profile_prev` switch the profile. What is chosen, by the form or by
key, is what new sessions start with while the window is open. Reopening the
app starts with the default profile, which Settings sets on the profile's page.

The draft also offers a model, a reasoning effort
([choosing them](content.md#choosing-a-model-and-effort)) and permissions for
that launch. Changing the profile keeps its prompt and attachments, and keeps
the model, effort and permissions while the agent stays the same; to another
agent they go back to the defaults of the profile chosen, and the status line
says so. The
empty window offers them too, and the next new session starts with what was
chosen there. The usage, the `/` commands and the history a draft offers are
those of its profile's login. A session keeps its agent and
profile once it runs, whatever the default becomes. Every kind can run in
the same workspace.

A draft whose profile's program says, in the profile's login, that it
is not logged in offers to open the login terminal
([settings](settings.md#agent-setups-in-the-settings-window)), which runs that
program, and asks again once that terminal ends or, while it is open, when
asked to or cancelled; one whose program cannot be found says so. A draft
asks on its own machine, whose login is its own even for a profile of
the same name elsewhere; a draft on a work machine says to
log in there instead of offering the login terminal. However
it is started, from a draft, `tsumugi session start` or another session, a
session is refused before anything is recorded or runs when its profile is
not defined, when its login's folder cannot be made, or
when its agent's program is not found where it is started without a shell;
the refusal says what to do about it.

A session also keeps the profile it started from, and the login it runs
in ([settings](settings.md#profiles)), whatever the
settings say since, and after the work host starts again: messages are
handed to it, its conversation, history and processes are read, and its
starting dialogs are answered, as the settings it was started with say. The
tree and the strip of a window showing it name the session's agent and,
when it is called otherwise, its profile; the details name its profile and
its login. A profile deleted since is named as it was called when the
session started.

A read-only Claude Code session loses its file-editing tools and runs its
shell commands in Claude Code's sandbox, which keeps them from writing to its
directory or the repository's history; the user's and the repository's Claude
Code settings cannot loosen this. Where that sandbox cannot run, the session
fails to start.

Codex sessions use the embedded prompt and report their working and waiting
states through the terminal, including permission and question prompts. Their
output stays in the terminal scrollback for scrolling and reading in Neovim. A
read-only Codex session uses the read-only sandbox. Codex's own configuration
controls authentication; Tsumugi can override its model, reasoning effort,
approvals and sandbox for each launch. Claude's model,
permission mode and denied tools do not apply to Codex.

Codex sessions started by Tsumugi list their conversation's artifacts, images,
links and files in the details panel ([details](details.md#components)). The list follows the current
conversation, including after switching conversations in Codex. It keeps following the
conversation across midnight and when Codex archives it.
For a Codex session already running when Tsumugi was updated, run
`/title app-name thread-id` in Codex to have the details panel list them.

A Codex session's prompt history is the prompts sent in its directory, as the profile's Codex keeps them. Codex menus, approvals and questions take keys
directly while they are open. Use Codex's own interface for its commands and
menus:
`Ctrl-g i` passes keys through until `Esc`. A message with a leading `!` is pasted into
Codex as it was written, so what Codex does with it is up to Codex.

Pi sessions use the embedded prompt too, and their output stays in the
terminal scrollback. Pi asks before no tool call and has no sandbox, so what
a Pi session may do is the tools it is given: a read-only one is given only
those that read files and none that run commands or write; custom
permissions for Pi name its tools. Either way it keeps Tsumugi's own. A
session given its shell tool can run any command its user can. Pi has no
account usage to show. Tsumugi can override its model, as `provider/id`,
its thinking level and its tools for each launch. Pi asks whether to trust a
project's own files before its interface starts; the session shows it as
waiting on you, and shows Pi's login dialog as waiting on a login.

Pi sessions list their conversation's links and files in the details panel, and
follow the conversation the session moves to with `/new` or `/resume`. Their
prompt history is the prompts sent in the session's directory, as Pi keeps
them. A message with a leading `!` runs as a shell line in Pi.

OpenCode sessions use the embedded prompt too. Tsumugi runs OpenCode 2.1 or
later, the `@opencode/cli` package, and refuses to start a session of an older
release, saying how to install a newer one. Each session runs with a server of
its own, which no other session or terminal shares, and starts on a
conversation whose id Tsumugi chooses; OpenCode makes it once its first prompt
is sent. OpenCode asks as its permission rules say and has no sandbox, so
what an OpenCode session may do is the agent it runs as and its rules: a
read-only one is set to its plan agent, may use only the tools that read as
any agent it starts as, and reads no configuration of the repository's; no
other configuration's rules widen it, though the plugins and MCP servers the
account's own configuration names still run;
custom permissions for OpenCode name its agent, its rules and whether it
approves on its own. Either way Tsumugi's own tools stay allowed. A session
allowed its shell tool can run any command its user can. OpenCode has no
account usage to show. Tsumugi can override its model, as `provider/model`,
for each launch. A permission OpenCode asks for shows the session as waiting
on you.

OpenCode sessions list their conversation's links and files in the details
panel, read through OpenCode itself. Their prompt history is the prompts sent in
the session's directory, as OpenCode keeps them in its conversations. A message
with a leading `!` runs as a shell line in OpenCode.

Cursor CLI sessions are started in Cursor's own terminal interface and shown
as it stands by its screen alone. Tsumugi can override its model, and a
read-only session runs in its sandbox, in agent mode, so it can still use
Tsumugi's tools; within its directory it is not kept from editing. Cursor has
no account usage to show. Its conversation's links and files are listed in
the details panel, and its conversations are listed and resumed like the
others ([resuming](#resuming-a-past-conversation)). Its
prompt history is the prompts sent in the session's directory's Cursor
conversations.

Cursor takes MCP servers only from the configuration it reads for every run,
so before a Cursor session starts, once Cursor's program is found, Tsumugi
puts its `tsumugi` server in the `~/.cursor/mcp.json` of the work machine,
keeping every other server there, and starts Cursor approving its servers.
A file that is not JSON is left as it is, and the session then starts without
Tsumugi's tools. Cursor runs outside Tsumugi, such as Cursor's editor, find
the server too, but it offers them no tools.

Antigravity sessions run `agy` in its own terminal interface and stand as its
screen rules say. Tsumugi asks `agy models` for available models and
`agy usage --json` for account quota. It checks sign-in with
`agy login --status` and opens `agy login` in the login terminal.
Because `agy` keeps its login under
`$HOME/.gemini/` with no separate state directory variable, an Antigravity
profile always uses the terminal's login. Tsumugi can override its model,
reasoning effort, execution mode and sandbox; a read-only session runs in `plan`
mode with `--sandbox`. Its conversations, live transcript, token usage and
prompt history are read from `~/.gemini/antigravity-cli/`, and its conversations
are listed and resumed like the others ([resuming](#resuming-a-past-conversation)).

Antigravity loads MCP servers and lifecycle hooks from plugins, so before an
Antigravity session starts, once `agy` is found, Tsumugi writes its own plugin
into the global customization of the work machine, naming the Tsumugi that
starts the session, and keeps it current. The plugin carries Tsumugi's
`tsumugi` server and hooks that tell Tsumugi which conversation the session
holds and hand it the messages other sessions sent
([messages](opening-sessions.md#messages)). It touches nothing else of the
user's, and removes only the `tsumugi` entry an earlier Tsumugi wrote into the
global `mcp_config.json`, so the server loads once; a file that is not JSON is
left as it is. The session is told Tsumugi's instructions as it starts.

Each new or resumed Antigravity session runs its own language server.
Starting another session, asking for a suggestion or checking models or
usage leaves the running session's tool schemas available. Antigravity
runs outside Tsumugi load the plugin too. They show Tsumugi's server as
disconnected and the hooks do nothing.

The prompt histories of Claude Code, Codex and Antigravity grow without end,
so only their latest part is read: a very long history recalls its newest
prompts and not its oldest, and the names Codex gave older conversations give
way to their first prompts.

### Command agents

Any other command-line agent runs as a **command agent**: the profile's
`launch.command` is its program and arguments, and `[profiles.generic]` says
how its first prompt reaches it ([settings](settings.md#profiles)). Tsumugi
knows a list of well-known ones, such as Gemini CLI, GitHub Copilot, Aider,
Goose and Amp, by profile id: starting from one of those ids needs no profile
to be written, and a profile of that id replaces it. A command agent stands as
the status its program reports says, or as its screen says by rules the user
may replace ([screen rules](screen-rules.md)); it has no login, model or
conversation Tsumugi reads, cannot be kept read-only, starts no sessions of its
own and is never put to sleep. It fails to start, saying what to do, when its
profile names no command or the program is not found where it starts; its
profile's login row says "CLI not found" in the same case. A new session's
profile list offers the well-known agents after the profiles, each marked
installed or not installed as the work machine finds its program.

## Instances

Tsumugi runs as named instances, each with its own hosts and sessions, apart
from the others. `tsumugi --instance <name>` opens a window of the instance
`name`, as does `tsumugi` with `$TSUMUGI_INSTANCE` set; without either it is
the instance `default`. A name is made of letters, digits, `-` and `_`, up to
32 of them.

The sessions and terminals of an instance, and the commands run in them,
belong to it: they see only its sessions and terminals, and the sessions they
start are its own. Settings and keys are the same in every instance.

A command run in a session with `$TSUMUGI_INSTANCE` naming another instance
belongs to the instance named, not to the session's: it reaches that
instance's hosts, and acts as no session.

## Windows

Opening Tsumugi while a window of the instance is open brings that window to
the front instead, the one opened first when there are several. New Window
(`window.open`), or `tsumugi --new-window` with or without `--instance`,
opens another window of the instance. The windows of other instances open
beside them.

Every window of an instance shows the same work: a session or a terminal
started, ended or renamed in one is seen in the others. How a window shows
it is its own: the tree's folds, selection and filter, the content's tabs and
windows, the panels, the details, the picker, and the prompt. Closing a window
leaves the others as they are, and the sessions run on with no window open.

Each window holds a number, the lowest none of the instance's open windows
holds. A window keeps, under its number, the layout of its side panels and
its content when it closed ([content](content.md#across-runs)), and the next window opened
with that number shows them again. Windows are not opened again together:
opening Tsumugi opens one, and each New Window the next.

### The window sockets

Each window answers the editor handoff and foreground requests on a socket
of its own, in `$TSUMUGI_WINDOWS`, or the `windows` folder of its instance's
state folder. These requests do not control sessions or terminals.

Claude Code's external editor uses `tsumugi editor <file>` to hand over its
input. Every agent session Tsumugi starts, from the window, from
`tsumugi session start` or by another session, names it as `$VISUAL` and
`$EDITOR`, keeping the user's own editor in `$TSUMUGI_USER_EDITOR`; every
terminal keeps the user's editor. A window asks for the input only of a
session started this way, and `tsumugi editor` offers the file to each window
showing the session's machine, in turn, so the
input reaches the window that asked for it. A
JSONL request `{"op":"editor","path":"/tmp/prompt.md"}` receives
`{"taken":2}` when two lines were taken, or `"declined"` when the window did
not ask for the input. A file every window declines opens in
`$TSUMUGI_USER_EDITOR`. `{"op":"show"}` brings the window to the front and
receives `"shown"`.

## The hosts

Two processes of Tsumugi's own run each instance's work, apart from the
windows, and keep running when they close.

- The terminal host, `tsumugi daemon`, holds every session's and terminal's
  pseudo-terminal, and nothing else. It listens on `$TSUMUGI_DAEMON`, or
  `$XDG_STATE_HOME/tsumugi/felis/daemon.sock` for the default instance and
  `$XDG_STATE_HOME/tsumugi/instances/<name>/felis/daemon.sock` for another
  (`$XDG_STATE_HOME` being `~/.local/state` when unset). Windows send it keys
  and draw its screens directly ([terminal protocol](terminal-protocol.md)).
- The work host, `tsumugi host`, holds the work: it starts and lists every
  session and terminal, reads the files, repositories and settings the windows
  show, keeps what is written in the prompts, lets sessions open and message
  sessions ([sessions that open sessions](opening-sessions.md)) and judges how each
  session it started stands. It listens on `$TSUMUGI_HOST`, or
  `host/host.sock` in the same state folder as the terminal host's `felis`
  folder. Windows and the `tsumugi` commands reach it there
  ([work protocol](work-protocol.md)).

```mermaid
flowchart LR
  W1[window] & W2[another window] -- work protocol --> WH["work host<br>tsumugi host"]
  CLI[tsumugi commands] -- work protocol --> WH
  W1 & W2 -- keys and screens --> TH["terminal host<br>tsumugi daemon"]
  WH -- starts and tags --> TH
  TH --- S1[Claude Code session] & S2[Codex session] & S3[shell]
  S1 & S2 -. tsumugi tools .-> WH
```

The folder of either socket has to be yours and open to no one else: Tsumugi
makes it so when it makes the folder, and refuses one already there that is
not, leaving it as it is. 
A window works with a host whenever they share a version of its protocol,
whichever build of Tsumugi either is, so an update of Tsumugi that leaves the
protocols alone asks nothing of the user. The window starts the work host of
its instance when none answers, and the work host starts the terminal host.
A work host the window cannot work with, or one of another build, the window
replaces without asking; nothing ends with it. A terminal host the window
cannot work with the window never replaces on its own: it shows a banner
offering to restart it, with the build the host says it is. Each machine
the window shows has its terminal host judged so, and the banner names the
machine when it is not this computer.

`tsumugi daemon stop` stops the terminal host of the instance and waits until
its process is gone; `tsumugi daemon restart` stops it, if one runs, and starts
another. Either ends every session and terminal the terminal host holds, with
what they scrolled back, until they are brought back
([when the terminal host goes](#when-the-terminal-host-goes)). A terminal host too old to be asked to stop is
stopped by signal. `tsumugi host stop` and `tsumugi host restart` do the same
for the work host, and end no session. Stopping where no host runs is not an
error. Run in a session the terminal host they act on holds, all four refuse
unless given `--force`: the terminal host's would end that very session, and
the work host's would cut it off from its work host.

The window restarts the terminal host with Restart Session Daemon
(`daemon.restart`), only after the user confirms that every session ends
until brought back:
that of the machine the banner names, or else of the selected row's or
the shown tab's machine.

The hosts and session commands can be built without the desktop window. That
build never opens a window, and refuses the window's editor integration. Its
sessions and terminals have the same lifetime as those started by the desktop
build. On a work machine its gateway keeps the hosts running
([remote hosts](remote-execution.md)).

A session ends when it is ended from Tsumugi, and is then listed no more. A
session whose program exits on its own is not ended
([below](#when-a-program-exits)).

If one session or terminal fails to respond, Tsumugi keeps checking the
others and delivering their messages. A delay alone never marks a session
as ended or interrupted.

### When a program exits

A session whose agent's program exits on its own, cleanly or not, stays in the
tree and keeps its tabs, shown as exited, with a Restart chip in its console.
Restart, or `session.restart` on its row or tab, starts the same agent in the
same directory, from the same profile and under the same code, continuing its
conversation, and the new session takes the row's tabs in place; a session
that never told its conversation starts afresh. The console says how soon
after it started the program exited and shows the last lines it wrote, since
the terminal host reports no exit code. If reading the final screen times
out, Tsumugi tries once more on the next check and records the exit without
those lines if the screen is still unavailable. A session that exited is
told to its supervisor as a failure, as any end without a report is. It
survives the work host starting again. Ending it, as for any session, lists it
no more; its conversation can still be resumed
([resuming](#resuming-a-past-conversation)). Restart is refused, and the
session stays, when its directory is gone.

### When a task is done

A session does not sit waiting once its task is done or it has handed what is
left to another session. Its agent shows a summary of where things stand, then
asks you whether to close the session, the way that agent asks you anything. A
session that reports to another, a supervised worker or the leader of a task
with a requester, does not ask you: it reports and waits for that session's word.
When you agree, or the session that opened it or the requester of the task it
leads tells it to close, the session ends itself as ending it from Tsumugi would: its
worktree stays, and its conversation can be resumed
([resuming](#resuming-a-past-conversation)). Otherwise it goes on, to tell you
what it did, do the work again, or take more.

### Hibernation

With `hibernate_after` set to a number of minutes in the
[settings](settings.md), a session whose turn is done and which has been out
of view and left alone for that long is put to sleep: its program is stopped,
and its row and tabs stay, shown as hibernated. Focusing it, or sending it a
message, wakes it as a restart does, with its conversation, under its code and
opened by the session that opened it, and the message is waiting for it when
it is ready. A session that works, waits on a dialog or is still starting, one
whose own sessions still run, one that never told its conversation and a
Cursor CLI or command agent session are never put to sleep. A supervisor is not told that a
worker that sleeps failed. Ending a sleeping session lists it no more; its
conversation can be resumed ([resuming](#resuming-a-past-conversation)). Set
to 0, the default, no session sleeps.

## When the terminal host goes

When the terminal host goes, restarted, crashed or with the machine, the
agent sessions it held, and the shells and Neovims the windows opened, are
interrupted rather than ended. Tsumugi tells them apart by the terminal host
they ran in: what ended on its own or was ended from Tsumugi is never brought
back, and nor is a terminal that ran a command. An interrupted session or
terminal keeps its tabs, which say what became of it.

`restore_sessions` in the [settings](settings.md) says what follows:

- `ask`, the default: the window shows a banner saying what was taken, and
  offers to bring it all back, to choose in a list what comes back
  (Bring Back Sessions… in the Session menu, `session.bring_back`, opens the
  same list), to put the banner away until more is taken, or to let it go.
- `always`: the work host brings everything back as soon as it finds it,
  with or without a window open.
- `never`: it is let go at once.

A session comes back as a new session that resumes its conversation through
its agent's own resume, in its directory and the login it ran in, from the
same profile, with the model and permissions it was started with and its
original reasoning effort if the model still accepts it. It is opened by
the session that opened it when that one came back too. A shell or a Neovim
opens again in its directory, a Neovim on its file. What they scrolled back,
and anything a terminal ran, is gone. They start one after another, and each
takes the tabs of the one it stands for, in place.

One is refused, saying why, when its directory is gone, when its agent never
told which conversation it held, or when a session running already holds
that conversation. What is refused or let go is offered no more; its tabs
close, and Resume Conversation still finds each conversation.

## Resuming a past conversation

Claude Code, Codex, Pi, OpenCode, Cursor CLI and Antigravity keep each conversation after
its session ends, and Tsumugi lists only the sessions it runs. Resume Conversation in the Session
menu, or `session.resume`, opens a list of the conversations the agents kept,
in every login a profile runs in,
for the directory the focused window works in, the newest first, each with its
agent and profile, marked when it is kept in a login of the profile's own,
its title or first prompt, its directory and when it was
last talked in. `Ctrl+Shift+L` or `Ctrl+a` lists those of every directory instead, and
pressed again only the directory's; with nothing open, every directory's are listed. Typing
narrows the list by a fuzzy match on the title and the directory. The keys
[over the window](keys.md#over-the-window) move, choose and close the list.
`Ctrl+g` groups the rows by agent, then by directory, then not at all. To
find a conversation by what was said in it, the picker searches the
conversations' words instead
([picker](tree.md#searching-more-than-sessions-and-directories)).

Below the list, the conversation under the cursor shows its first prompt, in
full, and its latest turns, read from what its agent kept. It is read without
reading the whole of its file, so a transcript of any size, or one that is
broken, neither stalls the list nor is listed wrongly: one no prompt can be
read from is left out, and one whose file cannot be read is listed without a
preview. For the row under the cursor, `Ctrl+Shift+Y` or `Ctrl+y` copies the shell line that
resumes it in a terminal, `Ctrl+s` its session ID, `Ctrl+l` the path of its
log, and `Ctrl+o` opens the log in the content area; a conversation its agent
keeps in no file has no log to copy or open, and says so.

Choosing a conversation resumes it in a new session of its agent, in the
directory it ran in, with the agent's own resume, in the login that
keeps it and from the profile that runs there; when the settings no longer
hold that profile with that login, the resume is refused, naming why,
and never runs under another login. Nothing running is stopped
or changed. A conversation a session of this instance already holds is not
resumed a second time: choosing it shows that session.

`Ctrl+Shift+F` forks the conversation under the cursor instead: a new session
continues a copy of it through its agent's own fork, in the directory and
login it ran in, and the conversation itself is not changed, even while a
session holds it. The copy is a session of its own, with its own code. Tsumugi
tells you when it cannot fork. The table also shows when [renaming a
session](#renaming-a-session) in Tsumugi renames the conversation in the agent.

| Agent | Rename in agent | Fork in Tsumugi |
| --- | --- | --- |
| Claude Code | Yes | Yes |
| Codex | Yes, for names that fit in one short paste | Yes |
| Pi | Yes | Yes |
| Antigravity | Yes | No launch option in `agy` |
| OpenCode | No, before the first prompt the command can become a message | No, Tsumugi cannot identify the copy made by `--fork` |
| Cursor CLI | One-line rename unconfirmed | Launch option unconfirmed |

Conversations no one wrote a prompt in, and those Codex ran without its own
interface, are not listed.

## Opened by a session

A session can open sessions beside it and talk with other sessions, and
`tsumugi session start` starts one from a terminal
([sessions that open sessions](opening-sessions.md)).

## Keeping the Mac awake

While a session or a shell runs, the window open or not, the Mac does not go
to idle sleep, so they go on with no one at it; the display still sleeps as
the Energy settings say. Closing the lid on battery, sleeping it by hand and
the system's own emergencies still sleep it. `pmset -g assertions` lists what
keeps it awake under Tsumugi's name. Within seconds of the last one ending, or
of `keep_awake` being turned off in the [settings](settings.md), the Mac
sleeps when idle again.

## How a session stands

The state a session shows, working, waiting on you and for what, done or
failed, is what its program reports with the
[OSC 7501 program status protocol](https://www.superlogical.com/rex/docs/build/program-status),
as the daemon keeps it. For every agent, when its program has reported no
status, or what it reported was lost as its terminal was reset, its screen
supplies the state instead: its visible
activity and requests for approval or input, read by the agent's
[screen rules](screen-rules.md), which a set of your own may replace. Claude Code and Codex
also tell the work host, through the hooks Tsumugi gives their sessions, as a
turn ends, as it fails and as a dialog asks for a permission, and Antigravity
as a turn ends or fails, so a session
shows as done, failed or waiting as its agent says so, without the report or
the screen first having to agree. A hook that never runs, for Codex until you
have trusted Tsumugi's hooks in its `/hooks`, or for an agent that has none,
leaves the report and the screen to say it, and so does a turn you interrupt,
which ends with no hook. A request
for approval or input on its screen wins over a report that it is working or
that its turn ended, and so does a question it asked you in its conversation
that you have not answered yet. A turn working on its screen wins over a report
that the turn before it ended, so a turn that began without a prompt of yours,
as a finished background task or a message calls one up, shows as working.
A report that it is working or waiting on you that its screen has contradicted
for good, by showing no dialog for some seconds without a break while nothing
else asks for your answer, is taken as lost: the session shows as done at its
prompt, in the background when work still runs behind it, or working when a
turn runs on its screen.
Work it started, such as subagents, shells or monitors, still running after a report
that its turn ended, as its screen or its transcript tells, shows it as in the
background, not done, until that work ends. For Codex and Antigravity,
a child counts only while the parent program runs. It stops counting when
it ends or shows no activity for 30 minutes. A session waiting in Tsumugi's
`wait` for a message ([opening sessions](opening-sessions.md)), as a leader
waits for its workers' reports, shows as awaiting rather than working or in
the background, in its turn or after the wait was moved behind it: it is
neither busy nor waiting on you, and shows as working again once the wait
answers. A question to you on its screen still wins. A session Tsumugi
started shows as starting until its program reports a state or
its screen supplies one.

A working session whose screen turns idle with no sign of its own that the
turn ended, only the sign of work gone, goes on showing as working until the
screen is read idle once more, so a sign missed for a moment never shows a
turn as done.

`tsumugi session explain <session>` tells where the state a session shows
came from: what its program reported, or the rule its screen was read by and
the rows that rule went by, or that no rule's sign was shown and a default was
taken; that a report of working or waiting was taken as lost, and how long the
screen has contradicted it; that its agent's hook told it ended its turn, failed or waits on a permission; that a question it asked you has no answer yet; how its start stands and how long until it counts as stalled; the
screen rules in force, and why a set of yours was set aside; and the last rows
of its screen. The session is named by its id, its code or its name, and `--json` prints
the same as JSON. `tsumugi session explain --file <path>
--agent <agent>` reads a screen kept in a file as that agent's.

Of the sessions whose turn ended, the work host tells those that wait for your
reply from those that only reported. A turn waits for your reply when its agent
called `await_reply` in that turn, or, without it, when the last paragraph of
its last words ends with a question mark. A turn that began without a prompt of
yours is judged on its own once it answers, and does not keep a wait from the
turn before it. Every other turn that ended is a
report, which every window and phone shows as idle, outside what waits on you.
The host reads the conversation of every agent it can read, and never takes a
session whose conversation it cannot read for one that waits. A question or a
permission dialog waits on you as it always did, whatever the agent said.

You can dismiss a finished turn’s request for a reply without sending a message.
The host releases the wait for everyone, even across restarts. The next turn
can ask again. A running agent’s permission and input prompts still need an
answer.

## How a session is marked

Every window marks a session as the phone does, in its row in the tree, in the
Agents panel and the board, in its tab and in the strip of a window showing it,
from what the work host says of it and nothing a window works out for itself.
A session **needs you**, with an amber bell, when it waits on a dialog, a
question, a permission or a login, whoever opened it, or when its turn ended
waiting for your reply and it is no worker. A **worker** is a session another
session opened for its work, whether that one is still listed or not; the
leader of a task a session queued is none, as its turn that ended still waits
for your word about merging. The turn of a
worker that ended, with a report or a question in words, goes to the session
that opened it, and the worker stands as idle. The tip of the bell says which
it is: a dialog and what it asks, or a reply.

A session that works, is in the background behind a turn that ended or is
starting is marked blue, starting as working is; one that failed, and one whose
program exited, are marked red; one stopped to sleep is marked muted with a
moon. A session whose turn ended with a report, and one waiting for the
messages of its workers, stands as idle and has no mark; no check marks a turn
that finished.

The counts the windows keep of the sessions, in the header, the tree's
headings, the Agents panel and the board, count them as they are marked.

## State tones

Whatever a window shows the state of, a session, a terminal, a task, a local
issue, an attempt, a schedule, a pull request, a check or a task of an agent,
it is drawn in one of six tones, and the same state is the same tone and the
same word wherever it shows. The words of states are lowercase.

- **working**, blue: it starts, works, is in the background, is queued, runs or
  is in progress; a schedule that is enabled; a pull request that is open; a
  check that is pending.
- **attention**, amber: it waits on you for an answer, an approval or a reply,
  is in review, has a warning or work not yet merged, or a pull request has a
  review requested.
- **done**, green: a terminal, task or issue that is done, a check that passed,
  a pull request that is approved or merged. A session whose turn ended with a
  report is not done: it is idle.
- **error**, red: it failed, its program exited, it is blocked or a check is a
  blocker, or a pull request has changes requested.
- **dropped**, a rose between the red and the muted text: it was given up: an
  issue closed or cancelled, a pull request closed without a merge. It reads as
  a no beside a done one, but calls for nothing as a failure does. An issue on
  GitHub that is closed is idle: closing one is how it ends well.
- **idle**, muted: nothing to say or asleep: an issue that is open, a session
  that is idle or hibernated, a task not started, a schedule paused, a pull
  request that is a draft.

An issue at work and a running node of a rollup say **in background** while
their session's turn has ended and work it started goes on behind it.

A priority that is high is drawn in the attention tone, as the tree draws it,
not in red. Other specs name the states they show and link here for how each is
drawn.

### State tones tests

- the six tones are named for the classes the stylesheet colours: run, wait, done, fail, dropped and idle
- a session in the details panel stands as it does in the tree: its word and tone are the tree's, and a turn waiting for your reply is attention while one that ended with a report is idle
- a local issue is working while queued, starting or running, attention while waiting or once it ended with work not merged, error when failed, done when done, dropped when closed or cancelled and idle when open
- a local issue's priority is attention when high and idle otherwise
- a pull request's stage is working when open, attention when a review is requested, error when changes are requested, done when approved or merged, dropped when closed and idle as a draft
- an issue on GitHub that is closed is idle in its thread, and a pull request closed there is dropped
- a check is working while pending, done when passed, error when failed and idle when skipped
- a task's status and a worktree's status are idle when not started, working in progress, attention in review, done when completed and error when blocked
- a node of a session's rollup is working when running, attention when awaiting the user, error when blocked or failed, done when done and idle when not started
- a schedule is working while enabled and idle while paused, and a time that was due is working when queued, done when delivered, attention when missed and error when failed
- a pull request's stage, a review decision, a worktree's status and a node not started are said in lowercase, and a node not started is not said as waiting
- a notice is attention when a session began waiting on you, error when it failed and done when it finished a turn
- a connector is done when signed in, attention when it has a client and no sign-in and idle when it has no client

## Unread sessions

A session that needs you and that no window has shown since is **unread**, and
so is one you marked unread: its row is drawn bold, and so are the rows of the
worktree and the workspace that hold it, until the session is read. Only what
asks something of you is unread, a dialog it waits on or a turn that ended
waiting for your reply ([how a session is marked](#how-a-session-is-marked));
a turn that ended with a report, and a worker's turn that ended, are not,
whatever the user has seen of them. Seeing a session reads it, though it goes
on needing you until you answer. It is read once a
window that is in front shows it, never while the window is in the background
or its tab is not shown. **Mark as unread** (`session.mark_unread`), on a
session's row or its tab, marks a session unread by hand, whatever its state:
it stays unread until it is shown anew, so marking the session being looked at
leaves it unread until you look away and back, or the window comes to the front
again. The number of unread sessions and terminals leads the window's title. Read or unread changes how a row is drawn and what the title
counts; the state a session stands in is not changed by it.

## A session's code

Every session carries a short code of letters and digits, given when it starts
and never changed: renaming leaves it as it was, and a session brought back,
or a conversation resumed in a new session, keeps the code it had. No two
sessions of an instance have the same code, and a code is never given again.
The tree and the session's tab show it beside the name, and other sessions and
the `tsumugi session` commands take it wherever they take the session's id.

A code met in a conversation is a link: it leads to the session while it is
listed, and to [its summary](#an-ended-session) once it has ended. A running
session's code links in plain words and in inline code alike. An ended one's is
drawn muted with a dotted underline, so that it is told apart before it is
opened, and turns so by itself when the session ends. Codes can read as
ordinary words, such as `test` or `card`, so only the code of a session that is
known links, and an ended one's only where inline code holds nothing else, for a
session this one worked with, by opening it, being opened by it or through a
task, or one that started within the last month. A code in a code block,
another link, a web address or a file's path is left as it is.

### An ended session

The summary of an ended session opens over the window, and as a sheet on
Android, from its code in a conversation, from its card in the
[rollup](details.md#below-the-session) and from its event in
[Catch Up](catch-up.md). The work host puts it together from what it already
keeps when it is asked, and runs no model for it unless you ask it to. It
shows, as far as each is known:

- its name, code, agent, profile and model, directory, when it started and
  ended, how long it took, and how it ended: completed or failed as it reported,
  exited on its own, interrupted, or ended
- what it reported when its work ended, with the files it changed, first
- the steps of its [timeline](details.md#the-timeline)
- the last lines of its screen, when its program exited on its own
- its first prompt and latest turns, read from what its agent kept

What its agent kept may be gone, and its worktree deleted: the rest is shown all
the same. **Resume** goes on with its conversation in a new session, as
[Resume Conversation](#resuming-a-past-conversation) does, and shows it. Where
that cannot be done, as when its directory is gone or its conversation was never
told, the summary says why in place of the button. It leads to the local issue
the session worked on while that exists. A session that runs again under the
code by then is shown itself.

**Summarize with AI** asks the work host for a few lines on what the session
did, how it came out, what is left and what to do next, written in the
[language](settings.md#general-and-agent-presets) set for you, or that of the work machine's
locale when none is set, from the same record and nothing else. The host runs
the model that [corrects dictation](settings.md#voice-input) once, within a
minute, and keeps what it wrote in memory, so asking again for the same session
in the same language shows it at once until the session runs again and its
record changes. While it is written the sheet says so; the summary is shown
above the record, and a failure says why and can be tried again, with the record
shown all the same. A work host that cannot summarize offers no button.

## Where a session works

A session is listed under the worktree it works in, and that worktree is the
one its details tell of and the one the gate, merging, its ports and the
worktree tools take as its own. It starts as the directory it was started in.
When its agent moves into another worktree of the same repository, one it
made itself or one that was there, the session moves with it, and back again
when the agent returns. A directory outside that repository, or in no
worktree, leaves it where it was. Claude Code sessions tell where they are as
each prompt arrives and after each tool that can change the directory; a
session of another agent stays where it started.

Its conversation is still read, resumed and brought back from the directory
it was started in, where its agent keeps it; a session brought back starts
there, and moves again once its agent tells where it works.

## Renaming a session

Double-clicking a session's name in the tree or its tab edits that name
in place. The rename action from the keyboard or menu opens the same editor.
Enter accepts the name; Escape or leaving the field cancels. An unchanged
name leaves the session's name as it was; an emptied one keeps the name too,
but lets the session's agent name it again.

While a dialog of the agent is open, only the name in Tsumugi changes, and
Tsumugi says so.

A session's agent names its session itself when its name was made for it,
from the first words of its prompt or by the session that opened it: once it
has answered the first prompt, it gives a few words saying what the session
works on, in the language you write in, and it names the session again when
the work turns to something else. A Claude Code session is reminded of its
name with each prompt you send, and after you clear its conversation its agent
names the session again once it has answered the next prompt. A name you
gave, on a first line `name: <label>`, with `--name`, or by renaming the
session here, is not changed by its agent until you empty the name here or
clear the session's conversation, and no name is while `rename_sessions` is
off ([settings](reference/settings.md)). The new name shows in the tree, in the
tab and to other sessions; the agent's own interface keeps the name the
session started with. A session brought back keeps its name and whether you
gave it.

## Live status

Elapsed work time starts when the host first sees the session working.
It starts over after a break in work or a host restart.

When a session fails without a reason from its program, its status shows a
short summary of the error that ended the turn.

## Tests
- a Codex or Antigravity child keeps an idle turn in the background until the last child ends
- a stale child record cannot keep a session busy or waiting

- A failed turn uses its transcript error when the program gives no reason.
- A subsequent turn starts without the previous failure summary.

- continuous work keeps its start across listings and resets after a break
- a prompt history within the part read is recalled as it was when the whole file was read
- a prompt history longer than the part read recalls the newest prompts, whether or not the cut falls inside a multi-byte character
- a prompt history that is empty, missing or has no final newline is read without a failure
- a code is found between word boundaries and stays out of addresses, paths, options and longer words
- only a code alone between backquotes is taken for a quoted one
- a report is read back as it was made, whatever its summary holds
- how a program left is kept with its session after it is closed
- a summary of an ended session is asked for only by its button, read only of a host that can write one, and its answer is dropped once the sheet shows another
- Codex's conversation names are read from the latest part of its index, and a cut line is passed over
- Claude Code's footer tells work running behind a turn that ended when it counts shells, monitors or, where a timer is set beside them, background tasks, and not when it counts agents
- Antigravity's footer tells a command running behind a turn that ended while it counts tasks, and Codex's line above its composer while it counts background terminals
- a report of waiting whose screen shows no dialog for twenty seconds without a break is taken as lost and stands as done, in the background or working as the screen reads
- a dialog on screen, an unreadable or undecided screen, a question unanswered in the transcript, a host-held approval or another report keeps or resets the wait
- no recorded or known permission, question, trust or picker dialog of any agent reads as idle, working or in the background
- a turn begun by a message or a finished background task after a turn that waited for a reply does not keep that wait once it answers, and waits again when it asks or calls `await_reply` itself
- a boundary with no answer after it yet, and a reminder in the middle of a turn, leave the turn's wait standing
- messages that start a turn without the user do not appear in the conversation shown
