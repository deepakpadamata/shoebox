//! The indexer (S1-11): turns photos' thumbnails into picture embeddings and publishes them as
//! shards, sharing the work with the other indexing devices without claims (epic S1 §5.2):
//!
//! 1. a device indexes its **own imports**;
//! 2. the **backlog** is shared by weighted rendezvous among always-on indexers
//!    ([`shoebox_core::policy::index_owner`]), weighted by their measured speed;
//! 3. **anyone** takes over a photo still unindexed 48 hours after this device could first have
//!    done it, so a phone that never charges or a keeper that died leaves no gap for good.
//!
//! Results wait in memory and go out as a `vec8`, a `vec1` and a `text` shard (labels, S1-13)
//! every 256 photos or 10 minutes. A crash loses at most that buffer, never publishes half a
//! shard.

use crate::library_node::LibraryNode;
use anyhow::{Context, Result};
use shoebox_core::ids::{Blake3Hash, EndpointId};
use shoebox_core::model::{IndexerStatus, ModelId, PhotoId, PhotoRecord, Role, ShardKind};
use shoebox_core::policy::{index_owner, share_candidates, IndexCandidate};
use shoebox_core::store::{LibraryStore, Page, TimeRange};
use shoebox_search::encoder::{ImageEncoder, Rgb};
use shoebox_search::faces::{FaceDetector, FaceEmbedder, MIN_FACE_PX};
use shoebox_search::labels::{Labels, LABELS_VERSION, MIN_PROBABILITY};
use shoebox_search::ocr::{wants_text, Ocr, OCR_ENGINE, OCR_MARK};
use shoebox_search::shard::Face;
use shoebox_search::shard::{sign_bits, Rows, Shard, TextRow, Vec8};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};
use tokio::sync::Notify;
use tracing::{debug, info, warn};

/// Whether this device may index right now (desktop: on mains power and idle; phone: charging).
pub trait IndexGate: Send + Sync + 'static {
    fn may_index(&self) -> bool;
}

/// Always (a keeper).
pub struct Always;

impl IndexGate for Always {
    fn may_index(&self) -> bool {
        true
    }
}

#[derive(Clone, Debug)]
pub struct IndexerConfig {
    /// Look for work at least this often (and whenever the library changes).
    pub tick: Duration,
    /// Photos encoded per step (the pause and the gate are checked between steps).
    pub batch: usize,
    /// Photos per shard.
    pub shard_size: usize,
    /// A smaller shard goes out once its oldest result is this old.
    pub shard_after: Duration,
    /// Anyone indexes a photo still unindexed this long after this device could have.
    pub grace: Duration,
    /// Encoder threads (keeper: up to half the cores; desktop: half).
    pub threads: usize,
    /// Takes the backlog before any other device does (a keeper; a desktop set to index while
    /// plugged in). Without any such device indexing, every indexing device shares it
    /// (`share_candidates`).
    pub always_on: bool,
    /// Photos per minute to announce instead of the measured rate (tests).
    pub rate_override: Option<u32>,
    /// Announce a changed rate at most this often.
    pub status_every: Duration,
    /// Compact shards (an always-on indexer only) at most this often (S1-15).
    pub compact_every: Duration,
    /// Once a pass found nothing to do, look again after this long (or on a relevant library
    /// change) instead of every `tick`: what becomes due by time alone (another device's photos
    /// past `grace`, a buffer past `shard_after`) does not need a 30 s poll.
    pub idle_tick: Duration,
    /// How long the gate stays closed (the computer in use, on battery) before the indexer lets
    /// go of its models; a gate that closes for a moment keeps them.
    pub release_closed_after: Duration,
}

impl Default for IndexerConfig {
    fn default() -> Self {
        Self {
            tick: Duration::from_secs(30),
            batch: 16,
            shard_size: 256,
            shard_after: Duration::from_secs(600),
            grace: Duration::from_secs(48 * 3600),
            threads: 1,
            always_on: false,
            rate_override: None,
            status_every: Duration::from_secs(600),
            compact_every: Duration::from_secs(3600),
            idle_tick: Duration::from_secs(600),
            release_closed_after: Duration::from_secs(120),
        }
    }
}

/// How far indexing has come on this device (S1-16).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IndexProgress {
    pub model: Option<ModelId>,
    /// Photos with a picture embedding (from any device), of `total`.
    pub indexed: usize,
    pub total: usize,
    /// Photos this device is to do now.
    pub mine_left: usize,
    /// Results waiting for the next shard.
    pub buffered: usize,
    pub photos_per_min: u32,
    pub running: bool,
    pub paused: bool,
    /// Why it is not indexing (gate closed), if so.
    pub waiting: Option<String>,
    /// What this device is doing now: "pictures", "text", "faces", "grouping", "compacting", or
    /// "" when idle (S2-04 follow-up: the Settings screen says it).
    pub stage: &'static str,
    /// The last pass found nothing left for this device to do: pictures, text and faces (S2-04).
    /// False until a pass has run, and while the gate is closed or indexing is paused.
    pub caught_up: bool,
    /// Photos this device tried and could not read since it started (a broken file, a format
    /// the models cannot open), by kind. They are not tried again until the app restarts, so
    /// they never count as waiting.
    pub skipped_pictures: usize,
    pub skipped_text: usize,
    pub skipped_faces: usize,
}

#[derive(Default)]
pub(crate) struct IndexerState {
    running: AtomicBool,
    /// Bumped by every start and stop: a loop (and its change watcher) from an older start ends.
    generation: std::sync::atomic::AtomicU64,
    paused: AtomicBool,
    wake: Notify,
    buffer: Mutex<Buffer>,
    progress: Mutex<IndexProgress>,
    /// Photos this run could not read for a kind of work (0 pictures, 1 text, 2 faces), so a
    /// photo that cannot be decoded is not tried on every pass and does not keep a phone awake.
    /// Forgotten on restart.
    failed: Mutex<HashSet<(u8, PhotoId)>>,
    /// This device's text reader (S1-14), if it has one.
    ocr: Mutex<Option<Arc<dyn Ocr>>>,
    /// Read text waiting for the next shard.
    ocr_rows: Mutex<ReadText>,
    /// Bumped by structural library changes (photos, holdings, settings), invalidating the
    /// cached face work queue.
    work_generation: AtomicU64,
    /// Cached face work so the whole library is not rescanned for every 16-photo batch.
    face_queue: Mutex<Option<FaceQueue>>,
    /// This device's face models (S1-17), if it has them.
    faces: Mutex<Option<FaceModels>>,
    /// Faces found, waiting for the next shard.
    face_rows: Mutex<FoundFaces>,
}

