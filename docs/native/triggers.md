# Triggers to go native

Go native on a platform when either fires (measured, not felt):

1. 100k-photo timeline: > 16 ms frames on a mid-range phone in a
   `perf` trace, or first-sync peak > 600 MB.
2. Memory: WebView + Rust heap > 450 MB PSS at rest on the S25 class.

Until then, `perf` budgets in `docs/notes/perf.md` are the gate. Desktop
never triggers (no WebView-on-phone problem).
