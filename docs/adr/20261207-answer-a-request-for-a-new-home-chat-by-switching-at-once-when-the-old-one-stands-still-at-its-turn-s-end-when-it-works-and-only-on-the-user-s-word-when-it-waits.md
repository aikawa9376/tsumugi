# Answer a request for a new Home Chat by switching, at once when the old one stands still, at its turn's end when it works, and only on the user's word when it waits

Status: Accepted

## Context

A new Home Chat asked for by hand, from the bot's row, the command line or a
tool, did nothing while the old one ran, and said nothing: the user had to end
the conversation themselves and ask again. Beside it stood the switch a bot
reserves for itself and the one after a tidy, which end the old Home Chat and
open the new one in its place (see
`20261207-switch-a-bot-to-a-new-home-chat-after-its-tidy-or-at-its-own-request-and-only-when-the-old-one-neither-works-nor-waits.md`).
Three entrances to one act had three behaviours.

## Decision

Asking for a new Home Chat by hand is a third entrance to the switch the work
host already makes, by the same path: the old Home Chat is ended and a new one
opened in its place. What the host does with the old one follows how it
stands:

- **It stands still**, not in a turn and not waiting for the user: it is ended
  and the new one opened at once.
- **It is in the middle of a turn**: the switch is reserved for the end of that
  turn, as a bot's own reservation is, and the one who asked is told so. A turn
  is never cut, whoever asks.
- **It waits for the user**, with a question or a permission asked, in `wait`,
  or with a turn that ended waiting for the user's reply: in the window the
  user is asked to confirm, with what it waits for named, and the old one is
  ended only on yes. From the command line and from an agent's tool it is
  refused with the reason. The command line may be told to end it anyway; an
  agent may not, since it is for the user to say that a question be left
  unanswered.
- **None runs**: a new one is opened, as before.

A request is never answered with silence: whatever it comes to, switched,
reserved or refused, the window, the command line and the tool say so.

## Alternatives considered

- **End the old Home Chat whatever it is doing.** It would cut a turn that
  works and leave a question or permission unanswered by a click that might
  have been meant for something else.
- **Refuse unless the old one is gone, saying so.** It is the user's own work
  to end it by hand and ask again; the host knows how it stands and can do both.
- **Reserve in every case, waiting for the old one to stand still.** A
  conversation that waits for the user does not end by itself, so the
  reservation would hold until it is dropped and the request would again come
  to nothing visible.
- **Let an agent end a waiting Home Chat as well.** An agent that asks for a
  new Home Chat of another bot would be deciding that the user's pending
  answer no longer matters.
- **A path of its own for the manual request.** Two ways of switching would
  drift apart; the entrances differ only in when they are made.

## Consequences

- The row's button, `/bot-reset`, the command line and the tool all end in the
  same switch, and a user learns one rule.
- A reservation made by hand is dropped as a bot's own is, when its Home Chat
  is gone or its turn does not end in half an hour, so a long turn can pass
  without the switch; the user asks again.
- A message given with a tool's request for a new Home Chat is not sent when the
  switch is reserved or refused, since there is no new Home Chat to send it to.
