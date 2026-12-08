# Answer a Claude Code question from a phone by pressing its dialog's keys

Status: Accepted

## Context

A phone shows a session from what the work host knows of it and leaves a
question the work host cannot answer to a window
(show-a-session-on-a-phone-from-what-the-work-host-knows-of-it-and-answer-it-by-typing-into-its-terminal.md).
Claude Code's questions with options are the one such question whose options
the work host can hold: the call is in the conversation it reads, and the
window draws it as a card of numbered options. Claude Code does not always
write a call that waits on the user into that conversation before the user
answers, and the hook that runs before the call tells the work host of it
whole
(learn-what-a-session-asks-and-does-from-the-hooks-its-agent-runs-and-draw-its-console-from-its-terminal-alone.md). A phone that says only "answer
at a window" for it leaves the user to find a desktop for a choice among a
few words. A call may hold several questions, and a question may take several
options; Claude Code's dialog answers those with more than one key: it ticks
options one by one and moves from question to question before it submits.

## Decision

A phone draws every question with options a session of Claude Code waits on,
from the conversation, completed by the call its hook told the work host of
while the conversation lacks it, and answers all of the call's questions at
once. The
work host presses the keys of the session's own dialog for each question in
turn, the option's number or the user's own words, and submits the dialog at
the end. The phone has no key of its own to send: it says what was chosen for
each question and the work host decides which keys that is.

## Alternatives considered

- Answer through a hook that waits for the user. Rejected for the reason the
  phone's decision gave: the agent's own dialog would be hidden from every
  window while it waits.
- Read the call from the conversation alone. Claude Code leaves a waiting call
  out of it at times, so the phone would say "answer at a window" for a
  question it could show.
- Type the chosen label as a prompt. The dialog holds the keys while the
  session waits, so a prompt typed there is not an answer.
- Leave the questions that take several options or come several at a time to
  a window. It keeps the phone simple, and leaves the user unable to unblock
  the agent away from the desk for most of the questions agents ask.
- Send each question's answer as its own ask. The dialog moves on after each,
  so a second answer could press into a question that is no longer there, and
  a half-answered dialog would wait with nobody to finish it.

## Consequences

- The keys pressed are the ones the dialog draws, so the answer breaks with
  Claude Code's dialog as the other typed answers do, and is refused where the
  session no longer stands in the wait it was drawn for.
- A phone and a window can still answer the same question; the first answer
  reaches the agent.
- The call comes to the phone as the last message of the conversation, so a
  phone and a window that read the conversation need no change to draw it.
- A session started before its plugin held the hook has its question drawn
  only when the conversation holds it.
- A work host that only knows the earlier ask can answer a single question
  that takes one option and nothing else.
