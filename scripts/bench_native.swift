import Cocoa
import CoreGraphics
import Darwin
import Foundation

setbuf(stdout, nil)

struct ProcTaskInfo {
    var pti_virtual_size: UInt64 = 0
    var pti_resident_size: UInt64 = 0
    var pti_total_user: UInt64 = 0
    var pti_total_system: UInt64 = 0
    var pti_threads_user: UInt64 = 0
    var pti_threads_system: UInt64 = 0
    var pti_policy: Int32 = 0
    var pti_faults: Int32 = 0
    var pti_pageins: Int32 = 0
    var pti_cow_faults: Int32 = 0
    var pti_messages_sent: Int32 = 0
    var pti_messages_received: Int32 = 0
    var pti_syscalls_mach: Int32 = 0
    var pti_syscalls_unix: Int32 = 0
    var pti_csw: Int32 = 0
    var pti_threadnum: Int32 = 0
    var pti_numrunning: Int32 = 0
    var pti_priority: Int32 = 0
}

@_silgen_name("proc_pidinfo")
func proc_pidinfo(
    _ pid: Int32,
    _ flavor: Int32,
    _ arg: UInt64,
    _ buffer: UnsafeMutableRawPointer?,
    _ buffersize: Int32
) -> Int32

@_silgen_name("proc_listallpids")
func proc_listallpids(_ buffer: UnsafeMutableRawPointer?, _ buffersize: Int32) -> Int32

@_silgen_name("proc_pidpath")
func proc_pidpath(_ pid: Int32, _ buffer: UnsafeMutableRawPointer?, _ buffersize: UInt32) -> Int32

let PROC_PIDTASKINFO: Int32 = 4

var tb = mach_timebase_info_data_t()
mach_timebase_info(&tb)
let tickToNs = Double(tb.numer) / Double(tb.denom)

func procStats(_ pid: Int32) -> (rssBytes: UInt64, cpuNs: UInt64)? {
    var info = ProcTaskInfo()
    let sz = Int32(MemoryLayout<ProcTaskInfo>.size)
    let ret = proc_pidinfo(pid, PROC_PIDTASKINFO, 0, &info, sz)
    if ret != sz { return nil }
    let cpuNs = UInt64(Double(info.pti_total_user + info.pti_total_system) * tickToNs)
    return (info.pti_resident_size, cpuNs)
}

func snapshotWebKitPids() -> [Int32: String] {
    var pids = [Int32](repeating: 0, count: 4096)
    let bytes = proc_listallpids(&pids, Int32(pids.count * MemoryLayout<Int32>.size))
    if bytes <= 0 { return [:] }
    let count = Int(bytes) / MemoryLayout<Int32>.size
    var pathBuf = [CChar](repeating: 0, count: 4096)
    var map: [Int32: String] = [:]
    for i in 0..<count {
        let pid = pids[i]
        if pid <= 0 { continue }
        let plen = proc_pidpath(pid, &pathBuf, UInt32(pathBuf.count))
        if plen > 0 {
            let cmd = String(cString: pathBuf)
            if cmd.contains("com.apple.WebKit.") {
                if cmd.contains("WebContent") { map[pid] = "WebContent" }
                else if cmd.contains("Networking") { map[pid] = "Networking" }
                else if cmd.contains("GPU") { map[pid] = "GPU" }
                else { map[pid] = "OtherWebKit" }
            }
        }
    }
    return map
}

enum BenchMode: String {
    case startup
    case interaction
    case resource
    case all
}

struct Options {
    var appPath: String = ""
    var mode: BenchMode = .all
    var startupRuns: Int = 7
    var resourceRuns: Int = 3
    var windowSec: Double = 30.0
    var jsonOut: String? = nil
}

func printUsage() {
    print("""
    Usage: bench_native --app <path> [OPTIONS]

    Options:
      --app <path>            Path to OmaCal.app or executable binary (required)
      --mode <mode>           startup | interaction | resource | all (default: all)
      --startup-runs <n>      Measured startup runs after 1 warmup (default: 7)
      --resource-runs <n>     Measured idle+active runs (default: 3)
      --window-sec <sec>      Seconds per idle/active measurement window (default: 30)
      --json-out <path>       Write JSON benchmark report to path
      -h, --help              Show this help message
    """)
}

