# Comments and likes — would the current design make them hard?

Short answer: **no. Both fit the existing format with one new appended
`StateEntry` each, and no change to any existing record.** (2026-12-31)

## The format is append-only

`crates/shoebox-core/src/library_state.rs` merges records by `StateEntry`
variant. New variants are encoded by index and **older builds skip them and
carry on** (see `StateEntry::AlbumDeleted`, `IndexShard`, `Person`,
`FaceLabel`). Adding a variant therefore never breaks a mixed-version
library — the same trick already used four times.

## Comments

One new entry, following `FaceLabel` exactly:

```rust
StateEntry::Comment(CommentRecord {
    id: CommentId,        // random, like PersonId
    photo: PhotoId,
    author: EndpointId,   // a device, not a person
    text: Lww<String>,
    posted_at: Hlc,
    deleted_at: Lww<Option<Timestamp>>,
})
```

Plus `Touched::Comment(CommentId)` for persistence/announcement, a per-photo
index in `LibraryState` (like `face_labels`), and a `comments(photo)` query
in `AppCore`. UI: a comments section in the Info panel (the place the
U1-24 audit already flagged). No change to `PhotoRecord`, albums, or sync:
comments replicate with the library and are edited/deleted by LWW like
favourites. Threading/replies = a `parent: Option<CommentId>` field, same
variant.

## Likes

Even easier: the existing `PhotoRecord.favorite: Lww<bool>` is the precedent,
but a like is per-device and multi-writer, so use the append-only shape
instead of a field:

```rust
StateEntry::Like { photo: PhotoId, device: EndpointId, liked: bool, hlc: Hlc }
```

A photo's like count = devices with the latest `hlc` per device = `true`
(the `Holding` merge is exactly this shape). No `PhotoRecord` change, no
golden-byte break.

## Caveats

- **Golden bytes** (`M0-04`): a new variant shifts nothing for old encodings
  (postcard index only grows); the `tests/formats.rs` guard should be
  extended with the new variant, as `AlbumDeleted` was.
- **Cloud/viewer shares** show comments only if the manifest carries them —
  a share option, not a format change.
- **Permissions**: any device may comment (no admin concept); a Viewer
  publishes no library records today (`04-open-questions` S2), so comments
  from Viewers would need the W1-11 guest inbox — out of scope.

**Verdict: comments/likes are a small feature, not a redesign.** The only
real work is the Info-panel UI and the per-photo query.
