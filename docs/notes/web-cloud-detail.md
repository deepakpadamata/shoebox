# Web / Cloud — what works, what doesn't (2026-12-31)

Everything in this file is code, not a plan. "Works" means built and tested;
"left" means a named gap, not an unknown.

## Scope note (2026-12-31)

Cloud **keeper** is out of scope: nothing is stored in the cloud. Only the
read-only, single-album viewer remains (see `docs/notes/viewer.md`).

## Already working

### The link is a key, the bytes are ciphertext
- `crates/shoebox-core/src/cloud.rs` (214 lines): `CloudSecret` (from the
  root key, in the recovery kit), `BlobKey = HKDF(secret, blake3(plaintext))`,
  `Sealed` = ChaCha20-Poly1305 + `cid = blake3(ciphertext)`. Golden bytes;
  1 GiB sealed in 10.7 MB resident.
- `crates/shoebox-core/src/share.rs` (369 lines): `ShareKey`, `Manifest`
  (album name, item dates/sizes, per-item `{cid, k_b}` for thumb/preview,
  original only if the sharer ticked "allow full-size downloads"), `ShareUpload`
  (sealed manifest + id list + expiry), `ShareLink`. Signed by a device key.
  50k items = 9.2 MB (under 10 MB, close).
- `crates/shoebox-core/src/cloud_auth.rs`: `CloudAuth` — a device cert +
  admin chain signed over method/path/query/time/body hash, 5-minute skew.
  (The admin chain is the compat no-op now; every device is an admin.)

### The service (`apps/cloud`, ~3,200 lines)
- `api.rs` (1,486): owner calls — `POST /v1/uploads` (tokens, quota reserve,
  507 over), `PUT` bytes (length-checked, hash-checked, 422), `commit`,
  `GET/DELETE /v1/blobs/{cid}` (ranged, 409 in-use), `GET/DELETE
  /v1/objects/{name}` (encrypted snapshots, ≤512 MiB), `PUT/DELETE
  /v1/shares/{share_id}` (versioned, lower = 409), `GET /v1/usage`,
  `POST /v1/library/certs` (revocations). Public: `GET /s/{id}/m` (manifest)
  and `GET /s/{id}/b/{cid}` (blob, only if the share lists it; unknown =
  404, expired = 410 for a week, then deleted). Per-share 600 req/min,
  1 GiB/day; per-address 1,200 req/min.
- `store.rs` (960), `meta.rs`, `disk.rs`, `limits.rs`, `s3.rs` (200):
  local disk or S3-compatible bucket with presigned PUT/GET (checked
  against MinIO and in the browser). Tests through the router assert no
  plaintext or key ever lands in the data dir.
- `main.rs`: flags/env for data dir, listen, viewer dir, quotas, `--closed`,
  `--s3-endpoint`, `--trust-proxy`, `--csp-connect`.

### The sharer side and UI
- `crates/shoebox-node/src/web_share.rs`: `create_web_share`,
  `update_web_share`, `revoke_web_share`, `web_shares`, `web_share_is_stale`,
  `reported_web_shares`. 7 end-to-end tests against the real service.
  `apps/desktop-mobile/src-tauri/src/web_links.rs` + `WebLinkSheet.svelte`:
  one link, options below (full-size, end date), stale detection,
  delete-album stops web links first. Album delete calls
  `ln.revoke_web_share` for every share (core.rs:1961).
- **Personal albums only.** Shared (M5) albums cannot be web-shared yet,
  and there are no progress events for the upload.

### The viewer (`apps/web-viewer`, ~600 lines JS)
- `viewer.js` (508): grid by day, full-screen viewer with swipe, motion
  photos play, one-photo download, all-as-zip built in the browser
  (`zip.js`, 89 lines). Decrypt + BLAKE3-check in the page.
- `crates/shoebox-web` (203 lines): WebAssembly build of `shoebox-core`
  (170 KB, 75 KB gz) — one implementation of the format, no JS crypto.
- **Live mode**: browser runs a WASM iroh client (5.2 MB, Live only),
  ALPN `shoebox/webview/0`, serving devices answer "manifest" / "blob cid"
  over a relay. Checked in Chromium from one serving device.

## Not yet done

| Gap | Why it matters | Size |
|---|---|---|
| **Deploy** | Nothing runs anywhere real. Cloudflare Worker `shoebox` or compose+Caddy (`docs/notes/cloud-deploy.md`). | Days |
| **Safari / Firefox / phone** | Viewer checked only in Chromium; no phone, no 5,000-photo budget, no accessibility audit. | Days |
| **Shared (M5) albums as web shares** | Sharer side is personal-album only. | A week |
| **Cloud keeper screens** | Backup/restore works; no copy-count/at-risk, app screens, phone policy, empty-machine restore, 10k scale, cloud-blob purge. | Weeks |
| **W1-11 guest uploads** | Spike only: sealed inbox box (Rust test), no browser page, no upload route. | A week+ |
| **W1-10 policy** | Report + takedown done; policy text, suspension, data-listing test missing. Free + open, no payment. | Days |
| **Relay traffic** | Live mode unmeasured beyond one device. | Measure |

## Bottom line

The format, service, sharer and viewer are real and tested. The remaining
work is deployment, browser coverage, the shared-album sharer path, and
the cloud-keeper screens — not a redesign.
