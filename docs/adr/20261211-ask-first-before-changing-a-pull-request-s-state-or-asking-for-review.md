# Ask first before changing a pull request's state or asking for review

Status: Accepted

## Context

A pull request's tab could show its review and checks but not finish it, so
merging meant leaving for a browser. Merging cannot be taken back by Tsumugi,
and GitHub's own refusals, a missing approval, a failed required check, a
conflict, a login that may not merge, come only after the attempt. Orca puts
the merge behind a menu and a confirmation, offers only the methods the
repository allows, and keeps auto-merge to pull requests that are held back.
Asking a person or a team for review also has an effect outside Tsumugi:
GitHub can notify them as soon as the request is made.

## Decision

Merging a pull request, turning auto-merge on or off, closing or reopening
it, marking it ready or a draft, and asking reviewers are all actions of the
pull request's tab. Each asks the user before writing, naming the pull
request and what will be done, including who is to be asked to review. What
the tab knows of the pull request and repository rules is applied before
asking. The work host makes the confirmed write through `gh` and fences a
merge to the commit the tab showed.

## Alternatives considered

- Merge from the prompt, as comments and reviews are written. Sending the
  prompt does not name what happens, and a merge has no text to write.
- Merge at once from the key. A key pressed by mistake would merge, which
  cannot be undone from Tsumugi.
- Ask the reviewers when the user marks a draft ready. The user may want to
  choose who reviews the changes after reading the ready pull request.
- Offer every action and let GitHub refuse. The reason would arrive after the
  user had confirmed, and in GitHub's words rather than for what was pressed.

## Consequences

- A merge that GitHub would take is never made without a question, and one it
  would refuse is explained before the question.
- A pull request whose merge state could not be read is not merged until it is
  read again.
- A head that moved since the tab was read makes GitHub refuse the merge, so
  what was reviewed is what lands.
- The user can mark the draft ready and choose when to notify reviewers.
