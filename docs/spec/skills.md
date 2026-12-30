# Skills

Tsumugi ships skills that agents read from their own skills folders, such as
the one that tells an agent how to open a session beside the user's
([opening sessions](opening-sessions.md)). `tsumugi skills` lists them, prints
their guides, and puts them into the skills folders of your profiles. It acts
on files alone and needs no window and no host running.

## What is installed

A skill is installed as a short stub: when to use it, and an instruction to run
`tsumugi skills get <skill>` for the guide. The guide is part of the tsumugi
that runs, so it follows tsumugi when tsumugi is updated, without anything
being written again. `get` prints the guide as Markdown, or with `--json` an
object with the skill's name, description and content. `--full` is accepted
and prints the same, since a guide has nothing bundled beside it.

## Where

A skill goes into the `skills` folder of the state directory of a profile's
agent: the profile's own login when it has one, else where the agent keeps
its state for you. Profiles that share a folder are one place, and are listed
together.

- `install` adds a skill to the profiles whose agent's state directory exists,
  or to those named with `--profile <id>[,<id>…]`, whose folder it makes.
- `update` touches only the places that already hold the skill. It never
  adds one.

`--skill <name>` chooses a skill, as often as needed, and `--all` every one.
With neither, `install` and `update` list the skills and write nothing.

## What is never overwritten

A copy is tsumugi's own while it is a `SKILL.md` alone that tsumugi wrote. Only
such copies are updated. A copy you changed, a folder with more in it, another
skill of the same name, or a link is left alone and reported with its reason,
and that is not a failure.

`--force` replaces such a copy, after moving it whole to a backup folder in
Tsumugi's state directory; the backup's path is reported. A copy is written
only if its folder is still as the plan saw it.

## Dry runs and JSON

`--dry-run` prints what each place would get, and a digest of that plan,
without writing anything. `--json` prints the plan, and for a real run the
result of each place, as an object, for both. The exit code is 1 when a
folder failed or changed while the command ran, 2 for a command or an
argument it does not accept, and 0 otherwise.

## Managing skills from a window or a phone

The work host answers the same questions as `tsumugi skills` for a window or a
phone, and more: which skills are on the work machine and where they came
from, what one says, which shipped ones to install or update, searching for and
installing a skill other people published, and deleting one. The asks are
those of work protocol 62 ([work protocol](work-protocol.md#managing-skills)).

### What is listed

A skill is listed in the place it is found, with its description, where it
came from, and whether tsumugi can update it. The places are the skills folder
of each profile's agent (profiles that share one are one place), the common
`~/.agents/skills`, and the `.agents/skills` and `.claude/skills` of each
repository of a project and the `skills` folder of each bot's home, so the
caller can choose among them to install into. A folder with no `SKILL.md` is
not a skill, and a name that begins with a dot is not listed.

A skill's origin is one of:

- shipped: tsumugi's own copy, nobody changed
- edited shipped: a copy of a shipped skill you changed or added to
- external: installed by tsumugi from a repository, or by the `skills` CLI, with
  the repository it names
- link: a link, with what it points to; it is never written through
- local: anything else

Every shipped skill is also listed with its standing in each profile and the
common place, installed or not.

### Reading one

A skill's `SKILL.md` can be read before anything is done to it. A long one is
cut at 256 KiB and says so. A name that is not a plain folder name, or a place
that is not listed, is refused.

### Installing and updating shipped skills

The asks do what `install` and `update` do, with the rules of
[what is never overwritten](#what-is-never-overwritten), and answer with what
came of each place, the backup of a copy `force` replaced included. Updating
every shipped skill is one ask.

### Skills other people published

A skill is searched on skills.sh, or named as `owner/repo`, `owner/repo/path`
or a `github.com` address of a repository, a branch or a folder in it.
Tsumugi reads GitHub itself over HTTPS; neither Node nor another package
manager is needed.

Naming a skill is a request for a **proposal**, which writes nothing. It says
the repository and the commit read, the skill's name and description, where it
would go, the whole `SKILL.md`, each file that would be written, and what
conflicts: a folder or a link already there, a skills folder that is itself a
link, another manager's record of the name. When the repository holds several skills the
answer lists them to choose from instead. The proposal is for one commit, so
what is installed is what was shown. A skill is found by its folder, or by the
name its `SKILL.md` gives itself, which is what skills.sh lists.

Installing needs the proposal and the user's confirmation. Tsumugi reads the
commit again, refuses if what it reads is not what the proposal showed or the
target is not as the proposal saw it, and then writes the skill whole or not at
all. It never replaces what is there: to install beside a skill of the same
name, ask for another name. It writes only plain files below the skill's
folder, and refuses a repository path that leaves it, a link, and a skill too
large to be one.

A skill installed this way keeps a small file in its folder saying where it
came from, which is how it is listed as external.

### Updating a GitHub skill

Choose **Check for updates** on a skill installed by Tsumugi. Only then
does Tsumugi check the recorded folder for a newer revision. It shows the
commits and which files would be added, changed or removed, or tells you
the skill is current or the source is unavailable.

Checking writes nothing. Replacing local edits requires explicit confirmation,
including when Tsumugi cannot tell whether an older installation was edited.
After confirmation Tsumugi reads again and proceeds only if both copies
still match the proposal. A failed update leaves the original in place.
A successful update reports where the previous copy was saved alongside
the backups made by deletion.

A place that is itself a link, as a dotfiles checkout makes it, is written
through and said to be; nothing below it ever is.

### Deleting

Deleting a skill whose entry is a link removes the link and nothing it points
to. Any other skill is moved to a backup in Tsumugi's state directory, and the
backup's path is told; a shipped copy nobody changed is removed outright, since
installing it again brings it back. Only the skills of the listed places can be
deleted.

### Tests

- profiles that share a skills folder are one place, and the common place, repositories and bots are listed beside them
- a skill is listed with its description, its place and an origin of shipped, edited shipped, external, link or local
- a link is listed as a link with its target, a broken link is listed, and neither is followed for writing
- a folder without a SKILL.md and a dot-folder are not listed, and the order is stable
- a skill the `skills` CLI recorded is external with its repository
- every shipped skill has a standing in each profile and the common place
- a preview is cut at the cap and says so, and a name that is a path or a place that is not listed is refused
- installing and updating shipped skills answers each place, and an edited copy is left unless forced and then backed up first
- a source typed as `owner/repo`, with a path, with a branch, as an address, or wrongly is understood or refused
- a repository with several skills is listed to choose from, one with one is proposed, and a folder or a name picks one
- a skill is found by the name it gives itself when no folder is called that
- a proposal names the commit, the files and the conflicts, and writes nothing
- an existing folder or a link at the target refuses the install, and a skills folder that is a link or a record of another manager is told without refusing
- an install needs the confirmation, the digest of the proposal and a target still as it was seen
- an install of changed content is refused, and one of the same content is written whole and listed as external
- a file in the repository that would leave the skill's folder, a link and an oversized skill are refused or left out as told
- a failed write leaves nothing behind in the skills folder
- a skills folder that is a link is written through, and a link at the target never is
- a search answers names, repositories and installs, and a failed or malformed answer is an error, not a crash
- deleting a link removes the link alone, deleting any other skill moves it to a backup, and a path outside the listed places is refused
