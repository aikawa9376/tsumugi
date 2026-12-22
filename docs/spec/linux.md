# Linux desktop

Tsumugi provides a desktop workspace on Linux. Settings, state, data, service
registrations and discovery use its own product namespace. Explicit advanced
routing overrides still select the endpoints they name.

Copy uses the active desktop session's clipboard. Files and URLs open through
the desktop's default handlers; revealing a file opens its enclosing directory.
Notifications use the desktop notification service. PDF pages use the system's
Ghostscript renderer. These operations require their respective system helpers.

The Linux installer provides a desktop launcher, icon, executable and licenses
under the chosen prefix. Background service registration is a separate action.

The main workspace uses one themed header in place of Linux's native title and
menu bars. The Tsumugi button opens the retained application menu. The header
supports moving, minimizing, maximizing/restoring and closing the window;
its edges and corners support resizing. macOS keeps its native decorations.
Embedded Neovims find the runtime belonging to their executable, independently
of an editor from which Tsumugi was launched.

## Display scaling

The workspace and Settings window automatically adapt to their current display.
System display scaling takes precedence; unscaled high-resolution displays get
an additional application scale. Moving or resizing a window does not overwrite
the user's zoom preference or compound a previously selected automatic scale.

Automatic scaling is enabled for existing configurations as well as new ones.
Settings → Window can disable it or adjust Zoom relative to the automatic size.
Turning it off uses the user's Zoom alone. Display preferences belong to this
computer, independently of a remote work machine's settings.

## Browser pages

Chromium draws the pages of Tsumugi's browser when it is installed for
Tsumugi, as the README describes, and the window is open through X11. It is
found by itself. Without it, when it does not start, and in a window open
through Wayland, WebKitGTK draws them; the engine is chosen when the first page
opens and stays until the window closes. The log says why Chromium was not
used.

The two engines keep website data apart, so sites are signed in to in each.
Windows open at the same time share the data either way.

When Chromium ends unexpectedly, Tsumugi and its sessions go on; each page
says that it ended and is loaded again with Reload.

With Chromium, pictures of a page and its PDF, and the downloads of a page, are
not available.

## Shell and file editing

Shell tabs use the account's login shell and inherit the environment it normally
uses to find startup files, history and plugins. Explicit terminal launch
settings override that environment. A named application instance separates
workspace state without changing the shell's configuration directories.

Local Neovim file tabs draw the editor's GUI in the tab, or its terminal when
kitty draws consoles, and read the user's normal Neovim configuration. The editor stays in its terminal host after a
window closes, including unsaved buffers. A remote editor or one whose GUI
cannot yet attach keeps its terminal display and input available. The prompt
and console reader retain their separate configurations.
