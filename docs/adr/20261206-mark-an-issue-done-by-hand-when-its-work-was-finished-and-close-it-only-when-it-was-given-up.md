# Mark an issue done by hand when its work was finished, and close it only when it was given up

Status: Accepted

## Context

An issue became done only when the session working on it ended its turn.
What a person or an agent could do by hand was close it. A supervisor that had
checked an issue's work and merged it closed the issue, so a finished issue
and one given up looked alike, and the lists could not tell the work that was
done from the work that was dropped.

## Decision

An issue ends in one of two ways, and they are kept apart: **done** means the
work was finished, **closed** means it was given up or is no longer wanted. A
person or an agent marks an issue done by an action of its own, offered
wherever closing is, and merging the branch of an issue's worktree marks it
done, since the work is in.

Marking done is allowed in the states closing is, and an issue at work cannot
be marked, as it cannot be closed. Whatever holds back the issues that follow
an issue treats done and closed alike, since either ends its work. A done
issue is reopened as a closed one is, and is listed as it is, independent of
being taken off the lists.

The action is its own ask to the work host, so a host that does not know it is
never sent a request it would read as closing.

## Alternatives considered

- Keep closing as the only manual end, and tell done from closed by who
  closed. Nothing on the issue would say it, and every view would need to know
  the rule.
- Give closing an option that makes it done. A host that does not know the
  option would ignore it and close the issue, losing exactly what the option
  is for.
- Let the agent that worked an issue mark it done and leave a person only the
  closing. A supervisor and a person who checked the work could not say they
  were satisfied.

## Consequences

- Issues finished and merged are told from those given up, in every list and
  by the command line and the agents.
- A phone or window connected to a work machine that predates the ask cannot
  mark an issue done, and says it needs updating.
- Issues closed before this took form stay closed until a person marks them
  done again.
