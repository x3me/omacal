# OmaCal GPUI vs Tauri/Svelte Benchmark Comparison

Side-by-side comparison between the pre-migration Tauri v2 / Svelte 5 baseline (`docs/benchmarks/baseline-tauri.md`, commit `962065445d9fa20eb8ceb72a74233f47c255aaa3`) and the native GPUI `0.3.0` implementation (commit `67288f8b4a2e62b9f3780e5027ef108293069b7f` plus the M8 interaction benchmark hook).

## 1. Verdict Summary

The GPUI replacement beats the Tauri/Svelte baseline across all primary R3 targets:

- **Release bundle size:** `.app` bundle drops from `20,801,610` B (`19.84 MiB`) to `17,724,021` B (`16.90 MiB`, **-14.8%**), executable drops from `20,754,736` B to `17,674,336` B (**-14.8%**), `.app.tar.gz` drops from `8,875,063` B to `7,725,367` B (**-13.0%**), and the `649,621` B `ui/dist` asset tree is eliminated.
- **Startup latency (`n = 7`):** `window_onscreen_ms` drops from `199.12 ms` to `185.12 ms` (**-7.0%**), and `cpu_settle_ms` drops from `1,530.92 ms` to `731.05 ms` (**-52.2%**, 2.09x faster).
- **Rendering and frame cadence:** `WeekGrid` vertical scroll hits `8.33 ms` median frame interval (**120 FPS**, `0` frames over `20 ms`, `1.76 ms` median work time) vs `17 ms` (`60 FPS`) in WebKit. `Year -> Big Year` presentation drops from `23.5 ms` to `8.33 ms` (**-64.6%**).
- **Memory (`n = 3` x `30s`):** Idle RSS drops from `231.80 MiB` (4-process tree) and `113.22 MiB` (main process) to `106.42 MiB` (**-54.1%** vs tree, **-6.0%** vs main). Active RSS mean drops from `303.36 MiB` to `121.41 MiB` (**-60.0%** vs tree), and active RSS peak drops from `358.59 MiB` to `132.11 MiB` (**-63.2%** vs tree).
- **CPU utilization (`n = 3` x `30s`):** Idle CPU drops from `0.118%` (tree) and `0.065%` (main) to `0.041%` (**-65.3%** vs tree, **-36.9%** vs main). Active CPU drops from `4.785%` (tree) to `1.874%` (**-60.8%** vs tree). Active single-process GPUI (`121.41 MiB`, `1.874%`) exceeds Tauri's backend-only `omacal` process (`113.71 MiB`, `1.025%`) only because Tauri offloaded all UI layout, JS, and Metal compositing into `WebContent` (`141.46 MiB`, `2.984%`) and `GPU` (`40.29 MiB`, `0.737%`), whereas GPUI runs backend, UI, and Metal in one process.

## 2. Environment and Build Parity

| Item | Tauri/Svelte Baseline | GPUI Release |
| --- | --- | --- |
| Base Commit | `962065445d9fa20eb8ceb72a74233f47c255aaa3` | `67288f8b4a2e62b9f3780e5027ef108293069b7f` (+ M8 harness) |
| OS | macOS `27.3.1` (`26C91`), `arm64` | macOS `27.3.1` (`26C91`), `arm64` |
| Hardware | Apple M5 Max, 18 cores, 36 GiB RAM | Apple M5 Max, 18 cores, 36 GiB RAM |
| System Load (pre-run) | `1.89 1.64 1.62` | `1.89 2.33 2.46` |
| Rust / Cargo | `rustc 1.100.1` / `cargo 1.100.1` | `rustc 1.100.1` / `cargo 1.100.1` |
| Cargo Release Profile | `strip = "symbols"`, `lto = "thin"`, `codegen-units = 1`, `opt-level = 3`, `panic = "unwind"` (`Cargo.toml` at `9620654`) | `opt-level = "s"`, `lto = true`, `strip = "symbols"`, `codegen-units = 1`, `panic = "unwind"` (`Cargo.toml`) |
| Build Command | `./ui/node_modules/.bin/tauri build --bundles app --ci` | `./scripts/package-macos.sh` |
| Runtime Process Model | 4 processes (`omacal` + 3 `com.apple.WebKit.*` XPC helpers) | 1 process (`omacal`, `0` WebKit helpers) |

