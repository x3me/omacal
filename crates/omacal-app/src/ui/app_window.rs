use std::cell::{Cell, RefCell};
use std::io::Write;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use gpui::prelude::FluentBuilder;
use gpui::{
    canvas, deferred, div, px, App, AppContext, Bounds, Context, Decorations, Entity,
    ExternalPaths, FocusHandle, Focusable, FontWeight, Hsla, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, MouseMoveEvent, MouseUpEvent, ParentElement, PinchEvent, Pixels,
    Point, Render, ScrollDelta, ScrollEvent, SharedString, StatefulInteractiveElement, Styled,
    Subscription, Window, WindowControlArea,
};
use jiff::ToSpan;

use crate::backend::settings::{decorated, on_hyprland, Setting, WindowFrame};
use crate::ui::components::{is_text_input_focused, PriorityMarks};
use crate::ui::logic::daylayout::{
    hour_px_after_pinch, hour_px_after_wheel, hour_px_stepped, HOUR_PX_DEFAULT,
};
use crate::ui::logic::drag::{snap_ms_in, Rect, SNAP_MS};
use crate::ui::logic::eventform::{blank_value_in, is_unsaved, pasted_value, Occurrence};
use crate::ui::logic::filmstrip::{all_days_from_month, all_days_from_week, ListDay};
use crate::ui::logic::format::{
    apply_group_refusal, format_clock_in, group_index_for_digit_char, is_ics, live_ids,
    offerable_calendar_id, zoned_at,
};
use crate::ui::logic::keyboardnav::{
    day_cursor, event_at_cursor, match_shortcut, move_day, move_event, ShortcutId,
};
use crate::ui::logic::palette::PaletteAction;
use crate::ui::logic::views::View;
use crate::ui::logic::weekwindow::{
    filter_weekends_in, skip_weekend_start_in, slice_week, step_day_in, step_days_in,
    visible_index,
};
use crate::ui::overlays::command_palette::PaletteDispatchFn;
use crate::ui::overlays::{
    keystroke_code_guess, render_login_prompt, render_toasts, schedule_toast_timers, OverlayHost,
    ToastUiState,
};
use crate::ui::state::{
    CalendarStore, FormRequest, OverlayLayer, PendingDeleteConfirm, SettingsTab, YEAR_MAX,
    YEAR_MIN,
};
use crate::ui::theme_gpui::{parse_hex_rgba, with_alpha};
use crate::ui::views::{
    open_occurrence, render_header, BigYearRibbon, Filmstrip, HeaderCallbacks, HeaderUiState,
    MonthGrid, TaskVmSnapshot, TasksSidebar, WeekGrid, YearGrid,
};
use crate::{sync_loop, system_theme, update, BackendEvent};

pub fn should_show_linux_csd_fallback(
    is_macos: bool,
    frame: WindowFrame,
    hyprland: bool,
    decorations: Decorations,
) -> bool {
    if is_macos {
        return false;
    }
    decorated(frame, hyprland) && matches!(decorations, Decorations::Client { .. })
}

#[derive(Clone)]
struct ActiveTaskCarry {
    task: TaskVmSnapshot,
    position: Point<Pixels>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TaskLanding {
    pub day_start_ms: i64,
    pub due_ms: i64,
    pub all_day: bool,
}

pub struct OmacalApp {
    pub store: Entity<CalendarStore>,
    pub week_grid: Entity<WeekGrid>,
    pub month_grid: Entity<MonthGrid>,
    pub year_grid: Entity<YearGrid>,
    pub big_year_ribbon: Entity<BigYearRibbon>,
    pub filmstrip: Entity<Filmstrip>,
    pub tasks_sidebar: Entity<TasksSidebar>,
    overlay_host: OverlayHost,
    active_view_bounds: Rc<Cell<Bounds<Pixels>>>,
    active_task_carry: Option<ActiveTaskCarry>,
    header_ui: HeaderUiState,
    toast_ui: ToastUiState,
    focus_handle: FocusHandle,
    last_rem_scale: u32,
    bench_epoch: Option<Instant>,
    bench_printed: bool,
    bench_paint_slot: Option<Rc<Cell<(u64, View, Instant)>>>,
    bench_interaction: Option<Rc<RefCell<InteractionBenchState>>>,
    pinch_start_hour_px: Option<f64>,
    pinch_start_fit_px: Option<Option<f64>>,
    _subscriptions: Vec<Subscription>,
}

fn keyboard_days_for(s: &CalendarStore) -> Vec<ListDay> {
    let tz = s.tz();
    match s.view {
        View::Day | View::Week => {
            let Some(week) = s.effective_week() else {
                return Vec::new();
            };
            let is_day = s.view == View::Day;
            let filtered = if s.hide_weekends && !is_day {
                filter_weekends_in(&week, &tz)
            } else {
                week.clone()
            };
            let req_start = if is_day {
                s.anchor_ms
            } else {
                s.panned_week_start_ms()
            };
            let eff_start = if s.hide_weekends && !is_day {
                skip_weekend_start_in(&week.days, req_start, &tz)
            } else {
                req_start
            };
            let vis = visible_index(&filtered.days, eff_start).unwrap_or(0);
            let vis_count = if is_day {
                1usize
            } else if !s.hide_weekends {
                if s.week_starts_today {
                    usize::from(s.week_view_days)
                } else {
                    7
                }
            } else {
                let raw_vis = visible_index(&week.days, eff_start).unwrap_or(0);
                let raw_cnt = if s.week_starts_today {
                    usize::from(s.week_view_days)
                } else {
                    7
                };
                week.days
                    .iter()
                    .skip(raw_vis)
                    .take(raw_cnt)
                    .filter(|d| {
                        !matches!(
                            zoned_at(d.start_ms, &tz).weekday(),
                            jiff::civil::Weekday::Saturday | jiff::civil::Weekday::Sunday
                        )
                    })
                    .count()
            };
            let sliced = slice_week(&filtered, vis, vis_count, usize::MAX);
            all_days_from_week(&sliced)
        }
        View::Month => s
            .effective_visible_month()
            .map(|m| all_days_from_month(&m))
            .unwrap_or_default(),
        View::Year | View::BigYear => Vec::new(),
    }
}

fn reconcile_keyboard_cursor(s: &mut CalendarStore) {
    if !s.view.is_listable() {
        return;
    }
    let days = keyboard_days_for(s);
    if days.is_empty() {
        return;
    }
    if let Some(pending_day) = s.pending_keyboard_day {
        if !days.iter().any(|d| d.start_ms == pending_day) {
            return;
        }
        let event_dir = s.pending_event_move;
        let exact = s.pending_keyboard_event;
        s.pending_keyboard_day = None;
        s.pending_event_move = None;
        s.pending_keyboard_event = None;
        if let Some((id, start_ms)) = exact {
            s.keyboard_cursor = crate::ui::logic::keyboardnav::KeyboardCursor {
                day_start_ms: pending_day,
                event_id: Some(id),
                event_start_ms: Some(start_ms),
            };
        } else if let Some(dir) = event_dir {
            let moved = move_event(&days, day_cursor(pending_day), dir, Some(crate::now_ms()));
            s.keyboard_cursor = moved.cursor;
        } else {
            s.keyboard_cursor = day_cursor(pending_day);
        }
        return;
    }
    if !days.iter().any(|d| d.start_ms == s.keyboard_cursor.day_start_ms) {
        let fallback = days
            .iter()
            .find(|d| d.start_ms == s.anchor_ms)
            .or_else(|| days.first())
            .map(|d| d.start_ms)
            .unwrap_or(s.anchor_ms);
        s.keyboard_cursor = day_cursor(fallback);
    }
}

impl OmacalApp {
    pub fn new(
        store: Entity<CalendarStore>,
        bench_epoch: Option<Instant>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let initial_scale = store.read(cx).tokens.scale.scale_percent;
        if initial_scale != 100 {
            window.set_rem_size(store.read(cx).tokens.scale.rem_size());
        }

        let backend = store.read(cx).backend.clone();
        if cfg!(target_os = "macos") {
            if let Some(ref b) = backend {
                let scheme = system_theme::from_window_appearance(window.appearance());
                system_theme::changed(b, scheme);
            }
        }

        let state_for_close = backend.as_ref().map(|b| b.state.clone());
        window.on_window_should_close(cx, move |_window, cx| {
            let quit = state_for_close
                .as_ref()
                .is_some_and(|s| s.quit_on_close.load(std::sync::atomic::Ordering::Relaxed));
            if quit {
                cx.quit();
            }
            true
        });

        let store_sub = cx.observe(&store, |this, store, cx| {
            store.update(cx, |s, _| reconcile_keyboard_cursor(s));
            schedule_toast_timers(&store, &mut this.toast_ui, cx);
            cx.notify();
        });

        let focus_store = store.clone();
        let focus_backend = backend.clone();
        let activation_sub = cx.observe_window_activation(window, move |_this, window, cx| {
            let active = window.is_window_active();
            focus_store.update(cx, |s, cx| {
                s.set_window_active(active);
                if active {
                    s.snap_today_if_midnight(crate::now_ms());
                }
                cx.notify();
            });
            if active {
                if let Some(ref b) = focus_backend {
                    sync_loop::request_now(b);
                    update::check_on_focus(b);
                }
                focus_store.update(cx, |s, cx| {
                    s.refresh_palette(cx);
                });
            }
        });

        let appearance_backend = backend;
        let appearance_sub = cx.observe_window_appearance(window, move |_this, window, _cx| {
            if cfg!(target_os = "macos") {
                if let Some(ref b) = appearance_backend {
                    let scheme = system_theme::from_window_appearance(window.appearance());
                    system_theme::changed(b, scheme);
                }
            }
        });

        let focus_handle = cx.focus_handle();
        focus_handle.focus(window, cx);

        let week_grid = cx.new(|cx| WeekGrid::new(store.clone(), cx));
        let month_grid = cx.new(|cx| MonthGrid::new(store.clone(), cx));
        let year_grid = cx.new(|cx| YearGrid::new(store.clone(), cx));
        let big_year_ribbon = cx.new(|cx| BigYearRibbon::new(store.clone(), cx));
        let filmstrip = cx.new(|cx| Filmstrip::new(store.clone(), cx));

        let (bench_interaction, bench_paint_slot) =
            if std::env::var_os("OMACAL_BENCH_INTERACTION").is_some() {
                let app_slot = Rc::new(Cell::new((0u64, View::Week, Instant::now())));
                let wk_slot = Rc::new(Cell::new((0u64, Instant::now())));
                week_grid.update(cx, |g, _| g.set_bench_paint_slot(wk_slot.clone()));
                (
                    Some(Rc::new(RefCell::new(InteractionBenchState::new(
                        app_slot.clone(),
                        wk_slot,
                    )))),
                    Some(app_slot),
                )
            } else {
                (None, None)
            };
        let weak_for_sidebar = cx.weak_entity();
        let tasks_sidebar = cx.new(|cx| {
            TasksSidebar::new(store.clone(), cx)
                .on_close({
                    let weak = weak_for_sidebar.clone();
                    move |_w, cx| {
                        let _ = weak.update(cx, |app, cx| {
                            app.store.update(cx, |s, cx| {
                                s.tasks_open = false;
                                cx.notify();
                            });
                        });
                    }
                })
                .on_carry_start({
                    let weak = weak_for_sidebar;
                    move |task, pos, _w, cx| {
                        let _ = weak.update(cx, |app, cx| {
                            app.active_task_carry = Some(ActiveTaskCarry {
                                task,
                                position: pos,
                            });
                            cx.notify();
                        });
                    }
                })
        });

        Self {
            store,
            week_grid,
            month_grid,
            year_grid,
            big_year_ribbon,
            filmstrip,
            tasks_sidebar,
            overlay_host: OverlayHost::default(),
            active_view_bounds: Rc::new(Cell::new(Bounds::default())),
            active_task_carry: None,
            header_ui: HeaderUiState::default(),
            toast_ui: ToastUiState::default(),
            focus_handle,
            last_rem_scale: initial_scale,
            bench_epoch,
            bench_printed: false,
            bench_paint_slot,
            bench_interaction,
            pinch_start_hour_px: None,
            pinch_start_fit_px: None,
            _subscriptions: vec![store_sub, activation_sub, appearance_sub],
        }
    }

    pub fn apply_event(&mut self, event: &BackendEvent, cx: &mut Context<Self>) {
        let is_opened = matches!(event, BackendEvent::AppOpened);
        self.store.update(cx, |s, cx| {
            s.apply_backend_event(event, cx);
        });
        if is_opened {
            self.week_grid.update(cx, |g, cx| g.fit_again(cx));
        }
    }

    pub fn switch_view(&mut self, next: View, cx: &mut Context<Self>) {
        self.store.update(cx, |s, cx| {
            s.switch_view(next);
            s.load_active_view(cx);
            s.set_setting(Setting::LastView(next.into_default_view()), cx);
            cx.notify();
        });
    }

