use std::cell::Cell;
use std::rc::Rc;
use std::time::Instant;

use gpui::prelude::FluentBuilder;
use gpui::{
    canvas, div, px, App, Bounds, Context, Entity, FocusHandle, Focusable, FontWeight, Hsla,
    InteractiveElement, IntoElement, ParentElement, Pixels, Render, ScrollDelta, ScrollEvent,
    SharedString, StatefulInteractiveElement, Styled, Subscription, Window,
};
use jiff::tz::TimeZone;

use crate::backend::commands::YearPayload;
use crate::backend::settings::WeekStart;
use crate::ui::logic::format::long_month;
use crate::ui::logic::weekwindow::{
    is_weekend_column, momentum_tail, pan_commit, rotate_weekdays, row_week_in, spring_at,
    spring_plan, velocity_of_at, PanSample, PAGE_FLICK_PX_PER_MS,
};
use crate::ui::state::{CalendarStore, YEAR_MAX, YEAR_MIN};
use crate::ui::theme_gpui::{with_alpha, ThemeTokens};

use super::{handle_day_pick, local_day_start_ms};

const MIN_YEAR_PAGE_H: f64 = 520.0;

// A flick is measured in screen pixels, not years/ms: increasing the window
// height must not make it harder to turn a page.
fn year_target(x: f64, v: f64, height: f64) -> f64 {
    if x.abs() >= 1.0 {
        return x.round();
    }
    if x.abs() * height < 32.0 {
        return 0.0;
    }
    if v.abs() * height >= PAGE_FLICK_PX_PER_MS {
        return if x * v > 0.0 { x.signum() } else { 0.0 };
    }
    if x.abs() >= 0.25 {
        x.signum()
    } else {
        0.0
    }
}

#[test]
fn year_flicks_are_independent_of_window_height() {
    for h in [520.0, 900.0, 1440.0] {
        for dir in [-1.0, 1.0] {
            assert_eq!(year_target(dir * 60.0 / h, dir * 0.4 / h, h), dir);
            assert_eq!(year_target(dir * 15.0 / h, dir / h, h), 0.0);
            assert_eq!(year_target(dir * 0.3, 0.0, h), dir);
            assert_eq!(year_target(dir * 0.3, -dir / h, h), 0.0);
            assert_eq!(year_target(dir * 2.1, 0.0, h), dir * 2.0);
        }
    }
}

// Keep the visual position continuous, but measure each new flick from
// finger-down and apply it to the last requested year, not the painted year.
fn chained_target(x: f64, start: f64, pending: f64, v: f64, height: f64) -> f64 {
    pending + year_target(x - start, v, height)
}

#[test]
fn interrupted_year_flicks_advance_from_the_pending_year() {
    for dir in [-1.0, 1.0] {
        for progress in [0.1, 0.6, 0.99] {
            let start = dir * progress;
            let flick =
                |delta: f64| chained_target(start + delta, start, dir, delta / 150.0, 900.0);
            assert_eq!(flick(dir * 0.08), 2.0 * dir);
            assert_eq!(flick(-dir * 0.08), 0.0);
            assert_eq!(flick(0.0), dir);
        }
    }
}

pub struct YearGrid {
    store: Entity<CalendarStore>,
    focus_handle: FocusHandle,
    scroll_bounds: Rc<Cell<Bounds<Pixels>>>,
    pan_years: f64,
    gesture_start: f64,
    pending_year: Option<i32>,
    pan_active: bool,
    pan_handed: i64,
    pan_page_h: f64,
    pan_samples: Vec<PanSample>,
    pan_settling: bool,
    pan_lull_gen: u64,
    pan_tail_at: f64,
    pan_tail_sign: f64,
    pan_tail_abs: f64,
    pan_touch_active: bool,
    wheel_year: Option<i32>,
    epoch: Instant,
    _sub: Subscription,
}

