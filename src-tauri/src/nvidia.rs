//! Keeping WebKit's DMA-BUF renderer off the Nvidia driver — only there, and
//! only for a WebKit that needs it.
//!
//! Under the proprietary Nvidia driver, WebKitGTK's DMA-BUF renderer can fail
//! to allocate its GBM buffers, and the window comes up blank — on the machine
//! of someone who just installed the app and has no reason to suspect their
//! GPU. Exporting `WEBKIT_DISABLE_DMABUF_RENDERER=1` avoids that. Exporting
//! it *unconditionally* is the opposite bug: on a hybrid laptop the
//! compositor renders on the integrated GPU, where DMA-BUF works, and
//! disabling it there drops WebKit onto a shared-memory path that makes every
//! scroll sluggish. renCal shipped the blanket version and had to walk it
//! back (their #45 then #102); this is the scoped version, so we skip the
//! first half of that experiment.
//!
//! It stopped being a fix, too (#246). On a current WebKitGTK the path that is
//! left with the renderer off loses the page as soon as anything is drawn over
//! it: a click on the calendar emptied the whole window. WebKit repaired the
//! renderer's own Nvidia fault meanwhile, so from [`RENDERER_FIXED_IN`] on a
//! Wayland session keeps it.
//!
//! WebKit renders on the session's EGL display — the compositor's GPU. So
//! the variable is set only when *that* GPU is the Nvidia one, not merely
//! because the Nvidia module is loaded.
//!
//! Split like `tray`: the decision is pure and tested, the sysfs and
//! environment reads around it are the untested OS half.

use std::path::Path;

/// Mesa-backed drivers whose DMA-BUF path is known-good. One of these
/// holding the boot GPU on a hybrid machine means the compositor renders
/// there and the workaround must not fire.
const MESA_GPU_DRIVERS: [&str; 4] = ["i915", "xe", "amdgpu", "radeon"];

/// The first WebKitGTK whose DMA-BUF renderer is trusted on Nvidia.
///
/// WebKit's fix is bug 324551: the renderer broke the compositor's explicit
/// sync rule, and the compositor closed the connection. It is in the sources
/// of 2.54.2 already; 2.54.3 is the version the reporter of #246 ran with the
/// renderer on, and nobody has shown an older one to work.
const RENDERER_FIXED_IN: (u32, u32, u32) = (2, 54, 3);

/// A render device as [`nvidia_backs_session`] sees it: which kernel driver
/// bound it, and whether the firmware booted on it.
struct Gpu {
    driver: String,
    boot_vga: bool,
}

/// Exports `WEBKIT_DISABLE_DMABUF_RENDERER=1` when the Nvidia GPU backs the
/// session. Must run before the builder assembles — GTK and WebKit read the
/// variable once, when they initialise, and never again.
pub(crate) fn apply_if_needed() {
    // An explicit value wins, whatever it says: WebKit reads `0` as "keep
    // the renderer on", so a user's own export doubles as the escape hatch
    // for the day this detection guesses wrong.
    if std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_some() {
        return;
    }

    // The proprietary driver is not even loaded — nothing to work around.
    if !Path::new("/proc/driver/nvidia/version").exists() {
        return;
    }

    if !nvidia_backs_session(compositor_primary_driver(), &gpus()) {
        tracing::info!(
            "Nvidia driver present but another GPU backs the session; \
             keeping WebKit's DMA-BUF renderer"
        );
        return;
    }

    // The library this process runs on, not the one it was built against: the
    // AppImage carries an older WebKit than the desktop around it.
    let webkit = tauri::webview_version().ok();
    let var = |name| std::env::var(name).ok();
    let wayland = on_wayland(var("GDK_BACKEND").as_deref(), var("WAYLAND_DISPLAY").as_deref());
    if renderer_works_on_nvidia(webkit.as_deref(), wayland) {
        tracing::info!(webkit, "Nvidia GPU backs the session; keeping WebKit's DMA-BUF renderer");
    } else {
        tracing::info!(webkit, wayland, "Nvidia GPU backs the session; disabling WebKit's DMA-BUF renderer");
        std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
    }
}

/// Whether this WebKitGTK's DMA-BUF renderer can be left on over Nvidia.
///
/// Wayland only: the fault that was fixed is a Wayland one, and X11 has
/// nobody's word that the renderer works there. A version that cannot be read
/// is an old one.
fn renderer_works_on_nvidia(webkit: Option<&str>, wayland: bool) -> bool {
    let version = webkit.and_then(|v| {
        let mut parts = v.split('.').map(|n| n.parse::<u32>().ok());
        Some((parts.next()??, parts.next()??, parts.next()??))
    });
    wayland && version.is_some_and(|v| v >= RENDERER_FIXED_IN)
}

