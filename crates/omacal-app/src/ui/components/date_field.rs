use std::rc::Rc;

use gpui::prelude::FluentBuilder;
use gpui::{
    anchored, deferred, div, px, Anchor, App, AppContext, Context, Entity, FocusHandle, Focusable,
    FontWeight, Hsla, InteractiveElement, IntoElement, KeyDownEvent, MouseButton, ParentElement,
    Render, SharedString, StatefulInteractiveElement, Styled, Subscription, Window,
};
use jiff::tz::TimeZone;
use jiff::ToSpan;

use crate::backend::settings::WeekStart;
use crate::ui::logic::format::{long_month, short_weekday, zoned_at};
use crate::ui::logic::weekwindow::rotate_weekdays;
use crate::ui::theme_gpui::{with_alpha, ThemeTokens};

use super::text_input::TextInput;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ymd {
    pub y: i32,
    pub m: u8,
    pub d: u8,
}

impl Ymd {
    pub fn from_civil(date: jiff::civil::Date) -> Self {
        Self {
            y: i32::from(date.year()),
            m: date.month() as u8,
            d: date.day() as u8,
        }
    }

    pub fn to_civil(self) -> Option<jiff::civil::Date> {
        jiff::civil::Date::new(self.y as i16, self.m as i8, self.d as i8).ok()
    }
}

pub fn parse_ymd(text: &str) -> Option<Ymd> {
    let t = text.trim();
    let d: jiff::civil::Date = t.parse().ok()?;
    if t.len() != 10 {
        return None;
    }
    Some(Ymd::from_civil(d))
}

pub fn format_ymd(ymd: Ymd) -> String {
    format!("{:04}-{:02}-{:02}", ymd.y, ymd.m, ymd.d)
}

pub fn days_in_month(y: i32, m: u8) -> u8 {
    jiff::civil::Date::new(y as i16, m as i8, 1)
        .map(|d| d.days_in_month() as u8)
        .unwrap_or(30)
}

pub fn add_months(ymd: Ymd, n: i32) -> Ymd {
    let total = ymd.y * 12 + (i32::from(ymd.m) - 1) + n;
    let ny = total.div_euclid(12);
    let nm = (total.rem_euclid(12) + 1) as u8;
    let nd = ymd.d.min(days_in_month(ny, nm));
    Ymd {
        y: ny,
        m: nm,
        d: nd,
    }
}

pub fn add_days(ymd: Ymd, n: i64) -> Ymd {
    let Some(c) = ymd.to_civil() else {
        return ymd;
    };
    c.checked_add(n.days())
        .map(Ymd::from_civil)
        .unwrap_or(ymd)
}

pub fn column_of(ymd: Ymd, start: WeekStart) -> usize {
    let Some(c) = ymd.to_civil() else {
        return 0;
    };
    let day = c.weekday().to_monday_zero_offset() as usize;
    let ws = start.weekday().to_monday_zero_offset() as usize;
    (day + 7 - ws) % 7
}

pub fn weekday_headings(start: WeekStart) -> Vec<&'static str> {
    let mon_first = [
        short_weekday(jiff::civil::Weekday::Monday),
        short_weekday(jiff::civil::Weekday::Tuesday),
        short_weekday(jiff::civil::Weekday::Wednesday),
        short_weekday(jiff::civil::Weekday::Thursday),
        short_weekday(jiff::civil::Weekday::Friday),
        short_weekday(jiff::civil::Weekday::Saturday),
        short_weekday(jiff::civil::Weekday::Sunday),
    ];
    rotate_weekdays(&mon_first, start)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MonthCell {
    pub date: Ymd,
    pub in_month: bool,
}

pub fn month_grid(cursor: Ymd, start: WeekStart) -> Vec<MonthCell> {
    let first = Ymd {
        y: cursor.y,
        m: cursor.m,
        d: 1,
    };
    let lead = column_of(first, start) as i64;
    (0..42)
        .map(|i| {
            let date = add_days(first, i - lead);
            MonthCell {
                date,
                in_month: date.y == cursor.y && date.m == cursor.m,
            }
        })
        .collect()
}

type ChangeHandler = Rc<dyn Fn(&str, &mut Window, &mut App)>;

pub struct DateField {
    value: String,
    open: bool,
    disabled: bool,
    cursor: Ymd,
    week_start: WeekStart,
    tz: TimeZone,
    input: Entity<TextInput>,
    focus_handle: FocusHandle,
    tokens: ThemeTokens,
    on_change: Option<ChangeHandler>,
    _sub: Subscription,
}

