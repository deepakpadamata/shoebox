//! Always-on performance logging (see `docs/notes/perf.md`).
//!
//! One global recorder, a bounded ring (4096 events, oldest dropped) plus an
//! append-only JSONL file. Every binary calls [`init`] once at startup; hot
//! paths call [`record`] / [`counter`] / [`timer`] and pay one mutex + a
//! timestamp when logging is on, nothing when it is off. No async, no iroh:
//! the recorder is a `OnceLock<Mutex<Recorder>>`, safe from any thread.
//!
//! Event kinds: `sync`, `fetch`, `import`, `index`, `search`, `gc`,
//! `startup`, `rss` (sampled). `docs/notes/perf.md` defines the budgets.

use serde::Serialize;
use std::collections::VecDeque;
use std::io::Write;
use std::sync::{Mutex, OnceLock};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

pub const CAPACITY: usize = 4096;

#[derive(Clone, Debug, Serialize)]
pub struct PerfEvent {
    pub ts_ms: u128,
    pub kind: &'static str,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unit: Option<&'static str>,
    #[serde(skip_serializing_if = "std::collections::HashMap::is_empty", default)]
    pub tags: std::collections::HashMap<String, String>,
}

impl PerfEvent {
    pub fn new(kind: &'static str, name: impl Into<String>) -> Self {
        Self {
            ts_ms: now_ms(),
            kind,
            name: name.into(),
            value: None,
            unit: None,
            tags: Default::default(),
        }
    }
    pub fn with_value(mut self, v: f64, unit: &'static str) -> Self {
        self.value = Some(v);
        self.unit = Some(unit);
        self
    }
    pub fn with_tag(mut self, k: &str, v: impl Into<String>) -> Self {
        self.tags.insert(k.into(), v.into());
        self
    }
}

struct Recorder {
    events: VecDeque<PerfEvent>,
    file: Option<std::fs::File>,
    counters: std::collections::HashMap<String, u64>,
    enabled: bool,
}

static RECORDER: OnceLock<Mutex<Recorder>> = OnceLock::new();

fn recorder() -> &'static Mutex<Recorder> {
    RECORDER.get_or_init(|| {
        Mutex::new(Recorder {
            events: VecDeque::new(),
            file: None,
            counters: Default::default(),
            enabled: false,
        })
    })
}

fn now_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
}

/// Start always-on logging: ring + `perf.jsonl` in `dir` (created if needed).
/// Call once from `main` / `AppCore::open` / the keeper daemon. Idempotent.
pub fn init(dir: &std::path::Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("perf.jsonl"))?;
    let mut r = recorder().lock().unwrap();
    r.file = Some(file);
    r.enabled = true;
    Ok(())
}

pub fn enabled() -> bool {
    recorder().lock().unwrap().enabled
}

pub fn record(e: PerfEvent) {
    let mut r = recorder().lock().unwrap();
    if !r.enabled {
        return;
    }
    if let Some(f) = &mut r.file {
        if let Ok(line) = serde_json::to_string(&e) {
            let _ = writeln!(f, "{line}");
        }
    }
    r.events.push_back(e);
    if r.events.len() > CAPACITY {
        r.events.pop_front();
    }
}

pub fn counter(name: &str, by: u64) {
    let mut r = recorder().lock().unwrap();
    if r.enabled {
        *r.counters.entry(name.into()).or_default() += by;
    }
}

/// RAII timer: records `kind/name` with elapsed ms on drop.
pub struct Timer {
    start: Instant,
    kind: &'static str,
    name: String,
}
impl Timer {
    pub fn start(kind: &'static str, name: impl Into<String>) -> Self {
        Self {
            start: Instant::now(),
            kind,
            name: name.into(),
        }
    }
}
impl Drop for Timer {
    fn drop(&mut self) {
        record(
            PerfEvent::new(self.kind, self.name.clone())
                .with_value(self.start.elapsed().as_secs_f64() * 1000.0, "ms"),
        );
    }
}

/// Resident set in bytes: Linux `/proc/self/status`, 0 elsewhere (CI still logs the event).
pub fn rss_bytes() -> u64 {
    #[cfg(target_os = "linux")]
    {
        if let Ok(s) = std::fs::read_to_string("/proc/self/status") {
            for line in s.lines() {
                if let Some(v) = line.strip_prefix("VmRSS:") {
                    return v
                        .split_whitespace()
                        .next()
                        .and_then(|n| n.parse::<u64>().ok())
                        .unwrap_or(0)
                        * 1024;
                }
            }
        }
    }
    0
}

/// Sample RSS as an `rss` event (call from a 10 s timer / on sync finish).
pub fn sample_rss() {
    record(PerfEvent::new("rss", "rss_bytes").with_value(rss_bytes() as f64, "bytes"));
}

pub fn events() -> Vec<PerfEvent> {
    recorder().lock().unwrap().events.iter().cloned().collect()
}
pub fn counters() -> std::collections::HashMap<String, u64> {
    recorder().lock().unwrap().counters.clone()
}

/// Write all ring events as JSONL to `path` (Diagnostics / `shoebox-keeper perf`).
pub fn dump_jsonl(path: &std::path::Path) -> std::io::Result<()> {
    let mut f = std::fs::File::create(path)?;
    for e in events() {
        writeln!(f, "{}", serde_json::to_string(&e).unwrap())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ring_and_counters() {
        init(std::path::Path::new("/tmp/shoebox-perf-test")).unwrap();
        for _ in 0..CAPACITY + 10 {
            record(PerfEvent::new("sync", "batch").with_value(1.0, "ms"));
        }
        assert_eq!(events().len(), CAPACITY);
        counter("photos", 3);
        counter("photos", 4);
        assert_eq!(counters().get("photos"), Some(&7));
        let _t = Timer::start("fetch", "blob");
        let mut ev = PerfEvent::new("search", "query").with_value(12.0, "ms");
        ev.ts_ms = 0;
        insta::assert_json_snapshot!(ev);
        let _ = rss_bytes();
    }
}
