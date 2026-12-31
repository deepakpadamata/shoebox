# Deep links

Status 2026-12-31: **none implemented.** Today a pairing ticket is pasted
(`Onboarding.svelte`) or scanned by QR. The app has no URL scheme, intent
filter or universal link.

## Domain & package alignment

- **Do not use `dev.dpkp.shoebox`.** That parses as subdomain `dpkp` of
  `shoebox.dev` (TLD `.dev`). A dev host under the domain we own is
  `dev.shoebox.dpkp.dev` or `shoebox-dev.dpkp.dev`.
- **Alignment is nice, not required.** The app identifier is already
  `org.shoebox.desktop` (Android `applicationId`, iOS bundle ID, Tauri
  identifier). Universal/App Links verify against the *identifier + signing
  cert*, not against the domain string. Renaming to `dev.dpkp.shoebox`
  (reversed-domain form) would mean a new app identity: new data dir,
  reinstall on every device. Keep `org.shoebox.desktop`; only the
  `.well-known` files need to name it.

## Registration (per platform)

| Platform | Register |
|---|---|
| Android | `intent-filter` (`autoVerify`) for `https://shoebox.dpkp.dev/*` and `shoebox://` in the manifest; `/.well-known/assetlinks.json` on the site naming `org.shoebox.desktop` + the release cert SHA-256 fingerprints. |
| iOS | `apple-app-site-association` (no extension) at `/.well-known/` naming team `J6RDFYB5LY` + `org.shoebox.desktop`; Associated Domains entitlement. |
| macOS | `CFBundleURLTypes` for `shoebox://`; universal links via the same Associated Domains entitlement. |
| All | Tauri deep-link plugin (or `onOpenURL` / `intent-filter`) → UI routes `#/pair?ticket=…` etc. into the existing screens. |

`shoebox://` is the fallback scheme when the app is not installed.

## Proposed links

Capability links (the URL itself is a secret — treat like the QR):

1. **Pairing** — `https://shoebox.dpkp.dev/pair?ticket=shoebox-pair1…`
   Opens Onboarding with the ticket pre-filled. Covers both "Add a device"
   and the keeper `pair` flow. (Already planned.)
2. **Shared-album join** — `https://shoebox.dpkp.dev/join?invite=<album-invite>`
   Opens Albums → join, invitation pre-filled. Replaces the QR in
   `Albums.svelte`. (New.)
3. **Open a shared album in-app** — `https://shoebox.dpkp.dev/album#<share-fragment>`
   Same fragment as the web viewer link (`/a#…`), but if the app is
   installed it opens the album inside the app (and downloads originals)
   instead of the web viewer. (New; needs the app to know the share.)
4. **Recovery** — `https://shoebox.dpkp.dev/recover?phrase=<24 words>`
   Pre-fills the recovery phrase. Nice, but 24 words in a URL bar is ugly
   and leaks in history — only if the recovery-kit decision keeps it.

Plain links (no capability — safe to share freely):

5. **Search** — `https://shoebox.dpkp.dev/search?q=lisbon`
   Opens the app on Search with the query. (New; trivial, no state.)
6. **Set viewer** — `https://shoebox.dpkp.dev/viewer?url=<viewer-root>`
   Pre-fills Settings → Advanced → Connection viewer field. (New; only
   useful for support/debugging.)

Explicitly **not** proposed: `/album/<id>` (an album ID alone carries no
capability — another device can't open it without a share), `/photo/<id>`
(same), `/settings` (nothing to pre-fill).

## Shape

1. **Site**: static pages `site/pair`, `site/join`, `site/album` (and
   `search`, `viewer`) showing the value, an "Open in Shoebox" button
   (`shoebox://…`), and the paste box when the app is missing. No server
   state. Paths must not collide with the viewer/API routes (`/a`, `/v1`,
   `/s`, `/report`, `/u`, `/admin`) — these don't.
2. **Native**: Tauri deep-link plugin emits the URL to the UI; `App.svelte`
   routes it into Onboarding / Albums / Search with fields pre-filled.
3. **Security**: show the six-digit code on both sides before joining
   (already the pairing flow). Expired/invalid ticket = the existing join
   error.

## Order

Site pages + `.well-known` files first, then the native plugin, then
universal/App Links last. Until then, QR + paste stays the only path.
