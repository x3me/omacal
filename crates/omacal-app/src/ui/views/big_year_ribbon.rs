use std::cell::Cell;
use std::rc::Rc;

use gpui::prelude::FluentBuilder;
use gpui::{
    canvas, div, px, relative, App, Bounds, Context, Entity, FocusHandle, Focusable, FontWeight,
    Hsla, InteractiveElement, IntoElement, MouseButton, MouseDownEvent, MouseUpEvent,
    ParentElement, Render, ScrollHandle, SharedString, StatefulInteractiveElement, Styled,
    Subscription, Window,
};

use crate::ui::logic::drag::{began_drag, Rect, DRAG_THRESHOLD_PX};
use crate::ui::logic::eventform::is_unsaved;
use crate::ui::logic::format::{short_month, zoned_at};
use crate::ui::logic::weekwindow::is_weekend_column;
use crate::ui::state::{CalendarStore, OverlayLayer};
use crate::ui::theme_gpui::{color_mix_srgb, parse_hex_rgba, with_alpha};

use super::{open_new_event_on_day, open_occurrence, rect_from_bounds_or, render_calendar_colors};

const DATE_BAND_H: f32 = 14.0;
const LANE_H: f32 = 14.0;
const LANE_GAP: f32 = 1.0;

pub struct BigYearRibbon {
    store: Entity<CalendarStore>,
    focus_handle: FocusHandle,
    scroll: ScrollHandle,
    hover_occurrence: Option<(i64, i64)>,
    right_press: super::RightPressCell,
    _sub: Subscription,
}

impl BigYearRibbon {
    pub fn new(store: Entity<CalendarStore>, cx: &mut Context<Self>) -> Self {
        let sub = cx.observe(&store, |_this, _store, cx| cx.notify());
        Self {
            store,
            focus_handle: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            hover_occurrence: None,
            right_press: Rc::new(Cell::new(None)),
            _sub: sub,
        }
    }
}

impl Focusable for BigYearRibbon {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for BigYearRibbon {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (t, ribbon_opt, week_start, tz, calendars, open_occ) = {
            let s = self.store.read(cx);
            let open_occ = s.overlays.iter().rev().find_map(|o| match o {
                OverlayLayer::EventPopover(pop) => Some((pop.detail.id, pop.start_ms)),
                _ => None,
            });
            (
                s.tokens.clone(),
                s.effective_big_year(),
                s.week_start,
                s.tz(),
                s.calendars.clone(),
                open_occ,
            )
        };

        let Some(ribbon) = ribbon_opt else {
            return div()
                .id("big-year-loading")
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_size(t.scale.px(13.0))
                .text_color(Hsla::from(t.muted))
                .child("Loading…")
                .into_any_element();
        };

        let vp_h = f32::from(window.viewport_size().height);
        let reserved_lanes: usize = if vp_h >= 924.0 { 3 } else { 2 };
        let radii = t.event_radii();
        let fill_alpha = (1.0 - t.event_transparency / 100.0) as f32;
        let weekend_bg = t.weekend_tint;

