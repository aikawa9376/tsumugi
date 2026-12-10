# Assemble merge readiness in Details from reports of the work host

Status: Accepted

## Context

The panel already reads the working copy, the branch's comparison with its
base and the branch's pull request. The central gate keeps progress only
while a run is active, and its command output alone cannot reliably identify
the repository and commit whose result the panel needs.

## Decision

Details assembles readiness from the reports the work host already sends,
supplemented by a read-only report of the current commit's central gate,
the local review and the worktrees in a task's folder. The host records the
gate's verdict with the repository and commit that were checked.

## Alternatives considered

- Have the work host assemble the whole checklist. That would put the
  panel's presentation rules in the host and send the same branch and pull
  request facts twice.
- Read the gate's command output in the client. A paired client cannot read
  the host's files, and judging the output again can change the result after
  the known failures are edited.

## Consequences

- Placing the component reads the facts it needs without starting a check.
- It can report worktrees in a task with no session running in them.
- A finished gate verdict survives the work host's restart. Active runs are
  reported by the host that schedules them.
