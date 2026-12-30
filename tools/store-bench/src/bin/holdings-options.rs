//! What smaller holding records would save on a real replica: rebuild a replica's current
//! records with holdings in other shapes and compare the live heap of each (Loro document, and
//! the in-memory holdings index). Every other record is kept as it is.
//!
//!     cargo run --release -p store-bench --bin holdings-options -- <replica dir>

#[path = "../counting.rs"]
mod counting;

use counting::live;
use loro::{ExportMode, LoroDoc, LoroValue, ValueOrContainer};
use shoebox_core::entry_codec::decode_library_entry;
use shoebox_core::library_state::StateEntry;
use shoebox_core::merge::Lww;
use shoebox_core::model::BlobKind;
use shoebox_core::{Blake3Hash, EndpointId};
use std::collections::BTreeMap;

fn mb(b: u64) -> f64 {
    b as f64 / 1e6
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

struct H {
    author: String,
    device: EndpointId,
    blob: Blake3Hash,
    kind: Option<BlobKind>,
    ms: u64,
    counter: u32,
}

fn varint(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        out.push(v as u8 | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

/// Base64url without padding: 43 characters for 32 bytes.
fn b64(bytes: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut s = String::new();
    for c in bytes.chunks(3) {
        let n = c
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, b)| n | (*b as u32) << (16 - 8 * i));
        for i in 0..=c.len() {
            s.push(A[(n >> (18 - 6 * i) & 63) as usize] as char);
        }
    }
    s
}

fn kind_byte(k: Option<BlobKind>) -> u8 {
    k.map_or(255, |k| k as u8)
}

/// A fake signature: 64 incompressible bytes, as a real one is.
fn sig(seed: &[u8]) -> [u8; 64] {
    let mut out = [0u8; 64];
    let first = blake3::hash(seed);
    out[..32].copy_from_slice(first.as_bytes());
    out[32..].copy_from_slice(blake3::hash(first.as_bytes()).as_bytes());
    out
}

/// Live heap of a fresh document holding `entries` once (update form), after reading its map.
fn measure(what: &str, entries: &[(String, Vec<u8>)]) {
    let raw: u64 = entries
        .iter()
        .map(|(k, v)| (k.len() + v.len()) as u64)
        .sum();
    let bytes = {
        let d = LoroDoc::new();
        let m = d.get_map("entries");
        for (i, (k, v)) in entries.iter().enumerate() {
            m.insert(k, LoroValue::Binary(v.clone().into())).unwrap();
            if i % 5_000 == 4_999 {
                d.commit();
            }
        }
        d.commit();
        d.export(ExportMode::all_updates()).unwrap()
    };
    let base = live();
    let d = LoroDoc::new();
    d.import(&bytes).unwrap();
    let mut n = 0usize;
    d.get_map("entries").for_each(|_, _| n += 1);
    let heap = live() - base;
    drop(d);
    println!(
        "{what:<34} {n:>7} keys, raw {:>6.1} MB, file {:>6.1} MB, live {:>6.1} MB",
        mb(raw),
        mb(bytes.len() as u64),
        mb(heap)
    );
}

fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).expect("a replica directory"));
    let doc = load(&dir);
    let mut others: Vec<(String, Vec<u8>)> = vec![];
    let mut today: Vec<(String, Vec<u8>)> = vec![];
    let mut hs: Vec<H> = vec![];
    doc.get_map("entries").for_each(|k, v| {
        let ValueOrContainer::Value(LoroValue::Binary(b)) = v else {
            return;
        };
        let (author, record_key) = k.split_once('/').unwrap();
        if !record_key.starts_with("holdings/") {
            others.push((k.to_string(), b.to_vec()));
            return;
        }
        today.push((k.to_string(), b.to_vec()));
        let payload = if b[0] == 1 { &b[65..] } else { &b[1..] };
        if let Ok(StateEntry::Holding {
            device,
            blob,
            kind,
            hlc,
        }) = decode_library_entry(record_key, payload)
        {
            hs.push(H {
                author: author.to_string(),
                device,
                blob,
                kind,
                ms: hlc.physical_ms,
                counter: hlc.counter,
            });
        }
    });
    drop(doc);
    let released = hs.iter().filter(|h| h.kind.is_none()).count();
    println!(
        "{} other records, {} holdings ({} of them 'no longer held')\n",
        others.len(),
        hs.len(),
        released
    );

    let with = |extra: Vec<(String, Vec<u8>)>| {
        let mut all = others.clone();
        all.extend(extra);
        all
    };

    // Today: holdings/<device hex>/<blob hex> → [1][sig][postcard StateEntry::Holding].
    measure("today", &with(today.clone()));
    measure("no holdings at all", &others);

    // A: one record per blob, the device implied by the author prefix, the HLC's device too.
    // <author>/h/<blob base64url> → [1][sig][2 = version][kind][ms varint][counter varint].
    let lean: Vec<_> = hs
        .iter()
        .map(|h| {
            let key = format!("{}/h/{}", h.author, b64(&h.blob.0));
            let mut v = vec![1u8];
            v.extend_from_slice(&sig(key.as_bytes()));
            v.push(2);
            v.push(kind_byte(h.kind));
            varint(&mut v, h.ms);
            varint(&mut v, h.counter as u64);
            (key, v)
        })
        .collect();
    measure("A: lean record per blob", &with(lean));

    // A without the 'no longer held' records (deleted instead of kept as None).
    let lean_held: Vec<_> = hs
        .iter()
        .filter(|h| h.kind.is_some())
        .map(|h| {
            let key = format!("{}/h/{}", h.author, b64(&h.blob.0));
            let mut v = vec![1u8];
            v.extend_from_slice(&sig(key.as_bytes()));
            v.push(2);
            v.push(kind_byte(h.kind));
            varint(&mut v, h.ms);
            varint(&mut v, h.counter as u64);
            (key, v)
        })
        .collect();
    measure("A, released ones deleted", &with(lean_held));

    // B: one record per (device, bucket of blob hashes), signed once.
    for bits in [8u32, 12] {
        let mut buckets: BTreeMap<(String, u32), Vec<&H>> = BTreeMap::new();
        for h in &hs {
            let b = u32::from_be_bytes(h.blob.0[..4].try_into().unwrap()) >> (32 - bits);
            buckets.entry((h.author.clone(), b)).or_default().push(h);
        }
        let n = buckets.len();
        let recs: Vec<_> = buckets
            .into_iter()
            .map(|((author, b), list)| {
                let key = format!("{author}/hb/{b:0w$x}", w = (bits as usize).div_ceil(4));
                let mut v = vec![1u8];
                v.extend_from_slice(&sig(key.as_bytes()));
                v.push(2);
                for h in list {
                    v.extend_from_slice(&h.blob.0);
                    v.push(kind_byte(h.kind));
                    varint(&mut v, h.ms);
                    varint(&mut v, h.counter as u64);
                }
                (key, v)
            })
            .collect();
        measure(
            &format!("B: {} buckets per device ({n})", 1u32 << bits),
            &with(recs),
        );
    }

    // C: one record per (device, photo) listing that photo's blobs the device holds; blobs that
    // belong to no photo (index shards) stay one lean record each.
    let mut photo_of: std::collections::HashMap<Blake3Hash, String> = Default::default();
    for (k, v) in &others {
        let (_, record_key) = k.split_once('/').unwrap();
        let payload = if v[0] == 1 { &v[65..] } else { &v[1..] };
        match decode_library_entry(record_key, payload) {
            Ok(StateEntry::Photo(p)) => {
                let id = b64(&p.id.0);
                for b in [&p.original, &p.preview, &p.thumb] {
                    photo_of.insert(b.hash, id.clone());
                }
            }
            Ok(StateEntry::Motion(m)) => {
                photo_of.insert(m.video.hash, b64(&m.photo.0));
            }
            _ => {}
        }
    }
    let mut per_photo: BTreeMap<(String, String), Vec<&H>> = BTreeMap::new();
    let mut loose = vec![];
    for h in hs.iter().filter(|h| h.kind.is_some()) {
        match photo_of.get(&h.blob) {
            Some(p) => per_photo
                .entry((h.author.clone(), p.clone()))
                .or_default()
                .push(h),
            None => loose.push(h),
        }
    }
    let (n_photo, n_loose) = (per_photo.len(), loose.len());
    let mut recs: Vec<_> = per_photo
        .into_iter()
        .map(|((author, photo), list)| {
            // One time for the record (last writer wins per record); no per-blob time.
            let key = format!("{author}/hp/{photo}");
            let mut v = vec![1u8];
            v.extend_from_slice(&sig(key.as_bytes()));
            v.push(2);
            let newest = list.iter().map(|h| (h.ms, h.counter)).max().unwrap();
            varint(&mut v, newest.0);
            varint(&mut v, newest.1 as u64);
            for h in list {
                v.extend_from_slice(&h.blob.0);
                v.push(kind_byte(h.kind));
            }
            (key, v)
        })
        .collect();
    recs.extend(loose.iter().map(|h| {
        let key = format!("{}/h/{}", h.author, b64(&h.blob.0));
        let mut v = vec![1u8];
        v.extend_from_slice(&sig(key.as_bytes()));
        v.push(2);
        v.push(kind_byte(h.kind));
        varint(&mut v, h.ms);
        varint(&mut v, h.counter as u64);
        (key, v)
    }));
    measure(
        &format!("C: per photo ({n_photo}) + {n_loose} loose"),
        &with(recs),
    );

    // The in-memory index (`LibraryState`): today's shape, then one map by blob with each holder
    // as a small device index, its kind and its HLC time.
    let base = live();
    let mut holdings: BTreeMap<(EndpointId, Blake3Hash), Lww<Option<BlobKind>>> = BTreeMap::new();
    let mut by_blob: BTreeMap<Blake3Hash, Vec<EndpointId>> = BTreeMap::new();
    for h in &hs {
        let hlc = shoebox_core::hlc::Hlc {
            physical_ms: h.ms,
            counter: h.counter,
            device: h.device,
        };
        holdings.insert((h.device, h.blob), Lww { value: h.kind, hlc });
        if h.kind.is_some() {
            by_blob.entry(h.blob).or_default().push(h.device);
        }
    }
    let today_ram = live() - base;
    drop(holdings);
    drop(by_blob);
    let base = live();
    let mut devices: Vec<EndpointId> = vec![];
    let mut lean: BTreeMap<Blake3Hash, Vec<(u8, u8, u64, u32)>> = BTreeMap::new();
    for h in &hs {
        let d = match devices.iter().position(|d| *d == h.device) {
            Some(i) => i,
            None => {
                devices.push(h.device);
                devices.len() - 1
            }
        } as u8;
        lean.entry(h.blob)
            .or_default()
            .push((d, kind_byte(h.kind), h.ms, h.counter));
    }
    let lean_ram = live() - base;
    drop(lean);
    println!(
        "\nholdings index, old shape {:.1} MB, by blob with interned devices {:.1} MB",
        mb(today_ram),
        mb(lean_ram)
    );

    // The real `LibraryState` of this build, with and without the holdings.
    let decoded = |list: &[(String, Vec<u8>)]| -> Vec<StateEntry> {
        list.iter()
            .filter_map(|(k, v)| {
                let (_, record_key) = k.split_once('/')?;
                let payload = if v[0] == 1 { &v[65..] } else { &v[1..] };
                decode_library_entry(record_key, payload).ok()
            })
            .collect()
    };
    let rest = decoded(&others);
    let held = decoded(&today);
    let state = |entries: &[&[StateEntry]]| {
        let base = live();
        let mut s = shoebox_core::library_state::LibraryState::new(EndpointId([0; 32]));
        for list in entries {
            for e in *list {
                s.apply_entry(e);
            }
        }
        let used = live() - base;
        drop(s);
        used
    };
    let without = state(&[&rest]);
    let with_holdings = state(&[&rest, &held]);
    println!(
        "LibraryState (this build): {:.1} MB without holdings, {:.1} MB with: holdings {:.1} MB",
        mb(without),
        mb(with_holdings),
        mb(with_holdings - without)
    );
}
