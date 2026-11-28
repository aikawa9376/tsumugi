# File work under the projects the user names, and the rest by its directory

Status: Accepted

## Context

A product is often several Git repositories: a frontend, a backend, its
infrastructure. A change to the product touches some of them, and the
material that explains the product, its specification and design, belongs to
none of them. Listing work only by the repository it runs in splits one piece
of work across as many places as it has repositories, and leaves the shared
material nowhere. Work still often starts as a conversation in a directory,
before anyone knows what it will become.

## Decision

The user can name a project: a set of repositories registered by reference,
with the material and instructions shared by all of them. The project holds
the tasks done on the product, and each task lists the work done for it,
whatever repository that work runs in. A repository can belong to several
projects, and belonging changes nothing in it. Every session, shell, editor and
file that belongs to no task is listed, as before, under the directory it runs
in: its repository's worktree, or the directory itself outside Git. A session
is listed the same way whoever started it.

## Alternatives considered

- Projects only, with every directory filed under one. Work that starts as a
  conversation in a directory would have to be filed before it is understood.
- Directories only, with no projects. Work across repositories is split, and
  the shared material has no owner.
- Derive a project from the directories, such as every repository below one
  folder. Which repositories make a product is the user's knowledge, not the
  disk's, and the same repository can serve two products.
- One repository holding the others, as a monorepo or submodules. It changes
  the repositories and how everyone else uses them.

## Consequences

- A project is a record the work host keeps, and its repositories are
  references that can go missing without the record being lost.
- Where a session belongs is told by the task it works for, not guessed from
  its directory, since a repository can be in several projects.
- Grouping what belongs to no task still costs a Git lookup per directory.
- Where a session came from is told where the session is read, not by where it
  is listed.
