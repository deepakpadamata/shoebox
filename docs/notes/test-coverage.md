# Test coverage report — 1 Jan 2027

Measured on `main` at `e88235d` (plus the uncommitted journeys doc).
Counts are from `grep`, not from CI: `#[test]` / `#[tokio::test]`
in Rust, `it(`/`test(` in Vitest, `@Test` in Swift. No coverage
tool (llvm-cov, tarpaulin) is wired up, so **line/branch coverage is
unknown** — only test *counts* and what they exercise are reported.

## The numbers

| Suite | Tests | Where | Run by |
|---|---|---|---|
| Rust unit + integration | **669** | `crates/*/tests`, `apps/*/tests`, `xtask/tests`, 45 `mod tests` inline | `cargo test --workspace` (CI, Ubuntu + macOS) |
| UI logic (Vitest) | **65** | `apps/desktop-mobile/ui/src/**/*.test.ts` (9 files) | `npm test` (CI) |
| Swift PhotoKit | **11** | `native/ShoeboxPhotos/Tests` | macOS CI only |
| Android (Kotlin) | **0** | no `.kt` outside generated `gen/` | — |
| Property-based | **6** `proptest!` macros | `shoebox-core` (merge), `shoebox-search` (people) | `cargo test` |
| UI component / E2E | **0** | no Playwright, Maestro, Espresso, XCUITest | — |
| Simulator | **0** | no `xcrun simctl`, no Android emulator | manual only |
| Benchmarks | **4 tools** | `store-bench`, `device_bench`, `fetch_bench`, `at_risk_perf` | manual / examples |
| Real-network | **1 scenario** | `scripts/real-network/scenario.py` | nightly, **not yet run** (needs VPS secret) |

27,336 LOC of tests vs 94,480 LOC of Rust (29%). The biggest suites:
`shoebox-store` (256 KB), `shoebox-node` (148 KB), `shoebox-store-docs`
(116 KB), `apps/cloud` (108 KB), `shoebox-core` (88 KB).

## What is well covered

- **Merge / identity / pairing** (`shoebox-core`): `merge_props`
  (proptest), `identity`, `pairing`, `rotation`, `revocation`,
  `share`, `codec`. Conformance suites run the same tests against
  three backends: `shoebox-store-mem`, `-loro`, `-docs`.
- **Sync failure scenarios** (`shoebox-store/tests/failures.rs`,
  `shoebox-testkit` cluster with partitions + fake clock): offline
  edits, delete-racing-favorite, late keeper, revocation
  mid-transfer, disk-full, clock skew — each asserts *no original
  lost* and *copy counts are truthful*.
- **Search**: facts, places, shards, labels, people (incl. merge
  and "not Ana" racing regroup), vectors, OCR.
- **Keeper CLI / daemon**: `apps/keeper/tests/{cli,daemon}.rs`;
  `desktop-mobile/src-tauri/tests` covers backup, diagnostics,
  upgrade, HEIC, HTTP bridge, shared albums.
- **Media import**: `shoebox-media/tests` — Takeout, iCloud,
  strip (location), analyze.
- **UI pure logic**: `search.test.ts` (24), `timeline.test.ts`
  (11), `activity`, `albumlist`, `format`, `gestures`, `poster`,
  `safety` — the logic, not the components.

## What is thin or missing

