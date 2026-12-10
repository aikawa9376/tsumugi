# Derive session and task consumption from agent transcripts on the work host

Status: Accepted

## Context

The agent's transcript is where it reports what a conversation used. A
task spans several sessions, and the live session list loses the ones that
have ended.

## Decision

The work host reads each session's reported input and output and the cache
reads and writes the agent distinguishes. Input includes both kinds of cache
tokens. An estimated cost uses the local model price table.

A task adds the recorded consumption of its leader and every session that
worked in its folder or worktrees, including ended sessions. Missing token
records and recorded usage without a price leave their respective totals
partial. The host remembers what it read and checks transcript size and
modification time before rereading it.

## Alternatives considered

- Use the account's reported limits. The limits cover the provider login
  across work and cannot tell what any one session or task consumed.
- Count only the sessions still listed in the tree. The total would fall as
  workers ended, even though the work had already consumed those tokens.
- Have each client read the transcripts. Remote clients do not have the
  agent's files, and several clients would duplicate the same reads.

## Consequences

- An agent that records no tokens contributes no numbers. An unpriced model
  can still contribute tokens.
- The estimate can differ from the provider's bill.
