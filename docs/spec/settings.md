# Settings

Tsumugi's settings are changed in its Settings window, opened with Command
comma or the gear in the header. It configures the
[machine](remote-execution.md#machines) of the selected tree row or the tab
shown, which its title names: its agents, programs, skills and working paths.

Its sidebar lists that machine's work settings under the machine's name,
and below them, under All machines, what belongs to this computer for every
machine: the appearance and its themes, the window, the console panel's
console and prompt with their embedded Neovims, what the details panel is
made of, the key bindings, accepting connections from other computers, and
Machines, the work machines kept with how each is reached. These stay
editable while the machine cannot be reached. Changes apply to windows using the same settings owner and remain
for the next run. The settings and key binding files are saved whole, never
left half written, and one kept elsewhere and linked to is saved where it is
kept, the link left as it is. A stale save is refused rather than overwriting newer work
settings.

Accept connections also has an Internet (Tailcat) switch for the
[Tailcat service](remote-execution.md#paired-work-machines) of the default
instance. It shows when Tailcat is missing or needs a different version.
The operator can copy the computer key and connection addresses, choose a
local address and show either address as a QR code. The Tailcat address
and its QR code stay hidden until revealed and hide again on leaving the
pane or disabling the service. The operator can see how long pairing
remains open, extend it or stop it, and must confirm revoking a client.

The appearance, the light theme and the dark theme are chosen once, on this
computer, and the window writes them into the work settings of each
machine it reaches and can write to, once as it reaches it where they
differ and again whenever you change them, leaving the machine's other
settings as they are. One changed there otherwise, by hand or by another
computer, is kept until the window starts again or you change them. Each
work host goes on choosing the theme from its own settings, so it keeps
doing so with no window
open; one that cannot be written to keeps the appearance it last had. Only
the theme's name is written: a theme of your own is read on the work machine,
from `themes/` beside its own `settings.toml`, so one kept only on this
computer is not found there.

Which of the machine's meters the details show is what this computer places
in the details panel, and a work host samples only what a window shows; the
`[usage]` table of a work machine's `settings.toml` is what it samples for a
window that does not say.

## Terminal display

Console settings choose the display of the focused console on this computer.
On Linux, kitty itself can draw agent session consoles and terminal tabs inside
an X11/XWayland Tsumugi window; with kitty chosen, a window that starts where an
X server is reachable opens through it, even in a Wayland desktop. Choosing
kitty in a window already open on Wayland takes effect once Tsumugi starts
again. GTK3 VTE can draw terminal tabs, also in native Wayland windows. Switching displays keeps the running program and scrollback.
All displays use Tsumugi's input routing. The built-in display and VTE use
Tsumugi's console font and theme; kitty draws in the console's font family at
its size and with the colours supplied by Tsumugi. It does not read the
user's own kitty configuration, so settings there, such as a cursor trail,
do not apply.

The built-in display remains available when the selected display cannot
start or the platform does not support it, and the window says why it fell
back. It also draws terminal images and,
unless kitty draws consoles, file editors through Neovim's GUI. Conversation views, the prompt, the console reader
and unfocused splits keep their existing displays.

In the egui console and prompt, the input method's active segment is highlighted
during composition when the input method reports it.

On Linux the webview window's built-in display draws the focused session or terminal on the
GPU, in X11 and Wayland windows alike: the text grid, the cursor, scrolling
and what an input method composes in the console. The page draws the console
instead while it shows an image, while the reader is open, and when the GPU,
its device or its surface is unavailable or lost. A font that is not
installed, Tsumugi's own included, and any weight but 400 are left to the
page as well, since the renderer would draw another.

Starting the window with `TSUMUGI_BUILTIN_GPU=0` leaves every console to the
page. With `TSUMUGI_BUILTIN_GPU=1` that window draws sessions and terminals
with the built-in display whatever display is selected, so that it can be
compared with another; editors keep the display selected.

A file editor drawn through Neovim's GUI follows changes to its colorscheme
even while its tab is hidden. Where the editor leaves the foreground or
background unset, it uses the window theme's colour.

## settings.toml

The settings are kept in `settings.toml`, in `$XDG_CONFIG_HOME/tsumugi/`, or in
`~/.config/tsumugi/` when `$XDG_CONFIG_HOME` is unset. Tsumugi
writes it whenever a setting changes, so comments in it are not kept. A
setting it does not name uses its default. Invalid or unreadable configuration
is reported in the main window and Settings, and Tsumugi refuses to overwrite
it until corrected. The window remains available, while sessions cannot start
sessions of their own. Sessions already running continue.
A value out of reason is brought into it.

The [settings reference](reference/settings.md) lists every setting, table by
table: its type, its default and what it does.

A program started through the shell is started by the shell `[shell]` names,
or your login shell, with the program and its arguments handed over as they
are; a POSIX shell or fish can do so. The Settings window changes the same
settings, a command written there as a shell would split it.

Agents holds the [profiles](#profiles). Programs holds the shell and Neovim
options.

### How work finishes

Set `finish` to `merge` or `pull_request` in the work host's `settings.toml`.
Each `[[finish.repositories]]` names a repository by `path`, the path of its
primary checkout, as a gate does. Each `[[finish.projects]]` names a project
by `project`, its id as shown by `tsumugi project list --json`.

A repository's choice takes precedence over the default of the project
whose task is working on it. A session outside a project task uses the
repository choice alone. With neither applicable choice, including in a
settings file written before these tables existed, the host uses `merge`.
The work host reads the user's settings to decide whether it may
[open a draft](opening-sessions.md#opening-a-draft-pull-request) for an agent.
A configured gate must pass before the work host publishes the change.

### Agent setups in the Settings window

Under Agents the sidebar lists every profile, marking the one new sessions
start from, then a new profile. Each entry opens a page of its own, by
pointer or keyboard; when the profile a page shows is gone, the page of the
default profile is shown instead.

A profile's page holds all of it: its name, its agent, its login, whether its
usage is polled and, when its agent reports usage limits, which kinds of
limits the details panel shows for it, the options for its new sessions, only
its agent's being offered, and, folded away, its launch. There it is chosen
for new sessions, duplicated and deleted. A new profile, made or duplicated,
is given an id drawn at random, which tells nothing of its name and never
changes. The window shows a profile by its name and never by its id.
Changing a profile's agent resets what it held for the agent before, its
options, its login, its command and its usage limit selection, and says so.
The profile new sessions start from cannot be deleted. Session and launch
changes reach new sessions only.

A profile's login is your terminal's or the profile's own. Your terminal's
is its agent's program as it runs outside Tsumugi, so logging in or out of it
there changes it here too, and every profile that uses your terminal's
shares it. The profile's own is a login, history and settings of its own,
kept in a folder of its own, named by its id, under `tsumugi/profiles` in the
data folder (`$XDG_DATA_HOME`, or `~/.local/share`). Its `home` is written
when it is chosen, once, as an absolute path through the links of the
folders that exist, and never rewritten; the page shows it. A folder that
is there already, as one a deleted profile left, is never taken for a new
login: the new one is numbered past it. A new profile
uses your terminal's login; a duplicate uses your terminal's when the
profile it copies does, and else a login of its own, not logged in yet.
Choosing your terminal's again logs nothing out and leaves the folder as it
is; choosing the profile's own again before Settings closes uses it again,
and after, a new one.

Deleting a profile asks first. A profile on your terminal's login is just
deleted; Tsumugi touches nothing of its agent's own environment. One with a
login of its own asks each time whether to delete its folder too, which is
left unchosen and warns that the login, history and settings in it are lost
and that the sessions that ran in it can no longer be resumed. Left
unchosen, the folder stays as it is and its path is shown once the profile
is deleted. A folder Tsumugi did not make, outside `tsumugi` in the data
folder, is never deleted; the path is shown to delete by hand. Deleting the
folder is refused, and the profile kept, while sessions run in it, naming
them. Sessions that started from a profile keep running after it is
deleted, and are resumed, as the settings they started with say.

The login is shown as logged in, not logged in, unknown, or with its agent's
program not found, as the profile's program says when asked there; Tsumugi
takes no login for granted. It is asked when the page is first shown, when
asked again, and when its login terminal ends, never over and over. Open
login terminal starts a terminal, listed in the tree as any other, that runs
the program's own login where the profile's sessions run, the way a session
of it is started; the user logs in in it. Pi logs in only from its own
interface, so its login terminal opens Pi with `/login` typed in. OpenCode's
login terminal runs its own `auth login`, which asks which provider to
connect. While that terminal is open the login is waited for: asking again
ends the wait only when the program says it is logged in, and cancelling
ends the terminal, as closing it does, and asks again.

The Settings window offers the font among Tsumugi's own, which is drawn when
none is named, and the families installed whose letters and digits are all
as wide, the console being a grid. A family the settings name that is not installed is offered as
such and kept, drawn in Tsumugi's own meanwhile, until another is picked.

In the egui window, changing the console font or its OpenType features
also changes open consoles. Ligatures keep the same grid cells for the
cursor and selection. Turning them off suspends the whole feature list
without losing it. On Linux the egui console picks the requested weight
from the family's available static faces. The bundled family offers regular
and bold. Characters missing from it still use system fonts.

A theme is one of those Tsumugi comes with, as many light as dark, each taken
from a theme for Vim or Neovim whose licence lets Tsumugi ship it (Nightfox and
its sibling themes, TokyoNight, Catppuccin, Gruvbox, Kanagawa and Rose Pine
among them), or one of your own: a file in `themes/` beside `settings.toml`,
named as the theme, in Ghostty's theme format, so a theme file from Ghostty
works as it is. Of it, Tsumugi reads the sixteen colours, the background, the
foreground and the cursor's colour. Your file of the same name as one Tsumugi
comes with is used in its place. A theme whose background is darker than its
text is a dark one, any other a light one; one that cannot be read counts as
dark. Settings naming Tsumugi, the theme of Tsumugi's own that earlier versions
offered, are drawn in Nightfox.

You choose a light theme and a dark theme, Solarized Light and Solarized Dark when you
choose none, and the appearance: System follows macOS, switching within a
second of macOS turning light or dark, as it does on its own when set to Auto;
Light and Dark keep to one theme. The Settings window offers for each only
the themes of its kind, and keeps a theme the settings name that is not among them in view until another is picked. The
theme follows macOS whether a window is open or not, so a session started with
none open takes the theme of the appearance in force. The whole window is
drawn in the theme's colours, and a new theme reaches the consoles already
open. A program started in a console is told the theme's colours from the
first time it asks, so one that picks its look by the background as it
starts, as Neovim does, picks the theme's.

### Neovim in the theme's colours

Every session and terminal is started with `$TSUMUGI_THEME_FILE` naming a
file of its environment that holds the colours of the theme in force, with
`$TSUMUGI_NVIM_SITE` naming the folder of Tsumugi's that holds the colorscheme
below, and with `$XDG_DATA_DIRS` starting with a folder of Tsumugi's, followed by the
folders the work host was given, or `/usr/local/share:/usr/share` when it was
given none. The file is in Ghostty's theme format, one `key = value` a line:
`palette = N=#rrggbb` for each of the sixteen colours, then `background`,
`foreground` and `cursor-color`, every one of them written, Tsumugi's own
colours being written out as any theme's. The work host writes it on the
work machine within a second of starting and of the theme changing,
by setting or by the system's appearance, and replaces it whole, so it is
never read half written.

Through that folder every Neovim a session runs finds a colorscheme named
`tsumugi`, which Tsumugi never chooses for you. Choosing it, as

```vim
if exists('$TSUMUGI_THEME_FILE') | colorscheme tsumugi | endif
```

does in a Neovim configuration, sets `'background'` by the theme's kind and
draws Neovim's default highlights in the theme's colours: the text and the
ground are the theme's foreground and background, the colours of the
default's accents are the theme's own of the same hue, and the greys between
are shades of the theme's foreground on its background. A terminal Neovim
opens takes the sixteen colours of the theme in force as it opens, and keeps
them. While it stays chosen, the colorscheme follows
the file, so a new theme reaches the Neovims already running; choosing
another colorscheme stops it following. Where the file is missing or cannot
be read, the colorscheme draws Neovim's default highlights until it can.

A plugin manager that resets `'runtimepath'`, as lazy.nvim does unless
`performance.rtp.reset` is false, drops the folder `$XDG_DATA_DIRS` gave. In a
Neovim Tsumugi starts itself, [below](#tsumugis-own-neovims), the colorscheme
is found all the same. In one you start in a terminal, keep the folder, as
lazy.nvim's setting does:

```lua
performance = { rtp = { paths = { vim.env.TSUMUGI_NVIM_SITE } } }
```

#### Tsumugi's own Neovims

A Neovim tab's Neovim, which also draws a file and a diff opened in Neovim, the
prompt's and the console reader's have `g:tsumugi` set to true and
`g:tsumugi_role` to `editor`, `prompt` or `reader`, before the configuration is
read, so that one shared with the everyday Neovim can tell where it runs. A
Neovim you start in a terminal has neither. Choosing `tsumugi` in one of them
adds `$TSUMUGI_NVIM_SITE` back to its `'runtimepath'` where that was dropped.
The prompt's Neovim is given `$TSUMUGI_THEME_FILE` naming the colours the
prompt is drawn in.

`follow_theme = true` under `[neovim]`, "Follow Tsumugi theme" on the Programs
page, off unless set, draws a Neovim tab's and the prompt's Neovim in the
colorscheme with no change to their configurations: it is applied once startup
has finished, again as the theme changes, and again after another colorscheme
is chosen or a `FocusGained` repaints `Normal`. Applying it announces no
`ColorScheme`, so highlights a plugin defines only on that event are gone
until the event is next announced. It acts on a Neovim started after it is
turned on or off. Off, Tsumugi chooses no colorscheme.

An unknown setting makes the file unreadable, so a misspelt one is not
silently ignored. `naming_model` and `projects_dir`, which earlier versions
wrote, are read and dropped. `theme`, the one theme earlier versions named, is
read as the light or the dark theme by its kind, with the appearance kept to
that kind, so the look stays as it was; it is dropped the next time the file is
written.

## General and agent presets

General sets the output language for session summaries, AI actions and session
guidance. Delegation controls whether workers consult their opener first.

Each `[[presets]]` entry gives a disposable session a unique nonempty `name`
across projects. It has no memory or home chat. Optional fields are a one-line
`description`, a `profile` id (defaulting to the usual profile), `model` and
`effort` (defaulting to that profile's choices), a `skill` name and a role
`prompt`. Ordered `[[presets.fallbacks]]` entries name a replacement `profile`
and optional `model` and `effort` for the usage guard.

Old worker tiers become presets with their original names. Saving drops
retired leader settings.

## MCP servers

The MCP servers page, below Programs among the work machine's pages, keeps the
[MCP servers](mcp-servers.md) of the machine the window edits: registered
ones, search of the official registry, and the servers other tools already
have. Unlike the other pages it does not change `settings.toml`: each switch,
save and delete is made at once on the work host, so the window shows nothing
as unsaved there. Like the other work pages it cannot be used while the
machine cannot be reached, and it needs a work host new enough to keep MCP
servers.

## Prompt suggestions

The Android app offers prompts to tap above its input field
([the app](android.md#sending)). Under Prompt suggestions in the Settings
window, and `[suggestions]` in `settings.toml`
([reference](reference/settings.md#suggestions)), you choose what the work
machine makes of them:

- **Suggest prompts** switches them on or off. Off, no suggestion is read and
  no agent is run for one, and the app shows none. It is on by default.
- **Ask a model for more** names a profile and its model, such as Claude's
  `haiku`, which the work host runs once through the profile's agent, in its
  non-interactive mode and login, after a turn ends, for a few short
  follow-ups in the language of the conversation. It is off by default, so
  nothing is spent until you choose a profile. The model is one that profile
  lists; the agent's own default when left empty.

The agent's own suggestion costs nothing. It is read from the screen only for
a session the phone shows or one that waits on you, and the agent is run at
most once for a turn that ended, and again only for the next one. What the run
cannot start or does not answer shows no suggestion and nothing else. Of each
line the model answers, only a list marker (`1. `, `2) `, `- `, `* `, `• `)
and quotation marks that hold the whole line are taken off: a prompt that
begins with a digit or a mark, such as `3件とも…` or `--force …`, keeps it.

## Voice input

What you [dictate on the phone](android.md#dictation) is corrected on the work
machine by a model run once through a profile's agent, in its non-interactive
mode and login. No other program and no API key is needed. Under Prompt
suggestions in the Settings window, and `[voice_input]` in `settings.toml`
([reference](reference/settings.md#voice_input)), **Choose the model** names the
profile and its model. Left off, the work machine takes the model chosen for
suggestions, else the profile new sessions start from, with `haiku` when that
is a Claude profile and the agent's own default otherwise.

## Skills

Under Skills in the Settings window you see and manage the skills on the work
machine of the sidebar's name: the ones agents read from their skills folders
([skills](skills.md#managing-skills-from-a-window-or-a-phone)). A work host
too old to answer is told so on the page, which offers nothing else; so does a
machine that cannot be reached, like the rest of that machine's settings.

- **What there is.** Every skill is listed with its description, the place it
  is in and where it came from: shipped, a shipped one you changed, installed
  from a repository, a link, or your own. The list narrows by origin and by
  place, and by words of a skill's name or description. Choosing one reads its
  `SKILL.md`, and says when only the start of a long one is shown.
- **Deleting.** A skill is deleted only after you confirm. The question says
  what follows: a link is removed and what it points to is left; any other
  copy is moved to a backup, whose place is told afterwards.
- **Skills tsumugi ships.** Each is shown with how it stands in every place:
  not there, current, from an earlier tsumugi, changed, or another skill's
  folder. You install one into the places you choose, or bring every shipped
  skill that is already in place up to date, and are told what came of each
  place with the reason of each that was left alone. A changed copy is left
  alone; replacing it is a separate choice that says the copy is moved to a
  backup first.
- **Skills other people published.** You name a skill, as `owner/repo`, with a
  path or `@skill`, or as the address of a GitHub repository, or search
  skills.sh and pick a result tsumugi can fetch, then choose the place and,
  if you like, another folder name. A repository with several skills asks you
  which. Nothing is written yet: a screen shows the repository and the commit
  read, the folder that would be made, what stands in its way, each file with
  its size and the whole `SKILL.md`, and warns that a skill written by someone
  else can tell your agents what to do. Only Install on that screen writes it,
  and it is not offered while something blocks it. It never replaces a skill
  that is there; another name installs beside it.
- The list is read when the page opens and again after anything that changed
  it.

### Tests

- the skills of the list narrow by origin, by place and by words of the name or description, together
- the entries are grouped by place in the order the places are listed
- an origin and a standing are named in words, and a link says whether it is broken
- a work host older than protocol 62 is told to update and a newer one is not
- a search result that cannot be fetched cannot be chosen, and another folder name is asked only when one is typed
- adding a skill goes from naming it through choosing among several to a confirmation, and back out of any step
- a proposal with a blocking conflict cannot be confirmed, one with only a warning can, and a confirmation is not sent twice
- the confirmation lists the files with their sizes
- an outcome that failed or was left says why, and one that replaced a copy says where the backup is
- forcing a replacement is asked for apart from updating and only after the confirmation naming the backup
- deleting asks first, and says a link alone is removed

## Profiles

A session starts from a profile, which names the agent it starts, where the
agent keeps its login, how the agent is launched and the agent's own options
for its sessions. Each `[[profiles]]` table is one profile, and `profile`
names the default profile, the one a new session starts from when it names
neither a profile nor an agent. A file that names no `profile` takes its
first profile as the default.

```toml
profile = "claude-work"

[[profiles]]
id = "claude"
name = "Claude Personal"
agent = "claude"

[[profiles]]
id = "claude-work"
name = "Claude Work"
agent = "claude"
home = "/Users/me/.local/share/tsumugi/profiles/claude-work"

[profiles.launch]
via_shell = true

[profiles.claude]
model = "opus"
effort = "high"

[[profiles]]
id = "codex-review"
name = "Codex Review"
agent = "codex"

[profiles.codex]
sandbox_mode = "read-only"

[[profiles]]
id = "pi-local"
name = "Pi Local"
agent = "pi"
home = "/Users/me/.local/share/tsumugi/profiles/pi-local"

[profiles.pi]
model = "ollama/qwen3:8b"
thinking = "low"
tools = ["read", "grep", "find", "ls", "bash"]
```

A profile's `id` is how everything else refers to it, and it is kept when
the profile is renamed: renaming changes `name` alone. An id is lowercase
letters, digits and `-`, starts with a letter or a digit, and is at most 64
characters long; no two profiles share one. An id written by hand, or made
from a name by an earlier version, is read as it is written and never
rewritten. `agent` is `claude`, `codex`,
`pi`, `opencode`, `cursor`, `antigravity` or `generic`, and the profile holds options for that agent alone:
`[profiles.claude]` for Claude Code, `[profiles.codex]` for Codex,
`[profiles.pi]` for Pi, `[profiles.opencode]` for OpenCode,
`[profiles.cursor]` for Cursor CLI, `[profiles.antigravity]` for Antigravity,
`[profiles.generic]` for a command agent,
each left out for the agent's options with nothing chosen. The reasoning effort
a profile starts at is `effort` for Claude Code and Antigravity,
`reasoning_effort` for Codex and `thinking` for Pi; empty, it is the agent's own
choice. OpenCode, Cursor CLI and command agents have none: OpenCode's
`#variant` and Cursor's model names are part of the model. An `antigravity` or `generic` profile
keeps no login of its own, and a `generic` profile names its program in `launch.command`. `[profiles.launch]` says how
the agent is started, as `[neovim]` does for Neovim. `poll_usage = false`
stops every ask for the usage limits of the profile's login; left out, they
are asked. `[profiles.usage_limits]` chooses which kinds of account usage
limits the details panel shows for the profile, with `session`, `week` and
`models` ([reference](reference/settings.md#profiles)); left out, every kind
reported is shown.

Each agent has a default profile of its own: the default profile when it
starts that agent, else the agent's first profile, in the order
the file lists them. A session that names an agent but no profile starts from
that agent's default profile; an agent with no profile starts as the profile
Tsumugi comes with for it.

A profile without `home` runs in its agent's own environment, the program as
it runs outside Tsumugi, shared with your terminal, for which Tsumugi sets no
state directory. `home` gives the profile a login of its own: the directory
its agent's program keeps its login, history and settings in, apart from
every other. It is an absolute path, fixed when the login is made. The
program tells logins apart by the directory as it is written, so `home` is
written one way only: without `~`, `.` or `..`, and with no `/` doubled or
at its end; no two profiles name the same one. The agent's
program logs in and keeps its credentials in that directory itself; Tsumugi
keeps none.

A profile with a login of its own starts its agent's program, and asks it
anything, with `home` as the program's state directory, which Tsumugi makes
when it is missing and puts nothing in itself, apart from the skills you
install there with [`tsumugi skills`](skills.md). None of the variables that
would carry another login, or move the program's state elsewhere, reaches
it, even when the shell it is started through sets them again. Its launch
cannot set them either, nor the state directory: a session of a profile
whose launch does is refused, naming the variable. In the agent's own
environment the launch sets what it likes.

Pi keeps more than its logins in its state directory, so a Pi profile with a
login of its own also keeps its sessions there, whatever a project's own Pi
settings say, and loads only the skills in the `skills` folder of its
`home`, beside the one Tsumugi gives every session: none of those every Pi of
the user shares. The context files of the directory it works in, such as
`AGENTS.md`, are read all the same. Pi tells whether it can reach one
provider, never whether it is logged in at all, so a Pi profile's login is
shown as logged in when the provider of its model is ready, and as not
logged in when it is not.

OpenCode keeps its logins, conversations, configuration and caches in folders
of its own, so an OpenCode profile with a login of its own keeps all of them,
and the output of the commands it runs, in its `home`; the commands a session
runs are given back the folders of the environment Tsumugi runs in. OpenCode
connects every provider whose key it finds in its environment, so in a login
of its own it gets only the variables that locate the user, the terminal and
the network, Tsumugi's own, and those the profile's launch sets: a key or a
toolchain's folder its sessions need is set there. The user's home stays the
user's, so the skills OpenCode finds there are every profile's. An OpenCode
login is shown as logged in once OpenCode lists any provider connected in
it, a key it found in the environment among them; one shown as not logged
in says that free and local models need no login.

A file that names no `profiles` holds the profiles Tsumugi comes with, one
for each agent, named after the agent, which start it in its own environment
as its program's own settings say, with `claude` as the default profile
unless `profile` names another of them.

### Local models for Pi

Pi reaches a model server of your own, such as Ollama, as a provider named
in Pi's own configuration, in its state directory: the profile's `home`, or
Pi's usual one in its own environment. A profile then names the model as
`provider/id`, such as `ollama/qwen3:8b`, and its login is shown as logged
in. Pi lists only the models named there, and Tsumugi neither starts the
server nor fetches a model for it.

### Local models for OpenCode

OpenCode finds an Ollama running on this machine by itself. One elsewhere, or
any other OpenAI-compatible server, is named as a provider in OpenCode's own
configuration, under the profile's `home`, or where OpenCode usually keeps it
in its own environment. A profile then names the model as `provider/model`,
such as `ollama/qwen3:8b`. Tsumugi neither starts the server nor fetches a
model for it.

### Archived profiles

Earlier versions kept profiles no longer used with `archived = true`. Such a
profile is read as if it were not in the file, and is dropped the next time
Tsumugi writes it; its folder is left as it is.

### Files written before profiles

Earlier versions kept one launch and one set of options for each agent, in
`claude`, `sessions`, `codex` and `codex_sessions`, and the agent new
sessions started with in `agent`. A file that names no `profiles` reads
them as the profiles Tsumugi comes with, each in its agent's own environment,
`claude` from `claude` and `sessions` and `codex` from `codex` and
`codex_sessions`, with the profile of the agent `agent` names as the
default; sessions start as they did. The next time Tsumugi writes the file,
it writes profiles in their place. A file that names `profiles`, `profile`
or `connections` beside any of them is refused, naming them.

### Files written with connections

Earlier versions kept logins apart from profiles, each `[[connections]]`
table one with an `id`, a `name`, an `agent` and a `home`, and a profile
named the one it ran in by `connection`. Such a
file is read with each profile given the `home` of the connection it names,
so its login, history and settings stay where they were; a profile that
names none, or its agent's key, runs in its agent's own environment as
before. When several profiles name one connection, the first of them in the
file keeps its folder, and the others run in their agent's own environment:
the main window and Settings name them until the file is written again, and each can be given a login of its own, logged in anew.
No folder is moved or removed. A connection the file names that it does not
define, one of another agent, one whose `home` is not written the one way,
and a profile that names both `connection` and `home` make the file
unreadable, as before. The next time Tsumugi writes the file, it writes
`home` in the profiles and no `connections`.

Sessions recorded before keep running, and are resumed, in the folder they
started in, whichever profile has it since.

## Neovim

The prompt and the console's reader run the Neovim the macOS app carries, of
the version its About page names, or the program `TSUMUGI_NVIM` names when it
is set; built from the source, they run `nvim` on `PATH`. A file or a
directory opened from the window opens in the `nvim` on `PATH`.

The prompt and the console's reader each run in a Neovim of its own, apart
from the one you use every day and from each other: neither reads another's
configuration or plugins, and each keeps its history and swap files to
itself. The prompt's configuration is `prompt/nvim/init.lua` beside
`settings.toml`, and the reader's `console/nvim/init.lua`, each read when
it starts; their other files are kept in `tsumugi/prompt/nvim` and
`tsumugi/console/nvim` under Neovim's data and state folders. Each has its
`'background'` set to the theme's, light or dark, as it starts and whenever
the theme changes, so its colour scheme draws text that shows on the theme.
The Settings window's Console panel page names each configuration's
folder, copy its path, show it in the Finder, and edit its `init.lua` in a
Neovim of the main window, as a file of the tree is edited; the folder is made
when it is not there yet.

A configuration can change everything Tsumugi sets in these Neovims except
what the window relies on. The prompt and the reader have no status line, tab
line, window bar or command line, ignore no events, keep the theme's
`'background'`, and hold their text in a scratch buffer of the filetype
`tsumugi-prompt` or `tsumugi-console`. The prompt's text can always be changed.
The reader's text stays as the console draws it: unwrapped, unfolded, with nothing
concealed or beside it, and unable to be changed. Its keys that would leave
the reader, `:` and Ex mode, quitting, and `<C-w>`, stay without effect in its
text, and a split or a tab opened in it closes at once; a floating window, as
a plugin's picker or notification opens, stays, with its own keys. These
are set again whenever a configuration, a filetype plugin or a plugin changes
them. The keys the window itself gives these Neovims, to start writing or to
scroll the reader, work whatever the configuration maps them to. The rest, such as line numbers,
completion options or messages, is set before the configuration is read, so
setting it in `init.lua` or a filetype plugin is enough. `g:tsumugi` and
`g:tsumugi_role` are set before the configuration too
([Tsumugi's own Neovims](#tsumugis-own-neovims)).

The window draws the command line, messages and the completion menu Neovim
gives its interface. A plugin that takes them for itself, such as Neovim's
experimental `vim._core.ui2`, leaves the window without them; noice.nvim
leaves them to the window but draws notifications over the text. A
configuration shared with the everyday Neovim leaves such plugins out where
`g:tsumugi` is set.

The prompt's keys for Tsumugi's actions ([keys](keys.md#areas)) are
mappings set before the configuration, which may map those keys, or others,
as it likes. `:Tsumugi <action>` runs any action a binding can name, as in
`:Tsumugi prompt.send` or `:Tsumugi console.send Escape`.

What the prompt offers as it is written ([the prompt](prompt.md)) comes from a
language server named `tsumugi`, attached to the prompt's buffer inside its
Neovim, and is shown by Neovim's own completion. A configuration that
completes with a plugin of its own sets `g:tsumugi_autocomplete` to false; the
plugin finds the offers as that language server's completion.

A configuration saved while its Neovim runs, `init.lua` or a file under the
folder's `lua/`, starts that Neovim again, which reads it as it reads it at
start. The prompt keeps what is written and the cursor, and the reader, while
the console is read, keeps where it was scrolled to and the cursor, showing the
console as it is then. A configuration that fails says so in a message, as it
does when the Neovim starts. One that saves itself as its Neovim starts is
read again at once only the first times in a row; after them each start
waits as one that quits as it starts does.

Either Neovim that quits is started again. The prompt started again holds
what was written in it, with the cursor where it was; the console read when
its reader quits is shown live. One that quits as it starts, as a
broken configuration makes it, or cannot be started is tried again after a
wait that grows while it keeps failing, the status line saying so; fixing
the configuration is enough to bring it back, without restarting Tsumugi.

## Tests

- a profile's `effort` is read from and written to its `[profiles.claude]`
  table, and a preset's from its `[[presets]]` entry
- a repository's finish choice overrides a project default, including
  an explicit merge in a project finishing by pull request
- a task takes its own project's default when its repository has no override
- the repository choice is read by primary checkout and the project choice
  by id, so renaming the project keeps its choice
- a session outside a task cannot take a project's opt-in
- settings from before finish choices keep work finishing by merge
- the MCP servers page is one of the machine's pages, offline like the others,
  and is not part of the settings file's saving
