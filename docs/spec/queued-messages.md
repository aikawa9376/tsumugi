# Queued messages

A message sent to a session through Tsumugi while its agent is working is not
lost in the turn under way: it waits, is listed where the session is shown,
and can be sent at once.

## Who keeps the queue

Claude Code keeps its own queue and takes it in at its next step; Tsumugi
lists what Claude Code says waits there.

For Codex, Antigravity, Cursor CLI, OpenCode and Pi the work host keeps the
queue. A prompt sent to such a session while it works, from a phone or a
window, waits there with its images, as do further prompts while some still
wait. What is typed into the session's console goes to the agent as before,
as do the prompts Tsumugi sends on its own: reports, schedules, Slack
messages and review feedback. A command session has no queue.

## Delivery

The host sends the waiting prompts first in, first out, one a turn, only
once the session's turn has ended and its screen shows an idle prompt, even
with work still running behind it. A question, a permission or any other
dialog holds them back. So does a turn that failed: a new message then goes
to the agent at once, and the rest follow when its turn ends.

The queue outlasts a restart of the work host and is dropped when its session
ends. A prompt whose typing could not be confirmed is not typed again.

## Sending now

**Send now** makes the agent leave what it is doing and take in everything
waiting. For Claude Code it presses Claude Code's own key for that. For a
queue the host keeps, it presses the agent's key that stops a turn and, once
the agent shows its prompt, sends the waiting prompts as one, with a blank
line between them; a shell or slash command is sent on its own, and the rest
stay queued. If the agent does not stop, the queue is kept and the failure is
said.

Cursor CLI has no key that only stops a turn, so its queue is listed without
**Send now**.
