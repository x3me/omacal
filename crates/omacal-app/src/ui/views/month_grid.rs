use std::cell::Cell;
use std::rc::Rc;
use std::time::Instant;

use gpui::prelude::FluentBuilder;
use gpui::{
    canvas, div, px, relative, App, Bounds, Context, Entity, FocusHandle, Focusable, FontWeight,
    Hsla, InteractiveElement, IntoElement, MouseButton, MouseDownEvent, MouseUpEvent,
    ParentElement, Pixels, Render, ScrollDelta, ScrollEvent, ScrollHandle, SharedString,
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
    can_scroll_edge, rotate_weekdays, row_week_in, wheel_page, PageAccumulator,
};
use crate::ui::state::CalendarStore;
use crate::ui::theme_gpui::{color_mix_srgb, parse_hex_rgba, with_alpha};

use super::{
    handle_day_pick, local_day_start_ms, open_new_event_on_day, open_occurrence,
    rect_from_bounds_or, render_calendar_colors,
};

const BAR_ROW_H: f32 = 17.0;

pub struct MonthGrid {
    store: Entity<CalendarStore>,
    focus_handle: FocusHandle,
    scroll: ScrollHandle,
    scroll_bounds: Rc<Cell<Bounds<Pixels>>>,
    right_press: super::RightPressCell,
    page_acc: PageAccumulator,
    epoch: Instant,
    _sub: Subscription,
}

impl MonthGrid {
    pub fn new(store: Entity<CalendarStore>, cx: &mut Context<Self>) -> Self {
        let sub = cx.observe(&store, |_this, _store, cx| cx.notify());
        Self {
            store,
            focus_handle: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            scroll_bounds: Rc::new(Cell::new(Bounds::default())),
            right_press: Rc::new(Cell::new(None)),
            page_acc: PageAccumulator::default(),
            epoch: Instant::now(),
            _sub: sub,
        }
    }

    fn handle_wheel(&mut self, ev: &ScrollEvent, _window: &mut Window, cx: &mut Context<Self>) {
        if self.store.read(cx).has_overlays() {
            return;
        }
        let dy = match ev.delta {
            ScrollDelta::Pixels(p) => -(f32::from(p.y) as f64),
            ScrollDelta::Lines(l) => -(f64::from(l.y) * 24.0),
        };
        if dy.abs() < 0.5 {
            return;
        }
        let scroll_top = (-f32::from(self.scroll.offset().y) as f64).max(0.0);
        let max_off = f32::from(self.scroll.max_offset().y) as f64;
        let client_h = f32::from(self.scroll_bounds.get().size.height) as f64;
        let scroll_h = client_h + max_off.max(0.0);
        if can_scroll_edge(scroll_top, scroll_h, client_h, dy > 0.0) {
            self.page_acc.acc = 0.0;
            return;
        }
        let now_ms = self.epoch.elapsed().as_secs_f64() * 1000.0;
        let (next_acc, dir) = wheel_page(self.page_acc, dy, now_ms);
        self.page_acc = next_acc;
        if dir != 0 {
            self.step_month(dir, cx);
            cx.stop_propagation();
        }
    }

    fn step_month(&self, dir: i8, cx: &mut Context<Self>) {
        self.store.update(cx, |s, cx| {
            let tz = s.tz();
            let z = zoned_at(s.anchor_ms, &tz);
            let total = i32::from(z.year()) * 12 + (i32::from(z.month()) - 1) + i32::from(dir);
            let ny = total.div_euclid(12) as i16;
            let nm = (total.rem_euclid(12) + 1) as i8;
            if let Ok(first) = jiff::civil::Date::new(ny, nm, 1) {
                let nd = z.day().min(first.days_in_month());
                if let Ok(d) = jiff::civil::Date::new(ny, nm, nd) {
                    if let Ok(nz) = d.at(0, 0, 0, 0).to_zoned(tz) {
                        s.anchor_ms = nz.timestamp().as_millisecond();
                    }
                }
            }
            s.load_active_view(cx);
            cx.notify();
        });
    }
}

impl Focusable for MonthGrid {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for MonthGrid {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now_ms = crate::now_ms();
        let (t, month_opt, week_start, show_week_numbers, tz, kbd_cursor, week_tasks) = {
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

        let head = div()
            .w_full()
            .flex()
            .flex_row()
            .pb(px(6.0))
            .when(show_week_numbers, |el| el.child(div().w(px(28.0)).flex_none()))
            .children(dow_labels.into_iter().map(|lbl| {
                div()
                    .flex_1()
                    .text_center()
                    .text_size(t.scale.px(11.0))
                    .text_color(Hsla::from(t.muted))
                    .child(lbl)
            }));

        let scroll_cap = self.scroll_bounds.clone();

        let rows_el = month.rows.iter().enumerate().map(|(ri, row)| {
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
                            || self.store.read(cx).pending_queue.is_pending(ev.id, ev.start_ms);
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
                                                let Some((id, start_ms, start)) = r_up.take() else {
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
                let is_kbd_day = kbd_cursor.is_some_and(|c| c.day_start_ms == cell.start_ms);
                let day_num = zoned_at(cell.start_ms, &tz).day();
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
                    .when(ci > 0, |el| el.border_l_1().border_color(Hsla::from(t.hairline)))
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
                            .when(!is_today && cell.in_month, |el| {
                                el.text_color(Hsla::from(t.text))
                            })
                            .when(!is_today && !cell.in_month, |el| {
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
                    .children(cell.timed.iter().take(MONTH_GRID_TIMED_LIMIT).enumerate().map(|(ti, ev)| {
                        let cal_rgba = parse_hex_rgba(&ev.color, t.accent);
                        let free = is_free(ev);
                        let private = is_private(ev);
                        let pending = is_unsaved(ev)
                            || self.store.read(cx).pending_queue.is_pending(ev.id, ev.start_ms);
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
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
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
                            .on_mouse_down(MouseButton::Right, move |ev: &MouseDownEvent, _, cx| {
                                cx.stop_propagation();
                                r_down.set(Some((r_id_td, r_start_td, ev.position)));
                            })
                            .on_mouse_up(MouseButton::Right, move |ev: &MouseUpEvent, _, cx| {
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
                            })
                    }))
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
                .flex_1()
                .min_h(px(76.0))
                .w_full()
                .flex()
                .flex_row()
                .when(ri > 0, |el| el.border_t_1().border_color(Hsla::from(t.hairline)))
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
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(
                        div().absolute().inset_0().child(canvas(
                            move |b, _, _| scroll_cap.set(b),
                            |_, _, _, _| {},
                        )),
                    )
                    .child(
                        div()
                            .w_full()
                            .min_h_full()
                            .flex()
                            .flex_col()
                            .children(rows_el),
                    ),
            )
            .into_any_element()
    }
}
