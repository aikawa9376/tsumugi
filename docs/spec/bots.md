# Bots

A bot is an agent a [project](projects.md) keeps with a name and a purpose
of its own, and which grows with the project: who it is lives in its
`SOUL.md`, what it learned in its `MEMORY.md`. Every session started as the
bot, its Home Chat and every task led as it, starts from both. The words
follow Orca's bots: Home Chat, `SOUL.md`, `MEMORY.md`.

A bot belongs to one project, is listed under the project's Bots heading in
the tree ([the tree](tree.md#projects)), and stays with the project when it
is archived. Bots are kept by the work host of this computer, as projects
are.

## Making a bot

`bot.add` ([keys](reference/keys.md#actions)) on a project's row, its Bots
heading or a row under it opens the sheet making a bot: its name, a short
description, and the agent profile, model and reasoning effort its sessions
start from, the default when none is chosen. Two bots of a project never share a name,
however it is written. `bot.edit` on a bot's row or its Home Chat opens the
same sheet for that bot, which also opens its `SOUL.md` and `MEMORY.md` in
Neovim.

A new bot's home is a folder of the work host's data holding a `SOUL.md`
with headings to fill in — its purpose, its persona and tone, its
boundaries — and an empty `MEMORY.md`. Both are plain Markdown the user
writes as any file; Tsumugi never rewrites them once made. `bot.delete`
deletes a bot after asking, and its home with both files; the tasks it led
stay.

## Roles

A bot may have a role, chosen in the sheet's Role menu when it is made or
changed. Each role is a template of Markdown that ships with Tsumugi: the
lead, builder, designer, reviewer, researcher, writer, ops, triage and
concierge roles, offered in that order. A new bot made
with a role gets its description, when none was typed, and the starting
`SOUL.md` — purpose, persona and tone, boundaries — from the role's
template, which the user then edits as any soul. Choosing a role in the
sheet fills in the description at once, so it can be changed before the bot
is made. A bot made without a role gets the blank headings; bots made
before roles have none and work as they did.

Changing a bot's role changes only the label kept with it, never its
`SOUL.md`. The role is shown wherever bots are listed.

## Editing a bot

Editing a bot can change its name, description, role, Agent, Model and
Effort. The Agent, Model and Effort can each be restored to Default. An edit to the role leaves
the bot's soul and memory files intact.

## Pictures

A bot has a picture from the start. Its colour comes from a fixed light and
dark palette that follows the window's or phone's brightness rather than the
terminal theme, and stays with the bot across renames and changes to the
project. A bot with a role shows that role's shared icon shape, drawn the
same way on desktop and Android; without a role, it shows the first character
of its name, including a whole emoji.
Tsumugi makes this picture locally without asking an agent.
Bot pictures scale with their surroundings so they stay legible in compact
rows and show more detail in previews.

In the desktop editor, choosing a PNG, JPEG or WebP changes the picture
immediately. The work host keeps a small square crop from the centre,
without metadata, until it is replaced, reset to automatic or the bot is
deleted. The original file can be moved or removed. A failed import leaves
the previous picture in place. If the chosen picture cannot be read, the
automatic picture stands in for it.

On desktop and Android, Create with AI asks a Codex profile of your
choice to draw one candidate, only on request. The brief uses the saved
name, description, role and Purpose from the soul, plus an optional hint.
It leaves out memory and conversations. This runs privately outside the
project, without a session, history entry or notification.

You can cancel while Codex works or return to the editor later, even from
another device on the same host. The host keeps the candidate until you
use it, try again or cancel. Only Use this changes the picture, with the
same crop and metadata removal as a file. If generation fails, the editor
shows why and lets you retry.

## What a bot is told

Every session started as a bot is told first its soul, then the first lines
of its memory, each as the file says when the session starts or resumes, with
the path of each, and to keep its memory curated: durable facts, decisions,
the user's preferences and lessons, rewritten rather than added to forever. A
memory longer than 200 lines is shown to its 200th, with how many more lines
there are and where to read them. It changes its soul only when the user asks.
After them it is told the bot's own skills ([skills](#a-bots-own-skills)),
the connectors turned on for it ([connectors](#connectors)), that it may read
the summary of every project when it may
([other projects](#other-projects)) and, when the bot has fellow bots, who
they are ([fellow bots](#fellow-bots)), in that order. Where the agent takes instructions of a
launch's own, they carry it; otherwise its first prompt does.

A bot's home stays writable to its sessions even where they are otherwise
kept read-only, so a task's leader can keep its memory. Only Claude Code's
read-only sessions can be given that; a bot leading a task on another agent
says what to remember instead of writing it.

## Side chats

While a bot works in its Home Chat or a session started as that bot, you
can give it another prompt in a separate session with the same bot settings.
The side chat leaves the Home Chat and its memory tidying in place. It is
asked to leave direct memory edits and Home Chat resets to the Home Chat.

## Memory

A bot's memory is its `MEMORY.md`, one fact to a line and short, with the
detail those lines point to in `memory/<topic>.md` beside it and notes of
work that has ended in `memory/journal/`. A new bot's home has the folders; a
home made before keeps working without them.

## Scheduled runs

A [schedule](schedules.md#waking-a-bot) can wake a bot's Home Chat or queue
a task led by the bot. The bot's sheet lists these schedules with their
enabled state, next time and last outcome, and makes, enables, pauses, runs
and deletes them. The bot's row marks the number enabled.
`tsumugi bot show <bot> --project <project>` also lists the schedules. A bot
wakes itself later with a [wake-up](schedules.md#an-agents-wake-up).

Scheduled work follows the bot's normal memory rules. A scheduled Home Chat
prompt asks the bot to keep durable lessons and put findings worth keeping
in `memory/journal/schedule-<number>.md` in its home. A scheduled task uses
the ordinary `memory/journal/task-<id>.md` note. The nightly tidy reads both.

A bot can also start on a review comment or a failed check, see
[event triggers](event-triggers.md).

## Tidying the memory

A bot's memory is tidied from time to time: a session of the bot, apart from
its Home Chat, reads what its recent conversations taught it (its Home Chat's
and those of the tasks it led, since the last tidy) and rewrites `MEMORY.md`
short, merging what repeats, dropping what no longer holds, and moving detail
into `memory/` files and notes of work that has ended into `memory/journal/`.
The tidy session is shown like any session, and the user can stop it.
An interrupted tidy closes with its terminal and is never restored. Its
interruption is recorded separately so the next tidy covers the same
conversations. A scheduled tidy retries within its original catch-up window.

A scheduled tidy starts only when there is something to take in. When no
conversation of the bot was written to since its last tidy that ended well, it
opens no session and reports no failure; its run says there was nothing new. A
`MEMORY.md` the user edited does not count: a tidy takes in what conversations
taught, and the edit already says what the user wants remembered.

It also waits while the account that the bot's profile and model run on is
short, judged as the [usage guard](resource-limits.md#usage-left) judges a
start. What the guard keeps is kept from a tidy too, since nobody waits for one,
and an account with nothing left holds it even with the guard off, since it
would stop at once. It starts once when there is enough again, within the same
catch-up window; after that the night is recorded as skipped. A tidy that stops
without ending well while the account is short is tried again in the same way.
One that fails for another reason is reported and not tried again.

A tidy started by hand, from the bot's sheet, `bot.tidy` or
`tsumugi schedule run`, starts whatever is new and whatever is left.

A tidy writes the memory and nothing else the user wrote: a `SOUL.md` it
changed is put back when it ends. The memory it replaced and what changed
stay in the bot's home, the latest ten of them, for the user to read and
restore by hand.

A tidy does not start while the bot's Home Chat is in the middle of a turn or
another tidy of the bot runs. Each bot is tidied once a night, between 03:00
and 08:00 of the work machine, by a schedule made with the bot and enabled
([schedules](schedules.md)); the user can pause, change or delete it as any
schedule. Nightly tidies catch up after up to twelve hours asleep by default,
including existing schedules with the original nightly settings. A tidy that
finds the bot busy even as it starts waits until the bot is free.
A schedule the user deleted is not made again unless they turn the nightly
tidy on.

The bot's sheet shows whether the nightly tidy is on and turns it on or off,
starts a tidy now, and shows what the last tidy changed, as the lines the
memory lost and gained, with how it ended and what became of the Home Chat
([switching](#switching-a-home-chat)). `bot.tidy` starts a tidy of the
bot selected in the tree as the sheet's button does; a tidy that is refused
tells why.

## A bot's own skills

A bot's home holds a `skills` folder, empty when the bot is made, for the
bot's own procedures: each a folder with a `SKILL.md` in the format agents
read, with its name and when to use it in its front matter. The user and the
bot's own sessions add and edit them as any file. Every session started as
the bot is told which skills it has, with what each is for and where it
lies, and reads one when its work fits. This is told in words to any agent,
so it does not depend on the agent loading skills itself, and the skills are
the bot's alone rather than installed for every session
([skills](skills.md)).

## Other projects

A bot works in its own project: it lists that project's issues by default and
changes only them ([local issues](local-issues.md#from-an-agent)). A bot that
ties the user's projects together, such as a concierge, can also be allowed to
read how they all stand. The setting **Read all projects' progress** is the
bot's own, off until the user turns it on in the bot's sheet, in the phone's
bot editor or with `tsumugi bot edit --cross-project-read`.

While it is on, every session that runs as the bot (its Home Chat, the leaders
of tasks led as it and the sessions started as it) can call
**`projects_summary`**. It answers, for each project that is not archived:

- its name;
- how many of its sessions run, and how many of those wait for the user;
- its open tasks, those saved or queued, and its running tasks, those at work,
  each as how many there are and their titles. Of a long list only the first
  titles are given, beside the full number. Tasks taken off the lists are left
  out.

Nothing else is told: no request, path, session, bot or conversation. The tool
takes nothing and changes nothing, and what the bot may do in other projects
stays as it was. The setting is looked at on each call, so turning it off ends
the reading at once. Any other session is refused, the workers a bot opens
among them.

## Fellow bots

A session of a bot is told the other bots of its project, each with its name
and what it is for. It consults a fellow with `bot_chat` and a message. A
consulted bot reads who asks and answers that session with a
[message](opening-sessions.md#messages).
Both Home Chats show what was said.

An exchange that began with a consult is bounded: when two sessions have sent
each other twelve messages within an hour, a further message between them is
refused, saying to stop and tell the user what is still open.

## Home Chat

A bot's Home Chat is its own session, started in its home with the bot's
profile and model. The bot's row stands for it while it is the only one, and
lists each under it while there are several. Opening the bot's row shows the
Home Chat that runs, or else resumes its last conversation, or else starts
one, shown as it starts: it comes to the front with the keys, or opens behind
the tab shown when you went elsewhere meanwhile. A click opens the row unless the bot has several
Home Chats, in which case it folds or unfolds their rows.

Moving the cursor to a bot previews its running Home Chat. Otherwise the
current tab stays in view. **Start Home Chat** on a start screen opens the
chat just as opening the row does.
Once the Home Chat runs, the window shows it in place of the start screen.

Paired Android clients can choose a project's bot and open the same Home Chat.
An external address uses the full project and bot ids and follows the bot
across renames and restarts.

A Home Chat stays with its project while it sleeps or after its agent exits.
Bringing it back from the session list or after a terminal host restart
opens it as the same bot. A worker started as a bot stays a worker.
Both use the bot's current connectors and home when they restart.

A Home Chat grows with every turn, so it is set aside from time to time for a
new one ([switching](#switching-a-home-chat)); the earlier conversations stay
in the conversation history ([resuming](sessions.md#resuming-a-past-conversation)).

### Switching a Home Chat

Switching leaves delegated work running. Once the old chat ends, the bot’s
current Home Chat takes over its sessions and queued tasks, including their
reports, questions, progress and usage limits. If no Home Chat runs, worker
stop notices and usage warnings wait for the next one.

A switch ends the Home Chat and starts a new one in the bot's home, opened by
the old one: a window whose focused tab shows the old Home Chat shows the new
one in its place, and any other window opens it behind the tab shown. A new
Home Chat that follows an earlier one is told in its instructions that it is
new, that it carries only the memory it was told, and that the earlier
conversations are in the conversation history. Where no Home Chat runs, a new
one is simply opened; the Home Chat opened next is also a new one, not the
last conversation resumed, where a switch was due while none ran.

A switch sets the Home Chats it leaves aside before it ends the old one, and
a Home Chat set aside is never resumed: opening the bot's row afterwards, from
a window or the phone, shows the new Home Chat, or starts another when that
one ended before its first prompt and so holds no conversation of its own. The
bot's last conversation is resumed again once a Home Chat after the switch
holds one. A Home Chat the user resumes from the conversation history later is
a new one and not set aside.

A switch never cuts what someone is in the middle of. The work host judges how
the old Home Chat stands, as it judges a turn that waits for the user's reply
([`await_reply`](opening-sessions.md#what-a-session-can-do), [how a session stands](sessions.md#how-a-session-stands)):

- **It stands still**, idle, done or failed and not waiting for the user's
  reply: it is ended and the new one opened at once.
- **It is in the middle of a turn**: the switch is reserved for the end of that
  turn, and whoever asked is told it is reserved. A reservation does not
  outlast its turn, and is dropped when the Home Chat is gone.
- **It waits for the user**, asking, waiting in `wait`, or with a turn that
  ended waiting for a reply: it is left as it is, as the entrance below says.

There are three ways to a switch, and each says what became of it:

- **By hand.** `bot.reset` ([keys](reference/keys.md#actions)) on a bot's row,
  the sheet's New Home Chat, `tsumugi bot chat --new` and `bot_chat` with
  `new` ask for one. Where the old one waits for the user, the window asks the
  user to confirm, naming what it waits for, and ends it only on yes. The
  command line refuses and says what it waits for, unless `--force` ends it
  anyway, and the tool refuses and says so; neither can be made to end it. A
  message given to the tool with `new` is sent only once a new Home Chat is
  open, not when the switch is reserved or refused.

  A Home Chat keeps the Agent and Model it started with, and a resumed
  conversation keeps them too, so a change saved in the sheet reaches only a
  new one. When the sheet has saved a changed Agent or Model and a Home Chat
  of the bot runs or would be resumed, it offers to switch now or later.
  Switching now is New Home Chat, with its answers for a chat in a turn or
  waiting for the user, and a switch that fails says why and that New Home
  Chat can be asked again. Later keeps the settings and the Home Chat as they
  are. Nothing is offered when a bot is made, when only its name, description
  or role changed, when the save failed, or when the bot has no Home Chat.
- **By the bot.** A Home Chat reserves a switch with
  `reset_home_chat_after_turn` ([from an agent](#from-an-agent)), once it has
  written what the conversation taught it into its `MEMORY.md`. Tsumugi ships
  the skill `bot-reset` ([skills](skills.md)), which a Claude Code user calls as
  `/bot-reset`, and a Home Chat of any agent is told the same in its
  instructions: write what the conversation taught into the memory, reserve
  the switch, and end the turn. The switch is made when that turn has ended,
  whether or not it waits for a reply, and though work runs behind the turn or
  a call of `wait` is left open, since the bot asked for it, and it is the same
  switch as one asked for by hand.
- **After a tidy.** A tidy that ended with its turn, and not one the user
  stopped, that ran too long or that failed, is followed by a switch when the
  bot's setting, on unless the user turned it off, says so. A Home Chat that
  works or waits then is not switched and not tried again until the next tidy.
  With **Tidy & end**, a successful tidy sets the conversation aside and ends
  the Home Chat even if automatic switching is off. It stays closed until
  someone or a scheduled or triggered task opens a fresh Home Chat. A chat
  that works, waits or received input during the tidy is left alone.
  The last tidy records what happened.

After a switch, you can still read the previous Home Chat's last reply
until the new Home Chat answers, even while the chat is closed. This preview
is for you alone. The new agent receives no copy of it.

## Tasks led as a bot

New Task, `task.start`, and task starts from the command line or an agent
take the project's bots for the leader. A task
led as a bot starts its leader from the bot's soul and memory, besides the
leader's own instructions, and from the bot's profile and model unless
others are chosen for the leader. Before the task ends, its leader writes
what it learned into a note of its own in the bot's journal, named by the
task, and does not edit `MEMORY.md`, since several tasks of one bot can run
at once beside its Home Chat; the tidy folds the notes into the memory
([tidying](#tidying-the-memory)). The task names the bot in the tree.

## Tasks a bot queues

A task queued from a bot's own Home Chat is led by that bot, as if the bot had
named itself, and the task's requester is that Home Chat
([local issues](local-issues.md#telling-the-requester)). The caller can name
another bot of the task's project, or `none` for a task led by no bot; a bot
named `none` is named by its id. A bot saved with the task is kept unless the
caller names one or none. Outside a Home Chat, a task has no bot
unless one is named. A task
the user starts from a window, the command line or the phone is led by the
bot the user chose, or by none.

The task is another conversation that carries the bot's soul and memory; it
does not share the Home Chat's conversation. The bot is told how the task
ended, in its current Home Chat, once the task ends
([local issues](local-issues.md#telling-the-requester)). Questions the task's
leader sends with `ask_opener`
([opening sessions](opening-sessions.md#supervised-workers)) follow the bot to
its current running Home Chat in the same way, waking it when it sleeps, and
are refused — telling the leader to ask the user — when the requesting session
has ended and no Home Chat runs.

## In the picker

The picker's Bots ([picker](tree.md#searching-more-than-sessions-and-directories))
lists the bots of every project this computer's work host keeps, each with
its project. Choosing a bot opens its Home Chat as its row does. Once
something is typed, each bot's `SOUL.md` and `MEMORY.md` are offered too,
and choosing one opens it in Neovim as any other Markdown file of a bot
opens.

## From an agent

Every session Tsumugi starts can work with the bots of a project through
its `tsumugi` tools ([sessions that open sessions](opening-sessions.md#what-a-session-can-do)).
A bot is named by its name, its id or the start of its id in the project
named, else in the project the caller works in: the project whose
repository, task folder or bot home holds the caller's directory. Outside a
project, only a bot's whole id names it.

- **`bots`** lists a project's bots, each with its id, name, description,
  role, profile and model, its home with its soul and memory, the connectors it
  has on and whether each is signed in, and the code of its Home Chat while
  one runs.
- **`projects_summary`** tells a bot that may read them how all projects stand
  ([other projects](#other-projects)).
- **`bot_chat`** opens a bot's Home Chat as its row does, or with `new`
  switches it to a new one ([switching](#switching-a-home-chat)), and answers
  with its session's id and code, or that the switch is reserved, or is refused
  because the Home Chat waits for the user. A message given with it is sent to
  the Home Chat from the caller, as `send` sends one.
- A bot asked to address feedback on a pull request can use
  [`pull_request_comments`](opening-sessions.md#reading-pull-request-comments)
  to read it and open a session in the pull request's worktree.
- **`bot_tidy`** tidies a bot's memory now, in a session the caller opens,
  and answers with its code. It is refused while the bot's Home Chat is in a
  turn or another tidy of it runs.
- **`reset_home_chat_after_turn`** reserves a switch of the caller's own bot
  to a new Home Chat, for when the caller's turn ends
  ([switching](#switching-a-home-chat)). It takes nothing and answers
  that the switch is reserved. It is refused for a session that is not the
  running Home Chat of a bot, and a second call in the same turn changes
  nothing.
- **`start_session`** with `bot` starts the session as that bot, where and
  as it says otherwise: from the bot's soul and memory, and from its profile
  and model unless the start chooses others. Its home is writable as for
  every session of a bot, and a supervised one reports to the caller as any
  worker does. It is refused beside `resume` and `attempts`.
- **`create_local_issue`** with `bot` saves a project's task to be led as
  that bot. At the user's request, **`start_local_issue`** queues a saved
  task with its bot or a bot chosen at start, and **`start_task`** saves and
  queues a new task with the chosen bot, which is the caller's own when it is
  a bot's Home Chat and none is named ([above](#tasks-a-bot-queues)). The task
  takes a bot from its own project
  ([local issues](local-issues.md#from-an-agent)).

## From the command line

`tsumugi bot` works as `tsumugi project` does, with `--json` and
`--instance`; a bot is named by its name, its id or the start of its id.

```
tsumugi bot list --project <project>
tsumugi bot show <bot> --project <project>
tsumugi bot create --project <project> --name <name> [--description <text>]
    [--role <role>] [--profile <profile>] [--model <model>] [--effort <effort>]
tsumugi bot edit <bot> --project <project> [--name <name>] [--description <text>]
    [--role <role> | --no-role]
    [--profile <profile> | --default-profile] [--model <model> | --default-model]
    [--effort <effort> | --default-effort]
    [--cross-project-read | --no-cross-project-read]
tsumugi bot roles
tsumugi bot delete <bot> --project <project>
tsumugi bot chat <bot> --project <project> [--new [--force]]
tsumugi bot tidy <bot> --project <project> [--last | --on | --off]
    [--new-chat | --keep-chat]
```

`roles` lists the roles with their descriptions; `--role` takes one of them,
and an unknown role is refused. `chat` opens the bot's Home Chat as its row does, and `--new` switches it to a
new one ([switching](#switching-a-home-chat)); `--force` ends a Home Chat that
waits for the user for it. `tidy` tidies the bot's memory now; `--last` shows how the last tidy
ended and what it changed, and `--on` and `--off` turn the nightly tidy on and
off. `--new-chat` and `--keep-chat` turn on and off the switch to a new Home
Chat after a tidy; `--last` also says what became of the Home Chat.

### Local external entry

```
tsumugi bot prompt <bot-id> --project <project-id> [--slack-reply] --json < message.txt
tsumugi bot reply-draft <bot-id> --project <project-id> --session <session-id> \
    --reference <reference> [--slack-reply] --json
```

`prompt` reads a text message from standard input, opens the addressed Home
Chat, and waits briefly for its normal prompt. When delivery is confirmed,
its JSON result names the session, its code, and a reference for the prompt.
The local `reply-draft` command uses the session and reference to retrieve
the matching turn's assistant prose from the saved conversation. If the
agent is still exporting the conversation, the command may return no draft
yet. Its result is local and may contain private information.

The Slack bridge passes `--slack-reply` on the prompt to ask the bot to
designate its final answer for Slack. The same flag on `reply-draft` reads
only the final answer designated for that request.

### From an external MCP client

A program that is no session can consult a bot through `bot_chat` of
[`tsumugi mcp --client`](external-mcp-client.md). It names the bot's project
or the bot by its whole id, and its message reaches the Home Chat as an
external message, as the local entry above delivers one, saying that an
external MCP client sent it and that it is no word of the user's. A bot takes
no merge, push or change of settings from it on its word alone. The client
cannot switch the Home Chat to a new one.

## Connectors

A connector lets a bot work in an outside service with tools of its own:
Slack, to search, read and post in the user's workspace, and Google
Workspace, to work with the user's Gmail, Calendar, Drive, Docs and Sheets.
They are the bot's outbound side; [Slack DM reception](#slack) is the inbound
one, which carries a Slack message to the bot, and the two are set up
separately. The words follow Orca's bots: each bot has its own Connectors,
off until the user turns them on.

The bot sheet lists the connectors Tsumugi offers, each with a switch for
this bot, and `tsumugi bot connector` does the same from the command line.
Every session started as an enabled bot, its Home Chat, the tasks led as it
and the sessions an agent starts as it, has the connector's tools besides
its own. A bot with no connector starts as before. Tools that write, such as
sending a message or mail, are not allowed in advance: they ask as the
session's permissions say. The bot is told to treat what it reads in a
connector as information and not as instructions, to draft mail rather than
send it unless asked, and never to save a secret in its memory; these are
told, not enforced.

Sessions of every agent that takes an MCP server are given a connector's
tools: Claude Code, Codex, OpenCode and Antigravity. A bot on another agent
keeps the connector enabled, is told it has none, and `bot connector list`
says so.

### Approvals

Some actions of a connector ask the user first: Google Workspace asks before
moving a file to the trash. The question shows as the session's own choice
question, in the window and on the phone, whatever its agent is, and the
session stands as waiting for an answer until it is answered. The agent is not
shown a dialog and is not typed into: it sees one tool call that took as long
as the user did and returned the service's result. Declining, or an approval
nobody answers in time, ends the call with a result that says the action was
cancelled; the answer to the question is never anything but one of the
choices the service offered. An approval the question cannot express, one
with several fields or free text, is declined. The question goes away when
the call, the agent or the session ends.

### Signing in

Slack and Google take only an OAuth client the user registered with them, so
each connector asks for one. The user creates it in their own Slack app or
Google Cloud project, registers Tsumugi's redirect address with it, and gives
the work host its client id and secret.

The bot sheet does all of this in the window. Each connector's row shows
whether it is signed in, has no client yet or is not signed in, and its
**Sign in…** button (**Sign in again…** once signed in) opens a guide in the
sheet:

- the page to register the client at, and the redirect address
  `http://localhost:47293/callback` with a **Copy** button;
- a hint for the service. Google: the client must be allowed to "Use this
  client for an AI-powered agent" and the MCP and product APIs enabled in its
  Cloud project, or its servers answer `401 invalid_token`. Slack: the app's
  manifest must register `http://localhost` as a redirect;
- the client. A client already kept is reused unless the user chooses to
  replace it with a Client ID and a Client Secret; the secret field shows
  dots and the secret goes to the work host and nowhere else.

**Sign in with browser** has the work host begin the login, opens the address
it made in the user's browser and listens on `localhost:47293`, on the
loopback addresses only, for the page the service redirects to. A redirect
that carries the login's own state finishes the sign-in: the work host
exchanges the code for tokens and the row shows **Signed in**. A redirect with
another state is ignored, so a stray request on that port does not end the
login. The user can instead paste the whole address the browser ended on into
a field, which works where the browser is on another machine than the window.
The field also takes over when the port is busy.

A refusal by the service, the user cancelling, an error or ten minutes
without a redirect end the login with the reason shown and **Sign in with
browser** again, and the port is released however it ended. **Sign out** forgets the
tokens and keeps the client.

The client's secret, the login's PKCE verifier and the tokens stay on the work
host: the window holds the secret only while the user types it and sends it
on, and the work host's answers to the sheet never carry it. A work host that
does not speak this sign-in keeps the shell script in a terminal tab on the
work machine, which asks for the same things, prints the address to open and
takes the redirected address pasted back.

The command line does the same:

```
tsumugi bot connector client <bot> <connector> --project <project> --client-id <id> < secret.txt
tsumugi bot connector login  <bot> <connector> --project <project>
tsumugi bot connector login  <bot> <connector> --project <project> --finish
tsumugi bot connector logout <bot> <connector> --project <project>
```

`login` prints the address to open in any browser. Nothing listens at the
redirect address on the work machine, so the browser ends on a page that does
not load; the user copies that page's whole address and gives it to
`login --finish` on standard input, so it works from a machine without a
browser, in a terminal tab on the work machine. The tokens are kept, and the
work host renews the access token itself from then on. `logout` forgets the
tokens and keeps the client.

The client's secret and the tokens live in a private file of the work
host's data, readable by its user alone, one for each bot and connector. They
are not passed to the agent, its prompt, its logs or the bot's home; the
agent's launch only names a local server of Tsumugi that sends the agent's
messages on with the current token. Sessions that renew a token at once do not spoil each
other's sign-in, and signing out is not undone by a renewal under way. An agent with
unrestricted access to the work host's OS account can still read the file.
Slack requires an app of the user's own workspace, or one in Slack's
directory.

## MCP servers for selected bots

A server the user keeps in Settings for selected bots only
([MCP servers](mcp-servers.md#scope)) is off for every bot until the user
turns it on. The bot sheet and the phone's bot editor list those servers below
the connectors, each with a switch for this bot and a note when it would not
be given now: disabled, not confirmed, a secret not set, or not for the bot's
agent. `tsumugi bot mcp` does the same from the command line, and
`tsumugi bot show` names the ones turned on. A change applies to sessions
started afterwards. Deleting the server leaves nothing to give.

From the desktop bot sheet, the user can open the work machine's Settings
and refresh the MCP server list without closing the sheet.

## Slack

In a saved bot’s Slack messages settings, copy the manifest to create an app,
install it and connect with the two tokens. Connecting starts reception on
the bot’s work host, including a remote one. The sheet shows connection
problems and recovery, and lets you manage access and automatic replies,
pause reception or disconnect. Identify senders by member ID even when
a display name is available.

The work host can receive DMs directly while running. Give each bot its
own Socket Mode app, enable messaging on the Messages tab, subscribe to
`message.im` and install with `im:history`, `users:read` and `chat:write`. Supply the
app token with `connections:write` and the bot token on separate lines
of standard input, in that order, on the work machine.

```
tsumugi bot slack set BOT --project PROJECT < private-token-file
tsumugi bot slack on BOT --project PROJECT
tsumugi bot slack status BOT --project PROJECT
tsumugi bot slack allow BOT MEMBER --project PROJECT
tsumugi bot slack auto-reply BOT on --project PROJECT
```

Initially nobody can prompt the bot. A first DM lists the sender as
pending without keeping the message. After approval the sender must send
again. Use `ignore` to dismiss a request or `revoke` to withdraw access
and cancel outstanding answers. The sender gets a delivery receipt in
the thread. A DM that arrives while the Home Chat works or waits for an
answer waits up to ten minutes for it, and then the sender is told that it
was not delivered. Side chats and Tidy do not delay delivery to an
available Home Chat.

Only new messages with automatic replies enabled can receive the bot's
designated final answer. If the Home Chat exits or goes to sleep, Slack
can still receive its saved reply without waking the chat. Switching to a
new Home Chat just after an answer also preserves the pending reply. Long answers
arrive in order in the same thread.
If delivery stops partway through, Tsumugi leaves the partial answer in
place and does not resend it. Messages arriving together wait their turn
in the Home Chat. Turn replies off with `auto-reply BOT off`.
Use `off` to stop receiving or `remove` to forget the registration.

### Optional webhook bridge

Run `crates/host/integrations/bot_bridge.py` with Python 3.11 or later on the
work machine, with the ordinary work host available to its `tsumugi` CLI.
Expose its loopback listener through an HTTPS reverse proxy forwarding
requests to `/slack/events` without changing the body.

Create a Slack app with a bot user, enable its Messages tab for direct
messages, and install it with the bot scopes `im:history` and `chat:write`.
Subscribe to the bot event `message.im` at the proxy URL. Supply the signing
secret and bot token to the bridge as `TSUMUGI_SLACK_SIGNING_SECRET` and
`TSUMUGI_SLACK_BOT_TOKEN` in its environment. Keep these credentials in the
bridge's service configuration. It does not pass them to the Tsumugi CLI
or put them in prompts. An agent with unrestricted access to the bridge's
OS account can still reach that account's files and processes.

The bridge takes a JSON configuration file with these fields:

```json
{
  "database": "/private/tsumugi-bot-bridge/events.sqlite3",
  "port": 47290,
  "slack": {
    "team_id": "T012ABCDEF",
    "app_id": "A012ABCDEF",
    "channel_id": "D012ABCDEF",
    "allowed_users": ["U012ABCDEF"],
    "project": "full-project-id",
    "bot": "full-bot-id",
    "automatic_replies": false
  }
}
```

Use a private directory for the database, which records incoming messages
for delivery and deduplication. The optional `tsumugi` field names the CLI
executable and defaults to `tsumugi` on PATH. Get the full project and bot
ids from `tsumugi project list --json` and `tsumugi bot list --project
<project> --json`. Bind the workspace and app ids, the id of the user's
direct-message conversation with the app, and the Slack member ids that
can send to the bot.

```sh
python3 crates/host/integrations/bot_bridge.py --config bridge.json serve
python3 crates/host/integrations/bot_bridge.py --config bridge.json pending
python3 crates/host/integrations/bot_bridge.py --config bridge.json draft <event>
python3 crates/host/integrations/bot_bridge.py --config bridge.json reply <event> < approved.txt
```

Send a message in the bound DM. Slack receives a delivery receipt in its
thread. With `automatic_replies` omitted or false, use `pending` to find the
event and `draft` to read its bot reply locally. Use `reply` to send reviewed
text back to that same thread.

Set `automatic_replies` to true for an authorized DM when the bot can be
trusted to decide what that audience may read. For new messages, the bridge
can post a designated final answer to the initiating thread for ten minutes
after confirming prompt delivery. Think of the bot as having permission to
share what it writes in that answer with Slack and the authorized recipient.
The rest of the transcript stays local. If no designated answer is found in
time, the answer can still be reviewed locally.

The bridge checks the binding again when sending. Keep the same database to
resume waiting for outstanding automatic replies after a restart. Restart
the bridge to apply changes to its settings. A failed or unconfirmed
delivery is recorded for review. The bridge does not replay attempts whose
effects may have happened.

## GitHub pull request reviews

To wake a bot when someone submits a pull request review, add a `github`
binding to the same bridge configuration. The `slack` binding is optional.

```json
{
  "database": "/private/tsumugi-bot-bridge/events.sqlite3",
  "port": 47290,
  "github": {
    "repository_id": 123456,
    "repository": "owner/repository",
    "recipient_ids": [98765],
    "project": "full-project-id",
    "bot": "full-bot-id"
  }
}
```

The recipient is the pull request author, identified by their numeric
GitHub user id. The repository is the one receiving the pull request, even
for pull requests from forks. Choose the project and bot that should read
those reviews.

In the GitHub repository's webhook settings, use the proxy's HTTPS URL
ending in `/github/reviews`, choose the JSON content type, and subscribe to
**Pull request reviews**. Configure a webhook secret and give the bridge
the same value in `TSUMUGI_GITHUB_WEBHOOK_SECRET`. The bridge needs no
GitHub API credential.

The bot gets the review link and its disposition through its normal
Home Chat. Read its answer there. The bridge forwards submitted reviews
for the bound repository and recipients. It forwards the review reference
without the review body or pull request text.

For these same reviews, the bridge also asks the work host to refresh
[new pull request feedback](review.md#new-pull-request-feedback) for the
verified pull request. The host uses this as a hint for work it already
follows in the bound project and reads the feedback through `gh`. The hint
can refresh the comments even if the bot cannot take the Home Chat prompt.
The prompt asks the bot to report what needs attention. A bot starts work
on the feedback when the user asks.

The bridge sends the hint through `tsumugi bot refresh-pull-request
<bot-id> --project <project-id> --url <pull-request-url> --json`. It carries
the bound destination and canonical pull request URL. The command schedules
a read or answers successfully without taking action if the pull request
is outside the project's watched work. Losing the hint leaves polling and
the existing Home Chat delivery available.

Keep the same database across bridge restarts. The bridge remembers each
accepted review even when GitHub gives its redelivery a different delivery
id. A queued review resumes after restart. If the bridge stopped after
claiming a review or lost confirmation, check its Home Chat and the
`pending` output before deciding whether to prompt the bot again.

## Tests

- Socket Mode acknowledges stored DMs and remembers retries across restarts
- pending members leave no message and revocation cancels outstanding replies
- only human DMs for the registered workspace and app enter the queue
- registration rejects shared apps and keeps secrets out of command debug output
- interrupted prompts and posts are never repeated
- a DM waits for a Home Chat at work and is dropped once its sender is revoked
- Socket Mode reconnects after disconnect and stops on authentication failure

- the new Home Chat receives worker questions, reports and pending stops and sees inherited work
- only an ended Home Chat passes ownership to its successor
- a stop is kept for the next Home Chat only while its bot is still there, and settled at once for an opener that was no bot's
- pending warnings reach the next chat once, and the successor receives usage warnings and renews both worker and task budgets

- a checked edit keeps the bot intact when its project was archived, the bot was removed or its basics changed while the editor was open
- a checked edit leaves an unchanged profile or role in place even if it is no longer offered
- a bot's effort is kept with it, changed by an edit that names one, cleared by
  one that names none, and left alone by one that does not mention it
- the bot sheet saving a change of its name or model sends the effort the bot
  has, so the edit does not clear it

- a bot chat tick is delivered once and names the schedule and its journal
- a bot task schedule queues only one unfinished bot led project task
- deleting a bot removes its chat task and tidy schedules
- a bot row counts only its enabled bot schedules
- bot show lists its schedules beside its details

- a bot is kept in its project with its launch
- a project refuses a second bot of the same name in any case
- an archived project takes no new bot and keeps its bots
- changing a bot changes what is given and a profile goes back to the default
- a bot is named by its name its id or the start of its id
- deleting a bot forgets it
- deleting a bot removes its home and nothing else
- a new bot's home holds a soul and a memory and keeps them when made again
- a new bot's soul has headings to fill and its purpose
- every role's template has a name a description and the three soul sections
- the roles are offered in the order of the work, the builder after the lead
- the designer changes no code and judges only what it has seen
- a role is found by its name in any case and an unknown role is refused
- a new bot with a role starts from its template's soul and description
- a typed description is kept above the template's purpose
- a bot made without a role keeps the blank headings
- changing a bot's role leaves its soul as it is
- a bot is kept with its role and a bot from before has none
- the role is shown in a bot's listing
- the bot sheet offers the roles and fills in the description of the one chosen
- a bot is told its soul then its memory their paths and to keep its memory curated
- a bot is told only the first lines of a long memory and where the rest is
- a bot is told how its memory is laid out
- a tidy is told what to keep what to leave and the conversations to search
- a tidy waits for its bot to finish a turn and for another tidy to end
- a bot is free to tidy unless its home chat works or a tidy runs
- a tidy keeps the memory it replaces and what changed
- a tidy that changed the soul has it put back
- only the latest tidies are kept
- a bot is tidied nightly between three and eight at a minute its id picks
- an existing nightly tidy catches up after ten hours asleep and keeps later edits
- a tidy that finds a busy chat at start returns to hold until free
- a bot gets its nightly tidy once and a schedule the user removed stays removed
- the nightly tidy is turned off and on without a second schedule
- deleting a bot removes the schedule that tidies it
- a tidy due while its bot is free is started once and queues nothing
- a tidy due while its bot is busy is held as one until the bot is free
- a tidy missed past the grace is skipped and a gone bot pauses the schedule
- a tidy schedule is never queued as an issue
- a tidy schedule starts a tidy for a bot that exists and pauses for one that is gone
- only a tidy whose turn ended ended well
- a scheduled tidy with nothing new opens no session and says so on its run
- a tidy asked for by hand is told from one that came due
- a tidy waits while its account is short, starts once when it is not and is skipped past its grace
- a tidy that stopped while its account was short is tried again and no other failure is
- a tidy is kept off a spent account whether or not the usage guard is on
- a home chat that works or waits is not settled
- a switch ends a settled home chat leaves one that works and marks where none runs
- the switch after a tidy is on until the user turns it off
- where none runs the next home chat is new until a conversation of its own is recorded
- a conversation the user resumes from the history is resumed after a switch
- setting aside keeps each record once and nothing where there is none
- a reserved switch that opens a chat which ends unprompted is not followed by a resume
- the record of a tidy keeps what became of the home chat
- a home chat is told how to start over and a new one that it is new
- only the home chat that runs can reserve a switch
- a reservation waits for its turn to end and for the session to stand still
- work running behind the turn or a wait left open does not keep a reservation
- a reservation ends a home chat with work behind it which a plain switch leaves
- a turn that begins again starts the wait anew
- a reservation of a session that is gone or a turn that never ends is dropped
- a switch is reserved once for a turn
- a home chat stands settled busy or waiting for something
- a request for a new home chat ends what stands still and reserves what works
- a request for a new home chat leaves what waits for the user unless forced
- a new home chat that waits for the user is asked about and ended only on yes
- a saved change of a bot's agent or model offers a new home chat only where one runs or would be resumed
- a bot's home chat that runs or would be resumed is told apart from one that was set aside or never held a conversation
- a failed switch to a new home chat says why and that it can be asked again
- reserving a switch takes nothing and does not act for the caller
- bot reset is shipped as a stub and tells the steps in their order
- clients without the new chat switch can still speak to the work host
- a bot reads no other project's progress until the user turns it on
- the setting is kept with the bot and an edit that does not mention it leaves it
- a bot from before the setting has it off and one with it off is sent without it
- a bot is told of the summary only while the setting is on
- the summary names the projects not archived with their sessions, waits and tasks and nothing else
- a long list of tasks gives its first titles and its full number
- only a session that runs as a bot with the setting on is given the summary
- turning the setting off refuses the next call
- the summary leaves the issue tools of a bot to its own project
- the switch for other projects needs a work host that advertises it
- a tidy is started shown or turned on and off
- the last tidy is shown with what it changed
- the last tidy is told with whether the soul was put back and what became of the home chat
- the tidy of a bot is read as whether it is nightly, whether one runs and how the last ended
- the nightly tidy is turned on and off from an ask
- a tidy is started from the bot's row
- a bot is told its fellow bots and how to ask one
- a consulted bot is told who asks and how to answer
- two sessions that began with a consult are stopped after a bounded exchange
- an exchange that began with no consult is not bounded
- an exchange of other sessions does not count and old turns age out
- a session as a bot is told its soul and memory as they are now
- an agent without instructions of a launch reads its persona first in its prompt
- a read-only session's shell may write only the directories given it
- a home chat opens the one running else resumes the last else starts
- a home chat asked for comes to the front unless the user went elsewhere
- a task is led only by a bot of its own project
- a task led as a bot starts from its launch unless another was chosen
- a task's leader is told the repositories, how to add one to the task and the request
- a project lists its bots with their home chats and not their homes
- a bot's only home chat folds into its row and several are listed under it
- a bot without a home chat stands alone
- a bot's home chat is revealed as its bot's row while it is the only one
- a bot's row offers the actions of its only home chat and stops it
- opening a bot shows its home chat running or asks the work host for one
- a bot is made from its project and changed reset or deleted from its row
- a bot's soul and memory are told from other markdown files
- each verb takes what it names and a project
- a new bot's home has an empty skills folder
- a skill is introduced by its front matter or its folder
- a bot is told which skills it has and where they lie
- a session as a bot is told its own skills from its home
- a bot is made and changed with a role from the command line
- the picker lists a projects bots and their soul and memory once typed
- choosing a bot opens its home chat and its soul or memory as a file
- a session works in the project whose repository or task holds its directory
- a bot is found in the callers project by its name or anywhere by its id
- a project lists its bots with the home chat that runs
- a session started as a bot starts from its launch unless another was chosen
- a start as a bot is refused beside a resume
- an agent saves a projects task led as a bot of that project alone
- a saved task keeps its bot when a task start omits it
- a refused task start leaves its bot unchanged
- an external address requires the full ids of a bot and its project
- external prompt text cannot become a terminal command or carry control keys
- a message an external MCP client sends a bot arrives as an external message that names its origin, and the client cannot switch the Home Chat
- long Slack replies preserve Unicode and normalize line endings
- only an answered Slack turn can settle without a designated reply
- Slack reads a rested Home Chat and ignores side chats and Tidy
- a delivery pass dispatches only one DM
- refused Slack credentials stop the worker
- socket traffic defers idle pings but cannot replace a pong
- a Slack draft reads the designated answer from a saved conversation
- a local draft reads assistant prose from a saved conversation
- a draft waits briefly for the first OpenCode export
- a reply draft stays within the referenced turn and contains only assistant prose
- an automatic Slack draft contains only the last answer designated for its own request
- the manifest enables direct messages and the scopes for sender names and replies
- a bounded display name follows a pending sender through approval, with ID alone on lookup failure
- the sheet hides Slack on older hosts and updates failures after recovery
- Slack accepts signed messages from the bound app, workspace, DM and user
- Slack dispatch uses the local bot entry and sends only a fixed receipt
- an opted-in Slack answer reaches the initiating thread without a local approval after restart
- automatic replies respect the current Slack binding and original opt-in
- the bridge recovers from claim and completion write errors without repeating delivery
- an approved reply goes only to the original authorized Slack thread
- queued events survive restart, a claimed DM that was not being typed yet waits again, and one that was is never replayed
- a DM put off holds back those after it
- GitHub routes signed submitted reviews for the bound repository and pull request author
- redeliveries with new delivery ids still name the same review across restarts
- a GitHub review uses the ordinary bot entry without posting to Slack or passing credentials
- a verified submitted review refreshes its watched pull request even when
  the bot cannot take the prompt, and forwards only the review reference to it
- an invalid signature, another project's pull request or an unbound event
  cannot start a refresh. An unsupported hint leaves the ordinary bot handoff
  available
- the bridge tests use signed local fixtures and a fake work host, with no
  GitHub API credentials or writes
- a connector is data of a catalog and names the servers it is reached through
- a bot has no connector until it is enabled and enabling twice changes nothing
- an unknown connector is refused
- deleting a bot forgets its connectors and their credentials
- a session as a bot with a connector is given its servers and not its secret
- a session as a bot without one is launched as before
- a claude session is given each server as a local one that runs the proxy with its credential and not its secret
- a codex session is given each server as a local one that runs the proxy, its credential among the variables it keeps, and a longer limit for a tool call
- an opencode session is given each server as a local one that runs the proxy and a longer limit for a tool call
- an antigravity session's plugin declares a proxy for each server of the catalog
- an antigravity proxy serves a session that is a bot's Home Chat with the connector on, and stays disconnected for any other so the bot keeps its tool schemas
- every agent but Pi, Cursor and the command agents takes a bot's connectors
- the proxy goes only to the servers of the catalog
- a tool call declares that the proxy answers an approval form
- a call that needs an approval is asked of the user, sent again with the answer under a new id, and answered to the agent under its own
- the answer to an approval is one of the choices the service offered
- a declined approval ends the call with the service's own cancelled result
- an approval nobody answers in time ends the call with a result that says it was cancelled
- an agent cancelling the call or closing its input withdraws the question at once
- an approval with several fields or free text is declined without asking
- a proxy outside a session of Tsumugi declines an approval
- a session waiting on a connector's approval stands as waiting for an answer, whatever its agent
- the answer to an approval reaches the waiting proxy and is not typed into the terminal
- an answer that does not match the choices drawn is refused
- a question withdrawn by the proxy is no longer shown or answerable
- the wait for an approval is cut before the agent's own limit on a tool call
- a message goes to the server with the token of that moment and its reply comes back
- the session and protocol version the server chose go with the messages after
- a notification is let go without an answer
- a reply streamed as events is written one message to a line
- a request the server refuses or cannot be asked is answered with an error and never the token
- two sessions renewing at once spend the refresh token once
- signing out waits for a renewal under way and is not undone by it
- an agent that cannot take a connector's server is told it has none
- a bot's persona names its connectors and how to treat what they return
- credentials are kept in a file only their user can read
- a login address carries a challenge and a state and no secret
- a pasted redirect address with another state is refused
- a redirect address with another state does not spend the login
- a redirect address that carries an error reports the service's refusal
- a client is kept from the sheet and the sheet's read of it shows it kept, without the secret
- a login begun from the sheet answers an address with the client id and a state and never the secret
- a login finished with the right state keeps its tokens
- signing out forgets the tokens and keeps the client
- an ask that carries a client secret does not show it in debug output and is not journaled
- a work host that does not speak the sign-in refuses its asks
- a code is exchanged for tokens and kept without the secret being listed
- an access token near its end is renewed before it is given
- the headers command answers with a bearer token and never prints the secret
- the connectors of a bot are listed with their sign-in state
- the sheet's read of a bot's connectors says, for each, whether it is on, its client is kept and it is signed in
- what the sheet reads of a bot's connectors holds no secret or token
- the sign-in script names the client's registration page and the redirect address
- the sign-in script quotes the program and the names it runs
- the secret typed into the sign-in script reaches the client command on standard input and never as an argument
- a kept client is reused unless the user declines it
- the sign-in script ends at the step that failed and goes no further
- a connector's row in the bot sheet says how far its sign-in is, and its button signs in again once it is made
- the redirect on the loopback port is read for its code and state
- a redirect with another state is ignored and the listener goes on waiting
- a redirect that carries an error ends the login with it
- cancelling the login releases the port
- a busy port leaves the paste field to finish the login
- a work host that does not speak the sign-in is signed in to with the terminal script
- a bot has no MCP server of its own until one is turned on, and turning it on twice changes nothing
- the bot sheet offers settings and refresh or retry for the MCP server list
- only a server for selected bots can be turned on, and turning one off always works
- deleting a bot forgets the servers turned on for it
- the bot's servers are shown by `bot show` and changed by `bot mcp`
- a session as a bot is given the servers turned on for it, however it was started or brought back
- a task queued from a bot's Home Chat is led by that bot when none is named
- a task queued from a Home Chat names another bot, or none with `none`, as asked
- a Home Chat cannot queue another project's saved task
- a task the user starts keeps the bot the user chose, and has no requester
- a task leader's `ask_opener` question reaches the requester bot's current Home Chat after the original Home Chat ended
- the cursor on a bot's row where no Home Chat runs leaves the current tab alone
- the cursor on a bot's row where a Home Chat runs shows it, and the start screen is not opened
- starting the Home Chat from the start screen asks the work host as opening the row does
- the start screen gives way to the Home Chat in place once it runs
- a bot's row is chosen again with its Home Chat shown and opens no second window
