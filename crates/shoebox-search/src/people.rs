//! People (S1-18): faces grouped by one device, named and corrected by people, and worked out
//! on every device the same way (epic S1 §8).
//!
//! - [`group`]: clusters face embeddings (frozen-anchor leader clustering on cosine
//!   similarity, best faces first), keeping faces people labelled as one person together.
//!   One device runs it and publishes the result as a [`Snapshot`] blob.
//! - [`resolve`]: on every device, who each face is: an explicit label, else its group's
//!   name (only when one person is labelled in ≥2 distinct photos and leads), else the
//!   nearest named person (with a margin), else unknown. "Not Ana" always wins.

use crate::faces::{iou, FaceKey};
use crate::shard::Vec8;
use serde::{Deserialize, Serialize};
use shoebox_core::model::{FaceLabel, ModelId, Person, PersonId, PhotoId};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Faces at least this similar to a group's best exemplar join it.
pub const GROUP_SIMILARITY: f32 = 0.45;
/// A face must beat the second-best group by this much to join (no forced guesses).
pub const GROUP_MARGIN: f32 = 0.08;
/// A joining face becomes a new exemplar only if it is below this similarity to
/// every existing exemplar (a new appearance mode, e.g. the same person years
/// later) — near-duplicates do not add exemplars.
pub const EXEMPLAR_NOVELTY: f32 = 0.65;
/// Cap on exemplars per group, so a group cannot become a chain of bridges.
pub const MAX_EXEMPLARS: usize = 8;
/// Two groups merge in the second pass when their best exemplar pair is at least
/// this similar and at least two exemplar pairs support it.
pub const GROUP_MERGE_SIMILARITY: f32 = 0.65;
/// ...and their seed exemplars are at least this similar (guards against a
/// single bridge face merging two different people).
pub const GROUP_MERGE_SEED: f32 = 0.35;
/// A face this close to a named person's centroid is taken to be them (rule 3).
pub const NEAREST_SIMILARITY: f32 = 0.6;
/// Rule 3 also requires this margin over the next-best person.
pub const NEAREST_MARGIN: f32 = 0.08;
/// Distinct photos explicitly labelled as a person before a group may be named for them.
pub const MIN_LABEL_PHOTOS: usize = 2;
/// Unnamed groups are shown once they hold this many faces.
pub const MIN_GROUP: usize = 5;
pub const SNAPSHOT_VERSION: u8 = 2;

/// One face as the indexer recorded it.
#[derive(Clone, Debug, PartialEq)]
pub struct FaceIn {
    pub photo: PhotoId,
    /// Box as fractions of the photo.
    pub rect: [f32; 4],
    pub quality: u8,
    pub embedding: Vec<f32>,
}

impl FaceIn {
    pub fn key(&self) -> FaceKey {
        FaceKey::of(
            self.rect
                .map(|v| (v.clamp(0.0, 1.0) * 65_535.0).round() as u16),
        )
    }
}

/// The grouping result (`settings/people.snapshot` → blob).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub version: u8,
    /// The face model the embeddings came from.
    pub model: Option<ModelId>,
    /// Faces grouped, `(photo, face key, group)`, sorted.
    pub faces: Vec<(PhotoId, FaceKey, u32)>,
    /// Each group's centroid, by group.
    pub centroids: Vec<(u32, Vec8)>,
    /// A cached cover crop (192 px JPEG) per group, by group: the best face's square, cut at
    /// regroup so screens fetch a blob instead of decoding and cropping on demand.
    pub covers: Vec<(u32, shoebox_core::ids::Blake3Hash)>,
}

impl Snapshot {
    pub fn encode(&self) -> Vec<u8> {
        postcard::to_stdvec(self).expect("encodes")
    }

    pub fn decode(bytes: &[u8]) -> Option<Snapshot> {
        postcard::from_bytes::<Snapshot>(bytes)
            .ok()
            .filter(|s| s.version == SNAPSHOT_VERSION)
    }

    /// The cached cover crop for `group`, if one was made at regroup.
    pub fn cover(&self, group: u32) -> Option<&shoebox_core::ids::Blake3Hash> {
        self.covers.iter().find(|(g, _)| *g == group).map(|(_, h)| h)
    }

    /// The group of a face found in `photo` at `rect` (by overlap with the grouped box).
    pub fn group_of(&self, photo: &PhotoId, rect: [f32; 4]) -> Option<u32> {
        let start = self.faces.partition_point(|(p, _, _)| p < photo);
        self.faces[start..]
            .iter()
            .take_while(|(p, _, _)| p == photo)
            .map(|(_, k, g)| (iou(k.rect(), rect), *g))
            .filter(|(o, _)| *o > 0.5)
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, g)| g)
    }
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn normalized(mut v: Vec<f32>) -> Vec<f32> {
    crate::encoder::normalize(&mut v);
    v
}