impl YearGrid {
    pub fn new(store: Entity<CalendarStore>, cx: &mut Context<Self>) -> Self {
        let sub = cx.observe(&store, |grid, store, cx| {
            if grid
                .wheel_year
                .is_some_and(|y| y != store.read(cx).year_num)
            {
                grid.pan_years = 0.0;
                grid.pan_active = false;
                grid.wheel_year = None;
            }
            cx.notify();
        });
        Self {
            store,
            focus_handle: cx.focus_handle(),
            scroll_bounds: Rc::new(Cell::new(Bounds::default())),
            pan_years: 0.0,
            gesture_start: 0.0,
            pending_year: None,
            pan_active: false,
            pan_handed: 0,
            pan_page_h: 0.0,
            pan_samples: Vec::new(),
            pan_settling: false,
            pan_lull_gen: 0,
            pan_tail_at: 0.0,
            pan_tail_sign: 0.0,
            pan_tail_abs: 0.0,
            pan_touch_active: false,
            wheel_year: None,
            epoch: Instant::now(),
            _sub: sub,
        }
    }

    fn needs_year_reload(store: &CalendarStore) -> bool {
        let y = store.year_num;
        let prev = (y - 1).clamp(YEAR_MIN, YEAR_MAX);
        let next = (y + 1).clamp(YEAR_MIN, YEAR_MAX);
        !store.year_cache.contains_key(&prev)
            || !store.year_cache.contains_key(&y)
            || !store.year_cache.contains_key(&next)
    }

    fn settle_pan(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pan_lull_gen += 1;
        if self.pan_page_h <= 0.0 {
            self.pan_years = 0.0;
            self.pan_active = false;
            self.pan_handed = 0;
            self.pan_settling = false;
            cx.notify();
            return;
        }
        let x = self.pan_handed as f64 + self.pan_years;
        let t_ms = self.epoch.elapsed().as_secs_f64() * 1000.0;
        let v = velocity_of_at(&self.pan_samples, t_ms, 100.0);
        self.pan_samples.clear();
        self.pan_tail_at = t_ms;

        let origin = self.store.read(cx).year_num + self.pan_handed as i32;
        let pending = origin - self.pending_year.unwrap_or(origin);
        let target = chained_target(
            x,
            self.gesture_start,
            f64::from(pending),
            v,
            self.pan_page_h,
        )
        .clamp(f64::from(origin - YEAR_MAX), f64::from(origin - YEAR_MIN));
        self.pending_year = Some(origin - target as i32);
        let mut plan = spring_plan(x, target, v);
        plan.omega = plan.omega.max(0.036);
        if target == self.pan_handed as f64 {
            // Short drags returning to the same range should settle promptly.
            plan.omega = plan.omega.max(0.045);
        }
        let started = Instant::now();
        self.pan_settling = true;
        let gen = self.pan_lull_gen;
        let entity = cx.entity();
        schedule_year_pan_step(entity, plan, started, gen, window);
    }

