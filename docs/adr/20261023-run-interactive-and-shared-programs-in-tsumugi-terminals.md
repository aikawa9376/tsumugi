# Run interactive and shared programs in Tsumugi terminals

Status: Accepted

## Context

Sessions need to try programs and sometimes need the user to see or interact
with them. Hidden multiplexer sessions cannot be observed or operated by the
user through Tsumugi.

## Decision

Programs needing ongoing interaction or the user's view or input run in
Tsumugi terminals, which sessions can operate. Short, one-off commands can use
the agent's ordinary command tools.

## Alternatives considered

- Use a separate multiplexer for interactive programs. The user cannot see or
  step into them through Tsumugi.
- Run every command in a Tsumugi terminal. Routine reads and checks create
  unnecessary terminals for the user.

## Consequences

- The user can see, operate and stop shared programs in Tsumugi.
- A terminal is not an agent session and does not start or message sessions.
