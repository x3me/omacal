//! Restarting omacal without trusting the teardown that betrayed it.
//!
//! `app.restart()` leaves through `exit()`, and `exit()` runs every
//! exit-time destructor GTK, WebKitGTK and zbus have registered — a
//! gauntlet that, on the field evidence of 2026-08-26, the old instance
//! does not survive: after each in-app update the outgoing main hung
//! inside that teardown forever (a windowless zombie executing a deleted
//! AppImage, one per update, with its stale `/tmp/.mount_omacal*` beside
//! it), and its WebKit renderer aborted out of glibc's exit-time
//! consistency checks — a coredump notification per update.
//!
//! So a restart here spawns the fresh image and then leaves through
//! `_exit`, running no exit handlers at all. That is not a shortcut but
//! the design: everything this app must not lose is already durable —
//! calendar state lives in SQLite behind WAL, tokens in the keyring,
//! settings in the same database, every write transactional — and the one
//! thing teardown "orderliness" was buying was the hang.
//!
//! The image to spawn is `$APPIMAGE` when set — the file the updater just
//! replaced, which is exactly the point — and the current executable
//! otherwise (a .deb's binary, the macOS .app, a dev build). Resolution is
//! the pure, tested half; the spawn and the `_exit` are the shell.

use std::path::PathBuf;

/// How the fresh instance should be started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Restart {
    /// Run this file directly: the AppImage, a .deb's binary, a dev build.
    Exec(PathBuf),
    /// Hand this `.app` to LaunchServices via `open`.
    ///
    /// **A macOS app is the bundle, not the Mach-O inside it.** Spawning
    /// `Contents/MacOS/omacal` yields a process LaunchServices never
    /// registered: no Dock ownership, no activation, and a bundle the
    /// updater has just replaced underneath it. `open -n` is how a Mac
    /// starts an app, so it is how omacal restarts itself into one.
    Bundle(PathBuf),
}

/// What a restart should start.
///
/// The AppImage the runtime names wins — post-update those are the *new*
/// bytes at that same path, which is the whole point of restarting. Failing
/// that, on macOS the enclosing `.app` if this executable lives inside one,
/// and otherwise the executable itself.
pub(crate) fn restart_target(
    appimage: Option<std::ffi::OsString>,
    current_exe: Option<PathBuf>,
    is_macos: bool,
) -> Option<Restart> {
    if let Some(img) = appimage {
        return Some(Restart::Exec(PathBuf::from(img)));
    }
    let exe = current_exe?;
    if is_macos {
        if let Some(bundle) = enclosing_app_bundle(&exe) {
            return Some(Restart::Bundle(bundle));
        }
    }
    Some(Restart::Exec(exe))
}

/// The `.app` directory containing `exe`, for the canonical
/// `Foo.app/Contents/MacOS/foo` layout — and only that layout, so a stray
/// `.app` component somewhere else in the path cannot capture the launch.
fn enclosing_app_bundle(exe: &std::path::Path) -> Option<PathBuf> {
    let macos_dir = exe.parent()?;
    if macos_dir.file_name()? != "MacOS" {
        return None;
    }
    let contents = macos_dir.parent()?;
    if contents.file_name()? != "Contents" {
        return None;
    }
    let bundle = contents.parent()?;
    if bundle.extension()? == "app" {
        Some(bundle.to_path_buf())
    } else {
        None
    }
}

