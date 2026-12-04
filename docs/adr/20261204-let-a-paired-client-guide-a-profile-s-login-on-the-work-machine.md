# Let a paired client guide a profile's login on the work machine

Status: Accepted

## Context

A user away from the work machine can reach its sessions from a paired phone.
When the account a session uses needs a new login, the agent's program must
renew the login where it keeps that profile's credentials.

## Decision

A paired client can start an agent's own login in the chosen profile on the
work machine. Only the client that started the attempt can see its challenge
and answer or cancel it. Tsumugi keeps the challenge and the reply in memory
for the exchange and excludes them from logs and shared work events.

The work host runs one phone-guided login at a time. The attempt survives a
brief loss of the connection so the user can switch to a browser. It ends on
completion, cancellation, expiry or work host exit.

## Alternatives considered

- Forward the agent's entire login console. Any reader of that console could
  see secrets, and the phone would have to handle the console's input.
- Log in on the phone and copy the account's credentials to the work machine.
  Tsumugi would have to handle durable credentials and write the agent's
  account store on its behalf.

## Consequences

- The user can complete the agent's browser challenge on a paired phone.
- The agent's program still owns the durable login, as described in
  [the profile login decision](20261024-leave-logging-in-to-each-agent-s-program-and-only-name-the-directory-it-keeps-its-state-in.md).
