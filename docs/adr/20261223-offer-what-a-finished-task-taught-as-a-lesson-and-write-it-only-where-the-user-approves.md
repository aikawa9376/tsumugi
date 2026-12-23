# Offer what a finished task taught as a lesson, and write it only where the user approves

Status: Accepted

## Context

What a worker learns about a project, such as a build trap of the machine, a
test command's caveat or why the gate failed, stays in the conversation it was
found in. The next worker steps into the same trap. Agents could write such
facts into the repository's instructions themselves, but unreviewed writes fill
them with noise and mistakes, and the repository is shared with people.

## Decision

When a task's worker or leader reports its end, and when a commit passes the
gate after a failure, the work host asks a light model once whether the work
taught something that would keep the next worker from the same trap. When it
did, the host keeps it as a lesson candidate. Nothing is written until the user
approves the candidate, which they may reword and send to another place. The
places are kept outside the repository: the project's memo, the Obsidian vault
or a bot's memory. Most work teaches nothing, and the host then keeps nothing.

## Alternatives considered

- Let agents write what they learned into `AGENTS.md` and the specs. Nobody
  checks it before it reaches the repository and every agent that reads it.
- Ask the agent in its own session to write a lesson before it reports. It
  spends the session's turns and context, and an agent asked always finds
  something to say.
- Extract a lesson at every turn's end. Most turns are steps of work, and the
  user would be asked about each.

## Consequences

- Some task ends and gate recoveries cost a run of a small model, which waits
  for nobody and is skipped while the account has little usage left.
- A candidate waits in Catch Up until the user approves or dismisses it.
- The repository's files change only through work the user asks for.
