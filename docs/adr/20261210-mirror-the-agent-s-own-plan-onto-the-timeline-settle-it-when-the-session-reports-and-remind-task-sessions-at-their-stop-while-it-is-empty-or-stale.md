# Mirror the agent's own plan onto the timeline, settle it when the session reports, and remind task sessions at their stop while it is empty or stale

Status: Accepted

## Context

The timeline is filled only when an agent chooses to call `timeline_tasks`,
which Tsumugi asks of it in the instructions and, for Claude Code alone, in a
reminder with each prompt while the timeline is empty. Agents differ in how
well they comply, and one that records a first task often does not update it.
Meanwhile each of them already keeps a plan of its own, in a tool of its own,
which Tsumugi's conversation view recognises as a plan but which never reaches
the timeline. A session's end does not touch the timeline either: a worker that
reports done leaves its tasks as they stood.

Agents also differ in what Tsumugi can hook. Claude Code runs a hook around any
tool and Tsumugi already registers it for some. Codex runs one only around the
tools it was configured for, and whether its hook runs around its plan tool is
not something Tsumugi can rely on. Antigravity's hooks run around a model call
and at a stop, not around a tool. OpenCode's plugin sees every tool's name and
input. Pi's extension sees its tools too, but Pi has no plan tool of its own.
Every agent but Pi writes a transcript that Tsumugi already reads to show the
conversation, including each call of its plan tool.

The work Tsumugi most needs to follow is that of sessions that answer to
another: a task's leader, a supervised worker, and a session working a local
issue. Their plans are what their supervisor and the user watch.

## Decision

The work host follows each agent's own plan onto that session's timeline, so
that a timeline fills and keeps up without the agent being asked to, and
`timeline_tasks` stays the agent's explicit, richer way to the same place.

**The route is the one each agent lets Tsumugi rely on.** Claude Code and
OpenCode tell the work host of each call of their plan tools from the hooks and
plugin Tsumugi already runs, as the call ends. Codex and Antigravity are read
from their transcripts, by the same readers that show the conversation, as the
hooks that do run tell the work host a turn is ending or a model call is
beginning; the transcript is what the agent did, whatever hooks ran. Pi has no
plan tool to follow and is out of scope, as is any agent Tsumugi has no hook or
transcript for.

**A mirror is the agent's list, not a second plan.** It is one tree on the
timeline, kept apart from the agent's own tasks by a reserved id prefix that
`timeline_tasks` refuses, so no schema changes. A plan tool that writes the
whole list replaces the tree, and the work host records only what differs from
the tree as it stands, so an unchanged list adds nothing to the journal and a
task still in the list keeps its history. A plan tool that creates, changes or
deletes one item changes just that task. A task the agent cancelled or deleted
is left out. Calls made inside an agent's subagent are not the session's plan.

**An explicit timeline wins, entirely.** From the session's first
`timeline_tasks` call the mirror stops, and the call retires the mirror's tree
in the same step, so the plan the agent wrote on purpose is the only one and no
work is shown twice. A timeline that holds a mirror is not empty.

**Reporting settles the timeline.** When a session reports how its work ended,
the work host settles its whole timeline, mirrored tasks and the agent's own
alike: the summary becomes the note of each tree's top task it settles; on
success, every task not completed is completed; on failure, the tasks in
progress are blocked with the summary as their reason, and tasks not started
stay as they are, since nothing was done to them. A report that is refused
changes nothing.

**Task sessions are reminded at their stop.** A task's leader, a supervised
worker that has not reported, and a session working a local issue are held
once, as the agent's stop hook runs, when the timeline is empty, and once when
a task is left in progress by a turn that recorded nothing; each is its own
reason and each is given once per session. The hold is bounded and fails open
like the other holds at the stop hook, and it is not made while the worker is
owed a report instead, which says more and settles the timeline itself. An
ordinary session is never held for its timeline. The reminder given with each
prompt while the timeline is empty is given to every agent whose hooks can add
to a prompt: Claude Code, Codex and Antigravity. OpenCode and Pi have no such
hook Tsumugi can rely on, and go without.

**A child session's lifecycle stays where it is kept.** The sessions a session
opened, how each stands as a supervised worker, as the session of a local issue
or as the leader of a queued task, are already recorded by the opener each
points to, the supervision record, the issue and the requester. Nothing about
them is copied into the timeline; a parent's timeline can later be summed with
its children by reading those records.

## Alternatives considered

- Keep asking in prose, with a stronger prompt. It is what already fails to
  hold for agents that follow it loosely, and it cannot notice a plan that
  went stale.
- Read every agent's transcript, hooks or not. It is one route for all, but it
  makes Claude Code and OpenCode wait for a turn or a poll to show a task that
  their hook can show the moment it is written.
- Rely on a hook around Codex's plan tool. Whether it runs there is not
  something Tsumugi can verify across Codex's releases, and a mirror that
  silently stops is the failure this replaces.
- Mark mirrored tasks in the journal and the database with a source, and show
  both sources side by side. It needs a migration of every user's database and
  shows one piece of work twice; the reserved prefix tells them apart
  already.
- Merge the agent's own list into the tasks it recorded explicitly. The two
  have different ids, weights and structure, so a merge guesses which tasks are
  the same, and a wrong guess loses what the agent said on purpose.
- Settle only the tasks in progress when a session succeeds. The report says
  the work is done, so a task left not started is a stale one, and the timeline
  would stay unfinished beside it.
- Mark tasks not started as blocked when a session fails. They were not tried,
  so blocked would say something that was not so.
- Hold every session at its stop until the timeline is current. A conversation
  with no steps would be held for nothing, and nothing would bound it.
- Link each timeline task to the child session that works it. Tasks are an
  agent's own words and no tool says which child a task is for, so the link
  would be a guess; a session's children are known without it.

## Consequences

- A session whose agent plans fills its timeline whether or not it was told to,
  and a stale mirror heals at the agent's next full list.
- A session that does both shows only what it wrote with `timeline_tasks`,
  from then on.
- A worker's timeline ends consistent with its report, so a finished session
  does not show work in progress.
- A task leader or worker that ends a turn with nothing recorded, or an old
  task still in progress, is asked once; one that records nothing after being
  asked is not asked again.
- Codex and Antigravity show their plan only as their hooks run, a little
  after it was written, not as it is written.
- Pi's timeline, and the prompts of OpenCode and Pi, are as before.
