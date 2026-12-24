# Let the host give project secrets to approved commands

Status: Accepted

## Context

An agent needs credentials to run some commands. Pasting credentials into
a conversation leaves them in its history.

## Decision

The host gives project secrets only to approved commands and masks their
output. The user sees each new use. Reuse requires an explicit allowance
and a matching fingerprint of the invocation.

## Alternatives considered

Giving the agent credentials at startup would let every program it starts
use them without asking.

## Consequences

This keeps values out of conversations, logs and agents' environments in
ordinary use. Agents run as the same user. An unsandboxed shell can read the
0600 file or a child's environment through /proc. An approved program can
write values to a file or the network, or disguise them in its output.
Masking misses forms such as hexadecimal and line-wrapped Base64.
The fingerprint covers only files named in the argument vector and misses
what they import.
