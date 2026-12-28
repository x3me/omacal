//! The menu bar's graphical popup. Data stays in the existing calendar feed;
//! this window owns no calendar store, authentication, or sync loop.

use crate::{BackendEvent, BackendHandle};

pub(crate) async fn menubar_feed(state: &crate::AppState) -> Result<crate::upcoming::Feed, String> {
    crate::upcoming::current(&state.pool, crate::now_ms())
        .await
        .map_err(|e| crate::errors::user_facing(&e))
}

pub(crate) fn joinable(feed: &crate::upcoming::Feed, now: i64) -> Option<&crate::upcoming::FeedEvent> {
    let early = i64::from(feed.panel.as_ref().map(|p| p.join_minutes).unwrap_or(5)) * 60_000;
    feed.events
        .iter()
        .filter(|e| {
            !e.all_day
                && e.start_ms <= now + early
                && e.end_ms > now
                && e.conference
                    .as_deref()
                    .is_some_and(|url| url.starts_with("https://") || url.starts_with("http://"))
        })
        .min_by_key(|e| {
            (
                e.start_ms <= now,
                if e.start_ms > now {
                    i128::from(e.start_ms)
                } else {
                    -i128::from(e.start_ms)
                },
            )
        })
}

pub(crate) async fn menubar_action(
    backend: &BackendHandle,
    action: String,
) -> Result<(), String> {
    match action.as_str() {
        "close" => {}
        "open" => crate::tray::open_plain(backend),
        "preferences" => crate::tray::preferences(backend),
        "quick-add" => crate::tray::quick_add(backend),
        "sync" => {
            crate::sync_loop::request_now(backend);
            return Ok(());
        }
        "quit" => backend.emit(BackendEvent::QuitRequested),
        "join" => {
            let now = crate::now_ms();
            let feed = crate::upcoming::current(&backend.state.pool, now)
                .await
                .map_err(|e| e.to_string())?;
            let event = joinable(&feed, now).ok_or("No meeting is ready to join.")?;
            crate::browser::open_external(event.conference.as_deref().unwrap())
                .map_err(|e| e.to_string())?;
        }
        date => match crate::tray::action_for(&format!("at:{date}")) {
            Some(crate::tray::TrayAction::OpenAt(date)) => crate::tray::open_at(backend, &date),
            _ => return Err("Unknown menu bar action.".into()),
        },
    }
    Ok(())
}
