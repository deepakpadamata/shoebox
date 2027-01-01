//! People in the app (S1-19): the People screen, a person's photos, naming and correcting.
//! Everything is worked out on this device (`LibraryNode::people_view`); changes are library
//! records that reach the other devices by sync.

use crate::core::{parse_hash, AppCore};
use crate::types::{FaceOut, PeopleList, PersonCard, PhotoSummary};
use anyhow::{anyhow, bail, Result};
use shoebox_core::model::{PersonId, PhotoId};
use shoebox_core::store::{FaceEdit, LibraryStore, PersonEdit};
use shoebox_node::{PeopleView, ME_SETTING};
use shoebox_search::people::{canonical, Who, MIN_GROUP};
use std::collections::{BTreeMap, BTreeSet};

fn person_id(s: &str) -> Result<PersonId> {
    let b = hex::decode(s)?;
    Ok(PersonId(
        b.try_into().map_err(|_| anyhow!("bad person id"))?,
    ))
}

fn new_person_id() -> PersonId {
    let mut b = [0u8; 16];
    getrandom::fill(&mut b).expect("random");
    PersonId(b)
}

impl AppCore {
    async fn view(&self) -> Result<PeopleView> {
        let ln = self.ln().await?;
        ln.people_view(ln.face_model()).await
    }

    async fn face_out(
        &self,
        f: &shoebox_search::people::FaceIn,
        who: &Who,
        v: &PeopleView,
    ) -> Result<FaceOut> {
        let ln = self.ln().await?;
        let rec = ln.store().photo(&f.photo).await?;
        let (person, name) = match who {
            Who::Person(p) => (
                Some(hex::encode(p.0)),
                v.persons.get(p).map(|x| x.name.value.clone()),
            ),
            _ => (None, None),
        };
        Ok(FaceOut {
            photo: f.photo.to_string(),
            rect: f.rect.to_vec(),
            width: rec.as_ref().map_or(0, |r| r.exif.width),
            height: rec.as_ref().map_or(0, |r| r.exif.height),
            person,
            name,
            group: match who {
                Who::Group(g) => Some(*g),
                _ => None,
            },
            cover: v.cover_for(f).map(|h| hex::encode(h.0)),
        })
    }

    /// Named people (most photos first), then unnamed groups with at least five faces.
    pub async fn people(&self) -> Result<PeopleList> {
        let ln = self.ln().await?;
        let on = ln.people_on().await?;
        if !on {
            return Ok(PeopleList {
                on,
                people: vec![],
                groups: vec![],
                hidden: vec![],
            });
        }
        // Recompute only when the snapshot changed (faces regrouped) or a person was edited.
        let key = (
            self.people_generation.load(std::sync::atomic::Ordering::Relaxed),
            ln.snapshot_hash().await?.map(|h| h.0),
        );
        if let Some((gen, hash, list)) = self.people_cache.lock().unwrap().as_ref() {
            if *gen == key.0 && *hash == key.1 {
                return Ok(list.clone());
            }
        }
        let v = self.view().await?;
        let me = v.me.map(|m| canonical(m, &v.persons));
        let mut by: BTreeMap<Who, Vec<usize>> = BTreeMap::new();
        for (i, (_, w)) in v.faces.iter().enumerate() {
            by.entry(*w).or_default().push(i);
        }
        let (mut people, mut groups) = (vec![], vec![]);
        for (who, faces) in by {
            let photos: BTreeSet<PhotoId> = faces.iter().map(|i| v.faces[*i].0.photo).collect();
            // The cover: the best face.
            let best = *faces
                .iter()
                .max_by_key(|i| v.faces[**i].0.quality)
                .expect("non-empty");
            let cover = self.face_out(&v.faces[best].0, &who, &v).await?;
            match who {
                Who::Person(p) => {
                    let person = v.persons.get(&p);
                    people.push(PersonCard {
                        id: hex::encode(p.0),
                        name: person.map(|x| x.name.value.clone()).unwrap_or_default(),
                        count: photos.len() as u32,
                        cover,
                        me: Some(p) == me,
                        hidden: person.is_some_and(|x| x.hidden.value),
                    });
                }
                Who::Group(g) if faces.len() >= MIN_GROUP => groups.push(PersonCard {
                    id: format!("group:{g}"),
                    name: String::new(),
                    count: photos.len() as u32,
                    cover,
                    me: false,
                    hidden: false,
                }),
                _ => {}
            }
        }
        let hidden: Vec<_> = people.iter().filter(|p| p.hidden).cloned().collect();
        people.retain(|p| !p.hidden);
        people.sort_by(|a, b| b.count.cmp(&a.count).then(a.name.cmp(&b.name)));
        groups.sort_by_key(|g| std::cmp::Reverse(g.count));
        let list = PeopleList {
            on,
            people,
            groups,
            hidden,
        };
        *self.people_cache.lock().unwrap() = Some((key.0, key.1, list.clone()));
        Ok(list)
    }

