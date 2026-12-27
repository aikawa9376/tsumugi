# Let an agent set itself a one-time wake-up that takes effect at once and goes once delivered

Status: Accepted

## Context

An agent that means to go on later sets a timer of its own, which lives in its
conversation and goes with it, so work meant to start at a time waits until the
user asks for it. The work host's schedules outlive conversations and restarts,
but they repeat, and are made paused for the user to allow.

## Decision

An agent can set a one-time schedule that wakes itself and nothing else. It
takes effect as it is made, without the user enabling it, and is removed in the
step that delivers it.

## Alternatives considered

- Make it paused, as other schedules are. The user would have to be there to
  enable it, which is when nothing needs to wake the agent for them.
- Let an agent make any schedule that takes effect at once. It could then start
  repeated work, elsewhere, that the user never allowed.
- Leave it to the timer of the agent. It ends with the conversation.
- Keep a delivered one for the user to look at. The list would fill with
  wake-ups that are never due again.

## Consequences

- A wake-up costs the agent that set it one turn, and reaches no other.
- The user finds a wake-up that is still to come among the schedules and can
  delete it.
- How many an agent holds at once is bounded by the work host, since nobody
  approves them one by one.
- One that could not be delivered is kept, paused, so that it is not lost
  without a word.
