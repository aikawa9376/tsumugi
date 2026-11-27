# Copy and paste in the Linux window itself, with Super as Command and the keys Linux terminals use

Status: Accepted

## Context

On macOS the menu's editing entries copy and paste with Command, and the
window leaves those keys to it. Linux has no such menu to leave them to: the
menu library's editing entries answer Ctrl, which Vim and terminals keep,
and act by sending keys through X11, so on Wayland they do nothing. The page
cannot read the clipboard by itself, and WebKitGTK reports Super as a key of
its own rather than as Command, so Super held with a letter types the letter.

People on Linux who move between macOS and Linux keep Command's place by
taking Super as it, as kitty does with its `cmd` keys. Linux terminals paste
with Ctrl+Shift and with the Insert keys, and Ctrl alone with the same
letters belongs to Vim and the program in the console.

## Decision

On Linux the window copies and pastes itself. Super is taken as Command:
Super with the letters Command edits with on macOS pastes, copies, cuts and
selects all, as do Ctrl+Shift with them and the Insert keys. These keys
cannot be bound. A paste reads the system clipboard and goes where the keys
are, as a paste from the page does; a copy takes the selection of what has
the keys, the prompt's and the reader's Neovim included.

## Alternatives considered

- Leave the keys to the menu, as on macOS. Its entries do nothing on Wayland
  and answer Ctrl, which Vim and the console's programs lose.
- Paste with Ctrl+Shift alone. A keyboard or habit that sends Super, as for
  kitty, still types a letter.
- Have the keyboard or the desktop turn Super into another key. Every
  keyboard and desktop would need it, and the window would still have no key
  of its own that pastes.

## Consequences

- The keys that paste and copy on macOS paste and copy on Linux.
- A binding cannot take Super, Ctrl+Shift or Insert with these keys on Linux.
- Pasting needs the desktop's clipboard programs, as copying already does.
- Copying from Neovim no longer depends on its own clipboard setting.
