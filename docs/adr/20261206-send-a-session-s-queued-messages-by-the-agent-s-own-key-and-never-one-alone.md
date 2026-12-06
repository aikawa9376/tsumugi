# Send a session's queued messages by the agent's own key and never one alone

Status: Accepted

## Context

A message sent to Claude Code while it works is queued: it is taken in at the
agent's next step, which may be a long way off when the agent waits on a
background task. Claude Code draws a key under a queued message that sends it
now. Pressed, the agent leaves what it is doing and takes in every queued
message at once. It has no key for one message alone, and it keeps no queue
that a client could reorder.

## Decision

Sending queued messages now is Claude Code's own key, pressed in the session
by the work host, and it sends all of them. Tsumugi lists what is queued, read
from what the agent records of its queue, but offers no way to send, reorder
or remove one message.

## Alternatives considered

- Keep a queue of Tsumugi's own and type each message when the agent is
  ready. Tsumugi would then have a second queue beside the agent's, which can
  disagree with it and must survive restarts, to offer an ordering the agent
  itself does not.
- Interrupt the agent and type the one chosen message. The other queued
  messages would still be taken in, in front of or behind it, so one message
  is not sent alone either.

## Consequences

- A "send now" that takes a message in earlier also takes in the ones queued
  behind it, and the interface says so.
- Sending now is offered only for an agent that has such a key, and only while
  its screen shows a message waiting.