/// Photos this device should look for faces in, scanned once and consumed in batches.
struct FaceQueue {
    model: ModelId,
    generation: u64,
    built: Instant,
    pending: VecDeque<(PhotoId, Vec<Blake3Hash>)>,
}

/// Refresh the face queue every 10 minutes even without library changes, so photos that became
/// due after the 48-hour grace are picked up.
const FACE_QUEUE_TTL: Duration = Duration::from_secs(600);

/// Feedback controller for the face batch size: grows while larger batches measurably improve
/// throughput, backs off when they stop helping (contention, memory, pause latency).
/// AIMD with hysteresis, evaluated after a few batches at the current size.
#[derive(Debug, Clone)]
pub(crate) struct AdaptiveBatch {
    size: usize,
    min: usize,
    max: usize,
    /// EWMA of photos/sec at the current size.
    rate: Option<f64>,
    samples: u32,
}

impl AdaptiveBatch {
    pub(crate) fn new(min: usize, max: usize) -> Self {
        let min = min.max(1);
        Self { size: min, min, max: max.max(min), rate: None, samples: 0 }
    }

    pub(crate) fn size(&self) -> usize {
        self.size
    }

    /// Feed one batch's throughput; returns the new size when it changed.
    pub(crate) fn record(&mut self, done: usize, elapsed: Duration) -> Option<usize> {
        if done == 0 || elapsed.is_zero() {
            return None;
        }
        let observed = done as f64 / elapsed.as_secs_f64().max(1e-3);
        let before = self.rate.unwrap_or(observed);
        // Heavy smoothing and hysteresis: photos vary a lot in face count, so react to a
        // sustained trend rather than chasing the mix of one batch.
        let ewma = before * 0.7 + observed * 0.3;
        self.rate = Some(ewma);
        self.samples += 1;
        if self.samples < 4 && observed > before * 0.75 {
            return None;
        }
        let next = if ewma > before * 1.04 && self.size < self.max {
            (self.size * 3 / 2).clamp(self.min + 1, self.max)
        } else if ewma < before * 0.90 && self.size > self.min {
            (self.size * 2 / 3).max(self.min)
        } else {
            return None;
        };
        if next == self.size {
            return None;
        }
        self.size = next;
        // Keep the EWMA across size changes: a sustained slowdown must keep backing off rather
        // than forget that throughput was higher at the previous size.
        self.samples = 0;
        Some(next)
    }
}

#[cfg(test)]
mod adaptive_batch_tests {
    use super::AdaptiveBatch;
    use std::time::Duration;

    #[test]
    fn grows_while_throughput_improves_and_stops_at_max() {
        let mut b = AdaptiveBatch::new(8, 64);
        let mut grew = 0;
        // Each batch is faster than the last: the controller should keep climbing.
        for i in 1..=40 {
            let seconds = 1.0 / (1.0 + i as f64 * 0.15);
            if b.record(10, Duration::from_secs_f64(seconds)).is_some() {
                grew += 1;
            }
        }
        assert!(grew >= 2, "expected growth, got {grew}");
        assert!(b.size() <= 64);
        assert!(b.size() >= 48, "should climb toward max on sustained improvement");
    }

    #[test]
    fn backs_off_when_throughput_drops_and_stays_in_bounds() {
        let mut b = AdaptiveBatch::new(8, 64);
        for i in 1..=20 {
            b.record(10, Duration::from_secs_f64(1.0 / (1.0 + i as f64 * 0.2)));
        }
        assert!(b.size() > 8);
        for _ in 0..30 {
            b.record(10, Duration::from_secs(2));
        }
        assert!(b.size() >= 8 && b.size() <= 64);
        // Further slow batches cannot go below min.
        for _ in 0..30 {
            b.record(10, Duration::from_secs(5));
        }
        assert_eq!(b.size(), 8);
    }

    #[test]
    fn ignores_zero_or_empty_batches() {
        let mut b = AdaptiveBatch::new(4, 32);
        assert_eq!(b.record(0, Duration::from_secs(1)), None);
        assert_eq!(b.record(10, Duration::ZERO), None);
        assert_eq!(b.size(), 4);
    }
}

/// The face detector and embedder, and the id their results are recorded under.
#[derive(Clone)]
pub struct FaceModels {
    pub detector: Arc<dyn FaceDetector>,
    pub embedder: Arc<dyn FaceEmbedder>,
    pub model: ModelId,
}

/// Whether a library change can give the indexer something to do: photos, shards and indexer
/// statuses, settings (people on or off), and blobs arriving here. Albums, people, sync progress
/// and other devices' holdings cannot.
fn wakes_indexer(change: &shoebox_core::store::Change, me: &EndpointId) -> bool {
    use shoebox_core::store::Change;
    match change {
        Change::PhotoUpserted(_)
        | Change::PhotoDeleted(_)
        | Change::MotionChanged(_)
        | Change::IndexChanged
        | Change::SettingChanged(_) => true,
        Change::HoldingsChanged { device } => device == me,
        Change::AlbumChanged(_)
        | Change::DeviceListChanged
        | Change::PeopleChanged
        | Change::RemoteSyncProgress { .. } => false,
    }
}

/// How often the grouping device looks at whether faces should be grouped again.
const REGROUP_EVERY: Duration = Duration::from_secs(600);

/// Library setting: people (faces) on or off for the whole library; one byte, 0 = off. Absent
/// = on (S1-17).
pub const PEOPLE_SETTING: &str = "search.people";

/// Read text waiting for a shard, and since when.
type ReadText = (Vec<(PhotoId, String)>, Option<Instant>);
/// Faces found per photo waiting for a shard, and since when.
type FoundFaces = (Vec<(PhotoId, Vec<Face>)>, Option<Instant>);
/// A photo's picture embedding and labels.
type Encoded = (PhotoId, Vec<f32>, Vec<(u16, u8)>);

