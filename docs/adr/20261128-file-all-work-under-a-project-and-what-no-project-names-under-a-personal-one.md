# File all work under a project, and what no project names under a Personal one

Status: Accepted

## Context

A product is often several Git repositories: a frontend, a backend, its
infrastructure. A change to the product touches some of them, and the
material that explains the product belongs to none of them. Listing work by
the repository it runs in splits one piece of work across as many places as
it has repositories and leaves the shared material nowhere. Listing projects
beside the directories, under a heading per environment, showed the same
repository twice, once in its project and once as a directory, and gave the
tree three ways of grouping one piece of work. Work still often starts as a
conversation in a directory, before anyone knows what it will become.

## Decision

Everything the tree lists is listed under a project. The user names
projects: each a set of repositories registered by reference, with the
material and instructions shared by all of them, and the tasks done on the
product. Under a project hang its tasks and its repositories, and under each
repository what runs in it, whoever started it. A repository can belong to
several projects, and is listed under each; belonging changes nothing in it.

Every environment has one project of its own, Personal, that the user does
not make and cannot remove. It holds whatever no other project of its
environment lists: the scratch conversations and every directory something
runs in, or the user added, outside the projects' repositories. Work started
from a project's row goes into that project, and work that belongs to none
goes into Personal without being asked where.

## Alternatives considered

- Projects beside the directories, with only the work of tasks under
  projects. The same repository shows twice, and the tree groups work three
  ways: by environment, by project and by directory.
- Projects only, with every directory filed under one by the user. Work that
  starts as a conversation in a directory would have to be filed before it is
  understood.
- Directories only, with no projects. Work across repositories is split, and
  the shared material has no owner.
- Derive a project from the directories, such as every repository below one
  folder. Which repositories make a product is the user's knowledge, not the
  disk's, and the same repository can serve two products.
- One repository holding the others, as a monorepo or submodules. It changes
  the repositories and how everyone else uses them.

## Consequences

- A project is a record the work host of its environment keeps, and its
  repositories are references that can go missing without the record being
  lost.
- Personal is made from what no project lists rather than kept as a record,
  so a repository added to a project leaves Personal, and one taken out
  returns there while it is still kept in the tree.
- Since a project belongs to one environment, the tree needs no level for
  environments: each project carries its environment and how its connection
  stands.
- The same row can stand in several projects, so a row is known by the
  project it is listed under as well as by what it shows.
- Where a task's session belongs is told by the task, not guessed from its
  directory.
- Grouping what no task holds still costs a Git lookup per directory.
