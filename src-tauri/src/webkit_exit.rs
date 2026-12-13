//! Graceful shutdown for WebKitGTK's helper processes on Linux (#249).
//!
//! Inside an AppImage, `omacal` and its `WebKitWebProcess` /
//! `WebKitNetworkProcess` children map binaries and libraries out of the
//! temporary squashfs FUSE mount (`/tmp/.mount_omacalXXXX`). When the main
//! process exits, the AppImage runtime unmounts that filesystem immediately —
//! while WebKitGTK's helpers are still tearing down asynchronously after their
//! IPC socket closed. Their next page fault into the unmounted image kills
//! them with `SIGBUS` and leaves a coredump behind.
//!
//! Sending `SIGTERM` to our own WebKit helper children and waiting briefly for
//! them to exit (or reach `Z`, at which point the kernel has already released
//! their `mm_struct` mappings) lets them finish while the mount still exists.
//!
//! Split as usual: `/proc` discovery and the bounded wait loop are pure over a
//! root path, clock step, and signal callback so unit tests run on every OS
//! against a fake `/proc`.

#![cfg_attr(not(any(target_os = "linux", test)), allow(dead_code))]

use std::collections::HashSet;
use std::path::Path;
use std::time::Duration;

/// WebKitGTK helper executable names that map files from the AppImage mount.
const WEBKIT_HELPERS: [&str; 2] = ["WebKitWebProcess", "WebKitNetworkProcess"];

/// Linux truncates `/proc/<pid>/comm` and `/proc/<pid>/stat`'s `(comm)` field
/// to `TASK_COMM_LEN - 1` (15 bytes): `"WebKitWebProces"` and
/// `"WebKitNetworkPr"`.
const TASK_COMM_CAP: usize = 15;

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) const EXIT_WAIT_LIMIT: Duration = Duration::from_millis(1500);
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) const EXIT_POLL_INTERVAL: Duration = Duration::from_millis(15);

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct WaitOutcome {
    pub signaled: Vec<u32>,
    pub remaining: Vec<u32>,
    pub polls: usize,
}

/// Parses `/proc/<pid>/stat` into `(comm, state, ppid)`.
///
/// `<comm>` is enclosed in parentheses and may itself contain spaces or `')'`,
/// so the closing delimiter is always the *last* `')'` on the line.
pub(crate) fn parse_proc_stat(stat: &str) -> Option<(String, char, u32)> {
    let open = stat.find('(')?;
    let close = stat.rfind(')')?;
    if close <= open {
        return None;
    }
    let comm = stat[open + 1..close].to_string();
    let after = stat.get(close + 1..)?.trim_start();
    let mut fields = after.split_whitespace();
    let state = fields.next()?.chars().next()?;
    let ppid: u32 = fields.next()?.parse().ok()?;
    Some((comm, state, ppid))
}

/// Whether a `/proc/<pid>` entry names one of WebKitGTK's helper processes.
///
/// Prefers `argv[0]` from `/proc/<pid>/cmdline` because it carries the full
/// executable basename; falls back to `stat`'s `comm` (accepting Linux's
/// 15-byte `TASK_COMM_LEN - 1` truncation) when `cmdline` is empty.
pub(crate) fn is_webkit_helper_name(comm: &str, cmdline: Option<&[u8]>) -> bool {
    if let Some(arg0) = cmdline
        .and_then(|raw| raw.split(|b| *b == 0).next())
        .filter(|a| !a.is_empty())
    {
        let arg0 = String::from_utf8_lossy(arg0);
        let base = arg0.rsplit('/').next().unwrap_or(arg0.as_ref());
        return WEBKIT_HELPERS.contains(&base);
    }
    WEBKIT_HELPERS
        .iter()
        .any(|h| comm == *h || comm == &h[..h.len().min(TASK_COMM_CAP)])
}

/// Live (`!Z`, `!X`) direct children of `our_pid` in `proc_root` whose name is
/// `WebKitWebProcess` or `WebKitNetworkProcess`.
///
/// Zombies (`Z`) and dead (`X`) tasks have already passed `exit_mm()` in the
/// kernel, so they hold no mappings inside the AppImage mount — and while the
/// parent thread is inside this shutdown wait, GLib's child reaper is paused,
/// so an exited child lands in `Z` rather than vanishing from `/proc`.
pub(crate) fn webkit_children_in(proc_root: &Path, our_pid: u32) -> Vec<u32> {
    let Ok(entries) = std::fs::read_dir(proc_root) else {
        return Vec::new();
    };
    let mut pids = Vec::new();
    for entry in entries.flatten() {
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|name| name.parse::<u32>().ok())
        else {
            continue;
        };
        if pid == 0 || pid == our_pid {
            continue;
        }
        let dir = entry.path();
        let Ok(stat) = std::fs::read_to_string(dir.join("stat")) else {
            continue;
        };
        let Some((comm, state, ppid)) = parse_proc_stat(&stat) else {
            continue;
        };
        if ppid != our_pid || matches!(state, 'Z' | 'X') {
            continue;
        }
        let cmdline = std::fs::read(dir.join("cmdline")).ok();
        if is_webkit_helper_name(&comm, cmdline.as_deref()) {
            pids.push(pid);
        }
    }
    pids.sort_unstable();
    pids
}