/// Outcome of one face batch, so the indexer can adapt its size.
#[derive(Default)]
struct FaceBatchReport {
    attempted: usize,
    succeeded: usize,
    elapsed: Duration,
}

#[derive(Default)]
struct Buffer {
    model: Option<ModelId>,
    dims: u16,
    /// Labels are made (a `text` shard goes out with the vectors).
    labelled: bool,
    rows: Vec<Encoded>,
    since: Option<Instant>,
}

impl<L: LibraryStore> LibraryNode<L> {
    /// Start indexing with `encoder` while `gate` allows (idempotent).
    pub fn start_indexer(
        &self,
        cfg: IndexerConfig,
        encoder: Arc<dyn ImageEncoder>,
        gate: Arc<dyn IndexGate>,
    ) {
        if self.node().config().role == Role::Viewer {
            info!("a viewer does not index (it cannot publish shards)");
            return;
        }
        if self.inner.indexer.running.swap(true, Ordering::SeqCst) {
            return;
        }
        let generation = self.inner.indexer.generation.fetch_add(1, Ordering::SeqCst) + 1;
        self.inner.indexer.progress.lock().unwrap().running = true;
        let weak = Arc::downgrade(&self.inner);
        tokio::spawn(index_loop(weak, cfg, encoder, gate, generation));
        let weak = Arc::downgrade(&self.inner);
        let mut changes = self.inner.store.subscribe();
        let me = self.device();
        tokio::spawn(async move {
            while let Some(change) = futures::StreamExt::next(&mut changes).await {
                let Some(inner) = weak.upgrade() else { break };
                if inner.indexer.generation.load(Ordering::SeqCst) != generation {
                    break;
                }
                if wakes_indexer(&change, &me) {
                    // Shards arriving or leaving do not change the face work queue; structural
                    // changes (photos, holdings, settings) do.
                    if !matches!(change, shoebox_core::store::Change::IndexChanged) {
                        inner.indexer.work_generation.fetch_add(1, Ordering::Relaxed);
                    }
                    inner.indexer.wake.notify_one();
                }
            }
        });
    }

    /// End the indexer and drop its models: the image encoder, the text reader and the face
    /// models. For a device that indexes in bounded runs (the Android job), which loads them again
    /// for the next run, so nothing stays in memory in between. Waiting results stay buffered for
    /// [`LibraryNode::flush_index`]; [`LibraryNode::start_indexer`] starts it again.
    pub fn stop_indexer(&self) {
        let st = &self.inner.indexer;
        st.generation.fetch_add(1, Ordering::SeqCst);
        st.running.store(false, Ordering::SeqCst);
        st.progress.lock().unwrap().running = false;
        st.ocr.lock().unwrap().take();
        st.faces.lock().unwrap().take();
        st.wake.notify_one();
    }

    /// Whether [`LibraryNode::start_indexer`] has started the indexer (paused or not).
    pub fn indexer_running(&self) -> bool {
        self.inner.indexer.running.load(Ordering::SeqCst)
    }

    /// Find and describe faces with these models (S1-17), as part of indexing, while the
    /// library's people setting is on.
    pub fn set_faces(&self, models: FaceModels) {
        self.set_face_model(models.model);
        *self.inner.indexer.faces.lock().unwrap() = Some(models);
        self.inner.indexer.wake.notify_one();
    }

    /// Whether the library has people (faces) turned on.
    pub async fn people_on(&self) -> Result<bool> {
        Ok(self
            .store()
            .setting(PEOPLE_SETTING)
            .await?
            .is_none_or(|v| v.first() != Some(&0)))
    }

    /// Turn people on or off for the whole library (every device follows).
    pub async fn set_people(&self, on: bool) -> Result<()> {
        self.store()
            .put_setting(PEOPLE_SETTING, vec![u8::from(on)])
            .await?;
        Ok(())
    }

    /// Read the text in likely photos with `engine` (S1-14), as part of indexing.
    pub fn set_ocr(&self, engine: Arc<dyn Ocr>) {
        *self.inner.indexer.ocr.lock().unwrap() = Some(engine);
        self.inner.indexer.wake.notify_one();
    }

    /// Stop indexing on this device. Its status then says 0 photos a minute, so the others take
    /// over its share of the backlog (S1-16).
    pub fn pause_indexer(&self) {
        self.inner.indexer.paused.store(true, Ordering::SeqCst);
        self.inner.indexer.progress.lock().unwrap().paused = true;
        self.inner.indexer.wake.notify_one();
    }

    pub fn resume_indexer(&self) {
        self.inner.indexer.paused.store(false, Ordering::SeqCst);
        self.inner.indexer.progress.lock().unwrap().paused = false;
        self.inner.indexer.wake.notify_one();
    }

    pub fn indexer_paused(&self) -> bool {
        self.inner.indexer.paused.load(Ordering::SeqCst)
    }

    pub fn index_progress(&self) -> IndexProgress {
        let mut p = self.inner.indexer.progress.lock().unwrap().clone();
        let failed = self.inner.indexer.failed.lock().unwrap();
        let count = |kind: u8| failed.iter().filter(|(k, _)| *k == kind).count();
        (p.skipped_pictures, p.skipped_text, p.skipped_faces) = (count(0), count(1), count(2));
        p
    }

