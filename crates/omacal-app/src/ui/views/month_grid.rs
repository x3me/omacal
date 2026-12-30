use std::cell::Cell;
use std::rc::Rc;
use std::time::Instant;

use gpui::prelude::FluentBuilder;
use gpui::{
    canvas, div, px, relative, App, Bounds, Context, Entity, FocusHandle, Focusable, FontWeight,
    Hsla, InteractiveElement, IntoElement, MouseButton, MouseDownEvent, MouseUpEvent,
    ParentElement, Pixels, Render, ScrollDelta, ScrollEvent, SharedString,
    StatefulInteractiveElement, Styled, Subscription, Window,
};

use crate::backend::commands::MonthPayload;
use crate::ui::components::{Checkbox, LockGlyph, PriorityMarks};
use crate::ui::logic::drag::{began_drag, Rect, DRAG_THRESHOLD_PX};
use crate::ui::logic::eventform::{is_free, is_private, is_unsaved};
use crate::ui::logic::filmstrip::MONTH_GRID_TIMED_LIMIT;
use crate::ui::logic::format::{weather_date_key_in, zoned_at};
use crate::ui::logic::keyboardnav::cursor_names_event;
use crate::ui::logic::taskchips::task_chips_in;
use crate::ui::logic::weekwindow::{
    is_weekend_column, momentum_tail, pan_commit, rotate_weekdays, row_week_in, settle_target,
    spring_at, spring_plan, velocity_of_at, PanSample, SettleOpts, FLICK_MIN_PX_PER_MS,
    FLING_MIN_V,
};
use crate::ui::state::CalendarStore;
use crate::ui::theme_gpui::{color_mix_srgb, parse_hex_rgba, with_alpha};

use super::{
    handle_day_pick, local_day_start_ms, open_new_event_on_day, open_occurrence,
    rect_from_bounds_or, render_calendar_colors,
};

const BAR_ROW_H: f32 = 17.0;
const MONTH_PAN_LULL_MS: u64 = 120;
const MONTH_MIN_ROW_H: f64 = 76.0;

pub struct MonthGrid {
    store: Entity<CalendarStore>,
    focus_handle: FocusHandle,
    scroll_bounds: Rc<Cell<Bounds<Pixels>>>,
    right_press: super::RightPressCell,
    pan_rows: f64,
    pan_active: bool,
    pan_handed: i64,
    pan_row_h: f64,
    pan_samples: Vec<PanSample>,
    pan_settling: bool,
    pan_lull_gen: u64,
    pan_tail_at: f64,
    pan_tail_sign: f64,
    pan_tail_abs: f64,
    pan_touch_active: bool,
    epoch: Instant,
    _sub: Subscription,
}

impl MonthGrid {
    pub fn new(store: Entity<CalendarStore>, cx: &mut Context<Self>) -> Self {
        let sub = cx.observe(&store, |_this, _store, cx| cx.notify());
        Self {
            store,
            focus_handle: cx.focus_handle(),
            scroll_bounds: Rc::new(Cell::new(Bounds::default())),
            right_press: Rc::new(Cell::new(None)),
            pan_rows: 0.0,
            pan_active: false,
            pan_handed: 0,
            pan_row_h: 0.0,
            pan_samples: Vec::new(),
            pan_settling: false,
            pan_lull_gen: 0,
            pan_tail_at: 0.0,
            pan_tail_sign: 0.0,
            pan_tail_abs: 0.0,
            pan_touch_active: false,
            epoch: Instant::now(),
            _sub: sub,
        }
    }

    fn needs_month_reload(store: &CalendarStore) -> bool {
        let Some(m) = store.month.as_ref() else {
            return true;
        };
        if m.rows.len() <= 6 {
            return true;
        }
        let top_ms = store.month_visible_start_ms();
        let Some(pos) = m
            .rows
            .iter()
            .position(|r| r.cells.first().is_some_and(|c| c.start_ms == top_ms))
        else {
            return true;
        };
        pos < 2 || pos + 6 + 2 > m.rows.len()
    }

