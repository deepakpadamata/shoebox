# Testing framework — proposal

Brainstormed from `test-coverage.md` (1 Jan 2027). Goal: catch
regressions in three places the current suite misses — the
**journey** (J1–J20 in `journeys.md`), the **device** (simulator
and real), and the **numbers** (perf budgets).

## Principles

1. **Test the journey, not the function.** Every J1–J20 gets one
   integration test that drives the real binaries / real stores
   and asserts the user-visible outcome (devices seen, photos
   present, badge truthful).
2. **Deterministic by default.** Fake clock, seeded RNG, scripted
   partitions, loopback. A test that needs the internet is a
   *nightly*, never a PR gate.
3. **Budgets are assertions.** A p95 over budget is a failing
   test, not a slower doc table. Numbers live in
   `docs/notes/perf.md` and are enforced, not admired.
4. **Layers, each cheap to run.** Unit (seconds) → property →
   conformance → integration → simulator → real-network.
   CI runs the cheap layers on every push; expensive ones are
   scheduled, never skipped silently.
5. **One source of truth per behaviour.** Conformance suites
   already do this for stores; extend the idea to ML, CLI, UI.

## Layer 1 — Unit & property (exists, strengthen)

Keep `cargo test` + `proptest`. Add:

- `cargo insta` snapshots for CLI output (`shoebox-keeper
  status --json`, `devices`, `index status`), `perf.jsonl`
  shape, and generated TS bindings — a format change becomes a
  reviewed diff, not a surprise.
- `cargo fuzz` targets: `shoebox-core` codec, `shoebox-search`
  query parser, `shoebox-media` EXIF/Takeout parsers, the web
  viewer manifest. Nightly, 10 min each, corpus in `fixtures/`.
- Mutation testing (`cargo-mutants`) on `shoebox-core` merge
  rules only — the rules everything else trusts. Weekly.
- Coverage: `cargo llvm-cov` in CI, badge + per-crate floor
  (start: `shoebox-core`/`shoebox-search` 85% line, others 70%).
  Coverage is a floor, not a target — it catches *unexercised*
  code, not wrong code.

## Layer 2 — Conformance (exists, extend)

The three-store conformance suite is the model. Extend the
same pattern to:

- **ML backends**: one suite asserting the same `.onnx` file
  gives the same embeddings on CPU / CoreML / NNAPI / CUDA
  (tolerance, not exactness) — catches EP regressions like
  CUDA OOM killing a session.
- **Importers**: Takeout, iCloud, watched folder, drag-drop —
  one fixture corpus, one assertion set.
- **CLI**: `shoebox-keeper` and `shoebox-dev` against the same
  scripted scenario.

## Layer 3 — Integration: journey tests

New crate `crates/shoebox-journey` (or `tests/journeys/`), one
file per journey, driving `shoebox-testkit::Cluster` plus the
real `AppCore` / HTTP bridge. Each test asserts the
user-visible claim from `journeys.md`:

```
j02_join_sees_peers_and_photos        # grant carries devices+photos
j05_backup_waits_for_folder_choice    # toggle imports nothing first
j08_revoked_device_sees_removed       # membership poll fires
j11_web_link_serves_one_album_only    # /a + manifest + blob only
j13_merge_keeps_target_name           # named + unnamed, both ways
j16_lost_all_devices_starts_new      # no phrase, new library
j18_pair_deep_link_prefills_ticket   # /pair?ticket=…
```

The `Cluster` API already has partitions, offline, fake clock.
Add: `latency` / `loss` / `throttle` (delay, drop, bandwidth),
`kill` (drop a node mid-sync), `disk_full` (quota), and a
`Scenario` builder so a test reads like the journey: *given*
two devices, *when* one deletes while partitioned, *then*
both converge and the original survives 30 days.

`scripts/real-network/scenario.py` is the seed: generalise it
into a Rust driver (`shoebox-scenario`) that can run `--local`
(loopback), `--vps` (nightly), or `--device` (real S25/nest)
from the same script.

## Layer 4 — Device simulators

**iOS Simulator** (macOS CI, free):

- `xcodebuild test` for `ShoeboxPhotos` (exists) plus a seeded
  PhotoKit library fixture: full access vs limited access,
  `scan(token:mode:)` counts/folders/ids, token round-trips.
- UI tests (XCUITest) for J1/J2/J5/J13 on the simulator:
  create library, pair, choose folders, name a person.
  The simulator is where the "Choose folders does nothing"
  bug would have been caught.

**Android Emulator** (Ubuntu CI, `arm64-v8a`, API 35):

- Kotlin unit tests for the `PhotoLibraryPlugin` scan modes
  (counts/folders/ids) and `readPicked` off-main-thread.
