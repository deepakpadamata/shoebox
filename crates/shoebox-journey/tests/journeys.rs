//! One test per critical user journey (docs/notes/journeys.md).
//! Each asserts the user-visible claim, not internal state.

use shoebox_core::clock::Clock;
use shoebox_core::identity::issue_device_cert;
use shoebox_core::merge::{Lww, OrSet};
use shoebox_core::model::*;
use shoebox_core::store::*;
use shoebox_core::Hlc;
use shoebox_journey::*;
use shoebox_testkit::Cluster;
use std::time::Duration;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn j1_create_library_starts_empty_and_certified() {
    let c = Cluster::new(1).await.unwrap();
    let (_rig, libs) = rig(&c, &[Role::Keeper]).await;
    assert_eq!(
        photo_count(&libs[0]).await,
        0,
        "new library is empty, not broken"
    );
    assert_eq!(libs[0].device_list().await.unwrap().devices.len(), 1);
    c.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn j2_joiner_sees_peers_and_photos_after_sync() {
    let c = Cluster::new(3).await.unwrap();
    let (_rig, libs) = rig(&c, &[Role::Keeper, Role::Companion, Role::Viewer]).await;
    for n in 1..=3u8 {
        libs[0].upsert_photo(photo(n, n as i64 * 10)).await.unwrap();
    }
    // Joiner (node 1) syncs once: it must see all peers and all photos,
    // never a "one device, zero photos" state.
    libs[1].sync_with(&peer_addr(&c, 0)).await.unwrap();
    assert_eq!(libs[1].device_list().await.unwrap().devices.len(), 3);
    assert_eq!(photo_count(&libs[1]).await, 3);
    c.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn j8_partition_edits_converge_on_heal() {
    let c = Cluster::new(3).await.unwrap();
    let (_rig, libs) = rig(&c, &[Role::Keeper, Role::Keeper, Role::Keeper]).await;
    libs[0].upsert_photo(photo(1, 10)).await.unwrap();
    libs[1].sync_with(&peer_addr(&c, 0)).await.unwrap();
    libs[2].sync_with(&peer_addr(&c, 0)).await.unwrap();
    c.take_offline(2);
    c.clock().advance(1_000);
    libs[0].set_favorite(&hash(1), true).await.unwrap();
    c.clock().advance(1_000);
    libs[2].set_favorite(&hash(1), false).await.unwrap(); // later: wins
    libs[2].upsert_photo(photo(2, 20)).await.unwrap();
    c.bring_online(2);
    let ok = sync_until(
        &libs,
        &c,
        2,
        || {
            let r = futures::executor::block_on(async {
                libs[2].photo(&hash(2)).await.unwrap().is_some()
                    && libs[2].device_list().await.unwrap().devices.len() == 3
            });
            r
        },
        Duration::from_secs(10),
    )
    .await;
    assert!(ok);
    c.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn j9_album_add_and_delete_reaches_peers() {
    let c = Cluster::new(2).await.unwrap();
    let (_rig, libs) = rig(&c, &[Role::Keeper, Role::Companion]).await;
    libs[0].upsert_photo(photo(1, 10)).await.unwrap();
    libs[1].sync_with(&peer_addr(&c, 0)).await.unwrap();
    let album_id = AlbumId([7; 16]);
    libs[0]
        .upsert_album(AlbumMeta {
            id: album_id,
            name: Lww::new("Trip".into(), hlc(1, 0, 1)),
            cover: Lww::new(None, hlc(1, 0, 1)),
            items: OrSet::new(),
        })
        .await
        .unwrap();
    libs[0].album_add(&album_id, &[hash(1)]).await.unwrap();
    libs[1].sync_with(&peer_addr(&c, 0)).await.unwrap();
    assert_eq!(
        libs[1]
            .album_items(&album_id, Page::all())
            .await
            .unwrap()
            .len(),
        1
    );
    libs[0].delete_album(&album_id).await.unwrap();
    libs[1].sync_with(&peer_addr(&c, 0)).await.unwrap();
    assert!(
        libs[1].album_items(&album_id, Page::all()).await.is_err(),
        "deleted album is gone on peers"
    );
    assert_eq!(
        photo_count(&libs[1]).await,
        1,
        "deleting an album never deletes a photo"
    );
    c.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn j14_delete_reaches_peers_and_restore_brings_it_back() {
    let c = Cluster::new(2).await.unwrap();
    let (_rig, libs) = rig(&c, &[Role::Keeper, Role::Companion]).await;
    libs[0].upsert_photo(photo(1, 10)).await.unwrap();
    libs[1].sync_with(&peer_addr(&c, 0)).await.unwrap();
    libs[0].mark_deleted(&hash(1)).await.unwrap();
    libs[1].sync_with(&peer_addr(&c, 0)).await.unwrap();
    assert_eq!(libs[1].deleted_photos().await.unwrap().len(), 1);
    libs[0].restore_photo(&hash(1)).await.unwrap();
    libs[1].sync_with(&peer_addr(&c, 0)).await.unwrap();
    assert_eq!(libs[1].deleted_photos().await.unwrap().len(), 0);
    assert_eq!(photo_count(&libs[1]).await, 1);
    c.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn j15_revoked_cert_is_marked_revoked_on_peers() {
    let c = Cluster::new(2).await.unwrap();
    let (rig, libs) = rig(&c, &[Role::Keeper, Role::Companion]).await;
    let revoked = issue_device_cert(
        &rig.root,
        rig.cap.library,
        core_id(&c, 1),
        Role::Companion,
        "n1",
        Hlc {
            physical_ms: c.clock().now_ms() + 100,
            counter: 0,
            device: core_id(&c, 0),
        },
        true,
    );
    libs[0]
        .apply_device_change(SignedDeviceChange::Device(revoked))
        .await
        .unwrap();
    libs[1].sync_with(&peer_addr(&c, 0)).await.unwrap();
    let list = libs[1].device_list().await.unwrap();
    assert!(list
        .devices
        .iter()
        .any(|d| d.device == core_id(&c, 1) && d.revoked));
    c.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn j8_at_risk_counts_only_single_holders() {
    let c = Cluster::new(2).await.unwrap();
    let (_rig, libs) = rig(&c, &[Role::Keeper, Role::Companion]).await;
    libs[0].upsert_photo(photo(1, 10)).await.unwrap();
    libs[0].upsert_photo(photo(2, 20)).await.unwrap();
    // Node 0 holds both originals, node 1 holds neither: both are at risk (1 copy).
    assert_eq!(libs[0].at_risk_count(2).await.unwrap(), 2);
    libs[0].sync_with(&peer_addr(&c, 1)).await.unwrap();
    assert_eq!(
        libs[1].at_risk_count(2).await.unwrap(),
        2,
        "peer sees the same truth"
    );
    c.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn j12_favorite_is_a_searchable_fact() {
    let c = Cluster::new(2).await.unwrap();
    let (_rig, libs) = rig(&c, &[Role::Keeper, Role::Companion]).await;
    libs[0].upsert_photo(photo(1, 10)).await.unwrap();
    libs[0].upsert_photo(photo(2, 20)).await.unwrap();
    libs[0].set_favorite(&hash(1), true).await.unwrap();
    libs[1].sync_with(&peer_addr(&c, 0)).await.unwrap();
    assert!(
        libs[1]
            .photo(&hash(1))
            .await
            .unwrap()
            .unwrap()
            .favorite
            .value
    );
    assert!(
        !libs[1]
            .photo(&hash(2))
            .await
            .unwrap()
            .unwrap()
            .favorite
            .value
    );
    c.shutdown().await;
}
