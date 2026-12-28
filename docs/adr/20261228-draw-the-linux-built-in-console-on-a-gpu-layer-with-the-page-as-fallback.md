# Draw the Linux built-in console on a GPU layer with the page as fallback

Status: Accepted

## Context

A busy console makes the desktop page lay out text while it is handling
keystrokes. Accelerating WebKit itself can leave the window blank on some
drivers. Embedding another terminal ties the window to X11.

## Decision

The Linux window can draw its built-in console on a child surface of its own
with felis-render-wgpu. A render thread owns the renderer across console
switches and takes wakeups directly from the pane. GTK owns the placement.
This keeps font discovery and waits for the GPU off the input thread.
The page can always resume drawing from the same terminal state.

## Alternatives considered

- Draw exclusively in the page. Every change still goes through the page
  even on machines with a working GPU.
- Make embedded kitty the default. Its window cannot be embedded in a
  native Wayland window.

## Consequences

- The page and GPU displays share a session and its input routing. Losing a
  surface or device costs no terminal state.
- The window must keep the native child aligned with the page and retire
  the renderer before the child goes away.
