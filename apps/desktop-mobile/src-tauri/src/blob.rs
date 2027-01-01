//! Serving blob bytes to the webview (`shoebox://blob/<photo id>?kind=thumb|preview|original`) and
//! to the dev HTTP bridge, straight from the blob store: no base64, byte ranges for video
//! seeking, and immutable caching because a blob's content never changes.

use crate::core::AppCore;
use anyhow::{anyhow, Result};
use shoebox_core::ids::Blake3Hash;
use shoebox_core::model::BlobKind;
use shoebox_core::policy::shows_directly;
use shoebox_node::BlobHandle;
use std::sync::Arc;

/// Without a `Range` header at most this much is returned (as a partial response); videos and
/// large originals are streamed in pieces by the media element.
const MAX_UNRANGED: u64 = 32 * 1024 * 1024;
/// An open-ended range (`bytes=N-`, what a media element asks for) gets at most this much: the
/// element asks for the rest piece by piece. Answering with the whole file made a large video
/// (read in full, from the gallery on Android) never start.
const MAX_OPEN_RANGE: u64 = 4 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlobBytes {
    pub bytes: Vec<u8>,
    pub content_type: String,
    /// Size of the whole blob.
    pub total: u64,
    /// `Some((first, last))` (inclusive) when only part of the blob is returned.
    pub range: Option<(u64, u64)>,
    /// The blob hash: a strong validator and the cache key.
    pub etag: String,
}

pub async fn serve(
    core: &Arc<AppCore>,
    id: &str,
    kind: &str,
    range: Option<(u64, Option<u64>)>,
) -> Result<Option<BlobBytes>> {
    if kind == "cover" {
        // A cached cover crop, addressed by its blob hash rather than a photo id.
        let hash = hex::decode(id.trim())
            .ok()
            .and_then(|b| b.try_into().ok().map(Blake3Hash))
            .ok_or_else(|| anyhow!("not a cover hash"))?;
        return read_blob(core, &hash, "image/jpeg", range).await;
    }
    if let Some(rect) = kind.strip_prefix("face:") {
        return face(core, id, rect).await;
    }
    if let Some(rest) = kind.strip_prefix("album:") {
        // `album:<album id>:<kind>`: a photo of a shared album.
        let (album, kind) = rest
            .split_once(':')
            .ok_or_else(|| anyhow!("malformed album blob kind"))?;
        let (hash, mime, _) = core.shared_blob_ref(album, id, kind).await?;
        return read_blob(core, &hash, &mime, range).await;
    }
    let photo: Blake3Hash = {
        let b: [u8; 32] = hex::decode(id.trim())
            .ok()
            .and_then(|b| b.try_into().ok())
            .ok_or_else(|| anyhow!("not a photo id"))?;
        Blake3Hash(b)
    };
    let rec = core
        .record(&photo)
        .await?
        .ok_or_else(|| anyhow!("no such photo"))?;
    // A video's poster frame is its thumb in the library once a device made one; before that,
    // a poster this device made earlier may still wait in its old folder (`adopt_local_posters`).
    let kind = match kind {
        "poster" if rec.thumb.hash != rec.original.hash => "thumb",
        other => other,
    };
    if kind == "poster" {
        return Ok(std::fs::read(core.poster_path(&photo))
            .ok()
            .map(|bytes| BlobBytes {
                total: bytes.len() as u64,
                etag: format!("poster-{}", Blake3Hash::of_bytes(&bytes)),
                bytes,
                content_type: "image/jpeg".into(),
                range: None,
            }));
    }
    if kind == "motion" {
        // The video of a Live Photo: served like an original, and "not here" until it is fetched
        // (the viewer asks with `fetch_now`, as it does for an original).
        // The clip of a motion photo is a part of the photo's original (nothing stored of its
        // own), or a blob of its own.
        let motion = core
            .motion(&photo)
            .await?
            .ok_or_else(|| anyhow!("this photo has no video"))?;
        let Some(handle) = core.ln().await?.clip_source(&photo).await? else {
            return Ok(None);
        };
        return match read_handle(core, &handle, &motion.video.mime, &motion.video.hash, range).await
        {
            Err(e) if handle.hash != motion.video.hash => {
                // The clip is read from a gallery file that may be gone: sort that out as for
                // the original itself, and report the clip as not here.
                tracing::warn!("reading the video of {photo}: {e:#}");
                core.original_unreadable(&handle.hash).await?;
                Ok(None)
            }
            other => other,
        };
    }
    let (mut blob, mut bk) = match kind {
        "thumb" => (&rec.thumb, BlobKind::Thumb),
        "preview" => (&rec.preview, BlobKind::Preview),
        "original" => (&rec.original, BlobKind::Original),
        other => return Err(anyhow!("unknown kind `{other}`")),
    };
    if bk == BlobKind::Preview
        && shows_directly(&rec.original.mime)
        && core.blobs().size(&blob.hash).await?.is_none()
        && core.blobs().kept(&rec.original.hash).await?
    {
        // A device holding an original it shows as it is lets the preview go
        // (`LibraryNode::release_previews`): show the original, do not fetch the preview back.
        (blob, bk) = (&rec.original, BlobKind::Original);
    }
    if bk != BlobKind::Original
        && blob.hash == rec.original.hash
        && core.blobs().size(&blob.hash).await?.is_none()
    {
        // A video with no poster frame yet: its thumb and preview are the video itself. Fetching
        // it for an album cover or a list row stored whole videos as "thumbnails" (A-154).
        return Ok(None);
    }
    if core.blobs().size(&blob.hash).await?.is_none() && bk != BlobKind::Original {
        // Thumbnails and previews are small: get them for the retry.
        core.fetch_in_background(photo, bk);
    }
    if bk == BlobKind::Original
        && blob.mime.starts_with("video/")
        && core.blobs().size(&blob.hash).await?.is_none()
    {
        return stream_video(core, blob, range).await;
    }
    match read_blob(core, &blob.hash, &blob.mime, range).await {
        Err(e) if bk == BlobKind::Original => {
            // A gallery file this phone references may be gone: sort that out, and report the
            // original as not here so the viewer fetches it from another device.
            tracing::warn!("reading the original of {photo}: {e:#}");
            core.original_unreadable(&blob.hash).await?;
            Ok(None)
        }
        other => other,
    }
}

