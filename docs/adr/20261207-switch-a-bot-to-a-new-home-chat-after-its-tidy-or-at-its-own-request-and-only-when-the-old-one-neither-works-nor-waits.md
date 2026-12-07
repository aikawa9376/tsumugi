# Switch a bot to a new Home Chat after its tidy or at its own request, and only when the old one neither works nor waits

Status: Accepted

## Context

A bot's Home Chat grows with every turn: each turn reads all of it again, so
it gets slower and dearer, and when the agent summarises it to make room, the
details of what happened are lost while old assumptions linger. What the bot
must carry on lies in its memory, and a conversation set aside stays in the
conversation history. Orca keeps the reset of a Home Chat as a command and
sets no rule that does it by itself.

## Decision

The work host switches a bot to a new Home Chat at two moments, and at no
other:

- **After a tidy that ended well**, when the bot's setting says so, which is
  on unless the user turns it off for that bot. The tidy has just written what
  the conversations taught the bot, so the old Home Chat has nothing left that
  the memory lacks.
- **When the bot asks for it**, by reserving the switch from inside its Home
  Chat after it wrote what the conversation taught it into its memory. The
  reservation holds for the turn it was made in, and the switch is made when
  that turn ends.

The host never ends a conversation that works or waits for the user: a Home
Chat in a turn, asking, or whose last turn waits for the user's reply is left
as it is. A switch refused for that reason after a tidy is not tried again
before the next tidy, and the tidy's record says it was left. A switch the
bot asked for is not held beyond its turn.

A switch ends the old Home Chat and starts a new one that the user sees in the
place of the old one, opened by it so that a window showing the old one shows
the new one. Where no Home Chat runs, the next one opened is a new one. The
new Home Chat is told that it is new and that the earlier conversations stay
in the conversation history, so that a bot never assumes what it cannot see.

## Alternatives considered

- **Never switch by itself, as Orca does.** The conversation would keep
  growing until the user remembered to reset it, and a bot used by a
  schedule or a phone has no one to remember.
- **Switch on the conversation's size.** A size says nothing of whether the
  memory holds what the conversation taught; a tidy does, and it runs when
  nobody is talking.
- **Switch right after the tidy whatever the Home Chat is doing.** It would
  cut a conversation the user is in the middle of, or one that waits for an
  answer.
- **Let the bot switch itself at once with the Home Chat's own call.** It is
  refused while the turn runs, and a switch that ended the turn it was made in
  would cut the reply that said it was done.
- **Start the new Home Chat with a message of its own.** It would cost a turn
  and answer to nobody; being told in its instructions costs nothing.

## Consequences

- A bot's Home Chat stays as short as the days between its tidies, and the
  tidy's record is where the user sees when it was switched or why it was not.
- A bot that is always busy at its tidy is never switched by it, which is as
  the user's own conversation has it.
- The user can turn it off for one bot, and the switch they ask for from the
  row or the command line is unchanged.