    fn who_of(id: &str) -> Result<Who> {
        Ok(match id.strip_prefix("group:") {
            Some(g) => Who::Group(g.parse()?),
            None => Who::Person(person_id(id)?),
        })
    }

    /// The photos a person (or an unnamed group) is in, newest first.
    pub async fn person_photos(&self, id: &str) -> Result<Vec<PhotoSummary>> {
        let who = Self::who_of(id)?;
        let v = self.view().await?;
        let photos: BTreeSet<PhotoId> = v
            .faces
            .iter()
            .filter(|(_, w)| *w == who)
            .map(|(f, _)| f.photo)
            .collect();
        let ln = self.ln().await?;
        let mut recs = vec![];
        for p in photos {
            if let Some(r) = ln.store().photo(&p).await? {
                if !r.is_deleted() {
                    recs.push(r);
                }
            }
        }
        recs.sort_by_key(|r| std::cmp::Reverse(r.taken_at));
        self.summaries(&ln, &recs).await
    }

    /// Name a person, or an unnamed group (which becomes a person: all its faces are
    /// labelled with the new person, so every photo in the group is the name).
    pub async fn name_person(&self, id: &str, name: &str) -> Result<String> {
        let name = name.trim();
        if name.is_empty() {
            bail!("a name is needed");
        }
        let ln = self.ln().await?;
        match Self::who_of(id)? {
            Who::Person(p) => {
                ln.store()
                    .edit_person(
                        p,
                        PersonEdit {
                            name: Some(name.into()),
                            ..Default::default()
                        },
                    )
                    .await?;
                self.people_generation.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                Ok(hex::encode(p.0))
            }
            Who::Group(g) => {
                let v = self.view().await?;
                let p = new_person_id();
                ln.store()
                    .edit_person(
                        p,
                        PersonEdit {
                            name: Some(name.into()),
                            ..Default::default()
                        },
                    )
                    .await?;
                for (f, w) in &v.faces {
                    if *w == Who::Group(g) {
                        ln.store()
                            .label_face(
                                f.photo,
                                f.key().0,
                                FaceEdit {
                                    is: Some(Some(p)),
                                    ..Default::default()
                                },
                            )
                            .await?;
                    }
                }
                self.people_generation.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                Ok(hex::encode(p.0))
            }
            Who::Unknown => bail!("nobody to name"),
        }
    }

