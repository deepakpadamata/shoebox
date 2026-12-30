# Native migration plan (post-v0.1)

Svelte + Tauri stays for v0.1. Native comes when the tripwire fires
(decision #23): 100k-photo timeline janks on a mid-range phone, or the
memory budget needs the WebView's ~190 MB. Then the *whole shell* for one
platform goes native at once (never screen-by-screen):

- **iOS/iPad:** SwiftUI + UniFFI, reusing `AppCore` + `shoebox-perf`.
- **Android:** Compose + UniFFI.
- **Desktop:** stays Tauri/Svelte.

Rules while waiting: no Tauri types in `AppCore` (checked by
`scripts/check-native-ready.sh`); logic, state and policy live in Rust;
events are plain structs, not Tauri events. See `api.md` (UniFFI surface)
and `triggers.md` (exit criteria).