    fn handle_wheel(&mut self, ev: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(phase) = super::grid_scroll_phase(ev.touch_phase) else {
            cx.stop_propagation();
            return;
        };
        if phase == gpui::TouchPhase::Started {
            self.gesture_start = if self.pending_year.is_some() {
                self.pan_years
            } else {
                0.0
            };
            self.wheel_year = None;
            self.pan_touch_active = true;
            // A new finger contact can start with zero delta. Stop the old
            // spring now, preserving its on-screen offset for the next move.
            self.pan_lull_gen += 1;
            self.pan_settling = false;
            self.pan_handed = 0;
            self.pan_samples.clear();
        } else if phase == gpui::TouchPhase::Ended {
            self.pan_touch_active = false;
        }
        if self.store.read(cx).has_overlays() {
            return;
        }
        let (dx, dy) = match ev.delta {
            ScrollDelta::Pixels(p) => (f32::from(p.x) as f64, f32::from(p.y) as f64),
            ScrollDelta::Lines(l) => (f64::from(l.x) * 24.0, f64::from(l.y) * 24.0),
        };
        let vertical = dy.abs() >= dx.abs() && dy.abs() > 0.0;
        let tracking = self.pan_active && !self.pan_settling;
        let t_ms = self.epoch.elapsed().as_secs_f64() * 1000.0;

        if self.pan_settling {
            if phase != gpui::TouchPhase::Started
                && (phase == gpui::TouchPhase::Ended
                    || momentum_tail(
                        self.pan_tail_sign,
                        self.pan_tail_abs,
                        self.pan_tail_at,
                        dy,
                        t_ms,
                    ))
            {
                self.pan_tail_at = t_ms;
                if dy != 0.0 {
                    self.pan_tail_abs = dy.abs();
                }
                cx.stop_propagation();
                return;
            }
        }
        if !vertical && (!tracking || !self.pan_touch_active) && phase != gpui::TouchPhase::Ended {
            return;
        }
        cx.stop_propagation();

        if phase == gpui::TouchPhase::Ended {
            if !tracking {
                return;
            }
            self.pan_tail_at = t_ms;
            if dy != 0.0 {
                self.pan_tail_sign = dy.signum();
                self.pan_tail_abs = dy.abs();
            }
            self.settle_pan(window, cx);
            return;
        }

        if !tracking || !self.pan_touch_active {
            let vp_h = f32::from(self.scroll_bounds.get().size.height) as f64;
            self.pan_page_h = vp_h.max(MIN_YEAR_PAGE_H);
            self.pan_settling = false;
            self.pan_handed = 0;
            self.pan_samples.clear();
        }
        if self.pan_page_h <= 1.0 {
            return;
        }

        self.pan_active = true;
        let delta_years = dy / self.pan_page_h;
        self.pan_tail_at = t_ms;
        if dy != 0.0 {
            self.pan_tail_sign = dy.signum();
            self.pan_tail_abs = dy.abs();
        }
        self.pan_samples.push(PanSample {
            t: t_ms,
            days: delta_years,
        });
        if self.pan_samples.len() > 12 {
            self.pan_samples.remove(0);
        }

        self.pan_years += delta_years;
        let year_num = self.store.read(cx).year_num;
        if year_num <= YEAR_MIN && self.pan_years > 0.0 {
            self.pan_years = 0.0;
        } else if year_num >= YEAR_MAX && self.pan_years < 0.0 {
            self.pan_years = 0.0;
        }

        let (shift, rest) = pan_commit(self.pan_years);
        if shift != 0 {
            self.pan_years = rest;
            self.pan_handed -= shift;
            self.store.update(cx, |s, cx| {
                if s.pan_year(shift as i32) && Self::needs_year_reload(s) {
                    s.load_active_view(cx);
                }
                cx.notify();
            });
        }

        self.pan_lull_gen += 1;
        // A wheel has no finger-lift event. Leave partial years visible
        // instead of treating a pause between ticks as a release.
        if !self.pan_touch_active {
            self.pending_year = None;
            self.wheel_year = Some(self.store.read(cx).year_num);
            self.pan_handed = 0;
            self.pan_samples.clear();
        }
        cx.notify();
    }

