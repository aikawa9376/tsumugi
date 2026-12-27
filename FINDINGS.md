# Terminal, Neovim and CLI fault hunt

Baseline `87dde584`. Locations refer to that revision, relative to `crates/`.
Static review only. No builds or tests run.

## Findings

- **User sees it, fixed in 2f469c99.** `nvim/lua/show.lua:9-17,62-73`.
  While a picker has focus, new output calls show from
  `window/src/console/reader.rs:301`. Window 0 is the float. The refresh
  replaces the picker's buffer and reads its cursor. Target the window
  showing the console and restore the view there.
- **Leak and per-frame waste, fixed in 0c03054f.** `nvim/lua/show.lua:43-60`.
  Repaint one marked cell in a new RGB colour each time. All previous
  looks remain in Lua and are queried on every refresh, even in the next
  console. Drop a cached look when its earliest mark is in the replaced
  suffix, then add the incoming marks. Neovim owns the highlight names.
- **Per-frame waste, left.** `nvim/src/reader.rs:103-118` copies all strings
  and all marks into Held even for a one-line change at row 10,000. This
  happens on the window task after `window/src/console/reader.rs:321` moved
  conversion to the blocking pool. Pass owned vectors from the three
  window callers and move them into Held after the RPC succeeds.

## Files read whole

- `nvim/{.luarc.json,Cargo.toml,src/{embed,lib,lua,keys,reader}.rs}`
- `nvim/lua/{append,selection,set_view,show,view,tsumugi/{hold,reader,reader_defaults}}.lua`
- `term/src/screen.rs`
- `window/src/{console/reader,console_read}.rs`
- `docs/spec/{README,terminal-protocol}.md` from the repository root