/// Sends `SIGTERM` (via `signal_term`) to all live WebKit helper children of
/// `our_pid` under `proc_root`, then polls every `poll` (via `sleep`) up to
/// `timeout` until none remain live.
pub(crate) fn terminate_and_wait_in<S, Sl>(
    proc_root: &Path,
    our_pid: u32,
    timeout: Duration,
    poll: Duration,
    mut signal_term: S,
    mut sleep: Sl,
) -> WaitOutcome
where
    S: FnMut(u32),
    Sl: FnMut(Duration),
{
    let mut signaled_set = HashSet::new();
    let mut signaled = Vec::new();

    let initial = webkit_children_in(proc_root, our_pid);
    if initial.is_empty() {
        return WaitOutcome {
            signaled,
            remaining: Vec::new(),
            polls: 0,
        };
    }
    for pid in initial {
        if signaled_set.insert(pid) {
            signal_term(pid);
            signaled.push(pid);
        }
    }

    let mut elapsed = Duration::ZERO;
    let mut polls = 0;
    let step = if poll.is_zero() {
        Duration::from_millis(1)
    } else {
        poll
    };

    while elapsed < timeout {
        let live = webkit_children_in(proc_root, our_pid);
        for &pid in &live {
            if signaled_set.insert(pid) {
                signal_term(pid);
                signaled.push(pid);
            }
        }
        if live.is_empty() {
            return WaitOutcome {
                signaled,
                remaining: Vec::new(),
                polls,
            };
        }
        let wait = step.min(timeout.saturating_sub(elapsed));
        sleep(wait);
        elapsed = elapsed.saturating_add(wait);
        polls += 1;
    }

    let remaining = webkit_children_in(proc_root, our_pid);
    WaitOutcome {
        signaled,
        remaining,
        polls,
    }
}

/// Terminates our own WebKit helper children at most once before the process
/// leaves. Idempotent so calling it on both an explicit exit helper and
/// `RunEvent::Exit` never waits twice.
pub(crate) fn shutdown_children_once() {
    #[cfg(target_os = "linux")]
    {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            let our_pid = std::process::id();
            let outcome = terminate_and_wait_in(
                Path::new("/proc"),
                our_pid,
                EXIT_WAIT_LIMIT,
                EXIT_POLL_INTERVAL,
                |pid| {
                    // SAFETY: `pid` is a positive u32 parsed from `/proc` with
                    // `ppid == our_pid`; `SIGTERM` asks the helper to exit cleanly.
                    unsafe {
                        libc::kill(pid as libc::pid_t, libc::SIGTERM);
                    }
                },
                std::thread::sleep,
            );
            if !outcome.remaining.is_empty() {
                tracing::debug!(
                    remaining = ?outcome.remaining,
                    "webkit helpers still running after exit grace window"
                );
            }
        });
    }
}