impl DateField {
    pub fn new(
        initial: impl Into<String>,
        week_start: WeekStart,
        tz: TimeZone,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> Self {
        let initial_str = initial.into();
        let today = Ymd::from_civil(zoned_at(crate::now_ms(), &tz).date());
        let cursor = parse_ymd(&initial_str).unwrap_or(today);

        let weak = cx.weak_entity();
        let input = cx.new(|cx| {
            TextInput::new(initial_str.clone(), "yyyy-mm-dd", tokens, cx).on_change(
                move |next, window, cx| {
                    let next_owned = next.to_string();
                    let _ = weak.update(cx, |this, cx| {
                        this.value = next_owned.clone();
                        if let Some(parsed) = parse_ymd(&next_owned) {
                            this.cursor = parsed;
                        }
                        if let Some(ref cb) = this.on_change {
                            let cb = cb.clone();
                            cb(&next_owned, window, cx);
                        }
                        cx.notify();
                    });
                },
            )
        });

        let sub = cx.observe(&input, |_, _, cx| cx.notify());

        Self {
            value: initial_str,
            open: false,
            disabled: false,
            cursor,
            week_start,
            tz,
            input,
            focus_handle: cx.focus_handle(),
            tokens: tokens.clone(),
            on_change: None,
            _sub: sub,
        }
    }

    pub fn on_change(
        mut self,
        handler: impl Fn(&str, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }

    pub fn set_tokens(&mut self, tokens: ThemeTokens, cx: &mut Context<Self>) {
        self.tokens = tokens.clone();
        self.input.update(cx, |inp, cx| inp.set_tokens(tokens, cx));
        cx.notify();
    }

    pub fn set_week_start(&mut self, ws: WeekStart, cx: &mut Context<Self>) {
        self.week_start = ws;
        cx.notify();
    }

    pub fn value(&self) -> &str {
        &self.value
    }

    pub fn set_value(&mut self, value: impl Into<String>, cx: &mut Context<Self>) {
        let v = value.into();
        self.value = v.clone();
        if let Some(parsed) = parse_ymd(&v) {
            self.cursor = parsed;
        }
        self.input.update(cx, |inp, cx| inp.set_value(v, cx));
        cx.notify();
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        if self.open {
            self.open = false;
            cx.notify();
        }
    }

    pub fn set_disabled(&mut self, disabled: bool, cx: &mut Context<Self>) {
        self.disabled = disabled;
        if disabled {
            self.open = false;
        }
        self.input.update(cx, |inp, cx| inp.set_disabled(disabled, cx));
        cx.notify();
    }

    fn show(&mut self, cx: &mut Context<Self>) {
        if self.disabled {
            return;
        }
        let today = Ymd::from_civil(zoned_at(crate::now_ms(), &self.tz).date());
        self.cursor = parse_ymd(&self.value).unwrap_or(today);
        self.open = true;
        cx.notify();
    }

    fn commit(&mut self, ymd: Ymd, window: &mut Window, cx: &mut Context<Self>) {
        let iso = format_ymd(ymd);
        self.value = iso.clone();
        self.cursor = ymd;
        self.open = false;
        self.input.update(cx, |inp, cx| {
            inp.set_value(iso.clone(), cx);
            inp.focus(window, cx);
        });
        if let Some(ref cb) = self.on_change {
            let cb = cb.clone();
            cb(&iso, window, cx);
        }
        cx.notify();
    }
}

impl Focusable for DateField {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for DateField {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = &self.tokens;
        let is_open = self.open;
        let disabled = self.disabled;
        let grid = month_grid(self.cursor, self.week_start);
        let headings = weekday_headings(self.week_start);
        let month_label = format!("{} {}", long_month(self.cursor.m as i8), self.cursor.y);
        let cursor_iso = format_ymd(self.cursor);
        let value = self.value.clone();

        div()
            .id("date-field")
            .relative()
            .track_focus(&self.focus_handle)
            .flex()
            .items_center()
            .gap(px(4.0))
            .when(!disabled, |el| {
                el.on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                    if !this.open {
                        return;
                    }
                    match ev.keystroke.key.as_str() {
                        "escape" => {
                            this.open = false;
                            cx.notify();
                            cx.stop_propagation();
                        }
                        "left" => {
                            this.cursor = add_days(this.cursor, -1);
                            cx.notify();
                            cx.stop_propagation();
                        }
                        "right" => {
                            this.cursor = add_days(this.cursor, 1);
                            cx.notify();
                            cx.stop_propagation();
                        }
                        "up" => {
                            this.cursor = add_days(this.cursor, -7);
                            cx.notify();
                            cx.stop_propagation();
                        }
                        "down" => {
                            this.cursor = add_days(this.cursor, 7);
                            cx.notify();
                            cx.stop_propagation();
                        }
                        "pageup" => {
                            this.cursor = add_months(this.cursor, -1);
                            cx.notify();
                            cx.stop_propagation();
                        }
                        "pagedown" => {
                            this.cursor = add_months(this.cursor, 1);
                            cx.notify();
                            cx.stop_propagation();
                        }
                        "enter" | "space" => {
                            let d = this.cursor;
                            this.commit(d, window, cx);
                            cx.stop_propagation();
                        }
                        _ => {}
                    }
                }))
            })
            .child(
                div()
                    .w(t.scale.px(108.0))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _window, cx| {
                            if !this.open {
                                this.show(cx);
                            }
                        }),
                    )
                    .child(self.input.clone()),
            )
            .child(
                div()
                    .id("date-field-toggle")
                    .px(px(5.0))
                    .py(px(3.0))
                    .rounded(px(4.0))
                    .text_size(px(13.0))
                    .text_color(Hsla::from(t.text))
                    .when(disabled, |el| el.opacity(0.5))
                    .when(!disabled, |el| {
                        el.cursor_pointer()
                            .hover(|s| s.bg(Hsla::from(with_alpha(t.text, 0.10))))
                            .on_click(cx.listener(|this, _, _window, cx| {
                                if this.open {
                                    this.open = false;
                                    cx.notify();
                                } else {
                                    this.show(cx);
                                }
                            }))
                    })
                    .child("📅"),
            )
            .when(is_open, |el| {
                let t = self.tokens.clone();
                let scrim = div()
                    .id("date-field-scrim")
                    .absolute()
                    .inset_0()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _window, cx| {
                            this.open = false;
                            cx.notify();
                        }),
                    );

                let cal = div()
                    .id("date-field-cal")
                    .p(px(8.0))
                    .bg(Hsla::from(t.surface))
                    .border_1()
                    .border_color(Hsla::from(t.hairline))
                    .rounded(px(8.0))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .mb(px(6.0))
                            .child(
                                div()
                                    .id("cal-prev")
                                    .px(px(6.0))
                                    .py(px(2.0))
                                    .rounded(px(4.0))
                                    .cursor_pointer()
                                    .text_color(Hsla::from(t.muted))
                                    .hover(|s| s.text_color(Hsla::from(t.text)).bg(Hsla::from(with_alpha(t.text, 0.08))))
                                    .on_click(cx.listener(|this, _, _window, cx| {
                                        this.cursor = add_months(this.cursor, -1);
                                        cx.notify();
                                    }))
                                    .child("‹"),
                            )
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(Hsla::from(t.text))
                                    .child(SharedString::from(month_label)),
                            )
                            .child(
                                div()
                                    .id("cal-next")
                                    .px(px(6.0))
                                    .py(px(2.0))
                                    .rounded(px(4.0))
                                    .cursor_pointer()
                                    .text_color(Hsla::from(t.muted))
                                    .hover(|s| s.text_color(Hsla::from(t.text)).bg(Hsla::from(with_alpha(t.text, 0.08))))
                                    .on_click(cx.listener(|this, _, _window, cx| {
                                        this.cursor = add_months(this.cursor, 1);
                                        cx.notify();
                                    }))
                                    .child("›"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(2.0))
                            .mb(px(2.0))
                            .children(headings.into_iter().map(|h| {
                                div()
                                    .w(px(28.0))
                                    .text_center()
                                    .text_size(px(10.0))
                                    .text_color(Hsla::from(t.muted))
                                    .child(h)
                            })),
                    )
                    .children((0..6).map(|row_idx| {
                        let row_cells = &grid[row_idx * 7..(row_idx + 1) * 7];
                        div().flex().gap(px(2.0)).mt(px(2.0)).children(
                            row_cells.iter().enumerate().map(|(col_idx, cell)| {
                                let iso = format_ymd(cell.date);
                                let is_sel = iso == value;
                                let is_cur = iso == cursor_iso;
                                let d = cell.date;
                                let fg = if is_sel {
                                    t.on_accent
                                } else if !cell.in_month {
                                    with_alpha(t.muted, 0.55)
                                } else {
                                    t.text
                                };
                                div()
                                    .id(("cal-day", row_idx * 7 + col_idx))
                                    .w(px(28.0))
                                    .h(px(26.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(4.0))
                                    .cursor_pointer()
                                    .text_size(px(12.0))
                                    .text_color(Hsla::from(fg))
                                    .when(is_sel, |el| el.bg(Hsla::from(t.accent_fill)))
                                    .when(!is_sel, |el| {
                                        el.hover(|s| s.bg(Hsla::from(with_alpha(t.text, 0.08))))
                                    })
                                    .when(is_cur && !is_sel, |el| {
                                        el.border_1().border_color(Hsla::from(t.accent))
                                    })
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.commit(d, window, cx);
                                    }))
                                    .child(format!("{}", cell.date.d))
                            }),
                        )
                    }));

                el.child(deferred(scrim).with_priority(2)).child(
                    deferred(
                        anchored()
                            .anchor(Anchor::TopLeft)
                            .offset(gpui::point(px(0.0), px(4.0)))
                            .snap_to_window_with_margin(gpui::Edges::all(px(8.0)))
                            .child(cal),
                    )
                    .with_priority(3),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn datepicker_grid_and_civil_arithmetic() {
        assert_eq!(parse_ymd("2026-02-31"), None);
        assert_eq!(parse_ymd("2026-9-01"), None);
        let d = parse_ymd("2026-01-31").unwrap();
        assert_eq!(format_ymd(add_months(d, 1)), "2026-02-28");
        assert_eq!(format_ymd(add_days(d, 1)), "2026-02-01");
        let grid = month_grid(Ymd { y: 2026, m: 9, d: 1 }, WeekStart::Monday);
        assert_eq!(grid.len(), 42);
        assert_eq!(weekday_headings(WeekStart::Sunday)[0], "Sun");
    }
}
