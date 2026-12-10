# Attach any file from the operating system's file chooser

Status: Accepted

## Context

Files could be attached to a prompt only by dragging them in or by searching
the work machine's tree and resources. A file that lives on the computer or
phone in hand, and not on the work machine, could not be chosen at all unless
it was an image that had been pasted or dropped. On a phone there is no
dragging.

## Decision

Offer the operating system's own file chooser, with several files at a time,
wherever images are attached: the prompt's `+` menu on the computer and the
composer and issue sheets on the phone. The tree and resource search stays
beside it for files already on the work machine.

What is chosen is routed as a dropped file is: images become pasted images, a
file that is not an image becomes a file attachment. When the work machine is
not the computer in hand, a file's bytes cannot be named by path there, so
the client reads them and uploads them with a new ask, which keeps them under
a name the work host makes safe and answers with the path on the work
machine. An upload fits in one ask; a larger file is refused before it is
sent.

A file the prompt attaches is kept as the prompt's pasted images are, and one
an issue or task attaches as theirs are, so each lives as long as what refers
to it.

## Alternatives considered

- Open the chooser only for images. Most files an agent is asked to read are
  not images.
- Send a file by path to a work machine that is another computer. The path
  means nothing there.
- Upload large files in chunks now. It needs resumption and cleanup of
  half-written files, and the files people attach to a prompt are mostly
  small; the bound can be lifted later without changing this decision.
- Write a chooser of Tsumugi's own. The system's chooser knows the user's
  places, previews and cloud storage; on Linux it is reached through the
  desktop portal so it works under sandboxes and Wayland.

## Consequences

A work host older than the ask cannot take an upload, so a client tells the
user to update it instead of attaching. Files over the bound cannot be
attached from another machine until uploads are chunked. A name the user
chose is never trusted as a path: the host keeps only a safe form of it.
