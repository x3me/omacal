pub mod all_day_band;
pub mod big_year_ribbon;
pub mod event_block;
pub mod filmstrip;
pub mod header;
pub mod month_grid;
pub mod tasks_sidebar;
pub mod view_switcher;
pub mod week_grid;
pub mod year_grid;

pub use big_year_ribbon::BigYearRibbon;
pub use filmstrip::Filmstrip;
pub use header::{render_header, HeaderCallbacks, HeaderUiState};
pub use month_grid::MonthGrid;
pub use tasks_sidebar::{TaskVmSnapshot, TasksSidebar};
pub use view_switcher::ViewSwitcher;
pub use week_grid::WeekGrid;
pub use year_grid::YearGrid;

// GPUI maps momentum and cancelled touches to Moved. These grids already
// animate release, so native inertia must not restart a finished gesture.
fn grid_scroll_phase(phase: gpui::TouchPhase) -> Option<gpui::TouchPhase> {
    #[cfg(target_os = "macos")]
    if let Some(mtm) = objc2::MainThreadMarker::new() {
        use objc2_app_kit::{NSApplication, NSEventPhase, NSEventType};
        if let Some(event) = NSApplication::sharedApplication(mtm).currentEvent() {
            if event.r#type() == NSEventType::ScrollWheel {
                if !event.momentumPhase().is_empty() {
                    return None;
                }
                if event.phase().contains(NSEventPhase::Cancelled) {
                    return Some(gpui::TouchPhase::Ended);
                }
            }
        }
    }
    Some(phase)
}

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{div, px, relative, AnyElement, App, Bounds, Entity, Hsla, IntoElement, ParentElement, Pixels, Point, Styled};

pub type RightPressCell = Rc<Cell<Option<(i64, i64, Point<Pixels>)>>>;
use jiff::tz::TimeZone;

use crate::backend::combined::EventCopy;
use crate::backend::commands::UiEvent;
use crate::backend::settings::Setting;
use crate::ui::components::bounds_to_rect;
use crate::ui::logic::drag::Rect;
use crate::ui::logic::eventform::{
    blank_all_day_value_in, blank_value_at_in, blank_value_in, date_of_in, is_unsaved,
    time_of_in, value_from_detail_in, ColorSegment, Occurrence, PendingChange, Scope, SendUpdates,
};
use crate::ui::logic::format::{offerable_calendar_id, zoned_at};
use crate::ui::logic::keyboardnav::day_cursor;
use crate::ui::logic::views::View;
use crate::ui::state::{
    CalendarStore, FormRequest, OverlayLayer, PendingMoveConfirm, PopoverState,
    WeatherPopoverState,
};
use crate::ui::theme_gpui::parse_hex_rgba;

/// Renders the 2–3px bottom color strip for combined multi-calendar copies or
/// covered overlap segments (`CalendarColors.svelte`).
pub fn render_calendar_colors(
    colors: &[String],
    segments: &[ColorSegment],
    thickness_px: f32,
    fallback_rgba: gpui::Rgba,
) -> AnyElement {
    let items: Vec<ColorSegment> = if !segments.is_empty() {
        segments.to_vec()
    } else if colors.len() > 1 {
        let n = colors.len() as f32;
        colors
            .iter()
            .enumerate()
            .map(|(i, c)| ColorSegment {
                color: c.clone(),
                left: i as f32 / n,
                width: 1.0 / n,
            })
            .collect()
    } else {
        return div().into_any_element();
    };

    if items.len() <= 1 {
        return div().into_any_element();
    }

    div()
        .absolute()
        .bottom_0()
        .left_0()
        .right_0()
        .h(px(thickness_px))
        .overflow_hidden()
        .children(items.into_iter().map(|seg| {
            let col = parse_hex_rgba(&seg.color, fallback_rgba);
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(relative(seg.left))
                .w(relative(seg.width))
                .px(px(1.0))
                .child(div().size_full().rounded(px(1.0)).bg(Hsla::from(col)))
        }))
        .into_any_element()
}

pub fn rect_from_bounds_or(bounds: Bounds<Pixels>, fallback: Rect) -> Rect {
    if f32::from(bounds.size.width) > 0.0 || f32::from(bounds.size.height) > 0.0 {
        bounds_to_rect(bounds)
    } else {
        fallback
    }
}