/// Whether GTK will open its window on Wayland: the first backend
/// `GDK_BACKEND` names, and without one, Wayland wherever there is a
/// compositor to ask.
fn on_wayland(gdk_backend: Option<&str>, wayland_display: Option<&str>) -> bool {
    match gdk_backend.and_then(|b| b.split(',').map(str::trim).find(|b| ["wayland", "x11"].contains(b))) {
        Some(backend) => backend == "wayland",
        None => wayland_display.is_some_and(|d| !d.is_empty()),
    }
}

/// The decision alone, pure so every hybrid case is testable on machines
/// with none of the hardware.
///
/// `explicit_primary` is the compositor's own device list when it published
/// one: the outer `Some` means a list named a primary device, the inner
/// `Option` is that device resolved to its driver. A named-but-unresolvable
/// device reads as *not* Nvidia — keeping a working renderer is the cheap
/// mistake, disabling one is the expensive one.
fn nvidia_backs_session(explicit_primary: Option<Option<String>>, gpus: &[Gpu]) -> bool {
    if let Some(primary) = explicit_primary {
        return primary.as_deref() == Some("nvidia");
    }

    let has_mesa_gpu =
        gpus.iter().any(|g| MESA_GPU_DRIVERS.contains(&g.driver.as_str()));
    let nvidia_is_boot_vga = gpus.iter().any(|g| g.driver == "nvidia" && g.boot_vga);

    // An Nvidia-only machine, or a hybrid that boots on the Nvidia card —
    // the GPU compositors pick as primary by default. A Mesa GPU holding
    // boot_vga means the session's EGL device is the Mesa one and DMA-BUF
    // works fine there.
    !has_mesa_gpu || nvidia_is_boot_vga
}

/// The compositor's explicit device list, resolved to the primary entry's
/// driver. Hyprland's aquamarine reads `AQ_DRM_DEVICES`, wlroots reads
/// `WLR_DRM_DEVICES`; in both, the first entry is the GPU the session
/// renders on. `None` when neither variable names a device.
fn compositor_primary_driver() -> Option<Option<String>> {
    for var in ["AQ_DRM_DEVICES", "WLR_DRM_DEVICES"] {
        if let Some(devices) = std::env::var_os(var) {
            let devices = devices.to_string_lossy();
            if let Some(primary) = devices.split(':').find(|entry| !entry.is_empty()) {
                return Some(device_driver(Path::new(primary)));
            }
        }
    }
    None
}

/// The GPU entries under `/sys/class/drm` — `card0`, `card1` — skipping
/// connector entries like `card0-HDMI-A-1`.
fn gpus() -> Vec<Gpu> {
    let Ok(entries) = std::fs::read_dir("/sys/class/drm") else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|entry| {
            entry
                .file_name()
                .to_str()
                .and_then(|name| name.strip_prefix("card"))
                .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()))
        })
        .filter_map(|entry| {
            let card = entry.path();
            Some(Gpu { driver: card_driver(&card)?, boot_vga: is_boot_vga(&card) })
        })
        .collect()
}

/// Kernel driver bound to a `/sys/class/drm` card — `nvidia`, `i915`, …
fn card_driver(card: &Path) -> Option<String> {
    let target = std::fs::read_link(card.join("device/driver")).ok()?;
    Some(target.file_name()?.to_string_lossy().into_owned())
}

/// Whether the firmware booted on this card — the GPU compositors pick as
/// their primary render device when nothing says otherwise.
fn is_boot_vga(card: &Path) -> bool {
    std::fs::read_to_string(card.join("device/boot_vga")).is_ok_and(|v| v.trim() == "1")
}