Profile note: The GPUI release profile uses `opt-level = "s"` with full `lto = true` (while preserving `panic = "unwind"`) because GPUI statically links its Metal/platform/text/SVG rendering stack directly into `omacal` instead of delegating UI rendering to the OS `WKWebView` framework; size-tuned optimization and full LTO trim code size and cross-crate monomorphizations, while `panic = "unwind"` keeps Tokio background sync and reminder tasks isolated from the resident process.

## 3. Methodology

All GPUI measurements were collected in a single automated run of:

```sh
./scripts/bench.sh --app target/release/bundle/macos/OmaCal.app --mode all --startup-runs 7 --resource-runs 3 --window-sec 30 --format both
```

1. **Isolation and pre-seeding:** Every phase uses a fresh temporary `HOME`, `XDG_DATA_HOME`, and `XDG_RUNTIME_DIR` with `OMACAL_SEED_DEMO=1`, pre-seeding `omacal-demo.db` (`4,096` bytes) once before timed runs and symlinking `omacal.db -> omacal-demo.db` for CLI reads.
2. **Startup (`OMACAL_BENCH_STARTUP=1`, 1 warmup + 7 runs):** Measures `window_onscreen_ms` (via `CGWindowListCopyWindowInfo`), `first_render_ms` (`OMACAL_BENCH_STARTUP_MS=` emitted by `window.on_next_frame` after `WeekGrid` data loads), and `cpu_settle_ms` (3 consecutive `100 ms` intervals under `1.0%` CPU).
3. **Interaction (`OMACAL_BENCH_INTERACTION=1`):** Runs inside the native release app after initial `Week` paint:
   - View switches (`1` warmup + `10` measured cycles): `Week -> Day -> Week -> Month -> Year -> BigYear -> Week`. Records `render_ms` (from `switch_view` through SQLite query completion and GPUI layout/prepaint/paint) and `present_ms` (end-to-end to `window.on_next_frame` after `window.present()`).
   - `WeekGrid` vertical scroll (`60` frames): steps scroll offset inside `window.on_next_frame` and measures frame-to-frame interval and `WeekGrid` render work time.
   - `MonthGrid` paging (`1` warmup + `8` measured page turns): steps `step_period(1)` and waits for the target `(year, month)` SQLite payload and painted frame.
4. **Idle and active resources (`3` runs x `30s` each):** Settles `5.0s`, samples RSS every `250 ms` (`120` samples per window) via `proc_pidinfo(PROC_PIDTASKINFO)`, and computes CPU utilization from cumulative `pti_total_user + pti_total_system` nanosecond deltas over the `30s` wall window. Active mode executes the identical `4 Hz` CLI/IPC workload (`120` invocations per `30s` window across date jumps, `agenda`, `events list`, `search`, `tasks`, `--quick-add`, and `--preferences`), recording `0` CLI errors across all `360` invocations.

## 4. Bundle Size Comparison

| Artifact | Tauri/Svelte | GPUI | Delta |
| --- | ---: | ---: | ---: |
| Frontend Dist (`ui/dist`) | `649,621` B (`634.40 KiB`) | `0` B | **-100.0%** |
| Release Executable (`omacal`) | `20,754,736` B (`19.79 MiB`) | `17,674,336` B (`16.86 MiB`) | **-3,080,400 B (-14.8%)** |
| macOS `.app` Bundle (`OmaCal.app`) | `20,801,610` B (`19.84 MiB`) | `17,724,021` B (`16.90 MiB`) | **-3,077,589 B (-14.8%)** |
| macOS Updater Archive (`.app.tar.gz`) | `8,875,063` B (`8.46 MiB`) | `7,725,367` B (`7.37 MiB`) | **-1,149,696 B (-13.0%)** |

