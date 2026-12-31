# Queued messages

A message sent to a session through Tsumugi while its agent is working is not
lost in the turn under way: it waits, is listed where the session is shown,
and can be sent at once.

## Who keeps the queue

Claude Code keeps its own queue and takes it in at its next step; Tsumugi
lists what Claude Code says waits there. When Claude Code says only that
something left the queue, not what, a message you typed is taken to have gone
before a background task's notice, and the turn that follows tells which one it
was. A message typed before that one no longer waits.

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
If the host cannot save a queue change before sending, the messages stay
queued. **Send now** reports the error.

## Cancel or edit

In the new desktop window and on Android, a supporting host lets you
cancel one waiting message permanently or tap its text to edit it in
place. Its position and attachments stay with it. Clearing the text
cancels a message without attachments. Claude Code owns its own queue
and offers neither action here.

From the first change, delivery waits at that message until you save,
discard the change or disconnect. Click away, press Enter on desktop
or tap Done on Android to save. On desktop Shift+Enter adds a line and
Escape discards changes. If delivery won the race, your edits are
appended to the draft.

A message being delivered or moved to a side chat cannot be taken back.
If it has already left, you are told. A failed save leaves it queued.

## Sending now

**Send now** uses Claude Code's own shortcut. With Codex, Pi, OpenCode
and Antigravity, it sends queued text together at the next step of a
working turn when the input is available. Otherwise it stops the turn
first, including for attachments and commands. At an idle prompt it
sends directly. A shell or slash command goes alone.

A dialog or a failed stop leaves the messages queued. If typing may have
started, Tsumugi reports the uncertainty and does not retry the batch.
Cursor CLI has no **Send now**.

In the desktop window, using the queue leaves the prompt in its current
mode. While the window sends a queue or starts a side chat from it,
the other action is unavailable for that queue.

## Tests

- sending_now_and_starting_a_side_chat_exclude_each_other
- the_queue_handles_mouse_down_and_disables_both_actions_while_busy
- ordinary_text_steers_only_at_a_working_input
- what_waits_in_claude_code_s_queue_is_what_the_user_typed_and_has_not_been_taken_in
- blank_rows_below_the_input_do_not_interrupt_a_working_turn
- antigravity_steers_with_the_alternate_key_by_default
- queue_submit_preserves_modifiers
- queue_words_explain_steering
- side_chat_claim_excludes_delivery_and_restores_the_same_position_on_refusal
- a message being turned into a side chat is still queued after the work host stops
