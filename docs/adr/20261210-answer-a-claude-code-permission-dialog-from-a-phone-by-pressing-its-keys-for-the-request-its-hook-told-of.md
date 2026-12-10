# Answer a Claude Code permission dialog from a phone by pressing its keys for the request its hook told of

Status: Accepted

## Context

A phone leaves a permission dialog to a window
(answer-a-claude-code-question-from-a-phone-by-pressing-its-dialog-s-keys.md
did the same for questions until it could hold them). A permission dialog is
the question an agent asks most often, and a user away from the desk leaves the
agent stopped until they are back. Claude Code's `PermissionRequest` hook runs
as the dialog opens and gives what the dialog asks about: the tool, what it is
given and the answers the dialog offers to remember. The work host takes the
hook today as the name of an event, and the hook gets a few seconds from the
agent before it lets the dialog stand
(learn-what-a-session-asks-and-does-from-the-hooks-its-agent-runs-and-draw-its-console-from-its-terminal-alone.md).
An answer allows a tool call, so a wrong one costs more than a wrong answer to
a question: it may run a command the user never saw.

## Decision

The `PermissionRequest` hook of Claude Code tells the work host what the
dialog asks about and returns at once, as it does today. The work host keeps it
as the session's pending request, numbered, for as long as the session waits on
that dialog, and sends it to the phones that watch the session. A phone shows
the request whole and answers allow once, deny, or, where the dialog offers it
and the request is not a dangerous one, allow for the session. The work host
presses the key of the session's own dialog for the answer, and only after it
has read the dialog off the session's screen and found it to be the one the
request names. An answer names the request and the wait, and takes it: a
second answer, or one for a request the session has left behind, is refused.
A phone asks for a second confirmation before it allows a request the work host
judges dangerous.

Only Claude Code's dialog is answered. Codex's stays at a window.

## Alternatives considered

- Answer through the hook, which holds the agent until the phone answers. A
  hook that waits longer than the agent gives it is let go, and for all of the
  wait the agent's own dialog would be hidden from every window. Rejected for
  the reason the question answer gave.
- Press the key for any session that waits on a permission, trusting the wait
  number alone. A dialog that follows another one in the same turn or one
  answered at a window meanwhile would take the answer for the previous
  request. Rejected: the dialog on the screen has to be the one named.
- Offer allow for the session beside every request. It makes one tap allow
  the whole class of command from then on, so it is left to the dialog's own
  judgment of what to offer, and withheld from what looks destructive.
- Leave dangerous requests to a window. The user is as far from the window as
  from any other request, and sees the command whole on the phone; a second
  confirmation is the cost of an approval a tap away.
- Drive Codex's dialog the same way. Its dialog's rows and keys are not
  pinned by anything recorded here, so a key pressed for it could mean
  something else.

## Consequences

- The agent's dialog stays open in every window while a phone decides, and the
  first answer from a window or a phone reaches the agent.
- The keys pressed are the dialog's, so the answer breaks with Claude Code's
  dialog as the typed answers do, and is refused rather than guessed when the
  screen does not show what the request names.
- A dialog the hook did not tell the work host of, such as one a session that
  started before this change opened, is answered at a window.
- A work host that does not speak the answer is never sent one, and a phone
  that does not speak the request is sent none and leaves the dialog to a
  window.
- The request is carried as its own shape, not as a message of the
  conversation, so a later answer from a notification can use it as the phone
  does.
