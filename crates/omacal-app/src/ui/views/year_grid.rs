use std::cell::Cell;
use std::rc::Rc;
use std::time::Instant;

use gpui::prelude::FluentBuilder;
use gpui::{
    canvas, div, px, App, Bounds, Context, Entity, FocusHandle, Focusable, FontWeight, Hsla,
    InteractiveElement, IntoElement, ParentElement, Pixels, Render, ScrollDelta, ScrollEvent,
    ScrollHandle, SharedString, StatefulInteractiveElement, Styled, Subscription, Window,
};

use crate::ui::logic::format::long_month;
use crate::ui::logic::weekwindow::{
    can_scroll_edge, rotate_weekdays, row_week_in, wheel_page, PageAccumulator,
};
use crate::ui::state::{CalendarStore, YEAR_MAX, YEAR_MIN};
use crate::ui::theme_gpui::with_alpha;

use super::{handle_day_pick, local_day_start_ms};

pub struct YearGrid {
    store: Entity<CalendarStore>,
    focus_handle: FocusHandle,
    scroll: ScrollHandle,
    scroll_bounds: Rc<Cell<Bounds<Pixels>>>,
    page_acc: PageAccumulator,
    epoch: Instant,
    _sub: Subscription,
}

impl YearGrid {
    pub fn new(store: Entity<CalendarStore>, cx: &mut Context<Self>) -> Self {
        let sub = cx.observe(&store, |_this, _store, cx| cx.notify());
        Self {
            store,
            focus_handle: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            scroll_bounds: Rc::new(Cell::new(Bounds::default())),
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
            self.store.update(cx, |s, cx| {
                s.year_num = (s.year_num + i32::from(dir)).clamp(YEAR_MIN, YEAR_MAX);
                s.load_active_view(cx);
                cx.notify();
            });
            cx.stop_propagation();
        }
    }
}

impl Focusable for YearGrid {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for YearGrid {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (t, year_opt, week_start, show_week_numbers, tz) = {
            let s = self.store.read(cx);
            (
                s.tokens.clone(),
                s.year.clone(),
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
                            row_week_in(row_start_ms, &tz)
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
                                let idx = (r * 7 + c) as isize - (m.lead_blanks as isize);
                                if idx < 0 || (idx as usize) >= m.days.len() {
                                    return div().flex_1().h(px(22.0)).into_any_element();
                                }
                                let d = &m.days[idx as usize];
                                let is_today = d.start_ms == today_start;
                                let store_pick = self.store.clone();
                                let d_ms = d.start_ms;
                                let id_num = (row_idx * 4 + col_idx) * 64 + (r * 7 + c);

                                let d_idx = idx as usize;
                                let m_idx = row_idx * 4 + col_idx;
                                div()
                                    .id(("year-day", id_num))
                                    .debug_selector(move || format!("year-day-{m_idx}-{d_idx}"))
                                    .relative()
                                    .flex_1()
                                    .h(px(22.0))
                                    .rounded(px(999.0))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_size(t.scale.px(10.5))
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
                                    .when(!is_today, |el| {
                                        el.hover(|s| s.bg(Hsla::from(t.surface)))
                                    })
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
                                .children(dow_labels.iter().map(|lbl| {
                                    div()
                                        .flex_1()
                                        .text_center()
                                        .text_size(px(9.0))
                                        .text_color(Hsla::from(t.muted))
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
            .id("year-grid-root")
            .debug_selector(|| "year-grid-root".to_string())
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .on_scroll(cx.listener(Self::handle_wheel))
            .child(
                div().absolute().inset_0().child(canvas(
                    move |b, _, _| scroll_cap.set(b),
                    |_, _, _, _| {},
                )),
            )
            .child(
                div()
                    .w_full()
                    .p(px(4.0))
                    .flex()
                    .flex_col()
                    .gap(px(20.0))
                    .children(rows_of_months),
            )
            .into_any_element()
    }
}
