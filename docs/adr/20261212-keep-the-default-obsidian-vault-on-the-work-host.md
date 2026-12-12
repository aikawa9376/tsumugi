# Keep the default Obsidian Vault on the work host

Status: Accepted

## Context

Desktop and Android can send requests to the same Bot. The agent works on
the Bot's work machine, where a path and the filesystem mounted there have
meaning independently of the device that sent the request.

## Decision

The work host owns the default Obsidian Vault reference for each environment.
It keeps the identity of the backing mount with the reference and resolves it
on demand.

## Alternatives considered

- Keep the reference in each client's preferences. The same Bot would need
  different defaults depending on how it received the request.
- Keep the reference in each Bot's memory. Resuming or replacing a Home Chat
  could make it rely on a stale selection, and the user would have several
  settings to keep in sync.

## Consequences

Clients and sessions in the same environment see the current selection.
Resolution depends on what the work host can reach at the time.
