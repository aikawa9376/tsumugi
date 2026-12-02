# Look back through the conversations the agents kept in a place, and resume from a row

Status: Accepted

## Context

What a task, an issue or a repository came to is spread over the sessions that
worked on it, most of which have ended and left the tree. The user wants to see
them in one list, each with how it ended, and to go on from one. Orca does this
in its Agent Session History: it reads the transcripts the agent CLIs leave
behind, lists them by workspace, project or machine, shows a row's first prompt
and latest turns, and resumes a row by the agent's own resume command; it also
starts a new session in another agent from a prompt built out of an old
conversation. Tsumugi already reads the conversations the agents kept to
resume them ([list only the sessions Tsumugi runs](20261023-list-only-the-sessions-tsumugi-runs-and-resume-past-conversations-in-new-ones.md)).

## Decision

History is a component of the details panel, and lists the conversations the
agents kept in the directory the panel describes: a worktree, a repository's
checkout, or the folder a task or an issue was worked in. Each row says how
its conversation ended by what its agent last said, read from the file the
agent keeps it in. Opening a row resumes the conversation in a new session,
or shows the session that holds it.

## Alternatives considered

- Keep a record of Tsumugi's own for each session, with a summary its agent
  wrote when it finished. It would cover only what ran after it was built, and
  only sessions that wrote a summary, while the agents already keep every
  conversation, including those that ran outside Tsumugi.
- Summarise each conversation with an agent when it ends. It costs a model call
  per session and can say what the conversation did not, where the agent's own
  last words are what the user would have read.
- Start a new session on a prompt built out of an old conversation, as Orca's
  continuation does. It is for moving a conversation to another agent; the
  agent's own resume keeps the whole conversation without Tsumugi rebuilding it.

## Consequences

- The conversations are those the adapters already list for a directory, so
  History holds for every agent that can be resumed, and nothing is stored.
- How a conversation ended is only as informative as the agent's last words.
- A task's History is its folder's, which holds its leader's conversations; the
  workers' are in the worktrees the task made.
