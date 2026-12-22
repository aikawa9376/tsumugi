# Hold a start an account has little usage left for, and let the user choose how it goes on

Status: Accepted

## Context

The queue and the sessions that open sessions start agents while nobody
watches. One that starts on an account near its usage limit fails partway, and
several of them use up the account the user meant to work with. The user is
often away from the machine, with only a phone.

## Decision

What Tsumugi starts by itself, or for a session, waits while the account it
would run on has less usage left than the user wants kept. The work host keeps
the held start and asks the user whether to start it from another profile,
start it anyway or wait for the limit to reset. The user may settle the answer
beforehand. What the user starts by hand is never held, and neither is a start
on an account whose usage is not known.

## Alternatives considered

- Switch to another profile without asking. Another agent or model costs and
  works differently, and the user finds out only from the result.
- Refuse the start and tell the opener. A queued task has no opener, and an
  agent told no tries again or gives the work up.
- Keep the opener's call waiting until the answer. A limit takes hours or days
  to reset, longer than an agent's call or a run of the work host lasts.

## Consequences

- A session that opens another may be told that it is held, and hears later
  that it started.
- The work host reads an account's usage while a start on it is waiting to be
  judged, though no window shows it.
- Held starts outlive the work host.
