# Fault hunt since 32b7da8c

Static inspection only. No builds or tests. Locations refer to the base
revision and are relative to crates.

## Chromium popups

- **Blank window and leak. Fixed in b6b38c43.** If GTK handles a popup
  request after five seconds, cef/src/link.rs:82–83,110 drops the answer
  and cef/src/pages.rs:888–893 refuses creation. But the window has
  already presented and registered the popup (window/src/browser/engine/
  cef/popup.rs:109–110 and cef.rs:282–284). Closing it waits for Closed
  from a page that never existed. Send Closed for late placements and
  drain a reply that raced the timeout. Filter
  `a_popup_offered_after_timeout_must_be_closed`.
- **Map growth. Fixed in dcd615aa.** Open and close successive script
  popups from the same long-lived page. cef/src/pages.rs:896,903,908,950
  records each number for a possible abort, but only an abort removed
  it. Clear that reservation on creation too, scoped to the same window.
  Filter `a_created_popup_leaves_only_its_own_list_of_pending_popups`.

## Files read whole in this pass

- `cef/src/{link,pages}.rs`