/// The end of a person's `merged_into` chain. Within a cycle, the lowest id is the end, so
/// every device agrees whatever order the merges arrived in.
pub fn canonical(id: PersonId, persons: &BTreeMap<PersonId, Person>) -> PersonId {
    let mut seen = vec![id];
    let mut at = id;
    while let Some(next) = persons.get(&at).and_then(|p| p.merged_into.value) {
        if let Some(i) = seen.iter().position(|s| *s == next) {
            return *seen[i..].iter().min().expect("non-empty");
        }
        seen.push(next);
        at = next;
    }
    at
}

/// The label people gave the face at `rect` in its photo, by overlap with the label's key.
fn label_for<'a>(
    labels: &'a HashMap<PhotoId, Vec<&'a FaceLabel>>,
    photo: &PhotoId,
    rect: [f32; 4],
) -> Option<&'a FaceLabel> {
    labels
        .get(photo)?
        .iter()
        .map(|l| (iou(FaceKey(l.face).rect(), rect), *l))
        .filter(|(o, _)| *o > 0.5)
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, l)| l)
}

fn by_photo(labels: &[FaceLabel]) -> HashMap<PhotoId, Vec<&FaceLabel>> {
    let mut m: HashMap<PhotoId, Vec<&FaceLabel>> = HashMap::new();
    for l in labels {
        m.entry(l.photo).or_default().push(l);
    }
    m
}

