# OmaCal Pre-Migration Baseline (Tauri v2 and Svelte 5)

Captured before any GPUI migration edits on commit `962065445d9fa20eb8ceb72a74233f47c255aaa3` with a clean working tree.

## 1. Environment and Build Profile

| Item | Value |
| --- | --- |
| Git Commit | `962065445d9fa20eb8ceb72a74233f47c255aaa3` |
| OS | macOS `27.3.1` (Build `26C91`), `arm64` |
| Hardware | Apple M5 Max, 18 logical cores (`hw.ncpu = 18`), 36 GiB RAM (`38,654,705,664` bytes) |
| System Load (pre-run) | `1.89 1.64 1.62` |
| Rust / Cargo | `rustc 1.100.1 (20ddd0171 2026-11-25)` / `cargo 1.100.1 (3acc79c0c 2026-11-05)` |
| Node / npm | `v26.15.1` / `11.21.3` |
| Cargo Release Profile | `strip = "symbols"`, `lto = "thin"`, `codegen-units = 1`, `opt-level = 3` (`Cargo.toml`) |
| Tauri / Svelte Versions | `tauri 2.12.5`, `@tauri-apps/cli ^2`, `svelte ^5.59.2`, `vite ^8.4.0` |

## 2. Test Baseline

### 2.1 Rust Workspace Checks and Tests

1. Clippy (`cargo clippy --workspace --all-targets -- -D warnings`): passed with `0` warnings in `17.36s`.
2. Workspace Test Suite (`cargo test --workspace`): **1,475 passed, 0 failed, 13 ignored** (`0` doc-tests).

| Crate / Target | Passed | Failed | Ignored | Duration | Notes |
| --- | ---: | ---: | ---: | ---: | --- |
| `omacal_lib` (`src-tauri/src/lib.rs`) | 964 | 0 | 2 | 8.50s | |
| `omacal` (`src-tauri/src/main.rs`) | 0 | 0 | 0 | 0.00s | |
| `omacal_caldav` | 126 | 0 | 0 | 2.31s | |
| `omacal_core` | 101 | 0 | 0 | 0.05s | |
| `omacal_google` | 53 | 0 | 0 | 2.70s | |
| `omacal_store` | 144 | 0 | 1 | 2.00s | |
| `omacal_sync` (unit) | 87 | 0 | 0 | 2.45s | |
| `omacal_sync` (`tests/radicale_e2e.rs`) | 0 | 0 | 10 | 0.00s | Requires live Radicale on `127.0.0.1:5232` |
| **Total** | **1,475** | **0** | **13** | | |

### 2.2 UI Typecheck and Playwright Suite

1. Typecheck (`npm --prefix ui ci && npm --prefix ui run check`, running `svelte-check --tsconfig ./tsconfig.app.json && tsc -p tsconfig.node.json --noEmit && tsc -p tsconfig.test.json`): passed with `0 errors and 0 warnings`.
2. Playwright UI Suite (`npm --prefix ui run test:ui`, after `npx playwright install webkit chromium`): **3,743 passed, 9 failed** of 3,752 total tests in `3.3m`. Because `ui/playwright.config.ts` sets `ignoreSnapshots: process.platform !== 'linux'`, pixel goldens were skipped on macOS and behavioral assertions ran across both `webkit` and `chromium` with 6 workers.
   - `chromium` (3 failed):
     - `tests/app.spec.ts:6150` `a standalone view gets the same box the app gives it` (expected `656`, received `655`, a 1px macOS font-metric offset; `.github/workflows/ci.yml` skips this test via `--grep-invert`).
     - `tests/components.spec.ts:4822` and `4838` `BigYearRibbon` 3rd-lane overflow checks (expected `<= 0` overflow, received `1` and `2` px under macOS font metrics).
   - `webkit` (6 failed):
     - The same 3 macOS font-metric layout assertions (`app.spec.ts:6150`, `components.spec.ts:4822`, `4838`).
     - 3 keyboard focus assertions (`app.spec.ts:8974`, `combined-events.spec.ts:125`, `shared-hover-drag.spec.ts:164`) where `Tab` focus traversal differs in Playwright macOS WebKit without Full Keyboard Access.

## 3. Release Build and Bundle Size

On macOS, `.github/workflows/release.yml` invokes `ui/node_modules/.bin/tauri`, which runs `npm --prefix ../ui run build` via `beforeBuildCommand` and compiles `src-tauri` with `--release` (matching `ui/package.json` and `src-tauri/tauri.conf.json`).