    fn settle_pan(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pan_lull_gen += 1;
        if self.pan_row_h <= 0.0 {
            self.pan_rows = 0.0;
            self.pan_active = false;
            self.pan_handed = 0;
            self.pan_settling = false;
            cx.notify();
            return;
        }
        let x = self.pan_handed as f64 + self.pan_rows;
        let t_ms = self.epoch.elapsed().as_secs_f64() * 1000.0;
        let v = velocity_of_at(&self.pan_samples, t_ms, 100.0);
        self.pan_samples.clear();
        self.pan_tail_at = t_ms;

        let target = settle_target(
            x,
            v,
            SettleOpts {
                page: 6.0,
                pager: false,
                min_v: (FLICK_MIN_PX_PER_MS / self.pan_row_h).max(FLING_MIN_V),
                strong_v: None,
                strong_x: None,
                tau: None,
                align: None,
            },
        );
        let mut plan = spring_plan(x, target, v);
        if target == self.pan_handed as f64 {
            // Short drags returning to the same range should settle promptly.
            plan.omega = plan.omega.max(0.045);
        }
        let started = Instant::now();
        self.pan_settling = true;
        let gen = self.pan_lull_gen;
        let entity = cx.entity();
        schedule_month_pan_step(entity, plan, started, gen, window);
    }

    fn handle_wheel(&mut self, ev: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(phase) = super::grid_scroll_phase(ev.touch_phase) else {
            cx.stop_propagation();
            return;
        };
        if phase == gpui::TouchPhase::Started {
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
        if !vertical && !tracking {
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

        if !tracking {
            let vp_h = f32::from(self.scroll_bounds.get().size.height) as f64;
            self.pan_row_h = (vp_h / 6.0).max(MONTH_MIN_ROW_H);
            self.pan_settling = false;
            self.pan_handed = 0;
            self.pan_samples.clear();
        }
        if self.pan_row_h <= 1.0 {
            return;
        }

        self.pan_active = true;
        let delta_rows = dy / self.pan_row_h;
        self.pan_tail_at = t_ms;
        if dy != 0.0 {
            self.pan_tail_sign = dy.signum();
            self.pan_tail_abs = dy.abs();
        }
        self.pan_samples.push(PanSample {
            t: t_ms,
            days: delta_rows,
        });
        if self.pan_samples.len() > 12 {
            self.pan_samples.remove(0);
        }

        self.pan_rows += delta_rows;
        let (shift, rest) = pan_commit(self.pan_rows);
        if shift != 0 {
            self.pan_rows = rest;
            self.pan_handed -= shift;
            self.store.update(cx, |s, cx| {
                s.pan_month_weeks(shift);
                if Self::needs_month_reload(s) {
                    s.load_active_view(cx);
                }
                cx.notify();
            });
        }

        self.pan_lull_gen += 1;
        if !self.pan_touch_active {
            let gen = self.pan_lull_gen;
            let entity = cx.entity();
            cx.spawn_in(window, async move |_this, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(MONTH_PAN_LULL_MS))
                    .await;
                let _ = cx.update(|window, cx| {
                    entity.update(cx, |grid, cx| {
                        if grid.pan_active
                            && !grid.pan_settling
                            && !grid.pan_touch_active
                            && grid.pan_lull_gen == gen
                        {
                            grid.settle_pan(window, cx);
                        }
                    });
                });
            })
            .detach();
        }
        cx.notify();
    }
}

fn schedule_month_pan_step(
    entity: Entity<MonthGrid>,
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
                    st.pan_month_weeks(shift);
                    if MonthGrid::needs_month_reload(st) {
                        st.load_active_view(cx);
                    }
                    cx.notify();
                });
            }
            grid.pan_rows = rest;
            if s.done {
                grid.pan_rows = 0.0;
                grid.pan_handed = 0;
                grid.pan_settling = false;
                grid.pan_active = false;
                grid.store.update(cx, |st, cx| {
                    if MonthGrid::needs_month_reload(st) {
                        st.load_active_view(cx);
                    }
                });
            } else {
                keep_going = true;
            }
            cx.notify();
        });
        if keep_going {
            schedule_month_pan_step(entity, plan, started, gen, window);
        }
    });
}