    /// Merge `from` into `into`, preserving the name: the target keeps its own name,
    /// or takes the source's when it has none. A group merging into a person labels
    /// all its faces as that person; a person merging into a group labels all the
    /// group's faces as that person (the name and its photos survive); two groups
    /// become one unnamed person holding both.
    pub async fn merge_people(&self, from: &str, into: &str) -> Result<()> {
        if from == into {
            return Ok(());
        }
        let ln = self.ln().await?;
        let (f, i) = (Self::who_of(from)?, Self::who_of(into)?);
        let v = self.view().await?;
        let name_of = |p: &PersonId| {
            v.persons
                .get(p)
                .map(|x| x.name.value.trim().to_string())
                .unwrap_or_default()
        };
        let label_all = async |who: &Who, as_person: PersonId| -> Result<()> {
            for (face, w) in &v.faces {
                if w == who {
                    ln.store()
                        .label_face(
                            face.photo,
                            face.key().0,
                            FaceEdit {
                                is: Some(Some(as_person)),
                                ..Default::default()
                            },
                        )
                        .await?;
                }
            }
            Ok(())
        };
        match (f, i) {
            (Who::Person(a), Who::Person(b)) => {
                if name_of(&b).is_empty() && !name_of(&a).is_empty() {
                    ln.store()
                        .edit_person(
                            b,
                            PersonEdit {
                                name: Some(name_of(&a)),
                                ..Default::default()
                            },
                        )
                        .await?;
                }
                ln.store()
                    .edit_person(
                        a,
                        PersonEdit {
                            merged_into: Some(Some(b)),
                            ..Default::default()
                        },
                    )
                    .await?;
            }
            (Who::Group(g), Who::Person(b)) => {
                label_all(&Who::Group(g), b).await?;
            }
            (Who::Person(a), Who::Group(g)) => {
                label_all(&Who::Group(g), a).await?;
            }
            (Who::Group(g), Who::Group(h)) => {
                let p = new_person_id();
                ln.store().edit_person(p, PersonEdit::default()).await?;
                label_all(&Who::Group(g), p).await?;
                label_all(&Who::Group(h), p).await?;
            }
            _ => bail!("merge needs a person or group on each side"),
        }
        self.people_generation.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Ok(())
    }

    pub async fn hide_person(&self, id: &str, hidden: bool) -> Result<()> {
        let ln = self.ln().await?;
        match Self::who_of(id)? {
            Who::Person(p) => {
                ln.store()
                    .edit_person(
                        p,
                        PersonEdit {
                            hidden: Some(hidden),
                            ..Default::default()
                        },
                    )
                    .await?;
            }
            // Hiding a group: its faces become a hidden person (unhide restores it).
            Who::Group(g) => {
                if !hidden {
                    bail!("a group is not hidden")
                }
                let v = self.view().await?;
                let p = new_person_id();
                ln.store()
                    .edit_person(
                        p,
                        PersonEdit {
                            hidden: Some(true),
                            ..Default::default()
                        },
                    )
                    .await?;
                for (face, w) in &v.faces {
                    if *w == Who::Group(g) {
                        ln.store()
                            .label_face(
                                face.photo,
                                face.key().0,
                                FaceEdit {
                                    is: Some(Some(p)),
                                    ..Default::default()
                                },
                            )
                            .await?;
                    }
                }
            }
            Who::Unknown => bail!("not a person"),
        }
        self.people_generation.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Ok(())
    }

    /// This person is me ("photos of me").
    pub async fn set_me(&self, id: &str) -> Result<()> {
        let ln = self.ln().await?;
        let Who::Person(p) = Self::who_of(id)? else {
            bail!("not a person")
        };
        ln.store().put_setting(ME_SETTING, p.0.to_vec()).await?;
        self.people_generation.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Ok(())
    }

    /// Faces in a photo, with who they are.
    pub async fn photo_faces(&self, photo: &str) -> Result<Vec<FaceOut>> {
        let id = parse_hash(photo)?;
        let v = self.view().await?;
        let mut out = vec![];
        for (f, w) in v.faces.iter().filter(|(f, _)| f.photo == id) {
            out.push(self.face_out(f, w, &v).await?);
        }
        Ok(out)
    }

