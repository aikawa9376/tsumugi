# Share Chromium pages with the Wayland window through memory

Status: Accepted

## Context

Wayland cannot embed Chromium's X11 child window. Changing browser engines
when changing displays also changes which sites work and loses access to
signed-in sessions.

## Decision

On Wayland Chromium renders off screen. The window presents the shared
memory Chromium's helper writes and sends input back to the helper. On X11
Chromium keeps its embedded window.

## Alternatives considered

- Share GPU buffers. In the Wayland trial they gave similar frame rates
  and CPU usage while requiring more driver support.
- Use WebKitGTK on Wayland. That splits website data and leaves users
  dependent on a site's compatibility with WebKit.

## Consequences

The window takes responsibility for input methods and popup placement.
The helper must wait for the compositor to release memory before reusing it.
