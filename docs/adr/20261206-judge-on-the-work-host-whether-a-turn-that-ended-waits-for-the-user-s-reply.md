# Judge on the work host whether a turn that ended waits for the user's reply

Status: Accepted

## Context

A program reports that its turn ended the same way whether it asked the user
something in words or only told what it did. Showing both as waiting on the
user fills the count of what needs the user, and every notification, with
turns that need nothing. A question put in a dialog is not in question: the
program reports it as a request, apart from the end of a turn.

## Decision

The work host judges, for each session whose turn ended, whether the turn
waits for the user's reply, and every window and phone shows that judgement
rather than judging itself. The host reads the end of the session's own
conversation: the turn waits when the agent said so by calling a tool of
Tsumugi's made for it, or, absent that, when the last paragraph of its last
words asks something. Any other turn ended with a report, and is shown as
idle, not waiting.

## Alternatives considered

- Treat every turn that ended as waiting, as before. Reports that wait for
  nothing are counted and notified as needing the user.
- Treat none as waiting. A question put in words, which is how an agent asks
  most of the time, is lost among the reports.
- Judge in each client from the conversation it shows. The window and the
  phone would differ, and a phone shows the conversation of one session only.
- Judge from the last words alone, without the tool. A question without a
  question mark is taken as a report, and the agent has no way to say it
  was not.
- Ask a model whether the last words ask something. It costs a request at
  the end of every turn, to settle what the tool settles for nothing.

## Consequences

- A session's conversation is read while its turn has just ended, for
  every agent whose conversation Tsumugi can read; an agent whose
  conversation it cannot read is never judged to wait.
- The judgement is shared by what depends on the session waiting on the
  user: the badge, the count, and the kind a notification is of.
- A client that does not know the judgement keeps showing every turn that
  ended as waiting, since the judgement is told beside the waits it
  refines and removes none of them.
