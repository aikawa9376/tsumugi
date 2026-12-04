# Answer a Claude Code question from a phone by pressing an option's number

Status: Accepted

## Context

A phone shows a session from what the work host knows of it and leaves a
question the work host cannot answer to a window
(show-a-session-on-a-phone-from-what-the-work-host-knows-of-it-and-answer-it-by-typing-into-its-terminal.md).
Claude Code's questions with options are the one such question whose options
the work host already holds: the call is in the conversation it reads, and the
window draws it as a card of numbered options. A phone that says only "answer
at a window" for it leaves the user to find a desktop for a choice among a
few words.

## Decision

A phone draws a question with options from the conversation, and answers a
single question of Claude Code that takes one option by asking the work host
to press that option's number in the session's own dialog, or its number for
writing one's own and the text. Any other question or permission dialog stays
a wait on the user, answered at a window.

## Alternatives considered

- Answer through a hook that waits for the user. Rejected for the reason the
  phone's decision gave: the agent's own dialog would be hidden from every
  window while it waits.
- Type the chosen label as a prompt. The dialog holds the keys while the
  session waits, so a prompt typed there is not an answer.
- Leave every question to a window. It keeps the phone simple, and leaves the
  user unable to unblock an agent away from the desk.

## Consequences

- The number pressed is the one the dialog draws, so the answer breaks with
  Claude Code's dialog as the other typed answers do, and is refused where the
  session no longer stands in the wait it was drawn for.
- A phone and a window can still answer the same question; the first answer
  reaches the agent.
