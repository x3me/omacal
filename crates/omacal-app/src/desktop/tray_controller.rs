//! Main-thread (`!Send`/`!Sync`) tray controller backed by `tray-icon = "0.29"`.
//!
//! On macOS, `TrayIcon` owns `MainThreadMarker` + `Retained<NSStatusItem>` and is
//! strictly main-thread only. Background Tokio tasks push `BackendEvent::TraySnapshot`
//! and `BackendEvent::SetTrayVisible` over `async_channel`, and `TrayController`
//! applies them on GPUI's foreground main thread. `TrayIconEvent` and `MenuEvent`
//! callbacks bridge clicks/selections back to GPUI via the same `async_channel`.

use gpui::{point, px, size, Bounds, Pixels, Size};
use tray_icon::menu::{IconMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::backend::tray::{
    action_for, menu_title, rows, swatch_rgba, title_to_set, Kind, TrayAction,
    JOIN_TRAY_ID, MENU, TRAY_ID, UNTITLED,
};
use crate::backend::tray_date::{self, RgbaIcon};
use crate::BackendEvent;

#[derive(Debug, Clone)]
pub struct TraySnapshotData {
    pub feed: crate::backend::upcoming::Feed,
    pub now_ms: i64,
    pub time_format: crate::backend::settings::TimeFormat,
    pub show_date: bool,
}

/// Main-thread owner of the system tray icon(s).
/// Intentionally `!Send`/`!Sync` on macOS (`TrayIcon` contains `Rc<RefCell<...>>`
/// and `MainThreadMarker`).
pub(crate) struct TrayController {
    primary: Option<TrayIcon>,
    join: Option<TrayIcon>,
    visible: bool,
}

fn to_tray_icon(icon: RgbaIcon) -> anyhow::Result<tray_icon::Icon> {
    Ok(tray_icon::Icon::from_rgba(
        icon.rgba,
        icon.width,
        icon.height,
    )?)
}

fn to_menu_icon(rgba: Vec<u8>, width: u32, height: u32) -> Option<tray_icon::menu::Icon> {
    tray_icon::menu::Icon::from_rgba(rgba, width, height).ok()
}

fn dispatch_tray_action(tx: &async_channel::Sender<BackendEvent>, action: TrayAction) {
    let ev = match action {
        TrayAction::Open => BackendEvent::AppOpened,
        TrayAction::QuickAdd => BackendEvent::QuickAddRequested,
        TrayAction::Preferences => BackendEvent::PreferencesRequested,
        TrayAction::OpenAt(ymd) => BackendEvent::OpenDate(ymd),
        TrayAction::OpenFile(path) => BackendEvent::OpenFile(path),
        TrayAction::Join(url) => {
            if let Err(e) = crate::backend::browser::open_external(&url) {
                tracing::warn!(%e, "could not open the meeting link from the tray");
            }
            return;
        }
        TrayAction::SyncNow => BackendEvent::SyncRequested,
        TrayAction::Quit => BackendEvent::QuitRequested,
    };
    let _ = tx.try_send(ev);
}

impl TrayController {
    /// Builds the tray icon(s) on the main thread and wires `TrayIconEvent` +
    /// `MenuEvent` handlers onto `events_tx`.
    pub(crate) fn build(
        events_tx: async_channel::Sender<BackendEvent>,
        initially_visible: bool,
    ) -> anyhow::Result<Self> {
        let icon = to_tray_icon(tray_date::mark())?;

        // Wire global event handlers before building so no early click is dropped.
        {
            let tx = events_tx.clone();
            TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
                if !cfg!(target_os = "macos") {
                    return;
                }
                if let TrayIconEvent::Click {
                    id,
                    button,
                    button_state,
                    rect,
                    ..
                } = event
                {
                    if id.as_ref() == JOIN_TRAY_ID {
                        if button == MouseButton::Left && button_state == MouseButtonState::Up {
                            let _ = tx.try_send(BackendEvent::JoinFromTray);
                        }
                        return;
                    }
                    if id.as_ref() == TRAY_ID {
                        match (button, button_state) {
                            // Toggle on MouseButtonState::Down to avoid macOS
                            // NonactivatingPanel blur-then-reopen race.
                            (MouseButton::Left, MouseButtonState::Down) => {
                                let _ = tx.try_send(BackendEvent::TrayLeftClick(rect));
                            }
                            (MouseButton::Right, MouseButtonState::Up) => {
                                let _ = tx.try_send(BackendEvent::TrayRightClick);
                            }
                            (MouseButton::Middle, MouseButtonState::Up) => {
                                let _ = tx.try_send(BackendEvent::TrayMiddleClick);
                            }
                            _ => {}
                        }
                    }
                }
            }));
        }

        {
            let tx = events_tx.clone();
            MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |event: MenuEvent| {
                if let Some(action) = action_for(event.id.as_ref()) {
                    dispatch_tray_action(&tx, action);
                } else {
                    tracing::warn!(id = %event.id.as_ref(), "unknown tray menu id");
                }
            })));
        }

        let menu = Self::build_default_menu()?;
        let mut builder = TrayIconBuilder::new()
            .with_id(TRAY_ID)
            .with_icon(icon)
            .with_menu_on_left_click(!cfg!(target_os = "macos"));
        if !cfg!(target_os = "macos") {
            builder = builder.with_menu(Box::new(menu));
        }
        let primary = builder.build()?;
        if !initially_visible {
            let _ = primary.set_visible(false);
        }

        let join = if cfg!(target_os = "macos") {
            let j = TrayIconBuilder::new()
                .with_id(JOIN_TRAY_ID)
                .with_title("Join")
                .with_tooltip("Join meeting")
                .with_menu_on_left_click(false)
                .build()?;
            let _ = j.set_visible(false);
            Some(j)
        } else {
            None
        };

        Ok(Self {
            primary: Some(primary),
            join,
            visible: initially_visible,
        })
    }

    /// Fallback empty controller when the host has no system tray available.
    pub(crate) fn unavailable() -> Self {
        Self {
            primary: None,
            join: None,
            visible: false,
        }
    }

    fn build_default_menu() -> anyhow::Result<Menu> {
        let menu = Menu::new();
        for (id, label) in MENU {
            let item = MenuItem::with_id(id, label, true, None);
            menu.append(&item)?;
        }
        Ok(menu)
    }

    pub(crate) fn set_visible(&mut self, on: bool) {
        self.visible = on;
        if !on {
            if let Some(join) = &self.join {
                let _ = join.set_visible(false);
            }
        }
        if let Some(primary) = &self.primary {
            if let Err(e) = primary.set_visible(on) {
                tracing::warn!(%e, on, "could not change tray icon visibility");
            }
        }
    }

    pub(crate) fn apply_snapshot(&mut self, snap: &TraySnapshotData) {
        let tz = jiff::tz::TimeZone::system();

        if let Some(join) = &self.join {
            let call = crate::backend::menubar::joinable(&snap.feed, snap.now_ms);
            let _ = join.set_visible(self.visible && call.is_some());
            let _ = join.set_tooltip(
                call.map(|e| format!("Join {}", e.title.as_deref().unwrap_or(UNTITLED))),
            );
        }

        let Some(primary) = &self.primary else {
            return;
        };

        if !cfg!(target_os = "macos") {
            let live = rows(&snap.feed, snap.now_ms, &tz, snap.time_format);
            let menu = Menu::new();
            {
                let mut added_live = false;
                for r in &live {
                    let res = match &r.kind {
                        Kind::Rule => menu.append(&PredefinedMenuItem::separator()),
                        Kind::Heading => {
                            menu.append(&MenuItem::with_id(&r.id, &r.label, false, None))
                        }
                        Kind::Item(color) => {
                            if let Some((rgba, w, h)) = color.as_deref().and_then(swatch_rgba) {
                                if let Some(dot) = to_menu_icon(rgba, w, h) {
                                    menu.append(&IconMenuItem::with_id(
                                        &r.id,
                                        &r.label,
                                        true,
                                        Some(dot),
                                        None,
                                    ))
                                } else {
                                    menu.append(&MenuItem::with_id(&r.id, &r.label, true, None))
                                }
                            } else {
                                menu.append(&MenuItem::with_id(&r.id, &r.label, true, None))
                            }
                        }
                    };
                    if res.is_ok() {
                        added_live = true;
                    }
                }
                if added_live {
                    let _ = menu.append(&PredefinedMenuItem::separator());
                }
                for (id, label) in MENU {
                    let _ = menu.append(&MenuItem::with_id(id, label, true, None));
                }
                primary.set_menu(Some(Box::new(menu)));
            }
        }

        let title = if cfg!(target_os = "macos") {
            menu_title(&snap.feed, snap.now_ms, &tz, snap.time_format)
        } else {
            None
        };
        let title = if cfg!(target_os = "macos") {
            match snap.feed.today.as_ref().filter(|today| today.show) {
                Some(today) => Some(match title {
                    Some(event) => format!("{}  {event}", today.label),
                    None => today.label.clone(),
                }),
                None => title,
            }
        } else {
            title
        };
        primary.set_title(title_to_set(title, cfg!(target_os = "macos")));

        let icon = if snap.show_date && !cfg!(target_os = "macos") {
            tray_date::icon_for(crate::today_of_month(snap.now_ms, &tz))
        } else {
            tray_date::mark()
        };
        if let Ok(tray_icon) = to_tray_icon(icon) {
            let _ = primary.set_icon(Some(tray_icon));
        }
    }

    /// Reads the macOS backing scale factor for the status item's window,
    /// matching the scale factor `tray-icon` used to produce `tray_icon::Rect`.
    pub(crate) fn status_item_scale_factor(&self) -> f32 {
        #[cfg(target_os = "macos")]
        {
            if let Some(primary) = &self.primary {
                if let Some(item) = primary.ns_status_item() {
                    if let Some(mtm) = objc2::MainThreadMarker::new() {
                        if let Some(button) = item.button(mtm) {
                            if let Some(window) = button.window() {
                                return window.backingScaleFactor() as f32;
                            }
                        }
                    }
                }
            }
        }
        1.0
    }
}

