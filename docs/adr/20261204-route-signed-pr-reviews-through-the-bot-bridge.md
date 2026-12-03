# Route signed PR reviews through the bot bridge

Status: Accepted

## Context

A repository can ask a chosen bot to notice reviews on its pull requests.
A webhook provider may deliver the same event more than once.

## Decision

The bridge accepts opted-in GitHub review webhooks, maps a repository and
recipient to a bot address, and submits a prompt through its ordinary Home
Chat. The bridge records the review before acknowledging it and hands each
review off at most once.

## Alternatives considered

- Poll GitHub from the work host. Polling would need API credentials and
  persistent polling state even while no project uses the trigger.
- Retry every handoff after a lost response or restart. A prompt may have
  reached the agent before its outcome was recorded, and the agent could
  act twice.

## Consequences

- Webhook credentials stay at the bridge.
- A handoff interrupted after it is claimed may require local review.