| Journey (see `journeys.md`) | Coverage | Gap |
|---|---|---|
| J1 create library | unit + manual | no onboarding flow test; role defaults untested end-to-end |
| J2 join (grant) | unit | grant devices/photos regression only caught by hand (2026-12-31) |
| J3/J4 keeper pair | `daemon.rs`, nightly scenario | no test for terminal QR / `--storage` default |
| J5 camera backup | `BackupCard` logic, Swift scan | folder-gate regression (import-before-choice) not in a test |
| J6 import | `takeout.rs`, `icloud.rs` | watched-folder / drag-drop untested |
| J7 viewer / fetch | `fetch_bench`, `multi_fetch` | zoom/swipe, original-on-demand UI untested |
| J8 sync honesty | `failures.rs` | badge truthfulness asserted in Rust, not in the UI |
| J9 albums | store tests, `album_reopen` | rename/delete flows, sidebar scroll untested |
| J10 shared album | `shared_albums.rs`, `three_nodes` | member removal → key rotation, location prompt untested |
| J11 web viewer | `apps/cloud/tests`, manual | browser coverage explicitly missing; `/a` shadowing caught by hand |
| J12 search | strong unit + `device_bench` | model-quality eval (`label_eval`, `search_eval`) not in CI |
| J13 People | `people.rs`, `people.proptest` | name/merge/hide UI flows, "this is me" untested |
| J14 delete/free-up | `delete.rs`, `freeup.rs` | 30-day purge timing, free-up UI untested |
| J15 revoke / rotate | `revocation.rs`, `rotation.rs` | cert rotation (proposed) has no test; membership poll untested |
| J16 recovery | thin | all-devices-lost path has no test (and the feature is ◐) |
| J17 upgrade | `upgrade.rs` | format-marker upgrade of real data dirs untested |
| J18 deep links | none | `/pair`, `/join`, `/search`, `/viewer` untested |
| J19 export | thin | completeness of export untested |
| J20 keeper-only | `cli.rs`, `daemon.rs` | `alerts ack`, `index pause/resume` partial |

Cross-cutting gaps:

1. **No coverage measurement.** Nothing gates on % covered.
2. **No component/E2E tests.** Svelte screens, sheets, and the
   whole J1–J20 happy path are verified by clicking.
3. **No device simulators.** iOS Simulator and Android Emulator
   are absent; the S25, iPad and nest are the only "simulators",
   driven by hand and `adb`.
4. **Perf is measured, not gated.** `shoebox-perf` writes
   `perf.jsonl` everywhere and `perf-summary.py` reports p50/p95,
   but only `store-bench` budgets fail a build. `device_bench`
   numbers are a table in a doc, not a CI gate. No flamegraph,
   no RSS/battery sampling in CI, no regression baseline diff
   (except `real-network/compare.py`).
5. **Slow tests are `#[ignore]`d** (`shared_scale`, `album_reopen`,
   `autosync` 10k) and so never run in CI — exactly the scale
   regressions they exist to catch.
6. **Flakiness management:** CI sets `SHOEBOX_TEST_TIME_SCALE=3`
   (waits 3× longer); two known flaky tests were fixed in R1-02,
   but there is no quarantine list or retry policy.
7. **No mutation / fuzz / golden tests.** `cargo fuzz` is absent;
   `proptest` covers only merge and people. No `insta` snapshots
   for `perf.jsonl`, CLI output, or bindings.
8. **ML quality is anecdotal.** `label_eval` / `search_eval` /
   `ocr_check` are examples; recall@k, OCR accuracy, and
   face-grouping precision are not asserted in CI.

## CI reality

`.github/workflows/ci.yml`: fmt, clippy (Ubuntu + macOS),
`cargo test --workspace`, Swift tests, `desktop-ui` (check + test
+ build), bindings diff, licences. `nightly-network.yml` is
written but unproven (needs `NIGHTLY_VPS_HOST` secret).
`windows.yml` is manual. `builds.yml` builds all platforms and
uploads `perf.jsonl` as an artifact — but does not gate on it.

## Verdict

The **core protocol is genuinely well tested** (conformance
across three stores, partition/failure scenarios, proptest on
merge). Everything a user *sees* — onboarding, sync badges,
People UI, web viewer, deep links, recovery — is covered by
unit tests of the logic plus a human clicking. Performance is
*instrumented* (`shoebox-perf`) but not *enforced*. The framework
in `testing-framework.md` closes those three gaps: integration
tests for the journeys, simulators for the platforms, and
gated perf budgets for the regressions.
