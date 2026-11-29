# Keep the images attached to a task or an issue with the work host's data

Status: Accepted

## Context

A screenshot attached to the prompt is sent within minutes, and the agent
that receives it keeps its own copy, so the prompt's images are kept for a
week and then removed. A task's request or a local issue's description is
text saved now and given to a session as its first prompt later, possibly
much later, and it names its images by path. An image removed before then
would leave the request pointing at nothing.

## Decision

The images attached to a task's request or to a local issue's description
are kept by the work host among its own data, apart from the prompt's
images, and nothing removes them. The request names each by its path on the
work machine.

## Alternatives considered

- **Keep them with the prompt's images.** The week they are kept is shorter
  than an issue may wait to be started.
- **Keep them inside the issue's record.** The agent reads attachments as
  files; a record would have to be turned back into files for every session
  started from it, and a request edited by hand could no longer name them.
- **Keep them as the project's resources.** A local issue need not belong to
  a project, and each screenshot would crowd the project's resources.

## Consequences

- An image attached to a task or an issue outlives the issue; deleting the
  issue leaves it on the work machine.
- The window asks the work host to keep such an image apart from the
  prompt's, so a work host must understand that request.
