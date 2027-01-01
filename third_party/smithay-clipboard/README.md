# smithay-clipboard 0.7.3

Vendored from [crates.io](https://crates.io/crates/smithay-clipboard/0.7.3)
under the MIT license. Examples and development dependencies are omitted.

Tsumugi listens for file drags on the clipboard's existing Wayland data device.
Hyprland sends offers to the first device for a client, so a second device
could miss drops or prevent pasting. The patch adds a surface listener and
reads dropped URI lists on the clipboard's calloop loop.
