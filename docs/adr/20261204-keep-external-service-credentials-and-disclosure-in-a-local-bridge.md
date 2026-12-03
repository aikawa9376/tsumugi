# Keep external service credentials and disclosure in a local bridge

Status: Accepted

## Context

A service sending a bot a message may have a different audience from the
bot's Home Chat. The chat can use private project context.

## Decision

A local bridge authenticates and authorizes service messages before handing
text to the work host. Service credentials stay with the bridge. Sending
bot prose to an external service requires a person to approve the text.

## Alternatives considered

- Run the service integration among the bot's tools. The bot could use the
  service credential and disclose project context on its own.
- Publish each completed turn automatically. There is no way to establish
  from the transcript alone that its contents are safe for the recipient.

## Consequences

- The ordinary Home Chat can include messages from an external service.
- A service can receive an automatic receipt with fixed wording. Publishing
  the bot's answer is a separate local operation.
