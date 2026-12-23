# Start a bot on a GitHub event the host already reads, and keep what it does on the work machine

Status: Accepted

## Context

A bot starts by itself only at a time of a schedule. The work host already
reads review comments and failed checks of the pull requests whose branches
are checked out, for the user to hand to an agent. While the user is away
nobody hands them over, though finding the cause needs no decision of theirs.
What a review says and what a check prints is written by others, and an agent
that acts on it unattended can be led by it.

## Decision

A project can name a bot for an event the work host observes from outside. The
event queues an ordinary task of the project, led by that bot. Nothing starts
until the user turns it on.

- The event comes from what the host already reads. A trigger adds no reading
  of its own on a timer.
- What identifies an event is recorded in the step that queues its task, so an
  event starts work once however often it is read.
- The task and every session opened under it are bound by the work host: it
  refuses them each of its own ways to deliver work outside the work machine,
  and starts them without the credentials and servers for others. The binding
  stays with a session when it is resumed.
- The user delivers what a run drafted.

## Alternatives considered

- Hand the event to the bot's Home Chat. It would mix unattended work into the
  user's conversation, and binding that session would bind the user's own work.
- Tell the agent in its prompt to publish nothing. The text it works on comes
  from others and can say otherwise.
- Let a trigger be a schedule that looks for events. Each would read GitHub on
  its own, and a due time cannot say which event was handled.
- Receive webhooks. The work machine would need an address GitHub can reach.

## Consequences

- An event is seen no sooner than the host's own reading of it.
- A pull request nobody has checked out on the work machine starts nothing.
- Another source of events can be added beside GitHub without changing how a
  run is queued, bound or reported.
- The binding is no sandbox: a program that sets out to find the user's
  credentials on the machine can. Closing that takes isolation of its own.
- Stepping into a run does not lift its binding: delivering takes a session or
  an action of the user's own.
