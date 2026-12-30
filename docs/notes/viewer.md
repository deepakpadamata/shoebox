# Viewer status — one album, read-only (2026-12-31)

Cloud keeper is out of scope: nothing is stored in the cloud. The viewer
is the only cloud-adjacent thing left, and it is a read-only window on one
album.

## Serving: Live only, highest quality (2026-12-31)

- **No "keep online"**: the Cloud (kept-online) option is removed from the
  share sheet. Links are Live only, served from your devices.
- **No "allow full-size" toggle**: downloads always take the highest
  quality on the serving device: `item.original ?? item.preview` in
  `viewer.js`. Phone has originals, Mac has previews → a viewer sees
  **previews** (thumbs/previews are staged per photo, skipped only if
  neither is on the serving device), and download takes the preview.
- **Share on phone, go offline, Mac online**: yes, if the Mac adopts the
  link. `create_live_share` records up to 4 servers; `sync_live_shares(true)`
  (now also on Refresh, and on the keeper's `web serve`) seals the album on
  the Mac, which then answers for the same link. Until it refreshes, only
  the phone serves.

## One album at a time: yes

- A link is one `WebShare` for one `AlbumId`: `create_web_share` /
  `create_live_share` seal that album's manifest (`share.rs` `Manifest`),
  `viewer.js` renders one album (`m.album`, one manifest, items sorted).
  There is no "all albums" or "library" link, and no way to browse from
  one album to another.
- Live mode serves exactly that album's folder: `answer_webview` answers
  only ops `1 manifest` / `2 blob`, for a share id the caller already
  knows, and only while that share is still in the library and unexpired
  (≤ 90 days for Live, ≤ 30 for full-size Cloud). No other album, no
  member list, no record.
- The Cloud path (`apps/cloud`) stores only what a share uploaded: a
  share's blobs and manifest. A viewer never sees the rest of the
  library, even if it is stored there.

## Read-only: yes

- The webview protocol has two ops (manifest, blob). There is no write op:
  no add/remove, no favourite, no delete, no rename. A viewer can only
  download (one photo, or all as a zip) and report a bad album.
- The sharer manages the link from the app (create, update, rotate,
  revoke, refresh) — `web_links.rs` / `WebLinkSheet.svelte`.

## QR from the phone → manage the whole library in a browser: no

Today's QR codes are: pairing (Onboarding/Devices — needs the app + six
digits) and album invitations (Albums — needs the app + both online).
Neither gives a browser any write access, and a browser cannot reach a
device directly anyway (relay only).

To make it real you would need, in order:

1. A **library ticket**: a device cert + capability (like `PAIR_ALPN`)
   encoded in the QR, with an expiry and a single device — not the whole
   library's root.
2. **Write ops** on the webview ALPN: add/remove album items, favourite,
   delete, rename — each signed by the ticket, each a library record.
3. A **browser management page**: album list, viewer, and the write ops
   above, scoped to the ticket. The current viewer is a single-album,
   read-only page.

That is a new feature (call it W1-12), not a viewer tweak. The read-only
single-album viewer is the only thing that exists.