/// Driver for a DRM device path as spelled in the compositor's list —
/// `/dev/dri/card1`, or the by-path symlink Hyprland configs prefer.
fn device_driver(device: &Path) -> Option<String> {
    let resolved = std::fs::canonicalize(device).ok()?;
    card_driver(&Path::new("/sys/class/drm").join(resolved.file_name()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gpu(driver: &str, boot_vga: bool) -> Gpu {
        Gpu { driver: driver.into(), boot_vga }
    }

    /// The desktop tower with one Nvidia card — the original blank-window
    /// report. No Mesa GPU anywhere, so the renderer must go.
    #[test]
    fn an_nvidia_only_machine_disables_the_renderer() {
        assert!(nvidia_backs_session(None, &[gpu("nvidia", true)]));
        // Even when boot_vga is unreadable: with nothing but Nvidia present
        // there is no other GPU the session could be rendering on.
        assert!(nvidia_backs_session(None, &[gpu("nvidia", false)]));
    }

    /// The common hybrid laptop: the firmware boots on the integrated GPU,
    /// the compositor renders there, DMA-BUF works — disabling it is the
    /// sluggish-UI bug, not a fix.
    #[test]
    fn a_hybrid_that_boots_on_the_integrated_gpu_keeps_the_renderer() {
        assert!(!nvidia_backs_session(
            None,
            &[gpu("i915", true), gpu("nvidia", false)]
        ));
        assert!(!nvidia_backs_session(
            None,
            &[gpu("amdgpu", true), gpu("nvidia", false)]
        ));
        // boot_vga unreadable on both: a Mesa GPU is present and nothing
        // says Nvidia is primary, so the renderer stays.
        assert!(!nvidia_backs_session(
            None,
            &[gpu("xe", false), gpu("nvidia", false)]
        ));
    }

    /// The mux-switched laptop set to discrete-only, or a desktop whose
    /// display cable is on the Nvidia card: Mesa hardware present, but the
    /// session renders on Nvidia.
    #[test]
    fn a_hybrid_that_boots_on_the_nvidia_gpu_disables_the_renderer() {
        assert!(nvidia_backs_session(
            None,
            &[gpu("i915", false), gpu("nvidia", true)]
        ));
    }

    /// A compositor that names its own device list has already decided which
    /// GPU the session renders on; the card scan's guess must lose to it, in
    /// both directions.
    #[test]
    fn the_compositors_own_device_list_outranks_the_card_scan() {
        // The scan says hybrid-on-integrated, the list says Nvidia: disable.
        assert!(nvidia_backs_session(
            Some(Some("nvidia".into())),
            &[gpu("i915", true), gpu("nvidia", false)]
        ));
        // The scan says Nvidia-boots, the list says integrated: keep.
        assert!(!nvidia_backs_session(
            Some(Some("i915".into())),
            &[gpu("i915", false), gpu("nvidia", true)]
        ));
    }

    /// A device list whose primary entry did not resolve to a driver. The
    /// honest reading is "unknown", and unknown keeps the renderer: a wrong
    /// keep is a blank window with `WEBKIT_DISABLE_DMABUF_RENDERER=1` as the
    /// documented fix, a wrong disable is an app that is quietly slow forever.
    #[test]
    fn an_unresolvable_explicit_device_keeps_the_renderer() {
        assert!(!nvidia_backs_session(Some(None), &[gpu("nvidia", true)]));
    }

    /// #246: WebKitGTK 2.54.3 under Hyprland, where the calendar vanished at a
    /// click with the renderer off and stayed with it on.
    #[test]
    fn a_webkit_with_the_nvidia_fix_keeps_the_renderer_on_wayland() {
        for fixed in ["2.54.3", "2.54.6", "2.56.0", "3.0.0"] {
            assert!(renderer_works_on_nvidia(Some(fixed), true), "{fixed}");
        }
    }

    /// 2.9.9 is here for its digits: as text it sorts after 2.54.3.
    #[test]
    fn an_older_webkit_or_an_unreadable_version_loses_the_renderer() {
        for old in ["2.54.2", "2.52.5", "2.9.9", "1.99.9", "2.54", "", "unknown"] {
            assert!(!renderer_works_on_nvidia(Some(old), true), "{old:?}");
        }
        assert!(!renderer_works_on_nvidia(None, true));
    }

    #[test]
    fn x11_loses_the_renderer_whatever_the_webkit() {
        assert!(!renderer_works_on_nvidia(Some("2.54.3"), false));
    }

    #[test]
    fn the_backend_gtk_is_told_to_use_outranks_the_session() {
        assert!(on_wayland(None, Some("wayland-1")));
        assert!(!on_wayland(None, None), "an X11 session");
        assert!(!on_wayland(None, Some("")));
        assert!(!on_wayland(Some("x11"), Some("wayland-1")), "XWayland, asked for");
        assert!(!on_wayland(Some("x11,wayland"), Some("wayland-1")), "the first one named");
        assert!(on_wayland(Some("wayland,x11,*"), Some("wayland-1")));
        assert!(on_wayland(Some("*"), Some("wayland-1")), "any backend is GTK's own choice");
        assert!(on_wayland(Some(""), Some("wayland-1")));
    }

    /// Sysfs yielded nothing at all, but `/proc/driver/nvidia/version` got us
    /// here — the driver is loaded and no other GPU is in evidence, which is
    /// the Nvidia-only shape.
    #[test]
    fn no_readable_cards_reads_as_nvidia_only() {
        assert!(nvidia_backs_session(None, &[]));
    }
}
