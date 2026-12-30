use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Instant;

use gpui::prelude::FluentBuilder;
use gpui::{
    canvas, div, px, relative, AnyElement, App, Bounds, Context, Entity, FocusHandle, Focusable,
    FontWeight, Hsla, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Point, Render, ScrollDelta, ScrollEvent,
    ScrollHandle, SharedString, StatefulInteractiveElement, Styled, Subscription, Window,
};
use jiff::tz::TimeZone;
use omacal_core::{Lane, Placed};

use crate::backend::commands::{DayColumn, UiEvent, WeekPayload};
use crate::backend::settings::DateFormat;
use crate::ui::components::{Checkbox, PriorityMarks, WeatherGlyph};
use crate::ui::logic::daylayout::{
    hour_px_fitting, lay_out_day, scroll_top_keeping, Interval, VisibleHours,
};
use crate::ui::logic::drag::{
    began_drag, cols_moved, edge_at, has_resize_edges, span_for_move_in, span_for_resize_in,
    sweep_ask_in, Rect, ResizeEdge, Span, SweepAsk, DRAG_THRESHOLD_PX, RESIZE_EDGE_PX, SNAP_MS,
};
use crate::ui::logic::eventform::{
    contains_placement, date_of_in, is_unsaved, ColorSegment, FormGhost,
};
use crate::ui::logic::filmstrip::NOW_VIEWPORT_FRACTION;
use crate::ui::logic::format::{
    format_clock_in, format_temp, gutter_label, offerable_calendar_id, calendar_color,
    weather_by_date, weather_date_key_in, weather_freshness, zone_abbrev, zone_gutter_label,
    zoned_at,
};
use crate::ui::logic::keyboardnav::cursor_names_event;
use crate::ui::logic::taskchips::{task_chips_in, TaskChip};
use crate::ui::logic::weekwindow::{
    decay_step, filter_weekends_in, momentum_begun, momentum_tail, pack_band_lanes, page_target,
    pan_commit, resist, settle_target, skip_weekend_start_in, slice_week, spring_at, spring_plan,
    velocity_of, velocity_of_at, visible_index, DecayRun, PanSample, SettleOpts, BAND_ROWS,
    FLICK_MIN_PX_PER_MS, FLING_MIN_V, NO_DECAY, RESIST_PX_PER_MS, STRONG_SWIPE_MIN_PX,
    STRONG_SWIPE_PX_PER_MS,
};
use crate::ui::state::CalendarStore;
use crate::ui::theme_gpui::{color_mix_srgb, parse_hex_rgba, with_alpha};

use super::all_day_band::{render_all_day_band, AllDayBandCallbacks, AllDayBandProps};
use super::event_block::{
    render_event_block, EventBlockCallbacks, EventBlockProps, EventDragPreview,
};
use super::{
    active_form_ghost, handle_day_pick, local_day_start_ms, move_occurrence,
    open_new_all_day_over, open_new_event_at, open_occurrence, open_weather_popover,
    rect_from_bounds_or, update_form_draft_span,
};

const TASK_ROW_CAP: usize = 3;
const TASK_PIN_PX: f32 = 20.0;
const ALL_DAY_GHOST_MS: i64 = 30 * 60_000;
const PAN_GAIN: f64 = 2.0;
const PAN_LULL_MS: u64 = 120;
const INITIAL_VIEWPORT_FRACTION: f64 = 1.0 / 3.0;

#[derive(Clone)]
struct EventDrag {
    event: UiEvent,
    origin_x: f64,
    origin_y: f64,
    col_height: f64,
    col_width: f64,
    day_ms: i64,
    day_count: usize,
    origin: Span,
    edge: Option<ResizeEdge>,
    moving: bool,
    landed: Option<Span>,
    preview: Option<EventDragPreview>,
    anchor: Rect,
}

#[derive(Clone)]
struct SweepState {
    day_start_ms: i64,
    day_index: usize,
    col_height: f64,
    col_width: f64,
    origin_x: f64,
    origin_y: f64,
    from_frac: f64,
    client_x: f64,
    client_y: f64,
    sweeping: bool,
    ask: Option<SweepAsk>,
}

#[derive(Clone)]
struct DraftDrag {
    origin_x: f64,
    origin_y: f64,
    col_height: f64,
    col_width: f64,
    day_ms: i64,
    day_count: usize,
    edge: Option<ResizeEdge>,
    origin: Span,
    moving: bool,
}

#[derive(Clone)]
struct TaskRowDrag {
    chip: TaskChip,
    from_ms: i64,
    origin_x: f64,
    col_width: f64,
    cols: i64,
    moving: bool,
}

#[derive(Clone)]
struct TaskPinDrag {
    chip: TaskChip,
    origin_x: f64,
    origin_y: f64,
    col_height: f64,
    col_width: f64,
    day_ms: i64,
    day_count: usize,
    moving: bool,
    landed_ms: i64,
    top_delta_pct: f64,
    dx_px: f32,
}

struct PinItem {
    chip: TaskChip,
    placed: Placed,
}

struct HoverContext {
    day_ms: i64,
    idx: usize,
    peers: Vec<usize>,
    segments: Vec<ColorSegment>,
    copy_hover_lane: Option<(f32, f32)>,
}

type BoundsCellMap = Rc<RefCell<HashMap<(i64, i64, i64), Rc<Cell<Bounds<Pixels>>>>>>;
type RightPressCellMap = Rc<RefCell<HashMap<(i64, i64, i64), Rc<Cell<Option<Point<Pixels>>>>>>>;
type EmptyRightPressCell = Rc<Cell<Option<(i64, Point<Pixels>)>>>;

struct ScrollSyncArgs<'a> {
    visible_week: &'a WeekPayload,
    drawn_start: u8,
    drawn_end: u8,
    visible_hours: VisibleHours,
    drawn_px: f64,
    reveal_req: u64,
    now_ms: i64,
    tz: &'a TimeZone,
}

pub struct WeekGrid {
    store: Entity<CalendarStore>,
    focus_handle: FocusHandle,
    body_scroll: ScrollHandle,
    body_bounds: Rc<Cell<Bounds<Pixels>>>,
    col_bounds: Rc<RefCell<HashMap<i64, Bounds<Pixels>>>>,
    tcell_bounds: Rc<RefCell<HashMap<i64, Bounds<Pixels>>>>,
    block_bounds: BoundsCellMap,
    right_press_cells: RightPressCellMap,
    empty_right_press: EmptyRightPressCell,
    allday_right_press: super::RightPressCell,

    band_expanded: bool,
    tasks_open_days: HashSet<String>,
    ticking_tasks: HashSet<i64>,

    fit_hour_px: Option<f64>,
    applied_hour_px: f64,
    zoom_anchor_y: Option<f64>,
    has_scrolled: bool,
    handled_reveal_now: u64,
    last_fit_setting: bool,

    hovered_occurrence: Option<(i64, i64, i64)>,
    hovered_copy_idx: Option<usize>,
    alt_held: bool,
    dragged_not_clicked: bool,
    swept_all_day_frac: Option<f64>,
    had_form_preview: bool,

    drag: Option<EventDrag>,
    sweep: Option<SweepState>,
    draft_drag: Option<DraftDrag>,
    task_drag: Option<TaskRowDrag>,
    pin_drag: Option<TaskPinDrag>,

    // Horizontal wheel pan state
    pan_days: f64,
    pan_active: bool,
    pan_handed: i64,
    pan_col_width: f64,
    pan_samples: Vec<PanSample>,
    pan_decay: DecayRun,
    pan_run_peak_v: f64,
    pan_settling: bool,
    pan_align_start: Option<f64>,
    pan_lull_gen: u64,
    pan_lanes: Vec<Lane>,
    pan_hidden: Vec<usize>,
    pan_epoch: Instant,
    pan_tail_at: f64,
    pan_tail_sign: f64,
    pan_tail_abs: f64,
    pan_touch_active: bool,

    bench_paint_slot: Option<Rc<Cell<(u64, Instant)>>>,

    _sub: Subscription,
}

impl WeekGrid {
    pub fn new(store: Entity<CalendarStore>, cx: &mut Context<Self>) -> Self {
        let initial_px = store.read(cx).hour_px;
        let initial_fit = store.read(cx).visible_hours.fit;
        let initial_reveal = store.read(cx).reveal_now_request;
        let sub = cx.observe(&store, |_this, _store, cx| {
            cx.notify();
        });
        Self {
            store,
            focus_handle: cx.focus_handle(),
            body_scroll: ScrollHandle::new(),
            body_bounds: Rc::new(Cell::new(Bounds::default())),
            col_bounds: Rc::new(RefCell::new(HashMap::new())),
            tcell_bounds: Rc::new(RefCell::new(HashMap::new())),
            block_bounds: Rc::new(RefCell::new(HashMap::new())),
            right_press_cells: Rc::new(RefCell::new(HashMap::new())),
            empty_right_press: Rc::new(Cell::new(None)),
            allday_right_press: Rc::new(Cell::new(None)),
            band_expanded: false,
            tasks_open_days: HashSet::new(),
            ticking_tasks: HashSet::new(),
            fit_hour_px: None,
            applied_hour_px: initial_px,
            zoom_anchor_y: None,
            has_scrolled: false,
            handled_reveal_now: initial_reveal,
            last_fit_setting: initial_fit,
            hovered_occurrence: None,
            hovered_copy_idx: None,
            alt_held: false,
            dragged_not_clicked: false,
            swept_all_day_frac: None,
            had_form_preview: false,
            drag: None,
            sweep: None,
            draft_drag: None,
            task_drag: None,
            pin_drag: None,
            pan_days: 0.0,
            pan_active: false,
            pan_handed: 0,
            pan_col_width: 0.0,
            pan_samples: Vec::new(),
            pan_decay: NO_DECAY,
            pan_run_peak_v: 0.0,
            pan_settling: false,
            pan_align_start: None,
            pan_lull_gen: 0,
            pan_lanes: Vec::new(),
            pan_hidden: Vec::new(),
            pan_epoch: Instant::now(),
            pan_tail_at: 0.0,
            pan_tail_sign: 0.0,
            pan_tail_abs: 0.0,
            pan_touch_active: false,
            bench_paint_slot: None,
            _sub: sub,
        }
    }

    pub fn set_bench_paint_slot(&mut self, slot: Rc<Cell<(u64, Instant)>>) {
        self.bench_paint_slot = Some(slot);
    }

    pub fn bench_scroll_step(&mut self, delta_y: f32, cx: &mut Context<Self>) -> (f32, f32) {
        let cur_y = f32::from(self.body_scroll.offset().y);
        let max_down = f32::from(self.body_scroll.max_offset().y).max(0.0);
        let next_y = if max_down > 0.0 {
            (cur_y + delta_y).clamp(-max_down, 0.0)
        } else {
            cur_y
        };
        self.body_scroll.set_offset(gpui::point(px(0.0), px(next_y)));
        cx.notify();
        (next_y, max_down)
    }

    pub fn has_active_gesture(&self) -> bool {
        self.drag.as_ref().is_some_and(|d| d.moving)
            || self.sweep.as_ref().is_some_and(|s| s.sweeping)
            || self.draft_drag.as_ref().is_some_and(|dd| dd.moving)
            || self.task_drag.as_ref().is_some_and(|td| td.moving)
            || self.pin_drag.as_ref().is_some_and(|pd| pd.moving)
    }

    pub fn cancel_active_gesture(&mut self, cx: &mut Context<Self>) -> bool {
        let mut canceled = false;
        if let Some(d) = self.drag.take() {
            if d.moving {
                self.dragged_not_clicked = true;
                canceled = true;
            }
        }
        if let Some(s) = self.sweep.take() {
            if s.sweeping {
                self.dragged_not_clicked = true;
                canceled = true;
            }
        }
        if let Some(dd) = self.draft_drag.take() {
            if dd.moving {
                update_form_draft_span(&self.store, dd.origin.start_ms, dd.origin.end_ms, cx);
                canceled = true;
            }
        }
        if let Some(td) = self.task_drag.take() {
            if td.moving {
                canceled = true;
            }
        }
        if let Some(pd) = self.pin_drag.take() {
            if pd.moving {
                canceled = true;
            }
        }
        if canceled {
            cx.notify();
        }
        canceled
    }

    pub fn fit_again(&mut self, cx: &mut Context<Self>) {
        self.fit_hour_px = None;
        self.has_scrolled = false;
        cx.notify();
    }

    pub fn zoom_fitted(&mut self, dir: i8, drawn_px: f64, cx: &mut Context<Self>) {
        use crate::ui::logic::daylayout::hour_px_stepped;
        self.fit_hour_px = Some(hour_px_stepped(drawn_px, dir));
        cx.notify();
    }

    pub fn set_fitted_hour_px(&mut self, next: Option<f64>, cx: &mut Context<Self>) {
        self.fit_hour_px = next;
        cx.notify();
    }

