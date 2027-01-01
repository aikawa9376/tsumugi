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

Remove this copy when upstream exposes equivalent device and texture access.