func parseArgs() -> Options {
    var opts = Options()
    let args = Array(CommandLine.arguments.dropFirst())
    var i = 0
    while i < args.count {
        let a = args[i]
        switch a {
        case "-h", "--help":
            printUsage()
            exit(0)
        case "--app":
            i += 1
            guard i < args.count else {
                fputs("error: --app requires a value\n", stderr)
                exit(2)
            }
            opts.appPath = args[i]
        case "--mode":
            i += 1
            guard i < args.count, let m = BenchMode(rawValue: args[i]) else {
                fputs("error: --mode must be startup, interaction, resource, or all\n", stderr)
                exit(2)
            }
            opts.mode = m
        case "--startup-runs":
            i += 1
            guard i < args.count, let v = Int(args[i]), v >= 1 else {
                fputs("error: --startup-runs must be >= 1\n", stderr)
                exit(2)
            }
            opts.startupRuns = v
        case "--resource-runs":
            i += 1
            guard i < args.count, let v = Int(args[i]), v >= 1 else {
                fputs("error: --resource-runs must be >= 1\n", stderr)
                exit(2)
            }
            opts.resourceRuns = v
        case "--window-sec":
            i += 1
            guard i < args.count, let v = Double(args[i]), v > 0 else {
                fputs("error: --window-sec must be > 0\n", stderr)
                exit(2)
            }
            opts.windowSec = v
        case "--json-out":
            i += 1
            guard i < args.count else {
                fputs("error: --json-out requires a path\n", stderr)
                exit(2)
            }
            opts.jsonOut = args[i]
        default:
            fputs("error: unknown argument '\(a)'\n", stderr)
            printUsage()
            exit(2)
        }
        i += 1
    }
    if opts.appPath.isEmpty {
        fputs("error: --app is required\n", stderr)
        printUsage()
        exit(2)
    }
    return opts
}

func resolveBinaryPath(_ rawPath: String) -> String {
    let url = URL(fileURLWithPath: rawPath).standardizedFileURL
    let fm = FileManager.default
    var isDir: ObjCBool = false
    if fm.fileExists(atPath: url.path, isDirectory: &isDir), isDir.boolValue {
        let candidate = url.appendingPathComponent("Contents/MacOS/omacal").path
        if fm.isExecutableFile(atPath: candidate) {
            return candidate
        }
    }
    if fm.isExecutableFile(atPath: url.path) {
        return url.path
    }
    fputs("error: executable not found for '\(rawPath)'\n", stderr)
    exit(1)
}

let opts = parseArgs()
let binaryPath = resolveBinaryPath(opts.appPath)
let tmpHome = NSTemporaryDirectory() + "omacal_bench_\(getpid())"
let appSupportDir = tmpHome + "/Library/Application Support/com.omacal.app"
let runtimeDir = tmpHome + "/runtime"
let xdgDir = tmpHome + "/.local/share"

let fm = FileManager.default
try? fm.createDirectory(atPath: appSupportDir, withIntermediateDirectories: true)
try? fm.createDirectory(atPath: runtimeDir, withIntermediateDirectories: true)
try? fm.createDirectory(atPath: xdgDir, withIntermediateDirectories: true)

var activeChild: Process? = nil
var activeHelpers: [Int32] = []

func stopApp(_ p: Process, helpers: [Int32]) {
    p.terminate()
    for _ in 0..<30 {
        if !p.isRunning { break }
        usleep(100_000)
    }
    if p.isRunning {
        kill(p.processIdentifier, SIGKILL)
        p.waitUntilExit()
    }
    for _ in 0..<30 {
        let alive = helpers.filter { kill($0, 0) == 0 }
        if alive.isEmpty { break }
        usleep(100_000)
    }
}

func cleanupAndExit(_ code: Int32) -> Never {
    if let child = activeChild {
        stopApp(child, helpers: activeHelpers)
        activeChild = nil
    }
    try? fm.removeItem(atPath: tmpHome)
    exit(code)
}

signal(SIGINT) { _ in cleanupAndExit(130) }
signal(SIGTERM) { _ in cleanupAndExit(143) }

func makeEnv(benchStartup: Bool = false, benchInteraction: Bool = false) -> [String: String] {
    var env = ProcessInfo.processInfo.environment
    env["HOME"] = tmpHome
    env["XDG_DATA_HOME"] = xdgDir
    env["XDG_RUNTIME_DIR"] = runtimeDir
    env["OMACAL_SEED_DEMO"] = "1"
    if benchStartup {
        env["OMACAL_BENCH_STARTUP"] = "1"
    }
    if benchInteraction {
        env["OMACAL_BENCH_INTERACTION"] = "1"
    }
    return env
}

