use std::cell::Cell;
use std::rc::Rc;

use gpui::prelude::FluentBuilder;
use gpui::{
    canvas, div, px, App, Bounds, Context, Entity, FocusHandle, Focusable, FontWeight, Hsla,
    InteractiveElement, IntoElement, MouseButton, MouseDownEvent, MouseUpEvent, ParentElement,
    Pixels, Render, ScrollHandle, SharedString, StatefulInteractiveElement, Styled, Subscription,
    Window,
};
use jiff::tz::TimeZone;

use crate::backend::settings::DateFormat;
use crate::ui::components::{LockGlyph, WeatherGlyph};
use crate::ui::logic::drag::{began_drag, Rect, DRAG_THRESHOLD_PX};
use crate::ui::logic::eventform::{is_free, is_private, is_unsaved};
use crate::ui::logic::filmstrip::{days_from_month, days_from_week, ListDay};
use crate::ui::logic::format::{
    format_clock_in, format_temp, short_month, short_weekday, weather_by_date, weather_date_key_in,
    weather_freshness, zoned_at,
};
use crate::ui::logic::keyboardnav::cursor_names_event;
use crate::ui::logic::location::{location_label, meeting_url};
use crate::ui::logic::views::View;
use crate::ui::logic::weekwindow::{
    filter_weekends_in, skip_weekend_start_in, slice_week, visible_index,
};
use crate::ui::state::CalendarStore;
use crate::ui::theme_gpui::{color_mix_srgb, parse_hex_rgba, with_alpha};

use super::{open_occurrence, open_weather_popover, rect_from_bounds_or, render_calendar_colors};

pub struct Filmstrip {
    store: Entity<CalendarStore>,
    focus_handle: FocusHandle,
    scroll: ScrollHandle,
    scroll_bounds: Rc<Cell<Bounds<Pixels>>>,
    now_bounds: Rc<Cell<Bounds<Pixels>>>,
    right_press: super::RightPressCell,
    handled_reveal_now: u64,
    _sub: Subscription,
}

impl Filmstrip {
    pub fn new(store: Entity<CalendarStore>, cx: &mut Context<Self>) -> Self {
        let reveal = store.read(cx).reveal_now_request;
        let sub = cx.observe(&store, |_this, _store, cx| cx.notify());
        Self {
            store,
            focus_handle: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            scroll_bounds: Rc::new(Cell::new(Bounds::default())),
            now_bounds: Rc::new(Cell::new(Bounds::default())),
            right_press: Rc::new(Cell::new(None)),
            handled_reveal_now: reveal,
            _sub: sub,
        }
    }

    fn format_day_header(ms: i64, fmt: DateFormat, tz: &TimeZone) -> String {
        let d = zoned_at(ms, tz).date();
        match fmt {
            DateFormat::Locale => format!(
                "{}, {} {}",
                short_weekday(d.weekday()),
                short_month(d.month()),
                d.day()
            ),
            _ => fmt.display(d),
        }
    }

    fn active_days(&self, cx: &App) -> Vec<ListDay> {
        let s = self.store.read(cx);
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
                days_from_week(&sliced)
            }
            View::Month => s
                .effective_visible_month()
                .map(|m| days_from_month(&m))
                .unwrap_or_default(),
            View::Year | View::BigYear => Vec::new(),
        }
    }
}

impl Focusable for Filmstrip {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for Filmstrip {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let days = self.active_days(cx);
        let (
            t,
            time_format,
            date_format,
            temp_unit,
            tz,
            weather,
            weather_stale,
            kbd_cursor,
            reveal_req,
        ) = {
            let s = self.store.read(cx);
            let now_ms = crate::now_ms();
            let wx_stale = s
                .weather
                .as_ref()
                .is_none_or(|w| weather_freshness(w.fetched_at, now_ms).1);
            (
                s.tokens.clone(),
                s.time_format,
                s.date_format,
                s.temperature_unit,
                s.tz(),
                s.weather.clone(),
                wx_stale,
                if s.keyboard_active {
                    Some(s.keyboard_cursor)
                } else {
                    None
                },
                s.reveal_now_request,
            )
        };

        let now_ms = crate::now_ms();

        // Scroll NOW separator into view on explicit Today request
        if reveal_req != self.handled_reveal_now {
            let has_today = days
                .iter()
                .any(|d| now_ms >= d.start_ms && now_ms < d.end_ms);
            if has_today {
                let nb = self.now_bounds.get();
                let sb = self.scroll_bounds.get();
                if f32::from(sb.size.height) > 0.0 && f32::from(nb.size.height) > 0.0 {
                    let cur_top = (-f32::from(self.scroll.offset().y)).max(0.0);
                    let marker_top = f32::from(nb.origin.y) - f32::from(sb.origin.y) + cur_top;
                    let target = (marker_top - f32::from(sb.size.height) * 0.45).max(0.0);
                    self.scroll.set_offset(gpui::point(px(0.0), px(-target)));
                    self.handled_reveal_now = reveal_req;
                }
            }
        }

