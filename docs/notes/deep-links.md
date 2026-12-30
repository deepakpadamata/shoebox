# Deep links — plan (do after the site is set up)

Status 2026-12-31: **none implemented.** Today a pairing ticket is pasted
(`Onboarding.svelte`) or scanned by QR. The app has no URL scheme, intent
filter or universal link.

## Goal

`https://shoebox.dpkp.dev/pair?ticket=shoebox-pair1…` (and `…/join?album=…`)
opens the app with the ticket pre-filled — no copy/paste, no QR needed on
the same screen. The custom scheme `shoebox://pair?ticket=…` is the fallback
when the app is not installed.

## Shape

1. **Site**: `shoebox.dpkp.dev/pair` (static, in `site/`) shows the ticket,
   a "Open in Shoebox" button (`shoebox://pair?ticket=…`), and the paste box
   for when the app is missing. No server state.
2. **Native**: Tauri deep-link plugin (or macOS `onOpenURL` / Android
   `intent-filter` for `shoebox://`) emits the URL to the UI; `App.svelte`
   routes `#/pair?ticket=…` into Onboarding with the field pre-filled.
   iOS universal links need an Apple App Site Association file at
   `shoebox.dpkp.dev/.well-known/apple-app-site-association` (App ID + team).
3. **Security**: ticket is a capability — treat the URL like the QR: show
   the six-digit code on both sides before joining (already the pairing
   flow). Expired/invalid ticket = the existing join error.

## Order

Site first (done: `shoebox.dpkp.dev` live), then the native plugin, then
universal links last. Until then, QR + paste stays the only path.
