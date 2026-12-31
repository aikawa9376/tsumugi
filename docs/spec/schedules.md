# Schedules

A schedule asks an agent for work at set times: the same again and again, or
once ([one-time schedules](#one-time-schedules)). The work host
keeps it and, each time it is due, queues its prompt as a local issue in the
schedule's working directory, so the request waits its turn and runs as any
other local issue does ([local issues](local-issues.md)). A schedule can instead
wake a session that is already running ([waking a session](#waking-a-session)),
ask a bot for recurring work ([waking a bot](#waking-a-bot)), or tidy a bot's memory ([bots](bots.md#tidying-the-memory)), which waits
for the bot to be free as a tick waits for its session.
Closing a window does not stop a schedule; the host runs it for as long as it
runs.

## Making and allowing

A schedule has a name, a prompt, a target, a time zone, a cadence and a grace
for missed times. A schedule that queues a directory issue names a working
directory and can choose an agent profile. The cadence is hourly at a minute, daily, weekdays, or weekly on chosen
days, at a time of day read on the clock of the time zone, or every so many
minutes, from 5 minutes to 24 hours, counted from the Unix epoch so that the
times are the same in every zone, or once, at a date and time of day on that
clock ([one-time schedules](#one-time-schedules)). Cron expressions, RRULEs, retries and checks
before a run are not read.

In the Local Issues sheet, choose the directory queue or a running session
in the same environment. If the chosen session ends before saving, choose
another destination. Make bot schedules in the bot's sheet on desktop or
Android. Both sheets accept intervals in minutes or hours, such as `30`,
`30m` or `2h`, in place of a clock time and zone. A form is not saved while
something it needs is empty or its session is not running.

In both sheets, deleting a schedule asks first. A change that fails to a
schedule already listed is told on its row, apart from the form.

A schedule is always made paused, except the nightly tidy made with a bot
([bots](bots.md#tidying-the-memory)) and a wake-up an agent sets itself
([wake-ups](#an-agents-wake-up)). Enabling it allows its times from that moment
on; a time that passed before it was enabled, or while it was paused, never
runs. Saving a local issue never gives it a schedule, and a schedule never
starts anything by itself while it is paused. Changing a schedule's cadence or
time zone allows its times from that moment on, as enabling does.

Each schedule shows whether it is enabled or paused, in the tones of
[state tones](sessions.md#state-tones), when it is next due, and how the
last time it was due ended. They are shown in the Local Issues sheet and, from
a terminal, by `tsumugi schedule`. An issue a schedule queued says so.

## When a time is due

- A time is run once. A host that restarts, or two that look at the same
  moment, queue it once.
- A time that passed while the host was off runs once, as its latest time, when
  it is within the schedule's grace (12 hours unless set); otherwise it is
  recorded as skipped. Earlier missed times are not run one by one.
- A clock that skips an hour runs a time in it when the clock next reads it; a
  clock that repeats an hour runs a time in it the first time round. A daily
  schedule runs once a day, and an hourly one once an hour, whatever the clock
  does.
- A schedule keeps at most one request unfinished in the queue. While its last
  request is queued, working or waiting on the user, the next time is recorded
  as skipped and adds nothing.
- A time that cannot run says what to put right, and the next time is tried as
  usual. An unavailable directory and a profile that is no longer defined are
  such failures; a profile deleted after a request was queued fails that issue
  as any local issue fails.

Changing or deleting a schedule leaves the issues it queued alone, including
work in progress. The last fifty times a schedule was due are kept with it.

## One-time schedules

A one-time schedule has a date and a time of day in place of a repeating
cadence. It is shown as `once 12/28 10:37`.

- It goes away once its prompt is handed to a session or queued as an issue,
  by its timetable or by `run`, and never comes due again. A restart of the
  host neither repeats it nor loses it. What it queued stays as any schedule's
  issue does.
- While its target is busy it waits as any held tick does, and a session that
  sleeps is woken to take it.
- One whose time passed beyond the grace, or that could not be carried out,
  stays in the list, paused, and says what happened.
- A time that has passed is refused when a one-time schedule is saved, changed
  or enabled. A memory tidy cannot be one-time.
- A window or app too old to read one-time schedules is not sent them.

The sheets list and delete one-time schedules; their forms do not make one.

## An agent's wake-up

A session sets itself a wake-up with the `wake_me` tool: what to be told, and
when, as a date and time on the work machine's clock or as minutes from now.
The agent's own timers end with its conversation; a wake-up does not.

- From a bot's Home Chat it wakes the bot, in whichever Home Chat the bot has
  by then, opening one if none runs. From any other session it wakes that
  session.
- It is a one-time schedule, enabled as it is made, and the user sees and can
  delete it as any schedule.
- A session can list and cancel its own wake-ups and no others. It can set
  none for anyone else.
- A bot or a session holds at most ten.
- A Home Chat is told to use it to wake itself.

## Waking a session

A schedule made for a session hands its prompt to that session, in place of
queueing a request, as a message the session reads between its turns. It is
how a supervisor is checked on at a long interval, as a safeguard beside the
reports its workers send ([supervised workers](opening-sessions.md#supervised-workers)):
a worker that stops wakes its supervisor at once, and the tick only covers
what no report told.

- A tick is handed over only while the session waits for input. Times that
  come due while it works are held, however many, as one tick, which is handed
  over when its turn ends; no tick is added while the last has not reached the
  session. A session is never given two ticks to answer.
- A held tick is kept by the work host: it survives the host restarting and the
  windows closing. It expires when the grace for its due time runs out.
- A schedule that wakes a session needs no directory or profile, and none of
  its times is queued as an issue.
- When the session ends, the schedule pauses itself and says why. A session
  resumed keeps its code, and the schedule can be enabled again. A session
  that sleeps has not ended: a one-time schedule wakes it.
- Pausing a schedule, enabling it or changing its timetable drops a tick it
  holds, as it allows the times from that moment on. Deleting a schedule, or
  pausing it, leaves the session and every worker it opened alone.
- `run` holds a tick now, enabled or not, and refuses while one is held.

A schedule shows whom it wakes and, while it holds one, since when.

## Waking a bot

A schedule for a bot wakes its Home Chat by default. It opens the chat on
demand and delivers the prompt when the bot can take a new turn. A turn in
progress or a wait for the user holds the tick. The host keeps one tick
across restarts, using the same held-tick and missed-time rules as for
sessions. The bot sees which schedule asked. The work host can deliver the
first prompt of a Home Chat whose agent needs one before it can take messages.

A bot schedule in task mode queues an ordinary task of the bot's project,
led by that bot. The prompt is the task's request and the schedule's name
supplies its title within the project task title limit. The task says which
schedule queued it and the schedule skips its next time while that task
remains unfinished. An optional profile chooses the workers' launch.

Bot schedules get their location from the bot. If the bot is missing, the
schedule pauses itself and says why. Deleting a bot removes its schedules.
While the project is archived, Home Chat and tidy schedules refuse manual
runs and fail due ticks. They discard held ticks and resume at the next
due time after the project returns. A tidy that fails to start shows a
single failed run.
The Local Issues sheet and schedule listing show the bot and mode.

The bot's sheet lists the schedules that wake the bot or queue its tasks, and
no others, and makes, enables, pauses, runs and deletes them with the same rows
and form as the Local Issues sheet. Its form also chooses between the Home Chat
and a project task. The nightly tidy keeps its own switch there. The phone's
bot editor does the same ([Android](android.md#bot-schedules)).

## Reports

What a scheduled run says at its end is kept as a report: its title, which is
the schedule's name, when it was written, the bot that wrote it, the project,
and its words as Markdown. It is read on its own, apart from the conversation
it was written in.

- A run in a bot's Home Chat gives the last words of the turn its tick began.
  The tick tells the bot so.
- A run that queued an issue or a task gives the words its session ended a turn
  with, once the issue is done or its leader waits for the user's reply. When
  several turns ended, the fullest of those words is kept, so that neither a
  question whether to close nor a word of thanks takes the report's place. A
  fuller one written while the task goes on replaces the one kept for the run
  and is unread again.
- A run that failed, was cancelled or closed, or ended without words leaves no
  report. A schedule that wakes a session or tidies a memory leaves none.
- A report belongs to the project of its bot or task, or to the one project
  that holds the schedule's directory; otherwise it belongs to no project.
- A report holds at most 64 KiB; a longer one is cut and says so. Each project
  keeps its latest twenty, as does each directory outside the projects.
- Reports outlive their schedule, bot, issue and session. Changing or deleting
  any of these leaves them as they were.
- A report is unread until [Catch Up](catch-up.md) is acknowledged past it.
  Opening one does not mark it read.

Reports are read in the [project's details](details.md#project-overview) and
in Catch Up, on the desktop and on Android. A report leads to the session that
wrote it while that session is listed, and else to its issue while it exists.

## From the command line

`tsumugi schedule` works as `tsumugi issue` does, with `--json` and
`--instance`, and follows Orca's `automations` in its words.

```
tsumugi schedule list [--bot <bot> [--project <project>]]
tsumugi schedule show <schedule>
tsumugi schedule create --name <name> --prompt <text|-> --trigger <hourly|daily|weekdays|weekly|every|once>
    [--at "YYYY-MM-DD HH:MM"] [--time HH:MM] [--days mon,thu] [--timezone <zone>] [--dir <path>]
    [--profile <name>] [--missed-run-grace-minutes <n>] [--disabled]
    [--every-minutes <n>] [--session <code> | --bot <bot> [--project <project>] [--as-task]]
tsumugi schedule edit <schedule> [schedule fields except the target] [--default-profile] [--enabled|--disabled]
tsumugi schedule run <schedule>
tsumugi schedule runs <schedule>
tsumugi schedule remove <schedule>
```

A schedule is named by its number or the start of its id. `run` queues the
request now, enabled or not, and is refused while the last request is
unfinished. `--session` names the session a new schedule wakes by its code, which has to run, and without `--prompt` the tick carries a short standing request to look at how the sessions it opened stand. `--every-minutes` goes with `--trigger every`, and `--at` with `--trigger once`. Without `--timezone` the time zone of the work machine is used.
`--bot` takes the bot's name or id in a project. Without `--project`, it uses
the project of the working directory or a full bot id outside a project.
Use `--as-task` for task mode. A bot target is exclusive with `--session`
and `--dir`. For a bot schedule, `run` holds a Home Chat tick or queues a
project task according to the mode, even while the schedule is paused.

A failed command exits 1 and a command not understood exits 2.

## Tests

- a one-time cadence needs a date of the calendar and is read back as it was written
- a one-time cadence is told by its month, day and time
- a memory tidy cannot be one-time
- a one-time schedule is due once at its time and never again
- a one-time time in the hour a clock skips or repeats follows the other cadences
- minutes from now fall on a whole minute, and in UTC where the clock repeats
- a one-time schedule goes away once its tick is delivered and a restarted host delivers nothing again
- a one-time schedule held for a busy bot is delivered once when its turn ends
- a one-time schedule that queues an issue goes away and leaves the issue
- a one-time schedule missed past its grace stays paused and says it was missed
- a one-time schedule cannot be enabled or moved to a time that has passed
- a one-time schedule waits for a sleeping session and pauses for one that ended
- a wake-up is enabled as it is set and wakes the bot of a Home Chat and else the session
- a wake-up outlives a new Home Chat and a restarted host and is delivered once
- a tick reaches Claude Code naming no sender, as Claude Code drops one that names an empty one
- a cancelled wake-up is not delivered
- wake-ups are bounded for each owner and listed and cancelled only by their owner
- a one-time trigger is composed from its date and time
- a one-time schedule is sent only to a peer that reads it
- archived projects refuse bot ticks and resume at the next due time
- a held tick expires before delivery
- a missed time replaces an older held tick
- a failed tidy replaces its delivery

- a bot chat tick is delivered once and names the schedule and its journal
- a busy bot chat holds one tick across a restart
- a bot chat opens only for a held tick and waits for the user
- a bot chat that needs terminal input keeps the scheduled prompt outside the inbox
- a missed bot chat tick is skipped and a missing bot pauses the schedule
- a bot chat schedule run by hand holds a tick without queueing an issue
- a bot task schedule queues only one unfinished bot led project task
- a bot task schedule run by hand queues a project task and pauses if the bot is gone
- a bot target defaults to chat when no mode is stored
- a bot schedule takes a bot and project and refuses conflicting flags
- a bot schedule is sent only to a peer that reads its target
- the form makes a schedule for the bot in its home chat or as a project task
- the form of the issue sheet queues in its directory whatever the mode
- a time or day that cannot be read makes no schedule in either sheet
- a bot's sheet lists only the schedules that give that bot work
- the next draft is another schedule that keeps when it runs
- a form missing what it needs or naming a stopped session is not ready
- deleting a schedule asks first and only one row asks at a time
- a row's change under way leaves the form's button as it was
- a row's failure is told on the row and not by the form
- the interval field says the range it takes
- bot schedules are offered only where the work host reads their target
- a home chat run gives the last words of its own turn and not of the turns around it
- an issue run gives the fullest words a turn ended with
- a failed turn and a turn without words give no report
- a long report is cut on a character and says so
- a report is kept once for a run, and a fuller one replaces it and is unread again
- only the latest twenty reports of a project are kept
- a report outlives its schedule, bot and issue
- a run waits for its turn to end and to be written down, and stops waiting for one without words
- a run that failed waits for its retry and one that was cancelled or closed leaves no report
- a run of a schedule that wakes a session or tidies a memory awaits no report
- a database from before reports gains them without turning finished issues into reports

## Auto-nudge

Turn on Auto-nudge for one session in Details, Android Session Info or with
`tsumugi session auto-nudge <session> --on [--idle-minutes 10] [--max 3]`.
It starts off and ends on close or with `--off`.

After ten uninterrupted idle minutes with pending or active Timeline work,
the host asks the agent to continue. It leaves sessions waiting for you,
workers or queued messages alone and yields to a wake or schedule due
within the idle interval.

Manual input, Timeline changes and new workers reset the count. Settings
and counts survive host restarts. After three unanswered nudges the next
eligible interval turns Auto-nudge off and raises Attention once.
