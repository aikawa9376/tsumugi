# Start the kitty display without the user's kitty configuration

Status: Accepted

## Context

kitty draws a console inside Tsumugi's window, which presents the terminal
host's screen: its geometry, colours and font come from Tsumugi. A kitty
started like any other read the user's own `kitty.conf`, whose cursor trail,
colours and window settings belong to the kitty the user runs in a terminal,
not to a display Tsumugi lays out, and they changed how the console looked
and how much work each frame cost.

## Decision

The embedded kitty never reads the user's kitty configuration. Everything it
needs from a configuration, Tsumugi passes on its command line.

## Alternatives considered

- Read the user's configuration and override what Tsumugi needs. Every
  setting kitty gains or the user adds is then another thing to override, and
  the ones not overridden change the console unpredictably.
- Read a configuration file of Tsumugi's own. It would hold only what the
  command line already says.

## Consequences

- The console looks the same on every computer; kitty's cursor trail,
  keyboard maps, font fallbacks and symbol maps of the user do not apply.
- A user who wants another font chooses it in Tsumugi's settings.
