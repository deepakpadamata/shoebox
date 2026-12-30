# M4-11e · Smaller holding records

Status: designed, not started. Measured on the Mac's library on 2026-11-26.

## Why

Holdings, "device D holds blob B of kind K", are most of what a replica holds. This was measured on the Mac's library:
28,350 photos, 3 devices, 95,580 blobs, and 219,503 holding records (7.7 a photo), of which 58,930 say "no longer held".

* **Loro document:** today's records cost 156 MB of live heap. Without holdings the same document is 25 MB, so holdings are
  **131 MB**, about 600 bytes each. (This is rebuilt with no history. The real document is 223 MB.)
* **`LibraryState`:** the holdings map and `holders_by_blob` take **64 MB**.
* `store-bench` models one holding per photo, which is why it reports 2.0–2.5 KB a photo while the real library costs about
  10 KB.

Where the bytes go in one record today (326 bytes raw):
* **Key, 155 bytes:** `<author 16 hex>/holdings/<device 64 hex>/<blob 64 hex>`.
* **Value, 171 bytes:** a version byte, a 64-byte signature, then `postcard(StateEntry::Holding)` with the device and the
  blob again, and an HLC that carries the device a fourth time.
* The device is single-writer and equals the author, so it is stated four times. The blob is stated twice.

## Options measured

`tools/store-bench --bin holdings-options <replica dir>` rebuilds the replica's current records with holdings in each
shape. Other records are unchanged. Every record keeps a real-sized signature.

| Shape | Keys | Loro live heap | Holdings part |
|---|---|---|---|
| Today | 254k | 156 MB | 131 MB |
| A: same record per blob, lean (device and blob only in the key, base64url, HLC without its device) | 254k | 114 MB | 89 MB |
| A, with "no longer held" records deleted, not kept | 195k | 89 MB | 64 MB |
| **C: one record per device per photo, listing its blobs**, one time per record (+ 811 per-blob records for shards and models) | 105k | **58 MB** | **33 MB** |
| B: one record per device per bucket of blob hashes (256 or 4,096 buckets) | 35k–47k | 34–38 MB | 9–13 MB |

| In-memory index | Live heap |
|---|---|
| Today: `BTreeMap<(device, blob), Lww<Option<BlobKind>>>` + `holders_by_blob` | 64 MB |
| One map by blob, holders as `(device index, kind, ms, counter)` with devices interned | 14 MB |

**B is ruled out despite being smallest.** Loro keeps every overwritten value, and history can't be trimmed (M4-11d,
dropped). Hash buckets spread each batch of holdings across all buckets, so each new blob rewrites a whole bucket:
* About 9 KB for 256 buckets, about 700 bytes for 4,096.
* Importing 100k blobs in batches would leave hundreds of MB of history.

C rewrites only one photo's record (about 3 blobs, about 200 bytes) when that photo changes. A photo's blobs usually arrive
together, so the history per write is about what one record costs today.

## Design

### 1. A leaner in-memory index (no format change)

**Done (2026-11-26):** `HoldingsTable` (`shoebox-core/src/holdings_table.rs`).
* The real `LibraryState` built from this library's records holds its holdings in **12.2 MB** (20.2 MB without holdings,
  32.4 MB with). The old shape of the same holdings took 64 MB.
* The core, store (conformance) and node tests pass.
* `holdings-options` measures this.

What it does:
* Replace the `holdings` map and `holders_by_blob` with one `BTreeMap<Blake3Hash, SmallVec<[Holder; 3]>>`.
  * `Holder` is a `u16` index into a device table, the kind (`None` kept as a byte), and the HLC's `physical_ms` and
    `counter`.
  * The HLC's device is always the holder (single writer), so it isn't stored.
* `holders`, `copy_count`, `entry(Touched::Holding)` and `all_entries` keep their signatures.
* **`Holding.since` stays until step 2.** The index still keeps each blob's time, so it costs nothing here.
  * Step 2 removes it together with the per-blob time.
  * Nothing reads it except one conformance check and a test fixture.
  * `Holding` has a pinned encoding (`golden_holding_v1` in `tests/codec.rs`), but it is never stored or sent: records
    use `StateEntry::Holding`. Step 2 drops it from `records!` and retires that golden test.
* Covered by the existing conformance scenarios across the three stores.

### 2. Per-photo holding records

* **The new record:** `<author>/hp/<photo hex>` → `StateEntry::PhotoHoldings`, appended to the enum.
  * The payload is one HLC `ms` and `counter` for the whole record, then a list of `(blob, kind)`.
  * Last writer wins per record, which is enough for a single writer. There is no per-blob time.
  * Signed as today, so it still carries one signature, but per photo, not per blob.
