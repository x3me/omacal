use std::cell::Cell;
use std::rc::Rc;

use gpui::prelude::FluentBuilder;
use gpui::{
    canvas, div, px, relative, AnyElement, App, AppContext, Bounds, Context, ElementId, FontWeight,
    Hsla, InteractiveElement, IntoElement, MouseButton, MouseDownEvent, MouseUpEvent,
    ParentElement, Pixels, Point, Render, SharedString, StatefulInteractiveElement, Styled, Window,
};
use jiff::tz::TimeZone;
use omacal_core::Placed;
use omacal_store::CalendarRow as StoreCalendarRow;

use crate::backend::combined::EventCopy;
use crate::backend::commands::UiEvent;
use crate::backend::settings::TimeFormat;
use crate::ui::components::LockGlyph;
use crate::ui::logic::drag::{began_drag, has_resize_edges, Rect, DRAG_THRESHOLD_PX, RESIZE_EDGE_PX};
use crate::ui::logic::eventform::{is_free, is_private, is_unsaved, ColorSegment};
use crate::ui::logic::format::{format_clock_in, second_clock_in};
use crate::ui::logic::location::location_label;
use crate::ui::theme_gpui::{color_mix_srgb, parse_hex_rgba, with_alpha, ThemeTokens};

use super::{rect_from_bounds_or, render_calendar_colors};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EventDragPreview {
    pub top_delta_pct: f64,
    pub height_delta_pct: f64,
    pub dx_px: f32,
}

pub type BlockEventFn = Rc<dyn Fn(UiEvent, Rect, &mut Window, &mut App)>;
pub type BlockGrabFn = Rc<dyn Fn(UiEvent, Point<Pixels>, Rect, &mut Window, &mut App)>;
pub type BlockOpenCopyFn = Rc<dyn Fn(EventCopy, Rect, bool, &mut Window, &mut App)>;
pub type BlockHoverCopyFn = Rc<dyn Fn(Option<usize>, &mut App)>;

#[derive(Clone)]
pub struct EventBlockCallbacks {
    pub on_open: BlockEventFn,
    pub on_edit: BlockEventFn,
    pub on_grab: BlockGrabFn,
    pub on_open_copy: BlockOpenCopyFn,
    pub on_hover_copy: BlockHoverCopyFn,
}

#[allow(clippy::too_many_arguments)]
pub struct EventBlockProps<'a> {
    pub id: ElementId,
    pub event: &'a UiEvent,
    pub placed: &'a Placed,
    pub col_height_px: f32,
    pub tokens: &'a ThemeTokens,
    pub time_format: TimeFormat,
    pub second_timezone: Option<&'a str>,
    pub tz: &'a TimeZone,
    pub calendars: &'a [StoreCalendarRow],
    pub is_pending: bool,
    pub keyboard_selected: bool,
    pub create_mode: bool,
    pub hovered: bool,
    pub hovered_copy_idx: Option<usize>,
    pub obscured: bool,
    pub overlap_colors: &'a [ColorSegment],
    pub copy_hover_lane: Option<(f32, f32)>,
    pub preview: Option<EventDragPreview>,
    pub live_span: Option<(i64, i64)>,
    pub right_press_start: Rc<Cell<Option<Point<Pixels>>>>,
    pub bounds_cell: Rc<Cell<Bounds<Pixels>>>,
    pub debug_tag: Option<String>,
    pub callbacks: &'a EventBlockCallbacks,
}

fn font_weight_from_u16(w: u16) -> FontWeight {
    match w {
        0..=350 => FontWeight::LIGHT,
        351..=450 => FontWeight::NORMAL,
        451..=550 => FontWeight::MEDIUM,
        551..=650 => FontWeight::SEMIBOLD,
        _ => FontWeight::BOLD,
    }
}

struct EventTooltip {
    title: String,
    when_line: String,
    saving: bool,
    cal_name: Option<String>,
    cal_color: gpui::Rgba,
    tokens: ThemeTokens,
}

