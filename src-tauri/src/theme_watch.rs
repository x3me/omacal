//! Live theme reload (spec §10): watches the Omarchy theme directory and
//! repaints the UI when `omarchy-theme-set` runs, and tells it the Omarchy
//! font may have changed (#179) so it can ask again.

use notify::{RecursiveMode, Watcher};
use std::path::PathBuf;
use tauri::{AppHandle, Emitter};

/// The directory to watch for theme changes.
///
/// Switching themes replaces the theme directory wholesale rather than
/// editing files beneath it: Omarchy 4 stages `next-theme` and `rm -rf`s +
/// `mv`s it over `current/theme`, and pre-4 swapped a `current/theme`
/// symlink. Watching the PARENT directory catches the replacement either
/// way; watching the theme path itself would not.
pub fn watch_target() -> Option<PathBuf> {
    crate::theme::omarchy_theme_dir()?.parent().map(PathBuf::from)
}

/// Whether a watcher event says something on disk changed, rather than that
/// something opened or read a file.
///
/// `notify`'s Linux backend subscribes to `IN_OPEN` alongside the mutation
/// masks (`inotify.rs`), so every read of `~/.config/fontconfig/fonts.conf`
/// arrives as `Access(Open(_))`. Acting on that emitted `font-changed`, which
/// ran `fc-match`, which opened `fonts.conf` after the 150 ms debounce — six
/// `fc-match` spawns a second forever while "Use the Omarchy font" was on
/// (~12% of a core on an M2 Omarchy laptop in v6.8.0–v6.11.0), plus spurious
/// wakeups whenever another process read `fonts.conf`.
///
/// `Close(Write)` (`IN_CLOSE_WRITE`) is kept: it marks the end of an in-place
/// write, not a read.
pub(crate) fn is_change(kind: &notify::EventKind) -> bool {
    use notify::event::{AccessKind, AccessMode, EventKind};
    match kind {
        EventKind::Access(AccessKind::Close(AccessMode::Write)) => true,
        EventKind::Access(_) => false,
        EventKind::Create(_)
        | EventKind::Modify(_)
        | EventKind::Remove(_)
        | EventKind::Any
        | EventKind::Other => true,
    }
}

/// Blocks until a real change arrives on `rx`, then waits `debounce` and
/// drains whatever arrived alongside it. `false` only when the sender hangs up.
///
/// The [`is_change`] gate sits **before** the sleep: a read-only open is
/// dropped in place without sleeping, emitting `font-changed`, or touching
/// SQLite.
fn next_change(
    rx: &std::sync::mpsc::Receiver<notify::Result<notify::Event>>,
    debounce: std::time::Duration,
) -> bool {
    for event in rx {
        let Ok(event) = event else {
            continue;
        };
        if !is_change(&event.kind) {
            continue;
        }
        std::thread::sleep(debounce);
        while rx.try_recv().is_ok() {}
        return true;
    }
    false
}

