//! Journey integration tests: one test per critical user journey.
//!
//! Each test drives real nodes and the production store through
//! `shoebox-testkit::Cluster`, then asserts the user-visible claim
//! from `docs/notes/journeys.md` — not the internal state.
//!
//! The `rig` builder mirrors `crates/shoebox-store/tests/common`:
//! node 0 creates a library, every node is certified, and the
//! device list is replicated before any test starts.

use shoebox_core::clock::Clock;
use shoebox_core::identity::{issue_admin_cert, issue_device_cert, KeyPair};
use shoebox_core::ids::{Blake3Hash, EndpointId};
use shoebox_core::merge::Lww;
use shoebox_core::model::{BlobRef, ExifSummary, PhotoRecord, Role};
use shoebox_core::store::{LibraryCapability, LibraryStore, SignedDeviceChange, StoreBackend};
use shoebox_core::{Hlc, Timestamp};
use shoebox_node::from_endpoint_addr;
use shoebox_store::HybridBackend;
use shoebox_testkit::Cluster;
use std::time::Duration;

pub type Library = shoebox_store::Library;

pub fn dev(n: u8) -> EndpointId {
    EndpointId([n; 32])
}
pub fn hash(n: u8) -> Blake3Hash {
    Blake3Hash([n; 32])
}
pub fn hlc(ms: u64, counter: u32, d: u8) -> Hlc {
    Hlc {
        physical_ms: ms,
        counter,
        device: dev(d),
    }
}
fn blob(n: u8) -> BlobRef {
    BlobRef {
        hash: hash(n),
        size: 100 + n as u64,
        mime: "image/jpeg".into(),
    }
}
pub fn photo(n: u8, taken: i64) -> PhotoRecord {
    PhotoRecord {
        id: hash(n),
        original: blob(n),
        preview: blob(n.wrapping_add(100)),
        thumb: blob(n.wrapping_add(200)),
        taken_at: Timestamp(taken),
        exif: ExifSummary::default(),
        imported_by: dev(1),
        favorite: Lww::new(false, hlc(1, 0, 1)),
        deleted_at: Lww::new(None, hlc(1, 0, 1)),
    }
}
pub fn peer_addr(c: &Cluster, i: usize) -> shoebox_core::store::PeerAddr {
    from_endpoint_addr(&c.node(i).addr())
}
pub fn core_id(c: &Cluster, i: usize) -> EndpointId {
    EndpointId(*c.node(i).id().as_bytes())
}

pub struct Rig {
    pub root: KeyPair,
    pub cap: LibraryCapability,
}

/// Node 0 creates a library; every node is certified with `roles[i]`
/// and learns the device list from node 0.
pub async fn rig(c: &Cluster, roles: &[Role]) -> (Rig, Vec<Library>) {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .try_init();
    let backends: Vec<HybridBackend> = (0..c.len())
        .map(|i| HybridBackend::for_node(c.node(i).clone(), c.clock().clone()))
        .collect();
    let root = KeyPair::generate();
    let (l0, cap) = backends[0]
        .create_library(&root.root_public())
        .await
        .unwrap();
    let at = |ms: u64| Hlc {
        physical_ms: ms,
        counter: 0,
        device: core_id(c, 0),
    };
    let t0 = c.clock().now_ms() - 100;
    l0.apply_device_change(SignedDeviceChange::Admin(issue_admin_cert(
        &root,
        cap.library,
        core_id(c, 0),
        at(t0),
        None,
    )))
    .await
    .unwrap();
    for (i, role) in roles.iter().enumerate() {
        l0.apply_device_change(SignedDeviceChange::Device(issue_device_cert(
            &root,
            cap.library,
            core_id(c, i),
            *role,
            &format!("n{i}"),
            at(t0 + 1),
            false,
        )))
        .await
        .unwrap();
    }
    let mut libs = vec![l0];
    for b in &backends[1..] {
        libs.push(b.open_library(&cap).await.unwrap());
    }
    for (i, l) in libs.iter().enumerate().skip(1) {
        l.sync_with(&peer_addr(c, 0)).await.unwrap();
        assert_eq!(
            l.device_list().await.unwrap().devices.len(),
            roles.len(),
            "node {i}"
        );
    }
    (Rig { root, cap }, libs)
}

/// Sync `from` with every other node until `check` passes or the timeout.
pub async fn sync_until<F: Fn() -> bool>(
    libs: &[Library],
    c: &Cluster,
    from: usize,
    check: F,
    timeout: Duration,
) -> bool {
    let deadline = std::time::Instant::now() + timeout;
    loop {
        for i in 0..libs.len() {
            if i != from {
                let _ = libs[from].sync_with(&peer_addr(c, i)).await;
            }
        }
        if check() {
            return true;
        }
        if std::time::Instant::now() >= deadline {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

pub async fn photo_count(l: &Library) -> usize {
    use shoebox_core::store::LibraryStore;
    l.photos_by_time(
        shoebox_core::store::TimeRange::ALL,
        shoebox_core::store::Page::all(),
    )
    .await
    .unwrap()
    .len()
}
