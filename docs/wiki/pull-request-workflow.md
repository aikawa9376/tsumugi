# Finish work with a draft pull request

Use this workflow when your team reviews changes on GitHub before merging
them. The agent delivers a draft for your first review. You decide when it
is ready for the team.

## Set up the repository

1. Commit your team's instructions in the repository's `AGENTS.md` or
   `CLAUDE.md`, whichever the agents on the project use. Include the tests
   to run while making changes, the guidelines to follow, and what to put in
   the pull request description. Keep the files in Git so each new worktree
   starts with the instructions.
2. Put the checks the machine can enforce in the repository's check command,
   such as `just ci`. On the machine that runs the repository's work, set
   that command in `settings.toml`. Use the path of the primary checkout.

   ```toml
   [[gate.repositories]]
   path = "/home/you/src/api"
   command = "just ci"
   ```

   The agent commits before calling `request_gate`. Tsumugi runs the gate
   in its own worktree and requires a pass for the commit it publishes.
   See the [central gate](../spec/gate.md) for how the result is reported.

3. In the same settings file, allow the repository to finish by opening
   draft pull requests. Install and sign in to `gh` on the work machine
   with the account that will open the draft.

   ```toml
   [[finish.repositories]]
   path = "/home/you/src/api"
   finish = "pull_request"
   ```

   To use pull requests by default for a project's tasks, use its id from
   `tsumugi project list --json` in `[[finish.projects]]`. A repository
   entry takes precedence, so a repository in that project can still set
   `finish = "merge"`.

   ```toml
   [[finish.projects]]
   project = "replace-with-your-project-id"
   finish = "pull_request"
   ```

## Review and hand off the change

1. **Ask an agent to do the work.** Start a project task or a session in a
   worktree of the opted-in repository. The agent reads the committed
   instructions, makes the change, runs the relevant tests and commits it.
   It asks for the configured gate and opens a draft pull request once it
   passes. The agent gives you the link. A task or issue also keeps it in
   its list.
2. **Review the draft yourself.** Read the diff and leave your comments.
   Press `F` in the pull request tab to prepare a request for an agent to
   fix unresolved review threads. Check the prompt before sending it. Ask
   the agent to test and commit its changes, and confirm the push of the
   revisions.
3. **Ask the team for review.** In the pull request tab, mark the draft
   ready and confirm. Choose **Request reviewers**, enter the GitHub logins
   or `organization/team` names, and confirm the list.
4. **Follow up on the team's review.** Send review threads back to the agent
   the same way. Review the fixes and confirm any push or comment the agent
   proposes. The task or issue keeps the pull request link as it moves
   through review and when GitHub merges or closes it.

A project task can finish after it hands you its drafts. You can return to
the pull requests from the task while the team is reviewing them. On
Android, open **Overview** to find linked pull requests awaiting review.

See [diff review](review.md) for the review actions and [project tasks](../spec/projects.md#finishing-a-task)
for when a task is done.
