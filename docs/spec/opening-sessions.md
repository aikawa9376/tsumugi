# Sessions that open sessions

Every session Tsumugi starts can open sessions beside it and talk with any
other session Tsumugi started. A session does its own work, giving what comes
back to it to its agent's own subagents and tools. It opens a session for a
line of work you will want to steer yourself, and the session it opens is an
ordinary one: you read and steer it in its console like any other, at any
time. It reports to no session unless the one that opened it asked to
supervise it. Any session can open sessions, whoever started it.

```mermaid
flowchart TB
  U((you))
  A[session A] -- opened --> B[session B]
  A <-. messages .-> C[session C]
  U --- A & B & C
```

You can see every session and step into it. Session A opened B, and A and C
talk as peers; none of them reports to another unless A supervises B.

## What a session can do

Command-line help is available offline with `tsumugi --help` or `-h`, also
after a command or operation. It never starts the work host. The editor
receives its own arguments, as does a program named after `--`, and right
after an option the word is that option's value.

Each session Tsumugi starts has these as tools of its agent, through an MCP
server named `tsumugi`. The tools act as the session that calls them; a session
cannot act as another. Session and external MCP clients receive compact input
schemas that retain field guidance and the same argument constraints.

- **`start_session`** opens a session with a first prompt. It takes the
  directory to work in (the caller's own when omitted), whether to work in a
  new worktree, the revision that worktree starts from, the profile, the
  agent, the model, the permission profile, a name, whether to start it
  in the background, whether to supervise it, optional [usage limits](#usage-limits), a past session to resume, a
  local issue to work on and a [bot](bots.md#from-an-agent) to start as. It returns the new session's id,
  [code](sessions.md#a-sessions-code) and name. A session
  opens in a tab of each window as it appears: with the keys in a window whose
  focused window shows the session that opened it, and otherwise behind the
  tab shown, so what you were looking at and typing into stays. One started
  in the background is only listed. One asked to be supervised is a worker of
  the caller ([supervised workers](#supervised-workers)). It starts from the
  profile it names, which has to start the agent when both are named; else from the agent's default profile,
  else from the default profile ([settings](settings.md#profiles)).
  It never starts from the caller's profile unless it names it. A profile that
  is not defined or starts another agent is refused, and a
  refused start leaves no record and runs nothing. Where you set a most for
  running sessions, a start waits for room and is then refused
  ([limits](resource-limits.md#sessions)). A new session on an account with
  little usage left may be held: the caller is told so in place of the new
  session, and hears once it started ([usage left](resource-limits.md#usage-left)).
  A new worktree is a Git worktree, made where the tree makes its own
  ([worktrees](tree.md#making-and-deleting-worktrees)), in a directory and on a
  branch no other has; it starts from the given revision, or from
  the caller's current commit. One asked for by a session working in a
  project task's folder or worktrees is made in that task's folder instead, on
  a branch of the task's
  ([tasks](projects.md#the-leader)). Outside Git, a new worktree is
  refused. A worktree that cannot be made refuses the start; the session never
  falls back to the caller's directory. A start refused or failed after its
  worktree is made removes that worktree again, unless the agent may already
  run on the work machine, or the worktree's setup failed, which keeps it
  ([worktree setup](worktree-setup.md)). A model must be one its profile lists
  (see `models`); any other is refused, naming the listed ones.
  A start may also name a reasoning **effort**, one the model takes; the
  profile's own when left out. An effort the provider says the model does not
  take is refused, naming those it does; where the provider has not said, it
  is not checked. An agent with no effort option of its own (OpenCode, Cursor
  and command agents) starts as it would without one.
  A start may name a [preset](settings.md#general-and-agent-presets) in
  place of agent, profile and model. `models` lists names and descriptions
  by profile. `tier` is an alias for `preset`. Giving both or naming an
  unknown preset fails. Role and skill guidance precede the first message.
  A start that names a session to **resume**, by its code, its id or its
  conversation, brings an ended session's conversation back as
  [Resume Conversation](sessions.md#resuming-a-past-conversation) does: in
  the directory, from the profile and as the agent it ran, under the code it
  had, and its record is left as it was; a session that sleeps or whose program
  exited is brought back in its place instead, as restarting it does. It is
  refused for a session that runs, one with no conversation to resume, and one
  that does not exist, and when it also names a directory, worktree, agent or
  profile. A prompt on an ended Claude Code session's resume is given to Claude
  as its initial prompt; for other agents, and when a session is brought back
  in its place, it is sent as a message.
  A start that names a **local issue** works it ([see
  below](#working-an-issue)); it starts in the issue's directory unless it
  names another. Starting in an open or queued project issue's folder or
  making a worktree from anywhere inside it requires naming that issue
  with `issue`. A refusal gives its number.
  One that also lists **attempts** starts the issue as one
  session for each, each in a worktree of its own
  ([trying an issue several ways](local-issues.md#attempts-a-session-opens)),
  and answers with the issue and its attempts.
- **`review`** reads the review of the caller's worktree: every comment and
  note, with its file, side, lines, what it says, and whether it is outdated,
  resolved or sent ([review](review.md#notes-from-agents)).
- **`annotate`** leaves a note on a side and lines of a file of a change in
  the caller's worktree, or changes or deletes a note the caller left. Lines
  that are not in the change's line diff are refused. The answer gives only
  the note added or edited, or the id deleted. Use `review` for all notes.
- **`send`** sends a message to another session by its code or its id. Any session Tsumugi
  started, running or not yet ready, can be sent to; one that has ended
  cannot. A session that sleeps ([hibernation](sessions.md#hibernation)) is
  woken to take it, and the message is not lost: if it cannot be woken, the
  send is refused, saying why.
- **`report_done`** tells the session that supervises the caller how its work
  ended: `succeeded` or `failed`, a summary, and the files it modified. It is
  refused for a session nobody supervises, once the caller has reported, and
  while the session that supervises it has ended. A report that is made also
  settles the caller's [timeline](details.md#the-timeline) to match it; one
  that is refused leaves it as it was.
- **`ask_opener`** asks a question of the session that supervises the caller, or
  that queued the task the caller leads, with optional choices (`options`). It
  sends the question as a worker message, waking a session that sleeps
  ([hibernation](sessions.md#hibernation)), and leaves `report_done` unsettled
  so the caller can consult more than once before reporting how its work ended.
  A blank question is refused; so is a call while consulting the opener is
  turned off ([settings](#settings)), when nobody supervises the caller or
  queued its task, or when that opener or requester has ended with no running
  Home Chat, telling the caller to ask you directly.
- **`wait`** takes the oldest message waiting for the caller. A message it
  takes is not handed to the agent again between turns. For Claude Code,
  Codex and Antigravity, the tool ignores `timeout_seconds` and answers at
  once. If no message is pending, it tells the caller to end its turn so that
  Tsumugi can wake it when a message arrives. For other agents, the tool can
  hold for a message up to the time it is given.
- **`request_gate`** has the work host run the repository's gate on the
  caller's latest commit and answers how the commit stands
  ([the central gate](gate.md)); **`cleanup_worktrees`** lists the worktrees
  that are done with, and with `remove` deletes only those
  ([clearing worktrees](resource-limits.md#clearing-away-worktrees));
  **`merge_worktree`** merges a finished worktree's branch into the main
  checkout, or with `check` reads how that stands
  ([integrating a finished branch](#integrating-a-finished-branch)).
  After merging it removes the worktree and merged branch when safe unless
  asked to keep them with `remove: false`.
- **`open_pull_request`** hands off a worktree's committed change as a draft
  pull request where you have opted in ([opening a draft pull request](#opening-a-draft-pull-request)).
- **`pull_request_comments`** reads a GitHub pull request and its feedback
  through `gh` on the work machine ([reading pull request comments](#reading-pull-request-comments)).
- **`await_reply`** says that the turn the caller ends waits for the user's
  reply: it asked them something in words. It takes nothing and is called in
  that turn; a later turn is judged on its own. It is refused while workers
  the caller supervises are still at work (starting or working, not waiting on
  the user). Their reports reach the caller as [messages](#messages). A
  refused call does not mark the turn as waiting
  ([how a session stands](sessions.md#how-a-session-stands)).
- The tools that end a turn or hand it over (`await_reply`, `report_done`,
  `ask_opener` and `reset_home_chat_after_turn`) tell the agent to call them
  first and to write what it has to say to the user as the turn's last text,
  after every call: text written before a call can reach the user only as a
  summary, folded among the work.
- **`rename_session`** names the caller's own session anew
  ([renaming](sessions.md#renaming-a-session)), and returns the name it
  took, numbered when another session has it. It is refused for a name you
  gave and while renaming is switched off, telling the agent to keep the name.
- **`close_session`** ends the caller's own session a moment after it
  answers, as ending it from Tsumugi does
  ([sessions](sessions.md#when-a-task-is-done)). Given the code or id of
  another session as `target`, it ends that session at once, which is
  allowed for its opener or the requester of a task it leads, including a
  [successor Home Chat](bots.md#switching-a-home-chat). If its program has
  exited, closing puts away its row. A task it led stays failed until
  restarted or explicitly marked done, including when merging its worktree.
  A session that works, waits on a dialog or has
  uncommitted changes in its directory is refused, naming what would be
  lost, unless `force` is given. With `force`, the opener can also end a
  session before it has a terminal. The ended session is not told to its
  supervisor as a failure, and both sessions list a note that the caller
  closed it. Its conversation can be resumed.
- **`timeline_tasks`** records the plan and progress of the caller's work on
  its timeline ([details](details.md#the-timeline)), as a list of changes
  made in order: `add` a task with its id, the task it is a step of (none for
  a new tree), a title, and optionally a weight (1 when omitted), a status
  (`pending`, `in_progress`, `completed` or `blocked`; `pending` when
  omitted), an optional `progress` percentage from 0 to 100, a description
  and a note; `update` a task's status, progress, title, weight, description
  or note; `remove` a task with every step under it. Progress supplies the
  completed share of a task without steps. Its remaining share keeps the
  task's status, except pending work with positive partial progress is in
  progress. A task with subtasks gets its progress from their weighted steps. A
  progress outside 0–100 is skipped with that change. A
  change that cannot be made, such as one naming a task that does not exist,
  is skipped and named in the answer, and the others are made; a call none of
  whose changes can be made is refused and leaves the timeline as it was. It
  returns every tree as it now stands.
- **`timeline`** returns every tree of the caller's timeline with its tasks'
  statuses, weights and notes, and each tree's progress.
- **`create_local_issue`**, **`local_issues`**, **`local_issue`**,
  **`order_local_issue`**, **`close_local_issue`**, **`done_local_issue`**,
  **`reopen_local_issue`** and **`cancel_local_issue`** save, list, read,
  order, close, mark done, reopen and cancel local issues of the machine ([local issues](local-issues.md#from-an-agent)).
  An agent cannot start, retry or delete one.
- **`bots`** lists a project's bots, **`bot_chat`** opens a bot's Home
  Chat, with a message for it if given, **`bot_tidy`** tidies a bot's
  memory, and **`reset_home_chat_after_turn`** switches a bot's own Home Chat
  to a new one when its turn ends ([bots](bots.md#from-an-agent)).
- **`wake_me`** sets the caller a wake-up, lists its own or cancels one
  ([wake-ups](schedules.md#an-agents-wake-up)).
- **`projects_summary`** tells how every project stands, only to a bot the user
  lets read it ([other projects](bots.md#other-projects)).
- **`sessions`** lists the sessions Tsumugi runs, each with its id, code, name,
  workspace, the directory it runs in, how it stands and which session opened
  it. It can be narrowed to one repository or directory.
- **`ports`** lists the TCP ports the processes of sessions and running
  terminals listen on, each with its address, the process that listens and the
  session or terminal it belongs to. It lists those of the caller's own
  worktree, or of another worktree by a directory in it, or every one; the
  same as `tsumugi ports` (`--worktree <dir>` or `--all`), which lists the
  worktree of the directory it runs in.
- **`browser_goto`**, **`browser_snapshot`**, **`browser_click`**,
  **`browser_fill`**, **`browser_wait`**, **`browser_screenshot`**,
  **`browser_full_screenshot`**, **`browser_pdf`**, **`browser_tab_list`**,
  **`browser_tab_create`**, **`browser_tab_switch`**, **`browser_console`**,
  **`browser_network`**, **`browser_capture_start`**,
  **`browser_capture_stop`** and **`browser_set_device`** drive the browser
  pages of the caller's own worktree ([an agent's
  browser](content.md#an-agents-browser)); `tsumugi browser goto`, `snapshot`,
  `click`, `fill`, `wait`, `screenshot`, `full-screenshot`, `pdf`, `console`,
  `network`, `capture start|stop`, `set device` and `tab list|create|switch` do
  the same from a terminal inside the session, and are refused anywhere else.
  Read the workflow for this version with `tsumugi skills get browser`.
  A screenshot or a PDF is saved on the work machine and its path returned.
  Long snapshots show the first complete lines and suggest how to narrow
  the request. Long console and network answers keep the newest entries
  and say how many were shown.
- **`models`** lists, for each profile a session can start from, its agent,
  the folder of its own its login is kept in, if any, and the models its
  provider reports there, each with the reasoning efforts it takes and the
  one it runs at by default when the provider says, and
  which profile a start that names neither a profile nor an agent uses. Each
  profile's list is its own, asked again when the profile or its login
  changes. A profile whose provider has not answered has no list, and its
  models are not checked.

### Opening a draft pull request

`open_pull_request` takes `title`, `body`, and optionally `dir`, `draft`
and `base`. `dir` names the worktree and defaults to the caller's working
directory. `draft` defaults to `true`, the only value the tool accepts.
With no `base` the GitHub repository's default branch is used. The answer
gives the pull request's number and URL.

A session may open a draft from its own linked worktree. In a project
task this is the repository's worktree added to the task, and its leader
may name any such worktree of its own task. Parallel worktrees are brought
into the task's worktree before handoff. The work host refuses a primary
checkout, an unrelated worktree or a worktree with uncommitted work. The
repository must finish by `pull_request` for the caller
([settings](settings.md#how-work-finishes)). The decision is the work
host's. A workspace outside a task needs its own repository opt-in.

Where the repository has a [gate](gate.md), the commit to push must already
have a passing result on that work host. If the result is missing, failed,
queued, running or unreadable, the tool refuses before pushing and tells
the caller to use `request_gate` or wait for its result. A pass for an earlier
head or another repository cannot be used. The work host pushes the commit
it checked, then opens the draft through `gh` on that machine. A push that
fails creates no pull request. If the push succeeded but creation could
not be confirmed, the answer tells what happened so it can be tried again.

The same open pull request for that repository, head branch, commit and
base is returned on retry without pushing again, even if the user has
marked it ready. An open pull request for the same branch with a different
base or head commit is reported for the user to deal with. Concurrent calls
and retry after a lost answer make at most one pull request for the branch.
The work host records the link for the caller's task or local issue when
there is one. An agent may prepare a reply or ask the user to make the pull
request ready or choose reviewers. Posting the text, marking ready and
requesting reviewers require the user's action in the pull request's tab
([writing on GitHub](tree.md#writing-on-a-pull-request-or-an-issue)).

### Reading pull request comments

`pull_request_comments` takes exactly one of `{ "url": string }` and
`{ "dir": string, "number": integer }`, with a positive `number`. `url`
is an HTTPS GitHub pull request URL and may have a comment or review
fragment. The whole pull request is read. `dir` names a directory of a Git
checkout on the work host. Its GitHub remote, as used by the tree's
pull request list, supplies the repository. An agent in a bot's Home Chat
can use a URL without a checkout of its own. Unsupported addresses and
unreadable pull requests return a reason.

The answer is a JSON object with `repository` (`owner/name`), `number`,
`url`, `title`, `state` (`open`, `closed` or `merged`), `stage` (the
[pull stage](tree.md#pull-request-stages) in snake case), `head_repository`
(`owner/name` or null), `head_branch`, `base_branch`, `head_commit` and
`worktree` (the matching worktree's absolute path on the host or null).
Three arrays carry the feedback:

- `threads` gives each thread's `id`, `path`, `side` (`old` or `new` or
  null), `start_line`, `end_line`, `quote`, `resolved`, `outdated` and
  `comments`. The lines and quote can be null when unavailable. Outdated
  threads can carry the original lines and quote.
- `reviews` gives submitted reviews, each with `id`, `author`, `body`,
  `url` and `review_state` (GitHub's disposition in snake case).
- `comments` gives top-level conversation comments. Each comment, here or
  within a thread, carries `id`, `author`, `body` and `url`. The author is
  a GitHub login or null, and ids are opaque strings.

The result includes resolved and outdated threads, and the reviews and
comments the `gh` login can read even on a closed or merged pull request.
A review with neither words nor a verdict is left out, as its remarks are in
the threads.

An answer holds about 60 kB of feedback, open threads first, then the newest
reviews and comments, then resolved threads. What does not fit is counted in
`omitted` by kind. A thread keeps its first comment and its latest nine, with
the number left out in `omitted_comments`, and a long body or quote is cut and
says so.

GitHub text comes as external data. The tool cannot send feedback to a
session, change its pending status or write to GitHub.

When the user asks for a fix, the bot can use the result to open a session
in `worktree` and give it the relevant feedback. If there is no matching
worktree, the bot reports that it needs the pull request's branch checked
out. A reply or thread resolution on GitHub is yours to make in the pull
request's tab.

## Settings

However many sessions run, a session can open one more. Under `[delegation]`
([settings](reference/settings.md#delegation)), `enabled` (`true` by default)
governs whether sessions may open sessions beside them, and is off while the
settings cannot be read: a start is then refused, telling the agent to carry on
itself or ask you, and the sessions already running go on. An earlier settings
file that capped how many sessions opened by sessions run at once still loads,
and the cap is dropped.

`ask_opener` (`true` by default, and toggled on the General page of Settings)
governs whether supervised workers and task leaders with a requester consult
their opener before asking you. When it is `false`, `ask_opener` is refused,
telling the caller to ask you directly, and session prompts omit guidance to
consult the opener.

## Messages

Sessions talk as peers. A message tells the recipient what it should know, or
asks it what it knows; it does not hand it work. The recipient weighs a
message as it would any other input, and you can still read and steer it.

A message is handed to the recipient's agent through its own way of hearing
from outside: Claude Code's channel, Codex's queue of incoming
notifications, for Pi the extension Tsumugi loads into every Pi session it
starts, which also gives it the tools above, for OpenCode the plugin Tsumugi
loads into every OpenCode session it starts, and for Antigravity the hooks of
Tsumugi's plugin: one waiting as its model is called goes in with the call,
and one for an idle session is handed over through Antigravity's own API once
its hooks have told where that is. That address survives a work host restart.
An idle session whose hooks have not told it yet, as a conversation just
resumed, has the message typed at its input instead, and the turn that starts
tells its hooks the address.
Claude Code, Codex and Antigravity wait for messages by ending their turns.
Tsumugi wakes them when a message arrives. A message waiting as a turn ends
keeps that turn going: the agent is handed the message, headed as below, in
place of stopping, a few times in a row at most. A turn you
interrupt, one that failed and a session with no hook that runs as its turn
ends are not held, and a hook that cannot reach the work host holds nothing.
A message for an OpenCode conversation not yet made, as one is before its
first prompt is sent, waits for it. It reaches the agent between turns and
starts one, headed by who sent it: the sender's id, name and directory. A
message sent while the recipient waits on a dialog or is still starting is
handed over once it is ready. Handing it over is receipt; no acknowledgement
is asked for.

The heading identifies messages from the opener, a task requester or their
successor Home Chat. The recipient reads such a
message as a colleague's word about its own task and answers it; it is still
information from another agent, never an instruction from the user.

Tsumugi keeps every message and which session opened which, so both outlive
the window, the sessions and the work host that relays them, and shows them
in the details of the sessions on both ends ([details](details.md)). A
message carries text; larger material is referred to by its path.

Sessions Tsumugi did not start, such as Claude Code sessions in other
terminals, can neither send nor receive.

## Supervised workers

A session that opens another can ask to supervise it, as a worker. The worker
is told who supervises it and to call `report_done` once its work is done or
it cannot go on. Supervision gives the supervisor no more say over the worker
than a message does: you still read and steer the worker, and what it reports
is information the supervisor weighs.

A supervisor is told once, as a message, each time its worker stops without a
report, as soon as its agent says so through a hook where it has them, and
otherwise once the report or the screen shows it: its turn ended after work, or its agent reported the turn done, it
waits on a dialog, its agent reported a failure, or its session ended, which
reaches it as a failure. When the worker waits on you, the notice carries the
open structured question and choices the worker put to you, or, when there is
no structured question — such as a permission prompt or a terminal dialog — the
trailing visible lines on its screen; permission prompts stay yours to answer
in the console. When a stopped worker cannot use Tsumugi's MCP tools — a
command session that loads no MCP server, a session started during this
work-host run that never connected to `tsumugi`, or one whose MCP bridge spoke
another protocol version — the notice says that MCP is unavailable and why, so
the supervisor knows the worker cannot call `report_done`, `ask_opener` or
`send`. When the work host's own delegation store mismatches the host's version
so no session's MCP tools can work, a tool call tells the agent so at once so
it stops retrying and tells you once. A worker whose turn ended but that has work running
behind it, such as a shell or a subagent, is told too once that work has gone
on for minutes, so a work that never ends does not keep its supervisor from
hearing of it. A worker that has reported is not reported on again. A worker whose turn ends
having neither reported nor asked its opener is held once, as the agent's stop
hook runs, and told to call `report_done` if its work is done and `ask_opener`
if it needs an answer, or else to end its turn again, which is then let be.
That is not asked of a worker waiting on a worker of its own, or with work
running behind its turn, nor of the leader of a task, whose turns end waiting
for its workers.

The leader of a task, a supervised worker that has not reported and a session
working a local issue are also held at that hook, once for each reason, when
their [timeline](details.md#the-timeline) is empty with no work below them and
when a task is still in progress though the turn that ends recorded nothing
on it, and told to record
their plan or bring it up to date, or else to end their turn again, which is then
let be. A worker that is held for its report is not also held for its timeline
in the same stop, and one that has reported is not held for it at all; reporting
settles the timeline. Another session is never held for its timeline. A stop
that the user interrupted or that failed, a turn already kept going by a hook
and one with work running behind it are not held for it either. The message
reaches the supervisor the same way as other [messages](#messages).

While `ask_opener` is on ([settings](#settings)), a supervised worker — and the
leader of a task a session queued — is told to consult its opener with
`ask_opener` when it hits a technical judgment within its task, operational,
environment, tool, database, worktree or profile trouble, or a procedural
choice, and to ask you directly only for product decisions (major specification
or design changes), external or irreversible operations, consent to merge into
`main`, or what its opener told it to ask you. The opener receives the question
with who asked, its code, any choices, and the task when from a task leader,
and either answers with `send` or asks you itself — naming who asked and what
it asked — and `send`s your answer back. While awaiting its opener's answer,
whether in `wait` or by ending its turn after `ask_opener` without a later
`await_reply`, the caller stands idle rather than waiting on you
([how a session stands](sessions.md#how-a-session-stands)), and ending its turn
right after `ask_opener` does not tell its supervisor that its turn ended
without a report.

A supervisor can also be woken at an interval by a
[schedule](schedules.md#waking-a-session), as a safeguard that is kept by the
work host and hands over at most one tick, and only while the supervisor waits
for input.

`tsumugi session start --supervised` does the same from a terminal inside a
session; it is refused anywhere else.

A task a session queued ([local issues](local-issues.md#telling-the-requester))
reports to that session in the same way: its leader is told who queued it and
calls `report_done`, which reaches the requester as a worker's does, once.
What differs is that the work host also tells the requester how the task
ended, so a leader that forgot, failed or was stopped is not silent, and that
the requester is not told of each turn the leader ends, which the leader
spends waiting for the user. A requester that has ended is replaced by its
bot's current Home Chat, and by nobody when it is no bot's. The notice reaches
the requester the same way as other [messages](#messages).

## Usage limits

The work host can stop a supervised worker or project task leader when its
conversation reaches a usage limit. Under `[delegation]`, `worker_max_turns`,
`worker_max_tokens` and `worker_max_cost_usd` supply the defaults for both.
All three limits are off by default. A new supervised worker can override
any of the three with `start_session`'s `limits` object. The fields are
`turns` (integer), `tokens` (integer) and `cost_usd` (number). An omitted
field uses the default. Zero disables that limit for the session. Limits
cannot be negative. The resolved limits stay with the session when the
work host restarts. A start that resumes a conversation cannot set limits.

A turn is an input the agent took, as seen in the conversation or handed
over by Tsumugi. Tokens are the reported total input and output. Cost is
the estimated US dollar cost of reported tokens at known model prices. A
usage limit can only act on usage the host can read. An agent that does
not report tokens, or whose model is unpriced, has no applicable cost limit.

The host lets the turn that uses the last allowed turn finish. A token or
cost limit can interrupt a running turn. When a limit is reached, Tsumugi
lets the agent stop without asking it to continue from its stop hook, and
holds automatic delivery of messages. It tells the user and the session
supervising the work, with the measured usage and the limit. A stopped
leader's task waits for continuation.

To continue, submit a prompt to the agent or send it a message from its
supervisor or task requester. This grants the same limits again, measured
from the latest usage before the new input. Messages already waiting do
not renew a budget. A supervisor’s continuation message is delivered ahead
of messages that waited while the session was stopped. The console stays
open and the work stays available.

## Working an issue

A session started for a local issue ([local issues](local-issues.md#working-an-issue-from-a-session))
leaves its issue marked as worked on from the moment it is started, and done
once its turn ends, as one the Issues window starts does; the Issues list
opens the session. Distinct issues can start concurrently.
A start that fails marks the issue failed. Only an issue
that waits — open, queued, failed or cancelled — can be worked on this way;
any other is refused and nothing starts.

## What sessions are told

Tsumugi gives every session it starts the same instructions about these tools:
the principles below, while how each tool is used and what it refuses is told
in that tool's own description.
A session does its work itself, with its agent's own subagents for what comes
back to it to fold into its answer, and carries on what it already knows
itself rather than handing it on. It opens a session for a line of work you
will want to steer yourself — one that needs your decisions or review along
the way, lands as a change of its own, or lives in another repository — even
when that line came out of its own work, or when you ask it to; and writes
that session a first prompt that carries what it needs. Asked to work in
parallel, it gives each such line a session and the rest to subagents. It
does not open one for a step of its own work or only to have something run
alongside. It opens one as supervised when it wants to know how it ends, then
ends its turn to receive the report. It leaves the worker's console alone.
While `ask_opener` is on, a supervised worker or a task leader with a requester is
told to consult its opener with `ask_opener` before asking you, and an opener
that receives a worker's question is told to answer with `send` or ask you —
naming who asked and what it asked — and `send` your answer back. Before touching something it shares with other sessions in the
same repository, such as the checkout itself, a branch, or a port, a session tells those sessions what it is about to do, and afterwards
what it did; it neither waits for their answer nor takes a lock. A session
asks another that knows something rather than working it out again, and
plans nothing on an answer coming. Sessions send only what the recipient has
to act on or answer: no progress notes and no replies that only acknowledge.
The rollup tracks delegated work. A parent records only its own steps and
gets no empty timeline reminder while sessions or tasks appear below it.
Before work of several steps, a session records its own plan on its
[timeline](details.md#the-timeline) and keeps it current as it goes; the plan
its agent keeps in a tool of its own is followed there too, until the session
records with Tsumugi's own tool. A Claude Code, Codex or Antigravity session
with an empty timeline and no work below it gets a reminder per prompt in
Claude Code and Codex and once for each turn in Antigravity, until a plan is
recorded or followed. OpenCode and Pi sessions are not reminded.
A [scratch session](tree.md#scratch-sessions) is told besides to hand work on
a project to a session in that project's directory and to leave it there.

Sessions are told to use ordinary command tools for short, one-off work and
Tsumugi terminals for programs that need ongoing interaction or the user's
view or input.

Where the instructions name an `tsumugi` command, such as `tsumugi terminal`
for interactive programs, they name the Tsumugi whose work host started the
session by its absolute path, so a session runs it from any directory, whatever its `PATH`:
the installed app's own binary, or a development build's own when it runs an
instance of its own.

## Starting up

If a launch is abandoned before a terminal is assigned, Tsumugi automatically closes
the session, even across a host restart. It disappears from the session list
and its parent's rollup. Setup in progress stays open however long it takes.

Tsumugi watches each session it starts until its agent is ready. When the
agent waits on a dialog — trust, permissions, a model change, or any dialog
Tsumugi cannot name — the session shows it as waiting on you; so it does when
it neither becomes ready nor shows a dialog for long enough to count as
stalled. A Claude Code permission prompt still shows as waiting for permission
when the command runs off the top of the console. Tsumugi never answers trust or permission questions for the user.

Before launching a session, Tsumugi marks its folder as trusted if it is a
[project](projects.md) task folder, a worktree in one, a [bot](bots.md) home,
or a worktree Tsumugi just created for that session.
Claude Code, Codex, Antigravity and Pi each
keep a record of trusted folders, and Tsumugi adds the folder to it before
the agent starts, keeping everything else the record holds and a decision
already made there, trusted or not. Cursor and OpenCode keep none Tsumugi can
write safely, so their sessions start as they would anywhere. A folder
anywhere else, one you chose yourself, is never trusted for you: its
agent's question is shown as a session waiting on you and answered at a
window, as above.

Claude Code warns at every launch that Tsumugi's channel is a development
channel. Tsumugi confirms that warning, once a launch and only when it names
Tsumugi's own channel and nothing else, unless `confirm_channel_warning` is
turned off ([settings](settings.md#settingstoml)); with it off, the warning
waits for the user like any other dialog.

## Ending

A session ends when you end it, or when its agent exits. Ending a session
ends no other session. Closing the window ends nothing.

## From a terminal

The same start is available as a command. The instance's work host runs it,
started when none runs, so it works with the window closed:

```console
$ tsumugi session start --preset reviewer -- "Check the pending changes"
$ tsumugi session start --dir ~/src/api --worktree -- "Find why the login test is flaky"
find-login-test
```

It prints the new session's name. The prompt is read from standard input when
none follows `--`.

- `--dir <path>` is where it works, the current directory when not given.
- `--worktree` works in a new worktree of that directory, and `--base <rev>`
  names the revision it starts from.
- `--name <name>` names it; without one it is named from its prompt, as the
  window names a session. A name already taken gets a number.
- It opens in the window as a session another opens does, the session the
  command runs in, if any, as its opener; `--background` keeps it to the
  tree.
- `--profile <id>` starts it from that profile, and `--agent claude|codex|pi|opencode|cursor|antigravity`
  from that agent's default profile; with both, the profile has to start the
  agent. Without either it starts from the default profile.
- `--max-turns`, `--max-tokens` and `--max-cost-usd` set [usage limits](#usage-limits) for a new supervised worker.
- `--model <model>` selects the model for this launch without changing the
  defaults for other sessions. If neither specifies a model, the agent uses its
  own default. The agent's TUI can still change its model after launch.
- `--effort <effort>` selects the reasoning effort for this launch in the same
  way: Claude Code's `--effort`, Codex's reasoning effort, Pi's thinking level
  and Antigravity's `--effort`. When an Antigravity model ID ends in an
  effort, the model fixes the effort and any saved choice is ignored.
- `--permissions default|read_only` selects the launch's permission profile.
  What read-only keeps a session to depends on its agent
  ([agents](sessions.md#agents)).
- `--permissions-file <path>` reads custom permissions from JSON instead of a
  named profile. These are provider-specific options, not a read-only promise.
  The file is one of:

  ```json
  {"agent":"claude","permission_mode":"plan","disallowed_tools":["Edit","Write"]}
  ```

  ```json
  {"agent":"codex","approval_policy":"on-request","sandbox_mode":"workspace-write"}
  ```

  ```json
  {"agent":"pi","tools":["read","grep","find","ls","bash"]}
  ```

  ```json
  {"agent":"opencode","primary":"build","auto":false,
   "permissions":[{"action":"shell","resource":"git *","effect":"allow"}]}
  ```

  The provider must match `--agent`; unknown fields are rejected.

Run from a shell inside a session Tsumugi started, the command acts as that
session: the new session is opened by it. When the work host cannot be
reached, the command fails with a message on standard error and exit status 1.

A program that is not a session can use a safe part of these tools as
[an external MCP client](external-mcp-client.md).

The identity a session acts as comes from its environment. It keeps sessions
from being mistaken for one another; it does not protect against programs that
run as the same user and set out to impersonate a session.

## Integrating a finished branch

Where you opt a repository into finishing by pull request, the session has
the gate run if one is set, hands off the finished branch with
[`open_pull_request`](opening-sessions.md#opening-a-draft-pull-request), and
reports its link. The opt-in authorizes the push for that draft. The user's
confirmation governs subsequent GitHub writes
([writing on GitHub](tree.md#writing-on-a-pull-request-or-an-issue)).

### Finishing by merging

An agent merges a finished branch with `tsumugi worktree merge`, or the
`merge_worktree` tool, and does not use `git merge` in the main checkout. It
makes the merge the window makes ([merging a worktree into
main](tree.md#merging-a-worktree-into-main)), by the worktree's directory
(`--dir`) or its branch (`--branch`):

- `--check` only reads how the merge stands, as JSON: the branch and the one it
  merges into, the commits it brings, the files that would conflict, the
  uncommitted files in the main checkout and in the worktree, and the issue it
  would close. Nothing is changed.
- Without a choice, the merge is refused while the main checkout has
  uncommitted changes. `--stash` or `--commit` is the choice the window asks the
  user for; a leader makes it only where its discretion lets it merge over
  uncommitted changes, and asks the user otherwise.
- A merge that would conflict touches nothing and exits with 3 naming the files.
  `--resolve` then brings the main checkout's branch into the worktree's branch
  and starts a session there to resolve the conflicts.
- `--close-issue` marks done the local issue the worktree's session was started for,
  and `--remove` deletes the worktree and its merged branch as a
  [cleanup](resource-limits.md#clearing-away-worktrees) does, which keeps a
  worktree with changes or a session in it.
- `--message` sets the merge commit's message.

## Tests

- session and client schemas omit redundant metadata and preserve argument names and meaningful defaults
- snapshots and logs that fit stay intact, and longer answers count whole lines or entries
- annotating among other notes returns only the affected note or deleted id

- only the current opener or task requester can close a target, subject to the usual loss checks
- closing a live leader after its work completes the task
- home handoff requesters put away exited leaders without completing their tasks

- merge cleanup defaults to a real merge only and survives a round trip

- an open or queued task reserves its folder and worktrees for a start
  naming that task, while active and finished tasks allow other sessions
- a model's efforts come from what its provider reports: Claude Code's
  `supportsEffort` and `supportedEffortLevels`, and Codex's
  `supportedReasoningEfforts` and `defaultReasoningEffort`; Pi's models that
  do no reasoning take none; a list from a host that names no efforts reads as
  before
- an effort chosen for a start is applied under the agent's own name and
  refused when the provider says the model does not take it
- a preset, a task's worker launch and a bot start at their effort unless the
  start names one
- the phone saving a Claude profile's other options keeps its effort
- `pull_request_comments` accepts exactly a GitHub pull request URL or a
  work-host checkout directory and positive request number, and rejects
  other hosts, targets, mixed inputs and extra options
- the tool reads from a bot's Home Chat by URL and uses the tree's GitHub
  remote for a directory and number
- the tool returns the pull request identity, stage and exact head worktree
  when it exists, with the readable threads, submitted reviews and top-level
  comments, including later pages, resolved threads and outdated locations
- a long answer keeps open threads and the newest words and counts the rest
- a long body is cut between characters
- the tool reports missing `gh`, authorization errors and failed reads and
  never returns an incomplete list as a complete one
- the tool leaves all feedback pending or delivered as it was. The tests
  stub `gh` and assert that no GitHub write or real network request occurs
- `open_pull_request` defaults to a draft and the repository's default base
  and uses the supplied title, body and optional base
- a task leader can name its task's worktree, and its worker can use the
  same worktree from its own directory
- a primary checkout, a parallel task worktree, an unrelated directory,
  uncommitted work, a repository without opt-in and `draft: false` all
  refuse before any push or GitHub write
- a configured gate requires a passing verdict for the exact commit and
  repository even across a restart, and an active rerun takes precedence
- a moving head cannot publish a commit the gate did not check
- a repository with no gate can open an opted-in draft
- a refused push creates nothing and a creation failure after push says
  what has already happened
- retry after a lost answer and concurrent calls find one pull request and
  keep one link, even when the matching pull request is already ready
- an existing pull request with a different base or commit is reported
  without changing it
- the agent tool offers no way to publish a ready pull request, post a
  GitHub comment or request reviewers
- GitHub calls use a fake `gh` in tests, as in `crates/vcs/src/github/create.rs`'s
  `with_a_fake_gh`, and pushes use a local Git remote

- a supervised launch inherits each omitted usage limit and can switch one off with zero
- a database predating usage budgets leaves existing sessions unrestricted
- the last allowed turn finishes and neither another reminder nor queued messages continue it
- reported input and output tokens and estimated cost reach their limits independently
- absent tokens and unpriced models never cause a cost stop
- a guard stop tells the supervisor once and an ordinary peer message cannot lift the stop
- a supervisor's reply or a new user turn grants an equal budget from current usage
- a project task waits at its leader's limit and the leader's requester can continue it
- a supervised worker's `ask_opener` question and options reach its supervisor
- a supervisor's `send` reply reaches the worker waiting for its answer
- a worker ending its turn right after `ask_opener` stands idle and sends no turn-ended stop notice
- resuming work after `ask_opener` returns the worker to working
- a turn that called `ask_opener` without a later `await_reply` does not wait on the user even when it ends with a question mark
- a turn that called `await_reply` after `ask_opener` waits on the user
- the tools that end a turn tell the agent to write its reply to the user as the last text, after every call
- `ask_opener` refuses an empty question, an unsupervised session, an ended opener, and when `ask_opener` is turned off in settings
- turning `ask_opener` off omits consult-opener guidance from worker and leader prompts
- a `waiting` stop notice carries the worker's open structured question and options across supported agents
- a `waiting` stop notice without a structured question carries the worker's trailing visible screen lines
- a stop notice marks MCP unavailable when a worker started in this host run never connected, mismatched protocol version, or runs as a generic command session, and omits it once MCP connected
- an unsupported delegation store error tells the agent that MCP is unavailable across sessions so it stops retrying
- a hook that told the turn ended shows a session whose program reports working as done
- a turn the hook ended adds nothing to a report that already says so
- a report that changed after a hook, a prompt, or a tool the agent uses ends what the hook told
- a turn a hook ended is read past by the screen and the transcript as a turn a report ended
- a dialog a hook told of shows its session as waiting on a permission until the screen shows none
- a clipped Claude Code permission prompt keeps the session waiting for permission while a quoted prompt does not
- the hook of a permission dialog is answered at once, never held for the user
- a request for input a notification told of shows its session as waiting for input
- a failure a hook told of shows its session as failed through the report that the turn ended, until a turn is reported again
- an idle notification ends a turn like a stop hook, and a notification of another kind tells nothing
- a hook told of a session is never taken for another's
- a hook that told the turn ended, with the program still reporting working, is logged once
- a hook that reaches no work host leaves the agent alone
- a worker whose turn ends is reported once, as a hook or a report says so
- a worker first seen idle still reports its first completed turn
- `tsumugi session explain` says what a hook told
- the hooks written for Claude Code name the stop-failure event only for a release that knows it
- Codex is given the stop and permission hooks beside its patch hooks
- a message waiting as a turn ends keeps the turn of a Claude Code, Codex or Antigravity session going and is handed over once
- an Antigravity language server address survives a work host restart until its session ends
- a message for an idle Antigravity session whose hooks have not told its language server is typed at its input
- a turn that a hook kept going, ended again with a message waiting, is kept going only a few times in a row
- a turn that the user interrupted or that failed is not kept going with a message
- a worker that ends its turn with no report and no question is held once, and its next end is let be
- a worker is not held while it asks its opener, while a worker of its own works, or while work runs behind its turn
- the leader of a task is not held to report
- a worker that reported, or is no worker, is not held
- the leader of a task, a supervised worker and a session working a local issue are held once at their stop while their timeline is empty, and not again
- those sessions are held once at their stop while a task is in progress and the turn recorded nothing, and not again
- a task in progress that the turn did update does not hold the stop
- a session that is no task's leader, no worker and no issue's session is not held for its timeline
- a stop that is held for a report is not also held for the timeline, and a worker that reported is not held for it
- a stop of a turn that was interrupted, failed or already kept going is not held for the timeline
- a hold for the timeline counts among the holds in a row
- a prompt reminds a Codex session whose timeline is empty, and one whose timeline holds a followed plan is not reminded
- Antigravity's first model call of a turn reminds a session whose timeline is empty, and its later ones in that turn do not
- OpenCode and Pi sessions are given no reminder
- Codex is given the prompt hook beside its patch, stop and permission hooks
- a stop hook that cannot reach the work host, or is not answered in time, holds nothing and exits successfully
- a turn that a stop hook holds is not told to the work host as ended
- Antigravity's stop hook tells the work host the turn ended or failed, and a user's cancelling it tells nothing
- a task's folder, its worktrees and a bot's home are kept by the host
- any other folder is a folder of the user's own
- trusting a folder lists it and keeps the rest of Antigravity's settings
- settings that cannot hold a workspace are left as they are
- trusting a folder appends it and keeps Codex's configuration byte for byte
- a decision already made about the folder in Codex's configuration is kept
- a path that needs quoting is written as the one key
- trusting a folder saves it beside the other decisions of Pi in order
- a decision about the folder or one above it is kept in Pi's record
- a lock held by Pi keeps its record from being written
- a record that is a link is changed where it points and keeps its mode
- an agent with no record to write is left alone
