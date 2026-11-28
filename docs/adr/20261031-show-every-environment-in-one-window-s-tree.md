# Show every environment in one window's tree

Status: Accepted

## Context

Each environment opened in a window of its own, so the sessions waiting on the
user were spread over windows, and on macOS every window process stood in the
Dock as an application of its own. Gathering the environments into one
window's tree only as the user opened them left the others out of sight, kept
one environment as the window's own that could not be closed, and made opening
another read as switching away from it. Whether an environment could be
reached was told only once the user went to it.

## Decision

A window's tree lists the work of every environment the user keeps, whether
or not it can be reached. The window holds a connection to each environment
and lists their work alike, each row marked with the environment it is in
where that is not this computer. Work never moves between environments: each
session, draft and send belongs to the environment it was made in. What waits
on the user is gathered across the environments.

## Alternatives considered

- List only the environments opened in the window, beside one that is the
  window's own. The others stay out of sight until opened, the window's own
  is treated unlike the rest, and opening one reads as switching to it.
- Keep a window per environment, and hold every window in one process. Only
  macOS would show one application, everything the framework keeps once per
  process would have to be shared out by window, one window's failure would
  take every environment down, and what waits on the user would still be
  split by window.
- Keep a window per environment. The user goes through the windows to find
  what waits on them.
- Head each environment's work with a row of its own. The work of one product
  can be on two machines, and the heading would split it.

## Consequences

- The window connects to every environment it lists. One that cannot be
  reached stays listed with the work last received from it, and the window's
  other environments stay usable.
- Work is known by its environment together with its own identity, so the
  same directory in two environments is two rows.
- What the window can do with an item, such as opening its files with local
  tools, follows the item's environment.
- New work chooses its environment where it chooses its directory, and work
  settings are changed for an environment chosen in the window.
- Environments, how their connections stand and what is done to them are
  shown apart from the tree's rows.
- Each window is still a process of its own, as
  20261024-run-each-window-of-an-instance-as-a-process-of-its-own.md decides.
