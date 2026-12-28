//! Start-on-login integration via `auto-launch = "0.6"`.
//!
//! Preserves `tray::autostart_action(demo, wanted)` semantics:
//! - Demo mode leaves any existing real entry alone (`Autostart::LeaveAlone`).
//! - Passing `--autostart` (`tray::AUTOSTART_FLAG`) tells startup whether the
//!   launch came from login so `StartOnLogin::Background` can start with 0 windows.

use auto_launch::{AutoLaunch, AutoLaunchBuilder};

use crate::backend::restart::{restart_target, Restart};
use crate::backend::tray::{autostart_action, Autostart, AUTOSTART_FLAG};

const APP_NAME: &str = "omacal";
const BUNDLE_ID: &str = "com.omacal.app";

fn resolve_app_path() -> Option<String> {
    let target = restart_target(
        std::env::var_os("APPIMAGE"),
        std::env::current_exe().ok(),
        cfg!(target_os = "macos"),
    )?;
    let path = match target {
        Restart::Exec(p) | Restart::Bundle(p) => p,
    };
    Some(path.to_string_lossy().into_owned())
}

fn build_auto_launch(app_path: &str) -> auto_launch::Result<AutoLaunch> {
    let mut builder = AutoLaunchBuilder::new();
    builder.set_app_name(APP_NAME);
    builder.set_app_path(app_path);
    builder.set_args(&[AUTOSTART_FLAG]);
    #[cfg(target_os = "macos")]
    {
        builder.set_macos_launch_mode(auto_launch::MacOSLaunchMode::LaunchAgent);
        builder.set_bundle_identifiers(&[BUNDLE_ID]);
    }
    #[cfg(target_os = "linux")]
    {
        builder.set_linux_launch_mode(auto_launch::LinuxLaunchMode::XdgAutostart);
    }
    let _ = BUNDLE_ID;
    builder.build()
}

pub(crate) fn apply_autostart(demo: bool, wanted: bool) {
    let action = autostart_action(demo, wanted);
    if action == Autostart::LeaveAlone {
        return;
    }
    let Some(app_path) = resolve_app_path() else {
        tracing::warn!("could not resolve application path for start-on-login");
        return;
    };
    let launcher = match build_auto_launch(&app_path) {
        Ok(l) => l,
        Err(e) => {
            tracing::warn!(%e, "could not build start-on-login entry");
            return;
        }
    };
    let result = match action {
        Autostart::Register => launcher.enable(),
        Autostart::Unregister => launcher.disable(),
        Autostart::LeaveAlone => return,
    };
    if let Err(e) = result {
        tracing::warn!(%e, wanted, "could not apply the start-on-login setting");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_auto_launch_with_autostart_flag() {
        let launcher = build_auto_launch("/tmp/omacal").unwrap();
        assert_eq!(launcher.get_app_name(), "omacal");
        assert_eq!(launcher.get_args(), &[AUTOSTART_FLAG]);
    }
}
