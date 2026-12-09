# Learn how a session stands from its status report and the hooks it runs for Tsumugi

Status: Accepted

## Context

The window has to know, per session and for any agent, whether its program is
working, waiting on the user or done, also while no window is attached.
Programs report this themselves with the OSC 7501 program status protocol,
Claude Code, Pi and OpenCode among them, and the felis daemon keeps each
session's reports. A report stands until the program sends the next one.

A report tells less than the screen at times. One of working says nothing of a
request the agent shows the user. One that the turn ended says nothing of
subagents or shells the agent left running, whose end starts a new turn, nor of
a turn that begins with no prompt of the user's, which no one reports, nor of
a request the agent makes in that turn. A report can also never come, as when
the turn ended and the program was reset, and the screen then has to be
watched for long enough to be sure, so a supervisor hears of a stop late or,
when the program's wording changed, wrongly.

Claude Code and Codex run commands as a turn ends, as they are about to ask
for permission and as they fail. Antigravity runs one as a turn ends or fails,
and has none for a dialog or a request for input. Such a command can tell the
work host through its socket, which writes nothing into the terminal the agent
draws on.

## Decision

How a session stands is the program status the felis daemon holds for it, as
its program reports it, set right at once by what the agent's own lifecycle
hooks tell the work host: that its turn ended, that it failed, that it waits
on a permission, for each agent that has a hook for it. A hook is told where
the work host is, not written into the terminal, and it never holds the agent
up: a work host that is away is passed over. What an agent has no hook for, as
Antigravity has none for a dialog, is left to the screen.

The screen and the transcript win over a report where they show what neither
a report nor a hook can say: a request that asks the user, on the screen or in
the transcript; a turn working on the screen after the one before it ended;
and work still running behind a turn that ended, showing the session in the
background. They are also all there is to read for an agent that has no hooks,
for a hook that never ran, and for a stop that tells nothing, such as the user
interrupting a turn. A report of working that the screen has long contradicted,
with the agent at its prompt, is taken as lost.

## Alternatives considered

- Learn it from the report and the screen alone, as before. A stop is known
  only when the report arrives or the screen has read idle for long, and a
  change in an agent's wording shows as a wrong state.
- Learn it from hooks alone. A turn the user interrupts runs no hook, some
  agents have none, and work left running behind a turn is not told by them.
- Have the hooks write reports of their own into the terminal. They would be
  Tsumugi's guess at what the agent says of itself, written into a screen the
  agent draws on, where a second source of reports would contradict the
  first.
- Read the state from Claude Code's list of sessions. It reports little, and
  nothing for other agents.
- Have Tsumugi keep the state. A change while Tsumugi is closed would be lost.
- Hold a report as true until the next one, whatever the screen shows. A
  working report the agent never followed up would hide that it waits on the
  user, a turn begun by a notification would show as done, and a session left
  running work would show as done.
- Report a turn's start from more hooks Tsumugi installs. A turn can begin from
  too many sources, notifications, monitors, schedules and messages among
  them, for hooks to name each.
- Learn the work running behind a session from its screen alone. Claude Code
  counts the subagents there with those that finished.
- Learn it from its transcript alone. It tells when each subagent ends, but
  not each shell.

## Consequences

- A supervisor hears that a worker's turn ended, failed or waits on a
  permission as the agent says so, not once the screen has been read for long
  enough.
- An agent shows its state once it reports OSC 7501 or runs the hooks; for one
  that does neither, its screen is all there is to read.
- Any program in a session or a terminal can report its state.
- The screen and the transcript of a session reporting working, done or idle
  are still read.
- The terminal has to answer a program's query for the protocol, which felis
  does.
