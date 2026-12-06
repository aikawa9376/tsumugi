# Let a paired phone read the issues, add new ones and edit open ones, and leave running them to a bot

Status: Accepted

## Context

A user away from the work machine wants to see what is waiting to be done and
what is running, and to jot down a new request. Running an issue means
choosing a profile, a model, a leader and workers, and it spends the user's
agent usage; the phone has no good place to make those choices.

## Decision

A paired phone reads the work machine's issues and project tasks, each with
the number a person types to name it, as part of the work the host already
tells it, and it can save a new issue for a project or for a directory and
change the title and request of one that is still open. Both take images,
which go through the pasted-image path as a message's do and are named in the
request by their paths.

It can also take an issue off its lists, as a person does in the window. It does not start, queue, cancel, close or delete an issue. To have one worked,
the user tells a project's bot, which starts it on the work machine.

The phone's status view is made on the phone from the same work, not asked of
the host.

## Alternatives considered

- Let the phone start and queue issues too. It would need the launch choices
  the window makes, and a stray tap would start a run that spends usage.
- Give the phone an ask of its own for listing issues. The work it receives
  holds the issues already, so a second source could only disagree with it.
- Refuse every other ask of a phone at the work host. A paired phone is
  trusted as any window is; the phone's core offering only these is enough,
  and a refusal list would have to follow every ask the phone's other
  features use.

## Consequences

- An issue saved from the phone is saved once, even when the answer is lost
  and the phone asks again, because it is named by an id the phone chose.
- A user tells a bot "do issue 12" and means the issue the phone showed.
- An edit changes only what the window's edit changes, through the ask the
  window uses, so a work host that edits for a window edits for a phone.
- The phone cannot undo an issue it saved.