    /// Publish whatever results are waiting as shards now (tests, shutdown).
    pub async fn flush_index(&self) -> Result<usize> {
        let (found, face_model) = {
            let mut f = self.inner.indexer.face_rows.lock().unwrap();
            f.1 = None;
            let model = self
                .inner
                .indexer
                .faces
                .lock()
                .unwrap()
                .as_ref()
                .map(|m| m.model);
            (std::mem::take(&mut f.0), model)
        };
        if let (false, Some(model)) = (found.is_empty(), face_model) {
            info!("flushing {} face rows", found.len());
            let ids = found.iter().map(|(id, _)| *id).collect();
            let dims = found
                .iter()
                .flat_map(|(_, f)| f.first())
                .map(|f| f.embedding.v.len() as u16)
                .next()
                .unwrap_or(512);
            let rows = Rows::Faces(found.into_iter().map(|(_, f)| f).collect());
            let shard = Shard::build(model, dims, vec![], rows, ids)?;
            self.publish_shard(&shard).await?;
        }
        let read = {
            let mut o = self.inner.indexer.ocr_rows.lock().unwrap();
            o.1 = None;
            std::mem::take(&mut o.0)
        };
        if !read.is_empty() {
            let ids = read.iter().map(|(id, _)| *id).collect();
            let rows = read
                .into_iter()
                .map(|(_, ocr)| TextRow {
                    labels: vec![],
                    ocr,
                })
                .collect();
            let shard = Shard::build(OCR_ENGINE, OCR_MARK, vec![], Rows::Text(rows), ids)?;
            self.publish_shard(&shard).await?;
        }
        let rows = {
            let mut b = self.inner.indexer.buffer.lock().unwrap();
            b.since = None;
            (b.model, b.dims, b.labelled, std::mem::take(&mut b.rows))
        };
        let (Some(model), dims, labelled, rows) = rows else {
            return Ok(0);
        };
        if rows.is_empty() {
            return Ok(0);
        }
        let n = rows.len();
        let ids: Vec<PhotoId> = rows.iter().map(|(id, _, _)| *id).collect();
        let vec8 = Rows::Vec8(rows.iter().map(|(_, v, _)| Vec8::quantize(v)).collect());
        let vec1 = Rows::Vec1(rows.iter().map(|(_, v, _)| sign_bits(v)).collect());
        let mut out = vec![(vec8, dims), (vec1, dims)];
        if labelled {
            // For text shards `dims` carries the label list's version.
            let text = rows
                .iter()
                .map(|(_, _, l)| TextRow {
                    labels: l.clone(),
                    ocr: String::new(),
                })
                .collect();
            out.push((Rows::Text(text), LABELS_VERSION));
        }
        for (r, d) in out {
            let shard = Shard::build(model, d, vec![], r, ids.clone())?;
            self.publish_shard(&shard).await?;
        }
        self.inner.indexer.progress.lock().unwrap().buffered = 0;
        debug!("published index shards for {n} photos");
        Ok(n)
    }

    /// Photos this device should index now, own imports first, then newest first; and how many
    /// photos already have a result.
    async fn index_work(
        &self,
        model: ModelId,
        cfg: &IndexerConfig,
        since_ms: u64,
    ) -> Result<(Vec<PhotoRecord>, usize, usize)> {
        let photos = self
            .store()
            .photos_by_time(TimeRange::ALL, Page::all())
            .await?;
        let mut done: HashSet<PhotoId> = HashSet::new();
        for ids in self.live_shard_ids_of(model, ShardKind::Vec8).await? {
            done.extend(ids.iter().copied());
        }
        done.extend(
            self.inner
                .indexer
                .buffer
                .lock()
                .unwrap()
                .rows
                .iter()
                .map(|(id, _, _)| *id),
        );
        let statuses = self.store().indexer_statuses().await?;
        let candidates = share_candidates(&statuses, |s| {
            s.models.contains(&model) && s.kinds.contains(&ShardKind::Vec8)
        });
        let me = self.device();
        let now = self.inner.clock.now_ms();
        let grace = cfg.grace.as_millis() as u64;
        let total = photos.len();
        let indexed = photos.iter().filter(|p| done.contains(&p.id)).count();
        let mut own = vec![];
        let mut share = vec![];
        for p in photos {
            if done.contains(&p.id)
                || p.thumb.hash == p.original.hash
                || self
                    .inner
                    .indexer
                    .failed
                    .lock()
                    .unwrap()
                    .contains(&(0, p.id))
            {
                continue; // indexed, or a video still without its poster frame (A-104), or unreadable
            }
            let imported_ms = p.favorite.hlc.physical_ms.min(p.deleted_at.hlc.physical_ms);
            let due = now.saturating_sub(imported_ms.max(since_ms)) >= grace;
            if p.imported_by == me {
                own.push(p);
            } else if due || index_owner(&p.id, ShardKind::Vec8, &candidates) == Some(me) {
                share.push(p);
            }
        }
        own.extend(share);
        let mut work = vec![];
        for p in own {
            if self.node().blobs().has(&p.thumb.hash).await? {
                work.push(p);
            }
        }
        Ok((work, indexed, total))
    }

    async fn publish_indexer_status(
        &self,
        model: ModelId,
        cfg: &IndexerConfig,
        rate: u32,
        labelled: bool,
    ) {
        let mut kinds = vec![ShardKind::Vec8, ShardKind::Vec1];
        let mut models = vec![model];
        let reads = self.inner.indexer.ocr.lock().unwrap().is_some();
        if labelled || reads {
            kinds.push(ShardKind::Text);
        }
        if reads {
            models.push(OCR_ENGINE);
        }
        if let Some(f) = self.inner.indexer.faces.lock().unwrap().as_ref() {
            models.push(f.model);
            kinds.push(ShardKind::Faces);
        }
        let status = IndexerStatus {
            device: self.device(),
            models,
            kinds,
            photos_per_min: cfg.rate_override.unwrap_or(rate),
            always_on: cfg.always_on,
            hlc: shoebox_core::hlc::Hlc::GENESIS,
        };
        if let Err(e) = self.store().put_indexer_status(status).await {
            warn!("could not publish the indexer status: {e}");
        }
    }

