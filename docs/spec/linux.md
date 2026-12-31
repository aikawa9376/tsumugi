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
its edges and corners support resizing. Settings also replaces the native title
and menu bars with a header you can drag to move the window or use to close it.
macOS keeps its native decorations.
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

The egui window draws Chromium pages and diagrams on X11 as well as Wayland.

Chromium or WebKitGTK draws the pages of Tsumugi's browser, as the settings
choose ([settings](reference/settings.md)). Chromium has to be installed for
Tsumugi, as the README describes. Left to
itself, Tsumugi takes Chromium where it can and WebKitGTK where it cannot; the
settings window says why Chromium is not used. With Chromium chosen by name, a
page that it cannot draw says why instead of opening in WebKitGTK. A page keeps
the engine it was opened with, so a changed choice shows in the pages opened
after it.

Everything the browser offers ([browsing](content.md#browsing)), to the user
and to an agent, works with either engine.

On Wayland, Paste in Chromium sends desktop text, HTML or a PNG image to
the focused frame. Only a paste shortcut or the Paste menu item starts this
transfer. Where Chromium refuses clipboard writes, plain text still goes
into the editor and sites can handle images through a synthetic paste event.

What an agent reads of a page's console and requests goes further with
Chromium. It takes in the page's frames, those of other sites too, its workers
save those shared between pages, and what the browser itself says, such as why
it blocked a request or a script. With WebKitGTK it is what the scripts of the
page itself wrote and asked for.

The two engines keep website data apart, so sites are signed in to in each.
Chromium keeps sign-ins when switching between X11 and Wayland. While a
Chromium profile directory is served on one display backend, windows on
the other backend report Chromium unavailable for that data directory.

Pages and the consoles that kitty or VTE draws
([settings](settings.md)) share a window. Whichever is opened first, opening,
showing or closing one leaves the other to be seen as before.

When Chromium ends unexpectedly, Tsumugi and its sessions go on; each page
says that it ended and is loaded again with Reload.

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

## Tests

- a page has one layer, whoever asks for it first
- a console and a page are seen in turn in one window
- Chromium pages and a console are seen in turn in one window
