//! How much of a real replica is history, and which record kinds it holds (M4-11d, which this
//! measured and dropped: see `docs/notes/phone-memory.md`): load a replica's own files, break its
//! operations down by record kind, then compare the live heap of the document as it is with the
//! same state as a shallow snapshot (history trimmed to now) and rebuilt from its current values
//! in update form (as if each record had been written once).
//!
//!     cargo run --release -p store-bench --bin loro-history -- <replica dir>
//!
//! The directory holds `snapshot.loro` and `updates.log` (`node/loro/<library>/` in the app data).

#[path = "../counting.rs"]
mod counting;

use counting::{live, reset_peak, PEAK};
use loro::{ExportMode, IdSpan, LoroDoc, LoroValue, ValueOrContainer};
use std::collections::BTreeMap;
use std::sync::atomic::Ordering;
use std::time::Instant;

fn mb(b: u64) -> f64 {
    b as f64 / 1e6
}

/// `<author>/<kind>/...` → `<kind>`.
fn kind(key: &str) -> String {
    key.split('/').nth(1).unwrap_or("?").to_string()
}

fn load(dir: &std::path::Path) -> LoroDoc {
    let doc = LoroDoc::new();
    let snap = std::fs::read(dir.join("snapshot.loro")).unwrap_or_default();
    if !snap.is_empty() {
        doc.import(&snap).unwrap();
    }
    let raw = std::fs::read(dir.join("updates.log")).unwrap_or_default();
    let mut at = 0usize;
    while raw.len() - at >= 12 {
        let len = u32::from_le_bytes(raw[at..at + 4].try_into().unwrap()) as usize;
        if at + 12 + len > raw.len() {
            break;
        }
        doc.import(&raw[at + 12..at + 12 + len]).unwrap();
        at += 12 + len;
    }
    doc
}

/// Live heap of a document imported from `bytes`, before and after reading its map, and the time.
fn reopen(bytes: &[u8]) -> (u64, u64, std::time::Duration) {
    let base = live();
    let t = Instant::now();
    let d = LoroDoc::new();
    d.import(bytes).unwrap();
    let imported = live() - base;
    let mut n = 0usize;
    d.get_map("entries").for_each(|_, _| n += 1);
    let read = live() - base;
    let el = t.elapsed();
    drop(d);
    (imported, read, el)
}

#[derive(Default)]
struct Tally {
    live_keys: u64,
    key_bytes: u64,
    live_bytes: u64,
    inserts: u64,
    insert_bytes: u64,
    deletes: u64,
}

fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).expect("a replica directory"));

    // 1. The replica as it opens today.
    let base = live();
    reset_peak();
    let t = Instant::now();
    let doc = load(&dir);
    let loaded = live() - base;
    let map = doc.get_map("entries");
    let mut kinds: BTreeMap<String, Tally> = BTreeMap::new();
    let mut current: Vec<(String, Vec<u8>)> = vec![];
    let mut holders: BTreeMap<String, u64> = BTreeMap::new();
    let mut blobs = std::collections::HashSet::new();
    map.for_each(|k, v| {
        let t = kinds.entry(kind(k)).or_default();
        t.live_keys += 1;
        t.key_bytes += k.len() as u64;
        if kind(k) == "holdings" {
            let mut parts = k.split('/').skip(2);
            *holders
                .entry(parts.next().unwrap_or("?")[..8].to_string())
                .or_default() += 1;
            blobs.insert(parts.next().unwrap_or("?").to_string());
        }
        if let ValueOrContainer::Value(LoroValue::Binary(b)) = v {
            t.live_bytes += b.len() as u64;
            current.push((k.to_string(), b.to_vec()));
        }
    });
    let read = live() - base;
    let open_time = t.elapsed();
    let peak = PEAK.load(Ordering::Relaxed) - base;
    let vv = doc.oplog_vv();
    println!(
        "today: {} keys, {} ops in {} changes, {} peers, shallow {}; live after import {:.1} MB, \
         after reading {:.1} MB (peak {:.1} MB, {open_time:.1?})",
        current.len(),
        doc.len_ops(),
        doc.len_changes(),
        vv.len(),
        doc.is_shallow(),
        mb(loaded),
        mb(read),
        mb(peak),
    );
    println!(
        "holdings: {} distinct blobs; per holder {holders:?}",
        blobs.len()
    );
    drop(blobs);
    let current_bytes: u64 = current
        .iter()
        .map(|(k, v)| (k.len() + v.len()) as u64)
        .sum();

    // 2. Every operation, by record kind.
    for (peer, end) in vv.iter() {
        let mut start = 0;
        while start < *end {
            let stop = (start + 20_000).min(*end);
            for change in doc.export_json_in_id_span(IdSpan::new(*peer, start, stop)) {
                for op in change.ops {
                    if let loro::JsonOpContent::Map(m) = op.content {
                        match m {
                            loro::json::MapOp::Insert { key, value } => {
                                let t = kinds.entry(kind(&key)).or_default();
                                t.inserts += 1;
                                if let LoroValue::Binary(b) = value {
                                    t.insert_bytes += b.len() as u64;
                                }
                            }
                            loro::json::MapOp::Delete { key } => {
                                kinds.entry(kind(&key)).or_default().deletes += 1;
                            }
                        }
                    }
                }
            }
            start = stop;
        }
    }
    println!(
        "\n{:<16} {:>9} {:>8} {:>10} {:>9} {:>11} {:>8} {:>9}",
        "kind", "live keys", "key MB", "value MB", "inserts", "written MB", "deletes", "writes/key"
    );
    for (k, t) in &kinds {
        println!(
            "{:<16} {:>9} {:>8.1} {:>10.1} {:>9} {:>11.1} {:>8} {:>9.1}",
            k,
            t.live_keys,
            mb(t.key_bytes),
            mb(t.live_bytes),
            t.inserts,
            mb(t.insert_bytes),
            t.deletes,
            (t.inserts + t.deletes) as f64 / t.live_keys.max(1) as f64
        );
    }

    // 3. Exports of the same state.
    let all_updates = doc.export(ExportMode::all_updates()).unwrap();
    let shallow = doc
        .export(ExportMode::ShallowSnapshot(std::borrow::Cow::Owned(
            doc.oplog_frontiers(),
        )))
        .unwrap();
    drop(map);
    drop(doc);
    let rebuilt = {
        let d = LoroDoc::new();
        let m = d.get_map("entries");
        for (i, (k, v)) in current.iter().enumerate() {
            m.insert(k, LoroValue::Binary(v.clone().into())).unwrap();
            if i % 5_000 == 4_999 {
                d.commit();
            }
        }
        d.commit();
        d.export(ExportMode::all_updates()).unwrap()
    };
    drop(current);
    println!(
        "\ncurrent keys + values {:.1} MB; all updates {:.1} MB, shallow snapshot {:.1} MB, \
         rebuilt as updates {:.1} MB",
        mb(current_bytes),
        mb(all_updates.len() as u64),
        mb(shallow.len() as u64),
        mb(rebuilt.len() as u64)
    );

    for (what, bytes) in [
        ("all updates (today)", &all_updates),
        ("shallow snapshot", &shallow),
        ("rebuilt as updates", &rebuilt),
    ] {
        let (imported, read, el) = reopen(bytes);
        println!(
            "reopened from {what:<20} live {:.1} MB after import, {:.1} MB after reading ({el:.1?})",
            mb(imported),
            mb(read)
        );
    }
}