Command: `./ui/node_modules/.bin/tauri build --bundles app --ci`. It built `ui/dist` in `734ms` and `target/release/omacal` in `1m 54s`, producing `OmaCal.app` and `OmaCal.app.tar.gz`. The command exited `1` at the final signing step only because `TAURI_SIGNING_PRIVATE_KEY` was unset for `createUpdaterArtifacts: true`.

| Artifact | Path | Exact Size (Bytes) | Human Size | Notes |
| --- | --- | ---: | ---: | --- |
| Frontend Dist (`ui/dist`) | `ui/dist/` | `649,621` | `634.40 KiB` (`664K` du) | Embedded into binary via `frontendDist`; main JS `App-cuhzQRIU.js` `432,572 B` (`133.73 kB` gzip), CSS `App-CzRvoXHo.css` `121,629 B` (`18.72 kB` gzip) |
| Release Binary | `target/release/omacal` | `20,754,736` | `19.79 MiB` | Identical to `OmaCal.app/Contents/MacOS/omacal` |
| macOS `.app` Bundle | `target/release/bundle/macos/OmaCal.app` | `20,801,610` | `19.84 MiB` (`20M` du) | Binary (`20,754,736 B`) + `icon.icns` (`45,764 B`) + `Info.plist` (`1,110 B`) |
| macOS Updater Archive | `target/release/bundle/macos/OmaCal.app.tar.gz` | `8,875,063` | `8.46 MiB` | Compressed `.app` |

## 4. Startup, First Render, and View/Scroll Timing

### 4.1 Methodology and Isolation

1. Native Binary (`OmaCal.app/Contents/MacOS/omacal`):
   - Executed under an isolated temporary `HOME`, `XDG_DATA_HOME`, `XDG_RUNTIME_DIR`, and `OMACAL_SEED_DEMO=1` (`src-tauri/src/fixtures.rs`), storing all state in `<tmp>/Library/Application Support/com.omacal.app/omacal-demo.db` with zero impact on user data or keyring.
   - Pre-seeded `omacal-demo.db` once before timed runs so SQLite schema creation and migrations do not skew run 1.
   - Discovered macOS `WKWebView` XPC subprocesses (`com.apple.WebKit.WebContent`, `com.apple.WebKit.GPU`, `com.apple.WebKit.Networking`, which run with `PPID = 1`) via `proc_listallpids` and `proc_pidpath` pre-launch vs post-launch PID diffing.
   - Measured two native startup milestones across 1 warmup and 7 measured launches:
     - `window_onscreen_ms`: wall time from `Process.run()` until `CGWindowListCopyWindowInfo([.optionOnScreenOnly])` detects the `OmaCal` `layer == 0` window. Note that `src-tauri/src/lib.rs` calls `tray::show_main_window` right after opening SQLite, before `WKWebView` finishes loading JS and DOM.
     - `cpu_settle_ms`: wall time from `Process.run()` until the full process tree (`omacal` plus all 3 `WebKit` XPC helpers) finishes its initial JS/IPC/layout burst, defined as the start of 3 consecutive `100ms` intervals with `< 1.0%` total tree CPU (computed from `proc_pidinfo(PROC_PIDTASKINFO)` CPU ticks scaled by `mach_timebase_info = 125/3`).
2. Playwright WebKit UI Harness:
   - TCC Limitation on macOS: in the headless benchmark environment, `AXIsProcessTrusted`, `CGPreflightPostEventAccess`, and `CGPreflightScreenCaptureAccess` are all `false`, preventing `CGEvent` keyboard/wheel injection or pixel frame inspection directly on the un-entitled `OmaCal.app` window.
   - To capture reproducible WebKit render and frame timings for the Svelte 5 UI (`ui/src/App.svelte`), the harness drove `ui/tests/harness/index.html?c=App&f=default` (`1280x800`, `timezoneId: 'UTC'`, populated week/month/year/big-year fixtures) in Playwright's `webkit` (`Desktop Safari`) engine over local Vite (`http://localhost:5198`). Note that `installTauriStub` answers IPC calls in memory (~0ms SQLite latency), isolating Svelte plus WebKit UI rendering cost, and WebKit coarsens `performance.now()` to `1ms` resolution.

Reproducible native measurements are scripted in `scripts/bench.sh` and `scripts/bench_native.swift`.

### 4.2 Native `OmaCal.app` Startup Timing (`n = 7` measured runs after 1 warmup)