/// Group faces: best quality first, each joins the most similar group above
/// [`GROUP_SIMILARITY`] (and [`GROUP_MARGIN`] clear of the runner-up) or starts one.
/// A group keeps up to [`MAX_EXEMPLARS`] exemplar faces: the seed plus faces that
/// are a new appearance mode (below [`EXEMPLAR_NOVELTY`] to every exemplar), so
/// the same person over years is one group without the centroid drifting into a
/// generic "average face". Faces labelled as the same person are put together
/// first, and a face is never put into a group holding a face labelled as
/// someone it is not (or marked not-that-person).
pub fn group(
    faces: &[FaceIn],
    labels: &[FaceLabel],
    persons: &BTreeMap<PersonId, Person>,
    model: Option<ModelId>,
) -> Snapshot {
    let labels = by_photo(labels);
    let label = |f: &FaceIn| label_for(&labels, &f.photo, f.rect);
    let mut order: Vec<usize> = (0..faces.len()).collect();
    // Labelled faces seed the groups; then the best faces; ties broken by photo and position.
    order.sort_by(|&a, &b| {
        let la = label(&faces[a]).and_then(|l| l.is.value).is_some();
        let lb = label(&faces[b]).and_then(|l| l.is.value).is_some();
        lb.cmp(&la)
            .then(faces[b].quality.cmp(&faces[a].quality))
            .then(faces[a].photo.cmp(&faces[b].photo))
            .then(faces[a].key().cmp(&faces[b].key()))
    });
    struct Group {
        /// Exemplar embeddings; the first is the seed (kept as the centroid).
        exemplars: Vec<Vec<f32>>,
        people: BTreeSet<PersonId>,
        /// People any member was marked "not" (hard wall for later joins).
        nots: BTreeSet<PersonId>,
    }
    fn best_sim(exemplars: &[Vec<f32>], v: &[f32]) -> f32 {
        exemplars.iter().map(|e| dot(e, v)).fold(f32::MIN, f32::max)
    }
    // How many faces are explicitly labelled as each person. Labelled faces
    // always take precedence over unlabelled ones; only when a person has
    // more than `MAX_EXEMPLARS` labelled faces do we pick the most novel
    // exemplars among them instead of taking the first ones by score.
    let mut labelled_total: HashMap<PersonId, usize> = HashMap::new();
    for f in faces {
        if let Some(l) = label(f) {
            if let Some(p) = l.is.value.map(|p| canonical(p, persons)) {
                if !l.is_not.contains(&p) {
                    *labelled_total.entry(p).or_default() += 1;
                }
            }
        }
    }
    let mut groups: Vec<Group> = vec![];
    let mut person_group: HashMap<PersonId, usize> = HashMap::new();
    let mut assigned: Vec<(usize, usize)> = Vec::with_capacity(faces.len());
    for &i in &order {
        let f = &faces[i];
        let l = label(f);
        let is = l
            .and_then(|l| l.is.value)
            .map(|p| canonical(p, persons))
            .filter(|p| !l.is_some_and(|l| l.is_not.contains(p)));
        let not: BTreeSet<PersonId> = l
            .map(|l| {
                l.is_not
                    .items()
                    .into_iter()
                    .map(|p| canonical(p, persons))
                    .collect()
            })
            .unwrap_or_default();
        // Explicit labels are ground truth: a labelled face joins its person's group
        // whatever the embedding says.
        let forced = is.and_then(|p| person_group.get(&p).copied());
        let target = match forced {
            Some(g) => Some(g),
            None => {
                let mut scored: Vec<(usize, f32)> = groups
                    .iter()
                    .enumerate()
                    .filter(|(_, g)| g.people.is_disjoint(&not))
                    .filter(|(_, g)| is.is_none_or(|p| g.people.is_empty() || g.people.contains(&p)))
                    .filter(|(_, g)| is.is_none_or(|p| !g.nots.contains(&p)))
                    .map(|(gi, g)| (gi, best_sim(&g.exemplars, &f.embedding)))
                    .filter(|(_, s)| *s >= GROUP_SIMILARITY)
                    .collect();
                scored.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
                match scored.split_first() {
                    Some(((gi, best), rest)) if rest.is_empty() || *best - rest[0].1 >= GROUP_MARGIN => {
                        Some(*gi)
                    }
                    _ => None,
                }
            }
        };
        let gi = match target {
            Some(gi) => {
                let g = &mut groups[gi];
                // Labelled faces take precedence: with at most `MAX_EXEMPLARS`
                // labelled faces for the person, every one is an exemplar.
                // Only when there are more labelled faces than slots do we
                // pick the most novel among them (labelled faces are processed
                // first, by score, so the first novel ones win). Unlabelled
                // faces become exemplars only as a new appearance mode, so
                // near-duplicates don't chain.
                let labelled = is.is_some_and(|p| {
                    (g.people.is_empty() || g.people.contains(&p))
                        && labelled_total.get(&p).copied().unwrap_or(0) <= MAX_EXEMPLARS
                });
                if g.exemplars.len() < MAX_EXEMPLARS
                    && (labelled || best_sim(&g.exemplars, &f.embedding) < EXEMPLAR_NOVELTY)
                {
                    g.exemplars.push(normalized(f.embedding.clone()));
                }
                gi
            }
            None => {
                groups.push(Group {
                    exemplars: vec![normalized(f.embedding.clone())],
                    people: BTreeSet::new(),
                    nots: BTreeSet::new(),
                });
                groups.len() - 1
            }
        };
        if let Some(p) = is {
            groups[gi].people.insert(p);
            person_group.entry(p).or_insert(gi);
        }
        groups[gi].nots.extend(not.iter().copied());
        assigned.push((i, gi));
    }
    // Second pass: merge whole groups when exemplar pairs support it (best pair
    // very close, at least two supporting pairs, seeds not unrelated) and labels
    // do not conflict. Never merge on a single bridge face.
    let mut remap: Vec<usize> = (0..groups.len()).collect();
    let mut merged_into: Vec<Option<usize>> = vec![None; groups.len()];
    let mut pairs: Vec<(f32, usize, usize)> = vec![];
    for a in 0..groups.len() {
        for b in (a + 1)..groups.len() {
            let mut best = f32::MIN;
            let mut support = 0usize;
            for ea in &groups[a].exemplars {
                for eb in &groups[b].exemplars {
                    let s = dot(ea, eb);
                    best = best.max(s);
                    if s >= GROUP_SIMILARITY {
                        support += 1;
                    }
                }
            }
            let seed = dot(&groups[a].exemplars[0], &groups[b].exemplars[0]);
            if best >= GROUP_MERGE_SIMILARITY
                && support >= 2
                && seed >= GROUP_MERGE_SEED
                && groups[a].people.is_disjoint(&groups[b].people)
                && groups[a].people.is_disjoint(&groups[b].nots)
                && groups[b].people.is_disjoint(&groups[a].nots)
            {
                pairs.push((best, a, b));
            }
        }
    }
    pairs.sort_by(|x, y| y.0.total_cmp(&x.0).then(x.1.cmp(&y.1)).then(x.2.cmp(&y.2)));
    for (_, a, b) in pairs {
        let (ra, rb) = (remap[a], remap[b]);
        if ra != rb && merged_into[ra].is_none() && merged_into[rb].is_none() {
            merged_into[rb] = Some(ra);
            remap[b] = ra;
        }
    }
    let mut out: Vec<(PhotoId, FaceKey, u32)> = assigned
        .into_iter()
        .map(|(i, g)| (faces[i].photo, faces[i].key(), remap[g] as u32))
        .collect();
    out.sort();
    out.dedup_by(|a, b| a.0 == b.0 && a.1 == b.1);
    // Centroids: one per surviving group (its seed exemplar), in group order.
    let mut centroids: Vec<(u32, Vec8)> = vec![];
    for (i, g) in groups.iter().enumerate() {
        if merged_into[i].is_none() {
            centroids.push((i as u32, Vec8::quantize(&g.exemplars[0])));
        }
    }
    Snapshot {
        version: SNAPSHOT_VERSION,
        model,
        faces: out,
        centroids,
        // Covers are cut by the regrouping device after grouping.
        covers: vec![],
    }
}