impl Render for EventTooltip {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let t = &self.tokens;
        let bg = color_mix_srgb(t.text, t.bg, 9.0);
        div()
            .relative()
            .max_w(px(280.0))
            .pl(px(12.0))
            .pr(px(10.0))
            .py(px(6.0))
            .rounded(px(6.0))
            .bg(Hsla::from(bg))
            .border_1()
            .border_color(Hsla::from(with_alpha(t.text, 0.16)))
            .text_color(Hsla::from(t.text))
            .flex()
            .flex_col()
            .gap(px(2.0))
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .bottom_0()
                    .w(px(2.0))
                    .rounded_l(px(6.0))
                    .bg(Hsla::from(self.cal_color)),
            )
            .child(
                div()
                    .text_size(px(12.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(SharedString::from(self.title.clone())),
            )
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(Hsla::from(t.muted))
                    .child(SharedString::from(self.when_line.clone())),
            )
            .when(self.saving, |el| {
                el.child(
                    div()
                        .text_size(px(11.0))
                        .text_color(Hsla::from(t.muted))
                        .child("Saving…"),
                )
            })
            .when_some(self.cal_name.clone(), |el, name| {
                el.child(
                    div()
                        .mt(px(2.0))
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .text_size(px(11.0))
                        .child(
                            div()
                                .w(px(7.0))
                                .h(px(7.0))
                                .rounded(px(999.0))
                                .bg(Hsla::from(self.cal_color)),
                        )
                        .child(SharedString::from(name)),
                )
            })
    }
}

