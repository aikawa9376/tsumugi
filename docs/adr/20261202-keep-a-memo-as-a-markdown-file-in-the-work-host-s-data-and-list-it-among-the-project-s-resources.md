# Keep a memo as a Markdown file in the work host's data and list it among the project's resources

Status: Accepted

## Context

A project's resources are references to material that lives elsewhere. The
user also wants a light note of their own — a plan, a checklist, what was
decided — tied to the project, which they write in Neovim like any file and
which an agent can read as it reads any file.

## Decision

A memo is a Markdown file the work host keeps among its own data, and the
project lists it among its resources. The resource points at the file, and
the file's name says it is a memo. The user writes it in Neovim, where
Tsumugi opens it by default; agents find it through the same lookup as the
other resources and read it as a file. Removing a memo deletes its file.

## Alternatives considered

- **Keep the text in the work host's database.** Neovim and agents work on
  files, so every edit and read would need turning into a file and back.
- **Keep memos as a list apart from the resources.** The panel, the picker
  and the agents' lookup already list a project's material; a second list
  would need all three taught to show two kinds, for a thing that is found by
  the same words.
- **Keep the file in the repository.** A memo is the user's own note, not
  the repository's; it would show in the changes and belong to one checkout,
  while the project spans every worktree.

## Consequences

- A memo belongs to the project, as every resource does, and every worktree,
  window and session of the project sees it.
- It is removed from the project like any resource, and unlike any other
  resource what it points at goes with it, because the file is Tsumugi's own.
- A file elsewhere is not a memo, even when kept as a resource, and is left
  alone when removed.