/// Spawns the fresh instance and leaves without teardown. Never returns.
pub(crate) fn hard_restart() -> ! {
    match restart_target(
        std::env::var_os("APPIMAGE"),
        std::env::current_exe().ok(),
        cfg!(target_os = "macos"),
    ) {
        Some(Restart::Exec(target)) => {
            let mut cmd = std::process::Command::new(&target);
            // **Never hand the replacement a path into the mount we are
            // leaving.** See `env_without_appdir` for what that costs.
            if let Some(appdir) = std::env::var("APPDIR").ok().filter(|d| !d.is_empty()) {
                for (key, value) in
                    env_without_appdir(&appdir, std::env::vars().collect::<Vec<_>>())
                {
                    match value {
                        Some(v) => cmd.env(key, v),
                        None => cmd.env_remove(key),
                    };
                }
                // The working directory is inside that mount too — AppRun
                // moves there — and an inherited cwd pins it just as a
                // mapping does.
                cmd.current_dir("/");
            }
            if let Err(e) = cmd.spawn() {
                tracing::error!(%e, ?target, "restart could not spawn the new instance");
            }
        }
        Some(Restart::Bundle(bundle)) => {
            // `-n` because the instance asking for this restart is still
            // alive for the next microsecond: without it `open` would find
            // the dying app and merely try to activate it, and nothing
            // would come back. The single-instance socket sorts out any
            // overlap — and a stale one left by `_exit` refuses connections,
            // so the newcomer proceeds rather than deferring to a ghost.
            if let Err(e) = std::process::Command::new("/usr/bin/open").arg("-n").arg(&bundle).spawn()
            {
                tracing::error!(%e, ?bundle, "restart could not open the app bundle");
            }
        }
        None => tracing::error!("restart found nothing to spawn"),
    }
    // `_exit`, not `exit`: no atexit handlers, no destructor gauntlet, no
    // zombie. See the module doc for why nothing of value is lost.
    #[cfg(unix)]
    unsafe {
        libc::_exit(0)
    }
    #[cfg(not(unix))]
    std::process::exit(0)
}

