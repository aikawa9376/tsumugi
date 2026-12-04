# The Android app

The Android app lets you browse the sessions on a work machine, read their
timeline and conversation, and send text to a session. It is a paired client
of the machine's gateway like any other
([paired work machines](remote-execution.md#paired-work-machines)), reached
directly over the local network, a VPN you already run, or Tailcat over the
internet. Tailcat is built into the app and needs no separate VPN or account.
The app needs no push service and opens no public port.

## Pairing

On Android versions that require local network permission, the app asks for
it before connecting to work machines. If the request is denied, the user can
grant access from the app or from Android settings.

The app looks for work machines announcing themselves on the local network.
For a first pairing, it starts the request when it finds one machine and
offers a choice when it finds several. It says when it found none and how to
check that the gateway is serving and announcing. A machine can also be
entered by name or IP address, with the gateway's port 47130 when none is given.
The Tailcat address shown by `tsumugi remote tailcat --pair` can also be
pasted in this field.

Pairing still requires the operator to enter the app's code on the work
machine. The app keeps asking while the gateway does not accept requests and
shows a new code after a wrong one. The app shows its own key, as
`tsumugi remote devices` lists it.

A paired machine is known by its key. Its name and its address can be changed
in the app without pairing again; another machine at its address is refused.
A Tailcat address can be added or updated for an existing machine without
pairing again. The app keeps that address privately because it contains a secret.
Forgetting a machine in the app does not revoke the phone there: `tsumugi remote
revoke` or Settings on the work machine does.

## Sessions

The app lists the sessions on the selected machine and calls out those waiting
on you as a group. It shows the last words of you and your agent where the host
reads them. A session waits on you when its turn ends or when it asks a
question or for permission. A sleeping or exited session can still be read
while the work host lists it.

The session list stays beside the open session when there is room for both.
On a narrow window, opening a session shows its detail and Back returns to
the list. Resizing keeps the selected session and its draft.

Open a session to read the conversation the work host makes available, in its
original order, and the session's recorded timeline, including task status,
progress and changes. What appears depends on what the session and its agent
recorded. A question or permission dialog is answered at a window.

## Sending

The app sends text through a running session's normal prompt. A reply to a
numbered wait names that wait, so the work host refuses it if another client
answered it or the session moved on. Messages can also be sent when a session
accepts its normal prompt outside a numbered wait.

The app keeps a draft for each session on each machine until the host confirms
it was typed. It distinguishes a send that never reached the host, a refusal,
and an unconfirmed outcome. The app never resends by itself. An unconfirmed
reply cannot be sent again to the same wait. After an unconfirmed ordinary
message, you can review the conversation and explicitly allow another send.

## Bots

On a connected work machine, open **Bots** from the session list and choose a
project's bot by name. The work machine opens its [Home Chat](bots.md#home-chat),
starting or resuming it when needed. Read its conversation and send a prompt
from the same session view you use for other agents.

## Connection

The app connects while it is in front and lets the connection go when it is
not; it keeps nothing running in the background and tells you of nothing
while closed. Each time it comes to the front, or after losing the connection,
it takes the whole work again and resumes reading the selected session. The app
also reconnects when Android changes the default network. While disconnected,
it shows the work it last received and how long ago that was.

The app prefers the local address and discovery before falling back to Tailcat.
Messages use the active connection route and are never retried on another route.
If the saved address fails, the app looks for the paired key on the local
network and can follow the machine to a new address after verifying its key.
The app tells an unreachable machine apart from a different machine at the
saved address and from one that no longer knows this device. It also reports
when the gateway answers but the work host does not. A phone that has been
revoked is told to pair again. An app and a work host that share no
version of the [work protocol](work-protocol.md) say which of the two is to be
updated.

## Building it

The app lives in `android/` and is built with Gradle, which builds the Rust
core from `crates/mobile` and the Tailcat bridge with Go and the Android NDK
for each ABI it carries. It is
distributed as an APK.

## Tests

- the phone lists bot names with their project and stable address
