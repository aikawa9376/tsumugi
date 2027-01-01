# Limits on sessions and builds, and clearing worktrees

Sessions that open sessions, each building in a worktree of its own, can load
a work machine past what it carries. The `[governor]` table of the
[settings](settings.md) ([reference](reference/settings.md)) holds the limits
you may set. All but the [usage guard](#usage-left) are off until you set
them.

## Sessions

`max_sessions` is the most agent sessions that run at once on a work machine.
A session another session opens waits for room under it, for `wait_seconds`;
once that is up, the start is refused, telling the opener how many run, and it
leaves nothing behind. Sessions you open yourself are never held, though they
count among those that run.

Supervised workers and task leaders can also have per-session [usage limits](opening-sessions.md#usage-limits).

## Usage left

The usage guard holds what would start on an account with little of its usage
limit left, so that a queue run while you are away neither fails at the limit
nor spends what you meant to keep. `[governor.usage_guard]` holds its settings,
which Settings on the desktop and on Android both edit. It is on unless you
switch it off, and compares what is left of the account's Session and Week
limits with a threshold for each; a threshold of 0 leaves that limit out.
For Antigravity the guard checks the quota group of the requested model
or, when none is specified, the profile's default model. Gemini has its own
limits and Claude and GPT share another pair. Each fallback and each review
of a held start uses the limits of the model it would start. Individual
model limits such as Claude Code's Fable limit remain outside the guard.

On the desktop you can override either threshold for each agent. Leave a
field blank to use the shared threshold or enter 0 to keep no reserve for
that limit. Each profile, including each fallback, uses its own agent’s
thresholds.

For the Session limit, the guard reserves the expected remaining use of
active sessions on the same login when recent runs of their profile, model
and effort give enough evidence. Status and Android show a typical cost and
how many more runs fit. The read-only `usage_stats` tool also reports the
readings and reservations behind that estimate.

It holds the tasks and issues the queue starts and the new sessions a session
opens, attempts among them. It never holds what you start by hand, a bot's
Home Chat, or a past conversation brought back. An agent that reports no
limits, a profile whose usage is not polled and an account whose usage cannot
be read are never held. While a start waits to be judged, the account's usage
is read as it is for a window that shows it, and no more often. A session that
opens another waits up to 10 seconds for that reading and a queued start up to
30; either then goes on as one whose usage cannot be read.

`action` says what becomes of a start that is held:

- `ask` keeps it waiting and asks you. The question names what waits, the
  profile and how much is left. Choose another available profile, start
  as requested this once, or wait for a reset. With nothing left, waiting comes
  first and the question says that a start would stop at once; one asked while
  some was left is asked anew.
- `fallback` starts from the first available alternative. The windows and
  the session timeline show the change and why it happened.
- `pause` keeps the start waiting until the limit resets.

A preset start tries its `fallbacks` in order, each with its own profile,
model and effort. All guarded starts then try `fallback_profile` followed
by `fallback_profiles`, using each profile’s defaults. Alternatives must
use another account. The guard allows for the expected Session and Week costs of
the new run when it has enough history for that model and effort.
If all are short, `fallback` asks and the wait uses the earliest reset
that clears an account’s short windows.

When none of those can be offered to a question, because none is set or each
is short, of the same account or unable to run the work, the question offers
your other profiles instead: those of another account that can run it and
have enough left, the most left first, then those whose usage is not known
but whose program is installed.
A profile whose usage is still being read is left out until it is read. Such a
profile starts with its own model and effort, and only at your choice:
`fallback` never moves a start to it. The card of such a start, opened, links
to the Usage guard settings as **Configure fallbacks**.

A start that waits goes on by itself once its account has enough left again. A
queued issue keeps its place while it waits, and cancelling it withdraws the
question. A session that opens another is told that the start is held and why,
and gets a message once it has started or could not; when that session ends
first, the start is dropped. Held starts outlive a restart of the work host.

The question is shown with the issue it holds, or over the prompt of the
session that opened the worker, and in [Catch Up](catch-up.md), on the desktop
and on Android. Both notify you of it as of a session that waits for you. A
start that waits for a reset shows when that is, and can still be let go on
from the same place.

## Builds

Sessions another opens are started with the build limits set in their
environment:

- `build_jobs` sets `CARGO_BUILD_JOBS`.
- `build_cache` says how worktrees of a repository share what they build:
  `own`, each in its own `target/`, as by hand; `shared`, in one folder
  Tsumugi keeps for the repository (`CARGO_TARGET_DIR`), where builds go one at
  a time; or `sccache`, each in its own, with `sccache` as the compiler
  wrapper. The gate ([the central gate](gate.md)) builds as this says too.

## Size

`worktree_warn_gib` is the size, in GiB, of a repository's worktrees above
which listing them for a cleanup carries a warning, naming the largest. It
only warns.

## Clearing away worktrees

A worktree is done with when deleting it would lose nothing: it has no
changes, no commit that neither a remote nor the main checkout has, no
session or terminal in it, and is neither the main checkout nor locked.
`tsumugi cleanup` lists the worktrees of the repository with the ones done
with and why each other stays, and the `cleanup_worktrees` tool does the
same for a session. With `--remove`, or `remove` for the tool, it deletes the
ones done with, and no other: nothing is asked and nothing is forced, so a
change made after the list was drawn keeps its worktree. A branch is deleted
with its worktree only when `cleanup_branches` is set, and only when it is
merged.

`tsumugi cleanup --tasks` does the same for the folders of the projects'
tasks ([projects](projects.md#the-leader)): a folder goes only with its task
over or deleted and every worktree in it done with.

Deleting a worktree that has something to lose stays your decision, made from
the tree where the loss is told
([worktrees](tree.md#making-and-deleting-worktrees)).

## Tests

- `the_guard_is_on_and_asks_until_the_user_says_otherwise`
- `the_guards_settings_are_read_and_written_back`
- `a_start_goes_on_while_its_account_has_the_threshold_left_or_more`
- `the_limit_with_the_later_reset_is_named_when_both_are_short`
- `a_limit_past_its_reset_or_with_a_threshold_of_zero_holds_nothing`
- `a_limit_of_one_model_is_not_compared`
- `a_start_on_an_account_whose_usage_is_not_known_is_not_held`
- `a_request_goes_on_when_its_account_is_not_read_in_time`
- `each_action_holds_or_moves_a_short_start_as_it_says`
- `a_fallback_that_is_short_itself_asks_instead_of_going_round`
- `a_fallback_of_the_same_account_is_not_offered`
- `with_no_fallback_the_other_profiles_with_room_are_offered_the_most_left_first`
- `an_automatic_candidate_is_offered_to_choose_and_never_moved_to`
- `a_profile_whose_program_is_not_found_is_not_installed`
- `a_configured_fallback_that_can_be_offered_brings_no_other_profile`
- `another_order_of_automatic_candidates_does_not_ask_anew`
- `a_held_start_says_when_no_configured_fallback_could_be_offered_and_old_data_reads_without`
- `a_held_card_links_to_the_settings_only_opened_and_without_a_configured_fallback`
- `each_answer_lets_the_start_go_or_waits`
- `with_nothing_left_waiting_comes_before_a_start_that_would_stop`
- `a_held_start_outlives_the_store_being_opened_again`
- `a_held_issue_keeps_its_place_in_the_queue_and_cancelling_it_withdraws_the_question`
- `the_queue_clears_a_short_issue_only_as_the_settings_or_the_user_say`
- `a_queued_issue_says_that_its_start_is_held_and_calls_while_it_asks`
- `a_worker_is_held_and_its_opener_told_once_it_started`
- `a_worker_of_an_opener_that_ended_is_dropped`
- `a_held_start_is_told_only_to_clients_that_can_read_it`
- `a_start_that_begins_to_ask_is_told_once`
- `a_fallback_profile_is_found_by_its_name_or_its_agent`
- `heldStartsStayInCatchUpAndAreAnsweredInPlace`
