# Let a bot consult its fellow bots through their Home Chats, with the reply sent to the asker and the exchange bounded by the work host

Status: Accepted

## Context

Any session can already write to a bot's Home Chat and wait for a reply, so
bots can talk. But a bot is not told that others exist, the receiver is not
told whom to answer or how, and two bots that each ask the other can talk
without end while nobody notices. Orca's bots hand a request to each other in
a shared room the owner reads, with the original request kept and stale or
repeated work refused.

## Decision

A bot consults another by writing to its Home Chat, as every session does.
Every session of a bot is told its fellow bots in its project and how to ask
one, and a consulted bot is told who asks, which session to answer with a
message, and that the answer is the whole of what is wanted. The work host
bounds an exchange between two sessions itself, refusing a further consult
when the two have exchanged too many in a short while, so no prompt has to be
trusted to stop. What is said stays in the two Home Chats, where the user reads
it.

## Alternatives considered

- **A shared room for bots, as Orca's groups.** A new kind of conversation to
  keep, show and resume beside the Home Chats, for what a message between two
  of them already does.
- **A hop count carried in each message.** It relies on each bot passing the
  count on; one that does not defeats it.
- **Tell the bots to stop, and nothing else.** A bot that misreads a prompt
  loops, and the loop spends the user's quota unseen.

## Consequences

- No new tool, kind of session or place for conversations: the Home Chat is
  where a bot is asked.
- A bot that is asked while a chat of it runs is answered by that chat, so its
  conversation grows with what other bots ask.
- A refused consult says so to the asker, which tells the user.