func launchApp(benchStartup: Bool = false, benchInteraction: Bool = false, logPath: String? = nil) throws -> Process {
    let p = Process()
    p.executableURL = URL(fileURLWithPath: binaryPath)
    p.environment = makeEnv(benchStartup: benchStartup, benchInteraction: benchInteraction)
    if let lp = logPath {
        fm.createFile(atPath: lp, contents: nil)
        let fh = FileHandle(forWritingAtPath: lp) ?? FileHandle.nullDevice
        p.standardOutput = fh
        p.standardError = fh
    } else {
        p.standardOutput = FileHandle.nullDevice
        p.standardError = FileHandle.nullDevice
    }
    try p.run()
    activeChild = p
    return p
}

func runCli(_ args: [String]) -> (exitCode: Int32, durationMs: Double) {
    let p = Process()
    p.executableURL = URL(fileURLWithPath: binaryPath)
    p.arguments = args
    var env = makeEnv()
    env.removeValue(forKey: "OMACAL_SEED_DEMO")
    p.environment = env
    p.standardOutput = FileHandle.nullDevice
    p.standardError = FileHandle.nullDevice
    let t0 = DispatchTime.now().uptimeNanoseconds
    do {
        try p.run()
        p.waitUntilExit()
        let ms = Double(DispatchTime.now().uptimeNanoseconds - t0) / 1_000_000.0
        return (p.terminationStatus, ms)
    } catch {
        let ms = Double(DispatchTime.now().uptimeNanoseconds - t0) / 1_000_000.0
        return (-1, ms)
    }
}

func parseFirstRenderMs(fromLog path: String) -> Double? {
    guard let text = try? String(contentsOfFile: path, encoding: .utf8) else { return nil }
    for line in text.split(separator: "\n") {
        if let range = line.range(of: "OMACAL_BENCH_STARTUP_MS=") {
            let tail = line[range.upperBound...].trimmingCharacters(in: .whitespaces)
            let token = tail.split(separator: " ").first.map(String.init) ?? tail
            if let v = Double(token) { return v }
        }
    }
    return nil
}

struct ViewSwitchBenchOutput: Codable {
    var name: String
    var render_ms: StatsSummary
    var present_ms: StatsSummary
}

struct ScrollBenchOutput: Codable {
    var frame_interval_ms: StatsSummary
    var frame_work_ms: StatsSummary
    var over_20ms: Int
    var over_33ms: Int
}

struct MonthPagingBenchOutput: Codable {
    var render_ms: StatsSummary
    var present_ms: StatsSummary
}

struct InteractionReport: Codable {
    var view_switches: [ViewSwitchBenchOutput]
    var week_scroll: ScrollBenchOutput
    var month_paging: MonthPagingBenchOutput
}

func parseInteractionReport(fromLog path: String) -> InteractionReport? {
    guard let text = try? String(contentsOfFile: path, encoding: .utf8) else { return nil }
    for line in text.split(separator: "\n") {
        if let range = line.range(of: "OMACAL_BENCH_INTERACTION_JSON=") {
            let jsonStr = line[range.upperBound...].trimmingCharacters(in: .whitespacesAndNewlines)
            if let data = jsonStr.data(using: .utf8),
               let decoded = try? JSONDecoder().decode(InteractionReport.self, from: data)
            {
                return decoded
            }
        }
    }
    return nil
}

struct StatsSummary: Codable {
    var n: Int
    var median: Double
    var mean: Double
    var p95: Double
    var min: Double
    var max: Double
}

func computeSummary(_ vals: [Double]) -> StatsSummary? {
    guard !vals.isEmpty else { return nil }
    let s = vals.sorted()
    let mean = s.reduce(0, +) / Double(s.count)
    let med = s.count % 2 == 1 ? s[s.count / 2] : (s[s.count / 2 - 1] + s[s.count / 2]) / 2.0
    let p95Idx = Swift.min(s.count - 1, Int(floor(0.95 * Double(s.count - 1))))
    return StatsSummary(
        n: s.count,
        median: med,
        mean: mean,
        p95: s[p95Idx],
        min: s.first!,
        max: s.last!
    )
}