    #[allow(clippy::too_many_arguments)]
    fn render_year_page(
        &self,
        year: &YearPayload,
        t: &ThemeTokens,
        dow_labels: &[&'static str],
        week_start: WeekStart,
        show_week_numbers: bool,
        today_start: i64,
        tz: &TimeZone,
        is_primary: bool,
        page_h: Option<f32>,
    ) -> gpui::AnyElement {
        let weekend_bg = t.weekend_tint;
        let year_key = year.year as usize;

        // 4 columns x 3 rows of mini-months
        let rows_of_months = year.months.chunks(4).enumerate().map(|(row_idx, chunk)| {
            div()
                .w_full()
                .flex()
                .flex_row()
                .gap(px(20.0))
                .children(chunk.iter().enumerate().map(|(col_idx, m)| {
                    let month_name = long_month(m.month as i8);
                    let total_cells = m.lead_blanks + m.days.len();
                    let num_rows = total_cells.div_ceil(7);

                    let week_rows = (0..num_rows).map(|r| {
                        let row_week_num = show_week_numbers.then(|| {
                            let base_ms = jiff::civil::date(year.year as i16, m.month as i8, 1)
                                .at(0, 0, 0, 0)
                                .to_zoned(tz.clone())
                                .map_or(0, |z| z.timestamp().as_millisecond());
                            let offset_days = (r as i64) * 7 - (m.lead_blanks as i64);
                            let row_start_ms = base_ms + offset_days * 86_400_000;
                            row_week_in(row_start_ms, tz)
                        });

                        div()
                            .w_full()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(1.0))
                            .when_some(row_week_num, |el, wn| {
                                el.child(
                                    div()
                                        .w(px(20.0))
                                        .flex_none()
                                        .text_center()
                                        .text_size(px(9.0))
                                        .text_color(Hsla::from(t.muted))
                                        .child(SharedString::from(format!("{wn}"))),
                                )
                            })
                            .children((0..7).map(|c| {
                                let is_wknd = is_weekend_column(c, week_start);
                                let idx = (r * 7 + c) as isize - (m.lead_blanks as isize);
                                if idx < 0 || (idx as usize) >= m.days.len() {
                                    return div().flex_1().h(px(22.0)).into_any_element();
                                }
                                let d = &m.days[idx as usize];
                                let is_today = d.start_ms == today_start;
                                let store_pick = self.store.clone();
                                let d_ms = d.start_ms;
                                let id_num =
                                    year_key * 1024 + (row_idx * 4 + col_idx) * 64 + (r * 7 + c);

                                let d_idx = idx as usize;
                                let m_idx = row_idx * 4 + col_idx;
                                div()
                                    .id(("year-day", id_num))
                                    .when(is_primary, |el| {
                                        el.debug_selector(move || {
                                            format!("year-day-{m_idx}-{d_idx}")
                                        })
                                    })
                                    .relative()
                                    .flex_1()
                                    .h(px(22.0))
                                    .rounded(px(999.0))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_size(t.scale.px(10.5))
                                    .when(is_wknd && !is_today && !d.unsynced, |el| {
                                        el.bg(Hsla::from(weekend_bg))
                                    })
                                    .when(d.unsynced && !is_today, |el| {
                                        el.bg(Hsla::from(with_alpha(t.hairline, 0.75)))
                                            .border_1()
                                            .border_dashed()
                                            .border_color(Hsla::from(with_alpha(t.muted, 0.35)))
                                            .text_color(Hsla::from(t.muted))
                                    })
                                    .when(!d.unsynced && !is_today, |el| {
                                        el.text_color(Hsla::from(t.text))
                                    })
                                    .when(is_today, |el| {
                                        el.bg(Hsla::from(t.accent_fill))
                                            .text_color(Hsla::from(t.on_accent))
                                            .font_weight(FontWeight::SEMIBOLD)
                                    })
                                    .when(!is_today, |el| el.hover(|s| s.bg(Hsla::from(t.surface))))
                                    .on_click(move |_, _, cx| {
                                        handle_day_pick(&store_pick, d_ms, cx);
                                    })
                                    .child(SharedString::from(format!("{}", d.day)))
                                    .when(d.has_all_day, |el| {
                                        el.child(
                                            div()
                                                .absolute()
                                                .bottom(px(1.5))
                                                .w(px(3.0))
                                                .h(px(3.0))
                                                .rounded(px(999.0))
                                                .bg(Hsla::from(if is_today {
                                                    t.bg
                                                } else {
                                                    t.accent
                                                })),
                                        )
                                    })
                                    .into_any_element()
                            }))
                    });

                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_size(t.scale.px(12.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(Hsla::from(t.text))
                                .child(month_name),
                        )
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .flex_row()
                                .gap(px(1.0))
                                .when(show_week_numbers, |el| {
                                    el.child(div().w(px(20.0)).flex_none())
                                })
                                .children(dow_labels.iter().enumerate().map(|(ci, lbl)| {
                                    let is_wknd = is_weekend_column(ci, week_start);
                                    div()
                                        .flex_1()
                                        .text_center()
                                        .text_size(px(9.0))
                                        .text_color(Hsla::from(if is_wknd {
                                            with_alpha(t.muted, 0.7)
                                        } else {
                                            with_alpha(t.text, 0.75)
                                        }))
                                        .child(*lbl)
                                })),
                        )
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .flex_col()
                                .gap(px(1.0))
                                .children(week_rows),
                        )
                }))
        });

