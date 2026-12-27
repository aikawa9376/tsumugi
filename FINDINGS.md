# Mobile and window state fault hunt

Base `0ab28cfb`. Static inspection only. No builds or tests run.

## Saved issue photos expire

**User-visible data loss. Fixed in `34eade6f`.** Both issue creation and editing
called `crates/mobile/src/link/issues.rs:258`, which used the ordinary prompt
image request at `link/actions.rs:346`. A paste more than seven days later
prunes that file (host/src/asks.rs:1433 and host/src/pasted.rs:212), leaving
a dead path in the saved request. Use the existing KeepAttachment request
for issue images. Earlier uploads are unaffected. Filters
`link::tests::issues`, `link::tests::files`, `link::tests::images`.

## Asking again with attachments changes the request

**User-visible refusal and leaked files. Left for a cross-layer fix.**
Lose the response after saving a new issue with a file, then choose to
ask again as promised by docs/spec/android.md:633. WorkModel.kt:2173
resends the same draft ID and bytes. At `crates/mobile/src/link/issues.rs:34-36`
the new uploads have fresh names (host/src/pasted.rs:116-148), so their
paths change the body. The original ID now fails the exact body check at
host/src/delegation/store/issues.rs:195-203. The second set of attachments
has no owner. Editing likewise uploads again at link/issues.rs:70 and
replaces the old paths. Keep confirmed upload paths with the locked draft
on that machine and reuse them for retries of the same attachments.

## A late page result clears the new connection's settings

**User-visible. Fixed in `9c1d0f64`.** Start a Skills read, reconnect on
the same watch and load MCP servers before that read finishes. At
`crates/mobile/src/ffi/pages.rs:29,82`, even a rejected old result invoked
Management::of, resetting the entire cache to the old generation. The next
save has no list to edit (mcp_servers.rs:1164). Check the live generation
inside the page lock and isolate stale handlers. Filter
`a_late_read_cannot_discard_the_reconnected_pages`.

## Files read whole

Paths relative to crates. Braces expand to individual files. Includes the
prior pass that fixed the quick reopen race in `d3d4dd53`.

- `mobile/{Cargo.toml,uniffi.toml,src/lib.rs,src/bin/uniffi-bindgen.rs,src/link.rs}`
- `mobile/src/{manage,reply,ffi/watch,ffi/routes,ffi/replies,ffi/issues,ffi/pages,ffi/review_resume,ffi/queries}.rs`
- `mobile/src/link/{actions,issues,manage,transport,watch,shown,tests/watch,tests/shown,tests/files,tests/images,tests/issues}.rs`
- `core/src/{state,host,unread,worktree/merge,worktree/sleep,form_drafts,form_drafts/tests}.rs`
