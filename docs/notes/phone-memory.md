# Library memory at 100k photos (M4-11 spike, 2026-11-05)

The budget is under 300 MB of app memory on a phone during a 100k-photo sync. The earlier estimate was 5–7 KB per photo
per replica (500–700 MB), from the RSS of two replicas in one process (`scale-endurance.md`, `store-benchmark.md`). This note
measures where that memory goes, changes what was cheap to change, and lists the rest.

## How it was measured

`tools/store-bench` now counts live heap bytes with a counting global allocator. RSS mixes both replicas, freed pages the
allocator keeps, and the allocator's slack. The probe measures at four points:

* replica A after its photos;
* replica A after its original holdings;
* replica B once it has synced from A;
* replica B opened again from its own files, as a phone does on every start.

It also records the most the sync held at once above what A already had. That last number includes A's side of the exchange,
because both replicas run in one process.

`--bin loro-memory` takes Loro alone apart: a document of photo-sized records, exported and imported the way a replica
receives a library.

All runs: Apple-silicon MacBook Air, release build, 100,000 photos, holdings for originals only, real iroh nodes on loopback,
signed records (`--backend loro-net`). Raw lines are in `store-bench-results.jsonl`.

## Where it went (before)

| Replica B, per photo | Live heap |
|---|---|
| Synced from A | **5.9 KB** (593 MB) |
| Opened again from its files | **4.9 KB** (492 MB) |
| Most held during the sync, above A | 977 MB |

* **The Loro document, about 3.5 KB a photo.** Compaction saved a full Loro *snapshot*. A document opened from a snapshot
  costs 3.7 KB a photo once its map is read; the same document imported from its *updates* costs 1.1 KB.
  * Exporting a snapshot also leaves the exporting document at 4.7 KB a photo. Loro keeps encoded copies of the blocks it
    wrote.
  * Re-exporting each imported update to the log did the same thing on a smaller scale: +0.6 KB.
  * The `diff` after every import builds a checkout cache as large as the document: 190 MB transient at 100k, 640 MB when
    the document came from a snapshot.
* **`LibraryState`, 1.5 KB a photo** (the `mem` backend):
  * 0.9 KB for the photo record. Six heap strings and three 32-byte device ids, nearly all the same values across a library.
  * 0.6 KB for its holding. Each blob's holders sat in a one-element `BTreeSet`, which allocates a whole B-tree node.
* Signature verdicts and the node itself: small (under 0.2 KB, 1.4 MB).

## What changed (landed with this note)

1. **Replicas compact to Loro's update form**, not a snapshot. Older replicas still open, since Loro imports either form; a
   test opens one an earlier build saved.
2. **An import is logged as the bytes that arrived**, not re-exported, when nothing local was waiting to be logged.
3. **Loro's diff and history caches are freed after each import.** A first sync into an empty replica takes every key
   without a diff.
4. **`LibraryState` keeps photos packed** (`photo_table.rs`):
   * MIME types, camera names and device ids are stored once and referred to by index;
   * records go in and out as plain `PhotoRecord`s.
5. **A blob's holders are a sorted list.**

| Replica B, per photo | Before | After |
|---|---|---|
| Synced from A | 5.9 KB (593 MB) | **2.0 KB (203 MB)** |
| Opened again from its files | 4.9 KB (492 MB) | **2.5 KB (252 MB)** |
| Most held during the sync, above A | 977 MB | 546 MB |
| `LibraryState` alone (`mem`, photo + holding) | 1.54 KB | 0.86 KB |
| Populating A (100k writes) | 30 s | 2.7 s |
| Initial sync / reopen | 4.2 s / 1.7 s | 3.5 s / 1.7 s |
| Incremental sync, 100 edits | 8 ms | 36 ms |
| Timeline page / `at_risk` page | 21 µs / – | 21 µs / – |

The incremental sync is slower because the freed diff cache is rebuilt on the next import. At 100k that costs about 30 ms a
round, which is cheaper than keeping roughly 26 MB.

Populating got ten times faster as a side effect: each compaction during a burst of writes used to export a full snapshot.

## Is the budget met?

* **The library at rest: yes on the Mac's allocator numbers.** A reopened replica is 252 MB at 100k, a synced one 203 MB.
* **Not shown: the phone itself.** RSS on the S25 is higher than live heap (allocator slack, the WebView, the runtime), and the
  search data adds about 52 MB idle (`scale-endurance.md`).
* **During a first sync of 100k photos: no.** The whole library travels as one message.
  * The receiver holds the message body, a decoded copy, Loro's parse of it, and the state it is building, all at once.
  * That is several hundred MB of transient memory on top of the 200 MB the replica ends up with.
  * The figure above, 546 MB, also counts A's side of the exchange.

## Measured on the S25 (2026-11-17, R1-09)

The app at 6988aa7 (debug APK built on `nest`), Android 17, 11 GB RAM. The gallery has about 5,170 photos and 880 videos, all
referenced (A-092). `dumpsys meminfo org.shoebox.desktop`, in MB (PSS):

| State | Total PSS | Native heap | Graphics | Java heap |
|---|---|---|---|---|
| Idle on the timeline | 425 | 203 | 87 | 44 |
| Right after flinging through the whole timeline | 592 | 216 | 219 | 30 |
| 30 s in the background | 338 | 212 | 12 | 7 |

* The WebView's renderer is a separate process: about 190 MB PSS on top, with the timeline open.
* Graphics (decoded thumbnails, GPU tiles) is what grows while scrolling, and it is given back in the background. Native heap (the
  Rust core) stays at about 210 MB and does not grow with scrolling.

## Still to do (issues)

* **M4-11a · Sync in bounded batches.**
  * The server answers `Hello` with at most N changes (Loro `ExportMode::updates_in_range`) and a "more" flag. The client
    keeps asking. Each batch is imported, logged and folded before the next.
  * The peak becomes the batch size, not the library.
  * This is a protocol change: `shoebox/loro/1` beside `/0`, and both stay served for a release.
* **M4-11b · Decode the message once.**
  * `wire::read_msg` reads the body, then postcard copies the update bytes out of it.
  * Borrowing (`serde_bytes`, `from_bytes` into `&[u8]`) halves the transient on the receiving side even before batching.
* **M4-11c · Measure on the S25.** Run `store-bench --backend loro-net --photos 100000` as an Android test binary, or open the
  app on a 100k library made by `shoebox-dev`, and read `dumpsys meminfo` at rest and during the first sync.
* **M4-11d · Trimming Loro history: dropped (2026-11-26).** Measured on the Mac's library (28k photos, 3 devices) with
  `store-bench --bin loro-history <replica dir>`:
  * Today's update form is 223 MB of live heap. A shallow snapshot with every operation trimmed is 303 MB, because Loro
    keeps the trim-point state as a second copy and keeps a snapshot's encoded bytes after decoding them. The same values
    written once, with no history at all, are 156 MB.
  * There are only 1.34 operations per key, so history is at most 30% of the document.
  * Holdings are 82% of the state: 219k records, with 34 MB of keys and 38 MB of values. A smaller holding record is the
    bigger lever.
* **M4-11e · Smaller holding records** (`holdings-records.md`).
  * One record per device per photo, plus a leaner in-memory index.
  * Switched in by an automatic refresh rotation once every device can read the new form.
  * On the Mac's library this takes Loro from 223 to about 58 MB.
  * The holdings index already went from 64 to 12 MB (step 1, done).
* **Signature verdicts are saved before the records of a big import are folded,** so the first save after a first sync is
  empty. They are written again at the next idle compaction, but a phone closed before that re-checks every signature on its
  next start (1.7 s at 100k here).