    /// Photos this device should read text in now (S1-14): labelled as likely to hold text (or
    /// screenshots), not read by anyone yet, and held here as an original or preview. Returns
    /// each photo with the blobs to read, best first ([`Self::index_sources`]).
    async fn ocr_work(
        &self,
        cfg: &IndexerConfig,
        since_ms: u64,
    ) -> Result<Vec<(PhotoId, Vec<Blake3Hash>)>> {
        let view = self.shard_view().await?;
        let labels = self.labels();
        let mut labelled: HashMap<PhotoId, Vec<(u16, u8)>> = HashMap::new();
        let mut read: HashSet<PhotoId> = HashSet::new();
        for h in &view.live {
            let r = &view.records[h];
            if r.kind != ShardKind::Text {
                continue;
            }
            let Some(s) = self.load_shard(r).await? else {
                continue;
            };
            let Rows::Text(rows) = &s.rows else { continue };
            if s.dims == OCR_MARK && r.model == OCR_ENGINE {
                read.extend(s.ids.iter().copied());
            } else if s.dims == LABELS_VERSION {
                for (id, row) in s.ids.iter().zip(rows) {
                    labelled
                        .entry(*id)
                        .or_default()
                        .extend(row.labels.iter().copied());
                }
            }
        }
        read.extend(
            self.inner
                .indexer
                .ocr_rows
                .lock()
                .unwrap()
                .0
                .iter()
                .map(|(id, _)| *id),
        );
        let statuses = self.store().indexer_statuses().await?;
        let candidates = share_candidates(&statuses, |s| s.models.contains(&OCR_ENGINE));
        let now = self.inner.clock.now_ms();
        let grace = cfg.grace.as_millis() as u64;
        let mut out = vec![];
        for p in self
            .store()
            .photos_by_time(TimeRange::ALL, Page::all())
            .await?
        {
            if read.contains(&p.id)
                || self
                    .inner
                    .indexer
                    .failed
                    .lock()
                    .unwrap()
                    .contains(&(1, p.id))
            {
                continue;
            }
            let screenshot = shoebox_search::facts::PhotoFacts::of(&p).is_screenshot();
            let photo_labels = labelled.get(&p.id).map(Vec::as_slice).unwrap_or(&[]);
            if !wants_text(&labels, photo_labels, screenshot) {
                continue;
            }
            let imported_ms = p.favorite.hlc.physical_ms.min(p.deleted_at.hlc.physical_ms);
            let due = now.saturating_sub(imported_ms.max(since_ms)) >= grace;
            let sources = self.index_sources(&p).await?;
            if self.takes_index_work(&p, &sources, ShardKind::Text, &candidates, due) {
                out.push((p.id, sources));
            }
        }
        Ok(out)
    }

    /// Read text in up to `batch` photos, running the reads in parallel across
    /// `cfg.threads` (as `find_some_faces` does); true if there was any to read.
    async fn read_some_text(
        &self,
        cfg: &IndexerConfig,
        since_ms: u64,
        engine: Arc<dyn Ocr>,
    ) -> Result<bool> {
        let work = self.ocr_work(cfg, since_ms).await?;
        if work.is_empty() {
            return Ok(false);
        }
        // One permit per photo: bounds in-flight memory regardless of batch size.
        let sem = Arc::new(tokio::sync::Semaphore::new(cfg.threads.max(1)));
        let mut jobs = Vec::with_capacity(work.len().min(cfg.batch.max(1)));
        for (id, sources) in work.into_iter().take(cfg.batch.max(1)) {
            let permit = sem.clone().acquire_owned().await.expect("semaphore open");
            let bytes = self.source_bytes(&sources).await?;
            let e = engine.clone();
            jobs.push(tokio::task::spawn_blocking(move || {
                let _permit = permit;
                // The text is never logged (diagnostics must not hold what is in people's photos).
                let mut last = anyhow::anyhow!("no picture held here");
                for b in &bytes {
                    match e.read_text(b).map_err(|e| anyhow::anyhow!("{e}")) {
                        Ok(text) => return (id, Ok(text)),
                        Err(err) => last = err,
                    }
                }
                (id, Err(last))
            }));
        }
        for job in jobs {
            let (id, read) = job.await?;
            match read {
                Ok(text) => {
                    let mut o = self.inner.indexer.ocr_rows.lock().unwrap();
                    o.1.get_or_insert_with(Instant::now);
                    o.0.push((id, text));
                }
                Err(e) => {
                    debug!("could not read text in {id}: {e}");
                    self.inner.indexer.failed.lock().unwrap().insert((1, id));
                }
            }
        }
        Ok(true)
    }

    /// Photos this device should look for faces in now (S1-17): not done by anyone yet, held
    /// here as an original or preview. Returns each photo with the blobs to read, best first
    /// ([`Self::index_sources`]).
    async fn face_work(
        &self,
        model: ModelId,
        cfg: &IndexerConfig,
        since_ms: u64,
    ) -> Result<Vec<(PhotoId, Vec<Blake3Hash>)>> {
        let mut done: HashSet<PhotoId> = HashSet::new();
        for ids in self.live_shard_ids_of(model, ShardKind::Faces).await? {
            done.extend(ids.iter().copied());
        }
        done.extend(
            self.inner
                .indexer
                .face_rows
                .lock()
                .unwrap()
                .0
                .iter()
                .map(|(id, _)| *id),
        );
        let statuses = self.store().indexer_statuses().await?;
        let candidates = share_candidates(&statuses, |s| s.models.contains(&model));
        let now = self.inner.clock.now_ms();
        let grace = cfg.grace.as_millis() as u64;
        let mut out = vec![];
        for p in self
            .store()
            .photos_by_time(TimeRange::ALL, Page::all())
            .await?
        {
            if done.contains(&p.id)
                || p.original.mime.starts_with("video/")
                || self
                    .inner
                    .indexer
                    .failed
                    .lock()
                    .unwrap()
                    .contains(&(2, p.id))
            {
                continue;
            }
            let imported_ms = p.favorite.hlc.physical_ms.min(p.deleted_at.hlc.physical_ms);
            let due = now.saturating_sub(imported_ms.max(since_ms)) >= grace;
            let sources = self.index_sources(&p).await?;
            if self.takes_index_work(&p, &sources, ShardKind::Faces, &candidates, due) {
                out.push((p.id, sources));
            }
        }
        Ok(out)
    }

    /// Take up to `n` photos from the cached face work queue, rebuilding it only when it runs
    /// dry, the face model changes, the library changes structurally, or the TTL passes.
    async fn take_face_work(
        &self,
        cfg: &IndexerConfig,
        since_ms: u64,
        model: ModelId,
        n: usize,
    ) -> Result<Vec<(PhotoId, Vec<Blake3Hash>)>> {
        let st = &self.inner.indexer;
        let generation = st.work_generation.load(Ordering::Relaxed);
        let fresh = st.face_queue.lock().unwrap().as_ref().is_some_and(|q| {
            q.model == model
                && q.generation == generation
                && q.built.elapsed() < FACE_QUEUE_TTL
                && !q.pending.is_empty()
        });
        if !fresh {
            let work = self.face_work(model, cfg, since_ms).await?;
            info!("face_work: {} photos queued", work.len());
            *st.face_queue.lock().unwrap() = Some(FaceQueue {
                model,
                generation,
                built: Instant::now(),
                pending: work.into(),
            });
        }
        let mut q = st.face_queue.lock().unwrap();
        let pending = &mut q.as_mut().expect("face queue").pending;
        Ok(pending.drain(..pending.len().min(n)).collect())
    }