func formatSummary(_ vals: [Double]) -> String {
    guard let st = computeSummary(vals) else { return "n=0" }
    return String(
        format: "n=%d median=%.2f mean=%.2f p95=%.2f min=%.2f max=%.2f",
        st.n, st.median, st.mean, st.p95, st.min, st.max
    )
}

print("Binary: \(binaryPath)")
print("Mode:   \(opts.mode.rawValue)")

print("\n=== Phase 0: Pre-seeding omacal-demo.db ===")
do {
    let beforeWK = Set(snapshotWebKitPids().keys)
    let p = try launchApp()
    let demoDb = appSupportDir + "/omacal-demo.db"
    for _ in 0..<60 {
        if fm.fileExists(atPath: demoDb) {
            usleep(500_000)
            break
        }
        usleep(100_000)
    }
    sleep(2)
    let afterWK = snapshotWebKitPids().filter { !beforeWK.contains($0.key) }
    activeHelpers = Array(afterWK.keys)
    stopApp(p, helpers: activeHelpers)
    activeChild = nil
    activeHelpers = []
    let cliDb = appSupportDir + "/omacal.db"
    try? fm.removeItem(atPath: cliDb)
    try? fm.createSymbolicLink(atPath: cliDb, withDestinationPath: "omacal-demo.db")
    let attrs = try? fm.attributesOfItem(atPath: demoDb)
    print("Pre-seeded omacal-demo.db size=\(attrs?[.size] ?? 0) bytes")
}

struct StartupRun: Codable {
    var run: Int
    var warmup: Bool
    var window_onscreen_ms: Double?
    var cpu_settle_ms: Double?
    var first_render_ms: Double?
    var webkit_helpers: Int
}

var startupRuns: [StartupRun] = []
var windowOnscreenMs: [Double] = []
var settleMs: [Double] = []
var firstRenderMs: [Double] = []

if opts.mode == .startup || opts.mode == .all {
    print("\n=== Phase 1: Startup Timing (1 warmup + \(opts.startupRuns) runs on pre-seeded DB) ===")
    for run in 0...opts.startupRuns {
        let beforeWK = Set(snapshotWebKitPids().keys)
        let logPath = tmpHome + "/startup_\(run).log"
        let t0 = DispatchTime.now().uptimeNanoseconds
        let p = try launchApp(benchStartup: true, logPath: logPath)
        let pid = p.processIdentifier

        var winMs: Double? = nil
        for _ in 0..<5000 {
            if let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] {
                for w in list {
                    if let ownerPid = w[kCGWindowOwnerPID as String] as? Int32, ownerPid == pid {
                        let layer = w[kCGWindowLayer as String] as? Int ?? -1
                        let bounds = w[kCGWindowBounds as String] as? [String: Any] ?? [:]
                        let width = bounds["Width"] as? Double ?? 0
                        if layer == 0 && width > 100 {
                            winMs = Double(DispatchTime.now().uptimeNanoseconds - t0) / 1_000_000.0
                            break
                        }
                    }
                }
            }
            if winMs != nil { break }
            usleep(1000)
        }

        var helpers: [Int32: String] = snapshotWebKitPids().filter { !beforeWK.contains($0.key) }
        activeHelpers = Array(helpers.keys)

        var prevCpuByPid: [Int32: UInt64] = [:]
        prevCpuByPid[pid] = procStats(pid)?.cpuNs ?? 0
        for hp in helpers.keys {
            prevCpuByPid[hp] = procStats(hp)?.cpuNs ?? 0
        }

        var prevT = DispatchTime.now().uptimeNanoseconds
        var quietCount = 0
        var candidateSettleT: UInt64 = prevT
        var finalSettleMs: Double? = nil

        for _ in 0..<100 {
            usleep(100_000)
            let curHelpers = snapshotWebKitPids().filter { !beforeWK.contains($0.key) }
            for (hp, role) in curHelpers where helpers[hp] == nil {
                helpers[hp] = role
            }
            activeHelpers = Array(helpers.keys)

            let allPids = [pid] + Array(helpers.keys)
            let curT = DispatchTime.now().uptimeNanoseconds
            var deltaCpu: UInt64 = 0
            for ap in allPids {
                let cur = procStats(ap)?.cpuNs ?? 0
                let prev = prevCpuByPid[ap] ?? 0
                if cur >= prev {
                    deltaCpu += (cur - prev)
                }
                prevCpuByPid[ap] = cur
            }

            let wallNs = Double(curT - prevT)
            let cpuPct = wallNs > 0 ? (Double(deltaCpu) / wallNs * 100.0) : 0.0
            if cpuPct < 1.0 {
                if quietCount == 0 { candidateSettleT = prevT }
                quietCount += 1
                if quietCount >= 3 {
                    finalSettleMs = Double(candidateSettleT - t0) / 1_000_000.0
                    break
                }
            } else {
                quietCount = 0
            }
            prevT = curT
        }

        stopApp(p, helpers: Array(helpers.keys))
        activeChild = nil
        activeHelpers = []

        let frMs = parseFirstRenderMs(fromLog: logPath)
        try? fm.removeItem(atPath: logPath)

        let label = run == 0 ? "warmup" : "run \(run)"
        let frStr = frMs.map { String(format: ", first_render=%.2f ms", $0) } ?? ""
        print(String(
            format: "  [%@] window_onscreen=%.2f ms, cpu_settle=%.2f ms%@, helpers=%d",
            label, winMs ?? -1, finalSettleMs ?? -1, frStr, helpers.count
        ))

        startupRuns.append(StartupRun(
            run: run,
            warmup: run == 0,
            window_onscreen_ms: winMs,
            cpu_settle_ms: finalSettleMs,
            first_render_ms: frMs,
            webkit_helpers: helpers.count
        ))

        if run > 0 {
            if let wm = winMs { windowOnscreenMs.append(wm) }
            if let sm = finalSettleMs { settleMs.append(sm) }
            if let frm = frMs { firstRenderMs.append(frm) }
        }
        usleep(300_000)
    }

    print("Summary window_onscreen_ms: \(formatSummary(windowOnscreenMs))")
    print("Summary cpu_settle_ms:      \(formatSummary(settleMs))")
    if !firstRenderMs.isEmpty {
        print("Summary first_render_ms:    \(formatSummary(firstRenderMs))")
    }
}