impl Focusable for MonthGrid {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for MonthGrid {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now_ms = crate::now_ms();
        let (
            t,
            month_opt,
            week_start,
            show_week_numbers,
            tz,
            kbd_cursor,
            week_tasks,
            visible_top_ms,
            anchor_ms,
        ) = {
            let s = self.store.read(cx);
            let tz = s.tz();
            (
                s.tokens.clone(),
                s.effective_month(),
                s.week_start,
                s.show_week_numbers,
                tz.clone(),
                if s.keyboard_active {
                    Some(s.keyboard_cursor)
                } else {
                    None
                },
                task_chips_in(&s.tasks, now_ms, &s.task_lists, &tz),
                s.month_visible_start_ms(),
                s.anchor_ms,
            )
        };

        let Some(month): Option<MonthPayload> = month_opt else {
            return div()
                .id("month-grid-loading")
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_size(t.scale.px(13.0))
                .text_color(Hsla::from(t.muted))
                .child("Loading…")
                .into_any_element();
        };

        let dow_labels = rotate_weekdays(
            &["MON", "TUE", "WED", "THU", "FRI", "SAT", "SUN"],
            week_start,
        );
        let today_start = local_day_start_ms(now_ms, &tz);
        let radii = t.event_radii();
        let fill_alpha = (1.0 - t.event_transparency / 100.0) as f32;
        let today_bg = if t.is_dark {
            with_alpha(t.today_tint, (t.today_tint.a * 1.9).min(0.16))
        } else {
            color_mix_srgb(t.today_tint, t.bg, 90.0)
        };
        let weekend_bg = t.weekend_tint;
        let anchor_z = zoned_at(anchor_ms, &tz);
        let (active_year, active_month) = (anchor_z.year(), anchor_z.month());

        let vis_start = month
            .rows
            .iter()
            .position(|r| {
                r.cells
                    .first()
                    .is_some_and(|c| c.start_ms == visible_top_ms)
            })
            .unwrap_or_else(|| {
                if month.rows.len() > 6 {
                    month.rows.len().saturating_sub(6) / 2
                } else {
                    0
                }
            });
        let rendered_rows: &[crate::backend::commands::MonthRow] = if self.pan_active {
            &month.rows
        } else {
            let end = (vis_start + 6).min(month.rows.len());
            &month.rows[vis_start..end]
        };
        let vp_h = f32::from(self.scroll_bounds.get().size.height) as f64;
        let row_h = if self.pan_row_h > 1.0 && self.pan_active {
            self.pan_row_h
        } else {
            (vp_h / 6.0).max(MONTH_MIN_ROW_H)
        };
        let track_mt_px = if self.pan_active {
            ((self.pan_rows - vis_start as f64) * row_h) as f32
        } else {
            0.0
        };
        let pan_active = self.pan_active;

        let head = div()
            .w_full()
            .flex()
            .flex_row()
            .pb(px(6.0))
            .when(show_week_numbers, |el| {
                el.child(div().w(px(28.0)).flex_none())
            })
            .children(dow_labels.into_iter().enumerate().map(|(ci, lbl)| {
                let is_wknd = is_weekend_column(ci, week_start);
                div()
                    .flex_1()
                    .text_center()
                    .text_size(t.scale.px(11.0))
                    .text_color(Hsla::from(if is_wknd {
                        with_alpha(t.muted, 0.72)
                    } else {
                        with_alpha(t.text, 0.8)
                    }))
                    .child(lbl)
            }));

        let scroll_cap = self.scroll_bounds.clone();

