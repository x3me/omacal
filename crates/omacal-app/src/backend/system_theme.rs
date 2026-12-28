//! The system's light-or-dark setting, for a desktop with no Omarchy theme.
//!
//! "Follow the desktop theme" only ever followed Omarchy: anywhere else the
//! app resolved its dark palette whatever the system said, so a Mac in light
//! mode opened dark, every time. This reads the setting at launch and keeps
//! it current, repainting when the user flips it — the same live repaint
//! `theme_watch` gives an Omarchy theme switch.
//!
//! - **macOS**: the window's own appearance, and `WindowEvent::ThemeChanged`
//!   (wired in `lib.rs`).
//! - **Linux**: the freedesktop portal's `org.freedesktop.appearance`
//!   `color-scheme`, which GNOME and KDE both publish, and its
//!   `SettingChanged` signal. Not GTK's own dark preference: this app *sets*
//!   that hint (`apply_gtk_dark_hint`), so reading it would read our answer.

use crate::theme::{self, SystemScheme};
use crate::{BackendEvent, BackendHandle};

/// A new system setting: remember it, and repaint if the app is following it
/// — `Auto`, and no Omarchy theme taking precedence. A pinned palette is not
/// following anything, so the flip is not news to it.
///
/// Spawns onto the Tokio runtime so the GPUI foreground/UI thread never blocks.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn changed(backend: &BackendHandle, scheme: SystemScheme) {
    let b = backend.clone();
    backend.spawn(async move {
        changed_async(&b, scheme).await;
    });
}

/// [`changed`] for a caller already on the async runtime.
pub async fn changed_async(backend: &BackendHandle, scheme: SystemScheme) {
    if theme::system_scheme() == scheme {
        return;
    }
    theme::set_system_scheme(scheme);
    if theme::omarchy_theme_dir().is_some() {
        return;
    }
    let pool = &backend.state.pool;
    let appearance = crate::settings::appearance(pool).await;
    if appearance.is_pinned() {
        return;
    }
    // The pair is re-read on every flip, not captured at launch: it can be
    // changed in Settings while the app runs, and the next flip must wear it.
    let auto = crate::settings::auto_pair(pool).await;
    let palette = theme::resolve(None, appearance, auto);
    tracing::info!(?scheme, "system appearance changed, repainting");
    backend.emit(BackendEvent::ThemeChanged(palette));
}

/// Maps GPUI's `WindowAppearance` to `SystemScheme`.
pub fn from_window_appearance(appearance: gpui::WindowAppearance) -> SystemScheme {
    match appearance {
        gpui::WindowAppearance::Light | gpui::WindowAppearance::VibrantLight => SystemScheme::Light,
        gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark => SystemScheme::Dark,
    }
}

/// Reads the setting once, before the first palette is resolved, and on
/// Linux starts listening for changes. Never fatal: without an answer the
/// app is on no preference, which is dark, as it always was.
pub fn init(backend: &BackendHandle, initial_appearance: Option<gpui::WindowAppearance>) {
    if cfg!(target_os = "macos") {
        if let Some(a) = initial_appearance {
            theme::set_system_scheme(from_window_appearance(a));
        }
        return;
    }
    follow_portal(backend);
}

/// Linux's half of [`init`]: the portal's colour scheme, read once and then
/// watched. A function of its own, with a no-op twin elsewhere, so `init`
/// reads the same on every platform.
#[cfg(not(target_os = "linux"))]
fn follow_portal(_backend: &BackendHandle) {}

#[cfg(target_os = "linux")]
fn follow_portal(backend: &BackendHandle) {
    if theme::omarchy_theme_dir().is_some() {
        return; // Omarchy's theme decides; there is nothing to follow here.
    }
    let read = backend.rt.block_on(async {
        tokio::time::timeout(std::time::Duration::from_millis(500), portal::read()).await
    });
    match read {
        Ok(Ok(scheme)) => theme::set_system_scheme(scheme),
        Ok(Err(e)) => tracing::debug!(%e, "no portal colour scheme; staying on no preference"),
        Err(_) => tracing::debug!("portal did not answer in time; staying on no preference"),
    }
    let watch_backend = backend.clone();
    backend.spawn(async move {
        if let Err(e) = portal::watch(watch_backend).await {
            tracing::debug!(%e, "portal colour-scheme watch ended");
        }
    });
}

#[cfg(target_os = "linux")]
mod portal {
    use super::*;
    use zbus::zvariant::{OwnedValue, Value};

    const NAMESPACE: &str = "org.freedesktop.appearance";
    const KEY: &str = "color-scheme";

    async fn proxy(conn: &zbus::Connection) -> zbus::Result<zbus::Proxy<'static>> {
        zbus::Proxy::new(
            conn,
            "org.freedesktop.portal.Desktop",
            "/org/freedesktop/portal/desktop",
            "org.freedesktop.portal.Settings",
        )
        .await
    }

    /// The `u32` inside, however many variants deep: `ReadOne` answers one
    /// level, the older `Read` wraps it in a second.
    pub(super) fn scheme_of(value: &Value<'_>) -> Option<SystemScheme> {
        match value {
            Value::U32(v) => Some(SystemScheme::from_portal(*v)),
            Value::Value(inner) => scheme_of(inner),
            _ => None,
        }
    }

    pub(super) async fn read() -> anyhow::Result<SystemScheme> {
        let conn = zbus::Connection::session().await?;
        let proxy = proxy(&conn).await?;
        let value: OwnedValue = match proxy.call("ReadOne", &(NAMESPACE, KEY)).await {
            Ok(v) => v,
            Err(_) => proxy.call("Read", &(NAMESPACE, KEY)).await?,
        };
        scheme_of(&value).ok_or_else(|| anyhow::anyhow!("color-scheme is not a u32"))
    }

    pub(super) async fn watch(backend: BackendHandle) -> anyhow::Result<()> {
        use futures_util::StreamExt;
        let conn = zbus::Connection::session().await?;
        let proxy = proxy(&conn).await?;
        let mut signals = proxy.receive_signal("SettingChanged").await?;
        while let Some(msg) = signals.next().await {
            let Ok((namespace, key, value)) = msg.body().deserialize::<(String, String, OwnedValue)>() else {
                continue;
            };
            if namespace == NAMESPACE && key == KEY {
                if let Some(scheme) = scheme_of(&value) {
                    changed_async(&backend, scheme).await;
                }
            }
        }
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// Both shapes the portal answers in, and a value that is not one.
        #[test]
        fn the_scheme_is_read_through_either_wrapping() {
            assert_eq!(scheme_of(&Value::U32(2)), Some(SystemScheme::Light));
            assert_eq!(scheme_of(&Value::Value(Box::new(Value::U32(1)))), Some(SystemScheme::Dark));
            assert_eq!(
                scheme_of(&Value::Value(Box::new(Value::Value(Box::new(Value::U32(0)))))),
                Some(SystemScheme::NoPreference)
            );
            assert_eq!(scheme_of(&Value::Str("dark".into())), None);
        }
    }
}
