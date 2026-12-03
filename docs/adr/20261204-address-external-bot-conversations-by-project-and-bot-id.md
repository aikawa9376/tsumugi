# Address external bot conversations by project and bot id

Status: Accepted

## Context

Paired clients and external integrations need to reach an existing Home Chat
even when its name, project name or running session changes.

## Decision

An external address names a project and a bot by their stable ids. The work
host checks that the bot belongs to the project and opens its ordinary Home
Chat. Paired clients use the same prompt and conversation as other sessions.

## Alternatives considered

- Bind to a running session. A sleeping or ended Home Chat would lose its
  address.
- Give every client a separate bot conversation. Conversation history would
  depend on where the user spoke.

## Consequences

- The work host owns address resolution and Home Chat resumption.
- Clients can keep a binding across renames.