var interactionReport: InteractionReport? = nil

if opts.mode == .interaction || opts.mode == .all {
    print("\n=== Phase 1.5: Interaction Timing (View Switches, WeekGrid Scroll, MonthGrid Paging) ===")
    let beforeWK = Set(snapshotWebKitPids().keys)
    let logPath = tmpHome + "/interaction.log"
    let p = try launchApp(benchInteraction: true, logPath: logPath)
    let deadline = DispatchTime.now().uptimeNanoseconds + 60_000_000_000
    while p.isRunning && DispatchTime.now().uptimeNanoseconds < deadline {
        usleep(100_000)
    }
    let afterWK = snapshotWebKitPids().filter { !beforeWK.contains($0.key) }
    activeHelpers = Array(afterWK.keys)
    if p.isRunning {
        fputs("warning: interaction benchmark timed out after 60s\n", stderr)
        stopApp(p, helpers: activeHelpers)
    } else {
        p.waitUntilExit()
    }
    activeChild = nil
    activeHelpers = []

    if let rep = parseInteractionReport(fromLog: logPath) {
        interactionReport = rep
        for vs in rep.view_switches {
            print(String(
                format: "  view_switch %-14s render_med=%.2f ms (p95=%.2f) | present_med=%.2f ms (p95=%.2f)",
                (vs.name as NSString).utf8String!,
                vs.render_ms.median, vs.render_ms.p95,
                vs.present_ms.median, vs.present_ms.p95
            ))
        }
        print(String(
            format: "  week_scroll   interval_med=%.2f ms (p95=%.2f, max=%.2f, >20ms=%d, >33ms=%d) | work_med=%.2f ms",
            rep.week_scroll.frame_interval_ms.median,
            rep.week_scroll.frame_interval_ms.p95,
            rep.week_scroll.frame_interval_ms.max,
            rep.week_scroll.over_20ms,
            rep.week_scroll.over_33ms,
            rep.week_scroll.frame_work_ms.median
        ))
        print(String(
            format: "  month_paging  render_med=%.2f ms (p95=%.2f) | present_med=%.2f ms (p95=%.2f)",
            rep.month_paging.render_ms.median, rep.month_paging.render_ms.p95,
            rep.month_paging.present_ms.median, rep.month_paging.present_ms.p95
        ))
    } else {
        let logTail = (try? String(contentsOfFile: logPath, encoding: .utf8)) ?? ""
        fputs("warning: OMACAL_BENCH_INTERACTION_JSON not found in log:\n\(logTail)\n", stderr)
    }
    try? fm.removeItem(atPath: logPath)
    usleep(300_000)
}

