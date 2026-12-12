# Default Obsidian Vault

In the selected work machine's **Settings → General**, choose an existing
folder on that machine as the default Obsidian Vault for its environment.
Settings shows the configured path and checks availability when opened or
refreshed. Change or clear the setting there, even if the old folder is
unavailable. A failed change keeps the previous choice. Bot Edit shows the
default for the Bot's work machine and where to change it.

Use absolute paths in the work machine's path syntax. A Windows work host
requires a local volume whose identity it can verify. Network shares,
including those mapped to a drive letter, are outside that scope.

For each explicit Obsidian save or read request, a Bot resolves the default
Vault on its work host unless the user specifies a different Vault or a
self-contained destination such as an absolute path. Relative paths, folder
names, and note titles inside Obsidian use the default Vault. This applies to
requests sent from either Desktop or Android, including after a restart, a
resume or a new Home Chat. An unset, missing, unmounted or inaccessible default
is reported to the user. A read-only vault can still be resolved for reading.

The setting and lookup handle the folder reference only. They perform no
note operations and grant no additional filesystem access. The Bot uses
its existing permissions and follows the chosen vault's naming and layout.

## Work protocol

Clients that negotiate version 53 can use `ReadObsidianVault` and
`SetObsidianVault`. The latter takes an explicit selection or clear
and follows the paired-client mutation rules. Both answer with the current
setting and availability. Older peers continue to work without these asks.

## Tests

- Desktop offers the setting only for hosts that speak the Vault protocol.
- A failed replacement keeps the last selection, and a missing vault can be cleared.
- A different environment cannot resolve the selection, and reopening the
  same environment reads the saved one.
- A visible folder below a missing or replaced mount is unavailable until
  the original mount returns.
- A missing path, permission denial and a read-only mount are distinguishable.
- The authenticated read-only lookup takes a read or save intent and uses
  the current default in the Bot's host environment.
- The external Bot address selects the same Home Chat as its Desktop row.
