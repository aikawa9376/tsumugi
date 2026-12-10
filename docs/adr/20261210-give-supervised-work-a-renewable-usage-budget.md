# Give supervised work a renewable usage budget

Status: Accepted

## Context

A supervised session can keep consuming tokens while its supervisor waits.
The work host already reads conversation usage and tells supervisors when
their workers stop. Usage arrives after the agent has taken input and can
arrive while a turn is still running.

## Decision

Give supervised workers and task leaders an optional budget fixed for the
session. A reached limit stops automatic continuation and tells the people
and sessions supervising the work. An explicit continuation grants another
budget of the same size from current usage. Evaluate usage from observations
of the conversation, pricing it only when its model has a known rate.

## Alternatives considered

- End the session at its limit. This would make resuming rely on an agent's
  ability to restore the conversation and would take the console away from
  the user at the moment they need to decide.
- Apply a cumulative cap to the whole project. A project can contain work
  for different tasks at the same time, with different supervisors and
  decisions about continuing.

## Consequences

- The host retains the budget and the decision to stop across restarts.
- A limit takes effect as usage becomes observable. The amount already
  spent can exceed the budget.