/// Routes `SIGTERM` and `SIGINT` into Tauri's normal exit sequence on Linux so
/// an autostarted instance killed at session logout (or Ctrl+C in a terminal)
/// shuts its WebKit helpers down before the AppImage unmounts (#249).
#[cfg(target_os = "linux")]
pub(crate) fn spawn_signal_exit(app: tauri::AppHandle) {
    use tokio::signal::unix::{signal, SignalKind};
    tauri::async_runtime::spawn(async move {
        let mut sigterm = match signal(SignalKind::terminate()) {
            Ok(s) => s,
            Err(e) => {
                tracing::warn!(%e, "could not install SIGTERM handler");
                return;
            }
        };
        let mut sigint = match signal(SignalKind::interrupt()) {
            Ok(s) => s,
            Err(e) => {
                tracing::warn!(%e, "could not install SIGINT handler");
                return;
            }
        };
        tokio::select! {
            _ = sigterm.recv() => tracing::info!("received SIGTERM, exiting"),
            _ = sigint.recv() => tracing::info!("received SIGINT, exiting"),
        }
        crate::exit_app(&app, 0);
        // Backstop if the GUI loop is wedged and never reaches `RunEvent::Exit`.
        tokio::time::sleep(Duration::from_secs(3)).await;
        crate::exit_process(0);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn write_proc_entry(
        root: &Path,
        pid: u32,
        comm: &str,
        state: char,
        ppid: u32,
        cmdline: Option<&[u8]>,
    ) {
        let dir = root.join(pid.to_string());
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("stat"),
            format!("{pid} ({comm}) {state} {ppid} 100 100 0 -1 0 0 0 0 0 0 0 0 0 20 0 1 0 0 0 0\n"),
        )
        .unwrap();
        if let Some(cmd) = cmdline {
            std::fs::write(dir.join("cmdline"), cmd).unwrap();
        }
    }

    /// Fake `/proc` discovery: matches only our own live `WebKitWebProcess` and
    /// `WebKitNetworkProcess` children (handling Linux's 15-byte `comm`
    /// truncation, spaces/parentheses in `comm`, other parents' WebKit helpers,
    /// non-WebKit children such as a launched browser, and already-zombied
    /// children).
    #[test]
    fn finds_only_our_live_webkit_children_in_proc() {
        let fake = tempfile::tempdir().unwrap();
        let root = fake.path();
        let us = 4200;

        // Our own PID entry and a non-numeric `/proc/self` entry.
        write_proc_entry(root, us, "omacal", 'R', 1, Some(b"/tmp/.mount_om/usr/bin/omacal\0"));
        std::fs::create_dir_all(root.join("self")).unwrap();

        // Real Linux shape: 15-byte truncated comm in `stat`, full path in `cmdline`.
        write_proc_entry(
            root,
            4201,
            "WebKitNetworkPr",
            'S',
            us,
            Some(b"/tmp/.mount_om/usr/lib/webkit2gtk-4.1/WebKitNetworkProcess\x007\0"),
        );
        write_proc_entry(
            root,
            4202,
            "WebKitWebProces",
            'S',
            us,
            Some(b"/usr/libexec/webkit2gtk-4.1/WebKitWebProcess\x0012\0"),
        );
        // Empty cmdline fallback still matches the 15-char kernel comm.
        write_proc_entry(root, 4203, "WebKitWebProces", 'S', us, Some(b""));

        // Must NOT match:
        // 1) A child with a lookalike prefix in cmdline.
        write_proc_entry(
            root,
            4204,
            "WebKitWebProces",
            'S',
            us,
            Some(b"/usr/bin/WebKitWebProcessLookalike\0"),
        );
        // 2) Another process's WebKitWebProcess (e.g. Epiphany).
        write_proc_entry(
            root,
            4205,
            "WebKitWebProces",
            'S',
            9999,
            Some(b"/usr/lib/webkit2gtk-4.1/WebKitWebProcess\0"),
        );
        // 3) A browser child launched by OmaCal (even with parens/spaces in comm).
        write_proc_entry(
            root,
            4206,
            "chromium (gpu)",
            'S',
            us,
            Some(b"/usr/lib/chromium/chromium\0"),
        );
        // 4) An already-zombied WebKit child (`exit_mm` already completed).
        write_proc_entry(
            root,
            4207,
            "WebKitWebProces",
            'Z',
            us,
            Some(b"/usr/lib/webkit2gtk-4.1/WebKitWebProcess\0"),
        );

        assert_eq!(webkit_children_in(root, us), vec![4201, 4202, 4203]);
    }

    /// Children that exit (either disappearing from `/proc` or entering zombie
    /// state `Z` while the parent is waiting) stop the loop immediately without
    /// burning the 1.5 s cap.
    #[test]
    fn signals_children_and_returns_as_soon_as_they_exit_or_zombie() {
        let fake = tempfile::tempdir().unwrap();
        let root = fake.path();
        let us = 500;
        write_proc_entry(root, 501, "WebKitWebProces", 'S', us, None);
        write_proc_entry(root, 502, "WebKitNetworkPr", 'S', us, None);

        let signaled = RefCell::new(Vec::new());
        let ticks = RefCell::new(0usize);

        let outcome = terminate_and_wait_in(
            root,
            us,
            Duration::from_millis(1500),
            Duration::from_millis(15),
            |pid| signaled.borrow_mut().push(pid),
            |_dt| {
                let mut t = ticks.borrow_mut();
                *t += 1;
                if *t == 1 {
                    // 501 transitions to zombie (`Z`); 502 is still tearing down.
                    write_proc_entry(root, 501, "WebKitWebProces", 'Z', us, None);
                } else if *t == 2 {
                    // 502 vanishes completely.
                    std::fs::remove_dir_all(root.join("502")).unwrap();
                }
            },
        );

        assert_eq!(*signaled.borrow(), vec![501, 502]);
        assert_eq!(
            outcome,
            WaitOutcome {
                signaled: vec![501, 502],
                remaining: Vec::new(),
                polls: 2,
            }
        );
    }

    /// A helper that ignores `SIGTERM` bounds the wait at `timeout` rather than
    /// hanging shutdown forever.
    #[test]
    fn bounds_the_wait_when_a_helper_does_not_exit_before_timeout() {
        let fake = tempfile::tempdir().unwrap();
        let root = fake.path();
        let us = 700;
        write_proc_entry(root, 701, "WebKitWebProces", 'S', us, None);

        let slept = RefCell::new(Duration::ZERO);
        let outcome = terminate_and_wait_in(
            root,
            us,
            Duration::from_millis(50),
            Duration::from_millis(15),
            |_pid| {},
            |dt| *slept.borrow_mut() += dt,
        );

        assert_eq!(*slept.borrow(), Duration::from_millis(50));
        assert_eq!(outcome.signaled, vec![701]);
        assert_eq!(outcome.remaining, vec![701]);
        assert_eq!(outcome.polls, 4); // 15 + 15 + 15 + 5 ms
    }
}
