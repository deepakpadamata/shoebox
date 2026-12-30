# Builds — every push builds every platform

`.github/workflows/builds.yml` (and `scripts/build-all.sh` locally) always
produces, on every push and PR:

| target | how | artifact |
|---|---|---|
| **iOS** (simulator + device) | `cargo tauri ios build` on `macos-latest`, Rust `aarch64-apple-ios-sim` + `x86_64-apple-ios-sim` + `aarch64-apple-ios` | `.app` / `.ipa` (unsigned in CI) |
| **macOS** | `cargo tauri build --target universal-apple-darwin` | `.app` / `.dmg` (unsigned in CI) |
| **Linux CLI** | `cargo zigbuild --release -p keeper --target x86_64-unknown-linux-musl` (fallback: plain `cargo build`) | `shoebox-keeper` tarball |
| **Android** | `cargo tauri android build --debug --apk --target aarch64` | debug APK |

Release signing (Apple cert, Android keystore) stays in `release.yml`.
Test devices: see `docs/notes/devices.md` — an iPad joins the list soon;
add its UDID as `TEST_IPAD_UDID` and it gets a `xcodebuild` device build.
