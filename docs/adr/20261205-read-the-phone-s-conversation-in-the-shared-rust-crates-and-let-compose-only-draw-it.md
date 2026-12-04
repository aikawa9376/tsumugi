# Read the phone's conversation in the shared Rust crates and let Compose only draw it

Status: Accepted

## Context

The window reads a conversation as parts: what was said, plans, questions, and
the thinking and calls between two replies folded into one run with a heading.
The Android app showed every message as it came, with one card for each tool
call and the text plain. The user wants the phone to read as the window does.

## Decision

What turns a conversation into parts, runs, headings and call lines lives in
`tsumugi-model`, and the window and the phone's Rust core both use it. The same
core parses the Markdown of what was said, thought and asked into blocks and
spans. The Android app receives these already read and only draws them, with
Compose.

## Alternatives considered

- Fold and summarise in Kotlin. A second copy of the rules for what a call did
  and how a run is worded would drift from the window's, and Kotlin tests
  could not share the window's.
- Draw Markdown with a Kotlin library. Its parser would read some text
  differently from the window's, and its release would have to keep up with the
  app's Kotlin and Compose versions, for a screen whose few blocks are easy to
  draw.
- Show the window's HTML in a web view. Text could not be selected and scrolled
  in a list the way the rest of the app's is, and the page would need the
  window's scripts and stylesheets on the phone.

## Consequences

- A change to how the window words a run changes the phone's with it.
- The app's tests cover how the blocks are drawn, not what they say; the
  Rust tests cover what they say.