/// Picks the usable `visible_bounds` of the display containing the physical
/// tray icon `rect` (accounting for `scale_factor`), falling back to
/// `primary_visible` when no display matches.
pub(crate) fn select_display_visible_bounds(
    rect: tray_icon::Rect,
    scale_factor: f32,
    displays: impl IntoIterator<Item = (Bounds<Pixels>, Bounds<Pixels>)>,
    primary_visible: Option<Bounds<Pixels>>,
) -> Option<Bounds<Pixels>> {
    let scale = if scale_factor > 0.0 { scale_factor } else { 1.0 };
    let center = point(
        px((rect.position.x as f32 + rect.size.width as f32 * 0.5) / scale),
        px((rect.position.y as f32 + rect.size.height as f32 * 0.5) / scale),
    );
    displays
        .into_iter()
        .find(|(bounds, _visible)| bounds.contains(&center))
        .map(|(_, visible)| visible)
        .or(primary_visible)
}

/// Converts a physical `tray_icon::Rect` into logical GPUI `Bounds<Pixels>`
/// right-aligned below the tray icon and clamped within `visible_bounds`.
pub(crate) fn tray_rect_to_gpui_bounds(
    rect: tray_icon::Rect,
    scale_factor: f32,
    popup_size: Size<Pixels>,
    visible_bounds: Bounds<Pixels>,
) -> Bounds<Pixels> {
    let scale = if scale_factor > 0.0 { scale_factor } else { 1.0 };
    let tray_x = rect.position.x as f32 / scale;
    let tray_y = rect.position.y as f32 / scale;
    let tray_w = rect.size.width as f32 / scale;
    let tray_h = rect.size.height as f32 / scale;

    let desired_x = px(tray_x + tray_w) - popup_size.width;
    let desired_y = px(tray_y + tray_h);

    let min_x = visible_bounds.origin.x;
    let max_x = (visible_bounds.origin.x + visible_bounds.size.width - popup_size.width).max(min_x);
    let x = desired_x.clamp(min_x, max_x);

    let y = desired_y.max(visible_bounds.origin.y);
    let avail_h = (visible_bounds.origin.y + visible_bounds.size.height - y).max(px(200.0));
    let height = popup_size.height.min(avail_h);

    Bounds::new(point(x, y), size(popup_size.width, height))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tray_icon::dpi::{PhysicalPosition, PhysicalSize};

    #[test]
    fn converts_retina_tray_rect_and_clamps_within_visible_bounds() {
        // 2x Retina display, logical 1440x900, menu bar consumes top 25px.
        let visible = Bounds::new(point(px(0.), px(25.)), size(px(1440.), px(875.)));
        let rect = tray_icon::Rect {
            position: PhysicalPosition::new(2600.0, 0.0), // logical x = 1300
            size: PhysicalSize::new(80, 44),              // logical w = 40, h = 22
        };
        let popup = size(px(420.), px(600.));

        let bounds = tray_rect_to_gpui_bounds(rect, 2.0, popup, visible);
        // Right edge aligns with 1300 + 40 = 1340 => origin.x = 1340 - 420 = 920
        assert_eq!(bounds.origin.x, px(920.));
        // Below menu bar: 0 + 22 clamped to visible.origin.y = 25
        assert_eq!(bounds.origin.y, px(25.));
        assert_eq!(bounds.size.width, px(420.));
        assert_eq!(bounds.size.height, px(600.));
    }

    #[test]
    fn clamps_left_edge_and_height_on_small_displays() {
        let visible = Bounds::new(point(px(100.), px(25.)), size(px(500.), px(400.)));
        let rect = tray_icon::Rect {
            position: PhysicalPosition::new(120.0, 100.0),
            size: PhysicalSize::new(30, 22),
        };
        let popup = size(px(420.), px(600.));

        let bounds = tray_rect_to_gpui_bounds(rect, 1.0, popup, visible);
        assert_eq!(bounds.origin.x, px(100.));
        assert_eq!(bounds.origin.y, px(122.));
        // Available height = 425 - 122 = 303
        assert_eq!(bounds.size.height, px(303.));
    }

    #[test]
    fn select_display_visible_bounds_matches_secondary_monitor_and_falls_back() {
        let primary_bounds = Bounds::new(point(px(0.), px(0.)), size(px(1440.), px(900.)));
        let primary_visible = Bounds::new(point(px(0.), px(25.)), size(px(1440.), px(875.)));
        let secondary_bounds = Bounds::new(point(px(1440.), px(0.)), size(px(1920.), px(1080.)));
        let secondary_visible =
            Bounds::new(point(px(1440.), px(25.)), size(px(1920.), px(1055.)));
        let displays = [
            (primary_bounds, primary_visible),
            (secondary_bounds, secondary_visible),
        ];

        // Menu bar tray click on secondary 2x monitor at logical (1650, 11) -> physical (3300, 22).
        let secondary_rect = tray_icon::Rect {
            position: PhysicalPosition::new(3280.0, 0.0),
            size: PhysicalSize::new(40, 44),
        };
        assert_eq!(
            select_display_visible_bounds(
                secondary_rect,
                2.0,
                displays,
                Some(primary_visible),
            ),
            Some(secondary_visible)
        );

        // Off-screen coordinates fall back to primary display visible bounds.
        let offscreen_rect = tray_icon::Rect {
            position: PhysicalPosition::new(-500.0, -500.0),
            size: PhysicalSize::new(20, 20),
        };
        assert_eq!(
            select_display_visible_bounds(
                offscreen_rect,
                1.0,
                displays,
                Some(primary_visible),
            ),
            Some(primary_visible)
        );
    }
}
