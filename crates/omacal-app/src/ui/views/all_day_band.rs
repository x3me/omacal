use std::cell::Cell;
use std::rc::Rc;

use gpui::prelude::FluentBuilder;
use gpui::{
    canvas, div, px, relative, AnyElement, App, Bounds, FontWeight, Hsla, InteractiveElement,
    IntoElement, MouseButton, MouseDownEvent, MouseUpEvent, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window,
};

use crate::backend::commands::UiEvent;
use crate::ui::components::LockGlyph;
use crate::ui::logic::drag::{began_drag, Rect, DRAG_THRESHOLD_PX};
use crate::ui::logic::eventform::{is_free, is_private, is_unsaved, PendingQueueState};
use crate::ui::logic::keyboardnav::{cursor_names_event, KeyboardCursor};
use crate::ui::theme_gpui::{color_mix_srgb, parse_hex_rgba, with_alpha, ThemeTokens};
use omacal_core::Lane;

use super::{rect_from_bounds_or, render_calendar_colors};

const LANE_ROW_H: f32 = 22.0;

pub type BandEventFn = Rc<dyn Fn(UiEvent, Rect, &mut Window, &mut App)>;
pub type BandToggleFn = Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(Clone)]
pub struct AllDayBandCallbacks {
    pub on_open: BandEventFn,
    pub on_edit: BandEventFn,
    pub on_toggle_expand: BandToggleFn,
}

pub struct AllDayBandProps<'a> {
    pub lanes: &'a [Lane],
    pub events: &'a [UiEvent],
    pub overflow: &'a [usize],
    pub columns: usize,
    pub visible: usize,
    pub vis: usize,
    pub pan: f64,
    pub sliding: bool,
    pub expanded: bool,
    pub gutter_width_px: f32,
    pub day_starts: &'a [i64],
    pub weekend_cols: &'a [bool],
    pub keyboard_cursor: Option<KeyboardCursor>,
    pub pending_queue: &'a PendingQueueState,
    pub tokens: &'a ThemeTokens,
    pub right_press: super::RightPressCell,
    pub callbacks: &'a AllDayBandCallbacks,
}

fn chip_font_weight(w: u16) -> FontWeight {
    match w {
        0..=450 => FontWeight::NORMAL,
        451..=550 => FontWeight::MEDIUM,
        551..=650 => FontWeight::SEMIBOLD,
        _ => FontWeight::BOLD,
    }
}