## 5. Startup Timing Comparison (`n = 7` measured runs)

### 5.1 GPUI Per-Run Startup Data

| Metric | Warmup | Run 1 | Run 2 | Run 3 | Run 4 | Run 5 | Run 6 | Run 7 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `window_onscreen_ms` | 186.73 | 183.21 | 183.90 | 189.32 | 185.12 | 186.09 | 185.82 | 184.80 |
| `first_render_ms` | 175.17 | 166.64 | 177.30 | 169.16 | 176.11 | 172.78 | 168.61 | 168.62 |
| `cpu_settle_ms` | 733.26 | 727.47 | 728.15 | 732.34 | 733.97 | 731.05 | 727.73 | 731.31 |

### 5.2 Startup Aggregates vs Tauri

| Metric | Tauri Median (Range) | GPUI Median (Range) | Delta (Median) |
| --- | ---: | ---: | ---: |
| `window_onscreen_ms` | `199.12 ms` (`193.66–207.78 ms`) | `185.12 ms` (`183.21–189.32 ms`) | **-14.00 ms (-7.0%)** |
| `cpu_settle_ms` | `1,530.92 ms` (`1,516.80–2,044.10 ms`) | `731.05 ms` (`727.47–733.97 ms`) | **-799.87 ms (-52.2%)** |
| `first_render_ms` (native GPUI vs WebKit stub) | `158.34 ms` (WebKit UI harness only) | `169.16 ms` (`166.64–177.30 ms`, full app) | Native full-stack includes SQLite + Metal |

Note: GPUI `first_render_ms` measures from `main()` through SQLite open, demo seed check, Tokio runtime boot, and the first painted `WeekGrid` frame. In Tauri, `page.goto` (`158.34 ms`) excluded native startup (`199.12 ms` window open and `1,530.92 ms` WebKit settle).

## 6. View-Switch, Scroll, and Paging Comparison

### 6.1 View Switches (`n = 10` measured cycles)

Tauri timings come from the Playwright WebKit harness (`dom_ms` = DOM mutation commit over in-memory IPC stub; `paint_ms` = first 60Hz `rAF` after DOM commit). GPUI timings come from the live release binary (`render_ms` = `switch_view` + async SQLite query + layout/prepaint/paint; `present_ms` = `on_next_frame` after `window.present()` at 120Hz ProMotion vsync).

| Transition | Tauri `dom_ms` Med | Tauri `paint_ms` Med (p95) | GPUI `render_ms` Med (p95) | GPUI `present_ms` Med (p95) | Present Delta |
| --- | ---: | ---: | ---: | ---: | ---: |
| `Week -> Day` | `2.0 ms` | `11.5 ms` (`15 ms`) | `0.44 ms` (`0.47 ms`) | `8.34 ms` (`8.35 ms`) | **-27.5%** |
| `Day -> Week` | `3.5 ms` | `14.5 ms` (`15 ms`) | `1.45 ms` (`1.66 ms`) | `8.33 ms` (`8.34 ms`) | **-42.6%** |
| `Week -> Month` | `2.0 ms` | `14.0 ms` (`15 ms`) | `1.67 ms` (`2.00 ms`) | `9.86 ms` (`10.08 ms`) | **-29.6%** |
| `Month -> Year` | `1.0 ms` | `13.0 ms` (`15 ms`) | `2.60 ms` (`2.96 ms`) | `9.74 ms` (`9.84 ms`) | **-25.1%** |
| `Year -> Big Year` | `4.0 ms` | `23.5 ms` (`24 ms`) | `3.78 ms` (`4.27 ms`) | `8.33 ms` (`8.34 ms`) | **-64.6%** |
| `Big Year -> Week` | `7.0 ms` | `7.0 ms` (`7 ms`) | `2.06 ms` (`2.44 ms`) | `8.34 ms` (`8.36 ms`) | 120Hz vsync floor (`2.06 ms` render) |

### 6.2 Scroll and Paging Cadence