    /// Find faces in up to `batch` photos, running the decode + models in parallel across
    /// `cfg.threads`. Returns how much work was done so the caller can adapt the batch size.
    async fn find_some_faces(
        &self,
        cfg: &IndexerConfig,
        since_ms: u64,
        models: FaceModels,
        batch: usize,
    ) -> Result<FaceBatchReport> {
        let started = Instant::now();
        if !self.people_on().await? {
            return Ok(FaceBatchReport::default());
        }
        let work = self
            .take_face_work(cfg, since_ms, models.model, batch.max(1))
            .await?;
        let attempted = work.len();
        if attempted == 0 {
            return Ok(FaceBatchReport::default());
        }
        // One permit per decoded image: bounds in-flight memory regardless of batch size.
        let sem = Arc::new(tokio::sync::Semaphore::new(cfg.threads.max(1)));
        let mut jobs = Vec::with_capacity(attempted);
        for (id, sources) in work {
            let permit = sem.clone().acquire_owned().await.expect("semaphore open");
            let sources_bytes = self.source_bytes(&sources).await?;
            let det = models.detector.clone();
            let emb = models.embedder.clone();
            jobs.push(tokio::task::spawn_blocking(move || {
                let _permit = permit;
                let mut last = anyhow::anyhow!("no picture held here");
                for bytes in &sources_bytes {
                    match shoebox_media::decode_upright(bytes, shoebox_media::INDEX_LONG_EDGE) {
                        Ok(img) => {
                            let rgb = img.to_rgb8();
                            let image = Rgb {
                                width: rgb.width(),
                                height: rgb.height(),
                                data: rgb.into_raw(),
                            };
                            return (id, describe_faces(&image, &*det, &*emb));
                        }
                        Err(e) => {
                            debug!("read_first: {e:#}");
                            last = e.into();
                        }
                    }
                }
                (id, Err(last))
            }));
        }
        let mut succeeded = 0;
        for job in jobs {
            let (id, found) = job.await?;
            match found {
                Ok(faces) => {
                    succeeded += 1;
                    let mut f = self.inner.indexer.face_rows.lock().unwrap();
                    f.1.get_or_insert_with(Instant::now);
                    f.0.push((id, faces));
                }
                Err(e) => {
                    debug!("face error in {id}: {e:#}");
                    self.inner.indexer.failed.lock().unwrap().insert((2, id));
                }
            }
        }
        Ok(FaceBatchReport { attempted, succeeded, elapsed: started.elapsed() })
    }

    /// The blobs this device holds that faces and text can be read from, best first: the
    /// original (full detail, brought down to 2048 px), then the preview (1280 px, or 2048 px for
    /// one made before previews were AVIF), which misses small faces and small print.
    async fn index_sources(&self, p: &PhotoRecord) -> Result<Vec<Blake3Hash>> {
        let blobs = self.node().blobs();
        let mut out = vec![];
        for blob in [p.original.hash, p.preview.hash] {
            if !out.contains(&blob) && blobs.kept(&blob).await? {
                out.push(blob);
            }
        }
        Ok(out)
    }

    /// Whether this device reads faces or text in `p` now. The importer does, from the original
    /// it imported. Another device does when the work is shared to it and it holds the original
    /// too, or, with only a preview, once the grace period is over and nobody did it better.
    fn takes_index_work(
        &self,
        p: &PhotoRecord,
        sources: &[Blake3Hash],
        kind: ShardKind,
        candidates: &[IndexCandidate],
        due: bool,
    ) -> bool {
        if sources.is_empty() {
            return false;
        }
        let me = self.device();
        let has_original = sources[0] == p.original.hash;
        p.imported_by == me
            || due
            || (has_original && index_owner(&p.id, kind, candidates) == Some(me))
    }

    /// Run `read` on the first of `sources` it succeeds on (an original this build cannot decode,
    /// such as an AVIF on a keeper without an AV1 decoder, falls back to the preview).
    async fn read_first<T: Send + 'static>(
        &self,
        sources: &[Blake3Hash],
        read: impl Fn(&[u8]) -> Result<T> + Clone + Send + 'static,
    ) -> Result<Result<T>> {
        let mut last = anyhow::anyhow!("no picture held here");
        for blob in sources {
            let bytes = self.node().blobs().get(blob).await?;
            let r = read.clone();
            match tokio::task::spawn_blocking(move || r(&bytes)).await? {
                Ok(v) => return Ok(Ok(v)),
                Err(e) => { info!("read_first {blob}: {e:#}"); last = e; }
            }
        }
        Ok(Err(last))
    }

    /// Fetch the blobs to try for a photo, best first; the blocking worker decodes the first one
    /// it can (an original this build cannot decode falls back to the preview).
    async fn source_bytes(&self, sources: &[Blake3Hash]) -> Result<Vec<bytes::Bytes>> {
        let mut out = Vec::with_capacity(sources.len());
        for blob in sources {
            out.push(self.node().blobs().get(blob).await?);
        }
        Ok(out)
    }

    /// When this device first started indexing (the 48-hour grace counts from it at the earliest,
    /// so a device joining an old library does not take over everyone's share at once).
    fn indexer_since(&self) -> u64 {
        let path = self
            .node()
            .config()
            .data_dir
            .join("search")
            .join("indexer-since");
        if let Some(ms) = std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| s.trim().parse().ok())
        {
            return ms;
        }
        let now = self.inner.clock.now_ms();
        let _ = std::fs::create_dir_all(path.parent().expect("parent"));
        let _ = std::fs::write(&path, now.to_string());
        now
    }
}

