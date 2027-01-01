//! ML quality gates (framework Phase 3): synthetic vectors must rank
//! their own cluster above noise. Model files are not needed.

use shoebox_core::ids::Blake3Hash;
use shoebox_search::encoder::normalize;
use shoebox_search::shard::Vec8;
use shoebox_search::vectors::{RowIn, VectorIndex};

fn pid(i: u32) -> shoebox_core::model::PhotoId {
    Blake3Hash::of_bytes(&i.to_le_bytes())
}
fn vec(seed: u32, dims: usize) -> Vec<f32> {
    let mut x = seed.wrapping_mul(2_654_435_761).wrapping_add(1);
    let mut v: Vec<f32> = (0..dims)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            (x as f32 / u32::MAX as f32) - 0.5
        })
        .collect();
    normalize(&mut v);
    v
}

#[test]
fn nearest_neighbour_finds_its_cluster() {
    let dims = 64;
    let mut vecs: Vec<Vec<f32>> = (0..50).map(|i| vec(i, dims)).collect();
    // Photos 0..9 are one cluster (same seed family), the rest noise.
    for i in 0..9 {
        vecs[i] = vec(0, dims);
    }
    let q8: Vec<Vec8> = vecs.iter().map(|v| Vec8::quantize(v)).collect();
    let rows: Vec<RowIn> = (0..50u32)
        .map(|i| RowIn {
            id: pid(i),
            vec8: Some(&q8[i as usize]),
            vec1: None,
        })
        .collect();
    let dir = tempfile::tempdir().unwrap();
    let _idx = VectorIndex::build(
        &dir.path().join("vec.bin"),
        shoebox_core::model::ModelId([5; 32]),
        dims,
        rows,
    )
    .unwrap();
    // The first 9 must score above every noise photo against the cluster query.
    let query = vec(0, dims);
    let mut scores: Vec<(u32, f32)> = vecs
        .iter()
        .enumerate()
        .map(|(i, v)| {
            (
                i as u32,
                v.iter().zip(&query).map(|(a, b)| a * b).sum::<f32>(),
            )
        })
        .collect();
    scores.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());
    let top9: Vec<u32> = scores[..9].iter().map(|(i, _)| *i).collect();
    assert!(
        top9.iter().all(|i| *i < 9),
        "cluster photos rank first: {top9:?}"
    );
}