* **Blobs that belong to no photo** (index shards, models; 811 here) use a lean per-blob record `<author>/hb/<blob hex>`
  (shape A).
* **No more "no longer held" records.** When a device holds nothing of a photo, it deletes the record.
  * The single writer makes Loro's own ordering enough.
  * The state already handles deleted keys for other kinds.
* **Grouping on write:** the store maps blob → photo itself, so the 23 `publish_holdings` and `retract_holdings` callers
  don't change.
  * Add a `blob → photo` index to `LibraryState`, filled from photo and motion records. Estimate: 5–8 MB here, so a
    compact form is worth it.
  * A blob whose photo record isn't known yet is written as a per-blob record and moved into the photo's record when a
    later write touches that photo.
* **Reading:** both forms are always read. The per-photo record's blobs feed the same in-memory index as step 1.

### 3. Switching an existing library: by epoch rotation

Rewriting in place makes things worse. Deleting 219k old records leaves their values in Loro's history for good, next to
the new ones. The switch happens when the document is replaced anyway:
* **Every device announces that it reads `PhotoHoldings`.**
  * Use a small appended record, for example `features/<device>`, written by its own device.
  * Older builds keep it and pass it on, as they do with index records.
* **Once every current device has announced it,** the rotation starts **automatically**. It is a **refresh rotation**: a
  new epoch with the same root, through the existing `rotate_to` and `shoebox/rotate/0` path.
  * It is started by an admin device, on idle, the next time it sees every current device's announcement.
  * There is no Settings control.
  * Revoked and removed devices don't count, as for every other "every device" check.
  * Each device carries its own holdings into the new epoch, in the new form. Holdings are already carried by their own
    device only (`Carry::All` filters them).
  * A device that is offline carries its own when it comes back, which is how rotation already works. Nothing waits for
    another device to be online.
* **The rotation also drops history.** On this library, today's 223 MB document plus 64 MB of index (287 MB) would become
  about 58 + 14 = **72 MB**.
* **New libraries,** and new epochs from revocation or root handover once every device can read the new form, write it
  from the start.

### What a device sees during the switch

* Until a device has carried its holdings into the new epoch, others count fewer copies for its blobs.
  * The UI shows more "at risk" photos for a while.
  * Free-up stays safe: it asks the holder over `shoebox/has/0` before deleting.
* **Pairing refuses a build that can't read `PhotoHoldings`** once the library has switched. That build would see no
  holdings.
  * The pairing exchange (`shoebox/pair/0`) needs to learn the joining build's features to do this.
  * The refusal names the update to install.
  * Recovery (`shoebox/recover/0`) follows the same rule.

## Order of work

1. ~~In-memory index (step 1).~~ Done: 64 → 12 MB on the Mac's library.
2. Make `store-bench` model realistic holdings: about 3.4 blobs a photo, held by about 2.3 devices, with some released, so
   the benchmark shows the real cost.
3. `PhotoHoldings` and per-blob lean records:
   * reading both forms;
   * writing the new form in new libraries only;
   * conformance scenarios.
4. Feature announcement, the automatic refresh rotation, and the refusal in pairing and recovery.
5. Update `formats.md` (new record kinds, and the `features` record), `CHANGELOG.md` and `phone-memory.md`.

## Done when

* **Measured on this library:** after the switch, Loro live heap is under 70 MB and the holdings index is under 20 MB, from
  223 MB and 64 MB.
* **Testkit, three devices, one offline during the refresh rotation:**
  * the other two switch;
  * the offline one comes back, carries its own holdings, and copy counts match on all three.
* **Testkit, mixed builds:** while one device hasn't announced the feature, nothing rotates and every device keeps writing
  the old form.
* **Testkit, pairing after the switch:** a build without the feature is refused with a message to update. A current build
  pairs and sees every holding.
* **Unit:** a photo's record is rewritten, not added, on each change. A device that releases its last blob of a photo
  deletes the record. Holdings from both forms answer `holders` the same.
* **Persistence:** a replica from an earlier build still opens and reads its old holdings.

## Decisions (2026-11-26)

* **No per-blob "held since" time.** Nothing needs it. One time per record is enough, and `Holding.since` goes.
* **The refresh rotation is automatic** once every current device announces that it reads the new form.
* **Pairing and recovery refuse a build that can't read the new form** after the switch. They don't just warn.

## Still open

* **How pairing learns the joining build's features.** Either `shoebox/pair/0` gains an optional field that old builds
  ignore, or the exchange moves to `shoebox/pair/1`. Check what the pairing message's decoder tolerates.
