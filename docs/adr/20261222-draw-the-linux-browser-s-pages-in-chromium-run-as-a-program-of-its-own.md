# Draw the Linux browser's pages in Chromium run as a program of its own

Status: Accepted

## Context

On Linux the pages of Tsumugi's browser are drawn by WebKitGTK, whose page
process aborts on sites people work in every day, depending on the graphics
driver and the display backend. The sites are made for Chromium and tested in
it. The Chromium Embedded Framework (CEF) lets a program embed Chromium, and
under X11 a window can hold another program's window, as Tsumugi's holds
kitty's.

CEF is a library of more than a gigabyte that a program links when it is
built. The computers that build and test Tsumugi, and most that run it, do not
have it.

## Decision

On Linux a program of its own, started by the window, runs Chromium through
CEF and draws each page in an X11 window inside Tsumugi's. The window and that
program exchange messages over a socket.

The program lives with the CEF it was built against, apart from Tsumugi. Where
the two are missing, cannot start, or cannot be embedded because the window is
not an X11 one, pages are drawn by WebKitGTK as before, unless the settings
name Chromium: then the page says what is missing.

Windows that share website data share one such program, since Chromium lets one
process at a time use a data directory.

## Alternatives considered

- Run CEF in the window's process. The library does load beside GTK and
  WebKitGTK without a clash of symbols. But every build of Tsumugi would need
  CEF to link and to start, a failure in Chromium's main process would end the
  window with it, and CEF cannot be started a second time in a process, so
  nothing could bring the browser back.
- Load CEF into the window's process when it is present. It frees the build
  from CEF, and keeps the other two faults.
- Stay with WebKitGTK and work around each abort. The aborts come from its
  compositor and media code, and each site finds another.
- Drive a Chromium the user installed over its debugging protocol. Its window
  cannot be placed inside Tsumugi's, and sites refuse a browser under
  automation.

## Consequences

- Building, testing and running Tsumugi without CEF is unchanged.
- A crash of Chromium leaves the window and the work in it alone, and the
  browser is started again on the next load.
- The window answers what Chromium asks before a navigation across processes,
  and Chromium waits for the answer.
- Keys reach a page through X11's input focus, which the window hands to the
  page and takes back.
- A window opened on Wayland browses with WebKitGTK even where CEF is
  installed.
- Website data is not shared between the two engines: a user signs in again
  when the engine changes.
- CEF has to be installed, and brought up to date for Chromium's security
  fixes, apart from the system's packages.
