# Always-on performance logging

`crates/shoebox-perf` — one global recorder, bounded ring (4096) + append-only
`perf.jsonl` next to the data dir. `init(dir)` is called once from every binary
(keeper daemon, `AppCore::open`, `shoebox-dev`); hot paths then just call
`record` / `counter` / `Timer`. Off = one mutex + timestamp, no allocation
beyond the event itself.

## Events

| kind | name | unit | budget |
|---|---|---|---|
| `startup` | `cold_start` | ms | < 2 s (phone) |
| `sync` | `batch` | ms | < 50 ms p95 incremental |
| `sync` | `first_sync_peak` | bytes (rss) | < 600 MB at 100k |
| `fetch` | `blob` | ms / bytes | < 10 s connect to a holder |
| `import` | `photos_per_sec` | 1/s | > 100 (real photos) |
| `index` | `photos_per_min` | 1/min | keeper > 300 |
| `search` | `query` | ms | < 150 ms p95 (phone) |
| `gc` | `pass` | ms | only when dirty |
| `rss` | `rss_bytes` | bytes | sampled every 10 s |

## Reading it

```bash
shoebox-keeper perf                 # JSONL from the ring
shoebox-keeper perf --since 3600    # last hour
# or: tail -f <data-dir>/perf.jsonl
python3 scripts/perf-summary.py <data-dir>/perf.jsonl   # p50/p95 per kind
```

CI gates: `store-bench` budgets fail the build; `builds.yml` uploads
`perf.jsonl` as an artifact on every push. Competitor comparison methodology:
same device, same 5,000-photo corpus, same network — bytes uploaded, time to
first photo, 1 h battery, RAM at rest, disk overhead, offline search, bit-exact
originals. See `docs/notes/scale-endurance.md` for the numbers.

## Data-refresh verification (2026-12-30)
- Timeline virtualised: `buildLayout`/`visibleRows` render only the scrolled
  window (Library.svelte:143-144); `Tile` memoises `blobUrl`/`ensurePoster`.
- Refresh debounced 400 ms (`store.svelte.ts`: counts/albums timers); screens
  refetch on `app.version` bumps only, not on a poll.
- Devices panel: activity 1.5 s, holdings 10 s, shared — unchanged.