/// Opens an event's detail popover (or jumps directly to `EventForm` when `then_edit`
/// is true and the calendar is writable), using the backend's `event_detail`.
#[allow(clippy::too_many_arguments)]
pub fn open_occurrence(
    store: &Entity<CalendarStore>,
    id: i64,
    start_ms: i64,
    end_ms: i64,
    anchor: Rect,
    copies: Vec<EventCopy>,
    then_edit: bool,
    cx: &mut App,
) {
    if id < 0 {
        return;
    }
    let backend = store.read(cx).backend.clone();
    let Some(backend) = backend else {
        return;
    };

    let store_weak = store.downgrade();
    cx.spawn(async move |cx| {
        let res = backend
            .run(move |state| async move { crate::events::event_detail(&state, id).await })
            .await;
        let _ = store_weak.update(cx, |s, cx| {
            match res {
                Ok(detail) => {
                    let detail = Arc::new(detail);
                    if then_edit && detail.can_edit {
                        if s.pending_queue.is_pending(detail.id, start_ms) {
                            return;
                        }
                        let tz = s.tz();
                        if let Ok(val) = value_from_detail_in(&detail, start_ms, end_ms, &tz) {
                            let initial = val.clone();
                            s.overlays.retain(|o| {
                                !matches!(
                                    o,
                                    OverlayLayer::EventPopover(_) | OverlayLayer::EventForm(_)
                                )
                            });
                            s.push_overlay(OverlayLayer::EventForm(FormRequest {
                                value: val,
                                initial,
                                editing: Some(Occurrence {
                                    detail,
                                    start_ms,
                                    end_ms,
                                }),
                            }));
                        }
                    } else {
                        s.overlays
                            .retain(|o| !matches!(o, OverlayLayer::EventPopover(_)));
                        s.push_overlay(OverlayLayer::EventPopover(PopoverState {
                            detail,
                            start_ms,
                            end_ms,
                            anchor,
                            copies,
                        }));
                    }
                    cx.notify();
                }
                Err(e) => {
                    s.error = Some(format!("Could not open event · {e}"));
                    cx.notify();
                }
            }
        });
    })
    .detach();
}

pub fn open_new_event_at(
    store: &Entity<CalendarStore>,
    start_ms: i64,
    end_ms: Option<i64>,
    cx: &mut App,
) {
    store.update(cx, |s, cx| {
        let cal_id = offerable_calendar_id(s.default_calendar_id, &s.calendars);
        let tz = s.tz();
        let val = blank_value_at_in(
            start_ms,
            cal_id,
            end_ms,
            i64::from(s.default_event_duration_minutes),
            &tz,
        );
        let initial = val.clone();
        s.overlays
            .retain(|o| !matches!(o, OverlayLayer::EventPopover(_)));
        s.push_overlay(OverlayLayer::EventForm(FormRequest {
            value: val,
            initial,
            editing: None,
        }));
        cx.notify();
    });
}

pub fn open_new_all_day_over(
    store: &Entity<CalendarStore>,
    first_day_ms: i64,
    last_day_ms: i64,
    cx: &mut App,
) {
    store.update(cx, |s, cx| {
        let cal_id = offerable_calendar_id(s.default_calendar_id, &s.calendars);
        let tz = s.tz();
        let val = blank_all_day_value_in(
            first_day_ms,
            last_day_ms,
            cal_id,
            i64::from(s.default_event_duration_minutes),
            &tz,
        );
        let initial = val.clone();
        s.overlays
            .retain(|o| !matches!(o, OverlayLayer::EventPopover(_)));
        s.push_overlay(OverlayLayer::EventForm(FormRequest {
            value: val,
            initial,
            editing: None,
        }));
        cx.notify();
    });
}

pub fn open_new_event_on_day(store: &Entity<CalendarStore>, day_start_ms: i64, cx: &mut App) {
    store.update(cx, |s, cx| {
        let cal_id = offerable_calendar_id(s.default_calendar_id, &s.calendars);
        let tz = s.tz();
        let val = blank_value_in(
            crate::now_ms(),
            cal_id,
            Some(day_start_ms),
            Some(i64::from(s.default_event_duration_minutes)),
            &tz,
        );
        let initial = val.clone();
        s.overlays
            .retain(|o| !matches!(o, OverlayLayer::EventPopover(_)));
        s.push_overlay(OverlayLayer::EventForm(FormRequest {
            value: val,
            initial,
            editing: None,
        }));
        cx.notify();
    });
}

pub fn handle_day_pick(store: &Entity<CalendarStore>, day_start_ms: i64, cx: &mut App) {
    store.update(cx, |s, cx| {
        s.pending_keyboard_day = None;
        s.pending_event_move = None;
        s.pending_keyboard_event = None;
        s.keyboard_cursor = day_cursor(day_start_ms);
        s.anchor_ms = day_start_ms;
        s.switch_view(View::Day);
        s.load_active_view(cx);
        s.set_setting(Setting::LastView(View::Day.into_default_view()), cx);
        cx.notify();
    });
}