    pub fn current_fitted_hour_px(&self) -> Option<f64> {
        self.fit_hour_px
    }

    pub fn current_drawn_px(&self, visible_hours: VisibleHours, store_hour_px: f64) -> f64 {
        self.effective_drawn_px(visible_hours, store_hour_px)
    }

    pub fn set_zoom_anchor_y(&mut self, y: Option<f64>) {
        self.zoom_anchor_y = y;
    }

    fn effective_drawn_px(&self, visible_hours: VisibleHours, store_hour_px: f64) -> f64 {
        if !visible_hours.fit {
            return store_hour_px;
        }
        if let Some(px) = self.fit_hour_px {
            return px;
        }
        let body_h = f32::from(self.body_bounds.get().size.height) as f64;
        if body_h <= 20.0 {
            return store_hour_px;
        }
        hour_px_fitting(
            (body_h - 8.0).max(40.0),
            f64::from(visible_hours.span_hours()),
        )
    }

    fn filtered_and_visible(
        &self,
        week: &WeekPayload,
        is_day_view: bool,
        hide_weekends: bool,
        visible_start_ms: Option<i64>,
        visible_days: Option<usize>,
        tz: &TimeZone,
    ) -> (WeekPayload, usize, usize, WeekPayload) {
        let filtered = if hide_weekends && !is_day_view {
            filter_weekends_in(week, tz)
        } else {
            week.clone()
        };
        let eff_start = if hide_weekends && !is_day_view {
            visible_start_ms.map(|ms| skip_weekend_start_in(&week.days, ms, tz))
        } else {
            visible_start_ms
        };
        let fallback_start = filtered.days.first().map(|d| d.start_ms).unwrap_or(0);
        let vis = visible_index(&filtered.days, eff_start.unwrap_or(fallback_start));
        let vis_start = vis.unwrap_or(0);

        let visible_count = if vis.is_none() {
            filtered.days.len()
        } else if !hide_weekends || is_day_view {
            visible_days.unwrap_or(filtered.days.len())
        } else {
            let raw_vis = visible_index(&week.days, eff_start.unwrap_or(fallback_start)).unwrap_or(0);
            let raw_cnt = visible_days.unwrap_or(week.days.len());
            week.days
                .iter()
                .skip(raw_vis)
                .take(raw_cnt)
                .filter(|d| {
                    let wd = zoned_at(d.start_ms, tz).weekday();
                    !matches!(
                        wd,
                        jiff::civil::Weekday::Saturday | jiff::civil::Weekday::Sunday
                    )
                })
                .count()
        };

        let band_rows = if self.band_expanded {
            usize::MAX
        } else {
            BAND_ROWS
        };
        let visible_week = slice_week(&filtered, vis_start, visible_count, band_rows);
        (filtered, vis_start, visible_count, visible_week)
    }

    fn hour_frac(day: &DayColumn, h: u8, tz: &TimeZone) -> f64 {
        if h >= 24 {
            return 1.0;
        }
        let ms = Self::hour_ms(day.start_ms, h, tz);
        let span = (day.end_ms - day.start_ms).max(1) as f64;
        ((ms - day.start_ms) as f64 / span).clamp(0.0, 1.0)
    }

    fn hour_ms(day_start_ms: i64, h: u8, tz: &TimeZone) -> i64 {
        let z = zoned_at(day_start_ms, tz);
        let (date, hour) = if h >= 24 {
            (z.date().tomorrow().unwrap_or(z.date()), (h % 24) as i8)
        } else {
            (z.date(), h as i8)
        };
        date.at(hour, 0, 0, 0)
            .to_zoned(tz.clone())
            .map_or(day_start_ms + i64::from(h) * 3_600_000, |t| {
                t.timestamp().as_millisecond()
            })
    }

    fn crop_for(day: &DayColumn, drawn_start: u8, drawn_end: u8, tz: &TimeZone) -> (f64, f64) {
        let start = Self::hour_frac(day, drawn_start, tz);
        let end = Self::hour_frac(day, drawn_end, tz);
        if end > start {
            (start, end - start)
        } else {
            let s = f64::from(drawn_start) / 24.0;
            let span = (f64::from(drawn_end.saturating_sub(drawn_start).max(1)) / 24.0).min(1.0);
            (s, span)
        }
    }

    fn slot_at(&self, day: &DayColumn, click_y: Pixels, col_bounds: Bounds<Pixels>, tz: &TimeZone) -> i64 {
        let top = f32::from(col_bounds.origin.y) as f64;
        let h = (f32::from(col_bounds.size.height) as f64).max(1.0);
        let frac = (((f32::from(click_y) as f64) - top) / h).clamp(0.0, 1.0);
        let span = (day.end_ms - day.start_ms).max(1) as f64;
        let ms = day.start_ms + (frac * span).round() as i64;
        let z = zoned_at(ms, tz);
        let snapped_min = if z.minute() < 30 { 0 } else { 30 };
        z.date()
            .at(z.hour(), snapped_min, 0, 0)
            .to_zoned(tz.clone())
            .map_or(ms, |t| t.timestamp().as_millisecond())
    }

    fn settle_pan(&mut self, visible: usize, lift_v: Option<f64>, window: &mut Window, cx: &mut Context<Self>) {
        self.pan_lull_gen += 1;
        if self.pan_col_width <= 0.0 {
            self.pan_days = 0.0;
            self.pan_active = false;
            self.pan_handed = 0;
            self.pan_settling = false;
            cx.notify();
            return;
        }
        let x = self.pan_handed as f64 + self.pan_days;
        let t_ms = self.pan_epoch.elapsed().as_secs_f64() * 1000.0;
        let now_v = velocity_of_at(&self.pan_samples, t_ms, 100.0);
        let v = match lift_v {
            Some(lv) if lv.abs() > now_v.abs() => now_v.signum() * lv.abs(),
            _ => now_v,
        };
        self.pan_samples.clear();
        self.pan_tail_at = t_ms;

        let per_px = PAN_GAIN / self.pan_col_width;
        let target = settle_target(
            x,
            v,
            SettleOpts {
                page: visible.max(1) as f64,
                pager: false,
                min_v: (FLICK_MIN_PX_PER_MS * per_px).max(FLING_MIN_V),
                strong_v: Some(STRONG_SWIPE_PX_PER_MS * per_px),
                strong_x: Some(STRONG_SWIPE_MIN_PX * per_px),
                tau: None,
                align: self.pan_align_start,
            },
        );
        let plan = spring_plan(x, target, v);
        let started = Instant::now();
        self.pan_settling = true;
        let gen = self.pan_lull_gen;
        let entity = cx.entity();
        schedule_pan_step(entity, plan, started, gen, window);
    }