- Espresso / Compose UI tests for J1/J2/J5/J9/J13.
- Seed MediaStore via `adb shell` + a fixture corpus; assert
  the S25 regressions: 3-column People grid, no main-thread
  scan, backup imports only after folder choice.

**Desktop**: `xvfb` + the real Tauri app under `cargo test`
for the HTTP bridge (exists) plus a Playwright pass over the
Vite dev server for the UI happy path (J1→J9). Playwright is
the only browser coverage for J11 (web viewer) too — run it
against `site/` + the viewer build, not a live relay.

**Simulators are not devices.** Keep a real-device matrix
(nest keeper, S25, iPad, Mac) as the nightly gate; simulators
catch logic, devices catch drivers, radios, and GPU EPs.

## Layer 5 — Performance & profiling

`shoebox-perf` already logs everywhere; the framework enforces:

- **Budgets as CI gates**: `perf-summary.py` output compared
  to `docs/notes/perf.md` budgets in `ci.yml` (p95, not max);
  `store-bench` keeps its gate, `device_bench` gets one.
  A regression >10% p95 on the same runner fails the PR.
  Baselines stored per runner class (GitHub VM, nest, S25)
  in `perf/baselines.json`, diffed like `real-network/compare.py`.
- **Criterion** for hot paths (`at_risk`, `LibraryState`
  queries, `buildLayout`/`visibleRows`) with `criterion`'s
  regression detection, not hand-kept tables.
- **Profiling in CI**: flamegraph (`cargo flamegraph` /
  `perf` on Linux, Instruments on macOS) attached to every
  `perf.jsonl` artifact; `heaptrack` / `dhat` for RSS budgets
  at 100k. A heap profile is a test report, not a debug session.
- **Device perf**: `device_bench` on the S25 (via `adb`) and
  nest (via SSH) nightly — image encode, faces, text, OCR
  ms/photo, RSS idle/after-search, battery (iOS/Android APIs).
  The "text encoding 95 ms > 50 ms budget" miss should be a
  red nightly, not a footnote.
- **Sync perf**: `fetch_bench` + first-sync peak RSS at 100k
  (budget < 600 MB) as a scheduled gate, not a one-off.
- **Instrumentation discipline**: every hot path gets a
  `Timer`/`counter` (already the pattern); new code without a
  perf event is a review comment. `perf.jsonl` schema gets an
  `insta` snapshot test so events can't silently rename.

## Layer 6 — Chaos & endurance

- **Property-based sync**: proptest generates random
  partition/heal/kill schedules over a cluster; invariant:
  after heal, all live devices converge and no original is
  lost. This is `failures.rs` generalised.
- **Endurance**: 1,000-photo corpus, 24 h soak on nest,
  restart the keeper mid-sync hourly, assert convergence and
  RSS stability (the `scale-endurance.md` story, automated).
- **Clock & time**: fake-clock tests for 30-day purge,
  7-day invite expiry, 90-day web link, 48 h indexer takeover.
- **Network**: `tc`/`netem` on nest for latency/loss; relay
  forced by blocking direct paths.

## Roadmap

| Phase | Scope | Gate |
|---|---|---|
| **0 — this week** | `llvm-cov` floors, `insta` snapshots, un-`#[ignore]` the 10k/50k tests into a `ci-scale` job, `perf-summary` budget gate in `ci.yml` | PR |
| **1 — this month** | `shoebox-journey` J1–J20 integration tests, iOS Simulator + Android Emulator suites, `shoebox-scenario` generalising `real-network` | PR + nightly |
| **2 — next quarter** | criterion + flamegraph/heap CI, S25/nest device bench nightly, chaos proptest, `cargo fuzz` nightly | nightly |
| **3 — before 1.0** | real-device farm (nest, S25, iPad, Mac) as the release gate, mutation on merge rules, ML quality gates (recall@k, OCR accuracy) | release |

## Tooling shortlist

`cargo-nextest` (parallel, flaky retries) · `cargo-insta` ·
`cargo-fuzz` · `cargo-llvm-cov` · `criterion` · `cargo-mutants` ·
`xcodebuild` / `simctl` · Android Emulator + Espresso ·
Playwright · `cargo flamegraph` + `heaptrack` · `tc`/`netem` ·
existing: `shoebox-testkit`, `shoebox-perf`, `store-bench`,
`device_bench`, `scripts/real-network`.

## What success looks like

A PR that breaks J2's grant, J5's folder gate, or J11's `/a`
routing fails in CI in under 10 minutes. A perf regression
fails with a diff, not a hunch. A new platform (Windows,
iPad) lands with a simulator suite, not a screenshot.