pub fn render_all_day_band(props: AllDayBandProps<'_>) -> AnyElement {
    if props.lanes.is_empty() && props.overflow.is_empty() {
        return div().into_any_element();
    }

    let t = props.tokens;
    let radii = t.event_radii();
    let cols = props.columns.max(1) as f32;
    let visible = props.visible.max(1) as f32;
    let lane_count = props
        .lanes
        .iter()
        .map(|l| usize::from(l.lane) + 1)
        .max()
        .unwrap_or(0);
    let has_more_row = !props.overflow.is_empty() || props.expanded;
    let rows_height = (lane_count as f32) * LANE_ROW_H + if has_more_row { 20.0 } else { 0.0 };

    let track_width_pct = (cols / visible) * 100.0;
    let track_ml_pct = if props.sliding {
        ((props.pan - props.vis as f64) / visible as f64) as f32 * 100.0
    } else {
        0.0
    };

    let fill_alpha = (1.0 - t.event_transparency / 100.0) as f32;
    let mut chips = Vec::with_capacity(props.lanes.len());

    for (li, lane) in props.lanes.iter().enumerate() {
        let Some(ev) = props.events.get(lane.idx) else {
            continue;
        };
        let cal_rgba = parse_hex_rgba(&ev.color, t.accent);
        let fill_base = color_mix_srgb(cal_rgba, t.bg, 16.0);
        let fill = with_alpha(fill_base, fill_alpha);
        let combined = ev.copies.len() > 1;
        let ink = if combined {
            t.text
        } else {
            t.event_text_color(&ev.color)
        };
        let free = is_free(ev);
        let private = is_private(ev);
        let pending = is_unsaved(ev) || props.pending_queue.is_pending(ev.id, ev.start_ms);

        let kbd_selected = props.keyboard_cursor.is_some_and(|cur| {
            props
                .day_starts
                .iter()
                .position(|&ms| ms == cur.day_start_ms)
                .is_some_and(|col| {
                    col >= usize::from(lane.start_col)
                        && col <= usize::from(lane.end_col)
                        && cursor_names_event(cur, cur.day_start_ms, ev)
                })
        });

        // Clip in fractional track columns so the label stays on screen
        // even when the event starts before the moving viewport.
        let viewport = if props.sliding {
            (props.vis as f64 - props.pan) as f32
        } else {
            0.0
        };
        let start = f32::from(lane.start_col);
        let end = f32::from(lane.end_col) + 1.0;
        let start_col = start.max(viewport);
        let end_col = end.min(viewport + visible);
        let span = end_col - start_col;
        if span <= 0.0 {
            continue;
        }
        let cont_left = lane.cont_left || start < start_col;
        let cont_right = lane.cont_right || end > end_col;
        let left_pct = (start_col / cols) * 100.0;
        let width_pct = (span / cols) * 100.0;
        let top_px = f32::from(lane.lane) * LANE_ROW_H;

        let label = if cont_left {
            format!("‹ {}", ev.title)
        } else {
            ev.title.clone()
        };
        let copy_colors: Vec<String> = ev.copies.iter().map(|c| c.color.clone()).collect();

        let bounds_cell = Rc::new(Cell::new(Bounds::default()));
        let bounds_capture = bounds_cell.clone();
        let bounds_open = bounds_cell.clone();
        let bounds_edit = bounds_cell.clone();
        let right_down = props.right_press.clone();
        let right_up = props.right_press.clone();
        let r_id_d = ev.id;
        let r_start_d = ev.start_ms;
        let r_id_u = ev.id;
        let r_start_u = ev.start_ms;

        let ev_open = ev.clone();
        let ev_edit = ev.clone();
        let cb_open = props.callbacks.on_open.clone();
        let cb_edit = props.callbacks.on_edit.clone();

        let chip = div()
            .id(("allday-chip", (lane.idx << 8) + li))
            .debug_selector(move || format!("allday-chip-{}", (lane.idx << 8) + li))
            .relative()
            .w_full()
            .h(px(LANE_ROW_H - 2.0))
            .overflow_hidden()
            .bg(Hsla::from(fill))
            .text_color(Hsla::from(ink))
            .cursor_pointer()
            .flex()
            .items_center()
            .pl(px(if free { 4.0 + t.event_spine_width } else { 7.0 }))
            .pr(px(if private { 19.0 } else { 7.0 }))
            .when(!cont_left && !cont_right, |el| el.rounded(radii.chip))
            .when(cont_left && !cont_right, |el| el.rounded_r(radii.chip))
            .when(!cont_left && cont_right, |el| el.rounded_l(radii.chip))
            .when(pending, |el| {
                el.opacity(0.62)
                    .border_1()
                    .border_dashed()
                    .border_color(Hsla::from(cal_rgba))
            })
            .when(kbd_selected, |el| {
                el.border_2().border_color(Hsla::from(t.accent))
            })
            .hover(|s| s.bg(Hsla::from(with_alpha(color_mix_srgb(cal_rgba, t.bg, 25.0), fill_alpha))))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .child(canvas(
                        move |b, _w, _cx| bounds_capture.set(b),
                        |_, _, _, _| {},
                    )),
            )
            // Left spine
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
            } else if cont_left {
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
                    .text_size(t.scale.px(11.5))
                    .font_weight(chip_font_weight(t.event_chip_weight))
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .child(SharedString::from(label)),
            )
            .when(private, |el| {
                el.child(
                    div()
                        .absolute()
                        .right(px(5.0))
                        .opacity(0.9)
                        .child(LockGlyph::new(ink).size_px(9.5)),
                )
            })
            .child(render_calendar_colors(&copy_colors, &[], 2.0, t.accent))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(move |ev, window, cx| {
                cx.stop_propagation();
                let rect = rect_from_bounds_or(
                    bounds_open.get(),
                    Rect {
                        top: f32::from(ev.position().y) as f64,
                        left: f32::from(ev.position().x) as f64,
                        width: 140.0,
                        height: 20.0,
                    },
                );
                cb_open(ev_open.clone(), rect, window, cx);
            })
            .on_mouse_down(MouseButton::Right, move |ev: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                right_down.set(Some((r_id_d, r_start_d, ev.position)));
            })
            .on_mouse_up(MouseButton::Right, move |ev: &MouseUpEvent, window, cx| {
                cx.stop_propagation();
                let Some((id, start_ms, start)) = right_up.take() else {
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
                            width: 140.0,
                            height: 20.0,
                        },
                    );
                    cb_edit(ev_edit.clone(), rect, window, cx);
                }
            });

        chips.push(
            div()
                .absolute()
                .top(px(top_px))
                .left(relative(left_pct / 100.0))
                .w(relative(width_pct / 100.0))
                .pr(px(2.0))
                .child(chip),
        );
    }

    let more_label = if !props.overflow.is_empty() {
        format!("+{} more", props.overflow.len())
    } else {
        "Show fewer".to_string()
    };
    let cb_expand = props.callbacks.on_toggle_expand.clone();

    div()
        .id("all-day-band")
        .w_full()
        .flex()
        .flex_row()
        .pt(px(3.0))
        .pb(px(6.0))
        .mb(px(2.0))
        .border_b_1()
        .border_color(Hsla::from(t.hairline))
        .child(
            div()
                .flex_none()
                .w(px(props.gutter_width_px))
                .pr(px(7.0))
                .flex()
                .items_center()
                .justify_end()
                .text_size(px(9.5))
                .text_color(Hsla::from(with_alpha(t.muted, 0.8)))
                .child("ALL-DAY"),
        )
        .child(
            div()
                .id("all-day-track")
                .flex_1()
                .min_w_0()
                .when(props.expanded, |el| el.max_h(px(260.0)).overflow_y_scroll())
                .when(!props.expanded, |el| el.overflow_hidden())
                .child(
                    div()
                        .relative()
                        .w(relative(track_width_pct / 100.0))
                        .ml(relative(track_ml_pct / 100.0))
                        .h(px(rows_height))
                        .child(
                            div()
                                .absolute()
                                .inset_0()
                                .flex()
                                .flex_row()
                                .children(props.weekend_cols.iter().map(|&is_wknd| {
                                    div()
                                        .flex_1()
                                        .h_full()
                                        .when(is_wknd, |el| el.bg(Hsla::from(t.weekend_tint)))
                                })),
                        )
                        .children(chips)
                        .when(has_more_row, |el| {
                            el.child(
                                div()
                                    .id("allday-more-btn")
                                    .absolute()
                                    .top(px((lane_count as f32) * LANE_ROW_H))
                                    .left_0()
                                    .px(px(4.0))
                                    .py(px(2.0))
                                    .cursor_pointer()
                                    .text_size(px(10.0))
                                    .text_color(Hsla::from(with_alpha(t.muted, 0.78)))
                                    .hover(|s| s.text_color(Hsla::from(t.text)))
                                    .on_click(move |_, window, cx| {
                                        cb_expand(window, cx);
                                    })
                                    .child(SharedString::from(more_label)),
                            )
                        }),
                ),
        )
        .into_any_element()
}