struct SampleResult: Codable {
    var run: Int
    var mode: String
    var main_rss_mean_mib: Double
    var main_rss_peak_mib: Double
    var webcontent_rss_mean_mib: Double
    var gpu_rss_mean_mib: Double
    var net_rss_mean_mib: Double
    var tree_rss_mean_mib: Double
    var tree_rss_peak_mib: Double
    var main_cpu_pct: Double
    var webcontent_cpu_pct: Double
    var gpu_cpu_pct: Double
    var net_cpu_pct: Double
    var tree_cpu_pct: Double
    var webkit_helpers: Int
    var cli_invocations: Int
    var cli_errors: Int
}

func measureWindow(
    run: Int,
    pid: Int32,
    helpers: [Int32: String],
    durationSec: Double,
    active: Bool
) -> (SampleResult, [Double]) {
    let roles = ["Main", "WebContent", "GPU", "Networking"]
    var pidByRole: [String: [Int32]] = ["Main": [pid], "WebContent": [], "GPU": [], "Networking": []]
    for (hp, r) in helpers { pidByRole[r, default: []].append(hp) }

    func readRoleStats() -> [String: (rss: UInt64, cpuNs: UInt64)] {
        var res: [String: (UInt64, UInt64)] = [:]
        for r in roles {
            var rssSum: UInt64 = 0
            var cpuSum: UInt64 = 0
            for p in pidByRole[r] ?? [] {
                if let st = procStats(p) {
                    rssSum += st.rssBytes
                    cpuSum += st.cpuNs
                }
            }
            res[r] = (rssSum, cpuSum)
        }
        return res
    }

    let tStart = DispatchTime.now().uptimeNanoseconds
    let cStart = readRoleStats()

    var rssSamples: [String: [Double]] = ["Main": [], "WebContent": [], "GPU": [], "Networking": [], "Tree": []]
    var cliLatencies: [Double] = []
    var cliErrors = 0

    let steps = max(1, Int(durationSec / 0.25))
    let dates = ["2026-12-21", "2026-12-28", "2027-01-04", "2026-09-01", "2026-10-15", "2026-11-12"]

    for step in 0..<steps {
        let stepTargetNs = tStart + UInt64((Double(step) + 1.0) * 250_000_000.0)
        if active {
            let res: (exitCode: Int32, durationMs: Double)
            switch step % 4 {
            case 0:
                let d = dates[(step / 4) % dates.count]
                res = runCli([d])
            case 1:
                res = runCli(["agenda", "--days", "7", "--json"])
            case 2:
                let sub = (step / 4) % 3
                let args: [String]
                if sub == 0 {
                    args = ["events", "list", "--from", "2026-12-21", "--to", "2027-01-04", "--json"]
                } else if sub == 1 {
                    args = ["search", "weekly", "--json"]
                } else {
                    args = ["tasks", "--json"]
                }
                res = runCli(args)
            default:
                let sub = (step / 4) % 3
                let arg = sub == 0 ? "--quick-add" : (sub == 1 ? "--preferences" : "2026-12-28")
                res = runCli([arg])
            }
            cliLatencies.append(res.durationMs)
            if res.exitCode != 0 { cliErrors += 1 }
        }
        let nowNs = DispatchTime.now().uptimeNanoseconds
        if stepTargetNs > nowNs {
            usleep(useconds_t((stepTargetNs - nowNs) / 1000))
        }
        let snap = readRoleStats()
        var treeRss: UInt64 = 0
        for r in roles {
            let bytes = snap[r]?.rss ?? 0
            rssSamples[r]!.append(Double(bytes) / (1024.0 * 1024.0))
            treeRss += bytes
        }
        rssSamples["Tree"]!.append(Double(treeRss) / (1024.0 * 1024.0))
    }

    let tEnd = DispatchTime.now().uptimeNanoseconds
    let cEnd = readRoleStats()
    let wallNs = Double(tEnd - tStart)

    func cpuPct(_ role: String) -> Double {
        let s0 = cStart[role]?.cpuNs ?? 0
        let s1 = cEnd[role]?.cpuNs ?? 0
        return s1 >= s0 ? Double(s1 - s0) / wallNs * 100.0 : 0.0
    }
    func mean(_ a: [Double]) -> Double { a.isEmpty ? 0 : a.reduce(0, +) / Double(a.count) }
    func peak(_ a: [Double]) -> Double { a.max() ?? 0 }

    let mCpu = cpuPct("Main")
    let wcCpu = cpuPct("WebContent")
    let gCpu = cpuPct("GPU")
    let nCpu = cpuPct("Networking")

    let res = SampleResult(
        run: run,
        mode: active ? "active" : "idle",
        main_rss_mean_mib: mean(rssSamples["Main"]!),
        main_rss_peak_mib: peak(rssSamples["Main"]!),
        webcontent_rss_mean_mib: mean(rssSamples["WebContent"]!),
        gpu_rss_mean_mib: mean(rssSamples["GPU"]!),
        net_rss_mean_mib: mean(rssSamples["Networking"]!),
        tree_rss_mean_mib: mean(rssSamples["Tree"]!),
        tree_rss_peak_mib: peak(rssSamples["Tree"]!),
        main_cpu_pct: mCpu,
        webcontent_cpu_pct: wcCpu,
        gpu_cpu_pct: gCpu,
        net_cpu_pct: nCpu,
        tree_cpu_pct: mCpu + wcCpu + gCpu + nCpu,
        webkit_helpers: helpers.count,
        cli_invocations: cliLatencies.count,
        cli_errors: cliErrors
    )
    return (res, cliLatencies)
}