        if days.is_empty() {
            return div()
                .id("filmstrip-empty")
                .debug_selector(|| "filmstrip-empty".to_string())
                .size_full()
                .px(px(2.0))
                .py(px(10.0))
                .text_size(t.scale.px(12.5))
                .text_color(Hsla::from(t.muted))
                .child("Nothing scheduled.")
                .into_any_element();
        }

        let wx_map = weather_by_date(weather.as_ref());
        let radii = t.event_radii();
        let scroll_cap = self.scroll_bounds.clone();
        let now_cap = self.now_bounds.clone();
        let now_clock_str = format_clock_in(now_ms, time_format, &tz);

        let sections = days.into_iter().enumerate().map(|(di, day)| {
            let is_today = now_ms >= day.start_ms && now_ms < day.end_ms;
            let marker_idx = if is_today {
                Some(
                    day.events
                        .iter()
                        .position(|ev| !ev.is_all_day && ev.start_ms > now_ms)
                        .unwrap_or(day.events.len()),
                )
            } else {
                None
            };
            let is_kbd_day = kbd_cursor.is_some_and(|c| c.day_start_ms == day.start_ms);
            let date_label = Self::format_day_header(day.start_ms, date_format, &tz);
            let date_key = weather_date_key_in(day.start_ms, &tz);
            let wx = wx_map.get(&date_key).cloned();

            let store_wx = self.store.clone();
            let wx_bounds = Rc::new(Cell::new(Bounds::default()));
            let wx_cap = wx_bounds.clone();
            let wx_click_b = wx_bounds.clone();
            let day_ms = day.start_ms;

            let now_cap_row = now_cap.clone();
            let now_lbl = now_clock_str.clone();
            let now_row_el = move |key_idx: usize| {
                let nc = now_cap_row.clone();
                let lbl = now_lbl.clone();
                div()
                    .id(("film-now", key_idx))
                    .relative()
                    .w_full()
                    .px(px(10.0))
                    .py(px(2.0))
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .child(canvas(move |b, _, _| nc.set(b), |_, _, _, _| {})),
                    )
                    .child(
                        div()
                            .flex_none()
                            .w(px(92.0))
                            .text_size(px(10.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(Hsla::from(t.accent))
                            .child(SharedString::from(lbl)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .border_t_2()
                            .border_color(Hsla::from(t.accent)),
                    )
            };

            let mut list_items = Vec::new();
            let event_count = day.events.len();

            for (ei, ev) in day.events.into_iter().enumerate() {
                if marker_idx == Some(ei) {
                    list_items.push(now_row_el(di * 1000 + ei).into_any_element());
                }

                let cal_rgba = parse_hex_rgba(&ev.color, t.accent);
                let free = is_free(&ev);
                let private = is_private(&ev);
                let declined = ev.response == "declined";
                let nobody_coming = ev.all_guests_declined;
                let combined = ev.copies.len() > 1;
                let unsaved = is_unsaved(&ev);
                let pending = unsaved
                    || self
                        .store
                        .read(cx)
                        .pending_queue
                        .is_pending(ev.id, ev.start_ms);
                let kbd_ev =
                    kbd_cursor.is_some_and(|cur| cursor_names_event(cur, day.start_ms, &ev));

                let when_str = if ev.is_all_day {
                    "All day".to_string()
                } else {
                    format!(
                        "{}–{}",
                        format_clock_in(ev.start_ms, time_format, &tz),
                        format_clock_in(ev.end_ms, time_format, &tz)
                    )
                };
                let when_color = if ev.is_all_day {
                    color_mix_srgb(cal_rgba, t.muted, 60.0)
                } else {
                    t.muted
                };
                let loc = location_label(ev.location.as_deref());
                let join_url = (!unsaved)
                    .then(|| {
                        ev.conference
                            .clone()
                            .or_else(|| meeting_url(ev.location.as_deref()))
                    })
                    .flatten();
                let copy_colors: Vec<String> = ev.copies.iter().map(|c| c.color.clone()).collect();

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
                let store_join = self.store.clone();
                let ev_open = ev.clone();
                let ev_edit = ev.clone();
                let ev_id = ev.id;

                let row_btn = div()
                    .id(("film-row", di * 1000 + ei))
                    .debug_selector(move || format!("film-row-{di}-{ei}"))
                    .relative()
                    .flex_initial()
                    .min_w_0()
                    .pl(px(10.0))
                    .pr(px(8.0))
                    .py(px(4.0))
                    .rounded(radii.chip)
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .when(pending, |el| el.opacity(0.62))
                    .when(kbd_ev, |el| {
                        el.border_2().border_color(Hsla::from(t.accent))
                    })
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .child(canvas(move |b, _, _| bounds_cap.set(b), |_, _, _, _| {})),
                    )
                    // Spine (2px solid, or hollow 1px + 1px for Free)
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
                    } else {
                        div()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left_0()
                            .w(px(2.0))
                            .rounded_l(radii.chip)
                            .bg(Hsla::from(cal_rgba))
                    })
                    .child(
                        div()
                            .flex_none()
                            .w(px(92.0))
                            .text_size(t.scale.px(11.5))
                            .text_color(Hsla::from(when_color))
                            .child(SharedString::from(when_str)),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .text_size(t.scale.px(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(Hsla::from(if combined {
                                t.text
                            } else if declined || nobody_coming {
                                t.muted
                            } else {
                                t.text
                            }))
                            .when(declined || nobody_coming, |el| el.line_through())
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(SharedString::from(ev.title)),
                    )
                    .when(!loc.is_empty(), |el| {
                        el.child(
                            div()
                                .min_w_0()
                                .text_size(t.scale.px(11.0))
                                .text_color(Hsla::from(t.muted))
                                .whitespace_nowrap()
                                .overflow_hidden()
                                .text_ellipsis()
                                .child(SharedString::from(loc)),
                        )
                    })
                    .when(private, |el| {
                        el.child(
                            div()
                                .flex_none()
                                .child(LockGlyph::new(t.muted).size_px(10.5)),
                        )
                    })
                    .when(ev.recurring, |el| {
                        el.child(
                            div()
                                .flex_none()
                                .text_size(px(11.0))
                                .text_color(Hsla::from(t.muted))
                                .child("↻"),
                        )
                    })
                    .when(ev.attendees > 1, |el| {
                        el.child(
                            div()
                                .flex_none()
                                .text_size(px(10.5))
                                .text_color(Hsla::from(t.muted))
                                .child(SharedString::from(format!("👥 {}", ev.attendees))),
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
                                width: 200.0,
                                height: 24.0,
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
                        r_down.set(Some((r_id_d, r_start_d, ev.position)));
                    })
                    .on_mouse_up(MouseButton::Right, move |ev: &MouseUpEvent, _, cx| {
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
                                    width: 200.0,
                                    height: 24.0,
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
                    });

                let row_pair = div()
                    .w_full()
                    .flex()
                    .items_center()
                    .rounded(radii.chip)
                    .hover(|s| s.bg(Hsla::from(with_alpha(t.text, 0.06))))
                    .child(row_btn)
                    .when(join_url.is_some(), |el| {
                        el.child(
                            div()
                                .id(("film-join", di * 1000 + ei))
                                .flex_none()
                                .px(px(6.0))
                                .py(px(2.0))
                                .rounded(px(4.0))
                                .cursor_pointer()
                                .text_size(px(11.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(Hsla::from(t.accent))
                                .hover(|s| s.bg(Hsla::from(with_alpha(t.accent, 0.22))))
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    store_join.update(cx, |s, cx| {
                                        s.open_conference(ev_id, cx);
                                    });
                                })
                                .child("Join"),
                        )
                    });

                list_items.push(row_pair.into_any_element());
            }

            if marker_idx == Some(event_count) {
                list_items.push(now_row_el(di * 1000 + event_count).into_any_element());
            }

            div()
                .w_full()
                .pt(px(6.0))
                .pb(px(8.0))
                .when(di > 0, |el| {
                    el.border_t_1().border_color(Hsla::from(t.hairline))
                })
                .when(is_kbd_day, |el| {
                    el.pl(px(6.0))
                        .border_l_2()
                        .border_color(Hsla::from(with_alpha(t.accent, 0.55)))
                })
                .flex()
                .flex_col()
                .child(
                    div()
                        .mb(px(4.0))
                        .py(px(2.0))
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(t.scale.px(11.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(Hsla::from(t.muted))
                                .child(SharedString::from(date_label.to_uppercase())),
                        )
                        .when_some(wx, |el, wx_day| {
                            let temp_lbl = format!("{}°", format_temp(wx_day.tmax, temp_unit));
                            el.child(
                                div()
                                    .id(("film-wx", di))
                                    .relative()
                                    .flex()
                                    .items_center()
                                    .gap(px(3.0))
                                    .cursor_pointer()
                                    .text_size(t.scale.px(11.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(Hsla::from(t.muted))
                                    .when(weather_stale, |el| el.opacity(0.45))
                                    .hover(|s| s.text_color(Hsla::from(t.text)))
                                    .child(div().absolute().inset_0().child(canvas(
                                        move |b, _, _| wx_cap.set(b),
                                        |_, _, _, _| {},
                                    )))
                                    .child(WeatherGlyph::new(&wx_day.bucket, t.muted).size_px(12.0))
                                    .child(SharedString::from(temp_lbl))
                                    .on_click(move |ev, _, cx| {
                                        cx.stop_propagation();
                                        let rect = rect_from_bounds_or(
                                            wx_click_b.get(),
                                            Rect {
                                                top: f32::from(ev.position().y) as f64,
                                                left: f32::from(ev.position().x) as f64,
                                                width: 32.0,
                                                height: 16.0,
                                            },
                                        );
                                        open_weather_popover(&store_wx, day_ms, rect, cx);
                                    }),
                            )
                        }),
                )
                .child(div().w_full().flex().flex_col().children(list_items))
        });

        div()
            .id("filmstrip-root")
            .debug_selector(|| "filmstrip-root".to_string())
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .child(canvas(move |b, _, _| scroll_cap.set(b), |_, _, _, _| {})),
            )
            .child(div().w_full().flex().flex_col().children(sections))
            .into_any_element()
    }
}
