# Share one explicit Catch Up checkpoint on the work host

Status: Accepted

## Context

The same work host serves the user's desktop windows and paired devices. The
user may review what happened while away from any of them, while work continues
on the machine.

## Decision

The work host owns one durable Catch Up checkpoint shared by the clients it
serves. A client advances it explicitly to the boundary of the snapshot the
user reviewed.

## Alternatives considered

- Keep a checkpoint on each client. The user would review the same activity
  again when switching devices.
- Advance the checkpoint when a client fetches the snapshot. Opening the view
  or losing the response could clear work before the user sees it.

## Consequences

- A later review on another client starts from the shared checkpoint.
- Work that arrives after the snapshot remains for a later review.

