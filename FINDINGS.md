# Fault hunt since 32b7da8c

Static inspection only. No builds or tests. Locations refer to the base
revision and are relative to crates.

## Model

- **Credential exposure. Fixed in 16f63436.** model/src/clone.rs:29,52
  kept the original URL even for `https://user:password@host.test/o/r`.
  vcs/src/ghq.rs:22 put it into argv and host/src/asks/clone.rs:19–39
  copied it into the terminal command and tags (host/src/sessions.rs:305).
  Reject explicit passwords before offering or starting the clone.
  Username-only URLs still work. Filter
  `a_password_never_becomes_part_of_a_clone_command`.
- **Missing workspace. Left for the host.** The URL
  `ssh://git@intranet/o/r.git` passes model/src/clone.rs:44 because
  it has a scheme. After starting ghq, window/src/panes/start.rs:375–380
  sends the normalized path `intranet/o/r`. host/src/asks/clone.rs:60
  parses that again as typed input, which requires a dot on a bare host.
  This fails before waiting for the clone, so even a successful clone
  cannot open. Validate normalized paths separately in the host's
  completion handler, preserving the stricter picker check.
- **Lost answers. Fixed in 472f7fce.** model/src/conversation.rs:289,305
  applied Antigravity's numbered answers and OpenCode's dismissal to
  Claude too. A quoted answer containing a line like `A1: apples` lost
  its other lines. Answering `Unanswered` lost the whole answer. This
  affected window/src/viewers/conversation.rs:528 and
  mobile/src/conversation.rs:449. Match each marker only for its tool.
  Filters `quoted_answers_keep_lines_that_look_like_numbered_answers`
  and `unanswered_is_a_real_claude_answer`.
- **Wrong bot skill instructions. Fixed in c53787fd.** A user-created
  SKILL.md with CRLF reached model/src/bot.rs:47 unchanged through
  host/src/bots.rs:309. Only the folder name reached the session
  (bots.rs:278). Accept CRLF on the opening delimiter too.
  Filter `a_skill_is_introduced_by_its_front_matter_or_its_folder`.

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
- `host/src/asks/clone.rs`, `vcs/src/ghq.rs`
- `model/{Cargo.toml,tests/product.rs,templates/bots/*.md}`
- `model/src/{lib,ai_action,bot,bot/roles,catalog,checkpoint,clone,code,code_mentions,command,config,connector}.rs`
- `model/src/{conversation,conversation/incoming,conversation/reply,conversation/runs,conversation/tools,cost,daemon,ended,environment,files,github,inbox,interrupted,key,launch,lesson,links,local_issue}.rs`
