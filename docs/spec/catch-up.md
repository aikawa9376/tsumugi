# Catch Up

Catch Up is a snapshot of one selected work host. It brings together the
sessions that currently need the user's answer and the work that has happened
since the host's last acknowledged snapshot. Both are grouped by project where
the host can establish one.

Current questions go to the live session and are offered even after
acknowledgment. The activity includes new local issues, including project
tasks, project tasks that completed or failed, standalone session failures
and linked pull requests the host observed entering review readiness. Each
event says when it happened or was observed. The snapshot also says how the
work currently stands, so a failed task that later finished can show both
events with its latest state. Issues and tasks carry their existing
destinations. Pull requests carry their observed link and the freshness of
their last observation.

Reviewing a snapshot leaves the checkpoint in place. An explicit
acknowledgment covers that snapshot's upper boundary and is shared by the
windows and devices of the work host. Later activity remains available for
the next review, and an older acknowledgment leaves a newer checkpoint in
place.

The host states when coverage began and through which boundary it has
discarded unacknowledged history, if any. An empty snapshot is a successful
read. Read and acknowledgment failures are reported to the client. Catch Up
uses the facts the host already observes and consults no external service to
read a snapshot.