/// A video that is not here plays from the device that has it: each range the media element
/// asks for is read from there (only those pieces travel) and the original is not fetched. Not
/// here and not readable elsewhere is "not here", as for any original.
async fn stream_video(
    core: &Arc<AppCore>,
    blob: &shoebox_core::model::BlobRef,
    range: Option<(u64, Option<u64>)>,
) -> Result<Option<BlobBytes>> {
    let total = blob.size;
    // Always a piece: an unranged request would otherwise wait for up to 32 MiB to arrive.
    let (start, end, _) = span(Some(range.unwrap_or((0, None))), total);
    let bytes = if end > start {
        match core
            .ln()
            .await?
            .read_range_elsewhere(blob, start..end)
            .await
        {
            Ok(b) => b.to_vec(),
            Err(e) => {
                tracing::warn!("streaming {}: {e:#}", blob.hash);
                return Ok(None);
            }
        }
    } else {
        vec![]
    };
    Ok(Some(BlobBytes {
        bytes,
        content_type: blob.mime.clone(),
        total,
        range: Some((start, end.saturating_sub(1))),
        etag: blob.hash.to_string(),
    }))
}

/// Side of a face crop in pixels: sharp at 120 px on a 2× screen.
const FACE_PX: u32 = 256;

/// Face crops being cut at once: each decodes a whole preview or original.
static FACE_CUTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);