pub fn open_weather_popover(
    store: &Entity<CalendarStore>,
    day_start_ms: i64,
    anchor: Rect,
    cx: &mut App,
) {
    store.update(cx, |s, cx| {
        s.overlays
            .retain(|o| !matches!(o, OverlayLayer::WeatherPopover(_)));
        s.push_overlay(OverlayLayer::WeatherPopover(WeatherPopoverState {
            day_start_ms,
            anchor,
        }));
        cx.notify();
    });
}

pub fn move_occurrence(
    store: &Entity<CalendarStore>,
    event: UiEvent,
    new_start_ms: i64,
    new_end_ms: i64,
    anchor: Rect,
    cx: &mut App,
) {
    if is_unsaved(&event) {
        return;
    }
    if new_start_ms == event.start_ms && new_end_ms == event.end_ms {
        return;
    }
    let backend = store.read(cx).backend.clone();
    let Some(backend) = backend else {
        return;
    };

    let hold_token = store.update(cx, |s, cx| {
        s.error = None;
        let tok = s.pending_queue.hold(PendingChange::Move {
            id: event.id,
            occurrence_start_ms: event.start_ms,
            scope: Scope::This,
            start_ms: new_start_ms,
            end_ms: new_end_ms,
        });
        cx.notify();
        tok
    });

    let store_weak = store.downgrade();
    let event_id = event.id;
    let occ_start = event.start_ms;
    let occ_end = event.end_ms;
    cx.spawn(async move |cx| {
        let res = backend
            .run(move |state| async move { crate::events::event_detail(&state, event_id).await })
            .await;
        let _ = store_weak.update(cx, |s, cx| {
            s.pending_queue.release(hold_token);
            match res {
                Ok(detail) => {
                    let guests = if detail.mails_guests {
                        detail.attendees.iter().filter(|a| !a.is_self).count()
                    } else {
                        0
                    };
                    if guests == 0 && !detail.is_recurring {
                        s.commit_move_event(
                            &detail,
                            occ_start,
                            occ_end,
                            new_start_ms,
                            new_end_ms,
                            Scope::All,
                            SendUpdates::None,
                            cx,
                        );
                    } else {
                        s.overlays
                            .retain(|o| !matches!(o, OverlayLayer::MoveConfirm(_)));
                        s.push_overlay(OverlayLayer::MoveConfirm(PendingMoveConfirm {
                            occurrence: Occurrence {
                                detail: Arc::new(detail),
                                start_ms: occ_start,
                                end_ms: occ_end,
                            },
                            start_ms: new_start_ms,
                            end_ms: new_end_ms,
                            anchor,
                        }));
                    }
                    cx.notify();
                }
                Err(e) => {
                    s.error = Some(e);
                    cx.notify();
                }
            }
        });
    })
    .detach();
}

pub fn update_form_draft_span(
    store: &Entity<CalendarStore>,
    start_ms: i64,
    end_ms: i64,
    cx: &mut App,
) {
    store.update(cx, |s, cx| {
        let tz = s.tz();
        if let Some(OverlayLayer::EventForm(req)) = s
            .overlays
            .iter_mut()
            .rev()
            .find(|o| matches!(o, OverlayLayer::EventForm(_)))
        {
            if !req.value.is_all_day {
                req.value.date = date_of_in(start_ms, &tz);
                req.value.end_date = date_of_in(end_ms, &tz);
                req.value.start = time_of_in(start_ms, &tz);
                req.value.end = time_of_in(end_ms, &tz);
                req.value.source_start_ms = Some(start_ms);
                req.value.source_end_ms = Some(end_ms);
                cx.notify();
            }
        }
    });
}

pub fn active_form_ghost(store: &CalendarStore) -> Option<crate::ui::logic::eventform::FormGhost> {
    let req = store.overlays.iter().rev().find_map(|o| match o {
        OverlayLayer::EventForm(r) => Some(r),
        _ => None,
    })?;
    let cal_color = crate::ui::logic::format::calendar_color(req.value.calendar_id, &store.calendars)
        .map(str::to_string);
    crate::ui::logic::eventform::preview_ghost_in(&req.value, cal_color, &store.tz())
}

pub fn local_day_start_ms(ms: i64, tz: &TimeZone) -> i64 {
    zoned_at(ms, tz)
        .date()
        .at(0, 0, 0, 0)
        .to_zoned(tz.clone())
        .map_or(ms, |z| z.timestamp().as_millisecond())
}
