# Web albums and Shoebox Cloud — status in detail (2026-12-31)

Epic W1. Design: `planning/epics/W1-web-albums-and-cloud.md`. Everything below is
already built and tested; what is missing is deployment and browser coverage.

## The idea

A share link is a key, not an account. The key lives in the link's `#fragment`,
which browsers never send to a server:

```
https://view.shoebox.dpkp.dev/a#<mode>.<locator>.<share-key>
```

The viewer page is static. It fetches **encrypted** bytes, decrypts in the
browser, and checks each blob against its BLAKE3 id. Two transports share one
decode path:

| | Cloud (default) | Live (free) |
|---|---|---|
| Bytes from | Shoebox Cloud (ciphertext) | Sharer's online keeper/device, over iroh via a relay |
| Works with sharer's devices off | Yes | No (sheet says so) |
| Cost | Storage + egress (free quota, then paid) | Relay bandwidth only |
| Viewer code | Same | Same, plus a small WASM iroh client (5.2 MB, Live only) |

## Cloud (`apps/cloud`, W1-02…W1-05, W1-09)

- **Encryption**: `k_b = HKDF(library_cloud_secret, blake3(plaintext))` — one key
  per blob, content-derived; `library_cloud_secret` derives from the root key
  and is derived from the root key (stored on every device). Golden-byte tests; 1 GiB in 10.7 MB resident.
- **Share manifest** (`shoebox-core::share`): album name, item dates/sizes, and
  per item the `{cid, k_b}` of thumb/preview (original only if the sharer ticked
  "allow full-size downloads"). Sealed, signed by a device key. 50k items =
  9.2 MB — under 10 MB but close.
- **Service** (`apps/cloud`): signed owner calls (`Authorization: Shoebox <hex>`,
  5-minute clock skew), upload tokens with quota reservation (507 over),
  commit, ranged reads, revocation-aware certs, share put/delete with
  versioning (lower version = 409), per-share rate limits (600 req/min,
  1 Gi Escalated GiB/day) and per-address limits. The server knows byte
  counts, `cid`s, `share_id`s, times and IPs — never content, names or keys.
  Tests assert no plaintext or key in the data dir. S3-compatible bucket
  backend with presigned PUT/GET, checked against MinIO and in the browser.
- **Sharer side**: `LibraryNode::create_web_share` etc., 7 end-to-end tests
  against the real service. Personal albums only — shared (M5) albums and
  progress events not yet.
- **Cloud keeper**: backup, restore of blobs and state, free-up counts the
  cloud copy. Missing: copy-count/at-risk display, app screens, phone
  policy, empty-machine restore from the kit, 10k scale, purge of cloud blobs.

## Viewer (`apps/web-viewer`, W1-06…W1-08, W1-11)

- Grid by day, full-screen viewer, motion photos play, one-photo download or
  all-as-zip built in the browser. No analytics, no third-party scripts,
  strict CSP, `Referrer-Policy: no-referrer` (so the fragment cannot leak).
- **Checked**: Chromium against a real share, including Live mode over the
  n0 relay from one serving device.
- **Not checked**: Safari, Firefox, any phone, 5,000-photo budgets,
  accessibility audit, relay traffic at scale.
- **W1-11** (recipients adding photos): spike only — design note (recommend
  defer) + a Rust test of the sealed inbox box. No browser page, no upload
  route yet.

## Free service and takedown (W1-10)

Free and open for now (decision 2026-11-03): one quota for all libraries,
subscriptions/payment deferred. Report + takedown done; policy text,
suspension and a data-listing test not done. **Not deployed anywhere real** —
deploy is Cloudflare Worker `shoebox` or a self-hosted compose + Caddy stack
(`docs/notes/cloud-deploy.md`).

## Bottom line

The format and service are done. What remains is: deploy the service,
check Safari/Firefox/phone, add the M5/shared-album sharer path, and finish
the cloud-keeper screens. Nothing in the format needs to change.