    pub fn step_period(&mut self, dir: i8, cx: &mut Context<Self>) {
        self.store.update(cx, |s, cx| {
            s.keyboard_active = false;
            s.pending_keyboard_day = None;
            s.pending_event_move = None;
            s.pending_keyboard_event = None;
            let tz = s.tz();
            match s.view {
                View::Day => {
                    s.anchor_ms = step_days_in(s.anchor_ms, i64::from(dir), s.hide_weekends, &tz);
                }
                View::Week => {
                    if s.week_starts_today {
                        let span = i64::from(s.week_view_days) * i64::from(dir);
                        s.anchor_ms = step_days_in(s.anchor_ms, span, s.hide_weekends, &tz);
                    } else {
                        let z = zoned_at(s.anchor_ms, &tz);
                        if let Ok(next_d) = z.date().checked_add((7 * i64::from(dir)).days()) {
                            if let Ok(next_z) = next_d.at(0, 0, 0, 0).to_zoned(tz.clone()) {
                                s.anchor_ms = next_z.timestamp().as_millisecond();
                            }
                        }
                    }
                }
                View::Month => {
                    s.month_top_ms = None;
                    let z = zoned_at(s.anchor_ms, &tz);
                    let total = i32::from(z.year()) * 12 + (i32::from(z.month()) - 1) + i32::from(dir);
                    let ny = total.div_euclid(12) as i16;
                    let nm = (total.rem_euclid(12) + 1) as i8;
                    if let Ok(first) = jiff::civil::Date::new(ny, nm, 1) {
                        let nd = z.day().min(first.days_in_month());
                        if let Ok(d) = jiff::civil::Date::new(ny, nm, nd) {
                            if let Ok(nz) = d.at(0, 0, 0, 0).to_zoned(tz.clone()) {
                                s.anchor_ms = nz.timestamp().as_millisecond();
                            }
                        }
                    }
                }
                View::Year => {
                    s.year_num = (s.year_num + i32::from(dir)).clamp(YEAR_MIN, YEAR_MAX);
                }
                View::BigYear => {
                    s.big_year_num = (s.big_year_num + i32::from(dir)).clamp(YEAR_MIN, YEAR_MAX);
                }
            }
            s.load_active_view(cx);
            cx.notify();
        });
    }

    pub fn go_today(&mut self, cx: &mut Context<Self>) {
        self.store.update(cx, |s, cx| {
            s.keyboard_active = false;
            s.pending_keyboard_day = None;
            s.pending_event_move = None;
            s.pending_keyboard_event = None;
            s.go_today(crate::now_ms());
            s.keyboard_cursor = day_cursor(s.anchor_ms);
            s.load_active_view(cx);
            cx.notify();
        });
    }

    pub fn toggle_list_mode(&mut self, cx: &mut Context<Self>) {
        self.store.update(cx, |s, cx| {
            if s.toggle_filmstrip() {
                let on = s.filmstrip_mode;
                s.set_setting(Setting::ListMode(on), cx);
                cx.notify();
            }
        });
    }

    pub fn toggle_tasks(&mut self, cx: &mut Context<Self>) {
        self.store.update(cx, |s, cx| {
            s.tasks_open = !s.tasks_open;
            s.overlays
                .retain(|o| !matches!(o, OverlayLayer::HamburgerMenu));
            cx.notify();
        });
    }

    pub fn open_quick_add(&mut self, cx: &mut Context<Self>) {
        self.store.update(cx, |s, cx| {
            let now_ms = crate::now_ms();
            s.overlays
                .retain(|o| !matches!(o, OverlayLayer::QuickEventModal { .. }));
            s.push_overlay(OverlayLayer::QuickEventModal {
                now_ms,
                anchor_day_ms: s.anchor_ms,
            });
            cx.notify();
        });
    }

    pub fn open_search(&mut self, cx: &mut Context<Self>) {
        self.store.update(cx, |s, cx| {
            s.overlays
                .retain(|o| !matches!(o, OverlayLayer::SearchOverlay));
            s.push_overlay(OverlayLayer::SearchOverlay);
            cx.notify();
        });
    }

    pub fn open_settings(&mut self, tab: SettingsTab, cx: &mut Context<Self>) {
        self.store.update(cx, |s, cx| {
            s.overlays.retain(|o| {
                !matches!(
                    o,
                    OverlayLayer::HamburgerMenu | OverlayLayer::SettingsModal(_)
                )
            });
            s.push_overlay(OverlayLayer::SettingsModal(tab));
            cx.notify();
        });
    }

    pub fn open_new_event(&mut self, cx: &mut Context<Self>) {
        self.store.update(cx, |s, cx| {
            let cal_id = offerable_calendar_id(s.default_calendar_id, &s.calendars);
            let tz = s.tz();
            let val = blank_value_in(
                crate::now_ms(),
                cal_id,
                Some(s.anchor_ms),
                Some(i64::from(s.default_event_duration_minutes)),
                &tz,
            );
            let initial = val.clone();
            s.overlays
                .retain(|o| !matches!(o, OverlayLayer::EventForm(_)));
            s.push_overlay(OverlayLayer::EventForm(FormRequest {
                value: val,
                initial,
                editing: None,
            }));
            cx.notify();
        });
    }

    pub fn paste_copied(&mut self, cx: &mut Context<Self>) {
        self.store.update(cx, |s, cx| {
            let Some(copied) = s.copied_event.clone() else {
                return;
            };
            let cal_id = offerable_calendar_id(
                copied.calendar_id.or(s.default_calendar_id),
                &s.calendars,
            );
            let tz = s.tz();
            let blank = blank_value_in(
                crate::now_ms(),
                cal_id,
                Some(s.anchor_ms),
                Some(i64::from(s.default_event_duration_minutes)),
                &tz,
            );
            let val = pasted_value(&copied, &blank);
            let initial = val.clone();
            s.push_overlay(OverlayLayer::EventForm(FormRequest {
                value: val,
                initial,
                editing: None,
            }));
            cx.notify();
        });
    }

    pub fn apply_group(&mut self, idx: usize, cx: &mut Context<Self>) {
        self.store.update(cx, |s, cx| {
            let Some(group) = s.calendar_groups.get(idx).cloned() else {
                return;
            };
            if let Some(msg) = apply_group_refusal(&group, &s.calendars) {
                s.error = Some(msg.into());
                cx.notify();
                return;
            }
            let ids = live_ids(&group, &s.calendars);
            s.set_calendars_shown(ids, cx);
        });
    }

    fn apply_zoom_step(&mut self, dir: Option<i8>, cx: &mut Context<Self>) {
        let (is_grid, visible_hours, cur_px) = {
            let s = self.store.read(cx);
            (
                matches!(s.view, View::Day | View::Week) && !s.filmstrip_mode,
                s.visible_hours,
                s.hour_px,
            )
        };
        if !is_grid {
            return;
        }
        if visible_hours.fit {
            let drawn_px = self.week_grid.read(cx).current_drawn_px(visible_hours, cur_px);
            match dir {
                None => self.week_grid.update(cx, |g, cx| g.fit_again(cx)),
                Some(d) => self.week_grid.update(cx, |g, cx| g.zoom_fitted(d, drawn_px, cx)),
            }
            return;
        }
        self.store.update(cx, |s, cx| {
            let next = match dir {
                None => HOUR_PX_DEFAULT,
                Some(d) => hour_px_stepped(s.hour_px, d),
            };
            s.hour_px = next;
            s.set_setting(Setting::HourHeight(next.round() as i64), cx);
            cx.notify();
        });
    }

    fn navigate_selected_day(&mut self, dir: i8, cx: &mut Context<Self>) {
        self.store.update(cx, |s, cx| {
            if !s.view.is_listable() {
                return;
            }
            s.keyboard_active = true;
            let days = keyboard_days_for(s);
            let moved = move_day(&days, s.keyboard_cursor, dir);
            if moved.overflow.is_some() {
                let skip = s.hide_weekends && s.view != View::Month;
                let next_day = step_day_in(s.keyboard_cursor.day_start_ms, dir, skip, &s.tz());
                s.pending_keyboard_day = Some(next_day);
                s.pending_event_move = None;
                s.pending_keyboard_event = None;
                s.keyboard_cursor = day_cursor(next_day);
                s.anchor_ms = next_day;
                s.load_active_view(cx);
            } else {
                s.pending_keyboard_day = None;
                s.pending_event_move = None;
                s.pending_keyboard_event = None;
                s.keyboard_cursor = moved.cursor;
            }
            cx.notify();
        });
    }

    fn navigate_selected_event(&mut self, dir: i8, cx: &mut Context<Self>) {
        self.store.update(cx, |s, cx| {
            if !s.view.is_listable() {
                return;
            }
            s.keyboard_active = true;
            let days = keyboard_days_for(s);
            let moved = move_event(&days, s.keyboard_cursor, dir, Some(crate::now_ms()));
            if moved.overflow.is_some() {
                let skip = s.hide_weekends && s.view != View::Month;
                let edge_ms = if dir > 0 {
                    days.last().map(|d| d.start_ms)
                } else {
                    days.first().map(|d| d.start_ms)
                }
                .unwrap_or(s.keyboard_cursor.day_start_ms);
                let next_day = step_day_in(edge_ms, dir, skip, &s.tz());
                s.pending_keyboard_day = Some(next_day);
                s.pending_event_move = Some(dir);
                s.pending_keyboard_event = None;
                s.keyboard_cursor = day_cursor(next_day);
                s.anchor_ms = next_day;
                s.load_active_view(cx);
            } else {
                s.pending_keyboard_day = None;
                s.pending_event_move = None;
                s.keyboard_cursor = moved.cursor;
            }
            cx.notify();
        });
    }

    fn open_selected_event(&mut self, window: &Window, cx: &mut Context<Self>) {
        let selected = {
            let s = self.store.read(cx);
            if !s.keyboard_active || !s.view.is_listable() {
                None
            } else {
                let days = keyboard_days_for(s);
                event_at_cursor(&days, s.keyboard_cursor)
            }
        };
        let Some(ev) = selected else {
            return;
        };
        let vp = window.viewport_size();
        let anchor = Rect {
            top: f32::from(vp.height) as f64 * 0.35,
            left: f32::from(vp.width) as f64 * 0.45,
            width: 140.0,
            height: 28.0,
        };
        open_occurrence(
            &self.store,
            ev.id,
            ev.start_ms,
            ev.end_ms,
            anchor,
            ev.copies,
            false,
            cx,
        );
    }

