# UniFFI surface

Target: a `shoebox-app` crate exposing `AppCore` (today in
`apps/desktop-mobile/src-tauri/src/core.rs`) via UniFFI, plus
`shoebox-perf` init. All `AppCore` methods already return plain
`Result<T>` with `serde` types in `types.rs` — the extraction is a move,
not a rewrite. Events: one `AppEvent` callback, no Tauri event names.
First step (no native code yet): extract `shoebox-app` and re-export;
`desktop-mobile` becomes a thin Tauri adapter over it.
