# Tell the session that queued a task how it ended, from the work host, and follow its bot to the bot's current Home Chat

Status: Accepted

## Context

A bot queues a task from its Home Chat with `start_local_issue` or
`start_task`, and then nothing links the task to it. The leader does not know
who asked, and the bot hears of the end only if the leader happens to `send`
it something. The bot that asked is left to poll, or to forget.

A supervised worker already reports to the session that opened it. A task's
leader is not opened by a session: the work host starts it from the queue,
whenever the queue's rules let it, so it has no opener to report to.

Orca does this by custody: the chat that starts a worker owns it, the
worker's report or stop wakes that chat, the chat ends its turn instead of
polling, and when the chat closes the unfinished runs are handed over to
Home Chat.

## Decision

A task remembers the session that queued it, its requester, and the work host
tells the requester how the task ended, whether or not its leader said
anything. A requester is a session that queued the task through a tool of
Tsumugi; a task the user starts from a window, the command line or the phone
has none. A requester that is a bot's Home Chat is remembered with its bot
as well.

What reaches the requester is the host's own notice of each end of the task
(done, failed, cancelled, and unmerged when its worktrees stay), and the
leader's report when the leader calls `report_done`, which takes the same way
to the requester as a supervised worker's does. The leader is told who its
requester is in its first prompt.

The notice follows the bot, not the session. When the requester session has
ended, the notice goes to the bot's current Home Chat, so a task outlives the
Home Chat that queued it, including a switch to a new one. A requester that
is no bot's Home Chat and has ended is told nothing; what became of the task
stays in the task's record.

## Alternatives considered

- Make the requester the leader's opener, so the supervised-worker path
  carries everything. That path tells its supervisor of every turn a worker
  ends, and a leader ends a turn each time it waits for the user, so the
  requester would be woken for nothing; and an opener is fixed when a session
  starts, while a queued task starts whenever the queue decides, so the
  opener may have ended by then.
- Leave the report to the leader. A leader that forgets, fails, or is
  cancelled by the user tells nobody, which is the problem.
- Let the requester poll the issue's state. It costs the requester turns to
  learn nothing, and a bot that ends its turn never learns.
- Deliver only to the session that queued it. A Home Chat is switched from
  time to time, so the answer would often have nowhere to go, although the
  bot it was for is still there.

## Consequences

- A task's requester outlives restarts of the work host, and a task started
  again by the user has none.
- The leader and the requester can both be shown the relation, and every
  window and phone reads it from the work host rather than working it out.
- A requester is told once of each end, so a task started again and ended
  again is told again.
- A session that is not a bot's Home Chat can be told too, as long as it
  lives; that is what a session that asks for work expects.

## How the hierarchy is shown

The relation to show is bot → task (its leader) → workers: the requester
owns the task, the leader leads it, and the workers it opened are the
leader's. Both clients already show a session with the workers it opened;
the requester adds one level above the leader. The aim is to show it
without a second tree and without nesting deeper than the lists already do.

What a client reads is the task's requester: the session, its bot, and
the session now holding the task's reports, which the host works out so
that no client does.

**Window.** The tree keeps being a tree of places: a task has one row, under
its project's Tasks, with its leader, worktrees and workers under it. It does
not appear a second time under the bot. The row says who asked with the mark
it already carries for the bot that leads it, whose tip names the requester;
nothing is added to the row when the requester is the bot that leads it.
The Agents section is where sessions are grouped by relation, so it groups
the leader under the requester's row, and the workers under the leader: a
bot's Home Chat holds its tasks, and each task holds its workers. A leader
whose requester ended hangs under the bot's current Home Chat, as its notices
do; one whose requester was no bot's stays at the top, naming the requester
in muted words and not pretending it still runs. Folding a parent keeps its
children's activity summarized in its row, as it does now.

**Phone.** The Sessions list keeps one row for each session that has no
opener, with its workers as chips. A leader folds into its requester's row as
a chip with its status, as a worker does, so a bot's Home Chat row shows its
tasks and a leader row shows its workers when tapped: two levels, one at a
time, never a tree. A leader names its requester in its subtitle, "Requested
by Reviewer", and not as "Reporting to", because the leader's turn that ends
still waits for the user's answer about merging; the question stays among
those waiting on the user and is not made idle. The tasks list says by whom
a task was asked in the same words. A task whose requester has ended is
shown under the bot's current Home Chat, as in the window.

Neither client shows a requester for a task the user started.