var idleResults: [SampleResult] = []
var activeResults: [SampleResult] = []
var allCliLatencies: [Double] = []

if opts.mode == .resource || opts.mode == .all {
    print("\n=== Phase 2 & 3: \(Int(opts.windowSec))s Idle + \(Int(opts.windowSec))s Active RSS & CPU (\(opts.resourceRuns) runs) ===")
    for run in 1...opts.resourceRuns {
        let beforeWK = Set(snapshotWebKitPids().keys)
        let p = try launchApp()
        let pid = p.processIdentifier
        sleep(5)
        let helpers = snapshotWebKitPids().filter { !beforeWK.contains($0.key) }
        activeHelpers = Array(helpers.keys)
        print("Run \(run): main=\(pid) helpers=\(helpers)")

        let (idleRes, _) = measureWindow(
            run: run, pid: pid, helpers: helpers, durationSec: opts.windowSec, active: false
        )
        idleResults.append(idleRes)
        print(String(
            format: "  IDLE   %ds: mainRss=%.2f MiB (peak %.2f), webContent=%.2f, gpu=%.2f, net=%.2f, TREE=%.2f MiB (peak %.2f) | CPU main=%.3f%% wc=%.3f%% gpu=%.3f%% net=%.3f%% TREE=%.3f%%",
            Int(opts.windowSec),
            idleRes.main_rss_mean_mib, idleRes.main_rss_peak_mib,
            idleRes.webcontent_rss_mean_mib, idleRes.gpu_rss_mean_mib, idleRes.net_rss_mean_mib,
            idleRes.tree_rss_mean_mib, idleRes.tree_rss_peak_mib,
            idleRes.main_cpu_pct, idleRes.webcontent_cpu_pct, idleRes.gpu_cpu_pct, idleRes.net_cpu_pct, idleRes.tree_cpu_pct
        ))

        let (actRes, cliLats) = measureWindow(
            run: run, pid: pid, helpers: helpers, durationSec: opts.windowSec, active: true
        )
        activeResults.append(actRes)
        allCliLatencies.append(contentsOf: cliLats)
        print(String(
            format: "  ACTIVE %ds: mainRss=%.2f MiB (peak %.2f), webContent=%.2f, gpu=%.2f, net=%.2f, TREE=%.2f MiB (peak %.2f) | CPU main=%.3f%% wc=%.3f%% gpu=%.3f%% net=%.3f%% TREE=%.3f%% (cliErrors=%d)",
            Int(opts.windowSec),
            actRes.main_rss_mean_mib, actRes.main_rss_peak_mib,
            actRes.webcontent_rss_mean_mib, actRes.gpu_rss_mean_mib, actRes.net_rss_mean_mib,
            actRes.tree_rss_mean_mib, actRes.tree_rss_peak_mib,
            actRes.main_cpu_pct, actRes.webcontent_cpu_pct, actRes.gpu_cpu_pct, actRes.net_cpu_pct, actRes.tree_cpu_pct,
            actRes.cli_errors
        ))

        stopApp(p, helpers: Array(helpers.keys))
        activeChild = nil
        activeHelpers = []
        usleep(500_000)
    }

    print("\n=== Aggregates across \(opts.resourceRuns) runs ===")
    print("Idle   Tree RSS Mean (MiB): \(formatSummary(idleResults.map { $0.tree_rss_mean_mib }))")
    print("Idle   Tree CPU (%)       : \(formatSummary(idleResults.map { $0.tree_cpu_pct }))")
    print("Idle   Main RSS Mean (MiB): \(formatSummary(idleResults.map { $0.main_rss_mean_mib }))")
    print("Idle   Main CPU (%)       : \(formatSummary(idleResults.map { $0.main_cpu_pct }))")
    print("Active Tree RSS Mean (MiB): \(formatSummary(activeResults.map { $0.tree_rss_mean_mib }))")
    print("Active Tree RSS Peak (MiB): \(formatSummary(activeResults.map { $0.tree_rss_peak_mib }))")
    print("Active Tree CPU (%)       : \(formatSummary(activeResults.map { $0.tree_cpu_pct }))")
    print("Active Main RSS Mean (MiB): \(formatSummary(activeResults.map { $0.main_rss_mean_mib }))")
    print("Active Main CPU (%)       : \(formatSummary(activeResults.map { $0.main_cpu_pct }))")
    print("CLI / IPC invocation (ms) : \(formatSummary(allCliLatencies))")
}

