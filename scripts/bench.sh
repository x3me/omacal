#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"

DEFAULT_APP="${REPO_ROOT}/target/release/bundle/macos/OmaCal.app"
APP_PATH=""
TARBALL_PATH=""
MODE="all"
STARTUP_RUNS=7
RESOURCE_RUNS=3
WINDOW_SEC=30
FORMAT="both"
SIZE_ONLY=0
JSON_OUT=""
MD_OUT=""

usage() {
    cat <<'EOF'
Usage: scripts/bench.sh [OPTIONS]

Measure OmaCal release bundle sizes and run isolated OMACAL_SEED_DEMO=1 startup,
idle, and active resource benchmarks via scripts/bench_native.swift.

Options:
  --app <path>            Path to OmaCal.app or executable (default: target/release/bundle/macos/OmaCal.app)
  --tarball <path>        Path to .app.tar.gz archive (default: <app>.tar.gz if present)
  --mode <mode>           startup | interaction | resource | all (default: all)
  --startup-runs <n>      Measured startup runs after 1 warmup (default: 7)
  --resource-runs <n>     Measured 30s idle+active runs (default: 3)
  --window-sec <sec>      Seconds per idle/active measurement window (default: 30)
  --format <fmt>          markdown | json | both (default: both)
  --size-only             Measure bundle/binary/tarball sizes only (skip app launch)
  --json-out <path>       Write combined JSON summary to <path>
  --md-out <path>         Write Markdown summary to <path>
  -h, --help              Show this help message and exit
EOF
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        -h|--help)
            usage
            exit 0
            ;;
        --app)
            [[ $# -ge 2 ]] || { echo "error: --app requires a value" >&2; exit 2; }
            APP_PATH="$2"
            shift 2
            ;;
        --tarball)
            [[ $# -ge 2 ]] || { echo "error: --tarball requires a value" >&2; exit 2; }
            TARBALL_PATH="$2"
            shift 2
            ;;
        --mode)
            [[ $# -ge 2 ]] || { echo "error: --mode requires a value" >&2; exit 2; }
            MODE="$2"
            shift 2
            ;;
        --startup-runs)
            [[ $# -ge 2 ]] || { echo "error: --startup-runs requires a value" >&2; exit 2; }
            STARTUP_RUNS="$2"
            shift 2
            ;;
        --resource-runs)
            [[ $# -ge 2 ]] || { echo "error: --resource-runs requires a value" >&2; exit 2; }
            RESOURCE_RUNS="$2"
            shift 2
            ;;
        --window-sec)
            [[ $# -ge 2 ]] || { echo "error: --window-sec requires a value" >&2; exit 2; }
            WINDOW_SEC="$2"
            shift 2
            ;;
        --format)
            [[ $# -ge 2 ]] || { echo "error: --format requires a value" >&2; exit 2; }
            FORMAT="$2"
            shift 2
            ;;
        --size-only)
            SIZE_ONLY=1
            shift
            ;;
        --json-out)
            [[ $# -ge 2 ]] || { echo "error: --json-out requires a value" >&2; exit 2; }
            JSON_OUT="$2"
            shift 2
            ;;
        --md-out)
            [[ $# -ge 2 ]] || { echo "error: --md-out requires a value" >&2; exit 2; }
            MD_OUT="$2"
            shift 2
            ;;
        *)
            echo "error: unknown option '$1'" >&2
            usage >&2
            exit 2
            ;;
    esac
done

case "${MODE}" in
    startup|interaction|resource|all) ;;
    *) echo "error: --mode must be startup, interaction, resource, or all" >&2; exit 2 ;;
esac

case "${FORMAT}" in
    markdown|json|both) ;;
    *) echo "error: --format must be markdown, json, or both" >&2; exit 2 ;;
esac

if [[ -z "${APP_PATH}" ]]; then
    APP_PATH="${DEFAULT_APP}"
fi

if [[ ! -e "${APP_PATH}" ]]; then
    echo "error: app or binary not found at '${APP_PATH}'" >&2
    exit 1
fi

if [[ -z "${TARBALL_PATH}" && "${APP_PATH}" == *.app && -f "${APP_PATH}.tar.gz" ]]; then
    TARBALL_PATH="${APP_PATH}.tar.gz"
fi

TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/omacal_bench_sh.XXXXXX")"
cleanup() {
    rm -rf "${TMP_DIR}"
}
trap cleanup EXIT

NATIVE_JSON="${TMP_DIR}/native.json"
SIZES_JSON="${TMP_DIR}/sizes.json"

python3 - "${APP_PATH}" "${TARBALL_PATH}" "${REPO_ROOT}" "${SIZES_JSON}" <<'PY'
import json
import os
import platform
import subprocess
import sys

app_path, tarball_path, repo_root, out_path = sys.argv[1:5]
app_abs = os.path.abspath(app_path)

def dir_file_bytes(path: str) -> int:
    if os.path.isfile(path):
        return os.path.getsize(path)
    total = 0
    for root, _, files in os.walk(path):
        for name in files:
            fp = os.path.join(root, name)
            if not os.path.islink(fp):
                total += os.path.getsize(fp)
    return total

def du_kib(path: str) -> int:
    out = subprocess.check_output(["du", "-sk", path], text=True)
    return int(out.split()[0])

is_bundle = os.path.isdir(app_abs) and app_abs.endswith(".app")
binary_path = os.path.join(app_abs, "Contents", "MacOS", "omacal") if is_bundle else app_abs
if not os.path.isfile(binary_path):
    sys.stderr.write(f"error: executable not found at '{binary_path}'\n")
    sys.exit(1)

git_commit = "unknown"
try:
    git_commit = subprocess.check_output(
        ["git", "-C", repo_root, "rev-parse", "HEAD"], text=True
    ).strip()
except Exception:
    pass

sizes = {
    "git_commit": git_commit,
    "os": platform.system(),
    "os_release": platform.release(),
    "arch": platform.machine(),
    "app_path": app_abs,
    "is_app_bundle": is_bundle,
    "binary_path": binary_path,
    "binary_bytes": os.path.getsize(binary_path),
    "app_bundle_bytes": dir_file_bytes(app_abs) if is_bundle else None,
    "app_bundle_du_kib": du_kib(app_abs) if is_bundle else None,
    "tarball_path": os.path.abspath(tarball_path) if tarball_path and os.path.isfile(tarball_path) else None,
    "tarball_bytes": os.path.getsize(tarball_path) if tarball_path and os.path.isfile(tarball_path) else None,
}
with open(out_path, "w", encoding="utf-8") as f:
    json.dump(sizes, f, indent=2, sort_keys=True)
PY

if [[ "${SIZE_ONLY}" -eq 0 ]]; then
    if [[ "$(uname -s)" != "Darwin" ]]; then
        echo "error: native benchmark runner scripts/bench_native.swift requires macOS" >&2
        exit 1
    fi
    command -v swiftc >/dev/null 2>&1 || { echo "error: swiftc not found in PATH" >&2; exit 1; }
    NATIVE_BIN="${TMP_DIR}/bench_native"
    swiftc -O "${SCRIPT_DIR}/bench_native.swift" -o "${NATIVE_BIN}"
    "${NATIVE_BIN}" \
        --app "${APP_PATH}" \
        --mode "${MODE}" \
        --startup-runs "${STARTUP_RUNS}" \
        --resource-runs "${RESOURCE_RUNS}" \
        --window-sec "${WINDOW_SEC}" \
        --json-out "${NATIVE_JSON}"
fi

COMBINED_JSON="${TMP_DIR}/combined.json"
COMBINED_MD="${TMP_DIR}/combined.md"

python3 - "${SIZES_JSON}" "${NATIVE_JSON}" "${COMBINED_JSON}" "${COMBINED_MD}" "${SIZE_ONLY}" <<'PY'
import json
import os
import sys

sizes_path, native_path, out_json, out_md, size_only_str = sys.argv[1:6]
size_only = size_only_str == "1"

with open(sizes_path, "r", encoding="utf-8") as f:
    sizes = json.load(f)

native = None
if not size_only and os.path.isfile(native_path):
    with open(native_path, "r", encoding="utf-8") as f:
        native = json.load(f)

combined = {
    "environment": {
        "git_commit": sizes["git_commit"],
        "os": sizes["os"],
        "os_release": sizes["os_release"],
        "arch": sizes["arch"],
    },
    "artifacts": {
        "app_path": sizes["app_path"],
        "binary_path": sizes["binary_path"],
        "binary_bytes": sizes["binary_bytes"],
        "app_bundle_bytes": sizes["app_bundle_bytes"],
        "app_bundle_du_kib": sizes["app_bundle_du_kib"],
        "tarball_path": sizes["tarball_path"],
        "tarball_bytes": sizes["tarball_bytes"],
    },
    "native": native,
}

with open(out_json, "w", encoding="utf-8") as f:
    json.dump(combined, f, indent=2, sort_keys=True)
    f.write("\n")

def fmt_mib(b):
    return f"{b / (1024 * 1024):.2f} MiB"

lines = []
lines.append("## OmaCal Benchmark Summary")
lines.append("")
lines.append(f"- Git commit: `{sizes['git_commit']}`")
lines.append(f"- Host: `{sizes['os']} {sizes['os_release']} ({sizes['arch']})`")
lines.append("")
lines.append("### Bundle Sizes")
lines.append("")
lines.append("| Artifact | Exact Bytes | Human Size |")
lines.append("| --- | ---: | ---: |")
lines.append(f"| Executable (`omacal`) | `{sizes['binary_bytes']:,}` | {fmt_mib(sizes['binary_bytes'])} |")
if sizes["app_bundle_bytes"] is not None:
    lines.append(
        f"| macOS `.app` Bundle | `{sizes['app_bundle_bytes']:,}` | {fmt_mib(sizes['app_bundle_bytes'])} (`{sizes['app_bundle_du_kib']}K` du) |"
    )
if sizes["tarball_bytes"] is not None:
    lines.append(f"| Updater `.app.tar.gz` | `{sizes['tarball_bytes']:,}` | {fmt_mib(sizes['tarball_bytes'])} |")

if native is not None:
    ss = native.get("startup_summary", {})
    if ss:
        lines.append("")
        lines.append("### Startup Timing")
        lines.append("")
        lines.append("| Metric | n | Median | Mean | p95 | Min | Max |")
        lines.append("| --- | ---: | ---: | ---: | ---: | ---: | ---: |")
        for key, label in [
            ("window_onscreen_ms", "`window_onscreen_ms`"),
            ("cpu_settle_ms", "`cpu_settle_ms`"),
            ("first_render_ms", "`first_render_ms`"),
        ]:
            if key in ss:
                v = ss[key]
                lines.append(
                    f"| {label} | {v['n']} | {v['median']:.2f} ms | {v['mean']:.2f} ms | {v['p95']:.2f} ms | {v['min']:.2f} ms | {v['max']:.2f} ms |"
                )

    ir = native.get("interaction")
    if ir:
        lines.append("")
        lines.append("### Interaction Timing")
        lines.append("")
        vs_list = ir.get("view_switches", [])
        if vs_list:
            lines.append("| Transition | n | Render Median (p95) | Present Median | Present p95 | Present Range |")
            lines.append("| --- | ---: | ---: | ---: | ---: | ---: |")
            for vs in vs_list:
                rm = vs["render_ms"]
                pm = vs["present_ms"]
                lines.append(
                    f"| `{vs['name']}` | {pm['n']} | {rm['median']:.2f} ms ({rm['p95']:.2f}) | {pm['median']:.2f} ms | {pm['p95']:.2f} ms | {pm['min']:.2f}–{pm['max']:.2f} ms |"
                )
        ws = ir.get("week_scroll")
        if ws:
            fi = ws["frame_interval_ms"]
            fw = ws["frame_work_ms"]
            lines.append("")
            lines.append(
                f"- `WeekGrid` vertical scroll (`n={fi['n']}` frames): interval median **{fi['median']:.2f} ms** (mean {fi['mean']:.2f}, p95 {fi['p95']:.2f}, range {fi['min']:.2f}–{fi['max']:.2f} ms, `>20ms`: {ws['over_20ms']}, `>33.3ms`: {ws['over_33ms']}); work median **{fw['median']:.2f} ms** (p95 {fw['p95']:.2f} ms)."
            )
        mp = ir.get("month_paging")
        if mp:
            rm = mp["render_ms"]
            pm = mp["present_ms"]
            lines.append(
                f"- `MonthGrid` paging (`n={pm['n']}` turns): render median **{rm['median']:.2f} ms** (p95 {rm['p95']:.2f} ms); present median **{pm['median']:.2f} ms** (p95 {pm['p95']:.2f} ms, range {pm['min']:.2f}–{pm['max']:.2f} ms)."
            )

    rs = native.get("resource_summary", {})
    if rs:
        lines.append("")
        lines.append(f"### Resource Utilization ({int(native.get('window_sec', 30))}s Windows)")
        lines.append("")
        lines.append("| Metric | n | Median | Mean | Min | Max |")
        lines.append("| --- | ---: | ---: | ---: | ---: | ---: |")
        rows = [
            ("idle_main_rss_mean_mib", "Idle Main RSS Mean", "MiB"),
            ("idle_tree_rss_mean_mib", "Idle Full Process Tree RSS Mean", "MiB"),
            ("idle_main_cpu_pct", "Idle Main CPU", "%"),
            ("idle_tree_cpu_pct", "Idle Full Process Tree CPU", "%"),
            ("active_main_rss_mean_mib", "Active Main RSS Mean", "MiB"),
            ("active_tree_rss_mean_mib", "Active Full Process Tree RSS Mean", "MiB"),
            ("active_tree_rss_peak_mib", "Active Full Process Tree RSS Peak", "MiB"),
            ("active_main_cpu_pct", "Active Main CPU", "%"),
            ("active_tree_cpu_pct", "Active Full Process Tree CPU", "%"),
            ("cli_invocation_ms", "CLI / IPC Invocation Latency", "ms"),
        ]
        for key, label, unit in rows:
            if key in rs:
                v = rs[key]
                fmt = "{:.3f}" if unit == "%" else "{:.2f}"
                lines.append(
                    f"| {label} | {v['n']} | {fmt.format(v['median'])} {unit} | {fmt.format(v['mean'])} {unit} | {fmt.format(v['min'])} {unit} | {fmt.format(v['max'])} {unit} |"
                )
        lines.append("")
        lines.append(f"- CLI invocation errors: `{native.get('cli_errors_total', 0)}`")

with open(out_md, "w", encoding="utf-8") as f:
    f.write("\n".join(lines) + "\n")
PY

if [[ -n "${JSON_OUT}" ]]; then
    mkdir -p "$(dirname "${JSON_OUT}")"
    cp "${COMBINED_JSON}" "${JSON_OUT}"
fi

if [[ -n "${MD_OUT}" ]]; then
    mkdir -p "$(dirname "${MD_OUT}")"
    cp "${COMBINED_MD}" "${MD_OUT}"
fi

if [[ "${FORMAT}" == "markdown" || "${FORMAT}" == "both" ]]; then
    echo ""
    cat "${COMBINED_MD}"
fi

if [[ "${FORMAT}" == "json" || "${FORMAT}" == "both" ]]; then
    echo ""
    cat "${COMBINED_JSON}"
fi