    /// Correct a face: it is `person` (an id, or a new name), or it is not `not`.
    pub async fn label_face(
        &self,
        photo: &str,
        rect: &[f32],
        person: Option<&str>,
        new_name: Option<&str>,
        not: Option<&str>,
    ) -> Result<()> {
        let ln = self.ln().await?;
        let photo = parse_hash(photo)?;
        let r: [f32; 4] = rect
            .try_into()
            .map_err(|_| anyhow!("a face box has four numbers"))?;
        let key = shoebox_node::LibraryNode::<shoebox_store::Library>::face_key(r).0;
        let is = match (person, new_name) {
            (Some(p), _) => Some(Some(person_id(p)?)),
            (None, Some(n)) if !n.trim().is_empty() => {
                let p = new_person_id();
                ln.store()
                    .edit_person(
                        p,
                        PersonEdit {
                            name: Some(n.trim().into()),
                            ..Default::default()
                        },
                    )
                    .await?;
                Some(Some(p))
            }
            _ => None,
        };
        let is_not = not.map(person_id).transpose()?;
        ln.store()
            .label_face(photo, key, FaceEdit { is, is_not })
            .await?;
        Ok(())
    }

    /// Turn people on or off for the whole library.
    pub async fn set_people(&self, on: bool) -> Result<()> {
        let ln = self.ln().await?;
        ln.set_people(on).await?;
        self.people_generation.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.remove_unused_models(&ln).await;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{AppCore, AppOptions};
    use shoebox_core::model::ModelId;
    use shoebox_search::models::FACES_MODEL;
    use shoebox_search::shard::{Face, Rows, Shard, Vec8};
    use std::path::Path;

    async fn seeded() -> (tempfile::TempDir, std::sync::Arc<AppCore>, String) {
        let dir = tempfile::tempdir().unwrap();
        let core = AppCore::open(dir.path(), AppOptions::local_only())
            .await
            .unwrap();
        core.create_library("Test", "keeper").await.unwrap();
        let sample =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../fixtures/samples/photo-gps.jpg");
        core.import_paths(&[sample.display().to_string()])
            .await
            .unwrap();
        let page = core.library_page(None, 10).await.unwrap();
        let photo = page.items[0].id.clone();
        (dir, core, photo)
    }

    fn face(spike: usize, pos: usize) -> Face {
        let mut v = vec![0i8; 128];
        v[spike] = 127;
        // Distinct boxes, so each face has its own key.
        let (x, y): (u16, u16) = (
            (1000 * (pos % 5) + 1000) as u16,
            (1000 * (pos / 5) + 1000) as u16,
        );
        Face {
            bbox: [x, y, x + 5000, y + 5000],
            landmarks: [0; 10],
            quality: 200,
            embedding: Vec8 { scale: 1.0, v },
        }
    }

    /// Publish a Faces shard: `spikes` faces in one photo, then regroup so the
    /// snapshot groups them (faces with the same spike group together).
    async fn seed_faces(core: &AppCore, photo: &str, spikes: &[usize]) {
        let ln = core.ln().await.unwrap();
        let id = crate::core::parse_hash(photo).unwrap();
        let rows = Rows::Faces(vec![spikes
            .iter()
            .enumerate()
            .map(|(i, s)| face(*s, i))
            .collect()]);
        let shard = Shard::build(FACES_MODEL, 128, vec![], rows, vec![id]).unwrap();
        ln.publish_shard(&shard).await.unwrap();
        assert!(ln.regroup_people(FACES_MODEL, true).await.unwrap());
    }

    #[tokio::test]
    async fn naming_a_group_labels_every_face() {
        let (_d, core, photo) = seeded().await;
        seed_faces(&core, &photo, &[0, 0, 0, 0, 0, 0]).await;
        let list = core.people().await.unwrap();
        assert_eq!(list.groups.len(), 1, "{list:?}");
        let new_id = core
            .name_person(&list.groups[0].id, "Deepak")
            .await
            .unwrap();
        let faces = core.photo_faces(&photo).await.unwrap();
        assert_eq!(faces.len(), 6);
        assert!(
            faces
                .iter()
                .all(|f| f.person.as_deref() == Some(new_id.as_str())),
            "every face is the name: {faces:?}"
        );
        let list = core.people().await.unwrap();
        assert!(list.groups.is_empty());
        assert_eq!(list.people[0].name, "Deepak");
    }

    #[tokio::test]
    async fn hiding_a_group_moves_it_to_hidden() {
        let (_d, core, photo) = seeded().await;
        seed_faces(&core, &photo, &[0, 0, 0, 0, 0, 0]).await;
        let list = core.people().await.unwrap();
        assert_eq!(list.groups.len(), 1);
        core.hide_person(&list.groups[0].id, true).await.unwrap();
        let list = core.people().await.unwrap();
        assert!(list.groups.is_empty(), "{list:?}");
        assert_eq!(list.hidden.len(), 1, "{list:?}");
        core.hide_person(&list.hidden[0].id, false).await.unwrap();
        let list = core.people().await.unwrap();
        assert!(list.hidden.is_empty());
        assert_eq!(list.people.len(), 1);
    }

    #[tokio::test]
    async fn merging_a_group_into_a_named_person_keeps_the_name() {
        let (_d, core, photo) = seeded().await;
        // Two clusters: spike 0 and spike 64.
        seed_faces(&core, &photo, &[0, 0, 0, 0, 0, 64, 64, 64, 64, 64]).await;
        let list = core.people().await.unwrap();
        assert_eq!(list.groups.len(), 2, "{list:?}");
        let first = list.groups[0].id.clone();
        let second = list.groups[1].id.clone();
        let alice = core.name_person(&first, "Alice").await.unwrap();
        core.merge_people(&second, &alice).await.unwrap();
        let faces = core.photo_faces(&photo).await.unwrap();
        assert!(faces
            .iter()
            .all(|f| f.person.as_deref() == Some(alice.as_str())));
        let list = core.people().await.unwrap();
        assert_eq!(list.people.len(), 1);
        assert_eq!(list.people[0].name, "Alice");
    }

    #[tokio::test]
    async fn merging_a_person_into_a_group_keeps_the_name() {
        let (_d, core, photo) = seeded().await;
        seed_faces(&core, &photo, &[0, 0, 0, 0, 0, 64, 64, 64, 64, 64]).await;
        let list = core.people().await.unwrap();
        assert_eq!(list.groups.len(), 2);
        let alice = core.name_person(&list.groups[0].id, "Alice").await.unwrap();
        let group_id = list.groups[1].id.clone();
        core.merge_people(&alice, &group_id).await.unwrap();
        let faces = core.photo_faces(&photo).await.unwrap();
        assert!(faces
            .iter()
            .all(|f| f.person.as_deref() == Some(alice.as_str())));
        let list = core.people().await.unwrap();
        assert_eq!(list.people.len(), 1);
        assert_eq!(list.people[0].name, "Alice");
    }

    #[tokio::test]
    async fn merging_two_named_people_keeps_the_target_name() {
        let (_d, core, photo) = seeded().await;
        seed_faces(&core, &photo, &[0, 0, 0, 0, 0, 64, 64, 64, 64, 64]).await;
        let list = core.people().await.unwrap();
        assert_eq!(list.groups.len(), 2);
        let alice = core.name_person(&list.groups[0].id, "Alice").await.unwrap();
        let bob = core.name_person(&list.groups[1].id, "Bob").await.unwrap();
        core.merge_people(&alice, &bob).await.unwrap();
        let list = core.people().await.unwrap();
        assert_eq!(list.people.len(), 1, "{list:?}");
        assert_eq!(list.people[0].name, "Bob");
        let faces = core.photo_faces(&photo).await.unwrap();
        assert!(faces
            .iter()
            .all(|f| f.person.as_deref() == Some(bob.as_str())));
    }
}
