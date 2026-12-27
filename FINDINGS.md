# Window state fault hunt

Base `7ef5357d`. Static inspection only. Paths below start at `crates/core/src`
unless otherwise noted. No builds or tests run.

## A prompt can accept a permission request

**Unintended approval during composition, fixed in `539eab00`.**
At `prompt/send.rs:126,217` a working session could begin waiting for
permission between taking the prompt and receiving the composed keys.
The initial check passed and the window typed the final Enter into the
dialog. Check the original session again before handing off the keys and
restore the message if the agent now takes every key. Filter
`a_permission_request_during_composition_does_not_receive_enter`.

**Unintended approval after handoff, left for window.** Local Claude
prompts bypass the host queue. At `crates/window/src/panes/typing.rs:421-441`
the window can receive the permission update during pane attachment or
while waiting for bracketed paste. At lines 69-90 a picture can add ten
seconds of waiting before the remaining keys go out. The check for an
exited pane does not detect a live dialog. Check the target after waits
and before typing Enter. Distinguish partial input from an untouched
prompt when returning it.

## Leaving a Git prompt can redirect its contents to an agent

**Unintended disclosure, left.** Start a commit message under a local
session, send it, and click the sidebar while the window awaits the
editor at `crates/window/src/panes/typing.rs:240,267`.
`crates/window/src/sidebar.rs:86` sends Focus, which clears the intended
operation at `update.rs:260-269`. The pending send at `prompt/send.rs:85`
has kept no record of it. When PromptTaken arrives at typing.rs:291,
`prompt/send.rs:100-145` composes the commit text for the agent. A GitHub
thread reply similarly becomes a general comment at `prompt/github_write.rs:336`.
Pin the operation and tab when requesting the text and restore the
draft if either changed before the editor answered.

## An empty base cannot reset the comparison

**User-visible, left for window.** Choose a base, press b again, erase the
ref and send, as described in docs/spec/details.md:329-332. At
`crates/window/src/panes/typing.rs:253-264` empty input goes to a session
as Ctrl+Enter and then becomes PromptEmpty. On a draft it just becomes
PromptEmpty. Neither reaches `prompt/base.rs:69`. The test at
`details/panel/tests/history.rs:230` injects PromptTaken directly. Pass
empty text through to PromptTaken for a base edit and skip the forwarded
key.

## Rejected branch input disappears

**User-visible data loss, fixed in `8c0e6194`.** Paste a blank line followed
by a name. The window takes and clears the nonempty buffer at
`crates/window/src/prompts.rs:410`, then `prompt/branch.rs:72-74` refuses
the blank first line and loses the rest. Restore the input with the
notice. Filter `a_blank_first_line_does_not_lose_the_branch_name_below_it`.

## Switching machines loses unread marks

**User-visible, left.** Mark an idle session on A unread and show a different
session on B. At `settle.rs:247-250`, `tree.rs:1465-1481` and
`completion.rs:91-114`, only B's tree survives the update of the shared
marks. A disappears from the title count without being viewed again. With
matching IDs a mark can instead apply on the other machine. At
`update.rs:651` the mark action discards the environment. Keep completions
per environment, update each with its own listing, use each row's own
marks on the board and sidebar and sum the counts for the title.

## About can describe a different machine

**Wrong task, fixed in `0a154d2b`.** When a remote session runs in a
directory also used for a local task, `settle.rs:476-499` took the local
title. Use the Details environment for both session and task. Filter
`about_names_the_task_on_the_sessions_own_machine`.

**Wrong profile name, left.** At `settle.rs:487`, `details/facts.rs:235`
and `profiles.rs:470-480`, the window's own settings override the
session's stored profile name. Give the same profile ID and agent with
default login distinct names on two machines. About shows the local label
for the remote session. Share the remote settings lookup used for usage
limits with the profile display, avoiding another parse per message.

## Queue failures move to the next message

**User-visible and retained errors, fixed in `84d051e0`.** At
`prompt/queue.rs:101-132` on the base, send the first queued prompt, receive
a new queue listing, then receive the failure via
`crates/window/src/panes/typing.rs:459`. The error attached to the new
head and could reappear whenever the same text was queued again. Capture
the conversation, ID when available and text at dispatch. Discard the
association when the head leaves, keeping the send busy until answered.
Filter `a_late_failure_belongs_only_to_the_message_sent`.

## Files read whole

New in this pass, relative to `crates/core/src`. Braces expand to files.

- `{update,settle,scenario,testing,completion,chrome/status_line,prompt}.rs`
- `prompt/{send,queue,queue/tests}.rs`
- `prompt/{base,branch,chips,drafts,fix_request,github_write,images,pull_request,tab,tests}.rs`
