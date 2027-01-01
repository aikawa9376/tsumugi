# Build new agent operations in the CLI first

Status: Accepted

## Context

Agents with a shell can look up commands as needed. Each additional MCP
tool puts another description in front of agents even on unrelated turns.

## Decision

Build new agent operations in the CLI first. Expose an operation as an MCP
tool only when at least one of these conditions holds.

- Clients without a shell need it, including external clients and read-only
  sessions with shell access disabled.
- It manages the conversation itself and is needed on nearly every turn.
- It needs a separate permission per tool, as in
  [the local issue decision](20261121-operate-local-issues-from-the-command-line-and-let-agents-only-close-and-reopen-them.md).

## Alternatives considered

- Offer every operation through both interfaces. This keeps discovery uniform
  but grows every client's tool catalogue with each new capability.

## Consequences

Agents need to be able to discover commands, arguments and refusal conditions
from the CLI itself. Clients without a shell have a smaller set of operations.
