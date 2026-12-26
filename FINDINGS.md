# Mobile and window core fault hunt

Base `c2283228`. Static inspection only. No builds or tests run.

## Quick reopen leaves a blank conversation

**User-visible. Fixed in `d3d4dd53`.** At `crates/mobile/src/link/shown.rs:143`,
open A, leave it and reopen A before the watch next runs. Android clears
detail on each transition (WorkModel.kt:236). The watch channel delivers
only the final A (ffi/watch.rs:99 and link/watch.rs:257). The equal-id
return suppressed publication. KeptView.kt:30 forwards only incoming
detail, so a quiet session stays blank. Publish detail for each received
selection and let the existing sight comparison suppress duplicate requests.
Test filter `reopening_the_same_session_before_the_watch_reads_the_close_restores_detail`.

## Files read whole

Paths relative to `crates/`. Braces expand to individual files.

- `mobile/{Cargo.toml,uniffi.toml,src/lib.rs,src/bin/uniffi-bindgen.rs,src/link.rs}`
- `mobile/src/{ffi/watch,link/transport,link/watch,link/shown,link/tests/watch,link/tests/shown}.rs`