/// A face cut out of its photo (`kind=face:<left>,<top>,<right>,<bottom>`, fractions of the
/// photo), made once and kept in `face-crops/`. The webview gets a small JPEG instead of the
/// photo: on a phone the photo is often the original from the gallery, and a screen of faces
/// passed through Android's Java heap as whole originals ran it out of memory.
async fn face(core: &Arc<AppCore>, id: &str, rect: &str) -> Result<Option<BlobBytes>> {
    let rect: Vec<f32> = rect
        .split(',')
        .map(|v| v.parse::<f32>())
        .collect::<Result<_, _>>()
        .map_err(|_| anyhow!("malformed face box"))?;
    let rect: [f32; 4] = rect.try_into().map_err(|_| anyhow!("malformed face box"))?;
    let key = Blake3Hash::of_bytes(format!("{id}/{rect:?}/{FACE_PX}").as_bytes());
    let path = core
        .data_dir()
        .join("face-crops")
        .join(format!("{key}.jpg"));
    let done = |bytes: Vec<u8>| BlobBytes {
        total: bytes.len() as u64,
        etag: format!("face-{key}"),
        bytes,
        content_type: "image/jpeg".into(),
        range: None,
    };
    if let Ok(bytes) = std::fs::read(&path) {
        return Ok(Some(done(bytes)));
    }
    let _cut = FACE_CUTS.acquire().await?;
    // A video cover only ever has a poster: decoding video bytes as a picture fails.
    // Otherwise preview first; a missing preview (the S25 faces) falls back to the
    // original, then the thumb, so a face never waits on a fetch the screen watches.
    let rec = core
        .record(
            &hex::decode(id)
                .ok()
                .and_then(|b| b.try_into().ok().map(Blake3Hash))
                .ok_or_else(|| anyhow!("not a photo id"))?,
        )
        .await?;
    let kinds: &[&str] = if rec
        .as_ref()
        .is_some_and(|r| r.original.mime.starts_with("video/"))
    {
        &["thumb"]
    } else {
        &["preview", "original", "thumb"]
    };
    let mut photo = None;
    for kind in kinds {
        photo = Box::pin(serve(core, id, kind, None)).await?;
        if photo.as_ref().is_some_and(|p| p.range.is_none()) {
            break;
        }
    }
    let Some(photo) = photo else { return Ok(None) };
    if photo.range.is_some() {
        // Larger than one unranged read: not a picture to cut faces from.
        return Ok(None);
    }
    let crop =
        tokio::task::spawn_blocking(move || shoebox_media::face_crop(&photo.bytes, rect, FACE_PX))
            .await??;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(&path, &crop.bytes)?;
    Ok(Some(done(crop.bytes)))
}

/// A `Range: bytes=first-[last]` header value (one range).
pub fn parse_range(value: &str) -> Option<(u64, Option<u64>)> {
    let spec = value.strip_prefix("bytes=")?;
    let (a, b) = spec.split_once('-')?;
    Some((
        a.parse().ok()?,
        if b.is_empty() {
            None
        } else {
            Some(b.parse().ok()?)
        },
    ))
}

/// What to send for `range` of a blob of `total` bytes: `(start, end exclusive, partial)`.
fn span(range: Option<(u64, Option<u64>)>, total: u64) -> (u64, u64, bool) {
    match range {
        None if total <= MAX_UNRANGED => (0, total, false),
        None => (0, MAX_UNRANGED, true),
        Some((first, last)) => {
            let first = first.min(total);
            let end = match last {
                Some(l) => (l + 1).min(total),
                None => first.saturating_add(MAX_OPEN_RANGE).min(total),
            };
            (first, end.max(first), true)
        }
    }
}

/// The bytes (or a range) of a blob that is on this device; `None` if it is not.
async fn read_blob(
    core: &Arc<AppCore>,
    hash: &Blake3Hash,
    mime: &str,
    range: Option<(u64, Option<u64>)>,
) -> Result<Option<BlobBytes>> {
    read_handle(core, &BlobHandle::whole(*hash), mime, hash, range).await
}

/// The bytes (or a range) of what `handle` names (a blob, or a part of one), if it is here.
async fn read_handle(
    core: &Arc<AppCore>,
    handle: &BlobHandle,
    mime: &str,
    etag: &Blake3Hash,
    range: Option<(u64, Option<u64>)>,
) -> Result<Option<BlobBytes>> {
    let Some(total) = core.blobs().handle_size(handle).await? else {
        return Ok(None);
    };
    let (start, end, partial) = span(range, total);
    let bytes = if end > start {
        core.blobs().read_handle(handle, start..end).await?.to_vec()
    } else {
        vec![]
    };
    Ok(Some(BlobBytes {
        bytes,
        content_type: mime.to_string(),
        total,
        range: partial.then_some((start, end.saturating_sub(1))),
        etag: etag.to_string(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_open_range_of_a_large_blob_is_one_piece() {
        let total = 140 * 1024 * 1024;
        assert_eq!(span(Some((0, None)), total), (0, MAX_OPEN_RANGE, true));
        let (start, end, _) = span(Some((total - 10, None)), total);
        assert_eq!(
            (start, end),
            (total - 10, total),
            "the last piece ends at the end"
        );
        assert_eq!(span(Some((10, Some(19))), total), (10, 20, true));
        assert_eq!(span(Some((total + 5, None)), total), (total, total, true));
        assert_eq!(span(None, 1000), (0, 1000, false));
    }
}
