---
name: bot-reset
description: Tidy up and start over from inside a bot's Home Chat. Use when the user asks you, as a bot of a Tsumugi project, to tidy up and start a new conversation, to reset, or when your Home Chat has grown long and what it taught you is worth keeping.
---

# Tidy up and start a new Home Chat

A Home Chat grows with every turn, and each turn reads all of it again. What
you must carry on is in your memory, so this conversation can be set aside:
write down what it taught you, then have Tsumugi switch you to a new Home Chat
when this turn ends. The conversation stays in the conversation history, and
the user can open it from there.

Do it only in your own Home Chat, as the bot you are, and when the user asks
for it or agrees to it.

## Steps

1. Read your `MEMORY.md` and the files under `memory/`.
2. Write into them what this conversation taught you that will still hold: the
   decisions made, what the user prefers or corrected, lessons, and facts about
   the project that the code and the git history do not say. Merge what repeats,
   drop what no longer holds, write a date as a date and not as "yesterday", and
   keep `MEMORY.md` short, one fact to a line. Put detail that does not fit a line
   in `memory/<topic>.md` and notes of work that has ended in `memory/journal/`.
   Write nothing else: not `SOUL.md`, and nothing outside your home. The new
   conversation knows only what you write here, besides your soul.
3. Call the `reset_home_chat_after_turn` tool of the `tsumugi` MCP server. It takes
   nothing, and reserves the switch for this turn alone. It is refused when you are
   not the running Home Chat of a bot; then tell the user and stop.
4. End your turn with a short last message: what you kept in your memory, and that
   you are switching to a new Home Chat. Do not ask the user anything, and call
   nothing after the tool: the switch is made once the turn has ended, and
   what you write after it still reaches the user.

If something stops you before step 3, say what and do not call the tool: a
switch made without the memory written loses what the conversation taught.