/// The environment changes that stop a replacement pinning the mount its
/// predecessor is leaving, as `(key, Some(new value) | None to drop)`.
///
/// **The leak this closes.** An AppImage runs from a squashfs mounted at
/// `/tmp/.mount_omacalXXXX` and served by a FUSE process; `AppRun` points a
/// dozen variables at that directory. `hard_restart` spawns the replacement
/// with this process's environment, so the *new* instance loaded
/// `GSETTINGS_SCHEMA_DIR`'s `gschemas.compiled` from the *old* mount and
/// mmapped it — which pins that mount for the life of the new process. Its
/// FUSE server can then never unmount, and sits in `fuse_dev_do_read`
/// forever. One stranded process and one stale mount per restart, found on
/// the real box with three mounts where there should have been one
/// (2026-09-09).
///
/// #63 reaped the WebKit helpers, which is a different leak with the same
/// symptom; this is the one that outlived it.
///
/// **Colon lists lose only the offending entries.** `XDG_DATA_DIRS` carries
/// the system's own directories beside the bundle's, and dropping it whole
/// would take `/usr/share` with it — the new `AppRun` prepends to what it
/// inherits rather than rebuilding it.
pub(crate) fn env_without_appdir(
    appdir: &str,
    vars: Vec<(String, String)>,
) -> Vec<(String, Option<String>)> {
    vars.into_iter()
        .filter(|(_, v)| v.contains(appdir))
        .map(|(k, v)| {
            // A single value that *is* the path goes; a list keeps whatever
            // does not point inside the mount.
            let kept: Vec<&str> = v.split(':').filter(|part| !part.contains(appdir)).collect();
            (k, (!kept.is_empty()).then(|| kept.join(":")))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The AppImage path wins even though a mounted AppImage's
    /// `current_exe` exists — the mount holds the *old* bytes, and the
    /// whole point of restarting after an update is executing the new
    /// ones at `$APPIMAGE`.
    #[test]
    fn the_appimage_outranks_the_mounted_executable() {
        assert_eq!(
            restart_target(
                Some("/home/u/.local/bin/omacal".into()),
                Some(PathBuf::from("/tmp/.mount_omacal1/usr/bin/omacal")),
                false,
            ),
            Some(Restart::Exec(PathBuf::from("/home/u/.local/bin/omacal")))
        );
        assert_eq!(
            restart_target(None, Some(PathBuf::from("/usr/bin/omacal")), false),
            Some(Restart::Exec(PathBuf::from("/usr/bin/omacal")))
        );
        assert_eq!(restart_target(None, None, false), None);
    }

    /// **A macOS app is the bundle.** Restarting by exec'ing the Mach-O
    /// inside `Contents/MacOS` gives a process LaunchServices never
    /// registered — which is what the field report of an update that does
    /// not come back properly looks like.
    #[test]
    fn macos_restarts_the_bundle_and_not_the_binary_inside_it() {
        assert_eq!(
            restart_target(
                None,
                Some(PathBuf::from("/Applications/omacal.app/Contents/MacOS/omacal")),
                true,
            ),
            Some(Restart::Bundle(PathBuf::from("/Applications/omacal.app")))
        );
    }

    /// Only the canonical layout counts. A bare binary on a Mac — a
    /// `cargo tauri dev` build, a Homebrew-style install — is exec'd as it
    /// always was, and a stray `.app` elsewhere in the path captures
    /// nothing.
    #[test]
    fn a_mac_binary_outside_a_bundle_is_still_exec_d() {
        assert_eq!(
            restart_target(None, Some(PathBuf::from("/Users/u/omacal/target/debug/omacal")), true),
            Some(Restart::Exec(PathBuf::from("/Users/u/omacal/target/debug/omacal")))
        );
        assert_eq!(
            restart_target(None, Some(PathBuf::from("/Users/u/x.app/bin/omacal")), true),
            Some(Restart::Exec(PathBuf::from("/Users/u/x.app/bin/omacal")))
        );
    }

    /// Linux is untouched by the macOS branch even for a path that looks
    /// like a bundle — the flag decides, not the shape.
    #[test]
    fn the_bundle_rule_is_macos_only() {
        assert_eq!(
            restart_target(None, Some(PathBuf::from("/opt/omacal.app/Contents/MacOS/omacal")), false),
            Some(Restart::Exec(PathBuf::from("/opt/omacal.app/Contents/MacOS/omacal")))
        );
    }

    /// The real environment from the box this was found on, trimmed to the
    /// variables that mattered. `GSETTINGS_SCHEMA_DIR` is the one that
    /// actually pinned the mount — the new instance mmapped
    /// `gschemas.compiled` out of its predecessor's squashfs and held it
    /// open for good.
    #[test]
    fn the_replacement_inherits_nothing_pointing_into_the_old_mount() {
        let appdir = "/tmp/.mount_omacalbkIfJe";
        let changes = env_without_appdir(appdir, vec![
            ("APPDIR".into(), appdir.into()),
            ("GSETTINGS_SCHEMA_DIR".into(), format!("{appdir}/usr/share/glib-2.0/schemas")),
            ("LD_LIBRARY_PATH".into(), format!("{appdir}/usr/lib")),
            ("HOME".into(), "/home/plamen".into()),
            ("APPIMAGE".into(), "/home/plamen/.local/bin/omacal".into()),
        ]);
        let by_key = |k: &str| changes.iter().find(|(key, _)| key == k).map(|(_, v)| v.clone());

        // Every path into the mount is dropped outright.
        assert_eq!(by_key("APPDIR"), Some(None));
        assert_eq!(by_key("GSETTINGS_SCHEMA_DIR"), Some(None), "the one that pinned it");
        assert_eq!(by_key("LD_LIBRARY_PATH"), Some(None));
        // Everything else is left alone — not merely re-set to itself, but
        // absent from the changes, so the spawn does not touch it.
        assert_eq!(by_key("HOME"), None, "an unrelated variable was disturbed");
        assert_eq!(
            by_key("APPIMAGE"), None,
            "APPIMAGE names the file, not the mount — the replacement needs it",
        );
    }

    /// A colon list keeps the entries that are not in the mount. Dropping
    /// `XDG_DATA_DIRS` whole would take `/usr/share` with it, and the new
    /// `AppRun` prepends to what it inherits rather than rebuilding it.
    #[test]
    fn a_path_list_loses_only_the_entries_inside_the_old_mount() {
        let appdir = "/tmp/.mount_omacalbkIfJe";
        let changes = env_without_appdir(appdir, vec![(
            "XDG_DATA_DIRS".into(),
            format!("{appdir}/usr/share:/usr/local/share:/usr/share"),
        )]);
        assert_eq!(
            changes,
            vec![("XDG_DATA_DIRS".to_string(), Some("/usr/local/share:/usr/share".to_string()))],
        );
    }

    /// Off an AppImage there is no `APPDIR`, and nothing should be touched —
    /// a dev build and a `.deb` install both restart through this path.
    #[test]
    fn a_build_that_is_not_an_appimage_has_its_environment_left_whole() {
        let changes = env_without_appdir("/tmp/.mount_omacalXXXX", vec![
            ("HOME".into(), "/home/plamen".into()),
            ("XDG_DATA_DIRS".into(), "/usr/local/share:/usr/share".into()),
        ]);
        assert!(changes.is_empty(), "changed {changes:?}");
    }
}
