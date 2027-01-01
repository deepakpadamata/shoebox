use criterion::{criterion_group, criterion_main, Criterion};
use shoebox_core::library_state::LibraryState;
use shoebox_core::merge::Lww;
use shoebox_core::model::*;
use shoebox_core::store::*;
use shoebox_core::{Blake3Hash, EndpointId, Hlc, Timestamp};

fn dev(n: u8) -> EndpointId {
    EndpointId([n; 32])
}
fn hlc(ms: u64, c: u32, d: u8) -> Hlc {
    Hlc {
        physical_ms: ms,
        counter: c,
        device: dev(d),
    }
}

fn bench_at_risk(c: &mut Criterion) {
    let mut s = LibraryState::new(dev(1));
    for i in 0..10_000u32 {
        let id = Blake3Hash::of_bytes(&i.to_le_bytes());
        s.upsert_photo(&PhotoRecord {
            id,
            original: BlobRef {
                hash: id,
                size: 1,
                mime: "image/jpeg".into(),
            },
            preview: BlobRef {
                hash: id,
                size: 1,
                mime: "image/jpeg".into(),
            },
            thumb: BlobRef {
                hash: id,
                size: 1,
                mime: "image/jpeg".into(),
            },
            taken_at: Timestamp(i as i64),
            exif: ExifSummary::default(),
            imported_by: dev(1),
            favorite: Lww::new(false, hlc(1, 0, 1)),
            deleted_at: Lww::new(None, hlc(1, 0, 1)),
        });
    }
    c.bench_function("at_risk_10k", |b| {
        b.iter(|| {
            let _ = s.at_risk(2, Page::all());
        })
    });
}
criterion_group!(benches, bench_at_risk);
criterion_main!(benches);