pub fn render_event_block(props: EventBlockProps<'_>) -> AnyElement {
    let ev = props.event;
    let placed = props.placed;
    let t = props.tokens;
    let radii = t.event_radii();

    let shown_start = props.live_span.map_or(ev.start_ms, |(s, _)| s);
    let shown_end = props.live_span.map_or(ev.end_ms, |(_, e)| e);
    let minutes = (shown_end - shown_start) as f64 / 60_000.0;
    let show_meta = minutes >= 45.0;
    let show_time = minutes >= 90.0;

    let is_preview = props.preview.is_some();
    let active_hover = !props.create_mode && props.hovered;
    let show_copies = !props.create_mode && !is_preview && ev.copies.len() > 1 && active_hover;
    let expanded = active_hover || show_copies;

    let top_px = if let Some(p) = props.preview {
        (f64::from(placed.top) + p.top_delta_pct / 100.0) as f32 * props.col_height_px + 1.0
    } else {
        placed.top * props.col_height_px + 1.0
    };
    let height_px = if let Some(p) = props.preview {
        ((f64::from(placed.height) + p.height_delta_pct / 100.0) as f32 * props.col_height_px
            - 2.0)
            .max(4.0)
    } else {
        (placed.height * props.col_height_px - 2.0).max(4.0)
    };

    let cols = f32::from(placed.columns.max(1));
    let col = f32::from(placed.column);
    let (left_pct, width_pct) = if is_preview || expanded {
        (0.0, 100.0)
    } else {
        (col * (100.0 / cols), 100.0 / cols)
    };
    let dx_px = props.preview.map_or(0.0, |p| p.dx_px);

    // Selected copy color when hovering a combined block's switcher
    let active_copy = props
        .hovered_copy_idx
        .and_then(|i| ev.copies.get(i))
        .or_else(|| ev.copies.first());
    let display_color_hex = if show_copies {
        active_copy
            .map(|c| c.color.as_str())
            .unwrap_or(ev.color.as_str())
    } else {
        ev.color.as_str()
    };
    let cal_rgba = parse_hex_rgba(display_color_hex, t.accent);

    let declined = ev.response == "declined";
    let needs_action = ev.response == "needsAction";
    let tentative = ev.response == "tentative";
    let nobody_coming = ev.all_guests_declined && !declined;
    let free = is_free(ev);
    let private = is_private(ev);
    let combined = ev.copies.len() > 1;
    let unsaved = is_unsaved(ev);
    let pending = props.is_pending || unsaved;

    let fill_alpha = (1.0 - t.event_transparency / 100.0) as f32;
    let base_fill = if declined {
        if active_hover {
            color_mix_srgb(cal_rgba, t.bg, 16.0)
        } else {
            t.bg
        }
    } else if needs_action {
        if active_hover {
            t.event_fill_color(display_color_hex, true)
        } else {
            t.bg
        }
    } else if nobody_coming {
        if active_hover {
            t.event_fill_color(display_color_hex, true)
        } else {
            color_mix_srgb(cal_rgba, t.bg, 8.0)
        }
    } else {
        t.event_fill_color(display_color_hex, active_hover)
    };
    let fill = with_alpha(base_fill, fill_alpha);

    let spine_color = if declined {
        color_mix_srgb(cal_rgba, t.bg, 45.0)
    } else if needs_action {
        color_mix_srgb(cal_rgba, t.bg, 70.0)
    } else {
        cal_rgba
    };

    let ink = if combined {
        t.text
    } else if declined {
        color_mix_srgb(cal_rgba, t.muted, 22.0)
    } else {
        t.event_text_color(display_color_hex)
    };
    let sub_ink = with_alpha(
        ink,
        if nobody_coming {
            0.75
        } else {
            t.event_sub_opacity
        },
    );

    let start_str = format_clock_in(shown_start, props.time_format, props.tz);
    let end_str = format_clock_in(shown_end, props.time_format, props.tz);
    let second = second_clock_in(
        shown_start,
        shown_end,
        props.second_timezone,
        props.time_format,
        props.tz,
    );
    let loc = location_label(ev.location.as_deref());
    let has_grips = has_resize_edges(f64::from(height_px), RESIZE_EDGE_PX)
        && !is_preview
        && !props.create_mode
        && !combined
        && !pending;

    let bottom_colors: Vec<String> = if show_copies {
        Vec::new()
    } else {
        ev.copies.iter().map(|c| c.color.clone()).collect()
    };
    let overlap_segments = if show_copies {
        &[]
    } else {
        props.overlap_colors
    };

    let tip_title = ev.title.clone();
    let tip_when = {
        let mut s = format!("{start_str} – {end_str}");
        if let Some(ref sc) = second {
            s.push_str(&format!(" ({} – {} {})", sc.start, sc.end, sc.label));
        }
        if !loc.is_empty() {
            s.push_str(&format!(" · {loc}"));
        }
        s
    };
    let tip_cal_id = active_copy.map_or(ev.calendar_id, |c| c.calendar_id);
    let tip_cal_name = props
        .calendars
        .iter()
        .find(|c| c.id == tip_cal_id)
        .map(|c| c.summary.clone());
    let tip_tokens = t.clone();

    let ev_open = ev.clone();
    let ev_edit = ev.clone();
    let ev_grab = ev.clone();
    let cb_open = props.callbacks.on_open.clone();
    let cb_edit = props.callbacks.on_edit.clone();
    let cb_grab = props.callbacks.on_grab.clone();
    let right_press_down = props.right_press_start.clone();
    let right_press_up = props.right_press_start.clone();
    let bounds_capture = props.bounds_cell.clone();
    let bounds_for_open = props.bounds_cell.clone();
    let bounds_for_edit = props.bounds_cell.clone();
    let bounds_for_grab = props.bounds_cell.clone();

    let mut card = div()
        .id(props.id.clone())
        .when_some(props.debug_tag.clone(), |el, tag| {
            el.debug_selector(|| tag)
        })
        .relative()
        .size_full()
        .overflow_hidden()
        .rounded(radii.card)
        .bg(Hsla::from(fill))
        .text_color(Hsla::from(ink))
        .px(px(8.0))
        .py(px(2.0))
        .flex()
        .flex_col()
        .when(pending, |el| {
            el.opacity(0.62)
                .border_1()
                .border_dashed()
                .border_color(Hsla::from(cal_rgba))
        })
        .when(!pending && needs_action, |el| {
            el.border_1()
                .border_dashed()
                .border_color(Hsla::from(color_mix_srgb(cal_rgba, t.bg, 55.0)))
        })
        .when(props.keyboard_selected, |el| {
            el.border_2().border_color(Hsla::from(t.accent))
        })
        .when(props.obscured, |el| el.opacity(0.25))
        .when(is_preview, |el| el.opacity(0.85).cursor_grabbing())
        .when(!is_preview && active_hover && !pending, |el| {
            el.cursor_grab().shadow(vec![gpui::BoxShadow {
                color: Hsla::from(with_alpha(
                    gpui::Rgba {
                        r: 0.0,
                        g: 0.0,
                        b: 0.0,
                        a: 1.0,
                    },
                    0.45,
                )),
                offset: gpui::point(px(0.0), px(4.0)),
                blur_radius: px(14.0),
                spread_radius: px(0.0),
                inset: false,
            }])
        })
        .when(!is_preview && (!active_hover || pending) && !props.create_mode, |el| {
            el.cursor_pointer()
        })
        // Capture real window bounds for PopoverAnchor & resize edge hit-testing
        .child(
            div()
                .absolute()
                .inset_0()
                .child(canvas(
                    move |bounds, _w, _cx| bounds_capture.set(bounds),
                    |_, _, _, _| {},
                )),
        )
        // Left spine: solid (`event_spine_width`) or hollow double stroke (`free`)
        .when(!show_copies, |el| {
            if free {
                el.child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left_0()
                        .w(px(1.0))
                        .bg(Hsla::from(spine_color)),
                )
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left(px(2.0))
                        .w(px(1.0))
                        .bg(Hsla::from(spine_color)),
                )
            } else {
                el.child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left_0()
                        .w(px(t.event_spine_width))
                        .bg(Hsla::from(spine_color)),
                )
            }
        })
        // Tentative subtle accent stripe
        .when(tentative && !declined, |el| {
            el.child(
                div()
                    .absolute()
                    .top_0()
                    .right_0()
                    .bottom_0()
                    .left(px(t.event_spine_width))
                    .bg(Hsla::from(with_alpha(t.muted, 0.07))),
            )
        })
        // Tentative `?` mark
        .when(tentative, |el| {
            el.child(
                div()
                    .absolute()
                    .top(px(1.0))
                    .right(px(if private { 18.0 } else { 4.0 }))
                    .text_size(px(9.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .opacity(0.65)
                    .child("?"),
            )
        })
        // Private / confidential lock glyph
        .when(private, |el| {
            el.child(
                div()
                    .absolute()
                    .top(px(4.5))
                    .right(px(5.0))
                    .opacity(0.9)
                    .child(LockGlyph::new(ink).size_px(10.0)),
            )
        })
        // Title
        .child(
            div()
                .text_size(t.scale.px(11.5))
                .line_height(t.scale.px(15.0))
                .font_weight(font_weight_from_u16(t.event_title_weight))
                .when(private, |el| el.pr(px(14.0)))
                .when(declined, |el| el.line_through())
                .whitespace_nowrap()
                .overflow_hidden()
                .text_ellipsis()
                .when(props.obscured, |el| el.opacity(0.0))
                .child(SharedString::from(ev.title.clone())),
        )
        // Time line (90+ min)
        .when(show_time, |el| {
            let line = if let Some(ref sc) = second {
                format!("{start_str} – {end_str} ({} {})", sc.start, sc.label)
            } else {
                format!("{start_str} – {end_str}")
            };
            el.child(
                div()
                    .text_size(t.scale.px(10.5))
                    .line_height(t.scale.px(14.0))
                    .text_color(Hsla::from(sub_ink))
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .when(props.obscured, |el| el.opacity(0.0))
                    .child(SharedString::from(line)),
            )
        })
        // Everyone declined (45+ min)
        .when(show_meta && ev.all_guests_declined, |el| {
            el.child(
                div()
                    .text_size(t.scale.px(10.5))
                    .line_height(t.scale.px(14.0))
                    .text_color(Hsla::from(sub_ink))
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .when(props.obscured, |el| el.opacity(0.0))
                    .child("Everyone declined"),
            )
        })
        // Location (45+ min)
        .when(show_meta && !loc.is_empty(), |el| {
            el.child(
                div()
                    .text_size(t.scale.px(10.5))
                    .line_height(t.scale.px(14.0))
                    .text_color(Hsla::from(sub_ink))
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .when(props.obscured, |el| el.opacity(0.0))
                    .child(SharedString::from(loc)),
            )
        })
        // Resize grips on hover when tall enough
        .when(has_grips, |el| {
            let grip_color = with_alpha(ink, if active_hover { 0.45 } else { 0.0 });
            el.child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(px(RESIZE_EDGE_PX as f32))
                    .cursor_ns_resize()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .w(px(26.0))
                            .h(px(3.0))
                            .rounded(px(2.0))
                            .bg(Hsla::from(grip_color)),
                    ),
            )
            .child(
                div()
                    .absolute()
                    .bottom_0()
                    .left_0()
                    .right_0()
                    .h(px(RESIZE_EDGE_PX as f32))
                    .cursor_ns_resize()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .w(px(26.0))
                            .h(px(3.0))
                            .rounded(px(2.0))
                            .bg(Hsla::from(grip_color)),
                    ),
            )
        })
        // Bottom combined / overlap segments
        .child(render_calendar_colors(
            &bottom_colors,
            overlap_segments,
            3.0,
            t.accent,
        ))
        // Tooltip on hover when not dragging / not copy-picking / not create-mode
        .when(!is_preview && !props.create_mode && !show_copies, |el| {
            el.tooltip(move |_window, cx| {
                cx.new(|_| EventTooltip {
                    title: tip_title.clone(),
                    when_line: tip_when.clone(),
                    saving: unsaved,
                    cal_name: tip_cal_name.clone(),
                    cal_color: cal_rgba,
                    tokens: tip_tokens.clone(),
                })
                .into()
            })
        })
        // Pointer handlers (skip in create_mode so Alt+drag sweep hits column underneath)
        .when(!props.create_mode, |el| {
            let b_left = bounds_for_open.clone();
            el.on_mouse_down(MouseButton::Left, move |ev: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                let rect = rect_from_bounds_or(
                    bounds_for_grab.get(),
                    Rect {
                        top: f32::from(ev.position.y) as f64,
                        left: f32::from(ev.position.x) as f64,
                        width: 120.0,
                        height: f64::from(height_px),
                    },
                );
                cb_grab(ev_grab.clone(), ev.position, rect, window, cx);
            })
            .on_click(move |ev, window, cx| {
                cx.stop_propagation();
                let rect = rect_from_bounds_or(
                    b_left.get(),
                    Rect {
                        top: f32::from(ev.position().y) as f64,
                        left: f32::from(ev.position().x) as f64,
                        width: 120.0,
                        height: f64::from(height_px),
                    },
                );
                cb_open(ev_open.clone(), rect, window, cx);
            })
            .on_mouse_down(MouseButton::Right, move |ev: &MouseDownEvent, _window, cx| {
                cx.stop_propagation();
                right_press_down.set(Some(ev.position));
            })
            .on_mouse_up(MouseButton::Right, move |ev: &MouseUpEvent, window, cx| {
                cx.stop_propagation();
                let start = right_press_up.take();
                let Some(start) = start else {
                    return;
                };
                let dx = f32::from(ev.position.x - start.x) as f64;
                let dy = f32::from(ev.position.y - start.y) as f64;
                if !began_drag(dx, dy, DRAG_THRESHOLD_PX) {
                    let rect = rect_from_bounds_or(
                        bounds_for_edit.get(),
                        Rect {
                            top: f32::from(ev.position.y) as f64,
                            left: f32::from(ev.position.x) as f64,
                            width: 120.0,
                            height: f64::from(height_px),
                        },
                    );
                    cb_edit(ev_edit.clone(), rect, window, cx);
                }
            })
        });

    // Combined copy switcher overlay when hovering a multi-calendar event
    let copy_switcher = if show_copies {
        let (lane_left, lane_width) = props.copy_hover_lane.unwrap_or((0.0, 1.0));
        let cb_hover_copy = props.callbacks.on_hover_copy.clone();
        let cb_open_copy = props.callbacks.on_open_copy.clone();
        let copies = ev.copies.clone();
        let right_copy_cell = props.right_press_start.clone();
        let panel_bounds = props.bounds_cell.clone();
        Some(
            div()
                .absolute()
                .bottom_0()
                .h(px(14.0))
                .left(relative(lane_left))
                .w(relative(lane_width))
                .flex()
                .flex_row()
                .overflow_hidden()
                .rounded_b(radii.card)
                .children(copies.into_iter().enumerate().map(|(ci, copy)| {
                    let c_rgba = parse_hex_rgba(&copy.color, t.accent);
                    let cb_hc = cb_hover_copy.clone();
                    let cb_oc = cb_open_copy.clone();
                    let cb_ec = cb_open_copy.clone();
                    let copy_open = copy.clone();
                    let copy_edit = copy.clone();
                    let rc_down = right_copy_cell.clone();
                    let rc_up = right_copy_cell.clone();
                    let pb_open = panel_bounds.clone();
                    let pb_edit = panel_bounds.clone();
                    let is_sel_copy = props.hovered_copy_idx == Some(ci);

                    div()
                        .id(("copy-seg", (ev.id.unsigned_abs() << 8) as usize + ci))
                        .flex_1()
                        .h_full()
                        .cursor_pointer()
                        .bg(Hsla::from(with_alpha(
                            c_rgba,
                            if is_sel_copy { 0.95 } else { 0.72 },
                        )))
                        .border_t_1()
                        .border_color(Hsla::from(if is_sel_copy { t.text } else { c_rgba }))
                        .on_hover(move |entered, _w, cx| {
                            if *entered {
                                cb_hc(Some(ci), cx);
                            }
                        })
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(move |ev, window, cx| {
                            cx.stop_propagation();
                            let rect = rect_from_bounds_or(
                                pb_open.get(),
                                Rect {
                                    top: f32::from(ev.position().y) as f64,
                                    left: f32::from(ev.position().x) as f64,
                                    width: 120.0,
                                    height: f64::from(height_px),
                                },
                            );
                            cb_oc(copy_open.clone(), rect, false, window, cx);
                        })
                        .on_mouse_down(MouseButton::Right, move |ev, _, cx| {
                            cx.stop_propagation();
                            rc_down.set(Some(ev.position));
                        })
                        .on_mouse_up(MouseButton::Right, move |ev, window, cx| {
                            cx.stop_propagation();
                            let Some(start) = rc_up.take() else {
                                return;
                            };
                            let dx = f32::from(ev.position.x - start.x) as f64;
                            let dy = f32::from(ev.position.y - start.y) as f64;
                            if !began_drag(dx, dy, DRAG_THRESHOLD_PX) {
                                let rect = rect_from_bounds_or(
                                    pb_edit.get(),
                                    Rect {
                                        top: f32::from(ev.position.y) as f64,
                                        left: f32::from(ev.position.x) as f64,
                                        width: 120.0,
                                        height: f64::from(height_px),
                                    },
                                );
                                cb_ec(copy_edit.clone(), rect, true, window, cx);
                            }
                        })
                })),
        )
    } else {
        None
    };

    if let Some(switcher) = copy_switcher {
        card = card.child(switcher);
    }

    div()
        .absolute()
        .top(px(top_px))
        .h(px(height_px))
        .left(relative(left_pct / 100.0))
        .w(relative(width_pct / 100.0))
        .ml(px(dx_px))
        .px(px(3.0))
        .child(card)
        .into_any_element()
}