struct JsonReport: Codable {
    var binary_path: String
    var mode: String
    var window_sec: Double
    var startup_runs: [StartupRun]
    var startup_summary: [String: StatsSummary]
    var interaction: InteractionReport?
    var idle_runs: [SampleResult]
    var active_runs: [SampleResult]
    var resource_summary: [String: StatsSummary]
    var cli_errors_total: Int
}

if let jsonOut = opts.jsonOut {
    var startupSummary: [String: StatsSummary] = [:]
    if let s = computeSummary(windowOnscreenMs) { startupSummary["window_onscreen_ms"] = s }
    if let s = computeSummary(settleMs) { startupSummary["cpu_settle_ms"] = s }
    if let s = computeSummary(firstRenderMs) { startupSummary["first_render_ms"] = s }

    var resourceSummary: [String: StatsSummary] = [:]
    if let s = computeSummary(idleResults.map { $0.tree_rss_mean_mib }) { resourceSummary["idle_tree_rss_mean_mib"] = s }
    if let s = computeSummary(idleResults.map { $0.tree_cpu_pct }) { resourceSummary["idle_tree_cpu_pct"] = s }
    if let s = computeSummary(idleResults.map { $0.main_rss_mean_mib }) { resourceSummary["idle_main_rss_mean_mib"] = s }
    if let s = computeSummary(idleResults.map { $0.main_cpu_pct }) { resourceSummary["idle_main_cpu_pct"] = s }
    if let s = computeSummary(activeResults.map { $0.tree_rss_mean_mib }) { resourceSummary["active_tree_rss_mean_mib"] = s }
    if let s = computeSummary(activeResults.map { $0.tree_rss_peak_mib }) { resourceSummary["active_tree_rss_peak_mib"] = s }
    if let s = computeSummary(activeResults.map { $0.tree_cpu_pct }) { resourceSummary["active_tree_cpu_pct"] = s }
    if let s = computeSummary(activeResults.map { $0.main_rss_mean_mib }) { resourceSummary["active_main_rss_mean_mib"] = s }
    if let s = computeSummary(activeResults.map { $0.main_cpu_pct }) { resourceSummary["active_main_cpu_pct"] = s }
    if let s = computeSummary(allCliLatencies) { resourceSummary["cli_invocation_ms"] = s }

    let report = JsonReport(
        binary_path: binaryPath,
        mode: opts.mode.rawValue,
        window_sec: opts.windowSec,
        startup_runs: startupRuns,
        startup_summary: startupSummary,
        interaction: interactionReport,
        idle_runs: idleResults,
        active_runs: activeResults,
        resource_summary: resourceSummary,
        cli_errors_total: activeResults.reduce(0) { $0 + $1.cli_errors }
    )
    let encoder = JSONEncoder()
    encoder.outputFormatting = [.prettyPrinted, .sortedKeys]
    if let data = try? encoder.encode(report) {
        try? data.write(to: URL(fileURLWithPath: jsonOut))
    }
}

cleanupAndExit(0)
