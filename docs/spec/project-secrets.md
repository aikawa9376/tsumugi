# Project secrets

A session can list its project's Secrets and Variables. Only Variables
show their values. Archiving keeps both kinds. Users delete entries one at
a time. Both listing and running require the session to have started in a
repository, worktree, task folder or bot home of that project.

The host asks before running a command outside the agent's sandbox with
selected entries in its environment. The question names the project and
says whether approval will be remembered. Claude Code and Codex allow up
to ten minutes to answer and fourteen minutes overall, while other agents
allow 100 seconds to answer and 160 seconds overall.

When keys are missing, the approval asks for their values. Saving them
as project Secrets approves just this run. If time runs out after saving,
the host tells the agent to try again. Values stay out of the conversation.

Users can allow repeat uses of an exact command for each entry. A change
to the working directory or a file named in the command brings the question
back. Read-only sessions always ask. The host masks known forms of Secrets
in both output streams.

A name that changes which code a command runs, such as `PATH` or
`LD_PRELOAD`, or which session it acts as, is refused. A program given
without a directory is looked for along the host's `PATH`, where only
absolute directories and files that can run count.

On a compatible host, the Project sheet lets users add, edit and delete
Secrets and Variables for an existing project. Leaving an existing Secret's
value blank keeps it. The sheet asks for confirmation before deleting an entry.

The desktop sheet shows when the list is loading. If the first read fails,
users can retry in place. Adding an entry becomes available once the list
has loaded. Later failures leave the last list visible.

## Tests

- The sheet requires a connected host with project secrets.
- A failed first read offers retry until even an empty list loads.
- A failed refresh keeps the last entries visible.
- Starting an edit, deletion or addition clears the previous error.
- Rows show a Variable's value and a Secret's update time.
- Saving or cancelling clears the value while a failed save keeps it.
- Project entries round trip without journaling.
- Private storage keeps values out of replies and diagnostics.
- Empty selections, invalid names and directory escapes fail.
- Names that choose the code to run are refused.
- A program is found only in absolute directories and when it can run.
- Only approved commands receive selected values.
- Reuse needs every allowance and unchanged files.
- Both streams mask encoded values before truncation.
- Disconnect withdraws a question or stops a running group.
- Moving between repositories cannot grant another project's entries.
- The question distinguishes a remembered approval from one run.
- Concurrent approvals for different commands both survive.
- Read-only sandboxes and plan mode always ask.
- The question escapes invisible characters and direction changes.
- The agent determines the approval and request limits.
- Supplying missing Secrets approves one masked run even in read-only mode.
- Invalid answers leave the question open and concurrent additions survive.
- Denial, withdrawal and expiry save nothing.
- A save claimed at expiry asks the agent to retry.
