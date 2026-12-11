# Send the user's new pull request comments to the branch and let them send the team's

Status: Accepted

## Context

Work can end with a draft pull request in the user's hands. Review can
continue after its session ends, and the user may be reading the pull request
away from the work machine. A reviewer on the team can ask for something the
user would handle differently or leave alone.

## Decision

The work host follows new review feedback on open pull requests tied to its
work. It uses the work machine's `gh` login, as decided in
[20261115-ask-github-through-the-gh-the-work-host-runs-and-keep-no-token-of-tsumugi-s-own.md](20261115-ask-github-through-the-gh-the-work-host-runs-and-keep-no-token-of-tsumugi-s-own.md).
Feedback written by that login goes automatically to the session working on
the branch, or to a new session's draft in its worktree. The user is notified
of anyone else's feedback and chooses what to send after reading it. A bot
can read the pull request and its feedback on the work machine when asked.
Posting back to GitHub remains an act of the user.

## Alternatives considered

- Let an agent act on every review as it arrives. That gives any reviewer
  the ability to set the agent to work without the user's agreement.
- Require the user to send even their own comments. Leaving feedback on
  GitHub would still require a second visit to pass it to the agent.
- Depend on a GitHub webhook. Repositories without a configured bridge
  would have no way to bring review feedback back to the work.

## Consequences

- A comment the user leaves in GitHub can reach the branch's session with
  the window and phone closed.
- The work host spends GitHub reads on tracked work even when no view is open.
- Sending feedback to an agent gives it no authority to write on GitHub.
