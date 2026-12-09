# Offer the agent's own suggested prompt first and the rest from a one-shot run of a profile the user chooses

Status: Accepted

## Context

The phone is typed on with thumbs. After a turn ends, the next prompt is often
short and predictable, so a few taps beat typing. Claude Code already draws a
suggested next prompt in its input box, at no cost to us. It offers one only,
and other agents offer none.

## Decision

After a turn ends, the phone offers the agent's own suggested prompt first,
which the work host reads off the session's screen without touching the
session. More follow-ups, if the user switched them on, come from one run of an
agent's non-interactive mode, started through a profile the user chooses and
given the last assistant message. A suggestion is only text for the input
field; nothing is sent until the user sends it.

Reading is on demand: the host reads suggestions only for the sessions a client
asks for, and runs the agent once for a turn that ended, never for every
session and never as the user types. The user turns suggestions off as a
whole, which stops both the reading and the runs.

## Alternatives considered

- **Always generate every suggestion with a model.** Costs tokens for every
  turn of every session, and ignores the one Claude Code already made for
  free.
- **A direct client of a model provider's API.** It needs credentials of its
  own beside the user's profiles, and a second way to bill and log in.
- **Resume the session with a suggestion request.** It touches the
  conversation the user is working in and costs its whole context.

## Consequences

- The cost of the extra suggestions is the user's choice of profile and model,
  and is none while no profile is chosen.
- An agent that shows no suggestion of its own offers only what the run
  makes.
- A change in how Claude Code draws its suggestion makes the first one go
  missing; the others and the rest of the app are not affected.