        div()
            .w_full()
            .when_some(page_h, |el, h| el.h(px(h)).flex_none())
            .when(page_h.is_none(), |el| el.min_h_full())
            .p(px(4.0))
            .flex()
            .flex_col()
            .gap(px(20.0))
            .child(
                div()
                    .w_full()
                    .pb(px(4.0))
                    .border_b_1()
                    .border_color(Hsla::from(t.hairline))
                    .text_size(t.scale.px(14.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(Hsla::from(t.muted))
                    .child(SharedString::from(format!("{}", year.year))),
            )
            .children(rows_of_months)
            .into_any_element()
    }
}

fn schedule_year_pan_step(
    entity: Entity<YearGrid>,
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
                    if st.pan_year(shift as i32) && YearGrid::needs_year_reload(st) {
                        st.load_active_view(cx);
                    }
                    cx.notify();
                });
            }
            grid.pan_years = rest;
            if s.done {
                grid.pan_years = 0.0;
                grid.pending_year = None;
                grid.pan_handed = 0;
                grid.pan_settling = false;
                grid.pan_active = false;
                grid.store.update(cx, |st, cx| {
                    if YearGrid::needs_year_reload(st) {
                        st.load_active_view(cx);
                    }
                });
            } else {
                keep_going = true;
            }
            cx.notify();
        });
        if keep_going {
            schedule_year_pan_step(entity, plan, started, gen, window);
        }
    });
}

impl Focusable for YearGrid {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for YearGrid {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (t, year_opt, year_num, year_cache, week_start, show_week_numbers, tz) = {
            let s = self.store.read(cx);
            (
                s.tokens.clone(),
                s.year.clone(),
                s.year_num,
                s.year_cache.clone(),
                s.week_start,
                s.show_week_numbers,
                s.tz(),
            )
        };

        let Some(year) = year_opt else {
            return div()
                .id("year-grid-loading")
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_size(t.scale.px(13.0))
                .text_color(Hsla::from(t.muted))
                .child("Loading…")
                .into_any_element();
        };

        let dow_labels = rotate_weekdays(&["M", "T", "W", "T", "F", "S", "S"], week_start);
        let today_start = local_day_start_ms(crate::now_ms(), &tz);
        let scroll_cap = self.scroll_bounds.clone();
        let vp_h = f32::from(self.scroll_bounds.get().size.height) as f64;
        let page_h = if self.pan_page_h > 1.0 && self.pan_active {
            self.pan_page_h
        } else {
            vp_h.max(MIN_YEAR_PAGE_H)
        };

        let track_el = if self.pan_active {
            let mut strip: Vec<YearPayload> = Vec::with_capacity(3);
            let mut center_idx = 0usize;
            for offset in [-1, 0, 1] {
                let target_y = year_num + offset;
                if target_y < YEAR_MIN || target_y > YEAR_MAX {
                    continue;
                }
                let payload = if offset == 0 {
                    Some(
                        year_cache
                            .get(&target_y)
                            .cloned()
                            .unwrap_or_else(|| year.clone()),
                    )
                } else {
                    year_cache.get(&target_y).cloned()
                };
                if let Some(p) = payload {
                    if offset == 0 {
                        center_idx = strip.len();
                    }
                    strip.push(p);
                }
            }
            let track_mt_px = ((self.pan_years - center_idx as f64) * page_h) as f32;
            div()
                .w_full()
                .mt(px(track_mt_px))
                .flex()
                .flex_col()
                .children(strip.iter().enumerate().map(|(i, yp)| {
                    self.render_year_page(
                        yp,
                        &t,
                        &dow_labels,
                        week_start,
                        show_week_numbers,
                        today_start,
                        &tz,
                        i == center_idx,
                        Some(page_h as f32),
                    )
                }))
                .into_any_element()
        } else {
            self.render_year_page(
                &year,
                &t,
                &dow_labels,
                week_start,
                show_week_numbers,
                today_start,
                &tz,
                true,
                None,
            )
        };

        div()
            .id("year-grid-root")
            .debug_selector(|| "year-grid-root".to_string())
            .relative()
            .size_full()
            .overflow_hidden()
            .on_scroll(cx.listener(Self::handle_wheel))
            .child(
                // Measure the viewport, not the canvas's intrinsic (zero) height.
                canvas(move |b, _, _| scroll_cap.set(b), |_, _, _, _| {})
                    .absolute()
                    .inset_0()
                    .size_full(),
            )
            .child(track_el)
            .into_any_element()
    }
}