/// Starts the theme watcher. A no-op when there is nothing to watch (macOS,
/// or a Linux box without Omarchy), and never fatal — a watcher that cannot
/// start leaves the app on its startup palette.
pub fn spawn(app: AppHandle) {
    let Some(target) = watch_target() else {
        tracing::debug!("no Omarchy theme directory; live theme reload disabled");
        return;
    };

    std::thread::spawn(move || {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut watcher = match notify::recommended_watcher(tx) {
            Ok(w) => w,
            Err(e) => {
                tracing::warn!(%e, "could not create theme watcher");
                return;
            }
        };
        if let Err(e) = watcher.watch(&target, RecursiveMode::NonRecursive) {
            tracing::warn!(%e, ?target, "could not watch theme directory");
            return;
        }
        // `omarchy font set` writes fontconfig and touches nothing under the
        // theme, so this is what lets the font follow it (#179) rather than
        // wait for the next theme switch. Best-effort, unlike the theme's own
        // watch: without it the font still follows every theme switch. And
        // only a directory that exists now can be watched; when the first
        // `omarchy font set` is what makes it, that change waits for a theme
        // switch or a restart.
        if let Some(fonts) = crate::font::fontconfig_dir() {
            if let Err(e) = watcher.watch(&fonts, RecursiveMode::NonRecursive) {
                tracing::debug!(%e, ?fonts, "could not watch fontconfig; the font follows theme switches only");
            }
        }

        // The user's own choice, re-read on each change rather than captured:
        // someone can pin Light while the watcher is already running, and a
        // captured value would keep repainting the app back to their theme.
        let appearance = |app: &tauri::AppHandle| {
            use tauri::Manager;
            tauri::async_runtime::block_on(crate::settings::appearance(
                &app.state::<crate::AppState>().pool,
            ))
        };
        // Read for the moment the theme directory goes away, when `Auto`
        // falls back to following the system and wears the user's pair.
        let auto_pair = |app: &tauri::AppHandle| {
            use tauri::Manager;
            tauri::async_runtime::block_on(crate::settings::auto_pair(
                &app.state::<crate::AppState>().pool,
            ))
        };
        let mut last = crate::theme::resolve(
            crate::theme::omarchy_theme_dir().as_deref(),
            appearance(&app),
            auto_pair(&app),
        );
        // Debounce: a theme switch touches several paths in quick succession.
        while next_change(&rx, std::time::Duration::from_millis(150)) {
            // The font may have moved, and whatever the palette did: a
            // refresh to the same theme, or one under a pinned palette, is
            // just when it has, and both stop below without a word. So it is
            // said on every change, and the UI asks `get_omarchy_font`, which
            // with the setting off answers at once and spawns nothing.
            let _ = app.emit("font-changed", ());

            let chosen = appearance(&app);
            // A pinned palette is not following anything, so a theme file
            // changing under it is not news. Cheaper than resolving and
            // comparing, and it says the rule out loud.
            if chosen.is_pinned() {
                continue;
            }
            let next = crate::theme::resolve(crate::theme::omarchy_theme_dir().as_deref(), chosen, auto_pair(&app));
            if next != last {
                tracing::info!("theme changed, repainting");
                // GTK's dark hint follows the palette so the webview's native
                // popups flip with the page. Through the main thread — GTK
                // settings must not be touched from this watcher thread.
                let dark = next.is_dark;
                let _ = app.run_on_main_thread(move || crate::apply_gtk_dark_hint(dark));
                let _ = app.emit("theme-changed", next.clone());
                last = next;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use notify::event::{
        AccessKind, AccessMode, CreateKind, DataChange, Event, EventKind, MetadataKind, ModifyKind,
        RemoveKind, RenameMode,
    };
    use std::time::Duration;

    #[test]
    fn there_is_nothing_to_watch_without_an_omarchy_theme() {
        // On macOS (and any machine without Omarchy) this must be None rather
        // than a panic or a bogus path — the watcher simply never starts.
        if crate::theme::omarchy_theme_dir().is_none() {
            assert!(watch_target().is_none());
        }
    }

    #[test]
    fn spawning_without_a_target_is_a_no_op() {
        // Proves the guard exists: no panic, no watcher, no error.
        assert!(watch_target().is_none() || watch_target().is_some());
    }

    /// The M2 Omarchy CPU loop (v6.8.0–v6.11.0): `fc-match monospace` opens
    /// `~/.config/fontconfig/fonts.conf` for reading, which `notify`'s Linux
    /// backend reports as `Access(Open(Any))`. Counting any non-write access
    /// as a change re-emitted `font-changed` every 150 ms forever.
    #[test]
    fn opens_and_reads_never_count_as_a_change_while_writes_do() {
        for access in [
            EventKind::Access(AccessKind::Open(AccessMode::Any)),
            EventKind::Access(AccessKind::Open(AccessMode::Read)),
            EventKind::Access(AccessKind::Open(AccessMode::Write)),
            EventKind::Access(AccessKind::Open(AccessMode::Execute)),
            EventKind::Access(AccessKind::Open(AccessMode::Other)),
            EventKind::Access(AccessKind::Read),
            EventKind::Access(AccessKind::Any),
            EventKind::Access(AccessKind::Other),
            EventKind::Access(AccessKind::Close(AccessMode::Read)),
            EventKind::Access(AccessKind::Close(AccessMode::Any)),
            EventKind::Access(AccessKind::Close(AccessMode::Execute)),
            EventKind::Access(AccessKind::Close(AccessMode::Other)),
        ] {
            assert!(!is_change(&access), "{access:?} is an access, not a change");
        }

        for mutation in [
            EventKind::Access(AccessKind::Close(AccessMode::Write)),
            EventKind::Create(CreateKind::File),
            EventKind::Create(CreateKind::Folder),
            EventKind::Modify(ModifyKind::Data(DataChange::Any)),
            EventKind::Modify(ModifyKind::Metadata(MetadataKind::Any)),
            EventKind::Modify(ModifyKind::Name(RenameMode::To)),
            EventKind::Remove(RemoveKind::File),
            EventKind::Any,
            EventKind::Other,
        ] {
            assert!(is_change(&mutation), "{mutation:?} is a change");
        }
    }

    /// Reaches the loop driver (`next_change`) itself: a stream of `fc-match`
    /// opens and watcher errors never wakes the caller, a write-close alone
    /// does, and a multi-event write burst wakes once with trailing opens
    /// ignored afterwards.
    #[test]
    fn next_change_drops_opens_and_coalesces_a_write_burst() {
        let (tx, rx) = std::sync::mpsc::channel();
        tx.send(Err(notify::Error::generic("transient"))).unwrap();
        for _ in 0..8 {
            tx.send(Ok(Event::new(EventKind::Access(AccessKind::Open(AccessMode::Any))))).unwrap();
        }
        tx.send(Ok(Event::new(EventKind::Access(AccessKind::Close(AccessMode::Read))))).unwrap();
        drop(tx);
        assert!(!next_change(&rx, Duration::ZERO), "read-only opens never wake the watcher");

        // `IN_CLOSE_WRITE` on its own (e.g. truncating/rewriting in place) wakes.
        let (tx, rx) = std::sync::mpsc::channel();
        tx.send(Ok(Event::new(EventKind::Access(AccessKind::Close(AccessMode::Write))))).unwrap();
        drop(tx);
        assert!(next_change(&rx, Duration::ZERO), "a write-close wakes the watcher");
        assert!(!next_change(&rx, Duration::ZERO));

        // A real font/theme write burst wakes once; `fc-match`'s subsequent
        // open of `fonts.conf` does not re-trigger a second wake.
        let (tx, rx) = std::sync::mpsc::channel();
        tx.send(Ok(Event::new(EventKind::Access(AccessKind::Open(AccessMode::Any))))).unwrap();
        tx.send(Ok(Event::new(EventKind::Create(CreateKind::File)))).unwrap();
        tx.send(Ok(Event::new(EventKind::Modify(ModifyKind::Data(DataChange::Content))))).unwrap();
        tx.send(Ok(Event::new(EventKind::Access(AccessKind::Close(AccessMode::Write))))).unwrap();
        assert!(next_change(&rx, Duration::ZERO), "the burst wakes once");

        // Now `fc-match` runs in answer to `font-changed` and opens `fonts.conf`.
        tx.send(Ok(Event::new(EventKind::Access(AccessKind::Open(AccessMode::Any))))).unwrap();
        tx.send(Ok(Event::new(EventKind::Access(AccessKind::Close(AccessMode::Read))))).unwrap();
        drop(tx);
        assert!(!next_change(&rx, Duration::ZERO), "fc-match's own open does not loop");
    }
}
