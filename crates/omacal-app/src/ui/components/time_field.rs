use std::rc::Rc;

use gpui::prelude::FluentBuilder;
use gpui::{
    anchored, deferred, div, px, Anchor, App, AppContext, Context, Entity, FocusHandle, Focusable,
    Hsla, InteractiveElement, IntoElement, KeyDownEvent, MouseButton, ParentElement, Render,
    SharedString, StatefulInteractiveElement, Styled, Subscription, Window,
};
use jiff::tz::TimeZone;

use crate::backend::settings::TimeFormat;
use crate::ui::logic::eventform::{ambiguous_local_time_in, skipped_local_time_in};
use crate::ui::logic::format::{display_clock, parse_clock, zoned_at};
use crate::ui::theme_gpui::{with_alpha, ThemeTokens};

use super::text_input::TextInput;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DstTimeStatus {
    Valid,
    Gap,
    Ambiguous,
}

impl DstTimeStatus {
    pub fn check(date_ymd: &str, hhmm: &str, tz: &TimeZone) -> Self {
        if skipped_local_time_in(date_ymd, hhmm, tz) {
            Self::Gap
        } else if ambiguous_local_time_in(date_ymd, hhmm, tz) {
            Self::Ambiguous
        } else {
            Self::Valid
        }
    }

    pub const fn badge_label(self) -> Option<&'static str> {
        match self {
            Self::Valid => None,
            Self::Gap => Some("DST gap"),
            Self::Ambiguous => Some("DST fold"),
        }
    }
}

pub fn time_slots(step_min: u32) -> Vec<String> {
    let step = step_min.max(1) as usize;
    let mut out = Vec::new();
    let mut m = 0usize;
    while m < 24 * 60 {
        out.push(format!("{:02}:{:02}", m / 60, m % 60));
        m += step;
    }
    out
}

fn minutes_of(hhmm: &str) -> Option<u32> {
    let (h, m) = hhmm.split_once(':')?;
    if h.len() != 2 || m.len() != 2 {
        return None;
    }
    let hh = h.parse::<u32>().ok()?;
    let mm = m.parse::<u32>().ok()?;
    (hh < 24 && mm < 60).then_some(hh * 60 + mm)
}

pub fn slot_at_or_before(hhmm: &str, slots: &[String]) -> Option<String> {
    let at = minutes_of(hhmm)?;
    let mut best = slots.first()?.clone();
    for s in slots {
        if minutes_of(s).unwrap_or(0) <= at {
            best = s.clone();
        }
    }
    Some(best)
}

pub fn opening_slot(
    value: &str,
    slots: &[String],
    now_ms: i64,
    is_today: bool,
    tz: &TimeZone,
) -> String {
    if !value.is_empty() {
        if let Some(found) = slot_at_or_before(value, slots) {
            return found;
        }
    }
    if is_today {
        let z = zoned_at(now_ms, tz);
        let now_min = u32::from(z.hour() as u8) * 60 + u32::from(z.minute() as u8);
        if let Some(next) = slots.iter().find(|s| minutes_of(s).unwrap_or(0) > now_min) {
            return next.clone();
        }
        if let Some(last) = slots.last() {
            return last.clone();
        }
    }
    slots
        .iter()
        .find(|s| s.as_str() == "09:00")
        .or_else(|| slots.first())
        .cloned()
        .unwrap_or_else(|| "09:00".into())
}

pub fn duration_note(start: &str, end: &str) -> Option<String> {
    let a = minutes_of(start)?;
    let b = minutes_of(end)?;
    if b <= a {
        return None;
    }
    let d = b - a;
    if d < 60 {
        return Some(format!("{d} min"));
    }
    let h = d / 60;
    let m = d % 60;
    if m == 0 {
        Some(format!("{h} h"))
    } else if m == 30 {
        Some(format!("{h}.5 h"))
    } else {
        Some(format!("{h} h {m} min"))
    }
}

pub fn step_slot(slots: &[String], from: Option<&str>, by: isize) -> String {
    if slots.is_empty() {
        return "09:00".into();
    }
    let Some(f) = from else {
        return slots[0].clone();
    };
    let Some(idx) = slots.iter().position(|s| s == f) else {
        return slots[0].clone();
    };
    let next = (idx as isize + by).clamp(0, slots.len() as isize - 1) as usize;
    slots[next].clone()
}

