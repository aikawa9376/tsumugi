# Keep external service credentials and disclosure in a local bridge

Status: Accepted

## Context

Service users can ask a bot for help while away from Tsumugi. The Home Chat
and the external service can have different audiences, and the bot can draw
on private project context.

## Decision

For webhook integrations, a local bridge authenticates and authorizes service messages before handing
them to the work host. Service credentials stay with the bridge. The bridge
publishes text a person has approved, or a bot's designated answer to its
originating request when the operator has opted that destination into
automatic replies.

## Alternatives considered

- Give the bot service credentials. The bot could choose recipients and send
  project context directly.
- Publish every assistant message to the service. Intermediate work and
  unrelated turns could be disclosed alongside the answer.
- Require a person to approve every reply. The user would need a second
  channel to take part in each external conversation.

## Consequences

- The bridge owns the external recipient and disclosure policy.
- Operators choose whether to trust the bot to compose answers for an
  authorized external audience.
