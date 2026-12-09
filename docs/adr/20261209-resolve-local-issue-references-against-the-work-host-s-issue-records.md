# Resolve local issue references against the work host's issue records

Status: Accepted

## Context

A number in a conversation can be an issue, a color, or a number from
somewhere else. People also refer to issues they have taken off the lists.

## Decision

Resolve references against the work host's issue records. Use the client's
synced issue records when present, including records hidden from its lists.
If the work host ever omits issue records from synchronization, let clients
read one record by its exact number. The work host's existing numbered
issue lookup can serve that request with an explicit result for a missing
number. A client can offer a link once it has a confirmed record.

## Alternatives considered

- Resolve against the visible issue lists. A reference would stop working
  whenever someone hid its issue.
- Look up every candidate on the work host. The synced records already
  include hidden issues and can be used while reading offline.

## Consequences

A number has the same meaning in the conversation and in an issue on that
machine. The issue's visibility in lists is independent of whether its
details can be opened from a reference.
