# Desktop response times

The desktop window samples everyday interactions from the start of handling
through the next paint, including the time spent handling the action. It
records the kind of action, build and whether any agent was working. It
never records terminal keystrokes, input text, names or paths.

Batches stay on the window computer in its state directory. Nothing is
sent out. Records older than 90 days disappear from reports and are
removed on the next write.

Run `tsumugi metrics [--days N] [--json]` on that computer, even with the
host stopped, to compare builds by action. The report gives the median,
95th percentile and maximum in milliseconds for both timings.
