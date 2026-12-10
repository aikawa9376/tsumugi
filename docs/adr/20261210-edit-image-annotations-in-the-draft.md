# Edit image annotations in the draft

Status: Accepted

## Context

An attachment may need a mark or a short explanation before it is sent. The
image may come from the clipboard, a file, or any capture tool. A window and a
phone can both edit what has already been attached.

## Decision

Open an attached image from its draft thumbnail. Keep the original and an
ordered, in-memory list of editable shapes with the draft. Normalize points
to the image width and height, and size marks against its longer side so
zoom and pan change only the view. Save replaces the attachment in place with
a flattened PNG. Cancel discards the current edit. Reopening a saved edit in
the same draft starts from the original and the saved shapes.

Both clients offer a freehand pen, rectangle, arrow, and numbered pins with
optional short notes. Pins are numbered in placement order and renumber when
an earlier pin is removed or restored. Editing supports undo, redo, clear,
red, yellow and blue with red selected initially, and thin and thick strokes.
Use about 0.4% and 1% of the longer side for stroke widths and 2.5% for pin
radius, with pixel minimums for small images. The desktop keeps zoom and pan
available and binds undo to Ctrl+Z, redo to Ctrl+Shift+Z and Ctrl+Y, save to
Enter and Ctrl+Enter, and cancel to Escape.

The desktop flattens in Rust using the same vector geometry as the preview.
Pin digits and notes use text glyphs in that geometry.

## Alternatives considered

- Edit in the capture tool. Images from other sources would need a separate
  flow, and the platforms would depend on different capture tools.
- Paint into the draft image on each edit. Once committed, overlapping marks
  would be difficult to revise and cancel would need another copy anyway.
- Send the original and an editable overlay. Recipients would need to know
  how to draw the overlay, and the draft's original would leave the device
  with the annotated result.

## Consequences

- A recipient can open the result as an ordinary PNG.
- The editor retains its source and shape list locally. Saving or sending the
  draft attachment carries the flattened image only. Editable shapes last
  for the draft in the current app session.