| Metric | Warmup | Run 1 | Run 2 | Run 3 | Run 4 | Run 5 | Run 6 | Run 7 | Median | Mean | Min | Max |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `window_onscreen_ms` | 201.97 | 193.66 | 199.19 | 201.29 | 199.12 | 197.71 | 207.78 | 198.04 | **199.12 ms** | 199.54 ms | 193.66 ms | 207.78 ms |
| `cpu_settle_ms` | 1520.22 | 2044.10 | 1737.07 | 1516.98 | 1516.80 | 1520.33 | 1530.92 | 1749.38 | **1530.92 ms** | 1659.37 ms | 1516.80 ms | 2044.10 ms |

### 4.3 Playwright WebKit First Render (`n = 7` fresh contexts after 1 warmup)

Measured from `page.goto` start until `[data-testid="week-body"]` is mounted and two `requestAnimationFrame` paint cycles complete (`warmup = 783.11 ms` including cold Vite module compilation):

- Median: **158.34 ms** | Mean: `157.80 ms` | p95: `159.12 ms` | Range: `155.14–159.16 ms` (`[155.14, 159.16, 157.27, 158.76, 159.12, 156.80, 158.34]`)

### 4.4 Playwright WebKit View-Switch Render Timing (`n = 10` cycles after 1 warmup)

Measured two ways per keyboard transition (`1` to `5`):
1. `dom_ms`: `keydown` dispatch to Svelte DOM mutation committed (`MutationObserver` on `#app`).
2. `paint_ms`: `keydown` dispatch to first `requestAnimationFrame` after DOM commit (WebKit 60Hz vsync-quantized, `1ms` clock resolution).
(Also measured with 3-frame `rAF` polling: `49–50 ms` median across all transitions, matching 3x `16.67ms` frames.)

| Transition | `dom_ms` Median (Min–Max) | `paint_ms` Median | `paint_ms` Mean | `paint_ms` p95 | `paint_ms` Range |
| --- | --- | ---: | ---: | ---: | --- |
| `Week -> Day` (`1`) | 2.0 ms (2–3 ms) | **11.5 ms** | 10.8 ms | 15 ms | 3–16 ms |
| `Day -> Week` (`2`) | 3.5 ms (3–4 ms) | **14.5 ms** | 13.3 ms | 15 ms | 9–15 ms |
| `Week -> Month` (`3`) | 2.0 ms (2–3 ms) | **14.0 ms** | 13.7 ms | 15 ms | 11–15 ms |
| `Month -> Year` (`4`) | 1.0 ms (1–2 ms) | **13.0 ms** | 13.3 ms | 15 ms | 12–15 ms |
| `Year -> Big Year` (`5`) | 4.0 ms (3–4 ms) | **23.5 ms** | 23.5 ms | 24 ms | 23–24 ms |
| `Big Year -> Week` (`2`) | 7.0 ms (6–7 ms) | **7.0 ms** | 7.1 ms | 7 ms | 7–8 ms |

### 4.5 Playwright WebKit Scroll and Paging Frame Timing (`requestAnimationFrame` intervals)

| Workload | Frames (`n`) | Median | Mean | p95 | Min | Max | Frames `> 20ms` | Frames `> 33.3ms` |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `WeekGrid` vertical scroll (60 wheel ticks, `dy=+/-40` @ ~16ms) | 119 | **17 ms** | 16.66 ms | 17 ms | 15 ms | 18 ms | 0 | 0 |
| `MonthGrid` wheel paging (8 page turns, `dy=180` / 450ms) | 223 | **17 ms** | 16.67 ms | 17 ms | 15 ms | 19 ms | 0 | 0 |

## 5. Idle and Active RSS Memory and CPU Utilization (Native `OmaCal.app`)

### 5.1 Methodology