    fn handle_pan_wheel(&mut self, ev: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        if ev.touch_phase == gpui::TouchPhase::Started {
            self.pan_touch_active = true;
        } else if ev.touch_phase == gpui::TouchPhase::Ended {
            self.pan_touch_active = false;
        }
        if ev.modifiers.secondary(cx) {
            return;
        }
        let (dx, dy) = match ev.delta {
            ScrollDelta::Pixels(p) => (f32::from(p.x) as f64, f32::from(p.y) as f64),
            ScrollDelta::Lines(l) => (f64::from(l.x) * 24.0, f64::from(l.y) * 24.0),
        };
        let sideways = dx.abs() > dy.abs();
        let tracking = self.pan_active && !self.pan_settling;
        let t_ms = self.pan_epoch.elapsed().as_secs_f64() * 1000.0;
        if self.pan_settling {
            if ev.touch_phase != gpui::TouchPhase::Started
                && (ev.touch_phase == gpui::TouchPhase::Ended
                    || momentum_tail(self.pan_tail_sign, self.pan_tail_abs, self.pan_tail_at, dx, t_ms))
            {
                self.pan_tail_at = t_ms;
                if dx != 0.0 {
                    self.pan_tail_abs = dx.abs();
                }
                cx.stop_propagation();
                return;
            }
        }
        if !sideways && !tracking {
            return;
        }
        cx.stop_propagation();

        let (visible, pan_align, is_day) = {
            let s = self.store.read(cx);
            let is_day = s.view == crate::ui::logic::views::View::Day;
            let visible = if is_day {
                1usize
            } else if s.week_starts_today {
                usize::from(s.week_view_days)
            } else {
                7usize
            };
            let align = if !is_day && !s.week_starts_today {
                Some(s.pan_align_columns() as f64)
            } else {
                None
            };
            (visible, align, is_day)
        };
        let _ = is_day;

        if ev.touch_phase == gpui::TouchPhase::Ended && tracking {
            self.pan_tail_at = t_ms;
            if dx != 0.0 {
                self.pan_tail_sign = dx.signum();
                self.pan_tail_abs = dx.abs();
            }
            self.settle_pan(visible, None, window, cx);
            return;
        }

        if !tracking {
            let col_w = self
                .col_bounds
                .borrow()
                .values()
                .next()
                .map(|b| f32::from(b.size.width) as f64)
                .unwrap_or(0.0);
            self.pan_col_width = if col_w > 1.0 {
                col_w
            } else {
                (f32::from(self.body_bounds.get().size.width) as f64 - 44.0)
                    / (visible.max(1) as f64)
            };
            self.pan_settling = false;
            self.pan_handed = 0;
            self.pan_samples.clear();
            self.pan_align_start = pan_align;
            self.pan_decay = NO_DECAY;
            self.pan_run_peak_v = 0.0;
            self.cancel_active_gesture(cx);
        }

        if self.pan_col_width <= 1.0 {
            return;
        }

        if !self.pan_active {
            if let Some(week) = self.store.read(cx).effective_week() {
                let s = self.store.read(cx);
                let (filtered, vis_start, vis_count, _) = self.filtered_and_visible(
                    &week,
                    s.view == crate::ui::logic::views::View::Day,
                    s.hide_weekends,
                    Some(if s.view == crate::ui::logic::views::View::Day {
                        s.anchor_ms
                    } else {
                        s.panned_week_start_ms()
                    }),
                    Some(visible),
                    &s.tz(),
                );
                let band_rows = if self.band_expanded {
                    usize::MAX
                } else {
                    BAND_ROWS
                };
                let (lanes, hidden) =
                    pack_band_lanes(&filtered.all_day, vis_start, vis_count, true, band_rows);
                self.pan_lanes = lanes;
                self.pan_hidden = hidden;
            }
        }
        self.pan_active = true;

        let mut days = (dx * PAN_GAIN) / self.pan_col_width;
        self.pan_tail_at = t_ms;
        if dx != 0.0 {
            self.pan_tail_sign = dx.signum();
            self.pan_tail_abs = dx.abs();
        }
        self.pan_samples.push(PanSample { t: t_ms, days });
        if self.pan_samples.len() > 12 {
            self.pan_samples.remove(0);
        }
        let speed = velocity_of(&self.pan_samples, 100.0).abs();
        if days != 0.0 && speed * self.pan_col_width / PAN_GAIN >= RESIST_PX_PER_MS {
            let x = self.pan_handed as f64 + self.pan_days;
            days = resist(
                x,
                days,
                page_target(x, days.signum(), visible as f64, self.pan_align_start),
            );
        }

        self.pan_days += days;
        let (shift, rest) = pan_commit(self.pan_days);
        if shift != 0 {
            self.pan_days = rest;
            self.pan_handed -= shift;
            self.store.update(cx, |s, cx| {
                s.pan_view(shift);
                s.load_active_view(cx);
            });
        }

        self.pan_decay = decay_step(self.pan_decay, dx);
        self.pan_run_peak_v = if self.pan_decay.n == 0 {
            speed
        } else {
            self.pan_run_peak_v.max(speed)
        };
        let per_px = PAN_GAIN / self.pan_col_width;
        let strong = self.pan_run_peak_v >= STRONG_SWIPE_PX_PER_MS * per_px
            && (self.pan_handed as f64 + self.pan_days).abs() >= STRONG_SWIPE_MIN_PX * per_px;
        if !self.pan_touch_active && momentum_begun(self.pan_decay) && strong {
            self.settle_pan(visible, Some(self.pan_run_peak_v), window, cx);
            return;
        }

        self.pan_lull_gen += 1;
        if !self.pan_touch_active {
            let gen = self.pan_lull_gen;
            let entity = cx.entity();
            cx.spawn_in(window, async move |_this, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(PAN_LULL_MS))
                    .await;
                let _ = cx.update(|window, cx| {
                    entity.update(cx, |grid, cx| {
                        if grid.pan_active
                            && !grid.pan_settling
                            && !grid.pan_touch_active
                            && grid.pan_lull_gen == gen
                        {
                            grid.settle_pan(visible, None, window, cx);
                        }
                    });
                });
            })
            .detach();
        }
        cx.notify();
    }

    fn sync_scroll_and_zoom(&mut self, args: ScrollSyncArgs<'_>, window: &mut Window) {
        let ScrollSyncArgs {
            visible_week,
            drawn_start,
            drawn_end,
            visible_hours,
            drawn_px,
            reveal_req,
            now_ms,
            tz,
        } = args;
        let span_hours = f64::from(drawn_end.saturating_sub(drawn_start).max(1));
        let visible_height = drawn_px.round() * span_hours;
        let body_h = f32::from(self.body_bounds.get().size.height) as f64;

        // Turning fit on/off resets fit_hour_px and re-scrolls to top of fitted range
        if visible_hours.fit != self.last_fit_setting {
            self.last_fit_setting = visible_hours.fit;
            self.fit_hour_px = None;
            if visible_hours.fit {
                self.has_scrolled = false;
            }
        }

        // Rescale scroll position smoothly when hour height zooms
        if (drawn_px - self.applied_hour_px).abs() > 1e-3 {
            if body_h > 0.0 {
                let current_top = (-f32::from(self.body_scroll.offset().y) as f64).max(0.0);
                let anchor_y = self
                    .zoom_anchor_y
                    .unwrap_or(if visible_hours.fit { 0.0 } else { body_h / 2.0 });
                let next_top = scroll_top_keeping(current_top, anchor_y, self.applied_hour_px, drawn_px);
                self.body_scroll
                    .set_offset(gpui::point(px(0.0), px(-(next_top as f32))));
            }
            self.applied_hour_px = drawn_px;
            self.zoom_anchor_y = None;
        }

        let reveal_requested = reveal_req != self.handled_reveal_now;
        let today = visible_week
            .days
            .iter()
            .find(|d| now_ms >= d.start_ms && now_ms < d.end_ms);

        if reveal_requested && today.is_none() && self.has_scrolled {
            return;
        }
        if !reveal_requested && self.has_scrolled {
            return;
        }
        if body_h <= 10.0 || visible_week.days.is_empty() {
            // Re-run once bounds settle
            window.invalidate_character_coordinates();
            return;
        }

        let gutter_day = visible_week
            .days
            .iter()
            .find(|d| d.end_ms - d.start_ms == 86_400_000)
            .unwrap_or(&visible_week.days[0]);

        let target_top = if visible_hours.fit {
            Self::hour_frac(gutter_day, visible_hours.start, tz) * visible_height
        } else {
            let ref_day = today.unwrap_or(gutter_day);
            let full_frac = if let Some(tday) = today {
                (now_ms - tday.start_ms) as f64 / (tday.end_ms - tday.start_ms).max(1) as f64
            } else {
                Self::hour_frac(gutter_day, 8, tz)
            };
            let (crop_start, crop_span) = Self::crop_for(ref_day, drawn_start, drawn_end, tz);
            let frac = ((full_frac - crop_start) / crop_span.max(1e-6)).clamp(0.0, 1.0);
            let vp_frac = if reveal_requested {
                NOW_VIEWPORT_FRACTION
            } else {
                INITIAL_VIEWPORT_FRACTION
            };
            (frac * visible_height - body_h * vp_frac).max(0.0)
        };

        self.body_scroll
            .set_offset(gpui::point(px(0.0), px(-(target_top as f32))));
        self.has_scrolled = true;
        if reveal_requested {
            self.handled_reveal_now = reveal_req;
        }
    }

    fn handle_mouse_move(
        &mut self,
        ev: &MouseMoveEvent,
        rendered_days: &[DayColumn],
        tz: &TimeZone,
        cx: &mut Context<Self>,
    ) {
        self.alt_held = ev.modifiers.alt;

        if let Some(ref mut d) = self.drag {
            if ev.pressed_button != Some(MouseButton::Left) {
                self.drag = None;
                cx.notify();
                return;
            }
            let dx = (f32::from(ev.position.x) as f64) - d.origin_x;
            let dy = (f32::from(ev.position.y) as f64) - d.origin_y;
            if !d.moving && !began_drag(dx, dy, DRAG_THRESHOLD_PX) {
                return;
            }
            d.moving = true;
            let dy_frac = if d.col_height == 0.0 {
                0.0
            } else {
                dy / d.col_height
            };
            let cols = if d.edge.is_some() {
                0
            } else {
                cols_moved(dx, d.col_width)
            };
            let landed = match d.edge {
                Some(edge) => {
                    span_for_resize_in(d.origin, edge, dy_frac, d.day_ms, SNAP_MS, tz)
                }
                None => span_for_move_in(
                    d.origin,
                    dy_frac,
                    d.day_ms,
                    d.day_count,
                    cols,
                    SNAP_MS,
                    tz,
                ),
            };
            let vertical = match d.edge {
                Some(_) => landed,
                None => span_for_move_in(d.origin, dy_frac, d.day_ms, d.day_count, 0, SNAP_MS, tz),
            };
            d.landed = Some(landed);
            let was_ms = (d.origin.end_ms - d.origin.start_ms) as f64;
            let day_f = d.day_ms.max(1) as f64;
            d.preview = Some(EventDragPreview {
                top_delta_pct: ((vertical.start_ms - d.origin.start_ms) as f64 / day_f) * 100.0,
                height_delta_pct: (((vertical.end_ms - vertical.start_ms) as f64 - was_ms)
                    / day_f)
                    * 100.0,
                dx_px: (cols as f64 * d.col_width) as f32,
            });
            cx.notify();
            return;
        }

        if let Some(ref mut s) = self.sweep {
            if ev.pressed_button != Some(MouseButton::Left) {
                self.sweep = None;
                cx.notify();
                return;
            }
            let dx = (f32::from(ev.position.x) as f64) - s.origin_x;
            let dy = (f32::from(ev.position.y) as f64) - s.origin_y;
            if !s.sweeping && !began_drag(dx, dy, DRAG_THRESHOLD_PX) {
                return;
            }
            s.sweeping = true;
            s.client_x = f32::from(ev.position.x) as f64;
            s.client_y = f32::from(ev.position.y) as f64;
            let to_frac = if s.col_height == 0.0 {
                0.0
            } else {
                s.from_frac + dy / s.col_height
            };
            let day_pairs: Vec<(i64, i64)> = rendered_days
                .iter()
                .map(|d| (d.start_ms, d.end_ms))
                .collect();
            s.ask = sweep_ask_in(
                &day_pairs,
                s.day_index,
                cols_moved(dx, s.col_width),
                s.from_frac,
                to_frac,
                SNAP_MS,
                tz,
            );
            cx.notify();
            return;
        }

        if let Some(ref mut dd) = self.draft_drag {
            if ev.pressed_button != Some(MouseButton::Left) {
                self.draft_drag = None;
                cx.notify();
                return;
            }
            let dx = (f32::from(ev.position.x) as f64) - dd.origin_x;
            let dy = (f32::from(ev.position.y) as f64) - dd.origin_y;
            if !dd.moving && !began_drag(dx, dy, DRAG_THRESHOLD_PX) {
                return;
            }
            dd.moving = true;
            let dy_frac = if dd.col_height == 0.0 {
                0.0
            } else {
                dy / dd.col_height
            };
            let cols = if dd.edge.is_some() {
                0
            } else {
                cols_moved(dx, dd.col_width)
            };
            let landed = match dd.edge {
                Some(edge) => {
                    span_for_resize_in(dd.origin, edge, dy_frac, dd.day_ms, SNAP_MS, tz)
                }
                None => span_for_move_in(
                    dd.origin,
                    dy_frac,
                    dd.day_ms,
                    dd.day_count,
                    cols,
                    SNAP_MS,
                    tz,
                ),
            };
            update_form_draft_span(&self.store, landed.start_ms, landed.end_ms, cx);
            return;
        }

        if let Some(ref mut td) = self.task_drag {
            if ev.pressed_button != Some(MouseButton::Left) {
                self.task_drag = None;
                cx.notify();
                return;
            }
            let dx = (f32::from(ev.position.x) as f64) - td.origin_x;
            if !td.moving && !began_drag(dx, 0.0, DRAG_THRESHOLD_PX) {
                return;
            }
            td.moving = true;
            td.cols = cols_moved(dx, td.col_width);
            cx.notify();
            return;
        }

        if let Some(ref mut pd) = self.pin_drag {
            if ev.pressed_button != Some(MouseButton::Left) {
                self.pin_drag = None;
                cx.notify();
                return;
            }
            let dx = (f32::from(ev.position.x) as f64) - pd.origin_x;
            let dy = (f32::from(ev.position.y) as f64) - pd.origin_y;
            if !pd.moving && !began_drag(dx, dy, DRAG_THRESHOLD_PX) {
                return;
            }
            pd.moving = true;
            let dy_frac = if pd.col_height == 0.0 {
                0.0
            } else {
                dy / pd.col_height
            };
            let cols = cols_moved(dx, pd.col_width);
            let origin = Span {
                start_ms: pd.chip.due_ms,
                end_ms: pd.chip.due_ms,
            };
            pd.landed_ms =
                span_for_move_in(origin, dy_frac, pd.day_ms, pd.day_count, cols, SNAP_MS, tz)
                    .start_ms;
            let vert =
                span_for_move_in(origin, dy_frac, pd.day_ms, pd.day_count, 0, SNAP_MS, tz)
                    .start_ms;
            pd.top_delta_pct =
                ((vert - pd.chip.due_ms) as f64 / pd.day_ms.max(1) as f64) * 100.0;
            pd.dx_px = (cols as f64 * pd.col_width) as f32;
            cx.notify();
            return;
        }

        // Hover tracking across packed column slots
        if ev.pressed_button.is_none() {
            let mut next_hover = None;
            let col_map = self.col_bounds.borrow();
            for day in rendered_days {
                if let Some(bounds) = col_map.get(&day.start_ms) {
                    if bounds.contains(&ev.position) {
                        let w = (f32::from(bounds.size.width) as f64).max(1.0);
                        let h = (f32::from(bounds.size.height) as f64).max(1.0);
                        let x = ((f32::from(ev.position.x) as f64) - f32::from(bounds.origin.x) as f64) / w;
                        let y = ((f32::from(ev.position.y) as f64) - f32::from(bounds.origin.y) as f64) / h;
                        let current_idx = self.hovered_occurrence.and_then(|(hd, hid, hstart)| {
                            (hd == day.start_ms)
                                .then(|| {
                                    day.events
                                        .iter()
                                        .position(|e| e.id == hid && e.start_ms == hstart)
                                })
                                .flatten()
                        });
                        let under: Vec<&Placed> = day
                            .placed
                            .iter()
                            .filter(|p| {
                                y >= f64::from(p.top) + 1.0 / h
                                    && y < f64::from(p.top + p.height) - 1.0 / h
                            })
                            .collect();
                        let current_p = current_idx
                            .and_then(|ci| under.iter().copied().find(|p| p.idx == ci));
                        let candidate = under.iter().copied().find(|p| {
                            let cols = f64::from(p.columns.max(1));
                            let c = f64::from(p.column);
                            x >= c / cols && x < (c + 1.0) / cols
                        });
                        let keep_shared = current_p.is_some_and(|cur| {
                            day.events
                                .get(cur.idx)
                                .is_some_and(|e| e.copies.len() > 1)
                                && candidate.is_some_and(|cand| !contains_placement(cur, cand))
                        });
                        let chosen = if keep_shared {
                            current_p
                        } else {
                            candidate.or(current_p)
                        };
                        if let Some(p) = chosen {
                            if let Some(event) = day.events.get(p.idx) {
                                next_hover = Some((day.start_ms, event.id, event.start_ms));
                            }
                        }
                        break;
                    }
                }
            }
            if next_hover != self.hovered_occurrence {
                self.hovered_occurrence = next_hover;
                self.hovered_copy_idx = None;
                cx.notify();
            }
        }
    }

    fn handle_mouse_up(
        &mut self,
        rendered_days: &[DayColumn],
        tz: &TimeZone,
        cx: &mut Context<Self>,
    ) {
        if let Some(d) = self.drag.take() {
            self.dragged_not_clicked = d.moving;
            let landed = d.landed.unwrap_or(d.origin);
            let changed = landed.start_ms != d.origin.start_ms || landed.end_ms != d.origin.end_ms;
            if changed {
                move_occurrence(
                    &self.store,
                    d.event,
                    landed.start_ms,
                    landed.end_ms,
                    d.anchor,
                    cx,
                );
            }
            cx.notify();
            return;
        }

        if let Some(s) = self.sweep.take() {
            self.dragged_not_clicked = s.sweeping;
            if let Some(ask) = s.ask {
                match ask {
                    SweepAsk::AllDay {
                        first_day_ms,
                        last_day_ms,
                    } => {
                        self.swept_all_day_frac = Some(s.from_frac);
                        open_new_all_day_over(&self.store, first_day_ms, last_day_ms, cx);
                    }
                    SweepAsk::Timed { start_ms, end_ms } => {
                        open_new_event_at(&self.store, start_ms, Some(end_ms), cx);
                    }
                }
            }
            cx.notify();
            return;
        }

        if self.draft_drag.take().is_some() {
            cx.notify();
            return;
        }

        if let Some(td) = self.task_drag.take() {
            if td.moving && td.cols != 0 {
                let day_starts: Vec<i64> = rendered_days.iter().map(|d| d.start_ms).collect();
                if let Some(i) = day_starts.iter().position(|&ms| ms == td.from_ms) {
                    let j = (i as i64 + td.cols).clamp(0, day_starts.len().saturating_sub(1) as i64)
                        as usize;
                    let target_day_ms = day_starts[j];
                    if target_day_ms != td.from_ms {
                        self.retime_task_day(td.chip.id, target_day_ms, tz, cx);
                    }
                }
            }
            cx.notify();
            return;
        }

        if let Some(pd) = self.pin_drag.take() {
            if pd.moving && pd.landed_ms != pd.chip.due_ms {
                self.retime_task_exact(pd.chip.id, pd.landed_ms, cx);
            }
            cx.notify();
        }
    }

    fn retime_task_day(&self, id: i64, target_day_ms: i64, tz: &TimeZone, cx: &mut Context<Self>) {
        let task = self
            .store
            .read(cx)
            .tasks
            .iter()
            .find(|t| t.id == id)
            .map(|t| {
                (
                    t.id,
                    t.summary.clone(),
                    t.due_ms,
                    t.due_all_day,
                    t.notes.clone(),
                    t.calendar_id,
                    t.priority,
                )
            });
        let Some((tid, summary, due_ms, due_all_day, notes, calendar_id, priority)) = task else {
            return;
        };
        let new_due_ms = if due_all_day {
            target_day_ms
        } else if let Some(prev) = due_ms {
            let pz = zoned_at(prev, tz);
            let td = zoned_at(target_day_ms, tz).date();
            td.at(pz.hour(), pz.minute(), pz.second(), 0)
                .to_zoned(tz.clone())
                .map_or(target_day_ms, |z| z.timestamp().as_millisecond())
        } else {
            target_day_ms
        };
        self.store.update(cx, |s, cx| {
            s.update_task(
                tid,
                summary,
                Some(new_due_ms),
                due_all_day,
                notes,
                Some(calendar_id),
                priority,
                cx,
            );
        });
    }

    fn retime_task_exact(&self, id: i64, due_ms: i64, cx: &mut Context<Self>) {
        let task = self
            .store
            .read(cx)
            .tasks
            .iter()
            .find(|t| t.id == id)
            .map(|t| (t.id, t.summary.clone(), t.notes.clone(), t.calendar_id, t.priority));
        let Some((tid, summary, notes, calendar_id, priority)) = task else {
            return;
        };
        self.store.update(cx, |s, cx| {
            s.update_task(
                tid,
                summary,
                Some(due_ms),
                false,
                notes,
                Some(calendar_id),
                priority,
                cx,
            );
        });
    }
}

