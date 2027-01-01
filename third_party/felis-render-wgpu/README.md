# Tsumugi's shared-device renderer

Copied from [felis-render-wgpu](https://github.com/felis-terminal/felis/tree/310c07ec7d1c63465d96395408dfa8812d184e49/crates/felis-render-wgpu)
at 310c07ec7d1c63465d96395408dfa8812d184e49 under Apache-2.0 (see LICENSE).
Only the egui preview uses this copy. The default desktop uses upstream.

- Cargo.toml expands upstream workspace metadata and dependencies, pins
  sibling crates to the same revision and drops workspace lint inheritance.
- src/lib.rs adds a constructor taking the caller's device and queue with
  staged uploads. The sRGB attachment also supports texture binding and
  exposes a non-sRGB view for egui to sample the stored bytes. A noop
  device test covers the additional usage and view.

- `new_shared_with_primary` lets Linux supply a private set of primary
  faces while retaining the enumerated platform fallbacks. The appended
  fallback faces use their regular style. Platforms with dynamic fallback
  must keep using native discovery with no private file list.

- The image sheet starts at 2048 px (16 MiB), doubles when the live
  pictures do not fit, up to upstream's 8192 px (256 MiB), and is dropped
  once no picture is placed. Upstream allocates the largest at once and
  keeps it, which each pane would pay for.

- `set_search_colors` replaces the fixed dark colours under the search's
  matches, on which a light theme's text cannot be read.

- `RendererConfig::hide_scrollbar` leaves out the scrollbar lane, whose
  fixed dark colours cover the last column. The window draws its own.

- `Renderer::set_minimum_contrast` recolours text nearer to its cell's
  background than a WCAG ratio (src/contrast.rs), in the row cache, where
  indexed and direct colours are both resolved. Off unless set.

Remove this copy when upstream exposes equivalent device and texture access.
