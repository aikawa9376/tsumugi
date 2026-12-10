# Carry active questions in the session-state stream

Status: Accepted

## Context

The phone's background watch knows which sessions need attention. The work
host already identifies which choice the terminal can answer and ties it
to its wait, as
[Identify a waiting choice on the work host before answering it](20261210-identify-a-waiting-choice-on-the-work-host-before-answering-it.md)
records. The host currently sends that question to clients watching the
conversation.

## Decision

Carry the active question in the session-state stream for subscribers that
can read it. Use the same host-owned question and wait as the conversation
and answer it through the same guarded path.

## Alternatives considered

- Open a full work connection and watch the conversation for each alert.
  Fetching a work snapshot and transcript uses more battery and data, delays
  the alert's actions and adds connection handling to the service.
- Read the question when an alert's button is pressed. The alert needs the
  options to draw those buttons.

## Consequences

- The phone can offer answers from the notification shade using its
  background subscription.
- The host keeps questions current for waiting sessions while a capable
  subscriber listens, including when no window shows those sessions.
- Answering permission dialogs from the shade remains a separate decision.