fn schedule_pan_step(
    entity: Entity<WeekGrid>,
    plan: crate::ui::logic::weekwindow::SpringPlan,
    started: Instant,
    gen: u64,
    window: &mut Window,
) {
    window.on_next_frame(move |window, cx| {
        let mut keep_going = false;
        entity.update(cx, |grid, cx| {
            if !grid.pan_settling || grid.pan_lull_gen != gen {
                return;
            }
            let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
            let s = spring_at(plan, elapsed_ms);
            let (shift, rest) = pan_commit(s.x - grid.pan_handed as f64);
            if shift != 0 {
                grid.pan_handed -= shift;
                grid.store.update(cx, |st, cx| {
                    st.pan_view(shift);
                    st.load_active_view(cx);
                });
            }
            grid.pan_days = rest;
            if s.done {
                grid.pan_days = 0.0;
                grid.pan_handed = 0;
                grid.pan_settling = false;
                grid.pan_active = false;
            } else {
                keep_going = true;
            }
            cx.notify();
        });
        if keep_going {
            schedule_pan_step(entity, plan, started, gen, window);
        }
    });
}

impl Focusable for WeekGrid {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for WeekGrid {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (
            t,
            week_opt,
            is_day_view,
            anchor_ms,
            panned_week_start_ms,
            week_starts_today,
            week_view_days,
            hide_weekends,
            visible_hours,
            store_hour_px,
            time_format,
            temp_unit,
            tz,
            second_tz,
            weather,
            weather_stale,
            calendars,
            week_tasks,
            reveal_req,
            kbd_cursor,
            pending_responses_snap,
            form_preview,
            create_color,
        ) = {
            let s = self.store.read(cx);
            let is_day = s.view == crate::ui::logic::views::View::Day;
            let tz = s.tz();
            let now_ms = crate::now_ms();
            let wx_stale = s
                .weather
                .as_ref()
                .is_none_or(|w| weather_freshness(w.fetched_at, now_ms).1);
            let form_preview = active_form_ghost(s);
            let create_cal = offerable_calendar_id(s.default_calendar_id, &s.calendars);
            let create_col = calendar_color(create_cal, &s.calendars).map(str::to_string);
            let kbd = if s.keyboard_active {
                Some(s.keyboard_cursor)
            } else {
                None
            };
            let pr = (0..1)
                .map(|_| &s.pending_responses)
                .next()
                .unwrap();
            let _ = pr;
            (
                s.tokens.clone(),
                s.effective_week(),
                is_day,
                s.anchor_ms,
                s.panned_week_start_ms(),
                s.week_starts_today,
                s.week_view_days,
                s.hide_weekends,
                s.visible_hours,
                s.hour_px,
                s.time_format,
                s.temperature_unit,
                tz.clone(),
                s.second_timezone.clone(),
                s.weather.clone(),
                wx_stale,
                s.calendars.clone(),
                task_chips_in(&s.tasks, now_ms, &s.task_lists, &tz),
                s.reveal_now_request,
                kbd,
                {
                    // Capture pending RSVP responses for visible events
                    let mut map = HashMap::new();
                    if let Some(w) = s.effective_week() {
                        for d in &w.days {
                            for e in &d.events {
                                if let Some(ans) = s.pending_responses.pending_response(e.id, e.start_ms) {
                                    map.insert((e.id, e.start_ms), ans.as_str().to_string());
                                }
                            }
                        }
                    }
                    map
                },
                form_preview,
                create_col,
            )
        };

        if form_preview.is_some() {
            self.had_form_preview = true;
        } else if self.had_form_preview {
            self.had_form_preview = false;
            self.swept_all_day_frac = None;
        }

        let Some(week) = week_opt else {
            return div()
                .id("week-grid-loading")
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_size(t.scale.px(13.0))
                .text_color(Hsla::from(t.muted))
                .child("Loading…")
                .into_any_element();
        };

        let visible_start_ms = if is_day_view {
            Some(anchor_ms)
        } else {
            Some(panned_week_start_ms)
        };
        let visible_days_req = if is_day_view {
            Some(1usize)
        } else if week_starts_today {
            Some(usize::from(week_view_days))
        } else {
            Some(7usize)
        };

        let (mut filtered_week, vis_start, visible, visible_week) = self.filtered_and_visible(
            &week,
            is_day_view,
            hide_weekends,
            visible_start_ms,
            visible_days_req,
            &tz,
        );

        // Apply optimistic pending RSVP responses to day columns
        for d in &mut filtered_week.days {
            for e in &mut d.events {
                if let Some(resp) = pending_responses_snap.get(&(e.id, e.start_ms)) {
                    e.response = resp.clone();
                }
            }
        }

        let rendered_days: Vec<DayColumn> = if self.pan_active {
            filtered_week.days.clone()
        } else {
            filtered_week
                .days
                .iter()
                .skip(vis_start)
                .take(visible)
                .cloned()
                .collect()
        };
        let render_vis = if self.pan_active { vis_start } else { 0 };
        let drawn_px = self.effective_drawn_px(visible_hours, store_hour_px);
        let (drawn_start, drawn_end) = if visible_hours.fit {
            (0u8, 24u8)
        } else {
            (visible_hours.start, visible_hours.end)
        };
        let span_hours = f64::from(drawn_end.saturating_sub(drawn_start).max(1));
        let visible_height = drawn_px.round() * span_hours;

        let now_ms = crate::now_ms();
        let today_start = local_day_start_ms(now_ms, &tz);

        self.sync_scroll_and_zoom(
            ScrollSyncArgs {
                visible_week: &visible_week,
                drawn_start,
                drawn_end,
                visible_hours,
                drawn_px,
                reveal_req,
                now_ms,
                tz: &tz,
            },
            window,
        );

        let rendered_lanes: &[Lane] = if self.pan_active {
            &self.pan_lanes
        } else {
            &visible_week.all_day
        };
        let rendered_hidden: &[usize] = if self.pan_active {
            &self.pan_hidden
        } else {
            &visible_week.overflow
        };

        let gutter_width_px = if second_tz.is_some() { 104.0 } else { 44.0 };
        let primary_zone = self.store.read(cx).effective_timezone.clone();
        let wx_map = weather_by_date(weather.as_ref());

        let gutter_day = visible_week
            .days
            .iter()
            .find(|d| d.end_ms - d.start_ms == 86_400_000)
            .or_else(|| rendered_days.first());

        let cols_count = rendered_days.len().max(1);
        let track_width_pct = (cols_count as f32 / visible.max(1) as f32) * 100.0;
        let track_ml_pct = if self.pan_active {
            ((self.pan_days - render_vis as f64) / visible.max(1) as f64) as f32 * 100.0
        } else {
            0.0
        };

        let create_mode = self.sweep.is_some() || (self.alt_held && self.drag.is_none());

        // Partition tasks per day into timed pins (inside visible hours) vs row tasks
        let mut day_pin_tasks: HashMap<i64, Vec<TaskChip>> = HashMap::new();
        let mut day_row_tasks: HashMap<i64, Vec<TaskChip>> = HashMap::new();
        let mut any_row_tasks = false;

        for day in &rendered_days {
            let key = weather_date_key_in(day.start_ms, &tz);
            let (crop_start, crop_span) = Self::crop_for(day, drawn_start, drawn_end, &tz);
            let day_span = (day.end_ms - day.start_ms).max(1) as f64;
            let timed_all = week_tasks.timed.get(&key).cloned().unwrap_or_default();
            let mut pins = Vec::new();
            let mut unpinned = Vec::new();
            for chip in timed_all {
                let f = (chip.due_ms - day.start_ms) as f64 / day_span;
                if f >= crop_start && f < crop_start + crop_span {
                    pins.push(chip);
                } else {
                    unpinned.push(chip);
                }
            }
            let mut row_list = week_tasks.row.get(&key).cloned().unwrap_or_default();
            row_list.extend(unpinned);
            if !row_list.is_empty() {
                any_row_tasks = true;
            }
            day_pin_tasks.insert(day.start_ms, pins);
            day_row_tasks.insert(day.start_ms, row_list);
        }

        // Compute day layouts (events + timed task pins via `lay_out_day`)
        let mut day_layouts: HashMap<i64, (Vec<Placed>, Vec<PinItem>)> = HashMap::new();
        for day in &rendered_days {
            let chips = day_pin_tasks.get(&day.start_ms).cloned().unwrap_or_default();
            if chips.is_empty() {
                day_layouts.insert(day.start_ms, (day.placed.clone(), Vec::new()));
                continue;
            }
            let (crop_start, crop_span) = Self::crop_for(day, drawn_start, drawn_end, &tz);
            let day_ms = (day.end_ms - day.start_ms).max(1) as f64;
            let col_px = visible_height / crop_span.max(1e-6);
            let pin_ms = if col_px > 0.0 {
                ((f64::from(TASK_PIN_PX) / col_px) * day_ms).round() as i64
            } else {
                SNAP_MS
            };
            let last_ms = day.start_ms + ((crop_start + crop_span) * day_ms).round() as i64 - pin_ms;
            let mut spans: Vec<Interval> = day
                .events
                .iter()
                .map(|e| Interval {
                    start_ms: e.start_ms,
                    end_ms: e.end_ms,
                })
                .collect();
            for c in &chips {
                let s = c.due_ms.clamp(day.start_ms, last_ms.max(day.start_ms));
                spans.push(Interval {
                    start_ms: s,
                    end_ms: s + pin_ms,
                });
            }
            let all = lay_out_day(&spans, day.start_ms, day.end_ms);
            let n = day.events.len();
            let pins = chips
                .into_iter()
                .enumerate()
                .map(|(i, chip)| PinItem {
                    chip,
                    placed: all[n + i],
                })
                .collect();
            day_layouts.insert(day.start_ms, (all[..n].to_vec(), pins));
        }

