---
name: bot-reset
description: Tidy up and start over from inside a bot's Home Chat. Use when the user asks you, as a bot of a Tsumugi project, to tidy up and start a new conversation, to reset, or when your Home Chat has grown long and what it taught you is worth keeping.
---

# Tidy up and start a new Home Chat

Do this only in your own Home Chat, when the user asks for it or agrees. The
old conversation stays in the history; the new one knows only your soul and
what you write now.

1. Update your `MEMORY.md` and `memory/` with what this conversation taught
   that will still hold: decisions, the user's preferences and corrections,
   lessons, facts the code and history do not say. Merge and drop as you go,
   write dates as dates, keep `MEMORY.md` one fact to a line. Write nothing
   else: not `SOUL.md`, and nothing outside your home.
2. Call `reset_home_chat_after_turn`. It reserves the switch for this turn
   alone; when it is refused, tell the user and stop.
3. End your turn with a short message: what you kept, and that you are
   switching. Ask nothing and call nothing more.

If something stops you before step 2, say what and do not call the tool.