        let rows_el = rendered_rows.iter().enumerate().map(|(ri, row)| {
            let week_num = (show_week_numbers && !row.cells.is_empty())
                .then(|| row_week_in(row.cells[0].start_ms, &tz));

            let lane_count = row
                .bars
                .iter()
                .map(|l| usize::from(l.lane) + 1)
                .max()
                .unwrap_or(0);
            let has_bar_more = !row.bar_overflow.is_empty();
            let bars_h = if lane_count == 0 && !has_bar_more {
                0.0
            } else {
                (lane_count as f32) * BAR_ROW_H + if has_bar_more { 15.0 } else { 0.0 } + 4.0
            };

            let bars_strip = (bars_h > 0.0).then(|| {
                div()
                    .relative()
                    .w_full()
                    .h(px(bars_h))
                    .py(px(2.0))
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .flex()
                            .flex_row()
                            .children((0..7).map(|ci| {
                                let is_wknd = is_weekend_column(ci, week_start);
                                div()
                                    .flex_1()
                                    .h_full()
                                    .when(ci > 0, |el| {
                                        el.border_l_1().border_color(Hsla::from(t.hairline))
                                    })
                                    .when(is_wknd, |el| el.bg(Hsla::from(weekend_bg)))
                            })),
                    )
                    .children(row.bars.iter().enumerate().filter_map(|(bi, lane)| {
                        let ev = row.bar_events.get(lane.idx)?;
                        let cal_rgba = parse_hex_rgba(&ev.color, t.accent);
                        let fill = with_alpha(color_mix_srgb(cal_rgba, t.bg, 16.0), fill_alpha);
                        let combined = ev.copies.len() > 1;
                        let ink = if combined {
                            t.text
                        } else {
                            t.event_text_color(&ev.color)
                        };
                        let free = is_free(ev);
                        let private = is_private(ev);
                        let pending = is_unsaved(ev)
                            || self
                                .store
                                .read(cx)
                                .pending_queue
                                .is_pending(ev.id, ev.start_ms);
                        let kbd_sel = kbd_cursor.is_some_and(|cur| {
                            row.cells
                                .iter()
                                .position(|c| c.start_ms == cur.day_start_ms)
                                .is_some_and(|col| {
                                    col >= usize::from(lane.start_col)
                                        && col <= usize::from(lane.end_col)
                                        && cursor_names_event(cur, cur.day_start_ms, ev)
                                })
                        });

                        let start_col = f32::from(lane.start_col);
                        let span = f32::from(lane.end_col.saturating_sub(lane.start_col) + 1);
                        let left_pct = (start_col / 7.0) * 100.0;
                        let width_pct = (span / 7.0) * 100.0;
                        let top_px = f32::from(lane.lane) * BAR_ROW_H + 2.0;

                        let label = if lane.cont_left {
                            format!("‹ {}", ev.title)
                        } else {
                            ev.title.clone()
                        };
                        let copy_colors: Vec<String> =
                            ev.copies.iter().map(|c| c.color.clone()).collect();

                        let bounds_cell = Rc::new(Cell::new(Bounds::default()));
                        let bounds_cap = bounds_cell.clone();
                        let bounds_open = bounds_cell.clone();
                        let bounds_edit = bounds_cell.clone();
                        let r_down = self.right_press.clone();
                        let r_up = self.right_press.clone();
                        let r_id_d = ev.id;
                        let r_start_d = ev.start_ms;
                        let r_id_u = ev.id;
                        let r_start_u = ev.start_ms;
                        let store_open = self.store.clone();
                        let store_edit = self.store.clone();
                        let ev_open = ev.clone();
                        let ev_edit = ev.clone();

                        Some(
                            div()
                                .absolute()
                                .top(px(top_px))
                                .left(relative(left_pct / 100.0))
                                .w(relative(width_pct / 100.0))
                                .px(px(2.0))
                                .child(
                                    div()
                                        .id(("month-bar", (ri << 10) + bi))
                                        .debug_selector(move || format!("month-bar-{ri}-{bi}"))
                                        .relative()
                                        .w_full()
                                        .h(px(BAR_ROW_H - 2.0))
                                        .overflow_hidden()
                                        .bg(Hsla::from(fill))
                                        .text_color(Hsla::from(ink))
                                        .cursor_pointer()
                                        .flex()
                                        .items_center()
                                        .pl(px(if free { 3.0 + t.event_spine_width } else { 6.0 }))
                                        .pr(px(if private { 16.0 } else { 6.0 }))
                                        .when(!lane.cont_left && !lane.cont_right, |el| {
                                            el.rounded(radii.chip)
                                        })
                                        .when(lane.cont_left && !lane.cont_right, |el| {
                                            el.rounded_r(radii.chip)
                                        })
                                        .when(!lane.cont_left && lane.cont_right, |el| {
                                            el.rounded_l(radii.chip)
                                        })
                                        .when(pending, |el| {
                                            el.opacity(0.62)
                                                .border_1()
                                                .border_dashed()
                                                .border_color(Hsla::from(cal_rgba))
                                        })
                                        .when(kbd_sel, |el| {
                                            el.border_2().border_color(Hsla::from(t.accent))
                                        })
                                        .child(div().absolute().inset_0().child(canvas(
                                            move |b, _, _| bounds_cap.set(b),
                                            |_, _, _, _| {},
                                        )))
                                        .child(if free {
                                            div()
                                                .absolute()
                                                .top_0()
                                                .bottom_0()
                                                .left_0()
                                                .w(px(3.0))
                                                .child(
                                                    div()
                                                        .absolute()
                                                        .top_0()
                                                        .bottom_0()
                                                        .left_0()
                                                        .w(px(1.0))
                                                        .bg(Hsla::from(cal_rgba)),
                                                )
                                                .child(
                                                    div()
                                                        .absolute()
                                                        .top_0()
                                                        .bottom_0()
                                                        .left(px(2.0))
                                                        .w(px(1.0))
                                                        .bg(Hsla::from(cal_rgba)),
                                                )
                                        } else if lane.cont_left {
                                            div()
                                                .absolute()
                                                .top_0()
                                                .bottom_0()
                                                .left_0()
                                                .w(px(t.event_spine_width))
                                                .border_l(px(t.event_spine_width))
                                                .border_dashed()
                                                .border_color(Hsla::from(cal_rgba))
                                        } else {
                                            div()
                                                .absolute()
                                                .top_0()
                                                .bottom_0()
                                                .left_0()
                                                .w(px(t.event_spine_width))
                                                .bg(Hsla::from(cal_rgba))
                                        })
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .text_size(t.scale.px(10.5))
                                                .whitespace_nowrap()
                                                .overflow_hidden()
                                                .text_ellipsis()
                                                .child(SharedString::from(label)),
                                        )
                                        .when(private, |el| {
                                            el.child(
                                                div()
                                                    .absolute()
                                                    .right(px(4.0))
                                                    .opacity(0.9)
                                                    .child(LockGlyph::new(ink).size_px(9.0)),
                                            )
                                        })
                                        .child(render_calendar_colors(
                                            &copy_colors,
                                            &[],
                                            2.0,
                                            t.accent,
                                        ))
                                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                            cx.stop_propagation();
                                        })
                                        .on_click(move |ev, _, cx| {
                                            cx.stop_propagation();
                                            let rect = rect_from_bounds_or(
                                                bounds_open.get(),
                                                Rect {
                                                    top: f32::from(ev.position().y) as f64,
                                                    left: f32::from(ev.position().x) as f64,
                                                    width: 120.0,
                                                    height: 16.0,
                                                },
                                            );
                                            open_occurrence(
                                                &store_open,
                                                ev_open.id,
                                                ev_open.start_ms,
                                                ev_open.end_ms,
                                                rect,
                                                ev_open.copies.clone(),
                                                false,
                                                cx,
                                            );
                                        })
                                        .on_mouse_down(
                                            MouseButton::Right,
                                            move |ev: &MouseDownEvent, _, cx| {
                                                cx.stop_propagation();
                                                r_down.set(Some((r_id_d, r_start_d, ev.position)));
                                            },
                                        )
                                        .on_mouse_up(
                                            MouseButton::Right,
                                            move |ev: &MouseUpEvent, _, cx| {
                                                cx.stop_propagation();
                                                let Some((id, start_ms, start)) = r_up.take()
                                                else {
                                                    return;
                                                };
                                                if id != r_id_u || start_ms != r_start_u {
                                                    return;
                                                }
                                                let dx = f32::from(ev.position.x - start.x) as f64;
                                                let dy = f32::from(ev.position.y - start.y) as f64;
                                                if !began_drag(dx, dy, DRAG_THRESHOLD_PX) {
                                                    let rect = rect_from_bounds_or(
                                                        bounds_edit.get(),
                                                        Rect {
                                                            top: f32::from(ev.position.y) as f64,
                                                            left: f32::from(ev.position.x) as f64,
                                                            width: 120.0,
                                                            height: 16.0,
                                                        },
                                                    );
                                                    open_occurrence(
                                                        &store_edit,
                                                        ev_edit.id,
                                                        ev_edit.start_ms,
                                                        ev_edit.end_ms,
                                                        rect,
                                                        ev_edit.copies.clone(),
                                                        true,
                                                        cx,
                                                    );
                                                }
                                            },
                                        ),
                                ),
                        )
                    }))
                    .when(has_bar_more, |el| {
                        el.child(
                            div()
                                .absolute()
                                .top(px(f32::from(month.lane_cap) * BAR_ROW_H + 2.0))
                                .left(px(4.0))
                                .text_size(px(10.0))
                                .text_color(Hsla::from(with_alpha(t.muted, 0.8)))
                                .child(SharedString::from(format!(
                                    "+{} more",
                                    row.bar_overflow.len()
                                ))),
                        )
                    })
            });

            let cells_el = row.cells.iter().enumerate().map(|(ci, cell)| {
                let is_today = cell.start_ms == today_start;
                let is_wknd = is_weekend_column(ci, week_start);
                let is_kbd_day = kbd_cursor.is_some_and(|c| c.day_start_ms == cell.start_ms);
                let cell_z = zoned_at(cell.start_ms, &tz);
                let in_month = cell_z.year() == active_year && cell_z.month() == active_month;
                let day_num = cell_z.day();
                let date_key = weather_date_key_in(cell.start_ms, &tz);

                let mut day_tasks = week_tasks.row.get(&date_key).cloned().unwrap_or_default();
                if let Some(timed_t) = week_tasks.timed.get(&date_key) {
                    day_tasks.extend(timed_t.iter().cloned());
                }

                let store_create = self.store.clone();
                let store_pick = self.store.clone();
                let store_more = self.store.clone();
                let cell_ms = cell.start_ms;

                div()
                    .id(("month-cell", ri * 7 + ci))
                    .debug_selector(move || format!("month-cell-{}", ri * 7 + ci))
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .min_h(px(76.0))
                    .px(px(4.0))
                    .py(px(3.0))
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .gap(px(1.0))
                    .when(ci > 0, |el| {
                        el.border_l_1().border_color(Hsla::from(t.hairline))
                    })
                    .when(is_wknd && !is_today, |el| el.bg(Hsla::from(weekend_bg)))
                    .when(is_today, |el| el.bg(Hsla::from(today_bg)).rounded(px(6.0)))
                    .when(is_kbd_day, |el| {
                        el.border_1()
                            .border_color(Hsla::from(with_alpha(t.accent, 0.45)))
                            .rounded(px(6.0))
                    })
                    .cursor_pointer()
                    .on_click(move |_, _, cx| {
                        open_new_event_on_day(&store_create, cell_ms, cx);
                    })
                    // Day number button -> jump to Day view
                    .child(
                        div()
                            .id(("month-day-num", ri * 7 + ci))
                            .debug_selector(move || format!("month-day-{}", ri * 7 + ci))
                            .self_start()
                            .cursor_pointer()
                            .text_size(t.scale.px(12.0))
                            .when(is_today, |el| {
                                el.min_w(px(18.0))
                                    .px(px(5.0))
                                    .py(px(1.0))
                                    .rounded(px(999.0))
                                    .bg(Hsla::from(t.accent_fill))
                                    .text_color(Hsla::from(t.on_accent))
                                    .font_weight(FontWeight::SEMIBOLD)
                            })
                            .when(!is_today && in_month, |el| {
                                el.text_color(Hsla::from(t.text))
                            })
                            .when(!is_today && !in_month, |el| {
                                el.text_color(Hsla::from(t.muted)).opacity(0.6)
                            })
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                handle_day_pick(&store_pick, cell_ms, cx);
                            })
                            .child(SharedString::from(format!("{day_num}"))),
                    )
                    // Timed event chips
                    .children(
                        cell.timed
                            .iter()
                            .take(MONTH_GRID_TIMED_LIMIT)
                            .enumerate()
                            .map(|(ti, ev)| {
                                let cal_rgba = parse_hex_rgba(&ev.color, t.accent);
                                let free = is_free(ev);
                                let private = is_private(ev);
                                let pending = is_unsaved(ev)
                                    || self
                                        .store
                                        .read(cx)
                                        .pending_queue
                                        .is_pending(ev.id, ev.start_ms);
                                let kbd_ev = kbd_cursor
                                    .is_some_and(|cur| cursor_names_event(cur, cell.start_ms, ev));
                                let copy_colors: Vec<String> =
                                    ev.copies.iter().map(|c| c.color.clone()).collect();

                                let bounds_cell = Rc::new(Cell::new(Bounds::default()));
                                let bounds_cap = bounds_cell.clone();
                                let bounds_open = bounds_cell.clone();
                                let bounds_edit = bounds_cell.clone();
                                let r_down = self.right_press.clone();
                                let r_up = self.right_press.clone();
                                let r_id_td = ev.id;
                                let r_start_td = ev.start_ms;
                                let r_id_tu = ev.id;
                                let r_start_tu = ev.start_ms;
                                let store_open = self.store.clone();
                                let store_edit = self.store.clone();
                                let ev_open = ev.clone();
                                let ev_edit = ev.clone();

                                div()
                                    .id(("month-timed", (ri * 7 + ci) * 16 + ti))
                                    .debug_selector(move || {
                                        format!("month-timed-{}-{ti}", ri * 7 + ci)
                                    })
                                    .relative()
                                    .w_full()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .cursor_pointer()
                                    .when(!cell.in_month, |el| el.opacity(0.55))
                                    .when(pending, |el| {
                                        el.opacity(0.62)
                                            .border_1()
                                            .border_dashed()
                                            .border_color(Hsla::from(cal_rgba))
                                            .rounded(px(3.0))
                                    })
                                    .when(kbd_ev, |el| {
                                        el.border_1()
                                            .border_color(Hsla::from(t.accent))
                                            .rounded(px(3.0))
                                    })
                                    .child(div().absolute().inset_0().child(canvas(
                                        move |b, _, _| bounds_cap.set(b),
                                        |_, _, _, _| {},
                                    )))
                                    .child(
                                        div()
                                            .flex_none()
                                            .w(px(6.0))
                                            .h(px(6.0))
                                            .rounded(px(999.0))
                                            .when(free, |el| {
                                                el.border_1().border_color(Hsla::from(cal_rgba))
                                            })
                                            .when(!free, |el| el.bg(Hsla::from(cal_rgba))),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_size(t.scale.px(10.5))
                                            .text_color(Hsla::from(t.text))
                                            .whitespace_nowrap()
                                            .overflow_hidden()
                                            .text_ellipsis()
                                            .child(SharedString::from(ev.title.clone())),
                                    )
                                    .when(private, |el| {
                                        el.child(
                                            div()
                                                .flex_none()
                                                .opacity(0.75)
                                                .child(LockGlyph::new(t.text).size_px(9.0)),
                                        )
                                    })
                                    .child(render_calendar_colors(&copy_colors, &[], 2.0, t.accent))
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation()
                                    })
                                    .on_click(move |ev, _, cx| {
                                        cx.stop_propagation();
                                        let rect = rect_from_bounds_or(
                                            bounds_open.get(),
                                            Rect {
                                                top: f32::from(ev.position().y) as f64,
                                                left: f32::from(ev.position().x) as f64,
                                                width: 120.0,
                                                height: 16.0,
                                            },
                                        );
                                        open_occurrence(
                                            &store_open,
                                            ev_open.id,
                                            ev_open.start_ms,
                                            ev_open.end_ms,
                                            rect,
                                            ev_open.copies.clone(),
                                            false,
                                            cx,
                                        );
                                    })
                                    .on_mouse_down(
                                        MouseButton::Right,
                                        move |ev: &MouseDownEvent, _, cx| {
                                            cx.stop_propagation();
                                            r_down.set(Some((r_id_td, r_start_td, ev.position)));
                                        },
                                    )
                                    .on_mouse_up(
                                        MouseButton::Right,
                                        move |ev: &MouseUpEvent, _, cx| {
                                            cx.stop_propagation();
                                            let Some((id, start_ms, start)) = r_up.take() else {
                                                return;
                                            };
                                            if id != r_id_tu || start_ms != r_start_tu {
                                                return;
                                            }
                                            let dx = f32::from(ev.position.x - start.x) as f64;
                                            let dy = f32::from(ev.position.y - start.y) as f64;
                                            if !began_drag(dx, dy, DRAG_THRESHOLD_PX) {
                                                let rect = rect_from_bounds_or(
                                                    bounds_edit.get(),
                                                    Rect {
                                                        top: f32::from(ev.position.y) as f64,
                                                        left: f32::from(ev.position.x) as f64,
                                                        width: 120.0,
                                                        height: 16.0,
                                                    },
                                                );
                                                open_occurrence(
                                                    &store_edit,
                                                    ev_edit.id,
                                                    ev_edit.start_ms,
                                                    ev_edit.end_ms,
                                                    rect,
                                                    ev_edit.copies.clone(),
                                                    true,
                                                    cx,
                                                );
                                            }
                                        },
                                    )
                            }),
                    )
                    // Task chips due on this day
                    .children(day_tasks.into_iter().take(2).map(|chip| {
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
                        let cid_u = chip.id.unsigned_abs() as usize;
                        let store_chk = self.store.clone();
                        div()
                            .id(("month-tchip", (ri * 7 + ci) * 1000 + cid_u))
                            .w_full()
                            .px(px(3.0))
                            .py(px(1.0))
                            .rounded(px(3.0))
                            .bg(Hsla::from(bg))
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(|_, _, cx| cx.stop_propagation())
                            .child(
                                Checkbox::new(("m-tchk", (ri * 7 + ci) * 1000 + cid_u), false, &t)
                                    .disabled(!chip.can_write)
                                    .on_toggle(move |_, _, cx| {
                                        store_chk.update(cx, |s, cx| {
                                            s.set_task_completed(cid, true, cx);
                                        });
                                    }),
                            )
                            .child(PriorityMarks::new(chip.priority, &t))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(t.scale.px(10.0))
                                    .text_color(Hsla::from(t.text))
                                    .whitespace_nowrap()
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .child(SharedString::from(chip.summary)),
                            )
                    }))
                    // Cell +N more -> jump to Day view
                    .when(cell.timed.len() > MONTH_GRID_TIMED_LIMIT, |el| {
                        el.child(
                            div()
                                .id(("month-more", ri * 7 + ci))
                                .cursor_pointer()
                                .text_size(px(10.0))
                                .text_color(Hsla::from(with_alpha(t.muted, 0.8)))
                                .hover(|s| s.text_color(Hsla::from(t.text)))
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    handle_day_pick(&store_more, cell_ms, cx);
                                })
                                .child(SharedString::from(format!(
                                    "+{} more",
                                    cell.timed.len() - MONTH_GRID_TIMED_LIMIT
                                ))),
                        )
                    })
            });

            div()
                .when(pan_active, |el| el.h(px(row_h as f32)).flex_none())
                .when(!pan_active, |el| el.flex_1().min_h(px(76.0)))
                .w_full()
                .flex()
                .flex_row()
                .when(ri > 0, |el| {
                    el.border_t_1().border_color(Hsla::from(t.hairline))
                })
                .when_some(week_num, |el, wn| {
                    el.child(
                        div()
                            .flex_none()
                            .w(px(28.0))
                            .pt(px(7.0))
                            .text_center()
                            .text_size(px(10.0))
                            .text_color(Hsla::from(t.muted))
                            .child(SharedString::from(format!("{wn}"))),
                    )
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .when_some(bars_strip, |el, b| el.child(b))
                        .child(div().flex_1().w_full().flex().flex_row().children(cells_el)),
                )
        });

        div()
            .id("month-grid-root")
            .debug_selector(|| "month-grid-root".to_string())
            .size_full()
            .flex()
            .flex_col()
            .on_scroll(cx.listener(Self::handle_wheel))
            .child(head)
            .child(
                div()
                    .id("month-grid-scroll")
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_hidden()
                    .child(
                        // Measure the viewport, not the canvas's intrinsic (zero) height.
                        canvas(move |b, _, _| scroll_cap.set(b), |_, _, _, _| {})
                            .absolute()
                            .inset_0()
                            .size_full(),
                    )
                    .child(
                        div()
                            .w_full()
                            .when(!pan_active, |el| el.h_full())
                            .when(pan_active, |el| el.mt(px(track_mt_px)))
                            .flex()
                            .flex_col()
                            .children(rows_el),
                    ),
            )
            .into_any_element()
    }
}
