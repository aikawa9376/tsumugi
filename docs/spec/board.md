# The agent board

The board is a window of the content that shows every session of every
connected machine as a card, in the column of what it asks of you: Needs
You for a session that needs you, for a dialog or for a reply, or failed,
Working, Done for one whose turn ended with a report, until it is seen, and Idle
for one that finished, was seen and has been quiet for half an hour, and for one
that sleeps or whose program exited ([how a session is marked](sessions.md#how-a-session-is-marked)). Idle is hidden until asked for, with how long each card has been idle
told on it. A card names its session, marks its agent by its icon, quotes the last words of you and
of the agent from the conversation, says what a waiting session waits on, and
tells its worktree, project and how long ago it came to stand as it does.
Project filters and cards use the project name, falling back to the repository
for unassigned work. Cards identify bots and tasks by name and issue number,
and show the current timeline step and change summary when known. Failures
appear in red with their reason, distinct from amber requests for a dialog,
reply or worktree follow-up.

<!-- Tests
bot_homes_and_tasks_share_their_project_chip
failures_and_replies_have_distinct_reasons_and_tones
the_current_turn_error_takes_precedence_over_the_status
-->

`board.open` opens it, or goes to it where it is open. The keys move over it as
Neovim does: `h` and `l` between lanes, `j` and `k` between cards, `Enter`
opens the card's session. [Every key](reference/keys.md) can be rebound.

The cursor stays on its session when the session changes lane, and a search or
filter that hides it moves it to the card nearest where it was. Within a lane
the card that changed most recently comes first.

The board is searched by what a card shows, and narrowed to projects and to
lanes by chips; each chip toggles, and one key clears them all. A session
opened by another, as a supervised worker is, can be folded under the card of
its opener, with the workers that need you counted on it; a worker whose opener
is not listed keeps a card of its own. Pointing at a card opens its session as
the Agents panel does. A Home Chat can fold under the session consulting it
only while it works on that request.

Relations between sessions come from Tsumugi's session records, not from where
they run.

Switch to Tasks to follow visible local issues of active projects from
backlog through work, attention and completion. The project filter and Vim
navigation carry over. Enter opens the issue sheet, including launch options.
Space reviews the first available change. A task that kept a worktree offers
inspection for merge or cleanup with the usual confirmation before either
operation. Hiding an issue also takes it off the board.

<!-- Tests
tasks_include_the_backlog_and_enter_opens_the_selected_issue
leftover_worktrees_request_attention_and_inspection_before_merge
space_reviews_a_running_task_against_its_base
-->
