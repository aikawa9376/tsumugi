# Local issues

Local issues keep work to do on a machine, without a GitHub account.
Open Local Issues from a `+` menu, choose the working directory, and write a
title and a description. Local issues also appear in the workspace's Issues
list alongside GitHub issues, marked as local. Saving an issue leaves it open;
its Start button offers an agent profile and a model from that profile's
provider on the work machine, each initially Default, then queues it for
work with normal permissions. Retry offers the same choice.

The description takes attachments from the form's `+`, as the prompt does
([attaching](prompt.md#attaching-screenshots-files-and-links)), and an image
pasted or files dropped while the form is open are attached too. A
screenshot or an image is kept on the work machine for as long as its work
host keeps its data, since the issue may be started long after it is saved.
Saving names every attachment, its path or its address, on a line of its own
below the description, which is how the session that works on the issue is
given them.

What is typed into the form, with what is attached, stays when the sheet is
put away unsaved and is there when it is opened again. Saving the issue
empties the form. New Task keeps its own words for each project in the same
way.

A session started for an issue is named on its tab by the issue's title.
Issue rows and counts follow the session between turns. An idle leader
leaves the task active but idle, even after returning from a failure.
When its account is out of usage, the row shows the reset time if known.

Every local issue has a number, the one `tsumugi issue list` prints and the
agents' tools take ([from the command line](#from-the-command-line)), so the
user can tell a bot "do issue #12". The window shows it, muted, before the
issue's title wherever the issue is listed or opened: the Issues lists of a
workspace and of a project, a project's started tasks and the Issues sheet.
Only local issues carry it there; a GitHub issue keeps its own number, and a
local issue stays marked as local beside it.

A local issue number in a conversation or an issue's description opens
the issue's usual details on that work machine. The link works for issues
taken off the lists, too.

Agents can save local issues from a conversation, including research findings
and follow-up work. These issues also wait for the user to start them.

The work host keeps the queue and starts one issue at a time in each working
directory. Different directories can make progress independently. Closing a
window does not discard issues or stop processing. An issue waiting for a
permission or an answer keeps its place until its session can continue.

The issue list shows progress and opens the session that works on an issue.
An agent finishing its turn marks its issue done, and so does ending its
session from Tsumugi once it has worked; this records the agent's completion,
not a human review. A project task ends with its leader's session and
follows the completion rules for its repositories
([finishing a task](projects.md#finishing-a-task)). A session lost with the
terminal host, or whose program exits on its own, fails its issue. A failed
issue retains its request and error and can be retried explicitly. It runs
again on its own once the session it was worked in works again, in whatever
directory, or a session resumed from it does. Queued issues can be cancelled.

## Priority and order

An issue has a priority, high, normal or low, normal unless chosen. It is set
when the issue is saved and can be changed at any time from the Issues window
or the command line, and the Issues list puts higher priorities first, keeping
the order of saving within one. The queue starts a higher priority before a
lower one in the same directory.

An issue can follow other issues, its predecessors, named from the command
line, by an agent, or in the details of the Issues window and the phone. The
queue does not start it until each is done or closed, and the Issues list names
the ones it is still waiting for. Starting it by hand, or working it from a
session, is not held back. Changing a priority or what an issue follows never
starts work, though a queued issue whose waits have cleared may then start as
the queue usually would.

The details of the window and the phone show the dependencies as a tree: the
issues the issue follows, and what they follow in turn, and the issues that
follow it, and what follows those. Each is marked done, closed or still
holding back, and finished ones stay in the tree. A person adds or removes the
issues an issue directly follows there and saves; the issues further along are
changed in their own details.

Saving replaces the whole list of what the issue follows. Its priority, title
and request stay as they were. An issue that follows itself, an issue that is
missing, and one that already follows it, even through others, are refused with
the reason, and nothing is saved. The save is checked against the list the
person was looking at: when the issue's predecessors were changed elsewhere in
the meantime, the save is refused, nothing is saved, and the details show the
latest. A work machine too old for this refuses the save, and the window and the
phone say it needs updating.

A schedule can queue issues on a timetable ([schedules](schedules.md)); an issue it queued is an ordinary issue that says which schedule made it.

An issue ends as **done** when its work was finished and as **closed** when it
was given up or is no longer wanted; the lists tell them apart by state. A
person or an agent marks an issue done by hand with **Done**, offered beside
**Close** in the details, in the states closing is allowed in: open, queued,
failed or cancelled. Active work cannot be marked, and a closed or done issue
is not marked again. The queue treats a done issue as it does a closed one: the
issues that follow it are no longer held back.

Closing an issue preserves its request so it can be reopened later.
Completed or closed issues can be reopened for another round of work; reopening
leaves them saved until Start is pressed. The details offer these actions and
deletion. Deleting an issue removes the saved request but leaves its session
intact; active work must finish before its issue can be closed or deleted. The
list never deletes: its X button takes the issue off the lists.

## Taking an issue off the lists

Every issue stays in the lists of the window and the phone, in whatever state,
until it is taken off; a done or closed one is told from the rest by its mark
and its state, not by being left out. The X button on an issue's row, or on a
project task's row, takes the issue off, and the details offer **Hide** for the
same. Taking an issue off changes nothing of it but that: its state, request,
session, priority and what it follows stay, and what it follows still holds it
back. An issue at work cannot be taken off.

The work host keeps what was taken off, so the window, the phone and the
command line list the same issues. An issue taken off is listed again when it
is reopened or worked again, whoever does it. The command line lists what was
taken off and puts an issue back ([from the command line](#from-the-command-line));
the lists of the window and the phone do not show them.

Restarting the work host retains issues and follows sessions already started.
A start interrupted before it can be confirmed is not silently repeated.
A machine begins processing its saved queue when its host serves it
again. Issues belong to that machine, so every
window connected to it sees the same work.

An open issue's title and description can be edited from its details or
with `tsumugi issue edit <issue> [--title <title>] [--body <text|->]`.
Saving keeps its other details; cancelling leaves the request unchanged.
Editing in the window takes attachments as the form for a new issue does,
from its `+`, a pasted image or dropped files, and saving names them below
the edited description the same way; what is attached is not kept once the
edit ends.

## From an issue's row

A right click on an issue in the tree offers what can be done to it as it
stands: **Open**, **Edit…** while it is open, **Mark done** and **Close issue**
until it is settled, **Reopen** once it is, and **Hide issue** unless it is at
work. What opens sessions, shells and pages in its directory is offered by the
row of its project or directory instead.

## Selecting several issues on desktop

The tree and Local Issues sheet let you check visible local issues in one
project or directory group at a time. The selection follows the issues as
they move in the list and drops rows that leave the view. The checked group
stays selected as the cursor moves through other rows on the same machine.
Checking an issue in another group starts a selection there. Opening a
reference shows only that issue's details.

**Ask a bot** opens a Home Chat and appends an editable request to its draft.
A project offers its own bots, and a directory offers the work machine's
project bots. **Copy numbers** copies the selected numbers in list order.

**Hide**, **Priority**, **Done** and **Close** show what can change and why
before confirmation. Hiding takes issues off the desktop and phone lists.
Done records completion, and Close records abandonment. Both satisfy the
prerequisite for issues that follow them. A batch reports each issue's
outcome, including issues skipped and changes the work host could not
confirm. Tsumugi sends each change at most once. If the connection is lost,
the batch stops and reports skipped changes without waiting for a reconnect.

## Trying an issue several ways

An issue can be started as several attempts at once, to compare what
different agents, or the same agent twice, make of it. The issue offers to
choose the attempts, each an agent profile and, if wanted, a model; the same
choice can be made more than once. Each choice offers the same profiles and
provider models as a normal start, including Default.
Each attempt is a session started for the issue in a new worktree of the
issue's directory, all made from the directory's current commit, so every
attempt begins from the same code and none sees another's changes. A
directory outside Git cannot be tried this way, and an attempt whose worktree
cannot be made fails alone.

Attempts start at once, side by side: they neither wait for nor hold the
issue's directory against the queue, though the limits on what a work
machine carries still hold ([resource limits](resource-limits.md)). The issue
lists its attempts, each with its profile, its worktree and how it stands,
and opens each one's session. The issue is worked on while any attempt is,
waits on the user while one waits and none works, and is done once every
attempt has ended its turn; it fails only when every attempt has failed.

### Comparing attempts

From the issue, each attempt's change opens in a diff tab, its worktree
against the commit the attempts were made from, with everything the attempt
has not committed. Any two attempts also open in one diff tab, the second's
branch read against the first's; what either has not committed is not part
of that diff, and the issue says so. Comments and notes on these tabs are those
of each attempt's worktree, as on any diff of it ([review](review.md)).

### Choosing one

Merging an attempt's worktree into the main checkout, as any worktree is
merged ([merging a worktree into main](tree.md#merging-a-worktree-into-main)),
marks the issue done and then offers to discard the attempts not chosen. The
question names each one's worktree and what deleting it loses, as deleting a
worktree does; discarding ends their sessions and deletes their worktrees, and
their branches as deleting a worktree does. Declining leaves them as they are,
for cleaning up or the user to clear away later. An attempt can also be
discarded on its own from the issue at any time, its loss told the same way.

Reopening an issue keeps its attempts listed; starting it again starts new
attempts in their place, and the old ones' sessions and worktrees stay until
they are cleared away.

### Attempts a session opens

A session can start an issue as attempts too, as it works an issue
([working an issue from a session](#working-an-issue-from-a-session)): it
names each attempt's profile and model, and opens every attempt as a session
beside it, supervised by it when it asks, so it hears from each when its work
is done and can read and compare them for the user. Choosing one to merge
stays with the user.

## From the command line

`tsumugi issue` does from a terminal what the Issues window does, through the
running work host of the machine, starting it where none runs; every
window sees the change as it does one made there.

```
tsumugi issue list [--state <state>] [--dir <path>] [--hidden]
tsumugi issue show <issue>
tsumugi issue create --title <title> [--body <text|->] [--dir <path>]
                     [--priority <high|normal|low>] [--after <issue>]...
tsumugi issue edit <issue> [--title <title>] [--body <text|->]
                   [--priority <high|normal|low>] [--after <issue>|none]...
tsumugi issue start <issue> [--attempt <profile>[:<model>]]...
tsumugi issue start <issue> [--profile <profile>] [--model <model>]
                    [--worker-profile <profile>] [--worker-model <model>] [--bot <bot>]
tsumugi issue start --project <project> --title <title> [--body <text|->]
                    [--priority <high|normal|low>] [--after <issue>]...
                    [--profile <profile>] [--model <model>]
                    [--worker-profile <profile>] [--worker-model <model>] [--bot <bot>]
tsumugi issue cancel|retry|close|done|reopen|hide|unhide|delete <issue>
```

Each takes `--json`, which prints `{"ok":true,"result":…}`, or on failure
`{"ok":false,"error":{"code":…,"message":…}}`, and `--instance <name>` to act
in another instance, as the other commands do. A command
typed in a session acts on that session's machine.

An issue is named by its number, which `list` shows and which is never given
to another issue, or by the start of its id. A name that fits no issue or
several issues is refused, and the several are listed. Saving leaves the issue
open, as in the window; `start` with `--attempt` starts the issue as those
attempts, one for each time it is given; `create` takes the description from `--body`, or from
standard input for `-`, and the directory from `--dir`, or else where it is
typed. `done` marks an issue done, where `close` closes it. Active work cannot
be closed, marked done or deleted, and the other changes the
Issues window refuses are refused here. `list` leaves out the issues taken
off the lists, and with `--hidden` lists only those; `hide` takes an issue off
and `unhide` puts it back. A failed command exits 1 and a command not
understood exits 2.

Starting a project task takes the leader's profile and model, the workers'
profile and model, and a bot of that project for the leader. Give an issue
to queue a saved task, or a project and a title to save and queue a new
one. Task launch options and attempts are mutually exclusive.

## From an agent

Bot sessions and task leaders and workers see their project's issues by
default. They can explicitly read beyond it as a last resort. Such results
identify outside issues, which only the user can operate on from there.

Each session's agent can list and read local issues, and close, mark done,
reopen and cancel them, take them off the lists and put them back, as well as save them,
with a priority and the issues they follow, and change those.
The `local_issues` tool lists summaries, and a tool that saves or changes an
issue answers with one. Read the full request with `local_issue`. The list leaves out hidden issues unless the agent asks for
them. An agent that works through the issues in turn
reads them in the order the list gives: by priority, skipping those that
wait on others. Reopening and cancelling never start work.
Retrying or deleting through the queue is for the user, from the Issues
window or the command line.

When the user asks, the agent can queue an open project task with
`start_local_issue`, by its issue number or the start of its id, or save
and queue a new task of a named project with `start_task`. Both take the
leader's and workers' launch choices and a bot of the task's project.
They return the queued issue. The task follows the usual queue, including
the issues it waits for. The caller is the task's **requester**
([below](#telling-the-requester)), which gives it no say over the task: the
user still reads and steers the leader.

For one issue or a few the user wants done now, rather than many worked
through, the agent is told it may lead them itself instead, which is faster:
it reads the code they touch, opens supervised workers in worktrees with
first prompts that name the files, the change and each worker's share, and
merges their branches with the user's agreement once they report.

An issue an agent saves for a directory inside a project's task folder, as
the task's leader and workers do by default, is saved as a task of that
project ([tasks](projects.md#tasks)), under the same rule for its title; an
agent can also name the project. An issue saved for any other directory
stays an issue of that directory. An agent lists a project's issues as it
lists a directory's.

### Telling the requester

A task queued by `start_local_issue` or `start_task` remembers the session
that called as its requester, and the bot too when that session is a bot's
Home Chat ([bots](bots.md#tasks-a-bot-queues)). The requester is named by the
issue wherever it is read, by the issue listing of an agent and by
`tsumugi issue list --json`. A task the user starts from a window, the command
line or the phone has no requester, and nothing is sent for it; a task started
again by the user loses the one it had.

The work host tells the requester how the task ended, once for each end,
whether or not its leader said anything: when the task is done, failed or
cancelled, and again when it ended with worktrees left behind, which are told as
unmerged or left ([tasks](projects.md#worktrees-left-behind)). The notice
names the task, how it ended, why when it failed, and which worktrees stayed. It reaches the
requester as any message does, between its turns
([messages](opening-sessions.md#messages)), so a requester can end its turn
rather than poll. The leader's own report reaches it the same way
([the leader](projects.md#the-leader)).

A requester that has ended is not given up on while it is a bot's: the notice
goes to the bot's current Home Chat, which is the one the bot was switched to
([switching](bots.md#switching-a-home-chat)). A requester that has ended and
is no bot's is told nothing, and the task keeps who it was in its record.

### Finishing a merged issue

Merging the branch of the worktree a session works in can mark done the issue
the session was started for, whatever state its session left it in, since the
work is in. Marking it done does not end the session, an issue done already
stays done, and an issue closed already is left alone ([merging a worktree into main](tree.md#merging-a-worktree-into-main)).

### Following a pull request

A draft handed off by a task or an issue's session is linked to that task
or issue. The Issues list names the repository, the pull request and its
[stage](tree.md#pull-request-stages) alongside the local state. The link
opens the pull request and stays available after the worktree is removed.

Opening a draft alone leaves the issue's state as it was. A directory
issue follows its session as usual. A project task follows its leader and
its [handoff rules](projects.md#finishing-a-task). Once it is done, the
issues that follow it are free to start while GitHub review is still under
way. Merging, closing or reopening the pull request changes its displayed
stage. The local issue's state, including whether the user took it off the
lists, is kept.

### Working an issue from a session

A session that opens another can name a local issue for it to work
([sessions that open sessions](opening-sessions.md#working-an-issue)). That is
the supervisor's own act of starting the issue, so it needs no Start from the
user. The issue is linked to the session at once and the link outlives
restarts of the window and the work host; it is shown and followed as an
issue the queue started. The issue's request is the session's first prompt,
followed by what the opener adds.

The one request at a time in a directory limits only what the queue starts:
an issue a session works holds its directory against the queue until its turn
ends, but is itself never made to wait for a request already at work there.

The local issues list distinguishes queued and starting work from open issues,
shows elapsed time while a session works when its start is known, and
calls out requests for your reply without pulsing.

## Tests

- An issue's row offers what its state allows.
- An issue is edited, settled and hidden from its row.
- An agent lists issue summaries with dependencies and linked pulls and reads the full request separately.

- Only working issues pulse, even when queued and starting share their colour.
- A linked session asking for a reply takes precedence over running.

- An issue and a task list each linked pull request with its repository,
  stage and link beside the local state.
- A draft alone does not end a directory issue or an active project task.
- An issue following a completed task can start while the task's draft is open.
- A linked pull request that is merged, closed or reopened keeps the local
  issue's state, visibility and place in the queue.
- A link survives removal of the worktree and can still be opened.
- Issue references in prose and inline code open existing local issues.
- References inside code blocks and URLs, beside a word, and to missing
  issues stay as text.
- The window opens a reference with that issue selected, including an issue
  taken off the lists.
- Desktop selection follows stable issue ids within one group and work
  machine, drops filtered rows and excludes GitHub issues.
- The sheet walks interleaved rows while keeping the checked group.
- The tree keeps a project's checked rows while the cursor moves through
  other rows on that machine.
- Copy and Home Chat drafts use the selected numbers once each in list order.
- A batch uses the single-issue state rules, reports each outcome and leaves
  unresolved changes for the user to check.
- A queued batch ask that loses its connection is skipped promptly, and a
  new connection never sends it.
- A saved Hide, priority, Done or Close change is confirmed even if the issue
  lists could not be refreshed immediately.
- A priority is read back from its word, and sorts high first.
- A task queued by an agent remembers the session that queued it, and its
  bot when that session is a bot's Home Chat.
- A task the user starts, or starts again, has no requester and sends nothing.
- A task's requester is told when the task is done, failed and cancelled, and
  each once.
- A task that ends with a worktree left behind tells its requester that it is
  unmerged, once more.
- A requester that has ended is replaced by the bot's current Home Chat, and
  by nobody when it is no bot's.
- The requester of a task is listed with the task.
- An issue saved without a priority is normal and follows nothing.
- An issue an agent saves from a project's task, or for a project it names,
  is a task of that project in a folder of its own.
- An issue an agent saves from a task for a directory outside the task's
  folder stays an issue of that directory.
- An agent's issue for a project with a title too long for a task is refused
  with the rule.
- An agent lists only a project's issues when it names the project.
- A Home Chat reads other projects only explicitly and cannot change their issues.
- A worker in a task worktree sees the task's project by default.
- The queue starts a higher priority before a lower one, and the earlier of
  equal priorities first.
- The queue holds an issue until the issues it follows are done or closed,
  and one held back does not hold up the issues behind it.
- An issue cannot follow itself, a missing issue or an issue that follows it, even through others, and says which.
- Saving the predecessors of an issue replaces the whole list: none given
  changes nothing, an empty list frees the issue, and a part removed leaves the
  rest.
- A change of predecessors keeps the issue's priority, title and request.
- A change of predecessors refused as a cycle, a missing issue or itself saves
  nothing of it, and leaves the earlier list intact.
- A change made against a list that was changed elsewhere in the meantime is
  refused, and saves nothing.
- A change of predecessors starts no work, and a queued issue's waits follow
  it.
- The dependency tree lists an issue's predecessors in the order they were
  chosen and its followers, finished ones among them, and leaves out one that
  is gone.
- Deleting an issue frees the issues that followed it.
- The Issues list orders by priority and names what an issue waits for.
- A database from before priorities reads every issue as normal.
- Attempts are made from one commit and start without waiting for the
  directory's queue.
- An attempt whose program exits while still listed fails.
- An attempt whose worktree cannot be made fails while the others start.
- Attempts are refused outside Git.
- The issue's state is drawn from all its attempts: worked while any works,
  done once all ended, failed only when all failed.
- A diff of two attempts reads their branches and says it leaves out what is
  not committed.
- Merging an attempt marks the issue done and offers the others for discarding,
  each with its loss.
- Declining leaves the other attempts' sessions and worktrees as they were.
- Starting a reopened issue again lists only the new attempts.
- Every attempt's profile and model are checked before any attempt starts.
- A session's attempts are refused beside a directory, worktree, base,
  agent, profile, model, preset or resume of their own.
- An attempt discarded from its issue is asked about as deleting its row is.
- Closing the issue sheet or New Task keeps the words and attachments typed
  into it, for the next time it opens.
- Saving an issue or sending a task leaves no draft behind.
- Editing an issue takes the attach actions, pasted images and dropped files
  for the edit, and ending the edit lets them go.
- Only one issue is edited at a time, and what is attached belongs to it.
- Each project keeps its own New Task draft.
- A session started for an issue is named on its tab by the issue's title.
- The work host tells the window each issue's number, the one the command
  line lists, and a deletion never hands it on.
- An issue's number reads as `#12`, and an issue the host has not numbered
  shows none.
- A local issue's row, a task's row and the Issues sheet show the number
  before the title; a GitHub issue's row is unchanged.
- A local issue's row marks a priority that is not normal and the issues it
  still waits for, and says no word of its state: the mark before it does,
  with the word in its tip.
- A queued, a starting and a running issue each have a mark of their own, and
  all three are marked blue as a session at work is.
- A task is marked waiting only while its leader waits on you.
- A local issue's state, an attempt's and its priority are drawn in the tones of [state tones](sessions.md#state-tones), the issue's with the work it left unmerged beside how it ended.
- A task that ended keeps the mark of how it ended, whatever worktrees it left.
- A local issue's row says it is local only beside GitHub's issues, and a
  task's row marks the bot that leads it.
- The buttons of an issue's row show while the pointer is on it or it is
  selected.
- The MCP task tools act for the caller and offer the leader, worker and bot choices.
- An agent queues an open project task by number or id prefix with its launch choices.
- An agent saves and queues a new task in the project's own folder.
- Task starts refuse directory issues and invalid launches before changing the queue.
- The command line takes launch choices for a saved or a new task.
- The command line refuses task launch options with attempts.
- Marking an issue done is allowed in the states closing is, refuses active
  work and an issue done or closed already, and changes nothing but its state.
- A done issue is reopened as a closed one is, and holds back no issue that
  follows it.
- Overview tells an issue's state with its time, its priority and when it was
  saved and edited; one whose times were not kept tells none.
- An issue's times follow each change of its state, title or request, whoever
  made it, and an older database gains those Catch Up remembers.
- The details of an issue that can be closed offer Done beside Close, and the
  command line and the agents mark an issue done by their own verb and tool.
- A merge made with the issue to be finished marks it done, leaves one closed
  alone, and a task marked done without being started is still listed under
  Issues.
- A work host that does not speak the ask to mark done is not sent it.
- Every issue stays listed, whatever its state, until it is taken off, and a
  database from before taking off lists every issue.
- Taking an issue off changes nothing of it but that, and leaves the queue as
  it was.
- An issue at work cannot be taken off, and a refused one stays listed.
- An issue taken off is listed again when it is reopened, retried, started or
  taken up by a session, and not when it is closed or cancelled.
- The list of the command line and the agents leaves out the issues taken off,
  lists only those with `--hidden`, and `unhide` puts one back.
- The X button of an issue's row and of a project task's row takes it off and
  deletes nothing; deleting is offered by the details and the command line.
- A window or phone that cannot read the flag is not sent the issues taken off.

## Following agents

Details and the sheet for one issue show its agents and their descendants.
Select an agent or the live session that queued the work to open its console.
A shortened tree keeps agents that need attention or failed visible with
their ancestors. Expand it to see everyone. Sharing a repository alone
does not make a session part of an issue.
