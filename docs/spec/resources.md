# Resources

A project's resources are the paths and addresses you keep for it: a
configuration file, a design document, a site. Only the reference is kept,
never a copy of what it points at, and each is shown by a title: the label
you gave it, else the file's name or the address.

An active project shares resources across its repositories, tasks and bots.
Existing repository resources appear with the sole active project without
rewriting them. A standalone or shared repository keeps its own resources
unless you choose a project explicitly. Every
worktree of a repository, every window and every session of the project sees
the same ones. Tsumugi's work host keeps them, and they outlive windows and
sessions.

The details panel's Resources tab lists them under Pinned
([details](details.md#components)).

## Keeping and opening them

You keep a resource from the details panel as well as by asking an agent:

- **Add resource…** (`resource.add`, from the panel's right-click menu, the
  menu bar or its key) opens a sheet for a path or an address, a label and a
  note. A relative path is taken from the worktree shown. Keeping a target
  the project keeps already keeps one resource.
- **Keep as resource** (`resource.keep`) on a link, a file or an image file
  the session came across keeps that. It says so when the project keeps it
  already.
- **Capture the screen** (`resource.capture`) keeps a picture of a part of
  what the screen shows, Tsumugi's window and other applications alike.
  **Capture the screen later** (`resource.capture_later`) waits a few seconds
  first, to bring forward what the picture should show
  ([reference](reference/settings.md#details)).
  - Where the system lets a part be selected on the desktop itself (macOS,
    and a Wayland compositor with slurp and grim), drag over the part and let
    go, and it is kept at once; Escape keeps nothing. Tsumugi's window does not
    come forward. Capturing later on Wayland selects the part first and then
    counts down, so that menus and hovers opened meanwhile are in the picture;
    the header shows the seconds left and a button that cancels, and no key is
    taken.
  - Elsewhere, and for capturing later on macOS, the screen is taken whole
    and Tsumugi's window comes forward with a still of it: drag over the part
    to keep and let go, press Enter to keep the whole screen, or Escape to
    keep nothing. Where the system captures each screen apart, Tab shows the
    next one. Capturing later counts down in the header here too.

  The picture is a file on the work machine, which nothing removes, and the
  resource points at it. It needs the system to let Tsumugi capture the
  screen: on macOS, the screen recording permission; on Wayland, a desktop
  portal that takes screenshots, or grim. The same capture attaches a
  screenshot to what is written
  ([prompt](prompt.md#attaching-screenshots-files-and-links)), to the place
  it was asked for; a still holds the keys over a form open.
- **Record screen clip** (`resource.record_clip`) keeps a short clip of a part
  of the screen as one picture: a sheet of up to nine of its frames, read left
  to right and top to bottom, each with the time it was taken. Nothing but the
  screen capture is needed, no video tool.
  - Select the part on the desktop, and recording starts. It ends after fifteen
    seconds, on **Stop** in the header, or on the same action again; **Cancel**
    keeps nothing. Escape and every other key stay with what has the keys.
  - The header shows the time recorded, then that the sheet is being built.
  - It works on a Wayland compositor with slurp and grim, and on X11, where the
    part is chosen on a still drawn over the window. Elsewhere a notice says
    that recording is not available.
- **Edit label and note…** and **Remove from resources** are on a pinned row's
  right-click menu. Removing leaves what the resource points at as it is.

## Memos

A memo is a light Markdown note of the project, kept as a file on the work
machine and listed among its resources, so it follows the project to every
worktree, window and session.

**New memo…** (`memo.add`, from the panel's right-click menu, a project's row
in the tree, the menu bar or its key) asks for a title, makes the memo and
opens it in Neovim to write in. Opening a memo again, from the panel, the tree
or the picker, opens it in Neovim as well, where any other Markdown file opens
in its viewer. Its title is its label, which **Edit label and note…** changes.

Unlike any other resource, removing a memo deletes its file; it is not asked
twice. A file the user keeps as a resource is never deleted by removing it.

Opening a pinned row shows it in the content, where it opens in the tab shown,
a new tab or a split as the keys say. A path opens as a row of the file tree
does: in its viewer, or in Neovim. A web address opens a page of the browser
under the worktree shown. Any other address is left to the system to open.

## What agents do with them

The `resources` tool tells every session to look the resources up when you point at material
loosely, as in "check the conf link", instead of guessing where it is. Two
tools of the `tsumugi` MCP server ([sessions](opening-sessions.md#what-a-session-can-do))
serve that:

- **`resources`** lists the project's resources, each with its title, target,
  whether it is a path or an address, its note, and whether a path still
  exists. A `query` of words narrows it to those whose title, target or note
  hold every word, in any case. It can name another project by one of its
  directories.
- **`remove_resource`** stops keeping one, by the id `resources` lists, and
  a session does it only when you ask it to.
- **`add_resource`** keeps a path or an address, a relative path taken from
  the caller's directory. A session does it only when you ask it to. Keeping
  a target the project keeps already does not make another: it keeps the
  label and note you did not give again.

Each resource `resources` lists says whether it is a memo; an agent reads a
memo from its path, and edits it only when you ask it to.

A path that no longer exists stays listed and is reported missing.
