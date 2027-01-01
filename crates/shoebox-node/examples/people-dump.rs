//! Dump People state from a keeper storage dir: persons, labels, faces, snapshot.
//! Usage: cargo run -p shoebox-node --example people-dump -- <storage>
use anyhow::Result;
use shoebox_core::clock::SystemClock;
use shoebox_node::{LibraryNode, LibraryTicket, Node, NodeConfig};
use shoebox_search::models::FACES_MODEL;
use shoebox_search::people::Snapshot;
use shoebox_core::store::{LibraryStore, StoreBackend};
use shoebox_store::{HybridBackend, Library};
use std::{fs, path::PathBuf, str::FromStr, sync::Arc};
use std::collections::BTreeMap;

#[tokio::main]
async fn main() -> Result<()> {
    let storage = PathBuf::from(std::env::args().nth(1).expect("storage dir"));
    let state: serde_json::Value = serde_json::from_str(&fs::read_to_string(storage.join("keeper.json"))?)?;
    let ticket: LibraryTicket = state["ticket"].as_str().expect("ticket").parse()?;
    let node = Node::open(NodeConfig::local_only(&storage, "nest-dump")).await?;
    let backend = HybridBackend::for_node(node.clone(), SystemClock);
    let library: Library = backend.open_library(&ticket.cap).await?;
    let ln = LibraryNode::new(node.clone(), Arc::new(library), SystemClock).with_capability(ticket.cap.clone());
    let model = ln.face_model();
    println!("model_is_FACES_MODEL={} model={:?}", model == FACES_MODEL, model.0);
    let photos = ln.store().photos_by_time(shoebox_core::store::TimeRange::ALL, shoebox_core::store::Page::all()).await?;
    let mut mimes: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for p in &photos { *mimes.entry(p.original.mime.clone()).or_default() += 1; }
    println!("MIMES {:?}", mimes);
    for p in photos.iter().take(20) { println!("FIRST {} orig={} preview={}", hex::encode(p.id.0), p.original.mime, p.preview.mime); }
    let shards = ln.store().index_shards().await?;
    for s in &shards { if s.kind == shoebox_core::model::ShardKind::Faces { println!("SHARD model={:?} new={} count={} made_by={}", s.model.0, s.model == FACES_MODEL, s.count, hex::encode(s.made_by.0)); } }
    let faces = ln.face_inputs(model).await?;
    println!("FACE_INPUTS {} dims={:?} photos={}", faces.len(), faces.first().map(|f| f.embedding.len()), faces.iter().map(|f| &f.photo).collect::<std::collections::HashSet<_>>().len());
    let labels = ln.store().face_labels().await?;
    let persons: BTreeMap<_, _> = ln.store().persons().await?.into_iter().map(|p| (p.id, p)).collect();
    println!("LABELS {} is_some={} persons={}", labels.len(), labels.iter().filter(|l| l.is.value.is_some()).count(), persons.len());
    for (id, p) in &persons { println!("  PERSON {} name={:?} hidden={} merged_into={:?}", hex::encode(id.0), p.name.value, p.hidden.value, p.merged_into.value); }
    let hash = ln.people_snapshot_blob().await?;
    println!("SNAPSHOT_BLOB {:?}", hash.map(|h| hex::encode(h.0)));
    if let Some(h) = hash {
        if node.blobs().has(&h).await? {
            let snap = Snapshot::decode(&node.blobs().get(&h).await?);
            println!("SNAPSHOT {:?}", snap.map(|s| (s.model == Some(model), s.faces.len(), s.centroids.len(), s.covers.len())));
        }
    }
    // Embedding sanity: cosine stats for first 200 faces (same photo vs random).
    let sample: Vec<_> = faces.iter().take(200).collect();
    let cos = |a: &[f32], b: &[f32]| -> f32 { a.iter().zip(b).map(|(x, y)| x * y).sum() };
    let mut same_photo = vec![]; let mut random = vec![];
    for (i, f) in sample.iter().enumerate() {
        for g in &sample[i+1..] {
            if g.photo == f.photo { same_photo.push(cos(&f.embedding, &g.embedding)); }
            else if random.len() < 2000 { random.push(cos(&f.embedding, &g.embedding)); }
        }
    }
    let avg = |v: &Vec<f32>| v.iter().sum::<f32>() / v.len().max(1) as f32;
    println!("EMBED same_photo n={} avg_cos={:.3} random n={} avg_cos={:.3}", same_photo.len(), avg(&same_photo), random.len(), avg(&random));
    let view = ln.people_view(model).await?;
    let mut by: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for (f, w) in &view.faces { by.entry(w).or_default().push((f.photo, f.quality)); }
    for (w, v) in &by { println!("  WHO {:?} faces={} photos={}", w, v.len(), v.iter().map(|(p, _)| p).collect::<std::collections::HashSet<_>>().len()); }
    Ok(())
}

// stats appended in main via second run marker
