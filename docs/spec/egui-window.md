# The egui desktop window

The default desktop stays available throughout migration. Run
`tsumugi-egui` beside it to inspect the local work host, connection status,
theme and environment and session counts. The preview has its own window
identity and state. It never launches a host or changes settings. The focused
console accepts keys, selection and scrollback through its host. Confirming Japanese composition consumes the confirming
Enter. A quiet window schedules no continuous redraw.

Navigate the tree, waiting sessions and Agents with Vim keys or the pointer.
Filter the sidebar, rename sessions and arrange tabs across panes. Ending a
session requires confirmation. Unavailable viewers identify the selected tab.
Read a session’s conversation across screen boundaries, copy selections and send prompts or answer questions there.

## Boundaries and parity

Both windows reach work through the host socket. `window-shared` owns the
UI-independent links, panel layout persistence and palette calculations.
`window-egui` feeds events and keys through core, keeps detail in Readings
and handles effects. Bot portraits have one set of sizes for both windows,
in `window-shared`.

Each row is a condition for replacing the default window. File ownership
is relative to `crates/window-egui/src`.

| Stage | Files | Parity check |
| --- | --- | --- |
| 2 | sidebar/, tabs/, pane_router.rs | Navigate projects, sessions, waiting work and tabs with Vim keys and the pointer. |
| 3 | terminal/ | Type, resize, select and open menus over terminals and embedded Neovim. |
| 4 | conversation.rs | Scroll streaming history and copy across offscreen rows. |
| 5 | browser.rs | Browse pages with focus, IME and clipboard support. |
| 6 | viewers.rs | Read documents, previews and diffs. |
| 7 | settings.rs | Edit settings and see theme changes. |
| 8 | dialogs.rs, menus.rs | Complete commands, prompts and remote workflows. |
| 9 | main.rs | Verify restored windows, accessibility, input and performance on Wayland, X11 and macOS. |

## Terminal check

Run `tsumugi-egui --terminal-demo --log frames.log --seconds 30` without
a host. Measure frame rate and process CPU while coloured output scrolls,
and check that an open menu covers the terminal.

The demo draws directly into a texture on egui's device. The Terminal menu
can pause output to check idle load. Use `--rate N` for 1–240 lines per
second (default 60). Logs count terminal submissions separately from UI
passes. Frame and key timings end when the UI has been built, before display
presentation. The demo uses no session data.
