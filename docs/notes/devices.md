# Test devices

| device | role | notes |
|---|---|---|
| Samsung S25 (Android 17) | primary phone | `dumpsys meminfo org.shoebox.desktop` for perf |
| MacBook Air (Apple silicon) | primary desktop | keeper + app |
| nest (Ryzen 5 3600, x86_64 Linux) | keeper | musl build, `shoebox-keeper` |
| **iPad (coming)** | iOS/iPadOS | add UDID as `TEST_IPAD_UDID`; builds in `builds.yml` `ios` job; PhotoKit + BGTaskScheduler checks |

iPad acceptance: joins a library by pairing, camera-roll backup, shared
albums, search, and background sync best-effort — same v0.1 iOS scope as
the phone, no iPad-only features in v0.1.
