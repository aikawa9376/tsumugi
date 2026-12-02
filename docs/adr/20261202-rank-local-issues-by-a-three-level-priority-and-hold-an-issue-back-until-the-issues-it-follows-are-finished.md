# Rank local issues by a three-level priority and hold an issue back until the issues it follows are finished

Status: Accepted

## Context

People marked an issue they wanted worked later by typing a `+` at the start
of its title. A mark in the title is no order anything can read: the queue,
the Issues list and a session that works through the issues one after another
all had to guess, and nothing could say that one issue had to wait for
another.

## Decision

Every local issue has a priority of one of three levels, high, normal and
low, normal unless chosen. It is a field of the issue, not words in its
title, so the Issues list, the queue and the commands and tools agents read
issues through all order by it.

An issue can also follow other issues. The queue does not start it while an
issue it follows is neither done nor closed, and the Issues list says what it
is waiting for. Following is a rule of the queue only: a person starting an
issue by hand, or a session working it, is not stopped by it.

The field is called priority, not tier, because a tier already names the size
of a worker's task.

## Alternatives considered

- Keep the `+` in the title. It cannot be read without guessing, cannot be
  set apart from the words of the request, and cannot say what an issue
  waits for.
- A number or free labels, such as P0 to P3, as the priority. Four or more
  levels were never asked for, and each level someone must tell from its
  neighbours is a choice every issue then costs.
- Show what an issue follows without the queue honouring it. An issue queued
  to run after another would still start at once, so the order would hold only
  while someone watched it.
- Hold back a manual start too. A person who starts an issue knows what they
  are doing; the queue is what runs unattended.

## Consequences

- An issue that follows one that failed or was cancelled waits until that
  issue is reopened and finished or closed.
- Two issues that follow each other would never run, so an order that closes
  such a loop is refused.
- Changing an issue's priority or what it follows never starts work.