type ChangeHandler = Rc<dyn Fn(&str, &mut Window, &mut App)>;
type NoteFn = Rc<dyn Fn(&str) -> Option<String>>;

pub struct TimeField {
    value: String,
    date_context: Option<String>,
    open: bool,
    disabled: bool,
    invalid: bool,
    required: bool,
    is_today: bool,
    active_slot: Option<String>,
    slots: Vec<String>,
    time_format: TimeFormat,
    tz: TimeZone,
    input: Entity<TextInput>,
    focus_handle: FocusHandle,
    tokens: ThemeTokens,
    note_fn: Option<NoteFn>,
    on_change: Option<ChangeHandler>,
    _sub: Subscription,
}

impl TimeField {
    pub fn new(
        initial: impl Into<String>,
        placeholder: impl Into<SharedString>,
        time_format: TimeFormat,
        tz: TimeZone,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> Self {
        let initial_val = initial.into();
        let display_val = if initial_val.is_empty() {
            String::new()
        } else {
            display_clock(&initial_val, time_format)
        };
        let slots = time_slots(30);
        let weak = cx.weak_entity();
        let input = cx.new(|cx| {
            TextInput::new(display_val, placeholder, tokens, cx).on_change(
                move |typed, window, cx| {
                    let typed_owned = typed.to_string();
                    let _ = weak.update(cx, |this, cx| {
                        this.handle_typed(&typed_owned, window, cx);
                    });
                },
            )
        });
        let sub = cx.observe(&input, |_, _, cx| cx.notify());

        Self {
            value: initial_val,
            date_context: None,
            open: false,
            disabled: false,
            invalid: false,
            required: false,
            is_today: false,
            active_slot: None,
            slots,
            time_format,
            tz,
            input,
            focus_handle: cx.focus_handle(),
            tokens: tokens.clone(),
            note_fn: None,
            on_change: None,
            _sub: sub,
        }
    }

    pub fn required(mut self, required: bool) -> Self {
        self.required = required;
        self
    }

    pub fn note(mut self, f: impl Fn(&str) -> Option<String> + 'static) -> Self {
        self.note_fn = Some(Rc::new(f));
        self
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

    pub fn set_time_format(&mut self, fmt: TimeFormat, cx: &mut Context<Self>) {
        if self.time_format != fmt {
            self.time_format = fmt;
            let disp = if self.value.is_empty() {
                String::new()
            } else {
                display_clock(&self.value, fmt)
            };
            self.input.update(cx, |inp, cx| inp.set_value(disp, cx));
            cx.notify();
        }
    }

    pub fn set_date_context(&mut self, date_ymd: Option<String>, is_today: bool, cx: &mut Context<Self>) {
        self.date_context = date_ymd;
        self.is_today = is_today;
        cx.notify();
    }

    pub fn dst_status(&self) -> DstTimeStatus {
        let Some(ref d) = self.date_context else {
            return DstTimeStatus::Valid;
        };
        if self.value.is_empty() {
            return DstTimeStatus::Valid;
        }
        DstTimeStatus::check(d, &self.value, &self.tz)
    }

    pub fn value(&self) -> &str {
        &self.value
    }

    pub fn is_invalid(&self) -> bool {
        self.invalid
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

    pub fn set_value(&mut self, hhmm: impl Into<String>, cx: &mut Context<Self>) {
        let next = hhmm.into();
        self.value = next.clone();
        self.invalid = false;
        let disp = if next.is_empty() {
            String::new()
        } else {
            display_clock(&next, self.time_format)
        };
        self.input.update(cx, |inp, cx| {
            inp.set_invalid(false, cx);
            inp.set_value(disp, cx);
        });
        cx.notify();
    }

    pub fn set_disabled(&mut self, disabled: bool, cx: &mut Context<Self>) {
        self.disabled = disabled;
        if disabled {
            self.open = false;
        }
        self.input.update(cx, |inp, cx| inp.set_disabled(disabled, cx));
        cx.notify();
    }

    fn handle_typed(&mut self, typed: &str, window: &mut Window, cx: &mut Context<Self>) {
        let trimmed = typed.trim();
        if trimmed.is_empty() {
            if self.required {
                self.invalid = true;
                self.input.update(cx, |inp, cx| inp.set_invalid(true, cx));
            } else {
                self.invalid = false;
                self.value.clear();
                self.input.update(cx, |inp, cx| inp.set_invalid(false, cx));
                if let Some(ref cb) = self.on_change {
                    let cb = cb.clone();
                    cb("", window, cx);
                }
            }
            cx.notify();
            return;
        }
        if let Some(parsed) = parse_clock(trimmed) {
            self.invalid = false;
            self.input.update(cx, |inp, cx| inp.set_invalid(false, cx));
            self.active_slot = slot_at_or_before(&parsed, &self.slots);
            if self.value != parsed {
                self.value = parsed.clone();
                if let Some(ref cb) = self.on_change {
                    let cb = cb.clone();
                    cb(&parsed, window, cx);
                }
            }
        } else {
            self.invalid = true;
            self.input.update(cx, |inp, cx| inp.set_invalid(true, cx));
        }
        cx.notify();
    }

    fn show(&mut self, cx: &mut Context<Self>) {
        if self.disabled {
            return;
        }
        self.active_slot = Some(opening_slot(
            &self.value,
            &self.slots,
            crate::now_ms(),
            self.is_today,
            &self.tz,
        ));
        self.open = true;
        cx.notify();
    }

    fn pick(&mut self, slot: &str, window: &mut Window, cx: &mut Context<Self>) {
        let next = slot.to_string();
        self.value = next.clone();
        self.invalid = false;
        self.open = false;
        let disp = display_clock(&next, self.time_format);
        self.input.update(cx, |inp, cx| {
            inp.set_invalid(false, cx);
            inp.set_value(disp, cx);
            inp.focus(window, cx);
        });
        if let Some(ref cb) = self.on_change {
            let cb = cb.clone();
            cb(&next, window, cx);
        }
        cx.notify();
    }
}

impl Focusable for TimeField {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for TimeField {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = &self.tokens;
        let is_open = self.open;
        let disabled = self.disabled;
        let dst = self.dst_status();

        div()
            .id("time-field")
            .relative()
            .track_focus(&self.focus_handle)
            .flex()
            .items_center()
            .gap(px(3.0))
            .when(!disabled, |el| {
                el.on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                    match ev.keystroke.key.as_str() {
                        "down" => {
                            if !this.open {
                                this.show(cx);
                            } else {
                                this.active_slot = Some(step_slot(
                                    &this.slots,
                                    this.active_slot.as_deref(),
                                    1,
                                ));
                                cx.notify();
                            }
                            cx.stop_propagation();
                        }
                        "up" => {
                            if !this.open {
                                this.show(cx);
                            } else {
                                this.active_slot = Some(step_slot(
                                    &this.slots,
                                    this.active_slot.as_deref(),
                                    -1,
                                ));
                                cx.notify();
                            }
                            cx.stop_propagation();
                        }
                        "enter" => {
                            if this.open {
                                if let Some(slot) = this.active_slot.clone() {
                                    this.pick(&slot, window, cx);
                                    cx.stop_propagation();
                                }
                            }
                        }
                        "escape" if this.open => {
                            this.open = false;
                            cx.notify();
                            cx.stop_propagation();
                        }
                        _ => {}
                    }
                }))
            })
            .child(
                div()
                    .w(t.scale.px(78.0))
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
            .when(!self.value.is_empty() && !disabled && !self.required, |el| {
                el.child(
                    div()
                        .id("time-field-clear")
                        .px(px(4.0))
                        .py(px(2.0))
                        .rounded(px(4.0))
                        .text_size(px(13.0))
                        .text_color(Hsla::from(t.muted))
                        .cursor_pointer()
                        .hover(|s| {
                            s.text_color(Hsla::from(t.text))
                                .bg(Hsla::from(with_alpha(t.text, 0.08)))
                        })
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.value.clear();
                            this.invalid = false;
                            this.open = false;
                            this.input.update(cx, |inp, cx| {
                                inp.set_invalid(false, cx);
                                inp.set_value("", cx);
                            });
                            if let Some(ref cb) = this.on_change {
                                let cb = cb.clone();
                                cb("", window, cx);
                            }
                            cx.notify();
                        }))
                        .child("×"),
                )
            })
            .child(
                div()
                    .id("time-field-toggle")
                    .px(px(5.0))
                    .py(px(3.0))
                    .rounded(px(4.0))
                    .text_size(px(12.5))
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
                    .child("🕒"),
            )
            .when_some(dst.badge_label(), |el, label| {
                let badge_col = if dst == DstTimeStatus::Gap {
                    t.error
                } else {
                    t.demo
                };
                el.child(
                    div()
                        .px(px(5.0))
                        .py(px(1.5))
                        .rounded(px(4.0))
                        .bg(Hsla::from(with_alpha(badge_col, 0.16)))
                        .text_size(px(10.0))
                        .text_color(Hsla::from(badge_col))
                        .child(label),
                )
            })
            .when(is_open, |el| {
                let t = self.tokens.clone();
                let slots = self.slots.clone();
                let current_val = self.value.clone();
                let active_slot = self.active_slot.clone();
                let fmt = self.time_format;
                let note_fn = self.note_fn.clone();

                let scrim = div()
                    .id("time-field-scrim")
                    .absolute()
                    .inset_0()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _window, cx| {
                            this.open = false;
                            cx.notify();
                        }),
                    );

                let list = div()
                    .id("time-field-list")
                    .min_w(px(108.0))
                    .max_h(px(216.0))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .p(px(4.0))
                    .bg(Hsla::from(t.surface))
                    .border_1()
                    .border_color(Hsla::from(t.hairline))
                    .rounded(px(8.0))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .children(slots.into_iter().enumerate().map(|(idx, slot)| {
                        let is_sel = slot == current_val;
                        let is_act = active_slot.as_deref() == Some(slot.as_str());
                        let label = display_clock(&slot, fmt);
                        let note = note_fn.as_ref().and_then(|f| f(&slot));
                        let slot_pick = slot.clone();
                        div()
                            .id(("time-slot", idx))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(10.0))
                            .px(px(8.0))
                            .py(px(5.0))
                            .rounded(px(4.0))
                            .cursor_pointer()
                            .text_size(px(12.0))
                            .when(is_sel, |el| {
                                el.bg(Hsla::from(t.accent_fill))
                                    .text_color(Hsla::from(t.on_accent))
                            })
                            .when(!is_sel && is_act, |el| {
                                el.border_1()
                                    .border_color(Hsla::from(t.accent))
                                    .text_color(Hsla::from(t.text))
                            })
                            .when(!is_sel && !is_act, |el| {
                                el.text_color(Hsla::from(t.text))
                                    .hover(|s| s.bg(Hsla::from(with_alpha(t.text, 0.08))))
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.pick(&slot_pick, window, cx);
                            }))
                            .child(label)
                            .when_some(note, |el, n| {
                                el.child(
                                    div()
                                        .text_size(px(10.5))
                                        .text_color(Hsla::from(if is_sel {
                                            with_alpha(t.on_accent, 0.8)
                                        } else {
                                            t.muted
                                        }))
                                        .child(n),
                                )
                            })
                    }));

                el.child(deferred(scrim).with_priority(2)).child(
                    deferred(
                        anchored()
                            .anchor(Anchor::TopLeft)
                            .offset(gpui::point(px(0.0), px(4.0)))
                            .snap_to_window_with_margin(gpui::Edges::all(px(8.0)))
                            .child(list),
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
    fn dst_gap_and_ambiguous_detection() {
        let ny = TimeZone::get("America/New_York").unwrap();
        // Spring forward 2026-03-08 02:30 does not exist in America/New_York
        assert_eq!(DstTimeStatus::check("2026-03-08", "02:30", &ny), DstTimeStatus::Gap);
        // Fall back 2026-11-01 01:30 happens twice in America/New_York
        assert_eq!(DstTimeStatus::check("2026-11-01", "01:30", &ny), DstTimeStatus::Ambiguous);
        assert_eq!(DstTimeStatus::check("2026-09-07", "10:00", &ny), DstTimeStatus::Valid);
    }

    #[test]
    fn timepicker_slots_and_duration_notes() {
        let slots = time_slots(30);
        assert_eq!(slots.len(), 48);
        assert_eq!(slot_at_or_before("11:15", &slots).as_deref(), Some("11:00"));
        assert_eq!(duration_note("09:00", "10:30").as_deref(), Some("1.5 h"));
        assert_eq!(duration_note("09:00", "09:45").as_deref(), Some("45 min"));
        assert_eq!(duration_note("09:00", "08:00"), None);
        assert_eq!(step_slot(&slots, Some("09:00"), 1), "09:30");
    }
}