/// The faces in a photo's decoded upright image, as stored in a faces shard.
fn describe_faces(
    image: &Rgb,
    det: &dyn FaceDetector,
    emb: &dyn FaceEmbedder,
) -> Result<Vec<Face>> {
    let (w, h) = (image.width as f32, image.height as f32);
    let norm = |v: f32, of: f32| ((v / of).clamp(0.0, 1.0) * 65_535.0).round() as u16;
    let mut out = vec![];
    for d in det.detect(image)? {
        let (bw, bh) = (d.bbox[2] - d.bbox[0], d.bbox[3] - d.bbox[1]);
        if bw.min(bh) < MIN_FACE_PX {
            continue;
        }
        let v = emb.embed(image, &d.landmarks)?;
        let mut landmarks = [0u16; 10];
        for (i, l) in d.landmarks.iter().enumerate() {
            landmarks[2 * i] = norm(l[0], w);
            landmarks[2 * i + 1] = norm(l[1], h);
        }
        out.push(Face {
            bbox: [
                norm(d.bbox[0], w),
                norm(d.bbox[1], h),
                norm(d.bbox[2], w),
                norm(d.bbox[3], h),
            ],
            landmarks,
            quality: (d.score.clamp(0.0, 1.0) * 255.0).round() as u8,
            embedding: Vec8::quantize(&v),
        });
    }
    Ok(out)
}

fn decode_thumb(bytes: &[u8]) -> Result<Rgb> {
    let img = image::load_from_memory(bytes).context("decoding a thumbnail")?;
    let rgb = img.to_rgb8();
    Ok(Rgb {
        width: rgb.width(),
        height: rgb.height(),
        data: rgb.into_raw(),
    })
}