| Workload | Tauri WebKit (`60 Hz`) | GPUI (`120 Hz`) | Delta |
| --- | --- | --- | --- |
| `WeekGrid` vertical scroll interval | `17 ms` med, `17 ms` p95, `15–18 ms` range (`n=119`, `0` > 20ms) | `8.33 ms` med, `8.34 ms` p95, `8.29–8.37 ms` range (`n=60`, `0` > 20ms; `1.76 ms` work med) | **-51.0% interval (2.0x FPS)** |
| `MonthGrid` paging | `17 ms` med interval, `17 ms` p95, `15–19 ms` range (`n=223`) | `8.34 ms` med present, `8.35 ms` p95, `8.33–8.37 ms` range (`n=8`; `1.66 ms` render med) | **-50.9% interval (2.0x FPS)** |

## 7. Idle and Active RSS Memory and CPU Comparison (`n = 3` x `30s`)

### 7.1 GPUI Per-Run Results (`0` WebKit helpers, `0` CLI errors)

| Run | Mode (`30s`) | Main / Tree RSS Mean | Main / Tree RSS Peak | Main / Tree CPU% | CLI Invocations (Errors) |
| --- | --- | ---: | ---: | ---: | ---: |
| 1 | Idle | `106.08 MiB` | `106.31 MiB` | `0.041%` | 0 (0) |
| 2 | Idle | `106.61 MiB` | `106.78 MiB` | `0.041%` | 0 (0) |
| 3 | Idle | `106.42 MiB` | `106.55 MiB` | `0.040%` | 0 (0) |
| 1 | Active | `121.07 MiB` | `131.75 MiB` | `1.874%` | 120 (0) |
| 2 | Active | `121.41 MiB` | `132.11 MiB` | `1.860%` | 120 (0) |
| 3 | Active | `121.85 MiB` | `134.58 MiB` | `1.981%` | 120 (0) |

### 7.2 Aggregate Resource Comparison (`n = 3` runs)

| Metric | Tauri Main Only | Tauri Full Process Tree (4 procs) | GPUI Single Process | Delta vs Tauri Tree | Delta vs Tauri Main |
| --- | ---: | ---: | ---: | ---: | ---: |
| Idle RSS Mean (Median) | `113.22 MiB` | `231.80 MiB` | `106.42 MiB` | **-54.1%** | **-6.0%** |
| Idle CPU% (Median) | `0.065%` | `0.118%` | `0.041%` | **-65.3%** | **-36.9%** |
| Active RSS Mean (Median) | `113.71 MiB` | `303.36 MiB` | `121.41 MiB` | **-60.0%** | +6.8% (single-proc UI + Metal) |
| Active RSS Peak (Median) | `113.83 MiB` | `358.59 MiB` | `132.11 MiB` | **-63.2%** | +16.1% (single-proc UI + Metal) |
| Active CPU% (Median) | `1.025%` | `4.785%` | `1.874%` | **-60.8%** | +82.8% (single-proc UI + Metal) |
| CLI / IPC Latency (`n=360`) | `72.97 ms` med (`100.04 ms` mean, max `145.43 ms`) | `72.97 ms` med | `72.53 ms` med (`71.80 ms` mean, max `73.75 ms`) | **-28.2% mean / -49.3% max** | **-28.2% mean** |

## 8. Verification Suite Status

- `cargo clippy --workspace --all-targets -- -D warnings`: passed with `0` warnings.
- `cargo test --workspace --no-fail-fast`: **1,527 passed, 0 failed, 13 ignored** (`omacal_lib` `1,016`, `omacal_caldav` `126`, `omacal_core` `101`, `omacal_google` `53`, `omacal_store` `144`, `omacal_sync` `87`; ignored: `2` `omacal_lib`, `1` `omacal_store`, `10` `radicale_e2e`).
- `cargo test -p omacal --features test-support --no-fail-fast`: **1,035 passed, 0 failed, 2 ignored** (`1,031` unit and `gpui::test` tests in `omacal_lib` plus `4` end-to-end integration tests in `tests/gpui_ui.rs`).
