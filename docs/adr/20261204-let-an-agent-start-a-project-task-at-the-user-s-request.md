# Let an agent start a project task at the user's request

Status: Accepted

## Context

A user can ask an agent to file an issue, then must start the project task
from a different interface. Opening a session for the issue skips the
project's normal task launch.

## Decision

An agent can queue a project task at the user's request. The agent follows
that rule as part of its instructions. The same queue serves starts from
the user and from an agent, with the task as the durable record.

## Alternatives considered

- Let each leader decide whether it can start tasks. A request to carry out
  one task should not give the leader standing authority to queue others.
- Record the caller on the task. The caller requests a queue operation and
  has no supervisory role in the task it starts.

## Consequences

- A user can request the ordinary project task launch in a conversation
  with an agent.
- The user's request is a rule for the agent, not an approval verified by
  the work host.