        // Hover context for combined / overlapping cards
        let hover_ctx: Option<HoverContext> = if !create_mode && self.drag.is_none() {
            self.hovered_occurrence.and_then(|(hd, hid, hstart)| {
                let day = rendered_days.iter().find(|d| d.start_ms == hd)?;
                let placed = day_layouts
                    .get(&day.start_ms)
                    .map(|(p, _)| p.as_slice())
                    .unwrap_or(&day.placed);
                let active_idx = day
                    .events
                    .iter()
                    .position(|e| e.id == hid && e.start_ms == hstart)?;
                let active = placed.iter().find(|p| p.idx == active_idx)?;
                let peers: Vec<&Placed> = placed
                    .iter()
                    .filter(|p| contains_placement(active, p))
                    .collect();
                let mut segments = Vec::new();
                for p in &peers {
                    let ev = &day.events[p.idx];
                    let cols: Vec<String> = if ev.copies.is_empty() {
                        vec![ev.color.clone()]
                    } else {
                        ev.copies.iter().map(|c| c.color.clone()).collect()
                    };
                    let n = cols.len().max(1) as f32;
                    for (ci, color) in cols.into_iter().enumerate() {
                        segments.push(ColorSegment {
                            color,
                            left: (f32::from(p.column) + ci as f32 / n) / f32::from(p.columns.max(1)),
                            width: 1.0 / (f32::from(p.columns.max(1)) * n),
                        });
                    }
                }
                let copy_hover_lane = if peers.len() > 1 {
                    Some((
                        f32::from(active.column) / f32::from(active.columns.max(1)),
                        1.0 / f32::from(active.columns.max(1)),
                    ))
                } else {
                    None
                };
                Some(HoverContext {
                    day_ms: day.start_ms,
                    idx: active.idx,
                    peers: peers.into_iter().map(|p| p.idx).collect(),
                    segments,
                    copy_hover_lane,
                })
            })
        } else {
            None
        };

