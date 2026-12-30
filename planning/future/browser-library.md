# Future goal: the whole library in the browser

Status: idea, pinned 2026-12-31. Not scheduled.

## The goal

A browser tab that is a full Shoebox device: sync the whole library (not
one album), view it, and edit it — albums, favourites, deletes, people —
from anywhere, with the relay as the only transport.

## Why it is possible

- Sync is incremental Loro updates over `shoebox/loro/0`
  (`export_updates_for`): first sync = full doc (~60 MB at 100k), then
  tiny updates.
- Writes are `StateEntry` records signed by a device cert — the same as
  a phone. A QR pairing gives the browser a short-lived device cert.
- iroh already runs in WASM (Live viewer, relay only, no UDP).

## Needs

- Loro in WASM (untested), IndexedDB persistence for the doc.
- Write ops on the webview ALPN + a management page.
- A device online (keeper best) while in use.

## With the cloud keeper

The browser client and the cloud keeper are complementary: the keeper
holds the ciphertext + syncs the doc, so the browser never needs a home
device awake — it syncs from the cloud keeper and writes back through
it. Either alone is slow; together the browser is a real device.
