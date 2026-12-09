# Hold an agent at its stop hook while a message waits for it or a worker owes its report

Status: Accepted

## Context

A message reaches an agent through its own way of hearing from outside, which
works while the agent is idle or between its turns. One that arrives as the
turn ends, or an agent that ends its turn having done work but told its
supervisor nothing, is found only by the next prompt, a poll, or a supervisor
reading the console. The supervisor is told that the worker stopped, not what
the worker would have said.

Claude Code, Codex and Antigravity run a hook as a turn ends that can keep the
agent going with a text of the hook's choosing. Antigravity's already hands the
agent the messages waiting for it that way. Each says whether the turn it ends
was itself kept going by a hook, so a hook can tell that it is asked again.

A turn the user interrupts and a turn that fails run no such hook, or a
different one, and a stop hook that held the agent when the work host cannot be
reached, or for ever, would trap the agent in a session no one can leave.

## Decision

As the stop hook of any agent that has one runs, the work host may hold the
agent: keep its turn going, giving it as the reason the messages waiting for
it, handed over and so taken as delivered, in the form Antigravity's hook
already used; or, when none waits, once for each session, the reminder that a
supervised worker which has neither reported nor asked its opener owes one of
the two before it ends its turn.

A hold is always bounded and always fails open. The reminder is given once per
session and not to a turn a hook already held; the messages are given only up
to a few holds in a row, which a new turn begins afresh. A hook that cannot
reach the work host, or is not answered at once, holds nothing and says
nothing. What a hold needs to remember is kept in the work host's memory, not
its database: a work host that restarts forgets it, and what is forgotten
costs one more reminder, never a held agent.

A turn that is not a plain end is not held: one the user interrupted, one that
failed, and a worker whose stop is not its own, because it asked its opener, a
worker it opened is still at work, or work it started still runs behind the
turn. The leader of a task is not given the reminder, as it ends turns to wait
for the sessions it opened and the task's own end tells its requester. A hold
tells the work host nothing of a turn ended, since the turn goes on.

## Alternatives considered

- Leave the messages to each agent's own way of hearing and the supervisor to
  read the console. A message that arrives as a turn ends waits for the next
  prompt, and a worker that stopped silently costs its supervisor a turn of
  its own to find out and ask.
- Hold a worker at every stop until it reports. A worker that waits on the user
  or has nothing to report would loop, and nothing would bound it.
- Remind the leader of a task as well. Its turns end in waiting for its
  workers, so it would be held at each one.
- Keep the hold's state in the database. It would outlive a restart, which
  only saves one reminder, and needs a migration of every user's database.
- Tell the agent through standard error and an exit status in place of the
  hook's JSON. Agents differ in what each takes it to mean, and a failing hook
  is how an agent comes to hold itself up.

## Consequences

- A message that arrives as a turn ends reaches its recipient without waiting
  for a prompt, whichever of the three agents it runs.
- A supervisor hears what a worker has to say, or that it needs an answer,
  before it hears that the worker stopped.
- A worker that needs nothing said can end its turn again at once.
- An agent that has no stop hook, or whose hook never runs, is as before.