    fn delete_selected_event(&mut self, window: &Window, cx: &mut Context<Self>) {
        let (selected, backend) = {
            let s = self.store.read(cx);
            let ev = if !s.keyboard_active || !s.view.is_listable() {
                None
            } else {
                let days = keyboard_days_for(s);
                event_at_cursor(&days, s.keyboard_cursor)
            };
            (ev, s.backend.clone())
        };
        let Some(ev) = selected else {
            return;
        };
        if is_unsaved(&ev) {
            return;
        }
        let Some(backend) = backend else {
            return;
        };
        let vp = window.viewport_size();
        let anchor = Rect {
            top: f32::from(vp.height) as f64 * 0.35,
            left: f32::from(vp.width) as f64 * 0.45,
            width: 140.0,
            height: 28.0,
        };
        let ev_id = ev.id;
        let occ_start = ev.start_ms;
        let occ_end = ev.end_ms;
        let store_weak = self.store.downgrade();
        cx.spawn(async move |_this, cx| {
            let res = backend
                .run(move |state| async move { crate::events::event_detail(&state, ev_id).await })
                .await;
            let _ = store_weak.update(cx, |s, cx| match res {
                Ok(detail) => {
                    if !detail.can_edit {
                        s.error =
                            Some("This calendar is read-only, so this event cannot be deleted.".into());
                    } else {
                        s.overlays
                            .retain(|o| !matches!(o, OverlayLayer::DeleteConfirm(_)));
                        s.push_overlay(OverlayLayer::DeleteConfirm(PendingDeleteConfirm {
                            occurrence: Occurrence {
                                detail: Arc::new(detail),
                                start_ms: occ_start,
                                end_ms: occ_end,
                            },
                            anchor,
                        }));
                    }
                    cx.notify();
                }
                Err(e) => {
                    s.error = Some(e);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn open_whats_new(&mut self, cx: &mut Context<Self>) {
        let backend = self.store.read(cx).backend.clone();
        if let Some(b) = backend {
            if let Err(e) = update::open_latest_release(&b.state) {
                self.store.update(cx, |s, cx| {
                    s.error = Some(e);
                    cx.notify();
                });
            }
        }
    }

    fn run_self_update(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.store.read(cx).backend.clone() else {
            return;
        };
        self.header_ui.update_in_flight = true;
        self.header_ui.update_error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = update::install_update(&backend).await;
            let _ = this.update(cx, |app, cx| {
                if let Err(e) = res {
                    app.header_ui.update_in_flight = false;
                    app.header_ui.update_error = Some(e);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn resolve_task_landing(&self, pos: Point<Pixels>, cx: &App) -> Option<TaskLanding> {
        let bounds = self.active_view_bounds.get();
        let w = f32::from(bounds.size.width) as f64;
        let h = f32::from(bounds.size.height) as f64;
        if w <= 1.0 || h <= 1.0 {
            return None;
        }
        let ox = f32::from(bounds.origin.x) as f64;
        let oy = f32::from(bounds.origin.y) as f64;
        let px_x = f32::from(pos.x) as f64;
        let px_y = f32::from(pos.y) as f64;
        if px_x < ox || px_x > ox + w || px_y < oy || px_y > oy + h {
            return None;
        }
        let lx = px_x - ox;
        let ly = px_y - oy;

        let s = self.store.read(cx);
        if s.filmstrip_mode {
            return None;
        }
        let days = keyboard_days_for(s);
        if days.is_empty() {
            return None;
        }
        match s.view {
            View::Day | View::Week => {
                let gutter = if s.second_timezone.is_some() {
                    104.0
                } else {
                    44.0
                };
                if lx < gutter {
                    return None;
                }
                let col_w = ((w - gutter) / days.len() as f64).max(1.0);
                let col_idx = (((lx - gutter) / col_w).floor() as usize).min(days.len() - 1);
                let day = &days[col_idx];
                let band_h = 76.0;
                if ly < band_h {
                    return Some(TaskLanding {
                        day_start_ms: day.start_ms,
                        due_ms: day.start_ms,
                        all_day: true,
                    });
                }
                let (drawn_start, drawn_end) = if s.visible_hours.fit {
                    (0.0_f64, 24.0_f64)
                } else {
                    (
                        f64::from(s.visible_hours.start),
                        f64::from(s.visible_hours.end),
                    )
                };
                let frac = ((ly - band_h) / (h - band_h).max(1.0)).clamp(0.0, 1.0);
                let hour_f = drawn_start + frac * (drawn_end - drawn_start);
                let rel_ms = (hour_f * 3_600_000.0).round() as i64;
                let tz = s.tz();
                let due_ms = snap_ms_in(day.start_ms + rel_ms, SNAP_MS, &tz);
                Some(TaskLanding {
                    day_start_ms: day.start_ms,
                    due_ms,
                    all_day: false,
                })
            }
            View::Month => {
                let left_pad = if s.show_week_numbers { 28.0 } else { 0.0 };
                let top_pad = 24.0;
                if lx < left_pad || ly < top_pad {
                    return None;
                }
                let row_count = (days.len() / 7).max(1);
                let col_w = ((w - left_pad) / 7.0).max(1.0);
                let row_h = ((h - top_pad) / row_count as f64).max(1.0);
                let col_idx = (((lx - left_pad) / col_w).floor() as usize).min(6);
                let row_idx = (((ly - top_pad) / row_h).floor() as usize).min(row_count - 1);
                let day = days.get(row_idx * 7 + col_idx)?;
                Some(TaskLanding {
                    day_start_ms: day.start_ms,
                    due_ms: day.start_ms,
                    all_day: true,
                })
            }
            View::Year | View::BigYear => None,
        }
    }

    fn dispatch_shortcut(
        &mut self,
        id: ShortcutId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match id {
            ShortcutId::Day => self.switch_view(View::Day, cx),
            ShortcutId::Week => self.switch_view(View::Week, cx),
            ShortcutId::Month => self.switch_view(View::Month, cx),
            ShortcutId::Year => self.switch_view(View::Year, cx),
            ShortcutId::BigYear => self.switch_view(View::BigYear, cx),
            ShortcutId::Prev => self.step_period(-1, cx),
            ShortcutId::Next => self.step_period(1, cx),
            ShortcutId::Today => self.go_today(cx),
            ShortcutId::List => self.toggle_list_mode(cx),
            ShortcutId::Tasks => self.toggle_tasks(cx),
            ShortcutId::QuickCreate => self.open_quick_add(cx),
            ShortcutId::Search => self.open_search(cx),
            ShortcutId::Create => self.open_new_event(cx),
            ShortcutId::About => self.open_settings(SettingsTab::About, cx),
            ShortcutId::Help => {
                self.store.update(cx, |s, cx| {
                    s.overlays
                        .retain(|o| !matches!(o, OverlayLayer::ShortcutSheet));
                    s.push_overlay(OverlayLayer::ShortcutSheet);
                    cx.notify();
                });
            }
            ShortcutId::Fullscreen => {
                window.toggle_fullscreen();
            }
            ShortcutId::PrevDay => self.navigate_selected_day(-1, cx),
            ShortcutId::NextDay => self.navigate_selected_day(1, cx),
            ShortcutId::PrevEvent => self.navigate_selected_event(-1, cx),
            ShortcutId::NextEvent => self.navigate_selected_event(1, cx),
            ShortcutId::OpenSelected => self.open_selected_event(window, cx),
            ShortcutId::DeleteSelected => self.delete_selected_event(window, cx),
        }
    }

    fn dispatch_palette_action(
        &mut self,
        action: PaletteAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            PaletteAction::Shortcut(id) => self.dispatch_shortcut(id, window, cx),
            PaletteAction::Settings => self.open_settings(SettingsTab::General, cx),
            PaletteAction::CalendarGroup(idx) => self.apply_group(idx, cx),
            PaletteAction::Calendars => {
                self.store.update(cx, |s, cx| {
                    s.push_overlay(OverlayLayer::CalendarPopover);
                    cx.notify();
                });
            }
            PaletteAction::Calendar(cal_id) => {
                let shown = self
                    .store
                    .read(cx)
                    .calendars
                    .iter()
                    .find(|c| c.id == cal_id)
                    .is_some_and(|c| c.selected);
                self.store.update(cx, |s, cx| {
                    s.set_calendar_selected(cal_id, !shown, cx);
                });
            }
            PaletteAction::AddCalendar {
                account_id,
                address,
            } => {
                self.store.update(cx, |s, cx| {
                    s.add_google_calendar(account_id, address, cx);
                });
            }
        }
    }

    fn handle_key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let m = &ev.keystroke.modifiers;
        let secondary = m.secondary(cx);
        let key_lower = ev.keystroke.key.to_lowercase();
        let has_overlays = self.store.read(cx).has_overlays();

        // Modal Escape stack: cancel an active task carry or grid drag/sweep first, then close one topmost layer per Escape keystroke.
        if key_lower == "escape" && !secondary && !m.control && !m.alt {
            if self.active_task_carry.take().is_some() {
                cx.notify();
                cx.stop_propagation();
                return;
            }
            let canceled_gesture = self
                .week_grid
                .update(cx, |g, cx| g.cancel_active_gesture(cx));
            if canceled_gesture {
                cx.stop_propagation();
                return;
            }
            if self.header_ui.connect_menu_open {
                self.header_ui.connect_menu_open = false;
                cx.notify();
                cx.stop_propagation();
                return;
            }
            let popped = self.store.update(cx, |s, cx| {
                let p = s.pop_top_overlay();
                if p.is_some() {
                    cx.notify();
                }
                p
            });
            if popped.is_some() {
                cx.stop_propagation();
                return;
            }
        }

        // Global Cmd/Ctrl + , (Settings)
        if secondary && !m.alt && !m.shift && key_lower == "," {
            if !has_overlays {
                self.open_settings(SettingsTab::General, cx);
            }
            cx.stop_propagation();
            return;
        }

        // Global Cmd/Ctrl + K or Cmd/Ctrl + Shift + P (Command Palette)
        if secondary
            && !m.alt
            && ((key_lower == "k" && !m.shift) || (key_lower == "p" && m.shift))
        {
            let palette_open = self
                .store
                .read(cx)
                .overlays
                .iter()
                .any(|o| matches!(o, OverlayLayer::CommandPalette));
            if palette_open {
                self.store.update(cx, |s, cx| {
                    s.overlays
                        .retain(|o| !matches!(o, OverlayLayer::CommandPalette));
                    cx.notify();
                });
                cx.stop_propagation();
                return;
            } else if !has_overlays {
                self.store.update(cx, |s, cx| {
                    s.push_overlay(OverlayLayer::CommandPalette);
                    cx.notify();
                });
                cx.stop_propagation();
                return;
            }
        }

        // Global Cmd/Ctrl + F (Search)
        if secondary && !m.alt && !m.shift && key_lower == "f" {
            if !has_overlays {
                self.open_search(cx);
            }
            cx.stop_propagation();
            return;
        }

        // Do not intercept bare typing or paste/navigation while inside a TextInput / TextArea.
        if is_text_input_focused(window, cx) {
            return;
        }

        // Cmd/Ctrl + V (Paste copied event)
        if secondary && !m.alt && !m.shift && key_lower == "v" {
            if !has_overlays && self.store.read(cx).copied_event.is_some() {
                self.paste_copied(cx);
                cx.stop_propagation();
            }
            return;
        }

        // Cmd/Ctrl + 1..9 (Calendar groups)
        if secondary && !m.alt && !m.shift {
            if let Some(idx) = group_index_for_digit_char(&key_lower) {
                if !has_overlays && idx < self.store.read(cx).calendar_groups.len() {
                    self.apply_group(idx, cx);
                    cx.stop_propagation();
                }
                return;
            }
        }

        // Cmd/Ctrl + = / + / - / 0 (Grid vertical zoom)
        if secondary && !m.alt && matches!(key_lower.as_str(), "=" | "+" | "-" | "0") {
            let dir = match key_lower.as_str() {
                "-" => Some(-1),
                "0" => None,
                _ => Some(1),
            };
            self.apply_zoom_step(dir, cx);
            cx.stop_propagation();
            return;
        }

        if secondary || m.control || m.alt || m.platform {
            return;
        }

        if has_overlays {
            return;
        }

        let code_guess = keystroke_code_guess(&ev.keystroke.key);
        let key_str = ev.keystroke.key_char.as_deref().unwrap_or(&ev.keystroke.key);
        let Some(hit) = match_shortcut(key_str, &code_guess)
            .or_else(|| match_shortcut(&ev.keystroke.key, &code_guess))
        else {
            return;
        };

        self.dispatch_shortcut(hit.id, window, cx);
        cx.stop_propagation();
    }

    fn maybe_record_startup_bench(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.bench_printed {
            return;
        }
        let Some(epoch) = self.bench_epoch else {
            return;
        };
        let s = self.store.read(cx);
        let ready = match s.view {
            View::Day | View::Week => s.week.is_some(),
            View::Month => s.month.is_some(),
            View::Year => s.year.is_some(),
            View::BigYear => s.big_year.is_some(),
        };
        if ready {
            self.bench_printed = true;
            window.on_next_frame(move |_window, _cx| {
                println!("OMACAL_BENCH_STARTUP_MS={:.2}", epoch.elapsed().as_secs_f64() * 1000.0);
            });
        }
    }

    fn maybe_start_interaction_bench(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(bench_rc) = self.bench_interaction.clone() else {
            return;
        };
        let should_start = {
            let b = bench_rc.borrow();
            !b.started && self.store.read(cx).week.is_some() && b.app_paint.get().0 > 0
        };
        if should_start {
            bench_rc.borrow_mut().started = true;
            schedule_interaction_tick(cx.entity(), bench_rc, window);
        }
    }
}

impl Focusable for OmacalApp {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for OmacalApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.maybe_record_startup_bench(window, cx);
        self.maybe_start_interaction_bench(window, cx);
        if window.focused(cx).is_none() {
            self.focus_handle.focus(window, cx);
        }

        let scale_pct = self.store.read(cx).tokens.scale.scale_percent;
        if scale_pct != self.last_rem_scale {
            self.last_rem_scale = scale_pct;
            window.set_rem_size(self.store.read(cx).tokens.scale.rem_size());
        }

        let (
            t,
            view,
            filmstrip,
            tasks_open,
            frame,
        ) = {
            let snap = self.store.read(cx);
            let t = snap.tokens.clone();
            let view = snap.view;
            let filmstrip = snap.filmstrip_mode;
            let tasks_open = snap.tasks_open;
            let frame = snap
                .settings
                .as_ref()
                .and_then(|s| s.window_frame)
                .unwrap_or(WindowFrame::Auto);
            (
                t,
                view,
                filmstrip,
                tasks_open,
                frame,
            )
        };
        let show_csd = should_show_linux_csd_fallback(
            cfg!(target_os = "macos"),
            frame,
            on_hyprland(),
            window.window_decorations(),
        );
        let active_view_el = match (view, filmstrip) {
            (View::Day | View::Week | View::Month, true) => {
                self.filmstrip.clone().into_any_element()
            }
            (View::Day | View::Week, false) => self.week_grid.clone().into_any_element(),
            (View::Month, false) => self.month_grid.clone().into_any_element(),
            (View::Year, _) => self.year_grid.clone().into_any_element(),
            (View::BigYear, _) => self.big_year_ribbon.clone().into_any_element(),
        };
        let store_mouse_clear_kbd = self.store.clone();

        let entity_for_cb = cx.entity();
        let callbacks = HeaderCallbacks {
            on_step: {
                let e = entity_for_cb.clone();
                Rc::new(move |dir, _w, cx| e.update(cx, |app, cx| app.step_period(dir, cx)))
            },
            on_today: {
                let e = entity_for_cb.clone();
                Rc::new(move |_w, cx| e.update(cx, |app, cx| app.go_today(cx)))
            },
            on_pick_view: {
                let e = entity_for_cb.clone();
                Rc::new(move |v, _w, cx| e.update(cx, |app, cx| app.switch_view(v, cx)))
            },
            on_toggle_list: {
                let e = entity_for_cb.clone();
                Rc::new(move |_w, cx| e.update(cx, |app, cx| app.toggle_list_mode(cx)))
            },
            on_quick_add: {
                let e = entity_for_cb.clone();
                Rc::new(move |_w, cx| e.update(cx, |app, cx| app.open_quick_add(cx)))
            },
            on_search: {
                let e = entity_for_cb.clone();
                Rc::new(move |_w, cx| e.update(cx, |app, cx| app.open_search(cx)))
            },
            on_open_tasks: {
                let e = entity_for_cb.clone();
                Rc::new(move |_w, cx| e.update(cx, |app, cx| app.toggle_tasks(cx)))
            },
            on_open_settings: {
                let e = entity_for_cb.clone();
                Rc::new(move |tab, _w, cx| e.update(cx, |app, cx| app.open_settings(tab, cx)))
            },
            on_whats_new: {
                let e = entity_for_cb.clone();
                Rc::new(move |_w, cx| e.update(cx, |app, cx| app.open_whats_new(cx)))
            },
            on_update: {
                let e = entity_for_cb.clone();
                Rc::new(move |_w, cx| e.update(cx, |app, cx| app.run_self_update(cx)))
            },
            on_toggle_connect_menu: {
                let e = entity_for_cb.clone();
                Rc::new(move |_w, cx| {
                    e.update(cx, |app, cx| {
                        app.header_ui.connect_menu_open = !app.header_ui.connect_menu_open;
                        cx.notify();
                    });
                })
            },
            on_close_connect_menu: {
                let e = entity_for_cb.clone();
                Rc::new(move |_w, cx| {
                    e.update(cx, |app, cx| {
                        app.header_ui.connect_menu_open = false;
                        cx.notify();
                    });
                })
            },
            on_dismiss_tz: {
                let e = entity_for_cb.clone();
                Rc::new(move |_w, cx| {
                    e.update(cx, |app, cx| {
                        app.header_ui.tz_banner_dismissed = true;
                        cx.notify();
                    });
                })
            },
            on_dismiss_update: {
                let e = entity_for_cb.clone();
                Rc::new(move |_w, cx| {
                    e.update(cx, |app, cx| {
                        app.header_ui.update_banner_dismissed = true;
                        cx.notify();
                    });
                })
            },
            on_restart: {
                let e = entity_for_cb.clone();
                Rc::new(move |_w, cx| {
                    e.update(cx, |app, cx| {
                        app.header_ui.restarting = true;
                        app.store.read(cx).restart_app();
                        cx.notify();
                    });
                })
            },
        };

        let header_el = render_header(&self.store, &mut self.header_ui, &callbacks, window, cx);
        let on_palette_action: PaletteDispatchFn = {
            let weak = cx.weak_entity();
            Rc::new(move |action, window, cx| {
                let _ = weak.update(cx, |app, cx| {
                    app.dispatch_palette_action(action, window, cx);
                });
            })
        };
        let overlays_el = self.overlay_host.render(
            &self.store,
            &self.focus_handle,
            &on_palette_action,
            window,
            cx,
        );
        let login_prompt_el = render_login_prompt(&self.store, &t, window, cx);
        let toast_el = render_toasts(
            &self.store,
            &t,
            {
                let e = entity_for_cb;
                move |id, hovered, cx| {
                    e.update(cx, |app, cx| {
                        if hovered {
                            app.toast_ui.hovered_ids.insert(id);
                        } else {
                            app.toast_ui.hovered_ids.remove(&id);
                            schedule_toast_timers(&app.store, &mut app.toast_ui, cx);
                        }
                    });
                }
            },
            window,
            cx,
        );

        let store_drop = self.store.clone();
        let store_csd_close = self.store.clone();
        let carry_ghost_el = self.active_task_carry.as_ref().map(|carry| {
            let landing = self.resolve_task_landing(carry.position, cx);
            let (tz, tf) = {
                let s = self.store.read(cx);
                (s.tz(), s.time_format)
            };
            let time_chip = landing.map(|l| {
                if l.all_day {
                    "All day".to_string()
                } else {
                    format_clock_in(l.due_ms, tf, &tz)
                }
            });
            let accent = carry
                .task
                .color
                .as_deref()
                .map(|hex| parse_hex_rgba(hex, t.accent))
                .unwrap_or(t.accent);
            let left_px = f32::from(carry.position.x) + 12.0;
            let top_px = f32::from(carry.position.y) + 12.0;
            deferred(
                div()
                    .absolute()
                    .left(px(left_px))
                    .top(px(top_px))
                    .max_w(t.scale.px(240.0))
                    .px(px(10.0))
                    .py(px(6.0))
                    .rounded(px(7.0))
                    .bg(Hsla::from(t.surface))
                    .border_1()
                    .border_color(Hsla::from(accent))
                    .shadow_lg()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .w(px(6.0))
                            .h(px(6.0))
                            .rounded_full()
                            .bg(Hsla::from(accent)),
                    )
                    .when(carry.task.priority > 0, |el| {
                        el.child(PriorityMarks::new(carry.task.priority, &t))
                    })
                    .child(
                        div()
                            .text_size(t.scale.px(12.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(Hsla::from(t.text))
                            .truncate()
                            .child(SharedString::from(carry.task.summary.clone())),
                    )
                    .when_some(time_chip, |el, label| {
                        el.child(
                            div()
                                .text_size(t.scale.px(11.0))
                                .text_color(Hsla::from(t.accent))
                                .child(SharedString::from(label)),
                        )
                    }),
            )
            .with_priority(3)
        });
        let bounds_sink = self.active_view_bounds.clone();

        let active_font = self
            .store
            .read(cx)
            .active_omarchy_font()
            .map(str::to_string);

        div()
            .id("omacal-app-root")
            .debug_selector(|| "omacal-app-root".into())
            .when_some(active_font, |el, font| {
                el.font_family(SharedString::from(font))
            })
            .track_focus(&self.focus_handle)
            .size_full()
            .flex()
            .flex_col()
            .bg(Hsla::from(t.calendar_canvas))
            .text_color(Hsla::from(t.text))
            .on_key_down(cx.listener(Self::handle_key_down))
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _window, cx| {
                if let Some(carry) = &mut this.active_task_carry {
                    carry.position = ev.position;
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseUpEvent, _window, cx| {
                    let Some(carry) = this.active_task_carry.take() else {
                        return;
                    };
                    if let Some(landing) = this.resolve_task_landing(ev.position, cx) {
                        this.store.update(cx, |s, cx| {
                            s.update_task(
                                carry.task.id,
                                carry.task.summary,
                                Some(landing.due_ms),
                                landing.all_day,
                                carry.task.notes,
                                Some(carry.task.calendar_id),
                                carry.task.priority,
                                cx,
                            );
                        });
                    }
                    cx.notify();
                }),
            )
            .on_scroll(cx.listener(|this, ev: &ScrollEvent, _window, cx| {
                if this.store.read(cx).has_overlays() {
                    return;
                }
                let m = &ev.modifiers;
                if m.secondary(cx) {
                    let dy = match ev.delta {
                        ScrollDelta::Pixels(p) => f32::from(p.y) as f64,
                        ScrollDelta::Lines(l) => f64::from(l.y) * 24.0,
                    };
                    let (is_grid, visible_hours, hour_px) = {
                        let s = this.store.read(cx);
                        (
                            matches!(s.view, View::Day | View::Week) && !s.filmstrip_mode,
                            s.visible_hours,
                            s.hour_px,
                        )
                    };
                    if !is_grid {
                        return;
                    }
                    if visible_hours.fit {
                        let base = this.week_grid.read(cx).current_drawn_px(visible_hours, hour_px);
                        let next = hour_px_after_wheel(base, -dy);
                        this.week_grid
                            .update(cx, |g, cx| g.set_fitted_hour_px(Some(next), cx));
                    } else {
                        this.store.update(cx, |s, cx| {
                            s.hour_px = hour_px_after_wheel(s.hour_px, -dy);
                            s.set_setting(Setting::HourHeight(s.hour_px.round() as i64), cx);
                            cx.notify();
                        });
                    }
                }
            }))
            .on_pinch(cx.listener(|this, ev: &PinchEvent, _window, cx| {
                if this.store.read(cx).has_overlays() {
                    return;
                }
                let (is_grid, visible_hours, hour_px) = {
                    let s = this.store.read(cx);
                    (
                        matches!(s.view, View::Day | View::Week) && !s.filmstrip_mode,
                        s.visible_hours,
                        s.hour_px,
                    )
                };
                if !is_grid {
                    return;
                }
                if visible_hours.fit {
                    match ev.phase {
                        gpui::TouchPhase::Started => {
                            let grid = this.week_grid.read(cx);
                            this.pinch_start_fit_px = Some(grid.current_fitted_hour_px());
                            this.pinch_start_hour_px =
                                Some(grid.current_drawn_px(visible_hours, hour_px));
                        }
                        gpui::TouchPhase::Moved => {
                            let base = this.pinch_start_hour_px.unwrap_or_else(|| {
                                this.week_grid
                                    .read(cx)
                                    .current_drawn_px(visible_hours, hour_px)
                            });
                            let next = hour_px_after_pinch(base, 1.0 + f64::from(ev.delta));
                            this.week_grid
                                .update(cx, |g, cx| g.set_fitted_hour_px(Some(next), cx));
                        }
                        gpui::TouchPhase::Ended => {
                            this.pinch_start_hour_px = None;
                            this.pinch_start_fit_px = None;
                        }
                        gpui::TouchPhase::Cancelled => {
                            this.pinch_start_hour_px = None;
                            if let Some(orig) = this.pinch_start_fit_px.take() {
                                this.week_grid
                                    .update(cx, |g, cx| g.set_fitted_hour_px(orig, cx));
                            }
                        }
                    }
                    return;
                }
                match ev.phase {
                    gpui::TouchPhase::Started => {
                        this.pinch_start_hour_px = Some(hour_px);
                    }
                    gpui::TouchPhase::Moved => {
                        let base = this.pinch_start_hour_px.unwrap_or(hour_px);
                        let next = hour_px_after_pinch(base, 1.0 + f64::from(ev.delta));
                        this.store.update(cx, |s, cx| {
                            s.hour_px = next;
                            cx.notify();
                        });
                    }
                    gpui::TouchPhase::Ended => {
                        this.pinch_start_hour_px = None;
                        this.store.update(cx, |s, cx| {
                            s.set_setting(Setting::HourHeight(s.hour_px.round() as i64), cx);
                        });
                    }
                    gpui::TouchPhase::Cancelled => {
                        if let Some(orig) = this.pinch_start_hour_px.take() {
                            this.store.update(cx, |s, cx| {
                                s.hour_px = orig;
                                cx.notify();
                            });
                        }
                    }
                }
            }))
            .on_drop::<ExternalPaths>(move |paths: &ExternalPaths, _window, cx| {
                for p in paths.paths() {
                    let s_path = p.to_string_lossy().to_string();
                    if is_ics(&s_path) {
                        store_drop.update(cx, |s, cx| s.open_ics(s_path.clone(), cx));
                        break;
                    }
                }
            })
            // Minimal Linux CSD fallback titlebar only when WindowDecorations::Server fell back to Client
            .when(show_csd, |el| {
                el.child(
                    div()
                        .id("linux-csd-bar")
                        .w_full()
                        .h(px(28.0))
                        .px(px(12.0))
                        .flex()
                        .items_center()
                        .justify_between()
                        .bg(Hsla::from(t.surface))
                        .border_b_1()
                        .border_color(Hsla::from(t.hairline))
                        .window_control_area(WindowControlArea::Drag)
                        .child(
                            div()
                                .text_size(px(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(Hsla::from(t.muted))
                                .window_control_area(WindowControlArea::Drag)
                                .child("OmaCal"),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .id("csd-min")
                                        .px(px(6.0))
                                        .py(px(2.0))
                                        .rounded(px(4.0))
                                        .cursor_pointer()
                                        .text_size(px(12.0))
                                        .text_color(Hsla::from(t.muted))
                                        .hover(|s| s.bg(Hsla::from(with_alpha(t.text, 0.08))).text_color(Hsla::from(t.text)))
                                        .on_click(|_, window, _| window.minimize_window())
                                        .child("−"),
                                )
                                .child(
                                    div()
                                        .id("csd-max")
                                        .px(px(6.0))
                                        .py(px(2.0))
                                        .rounded(px(4.0))
                                        .cursor_pointer()
                                        .text_size(px(12.0))
                                        .text_color(Hsla::from(t.muted))
                                        .hover(|s| s.bg(Hsla::from(with_alpha(t.text, 0.08))).text_color(Hsla::from(t.text)))
                                        .on_click(|_, window, _| window.zoom_window())
                                        .child("□"),
                                )
                                .child(
                                    div()
                                        .id("csd-close")
                                        .px(px(6.0))
                                        .py(px(2.0))
                                        .rounded(px(4.0))
                                        .cursor_pointer()
                                        .text_size(px(12.0))
                                        .text_color(Hsla::from(t.muted))
                                        .hover(|s| s.bg(Hsla::from(with_alpha(t.error, 0.18))).text_color(Hsla::from(t.error)))
                                        .on_click(move |_, window, cx| {
                                            let quit = store_csd_close
                                                .read(cx)
                                                .backend
                                                .as_ref()
                                                .is_some_and(|b| {
                                                    b.state
                                                        .quit_on_close
                                                        .load(std::sync::atomic::Ordering::Relaxed)
                                                });
                                            window.remove_window();
                                            if quit {
                                                cx.quit();
                                            }
                                        })
                                        .child("×"),
                                ),
                        ),
                )
            })
            // Main content area with 16px horizontal gutter matching App.svelte
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .px(t.scale.px(16.0))
                    .pb(t.scale.px(12.0))
                    .flex()
                    .flex_col()
                    .child(header_el)
                    .child(
                        div()
                            .id("main-workspace-slots")
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .flex()
                            .flex_row()
                            .gap(t.scale.px(12.0))
                            // M5 TasksSidebar slot
                            .when(tasks_open, |el| el.child(self.tasks_sidebar.clone()))
                            // M4 ActiveView slot
                            .child(
                                div()
                                    .id("active-view-slot")
                                    .relative()
                                    .flex_1()
                                    .min_w_0()
                                    .h_full()
                                    .overflow_hidden()
                                    .child(
                                        canvas(
                                            move |bounds, _window, _cx| {
                                                bounds_sink.set(bounds);
                                            },
                                            |_, _, _, _| {},
                                        )
                                        .absolute()
                                        .inset_0(),
                                    )
                                    .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                                        store_mouse_clear_kbd.update(cx, |s, cx| {
                                            if s.keyboard_active {
                                                s.keyboard_active = false;
                                                cx.notify();
                                            }
                                        });
                                    })
                                    .child(active_view_el),
                            ),
                    ),
            )
            .when_some(carry_ghost_el, |el, ghost| el.child(ghost))
            .child(overlays_el)
            .child(login_prompt_el)
            .child(toast_el)
            .when_some(self.bench_paint_slot.clone(), |el, slot| {
                el.child(
                    div().absolute().size_0().child(canvas(
                        |_, _, _| {},
                        move |_, _, _, _| {
                            let prev = slot.get().0;
                            slot.set((prev + 1, view, Instant::now()));
                        },
                    )),
                )
            })
    }
}

const BENCH_SWITCH_TRANSITIONS: [(&str, View); 6] = [
    ("week->day", View::Day),
    ("day->week", View::Week),
    ("week->month", View::Month),
    ("month->year", View::Year),
    ("year->bigyear", View::BigYear),
    ("bigyear->week", View::Week),
];
const BENCH_SWITCH_CYCLES: usize = 10;
const BENCH_SCROLL_FRAMES: usize = 60;
const BENCH_MONTH_PAGES: usize = 8;

enum InteractionBenchStage {
    SettleInitial(u8),
    ViewSwitchStart {
        cycle: usize,
        idx: usize,
    },
    ViewSwitchWait {
        cycle: usize,
        idx: usize,
        target_view: View,
        t0: Instant,
        prev_paint_seq: u64,
        ticks: usize,
    },
    WeekScrollSettle(u8),
    WeekScrollStep {
        step: usize,
        dir: f32,
        last_y: f32,
        step_started_at: Instant,
        prev_wk_seq: u64,
    },
    MonthSwitchWait {
        prev_paint_seq: u64,
        ticks: usize,
    },
    MonthPageStart {
        turn: usize,
    },
    MonthPageWait {
        turn: usize,
        target_year: i32,
        target_month: u32,
        t0: Instant,
        prev_paint_seq: u64,
        ticks: usize,
    },
    Done,
}

struct InteractionBenchState {
    started: bool,
    app_paint: Rc<Cell<(u64, View, Instant)>>,
    week_paint: Rc<Cell<(u64, Instant)>>,
    stage: InteractionBenchStage,
    switch_render_ms: [Vec<f64>; 6],
    switch_present_ms: [Vec<f64>; 6],
    scroll_interval_ms: Vec<f64>,
    scroll_work_ms: Vec<f64>,
    month_render_ms: Vec<f64>,
    month_present_ms: Vec<f64>,
}

impl InteractionBenchState {
    fn new(
        app_paint: Rc<Cell<(u64, View, Instant)>>,
        week_paint: Rc<Cell<(u64, Instant)>>,
    ) -> Self {
        Self {
            started: false,
            app_paint,
            week_paint,
            stage: InteractionBenchStage::SettleInitial(0),
            switch_render_ms: Default::default(),
            switch_present_ms: Default::default(),
            scroll_interval_ms: Vec::with_capacity(BENCH_SCROLL_FRAMES),
            scroll_work_ms: Vec::with_capacity(BENCH_SCROLL_FRAMES),
            month_render_ms: Vec::with_capacity(BENCH_MONTH_PAGES),
            month_present_ms: Vec::with_capacity(BENCH_MONTH_PAGES),
        }
    }
}

#[derive(serde::Serialize)]
struct BenchStatsSummary {
    n: usize,
    median: f64,
    mean: f64,
    p95: f64,
    min: f64,
    max: f64,
}

#[derive(serde::Serialize)]
struct ViewSwitchBenchOutput {
    name: String,
    render_ms: BenchStatsSummary,
    present_ms: BenchStatsSummary,
}

#[derive(serde::Serialize)]
struct ScrollBenchOutput {
    frame_interval_ms: BenchStatsSummary,
    frame_work_ms: BenchStatsSummary,
    over_20ms: usize,
    over_33ms: usize,
}

#[derive(serde::Serialize)]
struct MonthPagingBenchOutput {
    render_ms: BenchStatsSummary,
    present_ms: BenchStatsSummary,
}

#[derive(serde::Serialize)]
struct InteractionBenchOutput {
    view_switches: Vec<ViewSwitchBenchOutput>,
    week_scroll: ScrollBenchOutput,
    month_paging: MonthPagingBenchOutput,
}

fn summarize_bench_samples(vals: &[f64]) -> BenchStatsSummary {
    if vals.is_empty() {
        return BenchStatsSummary {
            n: 0,
            median: 0.0,
            mean: 0.0,
            p95: 0.0,
            min: 0.0,
            max: 0.0,
        };
    }
    let mut s = vals.to_vec();
    s.sort_by(|a, b| a.total_cmp(b));
    let n = s.len();
    let mean = s.iter().sum::<f64>() / n as f64;
    let median = if n % 2 == 1 {
        s[n / 2]
    } else {
        (s[n / 2 - 1] + s[n / 2]) / 2.0
    };
    let p95_idx = (n - 1).min(((0.95 * (n - 1) as f64).floor()) as usize);
    BenchStatsSummary {
        n,
        median,
        mean,
        p95: s[p95_idx],
        min: s[0],
        max: s[n - 1],
    }
}

fn is_bench_view_loaded(s: &CalendarStore, view: View) -> bool {
    match view {
        View::Day => s
            .week
            .as_ref()
            .is_some_and(|w| !w.days.is_empty() && w.days.len() <= 10),
        View::Week => s.week.as_ref().is_some_and(|w| w.days.len() >= 11),
        View::Month => s.month.is_some(),
        View::Year => s.year.is_some(),
        View::BigYear => s.big_year.is_some(),
    }
}

fn schedule_interaction_tick(
    entity: Entity<OmacalApp>,
    bench_rc: Rc<RefCell<InteractionBenchState>>,
    window: &mut Window,
) {
    window.on_next_frame(move |window, cx| {
        let cont = entity.update(cx, |app, cx| step_interaction_bench(app, &bench_rc, cx));
        if cont {
            schedule_interaction_tick(entity, bench_rc, window);
        }
    });
}

fn step_interaction_bench(
    app: &mut OmacalApp,
    bench_rc: &Rc<RefCell<InteractionBenchState>>,
    cx: &mut Context<OmacalApp>,
) -> bool {
    let mut b = bench_rc.borrow_mut();
    let stage = std::mem::replace(&mut b.stage, InteractionBenchStage::Done);
    match stage {
        InteractionBenchStage::SettleInitial(n) => {
            if n < 2 {
                b.stage = InteractionBenchStage::SettleInitial(n + 1);
            } else {
                b.stage = InteractionBenchStage::ViewSwitchStart { cycle: 0, idx: 0 };
            }
            true
        }
        InteractionBenchStage::ViewSwitchStart { cycle, idx } => {
            let (_name, target_view) = BENCH_SWITCH_TRANSITIONS[idx];
            let prev_paint_seq = b.app_paint.get().0;
            let t0 = Instant::now();
            app.switch_view(target_view, cx);
            b.stage = InteractionBenchStage::ViewSwitchWait {
                cycle,
                idx,
                target_view,
                t0,
                prev_paint_seq,
                ticks: 0,
            };
            true
        }
        InteractionBenchStage::ViewSwitchWait {
            cycle,
            idx,
            target_view,
            t0,
            prev_paint_seq,
            ticks,
        } => {
            let loaded = is_bench_view_loaded(app.store.read(cx), target_view);
            let (pseq, pview, ptime) = b.app_paint.get();
            if loaded && pseq > prev_paint_seq && pview == target_view {
                let present_ms = t0.elapsed().as_secs_f64() * 1000.0;
                let render_ms = if ptime >= t0 {
                    (ptime - t0).as_secs_f64() * 1000.0
                } else {
                    present_ms
                };
                if cycle > 0 {
                    b.switch_render_ms[idx].push(render_ms);
                    b.switch_present_ms[idx].push(present_ms);
                }
                if idx + 1 < BENCH_SWITCH_TRANSITIONS.len() {
                    b.stage = InteractionBenchStage::ViewSwitchStart {
                        cycle,
                        idx: idx + 1,
                    };
                } else if cycle < BENCH_SWITCH_CYCLES {
                    b.stage = InteractionBenchStage::ViewSwitchStart {
                        cycle: cycle + 1,
                        idx: 0,
                    };
                } else {
                    b.stage = InteractionBenchStage::WeekScrollSettle(0);
                }
                true
            } else if ticks > 500 {
                eprintln!("OMACAL_BENCH_INTERACTION timeout waiting for view {:?}", target_view);
                cx.quit();
                false
            } else {
                b.stage = InteractionBenchStage::ViewSwitchWait {
                    cycle,
                    idx,
                    target_view,
                    t0,
                    prev_paint_seq,
                    ticks: ticks + 1,
                };
                true
            }
        }
        InteractionBenchStage::WeekScrollSettle(n) => {
            if n < 1 {
                b.stage = InteractionBenchStage::WeekScrollSettle(n + 1);
                return true;
            }
            let prev_wk_seq = b.week_paint.get().0;
            let (cur_y, _) = app.week_grid.update(cx, |g, cx| g.bench_scroll_step(-20.0, cx));
            b.stage = InteractionBenchStage::WeekScrollStep {
                step: 0,
                dir: -1.0,
                last_y: cur_y,
                step_started_at: Instant::now(),
                prev_wk_seq,
            };
            true
        }
        InteractionBenchStage::WeekScrollStep {
            step,
            dir,
            last_y,
            step_started_at,
            prev_wk_seq,
        } => {
            let interval_ms = step_started_at.elapsed().as_secs_f64() * 1000.0;
            let (wk_seq, wk_ptime) = b.week_paint.get();
            let work_ms = if wk_seq > prev_wk_seq && wk_ptime >= step_started_at {
                (wk_ptime - step_started_at).as_secs_f64() * 1000.0
            } else {
                0.0
            };
            b.scroll_interval_ms.push(interval_ms);
            b.scroll_work_ms.push(work_ms);

            if step + 1 < BENCH_SCROLL_FRAMES {
                let mut next_dir = if step + 1 == BENCH_SCROLL_FRAMES / 2 {
                    -dir
                } else {
                    dir
                };
                let prev_seq = b.week_paint.get().0;
                let (mut next_y, max_down) = app
                    .week_grid
                    .update(cx, |g, cx| g.bench_scroll_step(next_dir * 20.0, cx));
                if max_down > 1.0 && (next_y - last_y).abs() < 0.5 {
                    next_dir = -next_dir;
                    (next_y, _) = app
                        .week_grid
                        .update(cx, |g, cx| g.bench_scroll_step(next_dir * 20.0, cx));
                }
                b.stage = InteractionBenchStage::WeekScrollStep {
                    step: step + 1,
                    dir: next_dir,
                    last_y: next_y,
                    step_started_at: Instant::now(),
                    prev_wk_seq: prev_seq,
                };
            } else {
                let prev_paint_seq = b.app_paint.get().0;
                app.switch_view(View::Month, cx);
                b.stage = InteractionBenchStage::MonthSwitchWait {
                    prev_paint_seq,
                    ticks: 0,
                };
            }
            true
        }
        InteractionBenchStage::MonthSwitchWait {
            prev_paint_seq,
            ticks,
        } => {
            let loaded = app.store.read(cx).month.is_some();
            let (pseq, pview, _) = b.app_paint.get();
            if loaded && pseq > prev_paint_seq && pview == View::Month {
                b.stage = InteractionBenchStage::MonthPageStart { turn: 0 };
                true
            } else if ticks > 500 {
                eprintln!("OMACAL_BENCH_INTERACTION timeout waiting for Month view");
                cx.quit();
                false
            } else {
                b.stage = InteractionBenchStage::MonthSwitchWait {
                    prev_paint_seq,
                    ticks: ticks + 1,
                };
                true
            }
        }
        InteractionBenchStage::MonthPageStart { turn } => {
            let (target_year, target_month) = {
                let s = app.store.read(cx);
                let z = zoned_at(s.anchor_ms, &s.tz());
                let total = i32::from(z.year()) * 12 + (i32::from(z.month()) - 1) + 1;
                (total.div_euclid(12), (total.rem_euclid(12) + 1) as u32)
            };
            let prev_paint_seq = b.app_paint.get().0;
            let t0 = Instant::now();
            app.step_period(1, cx);
            b.stage = InteractionBenchStage::MonthPageWait {
                turn,
                target_year,
                target_month,
                t0,
                prev_paint_seq,
                ticks: 0,
            };
            true
        }
        InteractionBenchStage::MonthPageWait {
            turn,
            target_year,
            target_month,
            t0,
            prev_paint_seq,
            ticks,
        } => {
            let loaded = app
                .store
                .read(cx)
                .month
                .as_ref()
                .is_some_and(|m| m.year == target_year && m.month == target_month);
            let (pseq, pview, ptime) = b.app_paint.get();
            if loaded && pseq > prev_paint_seq && pview == View::Month {
                let present_ms = t0.elapsed().as_secs_f64() * 1000.0;
                let render_ms = if ptime >= t0 {
                    (ptime - t0).as_secs_f64() * 1000.0
                } else {
                    present_ms
                };
                if turn > 0 {
                    b.month_render_ms.push(render_ms);
                    b.month_present_ms.push(present_ms);
                }
                if turn < BENCH_MONTH_PAGES {
                    b.stage = InteractionBenchStage::MonthPageStart { turn: turn + 1 };
                    true
                } else {
                    let view_switches = BENCH_SWITCH_TRANSITIONS
                        .iter()
                        .enumerate()
                        .map(|(i, (name, _))| ViewSwitchBenchOutput {
                            name: (*name).to_string(),
                            render_ms: summarize_bench_samples(&b.switch_render_ms[i]),
                            present_ms: summarize_bench_samples(&b.switch_present_ms[i]),
                        })
                        .collect();
                    let over_20ms = b.scroll_interval_ms.iter().filter(|&&v| v > 20.0).count();
                    let over_33ms = b.scroll_interval_ms.iter().filter(|&&v| v > 33.3).count();
                    let out = InteractionBenchOutput {
                        view_switches,
                        week_scroll: ScrollBenchOutput {
                            frame_interval_ms: summarize_bench_samples(&b.scroll_interval_ms),
                            frame_work_ms: summarize_bench_samples(&b.scroll_work_ms),
                            over_20ms,
                            over_33ms,
                        },
                        month_paging: MonthPagingBenchOutput {
                            render_ms: summarize_bench_samples(&b.month_render_ms),
                            present_ms: summarize_bench_samples(&b.month_present_ms),
                        },
                    };
                    if let Ok(json) = serde_json::to_string(&out) {
                        println!("OMACAL_BENCH_INTERACTION_JSON={json}");
                        let _ = std::io::stdout().flush();
                    }
                    cx.quit();
                    false
                }
            } else if ticks > 500 {
                eprintln!(
                    "OMACAL_BENCH_INTERACTION timeout waiting for Month {}-{}",
                    target_year, target_month
                );
                cx.quit();
                false
            } else {
                b.stage = InteractionBenchStage::MonthPageWait {
                    turn,
                    target_year,
                    target_month,
                    t0,
                    prev_paint_seq,
                    ticks: ticks + 1,
                };
                true
            }
        }
        InteractionBenchStage::Done => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_csd_fallback_decision_matrix() {
        // Never on macOS
        assert!(!should_show_linux_csd_fallback(
            true,
            WindowFrame::Shown,
            false,
            Decorations::Client {
                tiling: Default::default(),
            }
        ));
        // Never on Hyprland Auto or Hidden
        assert!(!should_show_linux_csd_fallback(
            false,
            WindowFrame::Auto,
            true,
            Decorations::Client {
                tiling: Default::default(),
            }
        ));
        assert!(!should_show_linux_csd_fallback(
            false,
            WindowFrame::Hidden,
            false,
            Decorations::Client {
                tiling: Default::default(),
            }
        ));
        // Server decorations need no CSD fallback
        assert!(!should_show_linux_csd_fallback(
            false,
            WindowFrame::Shown,
            false,
            Decorations::Server
        ));
        // Shown (or non-Hyprland Auto) falling back to Client decorations shows minimal CSD bar
        assert!(should_show_linux_csd_fallback(
            false,
            WindowFrame::Shown,
            false,
            Decorations::Client {
                tiling: Default::default(),
            }
        ));
        assert!(should_show_linux_csd_fallback(
            false,
            WindowFrame::Auto,
            false,
            Decorations::Client {
                tiling: Default::default(),
            }
        ));
    }
}

#[cfg(all(test, feature = "test-support"))]
mod gpui_view_tests {
    use super::*;
    use crate::theme::{Appearance, Palette};
    use crate::ui::logic::views::View;
    use crate::ui::state::{CalendarStore, OverlayLayer};
    use crate::BackendHandle;
    use gpui::{px, Keystroke, Modifiers, MouseButton, Pixels, VisualTestContext};
    use std::time::Duration;

    /// Monday 2026-08-03 00:00:00 UTC (matches `fixtures::tests::MON`).
    const MON_MS: i64 = 1_785_715_200_000;
    const DAY_MS: i64 = 24 * 3_600_000;
    const NOW_MS: i64 = MON_MS + 3 * DAY_MS + 10 * 3_600_000;

    fn new_rt() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap()
    }

    fn setup_seeded_app<'a>(
        cx: &'a mut gpui::TestAppContext,
        rt: &tokio::runtime::Runtime,
    ) -> (
        Entity<CalendarStore>,
        Entity<OmacalApp>,
        &'a mut VisualTestContext,
    ) {
        cx.executor().allow_parking();
        let pool = rt.block_on(omacal_store::connect_memory()).unwrap();
        rt.block_on(crate::fixtures::seed_demo(&pool, MON_MS + 3 * DAY_MS))
            .unwrap();
        let (backend, _rx) = BackendHandle::for_test(pool, rt.handle().clone());
        let dark = Palette::named(Appearance::DaylightDark).unwrap();
        let store = cx.new(|_cx| CalendarStore::new(dark, "UTC".into(), Some(backend), NOW_MS));
        store.update(cx, |s, cx| s.bootstrap(cx));

        let (app, vcx) =
            cx.add_window_view(|window, cx| OmacalApp::new(store.clone(), None, window, cx));
        pump_until(vcx, "bootstrap", |cx| {
            let s = store.read(cx);
            s.settings.is_some()
                && s.status.is_some()
                && s.week.is_some()
                && !s.calendars.is_empty()
        });
        vcx.run_until_parked();
        (store, app, vcx)
    }

    fn teardown_seeded_app(vcx: &mut VisualTestContext, rt: &tokio::runtime::Runtime) {
        vcx.run_until_parked();
        for win in vcx.windows() {
            let _ = vcx.update_window(win, |_, w, _| w.remove_window());
        }
        for _ in 0..8 {
            vcx.run_until_parked();
            rt.block_on(tokio::task::yield_now());
            std::thread::sleep(Duration::from_millis(3));
        }
        vcx.run_until_parked();
    }

    fn pump_until(
        vcx: &mut VisualTestContext,
        label: &str,
        mut pred: impl FnMut(&gpui::App) -> bool,
    ) {
        for _ in 0..1200 {
            vcx.run_until_parked();
            if vcx.read(|cx| pred(cx)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("timed out waiting for UI condition: {label}");
    }

    fn send_key(vcx: &mut VisualTestContext, key: &str) {
        let win = vcx.windows()[0];
        vcx.dispatch_keystroke(
            win,
            Keystroke {
                modifiers: Modifiers::none(),
                key: key.to_string(),
                key_char: (key.len() == 1).then(|| key.to_string()),
            },
        );
        vcx.run_until_parked();
    }

    fn right_click(vcx: &mut VisualTestContext, pos: gpui::Point<Pixels>) {
        vcx.simulate_mouse_down(pos, MouseButton::Right, Modifiers::none());
        vcx.simulate_mouse_up(pos, MouseButton::Right, Modifiers::none());
        vcx.run_until_parked();
    }

    fn has_popover(store: &Entity<CalendarStore>, cx: &gpui::App) -> bool {
        store
            .read(cx)
            .overlays
            .iter()
            .any(|l| matches!(l, OverlayLayer::EventPopover(_)))
    }

    fn has_form(store: &Entity<CalendarStore>, cx: &gpui::App) -> bool {
        store
            .read(cx)
            .overlays
            .iter()
            .any(|l| matches!(l, OverlayLayer::EventForm(_)))
    }

    fn has_move_confirm(store: &Entity<CalendarStore>, cx: &gpui::App) -> bool {
        store
            .read(cx)
            .overlays
            .iter()
            .any(|l| matches!(l, OverlayLayer::MoveConfirm(_)))
    }

    fn find_editable_event_pos(
        vcx: &mut VisualTestContext,
        store: &Entity<CalendarStore>,
        slots: &[&'static str],
        container_selector: Option<&'static str>,
    ) -> gpui::Point<Pixels> {
        let clip = container_selector.and_then(|s| vcx.debug_bounds(s));
        for &sel in slots {
            let Some(b) = vcx.debug_bounds(sel) else {
                continue;
            };
            let pos = b.center();
            if let Some(c) = clip {
                if pos.y < c.origin.y || pos.y > c.bottom() {
                    continue;
                }
            }
            vcx.simulate_click(pos, Modifiers::none());
            pump_until(vcx, sel, |cx| has_popover(store, cx));
            let can_edit = vcx.read(|cx| {
                store.read(cx).overlays.iter().any(|l| {
                    matches!(l, OverlayLayer::EventPopover(p) if p.detail.can_edit)
                })
            });
            send_key(vcx, "escape");
            if can_edit {
                return pos;
            }
        }
        panic!("no editable visible event found in {:?}", slots);
    }

    #[gpui::test]
    fn renders_all_five_views_and_filmstrip_with_seeded_demo(cx: &mut gpui::TestAppContext) {
        let rt = new_rt();
        let _tok = rt.enter();
        let (store, _app, vcx) = setup_seeded_app(cx, &rt);

        // Week view (default)
        assert!(vcx.debug_bounds("week-grid-root").is_some());

        // 1 -> Day view
        send_key(vcx, "1");
        pump_until(vcx, "day-view", |cx| store.read(cx).view == View::Day && store.read(cx).week.is_some());
        assert!(vcx.debug_bounds("week-grid-root").is_some());

        // 2 -> Week view
        send_key(vcx, "2");
        pump_until(vcx, "week-view", |cx| store.read(cx).view == View::Week);
        assert!(vcx.debug_bounds("week-grid-root").is_some());

        // 3 -> Month view
        send_key(vcx, "3");
        pump_until(vcx, "month-view", |cx| {
            store.read(cx).view == View::Month && store.read(cx).month.is_some()
        });
        assert!(vcx.debug_bounds("month-grid-root").is_some());

        // 4 -> Year view
        send_key(vcx, "4");
        pump_until(vcx, "year-view", |cx| {
            store.read(cx).view == View::Year && store.read(cx).year.is_some()
        });
        assert!(vcx.debug_bounds("year-grid-root").is_some());

        // 5 -> BigYear view; pressing f on BigYear is a no-op because !is_listable()
        send_key(vcx, "5");
        pump_until(vcx, "bigyear-view", |cx| {
            store.read(cx).view == View::BigYear && store.read(cx).big_year.is_some()
        });
        assert!(vcx.debug_bounds("big-year-ribbon-root").is_some());
        send_key(vcx, "f");
        assert!(!vcx.read(|cx| store.read(cx).filmstrip_mode));

        // 2 + f -> Filmstrip populated from Week
        send_key(vcx, "2");
        pump_until(vcx, "week-before-filmstrip", |cx| store.read(cx).view == View::Week && store.read(cx).week.is_some());
        send_key(vcx, "f");
        assert!(vcx.read(|cx| store.read(cx).filmstrip_mode));
        assert!(vcx.debug_bounds("filmstrip-root").is_some());

        // Empty Filmstrip shows "Nothing scheduled." placeholder
        store.update(vcx, |s, cx| {
            s.anchor_ms = MON_MS + 3650 * DAY_MS;
            s.load_active_view(cx);
        });
        pump_until(vcx, "empty-filmstrip", |cx| {
            store
                .read(cx)
                .week
                .as_ref()
                .is_some_and(|w| w.days.iter().all(|d| d.events.is_empty()) && w.all_day.is_empty())
        });
        assert!(vcx.debug_bounds("filmstrip-empty").is_some());
        teardown_seeded_app(vcx, &rt);
    }

    #[gpui::test]
    fn clicking_and_right_clicking_events_across_all_views(cx: &mut gpui::TestAppContext) {
        let rt = new_rt();
        let _tok = rt.enter();
        let (store, _app, vcx) = setup_seeded_app(cx, &rt);

        // 1. WeekGrid timed event click -> EventPopover, right-click -> EventForm
        const WEEK_EV_SLOTS: [&str; 12] = [
            "week-ev-0-0",
            "week-ev-1-0",
            "week-ev-2-0",
            "week-ev-3-0",
            "week-ev-4-0",
            "week-ev-0-1",
            "week-ev-1-1",
            "week-ev-2-1",
            "week-ev-3-1",
            "week-ev-4-1",
            "week-ev-5-0",
            "week-ev-6-0",
        ];
        store.update(vcx, |s, cx| {
            s.visible_hours.fit = true;
            cx.notify();
        });
        vcx.run_until_parked();
        let target_week_pos = find_editable_event_pos(vcx, &store, &WEEK_EV_SLOTS, None);
        vcx.simulate_click(target_week_pos, Modifiers::none());
        pump_until(vcx, "week-open", |cx| has_popover(&store, cx));
        send_key(vcx, "escape");
        right_click(vcx, target_week_pos);
        pump_until(vcx, "week-right-edit", |cx| has_form(&store, cx));
        send_key(vcx, "escape");

        // 2. AllDayBand chip click -> EventPopover
        let allday_b = vcx
            .debug_bounds("allday-chip-0")
            .expect("allday-chip-0 rendered in demo week");
        vcx.simulate_click(allday_b.center(), Modifiers::none());
        pump_until(vcx, "allday-open", |cx| has_popover(&store, cx));
        send_key(vcx, "escape");

        // 3. MonthGrid chip/bar click -> EventPopover, right-click -> EventForm
        send_key(vcx, "3");
        pump_until(vcx, "month-load", |cx| {
            store.read(cx).view == View::Month && store.read(cx).month.is_some()
        });
        const MONTH_SLOTS: [&str; 22] = [
            "month-timed-7-0",
            "month-timed-7-1",
            "month-timed-8-0",
            "month-timed-8-1",
            "month-timed-9-0",
            "month-timed-9-1",
            "month-timed-10-0",
            "month-timed-10-1",
            "month-timed-11-0",
            "month-timed-11-1",
            "month-timed-14-0",
            "month-timed-15-0",
            "month-timed-16-0",
            "month-timed-17-0",
            "month-bar-0-0",
            "month-bar-1-0",
            "month-bar-1-1",
            "month-bar-2-0",
            "month-bar-2-1",
            "month-bar-3-0",
            "month-bar-4-0",
            "month-bar-0-1",
        ];
        let month_pos = find_editable_event_pos(vcx, &store, &MONTH_SLOTS, None);
        vcx.simulate_click(month_pos, Modifiers::none());
        pump_until(vcx, "month-open", |cx| has_popover(&store, cx));
        send_key(vcx, "escape");
        right_click(vcx, month_pos);
        pump_until(vcx, "month-right-edit", |cx| has_form(&store, cx));
        send_key(vcx, "escape");

        // 4. BigYearRibbon pill click -> EventPopover, right-click -> EventForm, legend click toggles
        send_key(vcx, "5");
        pump_until(vcx, "bigyear-load", |cx| {
            store.read(cx).view == View::BigYear && store.read(cx).big_year.is_some()
        });
        const BY_PILL_SLOTS: [&str; 14] = [
            "by-pill-0-0",
            "by-pill-1-0",
            "by-pill-2-0",
            "by-pill-3-0",
            "by-pill-4-0",
            "by-pill-5-0",
            "by-pill-6-0",
            "by-pill-7-0",
            "by-pill-8-0",
            "by-pill-9-0",
            "by-pill-10-0",
            "by-pill-11-0",
            "by-pill-12-0",
            "by-pill-13-0",
        ];
        let by_pos = find_editable_event_pos(vcx, &store, &BY_PILL_SLOTS, None);
        vcx.simulate_click(by_pos, Modifiers::none());
        pump_until(vcx, "bigyear-open", |cx| has_popover(&store, cx));
        send_key(vcx, "escape");
        right_click(vcx, by_pos);
        pump_until(vcx, "bigyear-right-edit", |cx| has_form(&store, cx));
        send_key(vcx, "escape");

        let leg0 = vcx
            .debug_bounds("by-legend-0")
            .expect("BigYear calendar legend rendered");
        let was_sel = vcx.read(|cx| store.read(cx).calendars[0].selected);
        vcx.simulate_click(leg0.center(), Modifiers::none());
        pump_until(vcx, "bigyear-legend-off", |cx| store.read(cx).calendars[0].selected != was_sel);
        vcx.simulate_click(leg0.center(), Modifiers::none());
        pump_until(vcx, "bigyear-legend-on", |cx| store.read(cx).calendars[0].selected == was_sel);

        // 5. Filmstrip row click -> EventPopover, right-click -> EventForm
        send_key(vcx, "2");
        pump_until(vcx, "week-for-filmstrip", |cx| store.read(cx).view == View::Week && store.read(cx).week.is_some());
        send_key(vcx, "f");
        vcx.run_until_parked();
        const FILM_SLOTS: [&str; 12] = [
            "film-row-0-0",
            "film-row-0-1",
            "film-row-0-2",
            "film-row-1-0",
            "film-row-1-1",
            "film-row-1-2",
            "film-row-2-0",
            "film-row-2-1",
            "film-row-3-0",
            "film-row-3-1",
            "film-row-4-0",
            "film-row-4-1",
        ];
        let film_pos = find_editable_event_pos(vcx, &store, &FILM_SLOTS, None);
        vcx.simulate_click(film_pos, Modifiers::none());
        pump_until(vcx, "film-open", |cx| has_popover(&store, cx));
        send_key(vcx, "escape");
        right_click(vcx, film_pos);
        pump_until(vcx, "film-right-edit", |cx| has_form(&store, cx));
        send_key(vcx, "escape");
        teardown_seeded_app(vcx, &rt);
    }

    #[gpui::test]
    fn month_and_year_day_clicks_switch_to_day_view_and_drag_guards_hold(
        cx: &mut gpui::TestAppContext,
    ) {
        let rt = new_rt();
        let _tok = rt.enter();
        let (store, _app, vcx) = setup_seeded_app(cx, &rt);

        // Clicking day number in MonthGrid jumps to Day view at that day
        send_key(vcx, "3");
        pump_until(vcx, "month-nav", |cx| {
            store.read(cx).view == View::Month && store.read(cx).month.is_some()
        });
        let aug_mon_day = vcx
            .debug_bounds("month-day-7")
            .expect("month-day-7 (2026-08-03 Mon) rendered");
        let expected_month_aug3 = vcx.read(|cx| {
            store
                .read(cx)
                .effective_visible_month()
                .expect("month loaded")
                .rows[1]
                .cells[0]
                .start_ms
        });
        vcx.simulate_click(aug_mon_day.center(), Modifiers::none());
        pump_until(vcx, "month-day-click", |cx| store.read(cx).view == View::Day);
        assert_eq!(vcx.read(|cx| store.read(cx).anchor_ms), expected_month_aug3);

        // Clicking day cell in YearGrid jumps to Day view at that day
        send_key(vcx, "4");
        pump_until(vcx, "year-nav", |cx| {
            store.read(cx).view == View::Year && store.read(cx).year.is_some()
        });
        let year_aug3 = vcx
            .debug_bounds("year-day-7-2")
            .expect("year-day-7-2 (Aug 3) rendered");
        let expected_year_aug3 = vcx.read(|cx| {
            store
                .read(cx)
                .year
                .as_ref()
                .expect("year loaded")
                .months[7]
                .days[2]
                .start_ms
        });
        vcx.simulate_click(year_aug3.center(), Modifiers::none());
        pump_until(vcx, "year-day-click", |cx| store.read(cx).view == View::Day);
        assert_eq!(vcx.read(|cx| store.read(cx).anchor_ms), expected_year_aug3);

        // Keyboard `t` resets pan/today and increments reveal_now_request
        let prev_reveal = vcx.read(|cx| store.read(cx).reveal_now_request);
        send_key(vcx, "t");
        assert_eq!(vcx.read(|cx| store.read(cx).week_pan_days), 0);
        assert!(vcx.read(|cx| store.read(cx).reveal_now_request) > prev_reveal);

        // Re-anchor on seeded demo week with full day visible before WeekGrid drag/keyboard checks
        let aug3_noon = MON_MS + 12 * 3_600_000;
        store.update(vcx, |s, cx| {
            let aug3 = crate::ui::views::local_day_start_ms(aug3_noon, &s.tz());
            s.week = None;
            s.anchor_ms = aug3;
            s.keyboard_cursor = day_cursor(aug3);
            s.visible_hours.fit = true;
            s.switch_view(View::Week);
            s.load_active_view(cx);
        });
        pump_until(vcx, "reanchor-week", |cx| {
            store.read(cx).view == View::Week
                && store.read(cx).week.as_ref().is_some_and(|w| {
                    w.days
                        .iter()
                        .any(|d| d.start_ms <= aug3_noon && aug3_noon < d.end_ms)
                        && w.days.iter().any(|d| !d.events.is_empty())
                })
        });
        vcx.run_until_parked();
        vcx.run_until_parked();
        const WEEK_SLOTS: [&str; 8] = [
            "week-ev-0-0",
            "week-ev-1-0",
            "week-ev-2-0",
            "week-ev-3-0",
            "week-ev-4-0",
            "week-ev-0-1",
            "week-ev-1-1",
            "week-ev-2-1",
        ];
        let body_clip = vcx.debug_bounds("week-grid-body");
        let mut guard_center = None;
        for sel in WEEK_SLOTS {
            let Some(b) = vcx.debug_bounds(sel) else {
                continue;
            };
            if let Some(clip) = body_clip {
                if b.center().y < clip.origin.y || b.center().y > clip.bottom() {
                    continue;
                }
            }
            vcx.simulate_click(b.center(), Modifiers::none());
            pump_until(vcx, sel, |cx| has_popover(&store, cx));
            let needs_confirm = vcx.read(|cx| {
                store.read(cx).overlays.iter().any(|l| {
                    matches!(
                        l,
                        OverlayLayer::EventPopover(p)
                            if p.detail.can_edit
                                && (p.detail.is_recurring || !p.detail.attendees.is_empty())
                    )
                })
            });
            send_key(vcx, "escape");
            if needs_confirm {
                guard_center = Some(b.center());
                break;
            }
        }
        let pos = guard_center.expect("demo week has an editable recurring or guest event");
        // Zero-distance mouse_down + mouse_up behaves as a click (opens EventPopover),
        // never triggering MoveConfirm or a move mutation.
        vcx.simulate_mouse_down(pos, MouseButton::Left, Modifiers::none());
        vcx.simulate_mouse_up(pos, MouseButton::Left, Modifiers::none());
        pump_until(vcx, "noop-drop-popover", |cx| has_popover(&store, cx));
        assert!(
            !vcx.read(|cx| has_move_confirm(&store, cx)),
            "zero-delta drop must not open MoveConfirm"
        );
        send_key(vcx, "escape");
        assert!(!vcx.read(|cx| store.read(cx).has_overlays()));

        // Real drag (+64px downward) opens MoveConfirm
        let dest = gpui::point(pos.x, pos.y + px(64.0));
        vcx.simulate_mouse_down(pos, MouseButton::Left, Modifiers::none());
        vcx.simulate_mouse_move(dest, Some(MouseButton::Left), Modifiers::none());
        vcx.simulate_mouse_up(dest, MouseButton::Left, Modifiers::none());
        pump_until(vcx, "drag-move-confirm", |cx| has_move_confirm(&store, cx));
        send_key(vcx, "escape");
        assert!(!vcx.read(|cx| store.read(cx).has_overlays()));

        // Keyboard cursor `w` steps day, `j` selects next event, and `o` opens EventPopover
        send_key(vcx, "w");
        assert!(vcx.read(|cx| store.read(cx).keyboard_active));
        send_key(vcx, "j");
        assert!(vcx.read(|cx| store.read(cx).keyboard_cursor.event_id.is_some()));
        send_key(vcx, "o");
        pump_until(vcx, "kbd-open-popover", |cx| has_popover(&store, cx));
        send_key(vcx, "escape");
        teardown_seeded_app(vcx, &rt);
    }

    fn send_key_with(vcx: &mut VisualTestContext, key: &str, key_char: Option<&str>, modifiers: Modifiers) {
        let win = vcx.windows()[0];
        vcx.dispatch_keystroke(
            win,
            Keystroke {
                modifiers,
                key: key.to_string(),
                key_char: key_char.map(str::to_string),
            },
        );
        vcx.run_until_parked();
    }

    fn debug_bounds_dyn(vcx: &mut VisualTestContext, sel: String) -> Option<Bounds<Pixels>> {
        vcx.debug_bounds(Box::leak(sel.into_boxed_str()))
    }

    fn secondary_mods(vcx: &VisualTestContext) -> Modifiers {
        vcx.read(Modifiers::secondary_key)
    }

    #[gpui::test]
    fn gpui_tasks_sidebar_workflows(cx: &mut gpui::TestAppContext) {
        let rt = new_rt();
        let _tok = rt.enter();
        let (store, app, vcx) = setup_seeded_app(cx, &rt);

        // Press X (Shift+x) to open TasksSidebar
        send_key_with(vcx, "x", Some("X"), Modifiers::shift());
        pump_until(vcx, "tasks-sidebar-open", |cx| {
            store.read(cx).tasks_open
        });
        assert!(vcx.debug_bounds("tasks-sidebar-root").is_some());
        assert!(vcx.debug_bounds("tasks-resize-handle").is_some());

        // Keyboard resize on resize handle
        let before_w = vcx.read(|cx| store.read(cx).tasks_width);
        let handle_b = vcx.debug_bounds("tasks-resize-handle").unwrap();
        vcx.simulate_click(handle_b.center(), Modifiers::none());
        send_key(vcx, "right");
        let after_w = vcx.read(|cx| store.read(cx).tasks_width);
        assert!(after_w > before_w, "before={before_w} after={after_w}");

        // Create a local task list and a new task, then toggle completion
        store.update(vcx, |s, cx| {
            s.create_local_task_list(cx);
        });
        pump_until(vcx, "local-task-list-created", |cx| {
            store.read(cx).task_lists.iter().any(|l| l.local)
        });
        let target_cal = vcx
            .read(|cx| store.read(cx).task_lists.first().map(|l| l.calendar_id))
            .unwrap();
        store.update(vcx, |s, cx| {
            s.create_task(target_cal, "Buy coffee filters".into(), None, None, None, cx);
        });
        pump_until(vcx, "created-task-present", |cx| {
            store
                .read(cx)
                .tasks
                .iter()
                .any(|t| t.summary == "Buy coffee filters" && !t.completed)
        });
        let task_id = vcx
            .read(|cx| {
                store
                    .read(cx)
                    .tasks
                    .iter()
                    .find(|t| t.summary == "Buy coffee filters")
                    .map(|t| t.id)
            })
            .unwrap();
        assert!(debug_bounds_dyn(vcx, format!("tasks-row-{task_id}")).is_some());

        // Click task checkbox to complete it
        let chk_b = debug_bounds_dyn(vcx, format!("tasks-check-{task_id}"))
            .expect("task checkbox rendered");
        vcx.simulate_click(chk_b.center(), Modifiers::none());
        pump_until(vcx, "task-completed", |cx| {
            store
                .read(cx)
                .tasks
                .iter()
                .find(|t| t.id == task_id)
                .is_some_and(|t| t.completed)
        });

        // Verify resolve_task_landing maps onto WeekGrid coordinates cleanly
        let view_b = vcx.read(|cx| app.read(cx).active_view_bounds.get());
        let drop_pt = gpui::point(
            view_b.origin.x + px(140.0),
            view_b.origin.y + px(180.0),
        );
        let landing = vcx.read(|cx| app.read(cx).resolve_task_landing(drop_pt, cx));
        assert!(landing.is_some());

        // Toggle TasksSidebar closed with X
        send_key_with(vcx, "x", Some("X"), Modifiers::shift());
        assert!(!vcx.read(|cx| store.read(cx).tasks_open));
        teardown_seeded_app(vcx, &rt);
    }

    #[gpui::test]
    fn gpui_quick_event_nlp_create_and_continue(cx: &mut gpui::TestAppContext) {
        let rt = new_rt();
        let _tok = rt.enter();
        let (store, _app, vcx) = setup_seeded_app(cx, &rt);

        // Press q to open QuickEventModal
        send_key(vcx, "q");
        pump_until(vcx, "quick-event-open", |cx| {
            store
                .read(cx)
                .overlays
                .iter()
                .any(|o| matches!(o, OverlayLayer::QuickEventModal { .. }))
        });
        assert!(vcx.debug_bounds("quick-event-dialog").is_some());

        // Type NLP line and submit with Enter -> dispatches create via pending_queue
        vcx.simulate_input("Design Sync 2026-08-05 2pm-3pm at Studio");
        vcx.run_until_parked();
        assert!(vcx.debug_bounds("quick-event-preview").is_some());
        send_key_with(vcx, "enter", None, Modifiers::none());
        pump_until(vcx, "quick-event-dispatched", |cx| {
            let s = store.read(cx);
            !s.overlays
                .iter()
                .any(|o| matches!(o, OverlayLayer::QuickEventModal { .. }))
                && s.reopen_draft.as_ref().is_some_and(|d| {
                    d.title == "Design Sync" && d.location == "Studio"
                })
        });

        // Reopen Quick Add, type, and Continue editing into EventForm
        send_key(vcx, "q");
        pump_until(vcx, "quick-event-reopen", |cx| {
            store
                .read(cx)
                .overlays
                .iter()
                .any(|o| matches!(o, OverlayLayer::QuickEventModal { .. }))
        });
        vcx.simulate_input("Lunch Friday 12pm");
        vcx.run_until_parked();
        let cont_b = vcx
            .debug_bounds("quick-event-continue")
            .expect("continue button rendered");
        vcx.simulate_click(cont_b.center(), Modifiers::none());
        pump_until(vcx, "continue-to-event-form", |cx| has_form(&store, cx));
        let prefilled = vcx.read(|cx| {
            store.read(cx).overlays.iter().find_map(|o| match o {
                OverlayLayer::EventForm(req) => Some(req.value.title.clone()),
                _ => None,
            })
        });
        assert_eq!(prefilled.as_deref(), Some("Lunch"));
        send_key(vcx, "escape");
        teardown_seeded_app(vcx, &rt);
    }

    #[gpui::test]
    fn gpui_search_overlay_navigation(cx: &mut gpui::TestAppContext) {
        let rt = new_rt();
        let _tok = rt.enter();
        let (store, _app, vcx) = setup_seeded_app(cx, &rt);

        send_key(vcx, "/");
        pump_until(vcx, "search-overlay-open", |cx| {
            store
                .read(cx)
                .overlays
                .iter()
                .any(|o| matches!(o, OverlayLayer::SearchOverlay))
        });
        assert!(vcx.debug_bounds("search-overlay-dialog").is_some());

        vcx.simulate_input("Excitel");
        pump_until(vcx, "search-results-arrived", |cx| {
            store
                .read(cx)
                .last_search_results
                .as_ref()
                .is_some_and(|r| !r.events.is_empty())
        });
        vcx.run_until_parked();
        assert!(vcx.debug_bounds("search-hit-0").is_some());

        // Navigate down to first hit and press Enter -> closes SearchOverlay and opens EventPopover
        send_key(vcx, "down");
        send_key(vcx, "enter");
        pump_until(vcx, "search-jumped-to-popover", |cx| {
            let s = store.read(cx);
            !s.overlays
                .iter()
                .any(|o| matches!(o, OverlayLayer::SearchOverlay))
                && s.overlays
                    .iter()
                    .any(|o| matches!(o, OverlayLayer::EventPopover(_)))
        });
        send_key(vcx, "escape");
        teardown_seeded_app(vcx, &rt);
    }

    #[gpui::test]
    fn gpui_command_palette_workflows(cx: &mut gpui::TestAppContext) {
        let rt = new_rt();
        let _tok = rt.enter();
        let (store, _app, vcx) = setup_seeded_app(cx, &rt);

        // Open CommandPalette with Cmd/Ctrl+K
        let sec = secondary_mods(vcx);
        send_key_with(vcx, "k", Some("k"), sec);
        pump_until(vcx, "palette-open", |cx| {
            store
                .read(cx)
                .overlays
                .iter()
                .any(|o| matches!(o, OverlayLayer::CommandPalette))
        });
        assert!(vcx.debug_bounds("command-palette-dialog").is_some());

        // Filter to Month view and execute
        vcx.simulate_input("month");
        vcx.run_until_parked();
        assert!(vcx.debug_bounds("palette-opt-0").is_some());
        send_key(vcx, "enter");
        pump_until(vcx, "palette-switched-month", |cx| {
            store.read(cx).view == View::Month
                && !store
                    .read(cx)
                    .overlays
                    .iter()
                    .any(|o| matches!(o, OverlayLayer::CommandPalette))
        });

        // Reopen palette, enter calendar sub-list, toggle a calendar
        send_key_with(vcx, "k", Some("k"), sec);
        pump_until(vcx, "palette-reopen", |cx| {
            store
                .read(cx)
                .overlays
                .iter()
                .any(|o| matches!(o, OverlayLayer::CommandPalette))
        });
        vcx.simulate_input("show or hide a calendar");
        vcx.run_until_parked();
        send_key(vcx, "enter");
        vcx.run_until_parked();
        assert!(
            vcx.read(|cx| {
                store
                    .read(cx)
                    .overlays
                    .iter()
                    .any(|o| matches!(o, OverlayLayer::CommandPalette))
            }),
            "selecting calendar sub-list keeps CommandPalette open"
        );
        send_key(vcx, "escape");
        teardown_seeded_app(vcx, &rt);
    }

    #[gpui::test]
    fn gpui_event_popover_form_save_confirm(cx: &mut gpui::TestAppContext) {
        let rt = new_rt();
        let _tok = rt.enter();
        let (store, _app, vcx) = setup_seeded_app(cx, &rt);

        // Anchor on seeded demo week and locate an editable recurring or guest event
        let aug3_noon = MON_MS + 12 * 3_600_000;
        store.update(vcx, |s, cx| {
            let aug3 = crate::ui::views::local_day_start_ms(aug3_noon, &s.tz());
            s.week = None;
            s.anchor_ms = aug3;
            s.visible_hours.fit = true;
            s.switch_view(View::Week);
            s.load_active_view(cx);
        });
        pump_until(vcx, "week-ready", |cx| {
            store.read(cx).week.as_ref().is_some_and(|w| {
                w.days.iter().any(|d| !d.events.is_empty())
            })
        });
        vcx.run_until_parked();

        const SLOTS: [&str; 8] = [
            "week-ev-0-0",
            "week-ev-1-0",
            "week-ev-2-0",
            "week-ev-3-0",
            "week-ev-4-0",
            "week-ev-0-1",
            "week-ev-1-1",
            "week-ev-2-1",
        ];
        let body_clip = vcx.debug_bounds("week-grid-body");
        let mut opened = false;
        for sel in SLOTS {
            let Some(b) = vcx.debug_bounds(sel) else {
                continue;
            };
            if let Some(clip) = body_clip {
                if b.center().y < clip.origin.y || b.center().y > clip.bottom() {
                    continue;
                }
            }
            vcx.simulate_click(b.center(), Modifiers::none());
            pump_until(vcx, sel, |cx| has_popover(&store, cx));
            let guarded = vcx.read(|cx| {
                let s = store.read(cx);
                s.overlays.iter().any(|l| {
                    matches!(
                        l,
                        OverlayLayer::EventPopover(p)
                            if p.detail.can_edit
                                && s.calendars.iter().any(|c| c.id == p.detail.calendar_id && c.provider == "google")
                                && p.detail.attendees.iter().any(|a| !a.is_self)
                    )
                })
            });
            if guarded {
                opened = true;
                break;
            }
            send_key(vcx, "escape");
        }
        assert!(opened, "demo week must expose a guarded editable event");
        assert!(vcx.debug_bounds("event-popover-card").is_some());

        // Press `e` in EventPopover -> opens EventForm
        send_key(vcx, "e");
        pump_until(vcx, "form-opened", |cx| has_form(&store, cx));
        assert!(vcx.debug_bounds("event-form-dialog").is_some());

        // Modify title and press Cmd/Ctrl+Enter -> opens SaveConfirm over EventForm
        vcx.simulate_input(" (edited)");
        vcx.run_until_parked();
        let sec = secondary_mods(vcx);
        send_key_with(vcx, "enter", None, sec);
        pump_until(vcx, "save-confirm-opened", |cx| {
            store
                .read(cx)
                .overlays
                .iter()
                .any(|o| matches!(o, OverlayLayer::SaveConfirm(_)))
        });
        assert!(vcx.debug_bounds("save-confirm-dialog").is_some());

        // Confirm SaveConfirm -> commits update and closes both SaveConfirm and EventForm
        let confirm_b = vcx
            .debug_bounds("save-confirm-confirm")
            .expect("save confirm primary button");
        vcx.simulate_click(confirm_b.center(), Modifiers::none());
        pump_until(vcx, "save-confirmed", |cx| {
            let s = store.read(cx);
            !s.has_overlays() && s.write_error.is_some()
        });
        teardown_seeded_app(vcx, &rt);
    }

    #[gpui::test]
    fn gpui_invite_tray_workflows(cx: &mut gpui::TestAppContext) {
        let rt = new_rt();
        let _tok = rt.enter();
        let (store, _app, vcx) = setup_seeded_app(cx, &rt);

        // Insert a future needsAction invite into SQLite so pending_invites(now_ms) returns it
        let backend = vcx
            .read(|cx| store.read(cx).backend.clone())
            .expect("backend present");
        let cal_id = vcx
            .read(|cx| store.read(cx).calendars[0].id);
        let fut_start = crate::now_ms() + 3_600_000;
        rt.block_on(omacal_store::upsert_event(
            &backend.state.pool,
            &omacal_store::StoredEvent {
                id: 0,
                calendar_id: cal_id,
                google_id: "future-invite-test".into(),
                summary: Some("Future Sync Invite".into()),
                location: None,
                start_utc: fut_start,
                end_utc: fut_start + 1_800_000,
                start_tz: "UTC".into(),
                end_tz: "UTC".into(),
                is_all_day: false,
                recurrence: None,
                recurring_event_id: None,
                original_start_utc: None,
                status: "confirmed".into(),
                self_response: Some("needsAction".into()),
                conference_uri: None,
                color_hex: None,
                calendar_timezone: "UTC".into(),
                description: None,
                etag: None,
                sequence: 0,
                organizer_email: Some("alex@example.com".into()),
                guests_can_modify: false,
                transparency: "opaque".into(),
                visibility: "default".into(),
                attendees: vec![
                    omacal_store::Attendee {
                        email: "demo@omacal.local".into(),
                        display_name: Some("Demo".into()),
                        response_status: "needsAction".into(),
                        optional: false,
                        is_self: true,
                        comment: None,
                        additional_guests: 0,
                    },
                    omacal_store::Attendee {
                        email: "alex@example.com".into(),
                        display_name: Some("Alex".into()),
                        response_status: "accepted".into(),
                        optional: false,
                        is_self: false,
                        comment: None,
                        additional_guests: 0,
                    },
                ],
                reminders: Default::default(),
                calendar_default_reminders: Vec::new(),
            },
        ))
        .unwrap();

        store.update(vcx, |s, cx| s.refresh_invites(cx));
        pump_until(vcx, "invites-loaded", |cx| {
            !store.read(cx).invites.is_empty()
        });
        let first_inv_id = vcx.read(|cx| store.read(cx).invites[0].id);

        store.update(vcx, |s, cx| {
            s.push_overlay(OverlayLayer::InviteTray);
            cx.notify();
        });
        vcx.run_until_parked();
        assert!(vcx.debug_bounds("invite-tray-dialog").is_some());
        assert!(debug_bounds_dyn(vcx, format!("invite-row-{first_inv_id}")).is_some());
        assert!(debug_bounds_dyn(vcx, format!("invite-yes-{first_inv_id}")).is_some());

        // Click the Dismiss button on InviteTray -> removes invite from list
        let dismiss_b = debug_bounds_dyn(vcx, format!("invite-dismiss-{first_inv_id}"))
            .expect("invite dismiss button rendered");
        vcx.simulate_click(dismiss_b.center(), Modifiers::none());
        pump_until(vcx, "invite-dismissed", |cx| {
            !store.read(cx).invites.iter().any(|i| i.id == first_inv_id)
        });

        // Open ShortcutSheet via `?` after closing InviteTray
        send_key(vcx, "escape");
        assert!(!vcx.read(|cx| store.read(cx).has_overlays()));
        send_key_with(vcx, "/", Some("?"), Modifiers::shift());
        pump_until(vcx, "shortcut-sheet-open", |cx| {
            store
                .read(cx)
                .overlays
                .iter()
                .any(|o| matches!(o, OverlayLayer::ShortcutSheet))
        });
        assert!(vcx.debug_bounds("shortcut-sheet-dialog").is_some());
        send_key(vcx, "escape");
        teardown_seeded_app(vcx, &rt);
    }
}
