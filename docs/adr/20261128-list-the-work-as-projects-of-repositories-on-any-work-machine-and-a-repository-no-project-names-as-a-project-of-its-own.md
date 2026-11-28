# List the work as projects of repositories on any work machine, and a repository no project names as a project of its own

Status: Accepted

## Context

A product is often several Git repositories: a frontend, a backend, its
infrastructure, not always on one machine. A change to the product touches
some of them, and the material that explains the product belongs to none of
them. Listing work by the repository it runs in splits one change across as
many places as it has repositories and leaves the shared material nowhere.
Filing what no project named under a catch-all of each environment, and
heading projects by their environment, gave the tree a second way of grouping
work and tied a product to one machine, so acting on the environment from a
project's row acted on every project of it.

## Decision

Every row at the top of the tree is a project. The user names projects: each
a set of repositories registered by reference, wherever each is kept, with
the material shared by all of them, its own sessions working across them, and
the requests not yet started. A repository is listed under each project that
names it as it is listed on its own, with its worktrees, what runs in them and
its own material and requests; belonging changes nothing in it. A repository
something runs in, or the user added, that no project names is listed as a
project of its own holding only that repository, until the user files it.

Projects are kept by the work host of the user's own computer. A repository
of a project names the environment it is in, and the tree marks one that is
on another machine; nothing else of the project depends on where its
repositories are.

## Alternatives considered

- A catch-all project per environment for what no project names. Work is then
  grouped two ways, and a product's place in the tree depends on the machine
  its repositories are on.
- Projects only, with every directory filed by the user before it is listed.
  Work that starts as a conversation in a directory would have to be filed
  before it is understood.
- Keep each project on the work host of one environment. A product whose
  repositories are on two machines could not be one project.
- Derive projects from the disk, such as every repository below one folder.
  Which repositories make a product is the user's knowledge, and the same
  repository can serve two products.
- One repository holding the others, as a monorepo or submodules. It changes
  the repositories and how everyone else uses them.

## Consequences

- A project is a record its repositories are references from, and they can go
  missing, or their environment become unreachable, without it being lost.
- A project of one repository is made from what no project lists rather than
  kept as a record, so naming the repository in a project removes it, and
  taking it out of its last project brings it back.
- The tree has no level for environments, and acting on an environment is
  done where environments are listed, never from a project's row.
- The same row can stand in several projects, so a row is known by the
  project it is listed under as well as by what it shows.
- Where a project's session belongs is told by the project, not guessed from
  its directory.
- Grouping what no project names still costs a Git lookup per directory.