        // --- Header row ---
        let header_row = div()
            .w_full()
            .flex()
            .flex_row()
            .pb(px(8.0))
            .child(
                div()
                    .flex_none()
                    .w(px(gutter_width_px))
                    .relative()
                    .when_some(second_tz.as_deref(), |el, stz| {
                        el.child(
                            div()
                                .absolute()
                                .left(px(4.0))
                                .bottom_0()
                                .max_w(px(46.0))
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .text_size(px(9.0))
                                .text_color(Hsla::from(with_alpha(t.muted, 0.55)))
                                .child(SharedString::from(zone_abbrev(stz, now_ms))),
                        )
                        .child(
                            div()
                                .absolute()
                                .right(px(8.0))
                                .bottom_0()
                                .max_w(px(46.0))
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .text_size(px(9.0))
                                .text_color(Hsla::from(with_alpha(t.muted, 0.85)))
                                .child(SharedString::from(zone_abbrev(&primary_zone, now_ms))),
                        )
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .child(
                        div()
                            .w(relative(track_width_pct / 100.0))
                            .ml(relative(track_ml_pct / 100.0))
                            .flex()
                            .flex_row()
                            .children(rendered_days.iter().enumerate().map(|(di, d)| {
                                let z = zoned_at(d.start_ms, &tz);
                                let dow = match z.weekday() {
                                    jiff::civil::Weekday::Sunday => "SUN",
                                    jiff::civil::Weekday::Monday => "MON",
                                    jiff::civil::Weekday::Tuesday => "TUE",
                                    jiff::civil::Weekday::Wednesday => "WED",
                                    jiff::civil::Weekday::Thursday => "THU",
                                    jiff::civil::Weekday::Friday => "FRI",
                                    jiff::civil::Weekday::Saturday => "SAT",
                                };
                                let day_num = z.day();
                                let is_today = d.start_ms == today_start;
                                let is_weekend = matches!(
                                    z.weekday(),
                                    jiff::civil::Weekday::Saturday | jiff::civil::Weekday::Sunday
                                );
                                let is_kbd = kbd_cursor.is_some_and(|c| c.day_start_ms == d.start_ms);
                                let date_key = weather_date_key_in(d.start_ms, &tz);
                                let wx = wx_map.get(&date_key).cloned();
                                let store_wx = self.store.clone();
                                let wx_bounds = Rc::new(Cell::new(Bounds::default()));
                                let wx_capture = wx_bounds.clone();
                                let wx_click_bounds = wx_bounds.clone();
                                let day_ms = d.start_ms;

                                div()
                                    .id(("week-day-head", di))
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .flex_1()
                                            .flex()
                                            .justify_end()
                                            .text_size(t.scale.px(11.0))
                                            .text_color(Hsla::from(t.muted))
                                            .child(dow),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_size(t.scale.px(15.0))
                                            .when(is_today, |el| {
                                                el.w(px(23.0))
                                                    .h(px(23.0))
                                                    .rounded(px(999.0))
                                                    .bg(Hsla::from(t.accent_fill))
                                                    .text_color(Hsla::from(t.on_accent))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                            })
                                            .when(!is_today && is_kbd, |el| {
                                                el.text_color(Hsla::from(t.accent))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                            })
                                            .when(!is_today && !is_kbd, |el| {
                                                el.text_color(Hsla::from(
                                                    if !is_day_view && is_weekend {
                                                        t.muted
                                                    } else {
                                                        t.text
                                                    },
                                                ))
                                                .font_weight(FontWeight::MEDIUM)
                                            })
                                            .child(SharedString::from(format!("{day_num}"))),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .flex()
                                            .justify_start()
                                            .when_some(wx, |el, wx_day| {
                                                let temp_label = format!(
                                                    "{}°",
                                                    format_temp(wx_day.tmax, temp_unit)
                                                );
                                                el.child(
                                                    div()
                                                        .id(("wx-btn", di))
                                                        .debug_selector(move || format!("wx-btn-{di}"))
                                                        .relative()
                                                        .flex()
                                                        .items_center()
                                                        .gap(px(3.0))
                                                        .cursor_pointer()
                                                        .text_size(t.scale.px(14.0))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(Hsla::from(t.muted))
                                                        .when(weather_stale, |el| el.opacity(0.45))
                                                        .hover(|s| s.text_color(Hsla::from(t.text)))
                                                        .child(
                                                            div().absolute().inset_0().child(canvas(
                                                                move |b, _, _| wx_capture.set(b),
                                                                |_, _, _, _| {},
                                                            )),
                                                        )
                                                        .child(
                                                            WeatherGlyph::new(&wx_day.bucket, t.muted)
                                                                .size_px(14.0),
                                                        )
                                                        .child(SharedString::from(temp_label))
                                                        .on_click(move |ev, _, cx| {
                                                            cx.stop_propagation();
                                                            let rect = rect_from_bounds_or(
                                                                wx_click_bounds.get(),
                                                                Rect {
                                                                    top: f32::from(ev.position().y) as f64,
                                                                    left: f32::from(ev.position().x) as f64,
                                                                    width: 36.0,
                                                                    height: 20.0,
                                                                },
                                                            );
                                                            open_weather_popover(
                                                                &store_wx, day_ms, rect, cx,
                                                            );
                                                        }),
                                                )
                                            }),
                                    )
                            })),
                    ),
            );

        // --- Tasks row ---
        let task_drop_ms: Option<i64> = self.task_drag.as_ref().filter(|td| td.moving).and_then(|td| {
            let starts: Vec<i64> = rendered_days.iter().map(|d| d.start_ms).collect();
            let i = starts.iter().position(|&ms| ms == td.from_ms)?;
            let j = (i as i64 + td.cols).clamp(0, starts.len().saturating_sub(1) as i64) as usize;
            Some(starts[j])
        });
        let tasks_row_expanded = rendered_days.iter().any(|d| {
            let k = weather_date_key_in(d.start_ms, &tz);
            self.tasks_open_days.contains(&k)
                && day_row_tasks.get(&d.start_ms).is_some_and(|v| v.len() > TASK_ROW_CAP)
        });

        let tasks_row = if any_row_tasks {
            Some(
                div()
                    .id("week-tasks-row")
                    .w_full()
                    .flex()
                    .flex_row()
                    .border_t_1()
                    .border_b_1()
                    .border_color(Hsla::from(t.hairline))
                    .bg(Hsla::from(with_alpha(t.text, 0.03)))
                    .child(
                        div()
                            .flex_none()
                            .w(px(gutter_width_px))
                            .pt(px(7.0))
                            .pr(px(8.0))
                            .text_right()
                            .text_size(px(9.5))
                            .text_color(Hsla::from(t.muted))
                            .child("TASKS"),
                    )
                    .child(
                        div()
                            .id("week-tasks-track")
                            .flex_1()
                            .min_w_0()
                            .when(tasks_row_expanded, |el| {
                                el.max_h(px(240.0)).overflow_y_scroll()
                            })
                            .when(!tasks_row_expanded, |el| el.overflow_hidden())
                            .child(
                                div()
                                    .w(relative(track_width_pct / 100.0))
                                    .ml(relative(track_ml_pct / 100.0))
                                    .py(px(4.0))
                                    .flex()
                                    .flex_row()
                                    .children(rendered_days.iter().enumerate().map(|(di, d)| {
                                        let key = weather_date_key_in(d.start_ms, &tz);
                                        let all_chips = day_row_tasks
                                            .get(&d.start_ms)
                                            .cloned()
                                            .unwrap_or_default();
                                        let is_open = self.tasks_open_days.contains(&key);
                                        let shown_chips: Vec<TaskChip> = if is_open {
                                            all_chips.clone()
                                        } else {
                                            all_chips.iter().take(TASK_ROW_CAP).cloned().collect()
                                        };
                                        let is_drop = task_drop_ms == Some(d.start_ms)
                                            && self
                                                .task_drag
                                                .as_ref()
                                                .is_some_and(|td| td.from_ms != d.start_ms);
                                        let tc_map = self.tcell_bounds.clone();
                                        let d_ms = d.start_ms;
                                        let entity_toggle = cx.entity();
                                        let key_toggle = key.clone();

                                        div()
                                            .id(("week-tcell", di))
                                            .relative()
                                            .flex_1()
                                            .min_w_0()
                                            .px(px(3.0))
                                            .flex()
                                            .flex_col()
                                            .gap(px(2.0))
                                            .when(is_drop, |el| {
                                                el.bg(Hsla::from(with_alpha(t.accent, 0.07)))
                                                    .border_l_1()
                                                    .border_r_1()
                                                    .border_color(Hsla::from(with_alpha(t.accent, 0.4)))
                                            })
                                            .child(
                                                div().absolute().inset_0().child(canvas(
                                                    move |b, _, _| {
                                                        tc_map.borrow_mut().insert(d_ms, b);
                                                    },
                                                    |_, _, _, _| {},
                                                )),
                                            )
                                            .children(shown_chips.into_iter().filter_map(|chip| {
                                                let in_flight = self
                                                    .task_drag
                                                    .as_ref()
                                                    .is_some_and(|td| td.moving && td.chip.id == chip.id);
                                                if in_flight {
                                                    return None;
                                                }
                                                let chip_col = chip
                                                    .color
                                                    .as_deref()
                                                    .map(|hex| parse_hex_rgba(hex, t.accent))
                                                    .unwrap_or(t.accent);
                                                let bg = if chip.overdue {
                                                    color_mix_srgb(t.error, t.bg, 12.0)
                                                } else {
                                                    color_mix_srgb(chip_col, t.bg, 10.0)
                                                };
                                                let disabled_chk = !chip.can_write
                                                    || self.ticking_tasks.contains(&chip.id);
                                                let store_chk = self.store.clone();
                                                let cid = chip.id;
                                                let entity_drag = cx.entity();
                                                let tc_drag = self.tcell_bounds.clone();
                                                let chip_drag = chip.clone();
                                                let cid_usize = chip.id.unsigned_abs() as usize;

                                                Some(
                                                    div()
                                                        .id(("week-tchip", cid_usize))
                                                        .w_full()
                                                        .px(px(7.0))
                                                        .py(px(2.0))
                                                        .rounded(t.event_radii().chip)
                                                        .bg(Hsla::from(bg))
                                                        .flex()
                                                        .items_center()
                                                        .gap(px(6.0))
                                                        .child(
                                                            Checkbox::new(
                                                                ("tchip-chk", cid_usize),
                                                                false,
                                                                &t,
                                                            )
                                                            .disabled(disabled_chk)
                                                            .on_toggle(move |_, _, cx| {
                                                                store_chk.update(cx, |s, cx| {
                                                                    s.set_task_completed(
                                                                        cid, true, cx,
                                                                    );
                                                                });
                                                            }),
                                                        )
                                                        .child(PriorityMarks::new(
                                                            chip.priority,
                                                            &t,
                                                        ))
                                                        .child(
                                                            div()
                                                                .id(("tchip-title", cid_usize))
                                                                .flex_1()
                                                                .min_w_0()
                                                                .text_size(t.scale.px(11.5))
                                                                .font_weight(FontWeight::MEDIUM)
                                                                .text_color(Hsla::from(t.text))
                                                                .whitespace_nowrap()
                                                                .overflow_hidden()
                                                                .text_ellipsis()
                                                                .when(chip.can_write, |el| {
                                                                    el.cursor_grab().on_mouse_down(
                                                                        MouseButton::Left,
                                                                        move |ev: &MouseDownEvent, _, cx| {
                                                                            cx.stop_propagation();
                                                                            let col_w = tc_drag
                                                                                .borrow()
                                                                                .get(&d_ms)
                                                                                .map(|b| f32::from(b.size.width) as f64)
                                                                                .unwrap_or(120.0);
                                                                            entity_drag.update(cx, |g, _cx| {
                                                                                g.task_drag = Some(TaskRowDrag {
                                                                                    chip: chip_drag.clone(),
                                                                                    from_ms: d_ms,
                                                                                    origin_x: f32::from(ev.position.x) as f64,
                                                                                    col_width: col_w,
                                                                                    cols: 0,
                                                                                    moving: false,
                                                                                });
                                                                            });
                                                                        },
                                                                    )
                                                                })
                                                                .child(SharedString::from(
                                                                    chip.summary,
                                                                )),
                                                        )
                                                        .into_any_element(),
                                                )
                                            }))
                                            .when(all_chips.len() > TASK_ROW_CAP, |el| {
                                                let lbl = if is_open {
                                                    "Show fewer".to_string()
                                                } else {
                                                    format!(
                                                        "+{} more",
                                                        all_chips.len() - TASK_ROW_CAP
                                                    )
                                                };
                                                el.child(
                                                    div()
                                                        .id(("tmore", di))
                                                        .px(px(2.0))
                                                        .cursor_pointer()
                                                        .text_size(px(11.0))
                                                        .text_color(Hsla::from(t.muted))
                                                        .hover(|s| s.text_color(Hsla::from(t.text)))
                                                        .on_click(move |_, _, cx| {
                                                            entity_toggle.update(cx, |g, cx| {
                                                                if !g.tasks_open_days.remove(&key_toggle) {
                                                                    g.tasks_open_days
                                                                        .insert(key_toggle.clone());
                                                                }
                                                                cx.notify();
                                                            });
                                                        })
                                                        .child(SharedString::from(lbl)),
                                                )
                                            })
                                            .when_some(
                                                self.task_drag.as_ref().filter(|_| is_drop),
                                                |el, td| {
                                                    let c = &td.chip;
                                                    let chip_col = c
                                                        .color
                                                        .as_deref()
                                                        .map(|hex| parse_hex_rgba(hex, t.accent))
                                                        .unwrap_or(t.accent);
                                                    let bg = if c.overdue {
                                                        color_mix_srgb(t.error, t.bg, 12.0)
                                                    } else {
                                                        color_mix_srgb(chip_col, t.bg, 10.0)
                                                    };
                                                    el.child(
                                                        div()
                                                            .w_full()
                                                            .px(px(7.0))
                                                            .py(px(2.0))
                                                            .rounded(t.event_radii().chip)
                                                            .bg(Hsla::from(bg))
                                                            .border_1()
                                                            .border_color(Hsla::from(t.accent))
                                                            .flex()
                                                            .items_center()
                                                            .gap(px(6.0))
                                                            .child(PriorityMarks::new(
                                                                c.priority, &t,
                                                            ))
                                                            .child(
                                                                div()
                                                                    .text_size(t.scale.px(11.5))
                                                                    .font_weight(FontWeight::MEDIUM)
                                                                    .text_color(Hsla::from(t.text))
                                                                    .whitespace_nowrap()
                                                                    .overflow_hidden()
                                                                    .text_ellipsis()
                                                                    .child(SharedString::from(
                                                                        c.summary.clone(),
                                                                    )),
                                                            ),
                                                    )
                                                },
                                            )
                                    })),
                            ),
                    ),
            )
        } else {
            None
        };

        // --- All-Day Band ---
        let day_starts: Vec<i64> = rendered_days.iter().map(|d| d.start_ms).collect();
        let weekend_cols: Vec<bool> = rendered_days
            .iter()
            .map(|d| {
                !is_day_view
                    && d.start_ms != today_start
                    && matches!(
                        zoned_at(d.start_ms, &tz).weekday(),
                        jiff::civil::Weekday::Saturday | jiff::civil::Weekday::Sunday
                    )
            })
            .collect();
        let store_band_open = self.store.clone();
        let store_band_edit = self.store.clone();
        let entity_band_expand = cx.entity();
        let band_callbacks = AllDayBandCallbacks {
            on_open: Rc::new(move |ev, rect, _w, cx| {
                open_occurrence(
                    &store_band_open,
                    ev.id,
                    ev.start_ms,
                    ev.end_ms,
                    rect,
                    ev.copies,
                    false,
                    cx,
                );
            }),
            on_edit: Rc::new(move |ev, rect, _w, cx| {
                open_occurrence(
                    &store_band_edit,
                    ev.id,
                    ev.start_ms,
                    ev.end_ms,
                    rect,
                    ev.copies,
                    true,
                    cx,
                );
            }),
            on_toggle_expand: Rc::new(move |_w, cx| {
                entity_band_expand.update(cx, |g, cx| {
                    g.band_expanded = !g.band_expanded;
                    cx.notify();
                });
            }),
        };
        let band_el = render_all_day_band(AllDayBandProps {
            lanes: rendered_lanes,
            events: &filtered_week.all_day_events,
            overflow: rendered_hidden,
            columns: cols_count,
            visible: visible.max(1),
            vis: render_vis,
            pan: self.pan_days,
            sliding: self.pan_active,
            expanded: self.band_expanded,
            gutter_width_px,
            day_starts: &day_starts,
            weekend_cols: &weekend_cols,
            keyboard_cursor: kbd_cursor,
            pending_queue: &self.store.read(cx).pending_queue,
            tokens: &t,
            right_press: self.allday_right_press.clone(),
            callbacks: &band_callbacks,
        });

        // --- Hour ruler & day columns ---
        let hours: Vec<u8> = (drawn_start..drawn_end).collect();
        let (gutter_crop_start, gutter_crop_span) = gutter_day
            .map(|gd| Self::crop_for(gd, drawn_start, drawn_end, &tz))
            .unwrap_or((0.0, 1.0));
        let gutter_col_h = (visible_height / gutter_crop_span.max(1e-6)) as f32;
        let gutter_top_px = (-gutter_crop_start * f64::from(gutter_col_h)) as f32;

        let ruler_labels = gutter_day.map(|gd| {
            hours
                .iter()
                .flat_map(|&h| {
                    let top_px = (Self::hour_frac(gd, h, &tz) * f64::from(gutter_col_h)) as f32;
                    let mut items = Vec::new();
                    if let Some(ref stz) = second_tz {
                        let lbl2 = zone_gutter_label(Self::hour_ms(gd.start_ms, h, &tz), stz, time_format);
                        items.push(
                            div()
                                .absolute()
                                .top(px(top_px - 6.0))
                                .right(px(60.0))
                                .text_size(px(10.5))
                                .text_color(Hsla::from(with_alpha(t.muted, 0.55)))
                                .child(SharedString::from(lbl2)),
                        );
                    }
                    let lbl1 = gutter_label(h, time_format);
                    items.push(
                        div()
                            .absolute()
                            .top(px(top_px - 7.0))
                            .right(px(8.0))
                            .text_size(px(11.5))
                            .text_color(Hsla::from(with_alpha(t.muted, 0.85)))
                            .child(SharedString::from(lbl1)),
                    );
                    items
                })
                .collect::<Vec<_>>()
        });

        let body_bounds_capture = self.body_bounds.clone();
        let calendars_arc = calendars;
        let entity_for_cols = cx.entity();

        let cols_elements = rendered_days.iter().enumerate().map(|(day_index, day)| {
            let is_today = day.start_ms == today_start;
            let is_kbd_day = kbd_cursor.is_some_and(|c| c.day_start_ms == day.start_ms);
            let (crop_start, crop_span) = Self::crop_for(day, drawn_start, drawn_end, &tz);
            let col_h = (visible_height / crop_span.max(1e-6)) as f32;
            let col_top = (-crop_start * f64::from(col_h)) as f32;
            let day_span_ms = (day.end_ms - day.start_ms).max(1) as f64;

            let (placed_events, pin_items) = day_layouts
                .get(&day.start_ms)
                .map(|(pl, pi)| (pl.as_slice(), pi.as_slice()))
                .unwrap_or((day.placed.as_slice(), &[]));

            // Sweep ghost for this day
            let sweep_el = self.sweep.as_ref().and_then(|sw| {
                let ask = sw.ask?;
                let ghost_rgba = create_color
                    .as_deref()
                    .map(|hex| parse_hex_rgba(hex, t.accent))
                    .unwrap_or(t.accent);
                let (top_pct, height_pct, cl, cr) = match ask {
                    SweepAsk::AllDay {
                        first_day_ms,
                        last_day_ms,
                    } => {
                        if day.start_ms < first_day_ms || day.start_ms > last_day_ms {
                            return None;
                        }
                        let h_pct = (ALL_DAY_GHOST_MS as f64 / day_span_ms) * 100.0;
                        let t_pct = (sw.from_frac * 100.0).clamp(0.0, 100.0 - h_pct);
                        (
                            t_pct,
                            h_pct,
                            day.start_ms > first_day_ms,
                            day.start_ms < last_day_ms,
                        )
                    }
                    SweepAsk::Timed { start_ms, end_ms } => {
                        if sw.day_start_ms != day.start_ms {
                            return None;
                        }
                        let t_pct = ((start_ms - day.start_ms) as f64 / day_span_ms) * 100.0;
                        let h_pct = ((end_ms - start_ms) as f64 / day_span_ms) * 100.0;
                        (t_pct, h_pct, false, false)
                    }
                };
                let radii = t.event_radii();
                Some(
                    div()
                        .absolute()
                        .top(px((top_pct / 100.0) as f32 * col_h))
                        .h(px(((height_pct / 100.0) as f32 * col_h).max(4.0)))
                        .left(px(if cl { 0.0 } else { 3.0 }))
                        .right(px(if cr { 0.0 } else { 3.0 }))
                        .bg(Hsla::from(with_alpha(ghost_rgba, 0.18)))
                        .border_1()
                        .border_dashed()
                        .border_color(Hsla::from(ghost_rgba))
                        .when(!cl && !cr, |el| el.rounded(radii.card))
                        .when(cl && !cr, |el| el.rounded_r(radii.card))
                        .when(!cl && cr, |el| el.rounded_l(radii.card)),
                )
            });

            // Live form preview ghost for this day
            let form_ghost_el = form_preview.as_ref().and_then(|fp| {
                let (top_pct, height_pct, cl, cr, ghost_rgba, grabbable, start_ms, end_ms) = match fp {
                    FormGhost::AllDay {
                        first_date,
                        last_date,
                        color,
                    } => {
                        let frac = self.swept_all_day_frac?;
                        let d_str = date_of_in(day.start_ms, &tz);
                        if d_str.as_str() < first_date.as_str()
                            || d_str.as_str() > last_date.as_str()
                        {
                            return None;
                        }
                        let ghost_rgba = color
                            .as_deref()
                            .map(|hex| parse_hex_rgba(hex, t.accent))
                            .unwrap_or(t.accent);
                        let h_pct = (ALL_DAY_GHOST_MS as f64 / day_span_ms) * 100.0;
                        let t_pct = (frac * 100.0).clamp(0.0, 100.0 - h_pct);
                        (
                            t_pct,
                            h_pct,
                            d_str.as_str() > first_date.as_str(),
                            d_str.as_str() < last_date.as_str(),
                            ghost_rgba,
                            false,
                            day.start_ms,
                            day.end_ms,
                        )
                    }
                    FormGhost::Timed {
                        start_ms,
                        end_ms,
                        color,
                    } => {
                        let start_v = *start_ms;
                        let end_v = *end_ms;
                        let s = start_v.max(day.start_ms);
                        let e = end_v.min(day.end_ms);
                        if e <= s {
                            return None;
                        }
                        let ghost_rgba = color
                            .as_deref()
                            .map(|hex| parse_hex_rgba(hex, t.accent))
                            .unwrap_or(t.accent);
                        let t_pct = ((s - day.start_ms) as f64 / day_span_ms) * 100.0;
                        let h_pct = ((e - s) as f64 / day_span_ms) * 100.0;
                        (
                            t_pct,
                            h_pct,
                            false,
                            false,
                            ghost_rgba,
                            true,
                            start_v,
                            end_v,
                        )
                    }
                };
                let g_top = (top_pct / 100.0) as f32 * col_h;
                let g_h = ((height_pct / 100.0) as f32 * col_h).max(4.0);
                let has_grips = grabbable && has_resize_edges(f64::from(g_h), RESIZE_EDGE_PX);
                let radii = t.event_radii();
                let ghost_bounds = Rc::new(Cell::new(Bounds::default()));
                let ghost_cap = ghost_bounds.clone();
                let col_map_g = self.col_bounds.clone();
                let d_ms_g = day.start_ms;
                let d_span_g = day.end_ms - day.start_ms;
                let d_cnt_g = cols_count;
                let entity_g = entity_for_cols.clone();

                Some(
                    div()
                        .id(("form-preview-ghost", day_index))
                        .absolute()
                        .top(px(g_top))
                        .h(px(g_h))
                        .left(px(if cl { 0.0 } else { 3.0 }))
                        .right(px(if cr { 0.0 } else { 3.0 }))
                        .bg(Hsla::from(with_alpha(ghost_rgba, 0.18)))
                        .border_1()
                        .border_dashed()
                        .border_color(Hsla::from(ghost_rgba))
                        .when(!cl && !cr, |el| el.rounded(radii.card))
                        .when(cl && !cr, |el| el.rounded_r(radii.card))
                        .when(!cl && cr, |el| el.rounded_l(radii.card))
                        .child(
                            div().absolute().inset_0().child(canvas(
                                move |b, _, _| ghost_cap.set(b),
                                |_, _, _, _| {},
                            )),
                        )
                        .when(grabbable, |el| {
                            el.cursor_grab().on_mouse_down(
                                MouseButton::Left,
                                move |ev: &MouseDownEvent, _, cx| {
                                    cx.stop_propagation();
                                    let cb = col_map_g.borrow().get(&d_ms_g).copied().unwrap_or_default();
                                    let gb = ghost_bounds.get();
                                    let offset_y = (f32::from(ev.position.y) - f32::from(gb.origin.y)) as f64;
                                    let gh = f32::from(gb.size.height) as f64;
                                    entity_g.update(cx, |g, _| {
                                        g.draft_drag = Some(DraftDrag {
                                            origin_x: f32::from(ev.position.x) as f64,
                                            origin_y: f32::from(ev.position.y) as f64,
                                            col_height: (f32::from(cb.size.height) as f64).max(1.0),
                                            col_width: (f32::from(cb.size.width) as f64).max(1.0),
                                            day_ms: d_span_g,
                                            day_count: d_cnt_g,
                                            edge: edge_at(offset_y, gh, RESIZE_EDGE_PX),
                                            origin: Span { start_ms, end_ms },
                                            moving: false,
                                        });
                                    });
                                },
                            )
                        })
                        .when(has_grips, |el| {
                            el.child(
                                div()
                                    .absolute()
                                    .top_0()
                                    .left_0()
                                    .right_0()
                                    .h(px(RESIZE_EDGE_PX as f32))
                                    .cursor_ns_resize(),
                            )
                            .child(
                                div()
                                    .absolute()
                                    .bottom_0()
                                    .left_0()
                                    .right_0()
                                    .h(px(RESIZE_EDGE_PX as f32))
                                    .cursor_ns_resize(),
                            )
                        }),
                )
            });

            // Build EventBlocks
            let event_elements = placed_events.iter().enumerate().map(|(pi, p)| {
                let ev = &day.events[p.idx];
                let key = (day.start_ms, ev.id, ev.start_ms);
                let bounds_cell = self
                    .block_bounds
                    .borrow_mut()
                    .entry(key)
                    .or_insert_with(|| Rc::new(Cell::new(Bounds::default())))
                    .clone();
                let right_cell = self
                    .right_press_cells
                    .borrow_mut()
                    .entry(key)
                    .or_insert_with(|| Rc::new(Cell::new(None)))
                    .clone();

                let is_hovered = hover_ctx
                    .as_ref()
                    .is_some_and(|hc| hc.day_ms == day.start_ms && hc.idx == p.idx);
                let obscured = hover_ctx.as_ref().is_some_and(|hc| {
                    hc.day_ms == day.start_ms && hc.idx != p.idx && hc.peers.contains(&p.idx)
                });
                let overlap_colors: &[ColorSegment] = hover_ctx
                    .as_ref()
                    .filter(|hc| {
                        hc.day_ms == day.start_ms
                            && hc.idx == p.idx
                            && ev.copies.len() > 1
                            && hc.peers.len() > 1
                    })
                    .map(|hc| hc.segments.as_slice())
                    .unwrap_or(&[]);
                let copy_hover_lane = hover_ctx
                    .as_ref()
                    .filter(|hc| hc.day_ms == day.start_ms && hc.idx == p.idx)
                    .and_then(|hc| hc.copy_hover_lane);

                let preview = self.drag.as_ref().and_then(|d| {
                    (d.moving && d.event.id == ev.id && d.event.start_ms == ev.start_ms)
                        .then_some(d.preview)
                        .flatten()
                });
                let live_span = self.drag.as_ref().and_then(|d| {
                    (d.moving && d.event.id == ev.id && d.event.start_ms == ev.start_ms)
                        .then_some(d.landed)
                        .flatten()
                        .map(|sp| (sp.start_ms, sp.end_ms))
                });
                let is_pending = is_unsaved(ev)
                    || self.store.read(cx).pending_queue.is_pending(ev.id, ev.start_ms);
                let kbd_sel = kbd_cursor
                    .is_some_and(|cur| cursor_names_event(cur, day.start_ms, ev));

                let store_open = self.store.clone();
                let store_edit = self.store.clone();
                let store_copy = self.store.clone();
                let entity_grab = entity_for_cols.clone();
                let entity_hcopy = entity_for_cols.clone();
                let col_map_grab = self.col_bounds.clone();
                let d_ms_grab = day.start_ms;
                let d_span_grab = day.end_ms - day.start_ms;
                let d_idx_grab = day_index;
                let d_cnt_grab = cols_count;
                let bounds_for_edge = bounds_cell.clone();

                let entity_open = entity_grab.clone();
                let callbacks = EventBlockCallbacks {
                    on_open: Rc::new(move |ev_o, rect, _w, cx| {
                        let was_drag = entity_open.update(cx, |g, _| {
                            g.drag = None;
                            g.sweep = None;
                            g.draft_drag = None;
                            g.task_drag = None;
                            g.pin_drag = None;
                            let v = g.dragged_not_clicked;
                            g.dragged_not_clicked = false;
                            v
                        });
                        if was_drag {
                            return;
                        }
                        open_occurrence(
                            &store_open,
                            ev_o.id,
                            ev_o.start_ms,
                            ev_o.end_ms,
                            rect,
                            ev_o.copies,
                            false,
                            cx,
                        );
                    }),
                    on_edit: Rc::new(move |ev_e, rect, _w, cx| {
                        open_occurrence(
                            &store_edit,
                            ev_e.id,
                            ev_e.start_ms,
                            ev_e.end_ms,
                            rect,
                            ev_e.copies,
                            true,
                            cx,
                        );
                    }),
                    on_grab: Rc::new(move |ev_g, pos, rect, _w, cx| {
                        if is_unsaved(&ev_g) {
                            entity_grab.update(cx, |g, _| g.dragged_not_clicked = false);
                            return;
                        }
                        let cb = col_map_grab
                            .borrow()
                            .get(&d_ms_grab)
                            .copied()
                            .unwrap_or_default();
                        let col_h = (f32::from(cb.size.height) as f64).max(1.0);
                        let col_w = (f32::from(cb.size.width) as f64).max(1.0);
                        entity_grab.update(cx, |g, _cx| {
                            if g.alt_held {
                                let from_frac = ((f32::from(pos.y) - f32::from(cb.origin.y)) as f64
                                    / col_h)
                                    .clamp(0.0, 1.0);
                                g.sweep = Some(SweepState {
                                    day_start_ms: d_ms_grab,
                                    day_index: d_idx_grab,
                                    col_height: col_h,
                                    col_width: col_w,
                                    origin_x: f32::from(pos.x) as f64,
                                    origin_y: f32::from(pos.y) as f64,
                                    from_frac,
                                    client_x: f32::from(pos.x) as f64,
                                    client_y: f32::from(pos.y) as f64,
                                    sweeping: false,
                                    ask: None,
                                });
                                return;
                            }
                            if ev_g.copies.len() > 1 {
                                g.dragged_not_clicked = false;
                                return;
                            }
                            let eb = bounds_for_edge.get();
                            let off_y = (f32::from(pos.y) - f32::from(eb.origin.y)) as f64;
                            let eh = f32::from(eb.size.height) as f64;
                            g.drag = Some(EventDrag {
                                origin: Span {
                                    start_ms: ev_g.start_ms,
                                    end_ms: ev_g.end_ms,
                                },
                                event: ev_g,
                                origin_x: f32::from(pos.x) as f64,
                                origin_y: f32::from(pos.y) as f64,
                                col_height: col_h,
                                col_width: col_w,
                                day_ms: d_span_grab,
                                day_count: d_cnt_grab,
                                edge: edge_at(off_y, eh, RESIZE_EDGE_PX),
                                moving: false,
                                landed: None,
                                preview: None,
                                anchor: rect,
                            });
                        });
                    }),
                    on_open_copy: Rc::new(move |copy, rect, then_edit, _w, cx| {
                        open_occurrence(
                            &store_copy,
                            copy.id,
                            copy.start_ms,
                            copy.end_ms,
                            rect,
                            Vec::new(),
                            then_edit,
                            cx,
                        );
                    }),
                    on_hover_copy: Rc::new(move |idx, cx| {
                        entity_hcopy.update(cx, |g, cx| {
                            if g.hovered_copy_idx != idx {
                                g.hovered_copy_idx = idx;
                                cx.notify();
                            }
                        });
                    }),
                };

                render_event_block(EventBlockProps {
                    id: ("week-ev", (day_index << 14) + pi).into(),
                    event: ev,
                    placed: p,
                    col_height_px: col_h,
                    tokens: &t,
                    time_format,
                    second_timezone: second_tz.as_deref(),
                    tz: &tz,
                    calendars: &calendars_arc,
                    is_pending,
                    keyboard_selected: kbd_sel,
                    create_mode,
                    hovered: is_hovered,
                    hovered_copy_idx: if is_hovered {
                        self.hovered_copy_idx
                    } else {
                        None
                    },
                    obscured,
                    overlap_colors,
                    copy_hover_lane,
                    preview,
                    live_span,
                    right_press_start: right_cell,
                    bounds_cell,
                    debug_tag: Some(format!("week-ev-{day_index}-{pi}")),
                    callbacks: &callbacks,
                })
            });

            // Timed task pins inside column
            let pin_elements = pin_items.iter().map(|pin| {
                let chip = &pin.chip;
                let moving = self
                    .pin_drag
                    .as_ref()
                    .is_some_and(|pd| pd.moving && pd.chip.id == chip.id);
                let top_px = if moving {
                    let pd = self.pin_drag.as_ref().unwrap();
                    (f64::from(pin.placed.top) + pd.top_delta_pct / 100.0) as f32 * col_h + 1.0
                } else {
                    pin.placed.top * col_h + 1.0
                };
                let cols = f32::from(pin.placed.columns.max(1));
                let col = f32::from(pin.placed.column);
                let left_pct = (col / cols) * 100.0;
                let width_pct = 100.0 / cols;
                let dx_px = if moving {
                    self.pin_drag.as_ref().unwrap().dx_px
                } else {
                    0.0
                };
                let chip_col = chip
                    .color
                    .as_deref()
                    .map(|hex| parse_hex_rgba(hex, t.accent))
                    .unwrap_or(t.accent);
                let bg = if chip.overdue {
                    color_mix_srgb(t.error, t.bg, 12.0)
                } else {
                    color_mix_srgb(chip_col, t.bg, 10.0)
                };
                let cid = chip.id;
                let cid_usize = chip.id.unsigned_abs() as usize;
                let store_chk = self.store.clone();
                let entity_pd = entity_for_cols.clone();
                let col_map_pd = self.col_bounds.clone();
                let d_ms_pd = day.start_ms;
                let d_span_pd = day.end_ms - day.start_ms;
                let d_cnt_pd = cols_count;
                let chip_pd = chip.clone();
                let title_str = if moving {
                    let pd = self.pin_drag.as_ref().unwrap();
                    format!(
                        "{} {}",
                        format_clock_in(pd.landed_ms, time_format, &tz),
                        chip.summary
                    )
                } else {
                    chip.summary.clone()
                };

                div()
                    .absolute()
                    .top(px(top_px))
                    .h(px(TASK_PIN_PX - 2.0))
                    .left(relative(left_pct / 100.0))
                    .w(relative(width_pct / 100.0))
                    .ml(px(dx_px))
                    .px(px(3.0))
                    .child(
                        div()
                            .id(("week-tpin", cid_usize))
                            .size_full()
                            .px(px(6.0))
                            .rounded(t.event_radii().chip)
                            .bg(Hsla::from(bg))
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .when(moving, |el| {
                                el.opacity(0.85)
                                    .border_1()
                                    .border_color(Hsla::from(t.accent))
                            })
                            .child(
                                Checkbox::new(("tpin-chk", cid_usize), false, &t)
                                    .disabled(!chip.can_write || self.ticking_tasks.contains(&cid))
                                    .on_toggle(move |_, _, cx| {
                                        store_chk.update(cx, |s, cx| {
                                            s.set_task_completed(cid, true, cx);
                                        });
                                    }),
                            )
                            .child(PriorityMarks::new(chip.priority, &t))
                            .child(
                                div()
                                    .id(("tpin-title", cid_usize))
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(t.scale.px(11.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(Hsla::from(t.text))
                                    .whitespace_nowrap()
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .when(chip.can_write, |el| {
                                        el.cursor_grab().on_mouse_down(
                                            MouseButton::Left,
                                            move |ev: &MouseDownEvent, _, cx| {
                                                cx.stop_propagation();
                                                let cb = col_map_pd
                                                    .borrow()
                                                    .get(&d_ms_pd)
                                                    .copied()
                                                    .unwrap_or_default();
                                                entity_pd.update(cx, |g, _| {
                                                    g.pin_drag = Some(TaskPinDrag {
                                                        chip: chip_pd.clone(),
                                                        origin_x: f32::from(ev.position.x) as f64,
                                                        origin_y: f32::from(ev.position.y) as f64,
                                                        col_height: (f32::from(cb.size.height) as f64).max(1.0),
                                                        col_width: (f32::from(cb.size.width) as f64).max(1.0),
                                                        day_ms: d_span_pd,
                                                        day_count: d_cnt_pd,
                                                        moving: false,
                                                        landed_ms: chip_pd.due_ms,
                                                        top_delta_pct: 0.0,
                                                        dx_px: 0.0,
                                                    });
                                                });
                                            },
                                        )
                                    })
                                    .child(SharedString::from(title_str)),
                            ),
                    )
            });

            let col_map_cap = self.col_bounds.clone();
            let d_ms_col = day.start_ms;
            let day_for_down = day.clone();
            let day_for_click = day.clone();
            let day_for_rup = day.clone();
            let entity_col = entity_for_cols.clone();
            let entity_click = entity_for_cols.clone();
            let store_click = self.store.clone();
            let store_rclick = self.store.clone();
            let empty_r_down = self.empty_right_press.clone();
            let empty_r_up = self.empty_right_press.clone();
            let col_map_sweep = self.col_bounds.clone();
            let col_map_click = self.col_bounds.clone();
            let col_map_rup = self.col_bounds.clone();
            let tz_click = tz.clone();
            let tz_rup = tz.clone();

            let is_weekend = matches!(
                zoned_at(day.start_ms, &tz).weekday(),
                jiff::civil::Weekday::Saturday | jiff::civil::Weekday::Sunday
            );
            let now_top_px = is_today.then(|| {
                let frac = ((now_ms - day.start_ms) as f64 / day_span_ms).clamp(0.0, 1.0);
                (frac * f64::from(col_h)) as f32
            });

            div()
                .flex_1()
                .min_w_0()
                .h(px(visible_height as f32))
                .overflow_hidden()
                .child(
                    div()
                        .id(("week-col", day_index))
                        .debug_selector(move || format!("week-col-{day_index}"))
                        .relative()
                        .w_full()
                        .h(px(col_h))
                        .top(px(col_top))
                        .when(!is_day_view && is_weekend && !is_today, |el| {
                            el.bg(Hsla::from(t.weekend_tint))
                        })
                        .when(is_today, |el| {
                            el.bg(Hsla::from(t.today_tint)).rounded(px(6.0))
                        })
                        .when(is_kbd_day, |el| {
                            el.border_1()
                                .border_color(Hsla::from(with_alpha(t.accent, 0.45)))
                                .rounded(px(6.0))
                        })
                        .when(create_mode, |el| el.cursor_crosshair())
                        .child(
                            div().absolute().inset_0().child(canvas(
                                move |b, _, _| {
                                    col_map_cap.borrow_mut().insert(d_ms_col, b);
                                },
                                |_, _, _, _| {},
                            )),
                        )
                        // Empty column press -> arm sweep
                        .on_mouse_down(MouseButton::Left, move |ev: &MouseDownEvent, _, cx| {
                            let cb = col_map_sweep
                                .borrow()
                                .get(&d_ms_col)
                                .copied()
                                .unwrap_or_default();
                            let ch = (f32::from(cb.size.height) as f64).max(1.0);
                            let cw = (f32::from(cb.size.width) as f64).max(1.0);
                            let from_frac = ((f32::from(ev.position.y) - f32::from(cb.origin.y)) as f64
                                / ch)
                                .clamp(0.0, 1.0);
                            entity_col.update(cx, |g, _| {
                                g.sweep = Some(SweepState {
                                    day_start_ms: d_ms_col,
                                    day_index,
                                    col_height: ch,
                                    col_width: cw,
                                    origin_x: f32::from(ev.position.x) as f64,
                                    origin_y: f32::from(ev.position.y) as f64,
                                    from_frac,
                                    client_x: f32::from(ev.position.x) as f64,
                                    client_y: f32::from(ev.position.y) as f64,
                                    sweeping: false,
                                    ask: None,
                                });
                            });
                        })
                        // Empty column click -> create at half-hour slot
                        .on_click(move |ev, _, cx| {
                            let was_drag = entity_click.update(cx, |g, _| {
                                g.drag = None;
                                g.sweep = None;
                                g.draft_drag = None;
                                g.task_drag = None;
                                g.pin_drag = None;
                                let v = g.dragged_not_clicked;
                                g.dragged_not_clicked = false;
                                v
                            });
                            if was_drag {
                                return;
                            }
                            let cb = col_map_click
                                .borrow()
                                .get(&d_ms_col)
                                .copied()
                                .unwrap_or_default();
                            let slot_ms = entity_click.read(cx).slot_at(
                                &day_for_click,
                                ev.position().y,
                                cb,
                                &tz_click,
                            );
                            open_new_event_at(&store_click, slot_ms, None, cx);
                        })
                        // Empty column right-click -> create at half-hour slot
                        .on_mouse_down(MouseButton::Right, move |ev: &MouseDownEvent, _, _| {
                            empty_r_down.set(Some((d_ms_col, ev.position)));
                        })
                        .on_mouse_up(MouseButton::Right, move |ev: &MouseUpEvent, _, cx| {
                            let Some((down_day, start)) = empty_r_up.take() else {
                                return;
                            };
                            if down_day != d_ms_col {
                                return;
                            }
                            let dx = f32::from(ev.position.x - start.x) as f64;
                            let dy = f32::from(ev.position.y - start.y) as f64;
                            if !began_drag(dx, dy, DRAG_THRESHOLD_PX) {
                                let cb = col_map_rup
                                    .borrow()
                                    .get(&d_ms_col)
                                    .copied()
                                    .unwrap_or_default();
                                let slot_ms = {
                                    let top = f32::from(cb.origin.y) as f64;
                                    let h = (f32::from(cb.size.height) as f64).max(1.0);
                                    let frac = (((f32::from(ev.position.y) as f64) - top) / h)
                                        .clamp(0.0, 1.0);
                                    let span = (day_for_rup.end_ms - day_for_rup.start_ms).max(1) as f64;
                                    let ms = day_for_rup.start_ms + (frac * span).round() as i64;
                                    let z = zoned_at(ms, &tz_rup);
                                    let snapped_min = if z.minute() < 30 { 0 } else { 30 };
                                    z.date()
                                        .at(z.hour(), snapped_min, 0, 0)
                                        .to_zoned(tz_rup.clone())
                                        .map_or(ms, |t| t.timestamp().as_millisecond())
                                };
                                open_new_event_at(&store_rclick, slot_ms, None, cx);
                            }
                        })
                        // Hour rules
                        .children(hours.iter().map(|&h| {
                            let top_px = (Self::hour_frac(&day_for_down, h, &tz) * f64::from(col_h)) as f32;
                            div()
                                .absolute()
                                .top(px(top_px))
                                .left_0()
                                .right_0()
                                .border_t_1()
                                .border_color(Hsla::from(t.hour_rule))
                        }))
                        .when_some(sweep_el, |el, s_el| el.child(s_el))
                        .when_some(form_ghost_el, |el, fg_el| el.child(fg_el))
                        .children(event_elements)
                        .children(pin_elements)
                        // Red NOW line + 7px dot
                        .when_some(now_top_px, |el, nt| {
                            el.child(
                                div()
                                    .absolute()
                                    .top(px(nt))
                                    .left_0()
                                    .right_0()
                                    .border_t_2()
                                    .border_color(Hsla::from(t.now))
                                    .child(
                                        div()
                                            .absolute()
                                            .left(px(-3.0))
                                            .top(px(-4.5))
                                            .w(px(7.0))
                                            .h(px(7.0))
                                            .rounded(px(999.0))
                                            .bg(Hsla::from(t.now)),
                                    ),
                            )
                        }),
                )
        });

        // Floating sweep duration feedback pill
        let sweep_feedback_el: Option<AnyElement> =
            self.sweep.as_ref().filter(|s| s.sweeping).and_then(|sw| {
                let ask = sw.ask?;
                let (dur, range) = match ask {
                    SweepAsk::AllDay {
                        first_day_ms,
                        last_day_ms,
                    } => {
                        let days = rendered_days
                            .iter()
                            .filter(|d| d.start_ms >= first_day_ms && d.start_ms <= last_day_ms)
                            .count();
                        (
                            format!("{days} {}", if days == 1 { "day" } else { "days" }),
                            "All day".to_string(),
                        )
                    }
                    SweepAsk::Timed { start_ms, end_ms } => {
                        let mins = ((end_ms - start_ms) as f64 / 60_000.0).round() as i64;
                        let h = mins / 60;
                        let r = mins % 60;
                        let d_str = if h > 0 {
                            if r > 0 {
                                format!("{h}h {r}m")
                            } else {
                                format!("{h}h")
                            }
                        } else {
                            format!("{mins} min")
                        };
                        let r_str = format!(
                            "{} – {}",
                            format_clock_in(start_ms, time_format, &tz),
                            format_clock_in(end_ms, time_format, &tz)
                        );
                        (d_str, r_str)
                    }
                };
                let vp = window.viewport_size();
                let vw = f32::from(vp.width) as f64;
                let vh = f32::from(vp.height) as f64;
                let left = (sw.client_x + 16.0).clamp(8.0, (vw - 170.0).max(8.0));
                let top = if sw.client_y + 72.0 > vh - 8.0 {
                    (sw.client_y - 68.0).max(8.0)
                } else {
                    (sw.client_y + 16.0).max(8.0)
                };
                Some(
                    div()
                        .absolute()
                        .left(px(left as f32))
                        .top(px(top as f32))
                        .px(px(10.0))
                        .py(px(7.0))
                        .rounded(px(6.0))
                        .bg(Hsla::from(t.surface))
                        .border_1()
                        .border_color(Hsla::from(t.accent))
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(Hsla::from(t.text))
                                .child(SharedString::from(dur)),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(Hsla::from(t.muted))
                                .child(SharedString::from(range)),
                        )
                        .into_any_element(),
                )
            });

        let days_for_move = rendered_days.clone();
        let days_for_up = rendered_days.clone();
        let tz_for_move = tz.clone();
        let tz_for_up = tz.clone();

        let _ = (DateFormat::Locale, handle_day_pick);

        div()
            .id("week-grid-root")
            .debug_selector(|| "week-grid-root".to_string())
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .on_scroll(cx.listener(Self::handle_pan_wheel))
            .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, _, cx| {
                this.handle_mouse_move(ev, &days_for_move, &tz_for_move, cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |this, _ev: &MouseUpEvent, _, cx| {
                    this.handle_mouse_up(&days_for_up, &tz_for_up, cx);
                }),
            )
            .child(header_row)
            .when_some(tasks_row, |el, tr| el.child(tr))
            .child(band_el)
            .child(
                div()
                    .id("week-grid-body")
                    .debug_selector(|| "week-grid-body".to_string())
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .pt(px(8.0))
                    .overflow_y_scroll()
                    .track_scroll(&self.body_scroll)
                    .child(
                        div().absolute().inset_0().child(canvas(
                            move |b, _, _| body_bounds_capture.set(b),
                            |_, _, _, _| {},
                        )),
                    )
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_row()
                            .child(
                                div()
                                    .flex_none()
                                    .w(px(gutter_width_px))
                                    .h(px(visible_height as f32))
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .relative()
                                            .w_full()
                                            .h(px(gutter_col_h))
                                            .top(px(gutter_top_px))
                                            .when_some(ruler_labels, |el, labels| el.children(labels)),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .w(relative(track_width_pct / 100.0))
                                            .ml(relative(track_ml_pct / 100.0))
                                            .flex()
                                            .flex_row()
                                            .children(cols_elements),
                                    ),
                            ),
                    ),
            )
            .when_some(sweep_feedback_el, |el, sf| el.child(sf))
            .when_some(self.bench_paint_slot.clone(), |el, slot| {
                el.child(
                    div().absolute().size_0().child(canvas(
                        |_, _, _| {},
                        move |_, _, _, _| {
                            let prev = slot.get().0;
                            slot.set((prev + 1, Instant::now()));
                        },
                    )),
                )
            })
            .into_any_element()
    }
}
