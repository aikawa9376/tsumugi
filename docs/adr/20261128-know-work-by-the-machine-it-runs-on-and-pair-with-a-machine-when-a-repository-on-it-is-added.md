# Know work by the machine it runs on, and pair with a machine when a repository on it is added

Status: Accepted

## Context

An environment bound a connection to a body of work, its agents and its work
settings, so one machine could hold several, and the window listed them apart
below the projects. Once projects became the only grouping of work and named
repositories on any machine, environments were a second grouping kept for
nothing: two on this computer split its projects and its tree between them,
and adding one was a step taken before any work could start.

## Decision

Work is known by the machine it runs on: this computer, or a work machine
paired with it. Each machine's work host holds one body of work, its sessions,
agents and work settings, which every window that reaches it shares, from any
computer. A window lists the work of every machine it keeps in one tree,
whether or not each can be reached, and marks what is on another machine; it
lists no machines beside the projects. A work machine is paired where a
repository on it is added to a project, the first time one is.

## Alternatives considered

- Keep environments, listed apart from the tree. Work is grouped two ways, and
  the user keeps the second grouping by hand.
- Keep several bodies of work on a machine and choose one without showing it.
  The hidden choice still splits the projects and the sessions, and the user
  cannot see why.
- Pair with a machine only from the settings. Adding a repository on a new
  machine would start by leaving the project.
- A window for each machine. What waits on the user would be spread over
  windows, and a product on two machines over two trees.

## Consequences

- Agents, their logins and work settings belong to a machine, and are
  configured for the machine of the row or tab chosen.
- A machine is known by its paired key; its name is what this computer calls
  it, and nothing else depends on it.
- The window connects to every machine it keeps; one that cannot be reached
  stays listed with the work last received from it, and the others stay usable.
- Work never moves between machines: each session, draft and send belongs to
  the machine it was made on, and the same directory on two machines is two
  rows.
- What the window can do with an item, such as opening its files with local
  tools, follows the item's machine.
- Starting to organize work is making a project; there is nothing to add
  before it.
- Running Tsumugi apart, as tests do, is a separate instance, never a way of
  dividing the user's work.
