# Receive Slack direct messages in the work host

Status: Accepted

## Context

Receiving a direct message through a webhook requires operating a public
endpoint and a separate bridge. The work host already stays available to
the bot and can open an outbound connection to Slack.

## Decision

The work host receives Slack direct messages over Socket Mode and owns
the credentials, sender permissions and disclosure policy for this route.
This supersedes the separate bridge requirement for Slack in
20261204-keep-external-service-credentials-and-disclosure-in-a-local-bridge.md.

## Alternatives considered

- Keep Slack reception exclusively in the bridge. Even a private conversation
  would require a separately managed service.
- Let the bot own the connection. It could bypass the owner's restrictions
  on who can prompt it and which answers leave the Home Chat.

## Consequences

- Receiving DMs requires no public listener.
- The work host must protect the credentials and recover pending deliveries.
- Each bot needs a distinct Slack app because Slack distributes events
  among connections for the same app.