- 3 independent launches of `OmaCal.app/Contents/MacOS/omacal` in isolated `$TMPHOME` (`OMACAL_SEED_DEMO=1`, pre-seeded `omacal-demo.db`, `omacal.db -> omacal-demo.db` symlink for CLI reads).
- Each launch settled for `5.0s`, then ran a `30.0s` Idle window followed by a `30.0s` Active window.
- RSS Memory: sampled every `250ms` (`120` samples per `30s` window) via `proc_pidinfo(PROC_PIDTASKINFO).pti_resident_size` for the main `omacal` process and all 3 `com.apple.WebKit.*` XPC subprocesses (`WebContent`, `GPU`, `Networking`).
- CPU Utilization: computed from exact cumulative CPU time deltas `(cputime(t1) - cputime(t0)) / elapsed_wall * 100.0` over each full `30.0s` window (`pti_total_user + pti_total_system` scaled by `mach_timebase_info = 125/3`), reported as `%` of 1 core.
- Active Workload (`30.0s`, `120` invocations at `4 Hz`): cycles every `250ms` across:
  1. Single-instance date jump (`omacal 2026-12-21`, `2026-12-28`, `2027-01-04`, `2026-09-01`, `2026-10-15`, `2026-11-12`, which routes into running `OmaCal.app`, emits `open-date`, queries SQLite, and re-renders `WKWebView`),
  2. CLI `omacal agenda --days 7 --json`,
  3. CLI `omacal events list --from 2026-12-21 --to 2027-01-04 --json`, `omacal search weekly --json`, or `omacal tasks --json`,
  4. Single-instance modal toggles (`omacal --quick-add`, `omacal --preferences`, `omacal 2026-12-28`).
  (Note: RSS and CPU below measure the resident 4-process app tree only, excluding the transient CLI sender processes. CLI/IPC round-trip wall latency across the 360 invocations had median `72.97 ms`, mean `100.04 ms`, min `63.27 ms`, max `145.43 ms`.)

### 5.2 Per-Run Results

| Run | Mode (30s) | `omacal` Main RSS Mean (Peak) | `WebContent` RSS Mean | `GPU` RSS Mean | `Networking` RSS Mean | **Tree Total RSS Mean (Peak)** | `omacal` Main CPU% | `WebContent` CPU% | `GPU` CPU% | `Networking` CPU% | **Tree Total CPU%** |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | Idle | 113.05 MiB (113.23) | 80.47 MiB | 30.22 MiB | 8.07 MiB | **231.80 MiB (232.55)** | 0.064% | 0.027% | 0.007% | 0.019% | **0.117%** |
| 2 | Idle | 113.22 MiB (113.34) | 80.28 MiB | 29.95 MiB | 8.21 MiB | **231.66 MiB (232.08)** | 0.065% | 0.027% | 0.008% | 0.018% | **0.118%** |
| 3 | Idle | 113.23 MiB (113.36) | 80.55 MiB | 30.28 MiB | 8.20 MiB | **232.26 MiB (232.92)** | 0.379% | 0.041% | 0.019% | 0.010% | **0.448%** |
| 1 | Active | 113.53 MiB (113.62) | 141.46 MiB | 40.29 MiB | 8.08 MiB | **303.36 MiB (359.31)** | 1.025% | 3.021% | 0.737% | 0.002% | **4.785%** |
| 2 | Active | 113.71 MiB (113.83) | 141.36 MiB | 39.83 MiB | 8.21 MiB | **303.11 MiB (357.72)** | 0.983% | 2.984% | 0.771% | 0.002% | **4.740%** |
| 3 | Active | 113.84 MiB (113.98) | 141.98 MiB | 40.11 MiB | 8.19 MiB | **304.12 MiB (358.59)** | 1.120% | 2.950% | 0.722% | 0.003% | **4.795%** |

### 5.3 Summary Aggregates (`n = 3` runs)

| Metric | Median | Mean | Min | Max |
| --- | ---: | ---: | ---: | ---: |
| Idle Main `omacal` RSS Mean | **113.22 MiB** | 113.17 MiB | 113.05 MiB | 113.23 MiB |
| Idle Full Process Tree RSS Mean | **231.80 MiB** | 231.91 MiB | 231.66 MiB | 232.26 MiB |
| Idle Main `omacal` CPU | **0.065%** | 0.169% | 0.064% | 0.379% |
| Idle Full Process Tree CPU | **0.118%** | 0.228% | 0.117% | 0.448% |
| Active Main `omacal` RSS Mean | **113.71 MiB** | 113.70 MiB | 113.53 MiB | 113.84 MiB |
| Active Full Process Tree RSS Mean | **303.36 MiB** | 303.53 MiB | 303.11 MiB | 304.12 MiB |
| Active Full Process Tree RSS Peak | **358.59 MiB** | 358.54 MiB | 357.72 MiB | 359.31 MiB |
| Active Main `omacal` CPU | **1.025%** | 1.043% | 0.983% | 1.120% |
| Active Full Process Tree CPU | **4.785%** | 4.773% | 4.740% | 4.795% |
