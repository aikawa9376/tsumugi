# File an issue an agent saves from a project's task as a task of that project

Status: Accepted

## Context

Agents save local issues for the user to start later. An issue was always
saved for a directory: the caller's, or one it named. The sessions of a
project's task work in the task's folder and the worktrees made inside it,
so what they filed landed as issues of that folder, or of a repository's
main checkout, and never among the project's own Issues, where the user
looks for the project's work.

## Decision

An issue an agent saves for a directory inside a project's task folder is
saved as a task of that project, with a folder of its own, as one saved for
the project from the command line is. An agent can also name a project to
save the issue for. An issue saved for any other directory stays an issue of
that directory.

The title rule of a project's tasks holds for these too: an agent's title
that breaks it is refused with the rule, so the agent can save it again
shorter, and the tool tells agents the rule before they save.

Agents can list a project's issues as they can a directory's.

## Alternatives considered

- Save for the project only when the agent names it. Agents rarely know the
  project they work for, and the issues would keep landing where the user
  does not look.
- Cut a long title to fit. The cut title says less than the agent meant, and
  nobody is told.

## Consequences

- Where an issue goes follows from the directory it is saved for, so an
  agent in a task can still file for a repository outside the project by
  naming it.
- A task's sessions file into its project without being told about it.
