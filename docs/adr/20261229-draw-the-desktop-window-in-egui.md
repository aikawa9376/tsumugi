# Draw the desktop window in egui

Status: Accepted

## Context

The desktop needs control over Vim input, Japanese composition, visible
conversation rows and menus over terminals. In #527 all three trials passed
Japanese input and selection on Wayland at both scales. First frame and PSS
were 322 ms and 136 MB for egui, 171 ms and 133 MB for GPUI, and 283 ms and
151 MB for software Blitz.

In #529 with 20,000 messages, the 4K p95 frame cost was 3.3 ms for egui
and 19 ms for GPUI. Streaming ten lines a second took 2% and 10% CPU
respectively. Both were idle at rest.

## Decision

Draw the desktop in Rust with egui (selected at 0.38.1). Keep web rendering
only for pages in the embedded browser.

## Alternatives considered

- GPUI started faster and used less CPU for 60 Hz image uploads (19–27%
  against 37%), but missed a 60 Hz frame budget in the long conversation
  and used a different wgpu major version from the terminal.
- Blitz could reuse much of the CSS, but lacked features used by 24 of
  467 rules and could not run the window's DOM scripts. Even with GPU
  rendering, blinking indicators used 3.8% CPU against egui's 0.7% at 1080p.

## Consequences

Build a second client alongside the default window until parity. Share
socket handling, palette calculations and panel layout to keep fixes common.
The terminal and egui are both on wgpu 30.0.2, so the terminal draws into a
texture of the window's own device and menus cover it, on Wayland and X11.
With every row scrolling 60 times a second, building a frame took 5.6 ms
(p95 9.8) and 42% of a core at 4K, and 2.7 ms (p95 3.4) and 22% at 1080p.
Paused output drew nothing. Child surfaces are not needed.