/// Who a face is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Who {
    Person(PersonId),
    /// An unnamed group of the snapshot.
    Group(u32),
    Unknown,
}

/// Who every face is (epic S1 §8.3), the same on every device for the same records, snapshot
/// and faces, whatever order they arrived in.
pub fn resolve(
    faces: &[FaceIn],
    labels: &[FaceLabel],
    persons: &BTreeMap<PersonId, Person>,
    snapshot: Option<&Snapshot>,
) -> Vec<Who> {
    let labels_by = by_photo(labels);
    let label = |f: &FaceIn| label_for(&labels_by, &f.photo, f.rect);
    let not_of = |f: &FaceIn| -> BTreeSet<PersonId> {
        label(f)
            .map(|l| {
                l.is_not
                    .items()
                    .into_iter()
                    .map(|p| canonical(p, persons))
                    .collect()
            })
            .unwrap_or_default()
    };
    let explicit = |f: &FaceIn| -> Option<PersonId> {
        let l = label(f)?;
        let p = canonical(l.is.value?, persons);
        (!not_of(f).contains(&p)).then_some(p)
    };
    let group_of = |f: &FaceIn| snapshot.and_then(|s| s.group_of(&f.photo, f.rect));
    // Each group's name: only when one person is explicitly labelled in at least
    // MIN_LABEL_PHOTOS distinct photos and leads the runner-up. One label is a
    // suggestion, not a name for the whole group.
    let mut votes: BTreeMap<u32, BTreeMap<PersonId, BTreeSet<PhotoId>>> = BTreeMap::new();
    // Each named person's centroid, from their labelled faces.
    let mut sums: BTreeMap<PersonId, Vec<f32>> = BTreeMap::new();
    for f in faces {
        if let Some(p) = explicit(f) {
            if let Some(g) = group_of(f) {
                votes.entry(g).or_default().entry(p).or_default().insert(f.photo);
            }
            let s = sums
                .entry(p)
                .or_insert_with(|| vec![0.0; f.embedding.len()]);
            for (a, b) in s.iter_mut().zip(&f.embedding) {
                *a += b;
            }
        }
    }
    let group_name: BTreeMap<u32, PersonId> = votes
        .into_iter()
        .filter_map(|(g, v)| {
            let mut ranked: Vec<(PersonId, usize)> =
                v.into_iter().map(|(p, photos)| (p, photos.len())).collect();
            ranked.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
            match ranked.split_first() {
                Some(((p, n), rest)) if *n >= MIN_LABEL_PHOTOS && rest.iter().all(|(_, m)| n > m) => {
                    Some((g, *p))
                }
                _ => None,
            }
        })
        .collect();
    let centroids: Vec<(PersonId, Vec<f32>)> =
        sums.into_iter().map(|(p, s)| (p, normalized(s))).collect();
    faces
        .iter()
        .map(|f| {
            if let Some(p) = explicit(f) {
                return Who::Person(p);
            }
            let not = not_of(f);
            let group = group_of(f);
            if let Some(p) = group.and_then(|g| group_name.get(&g)) {
                if !not.contains(p) {
                    return Who::Person(*p);
                }
            }
            // Rule 3 is for faces the snapshot does not know yet.
            if group.is_none() {
                let mut scored: Vec<(PersonId, f32)> = centroids
                    .iter()
                    .filter(|(p, _)| !not.contains(p))
                    .map(|(p, c)| (*p, dot(c, &f.embedding)))
                    .filter(|(_, s)| *s >= NEAREST_SIMILARITY)
                    .collect();
                scored.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
                if let Some(((p, best), rest)) = scored.split_first() {
                    if rest.is_empty() || *best - rest[0].1 >= NEAREST_MARGIN {
                        return Who::Person(*p);
                    }
                }
            }
            match group {
                Some(g) => Who::Group(g),
                None => Who::Unknown,
            }
        })
        .collect()
}