        let rows_el = ribbon.rows.iter().enumerate().map(|(ri, row)| {
            let max_lane = row
                .pills
                .iter()
                .map(|p| usize::from(p.lane) + 1)
                .max()
                .unwrap_or(0);
            let has_more = !row.overflow.is_empty();
            let lanes_to_size = max_lane.max(reserved_lanes) + usize::from(has_more);
            let row_min_h = DATE_BAND_H
                + (lanes_to_size as f32) * LANE_H
                + (lanes_to_size.saturating_sub(1) as f32) * LANE_GAP
                + 2.0;

            let day_cells = row.days.iter().enumerate().map(|(ci, d)| {
                let z = zoned_at(d.start_ms, &tz);
                let is_wknd = is_weekend_column(ci, week_start);
                let is_first = z.day() == 1;
                let month_chip = is_first.then(|| short_month(z.month()));
                let store_create = self.store.clone();
                let d_ms = d.start_ms;

                div()
                    .id(("by-day", ri * 28 + ci))
                    .debug_selector(move || format!("by-day-{}", ri * 28 + ci))
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .cursor_pointer()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_start()
                    .when(ci > 0, |el| {
                        el.border_l_1().border_color(Hsla::from(t.hairline))
                    })
                    .when(is_wknd, |el| el.bg(Hsla::from(weekend_bg)))
                    .when(d.unsynced, |el| {
                        el.bg(Hsla::from(with_alpha(t.hairline, 0.7)))
                    })
                    .when(!d.in_year, |el| el.opacity(0.55))
                    .on_click(move |_, _, cx| {
                        open_new_event_on_day(&store_create, d_ms, cx);
                    })
                    .child(
                        div()
                            .h(px(DATE_BAND_H))
                            .flex()
                            .items_center()
                            .gap(px(2.0))
                            .when_some(month_chip, |el, mc| {
                                el.child(
                                    div()
                                        .text_size(px(8.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(Hsla::from(t.accent))
                                        .child(mc),
                                )
                            })
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(Hsla::from(if d.in_year {
                                        t.text
                                    } else {
                                        t.muted
                                    }))
                                    .child(SharedString::from(format!("{}", z.day()))),
                            ),
                    )
            });

            let pills_el = row.pills.iter().enumerate().filter_map(|(pi, lane)| {
                let ev = row.pill_events.get(lane.idx)?;
                let cal_rgba = parse_hex_rgba(&ev.color, t.accent);
                let combined = ev.copies.len() > 1;
                let ink = if combined || t.event_transparency > 50.0 {
                    t.text
                } else {
                    t.pill_ink_color(&ev.color)
                };
                let lit = self.hover_occurrence == Some((ev.id, ev.start_ms))
                    || open_occ == Some((ev.id, ev.start_ms));
                let pending = is_unsaved(ev)
                    || self
                        .store
                        .read(cx)
                        .pending_queue
                        .is_pending(ev.id, ev.start_ms);

                let fill_base = if lit {
                    color_mix_srgb(
                        gpui::Rgba {
                            r: 1.0,
                            g: 1.0,
                            b: 1.0,
                            a: 1.0,
                        },
                        cal_rgba,
                        22.0,
                    )
                } else {
                    cal_rgba
                };
                let fill = with_alpha(fill_base, fill_alpha);

                let start_col = f32::from(lane.start_col);
                let span = f32::from(lane.end_col.saturating_sub(lane.start_col) + 1);
                let left_pct = (start_col / 28.0) * 100.0;
                let width_pct = (span / 28.0) * 100.0;
                let top_px = DATE_BAND_H + f32::from(lane.lane) * (LANE_H + LANE_GAP);

                let copy_colors: Vec<String> = ev.copies.iter().map(|c| c.color.clone()).collect();
                let label = if lane.cont_left {
                    String::new()
                } else {
                    ev.title.clone()
                };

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
                let entity_hover = cx.entity();
                let ev_open = ev.clone();
                let ev_edit = ev.clone();
                let occ_key = (ev.id, ev.start_ms);

                Some(
                    div()
                        .absolute()
                        .top(px(top_px))
                        .left(relative(left_pct / 100.0))
                        .w(relative(width_pct / 100.0))
                        .px(px(1.0))
                        .child(
                            div()
                                .id(("by-pill", (ri << 10) + pi))
                                .debug_selector(move || format!("by-pill-{ri}-{pi}"))
                                .relative()
                                .w_full()
                                .h(px(LANE_H))
                                .overflow_hidden()
                                .px(px(5.0))
                                .bg(Hsla::from(fill))
                                .text_color(Hsla::from(ink))
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .when(!lane.cont_left && !lane.cont_right, |el| {
                                    el.rounded(radii.pill)
                                })
                                .when(lane.cont_left && !lane.cont_right, |el| {
                                    el.rounded_r(radii.pill)
                                })
                                .when(!lane.cont_left && lane.cont_right, |el| {
                                    el.rounded_l(radii.pill)
                                })
                                .when(lane.cont_left, |el| {
                                    el.border_l_2()
                                        .border_dashed()
                                        .border_color(Hsla::from(ink))
                                })
                                .when(lit, |el| el.border_1().border_color(Hsla::from(ink)))
                                .when(pending, |el| {
                                    el.opacity(0.62)
                                        .border_1()
                                        .border_dashed()
                                        .border_color(Hsla::from(cal_rgba))
                                })
                                .child(div().absolute().inset_0().child(canvas(
                                    move |b, _, _| bounds_cap.set(b),
                                    |_, _, _, _| {},
                                )))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_size(px(10.5))
                                        .line_height(px(LANE_H))
                                        .whitespace_nowrap()
                                        .overflow_hidden()
                                        .text_ellipsis()
                                        .child(SharedString::from(label)),
                                )
                                .child(render_calendar_colors(&copy_colors, &[], 2.0, t.accent))
                                .on_hover(move |entered, _, cx| {
                                    entity_hover.update(cx, |by, cx| {
                                        if *entered {
                                            if by.hover_occurrence != Some(occ_key) {
                                                by.hover_occurrence = Some(occ_key);
                                                cx.notify();
                                            }
                                        } else if by.hover_occurrence == Some(occ_key) {
                                            by.hover_occurrence = None;
                                            cx.notify();
                                        }
                                    });
                                })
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
                                            height: f64::from(LANE_H),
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
                                                    height: f64::from(LANE_H),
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
            });

            let more_top = DATE_BAND_H + f32::from(ribbon.lane_cap) * (LANE_H + LANE_GAP);

            div()
                .relative()
                .flex_1()
                .min_h(px(row_min_h))
                .w_full()
                .when(ri > 0, |el| {
                    el.border_t_1().border_color(Hsla::from(t.hairline))
                })
                .child(div().size_full().flex().flex_row().children(day_cells))
                .children(pills_el)
                .when(has_more, |el| {
                    el.child(
                        div()
                            .absolute()
                            .top(px(more_top))
                            .left(px(4.0))
                            .text_size(px(10.0))
                            .text_color(Hsla::from(with_alpha(t.muted, 0.8)))
                            .child(SharedString::from(format!("+{} more", row.overflow.len()))),
                    )
                })
        });

        let legend_cals: Vec<_> = calendars.into_iter().filter(|c| c.sync_enabled).collect();
        let legend = (!legend_cals.is_empty()).then(|| {
            div()
                .w_full()
                .p(px(4.0))
                .flex()
                .flex_wrap()
                .gap_x(px(16.0))
                .gap_y(px(6.0))
                .children(legend_cals.into_iter().enumerate().map(|(li, cal)| {
                    let dot_col = cal
                        .color_hex
                        .as_deref()
                        .map(|hex| parse_hex_rgba(hex, t.accent))
                        .unwrap_or(t.accent);
                    let store_tog = self.store.clone();
                    let cal_id = cal.id;
                    let next_sel = !cal.selected;

                    div()
                        .id(("by-legend", li))
                        .debug_selector(move || format!("by-legend-{li}"))
                        .px(px(4.0))
                        .py(px(2.0))
                        .rounded(px(4.0))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .gap(px(5.0))
                        .text_size(px(10.0))
                        .text_color(Hsla::from(t.muted))
                        .when(!cal.selected, |el| el.opacity(0.55))
                        .hover(|s| {
                            s.text_color(Hsla::from(t.text))
                                .bg(Hsla::from(with_alpha(t.text, 0.08)))
                        })
                        .on_click(move |_, _, cx| {
                            store_tog.update(cx, |s, cx| {
                                s.set_calendar_selected(cal_id, next_sel, cx);
                            });
                        })
                        .child(
                            div()
                                .w(px(7.0))
                                .h(px(7.0))
                                .rounded(px(999.0))
                                .border_1()
                                .border_color(Hsla::from(dot_col))
                                .when(cal.selected, |el| el.bg(Hsla::from(dot_col))),
                        )
                        .child(
                            div()
                                .when(!cal.selected, |el| el.line_through())
                                .child(SharedString::from(cal.summary)),
                        )
                }))
        });

        div()
            .id("big-year-ribbon-root")
            .debug_selector(|| "big-year-ribbon-root".to_string())
            .size_full()
            .p(px(4.0))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .id("big-year-rows")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(
                        div()
                            .w_full()
                            .min_h_full()
                            .flex()
                            .flex_col()
                            .children(rows_el),
                    ),
            )
            .when_some(legend, |el, l| el.child(l))
            .into_any_element()
    }
}
