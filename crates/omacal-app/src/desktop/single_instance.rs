//! Unix domain socket single-instance guard & argument forwarding.
//!
//! Replaces `tauri-plugin-single-instance` without requiring D-Bus `--own-name`
//! permissions. On startup, a new process tries to connect to `instance.sock`;
//! if a live instance answers, the newcomer forwards its `argv` as one JSON
//! line, waits for the ack, and exits `0`. Otherwise it binds the socket inside
//! the Tokio runtime and translates incoming `argv` via `tray::instance_action`
//! into `BackendEvent`s.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use crate::backend::tray::{self, TrayAction};
use crate::{BackendEvent, BackendHandle};

const MAX_BYTES: usize = 64 * 1024;

#[derive(Debug, Serialize, Deserialize)]
struct InstanceMessage {
    argv: Vec<String>,
}

/// Socket path, matching `ipc.rs`'s directory convention:
/// `$XDG_RUNTIME_DIR/omacal/instance.sock` when absolute, else `<data_dir>/instance.sock`.
pub(crate) fn socket_path() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR") {
        let dir = Path::new(&dir);
        if dir.is_absolute() {
            return Some(dir.join("omacal").join("instance.sock"));
        }
    }
    Some(crate::cli::app_data_dir()?.join("instance.sock"))
}

/// Attempts to forward `argv` to an already-running instance on `path`.
/// Returns `true` if a live instance accepted the message and acknowledged it.
pub(crate) fn try_forward_to(path: &Path, argv: &[String]) -> bool {
    #[cfg(unix)]
    {
        use std::io::{BufRead, BufReader, Write};
        use std::os::unix::net::UnixStream;
        use std::time::Duration;

        let Ok(mut stream) = UnixStream::connect(path) else {
            return false;
        };
        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));

        let Ok(payload) = serde_json::to_string(&InstanceMessage {
            argv: argv.to_vec(),
        }) else {
            return false;
        };
        if stream.write_all(payload.as_bytes()).is_err()
            || stream.write_all(b"\n").is_err()
            || stream.flush().is_err()
        {
            return false;
        }
        let mut ack = String::new();
        let mut reader = BufReader::new(stream);
        reader.read_line(&mut ack).is_ok() && ack.trim() == "ok"
    }
    #[cfg(not(unix))]
    {
        let _ = (path, argv);
        false
    }
}

/// Synchronous startup check: forwards `argv` if a live instance owns `instance.sock`.
pub(crate) fn try_forward_to_running(argv: &[String]) -> bool {
    let Some(path) = socket_path() else {
        return false;
    };
    try_forward_to(&path, argv)
}

/// Maps a `TrayAction` from a second instance into a `BackendEvent` (or opens a
/// conference URL directly, preserving `tray.rs`'s rule).
pub(crate) fn dispatch_action(backend: &BackendHandle, action: TrayAction) {
    match action {
        TrayAction::Quit => backend.emit(BackendEvent::QuitRequested),
        TrayAction::SyncNow => crate::sync_loop::request_now(backend),
        TrayAction::OpenAt(ymd) => crate::tray::open_at(backend, &ymd),
        TrayAction::OpenFile(path) => crate::tray::open_file(backend, &path),
        TrayAction::Join(url) => {
            if let Err(e) = crate::browser::open_external(&url) {
                tracing::warn!(%e, "could not open the meeting link");
            }
        }
        TrayAction::Open => crate::tray::open_plain(backend),
        TrayAction::QuickAdd => crate::tray::quick_add(backend),
        TrayAction::Preferences => crate::tray::preferences(backend),
    }
}

/// Binds `instance.sock` on the Tokio runtime and dispatches incoming invocations.
#[cfg(unix)]
pub(crate) fn spawn_listener(backend: BackendHandle) {
    let Some(path) = socket_path() else {
        tracing::warn!("no single-instance socket path available");
        return;
    };
    spawn_listener_at(backend, path);
}

#[cfg(unix)]
fn spawn_listener_at(backend: BackendHandle, path: PathBuf) {
    let task_backend = backend.clone();
    backend.spawn(async move {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
        }
        let _ = std::fs::remove_file(&path);
        let listener = match tokio::net::UnixListener::bind(&path) {
            Ok(l) => l,
            Err(e) => {
                tracing::warn!(%e, path = %path.display(), "could not bind single-instance socket");
                return;
            }
        };
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
        }
        tracing::debug!(path = %path.display(), "single-instance socket up");

        loop {
            match listener.accept().await {
                Ok((stream, _)) => {
                    let backend = task_backend.clone();
                    tokio::spawn(async move {
                        if let Err(e) = handle_connection(backend, stream).await {
                            tracing::debug!(%e, "single-instance connection failed");
                        }
                    });
                }
                Err(e) => {
                    tracing::debug!(%e, "single-instance accept failed");
                }
            }
        }
    });
}

#[cfg(unix)]
async fn handle_connection(
    backend: BackendHandle,
    stream: tokio::net::UnixStream,
) -> std::io::Result<()> {
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

    let (read, mut write) = stream.into_split();
    let mut line = String::new();
    BufReader::new(read)
        .take(MAX_BYTES as u64)
        .read_line(&mut line)
        .await?;

    if let Ok(msg) = serde_json::from_str::<InstanceMessage>(&line) {
        let action = tray::instance_action(&msg.argv);
        dispatch_action(&backend, action);
    }

    write.write_all(b"ok\n").await?;
    write.flush().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn forwards_argv_to_running_instance_and_maps_to_backend_event() {
        let dir = tempfile::tempdir().unwrap();
        let sock = dir.path().join("instance.sock");

        let pool = omacal_store::connect_memory().await.unwrap();
        let (backend, rx) = BackendHandle::for_test(pool, tokio::runtime::Handle::current());

        spawn_listener_at(backend, sock.clone());
        // Wait briefly for the listener task to bind.
        for _ in 0..50 {
            if sock.exists() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert!(sock.exists(), "listener bound socket");

        let sock_for_client = sock.clone();
        let forwarded = tokio::task::spawn_blocking(move || {
            try_forward_to(&sock_for_client, &["omacal".into(), "2026-09-01".into()])
        })
        .await
        .unwrap();
        assert!(forwarded, "client received ok ack");

        let event = tokio::time::timeout(std::time::Duration::from_secs(2), rx.recv())
            .await
            .expect("event arrived")
            .expect("channel open");
        assert!(matches!(event, BackendEvent::OpenDate(d) if d == "2026-09-01"));
    }

    #[test]
    fn stale_socket_is_ignored_so_startup_proceeds() {
        let dir = tempfile::tempdir().unwrap();
        let sock = dir.path().join("stale.sock");
        assert!(!try_forward_to(&sock, &["omacal".into()]));
    }
}