async fn index_loop<L: LibraryStore>(
    weak: Weak<crate::library_node::Inner<L>>,
    cfg: IndexerConfig,
    encoder: Arc<dyn ImageEncoder>,
    gate: Arc<dyn IndexGate>,
    generation: u64,
) {
    let model = encoder.model();
    let dims = encoder.dims() as u16;
    let threads = Arc::new(tokio::sync::Semaphore::new(cfg.threads.max(1)));
    let mut announced: Option<(u32, Instant)> = None;
    let mut announced_reads = 0u8;
    let mut announced_paused = false;
    let mut regrouped: Option<Instant> = None;
    let mut face_batch = AdaptiveBatch::new(
        cfg.batch.max(1),
        (cfg.threads.max(1) * 32).clamp(32, 256),
    );
    // The first round waits a full interval: at start other devices' shards are still arriving.
    let mut compacted: Option<Instant> = Some(Instant::now());
    let mut rate: u32 = cfg.rate_override.unwrap_or(30);
    // The models were let go since they were last used (they load again on the next use).
    let mut released = false;
    // Since when the gate has been closed (the computer in use, on battery…).
    let mut closed_since: Option<Instant> = None;
    // Labels only when the list's vectors were made with this encoder's model.
    let (labels, since) = {
        let Some(inner) = weak.upgrade() else { return };
        let ln = LibraryNode { inner };
        let labels: Option<Arc<Labels>> = Some(ln.labels()).filter(|l| l.model() == Some(model));
        (labels, ln.indexer_since())
    };
    loop {
        let Some(inner) = weak.upgrade() else { break };
        if inner.indexer.generation.load(Ordering::SeqCst) != generation {
            debug!("indexer stopped");
            break;
        }
        let ln = LibraryNode { inner };
        let st = &ln.inner.indexer;
        {
            let mut b = st.buffer.lock().unwrap();
            b.model = Some(model);
            b.dims = dims;
            b.labelled = labels.is_some();
        }
        // Announce on start, when a text reader was added, and when the measured rate moved by
        // a fifth (at most every 10 min).
        let reads =
            st.ocr.lock().unwrap().is_some() as u8 + 2 * st.faces.lock().unwrap().is_some() as u8;
        let paused = ln.indexer_paused();
        let stale = announced_reads != reads
            || announced_paused != paused
            || announced.is_none_or(|(r, at)| {
                at.elapsed() >= cfg.status_every && (r.abs_diff(rate) * 5 > r.max(1))
            });
        if stale {
            let shown = if paused { 0 } else { rate };
            let mut c = cfg.clone();
            if paused {
                c.rate_override = Some(0);
            }
            ln.publish_indexer_status(model, &c, shown, labels.is_some())
                .await;
            announced = Some((rate, Instant::now()));
            announced_reads = reads;
            announced_paused = paused;
        }
        let old = st
            .buffer
            .lock()
            .unwrap()
            .since
            .is_some_and(|t| t.elapsed() >= cfg.shard_after)
            || st
                .ocr_rows
                .lock()
                .unwrap()
                .1
                .is_some_and(|t| t.elapsed() >= cfg.shard_after)
            || st
                .face_rows
                .lock()
                .unwrap()
                .1
                .is_some_and(|t| t.elapsed() >= cfg.shard_after);
        if old {
            if let Err(e) = ln.flush_index().await {
                warn!("could not publish index shards: {e:#}");
            }
        }
        let open = gate.may_index();
        st.progress.lock().unwrap().waiting = (!open).then(|| "waiting for power and idle".into());
        // Whether this pass found anything to do (S2-04: `caught_up`).
        let mut busy = false;
        let set_stage = |stage: &'static str| st.progress.lock().unwrap().stage = stage;
        if !ln.indexer_paused() && open {
            match ln.index_work(model, &cfg, since).await {
                Ok((work, indexed, total)) => {
                    {
                        let mut p = st.progress.lock().unwrap();
                        p.model = Some(model);
                        p.indexed = indexed;
                        p.total = total;
                        p.mine_left = work.len();
                        p.photos_per_min = rate;
                    }
                    busy |= !work.is_empty();
                    if !work.is_empty() {
                        set_stage("pictures");
                    }
                    for chunk in work.chunks(cfg.batch.max(1)) {
                        if ln.indexer_paused() || !gate.may_index() {
                            break;
                        }
                        let started = Instant::now();
                        let mut jobs = vec![];
                        for p in chunk {
                            let bytes = match ln.node().blobs().get(&p.thumb.hash).await {
                                Ok(b) => b,
                                Err(_) => continue,
                            };
                            let enc = encoder.clone();
                            let labels = labels.clone();
                            let permit = threads.clone().acquire_owned().await.expect("open");
                            let id = p.id;
                            jobs.push(tokio::task::spawn_blocking(move || {
                                let _permit = permit;
                                let v = decode_thumb(&bytes)
                                    .and_then(|img| enc.encode_image(&img).map_err(Into::into))
                                    .map(|v| {
                                        let l = labels
                                            .map(|l| l.assign(&v, MIN_PROBABILITY))
                                            .unwrap_or_default();
                                        (v, l)
                                    });
                                (id, v)
                            }));
                        }
                        let mut done = 0u32;
                        for j in jobs {
                            match j.await {
                                Ok((id, Ok((v, l)))) => {
                                    let mut b = st.buffer.lock().unwrap();
                                    b.since.get_or_insert_with(Instant::now);
                                    b.rows.push((id, v, l));
                                    done += 1;
                                }
                                Ok((id, Err(e))) => {
                                    debug!("could not index {id}: {e:#}");
                                    st.failed.lock().unwrap().insert((0, id));
                                }
                                Err(e) => warn!("an encoder task failed: {e}"),
                            }
                        }
                        let secs = started.elapsed().as_secs_f64().max(1e-3);
                        if done > 0 {
                            let measured = (f64::from(done) * 60.0 / secs).round() as u32;
                            rate = ((rate * 3 + measured.max(1)) / 4).max(1);
                        }
                        let full = {
                            let b = st.buffer.lock().unwrap();
                            let mut p = st.progress.lock().unwrap();
                            p.mine_left = p.mine_left.saturating_sub(chunk.len());
                            p.indexed += done as usize;
                            p.buffered = b.rows.len();
                            p.photos_per_min = cfg.rate_override.unwrap_or(rate);
                            b.rows.len() >= cfg.shard_size
                        };
                        if full {
                            if let Err(e) = ln.flush_index().await {
                                warn!("could not publish index shards: {e:#}");
                            }
                            st.progress.lock().unwrap().buffered = 0;
                        }
                    }
                }
                Err(e) => warn!("could not plan indexing: {e:#}"),
            }
            let engine = st.ocr.lock().unwrap().clone();
            if let Some(engine) = engine {
                if !ln.indexer_paused() && gate.may_index() {
                    set_stage("text");
                    match ln.read_some_text(&cfg, since, engine).await {
                        Ok(true) => {
                            busy = true;
                            st.wake.notify_one()
                        }
                        Ok(false) => {}
                        Err(e) => warn!("could not read text in photos: {e:#}"),
                    }
                    let full = st.ocr_rows.lock().unwrap().0.len() >= cfg.shard_size;
                    if full {
                        if let Err(e) = ln.flush_index().await {
                            warn!("could not publish index shards: {e:#}");
                        }
                    }
                }
            }
            let faces = st.faces.lock().unwrap().clone();
            if let Some(faces) = faces {
                if regrouped.is_none_or(|t| t.elapsed() >= REGROUP_EVERY) {
                    regrouped = Some(Instant::now());
                    set_stage("grouping");
                    if let Err(e) = ln.regroup_people(faces.model, false).await {
                        warn!("could not group faces: {e:#}");
                    }
                }
                if !ln.indexer_paused() && gate.may_index() {
                    set_stage("faces");
                    match ln.find_some_faces(&cfg, since, faces, face_batch.size()).await {
                        Ok(report) => {
                            if report.attempted > 0 {
                                busy = true;
                                st.wake.notify_one();
                                if let Some(next) =
                                    face_batch.record(report.succeeded, report.elapsed)
                                {
                                    let pps = report.succeeded as f64
                                        / report.elapsed.as_secs_f64().max(1e-3);
                                    info!("face batch adapted to {next} ({pps:.1} photos/s)");
                                }
                            }
                        }
                        Err(e) => warn!("could not look for faces: {e:#}"),
                    }
                    debug!("face_rows now {}", st.face_rows.lock().unwrap().0.len());
                    let full = st.face_rows.lock().unwrap().0.len() >= cfg.shard_size;
                    if full {
                        if let Err(e) = ln.flush_index().await {
                            warn!("could not publish index shards: {e:#}");
                        }
                    }
                }
            }
        }
        if compacted.is_none_or(|t| t.elapsed() >= cfg.compact_every) {
            compacted = Some(Instant::now());
            set_stage("compacting");
            if let Err(e) = ln.compact_shards(false).await {
                warn!("could not compact index shards: {e:#}");
            }
        }
        {
            let mut p = st.progress.lock().unwrap();
            p.caught_up = open && !ln.indexer_paused() && !busy;
            // Nothing was worked on this pass: say so (otherwise the stage stands until the next).
            if !busy {
                p.stage = "";
            }
        }
        // Paused: only a resume (or a change) wakes it. Caught up with nothing buffered: a
        // relevant change wakes it, and a slow tick covers what becomes due by time alone. The
        // gate closed or work left: the normal tick, to look at the gate and continue.
        let buffered = !st.buffer.lock().unwrap().rows.is_empty()
            || !st.ocr_rows.lock().unwrap().0.is_empty()
            || !st.face_rows.lock().unwrap().0.is_empty();
        let tick = if ln.indexer_paused() {
            None
        } else if open && !busy && !buffered {
            Some(cfg.idle_tick.max(cfg.tick))
        } else {
            Some(cfg.tick)
        };
        // Going quiet (caught up, paused, or the gate closed for a while): free the models' memory
        // until there is work again. A gate that closes for a moment (a key pressed) keeps them.
        closed_since = if open {
            None
        } else {
            closed_since.or(Some(Instant::now()))
        };
        let quiet = tick.is_none()
            || (open && !busy)
            || closed_since.is_some_and(|t| t.elapsed() >= cfg.release_closed_after);
        if quiet && !released {
            encoder.release();
            if let Some(o) = st.ocr.lock().unwrap().as_ref() {
                o.release();
            }
            if let Some(f) = st.faces.lock().unwrap().as_ref() {
                f.detector.release();
                f.embedder.release();
            }
            debug!("indexer caught up: released its models");
        }
        released = quiet;
        let wait = {
            let inner = ln.inner.clone();
            async move {
                match tick {
                    Some(tick) => {
                        let _ = tokio::time::timeout(tick, inner.indexer.wake.notified()).await;
                    }
                    None => inner.indexer.wake.notified().await,
                }
            }
        };
        drop(ln);
        wait.await;
    }
}

/// For tests and tools: the devices that would index `photo` now.
pub fn owners_of(
    photo: &PhotoId,
    statuses: &[IndexerStatus],
    model: ModelId,
) -> Option<EndpointId> {
    let c = share_candidates(statuses, |s| s.models.contains(&model));
    index_owner(photo, ShardKind::Vec8, &c)
}
