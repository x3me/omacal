use std::cell::Cell;
use std::rc::Rc;

use gpui::prelude::FluentBuilder;
use gpui::{
    canvas, div, px, App, Bounds, Context, FocusHandle, Focusable, Hsla, InteractiveElement,
    IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ParentElement, Pixels, Render, Styled, Window,
};

use crate::ui::theme_gpui::{with_alpha, ThemeTokens};

type ChangeHandler = Rc<dyn Fn(f64, &mut Window, &mut App)>;

pub struct Slider {
    min: f64,
    max: f64,
    step: f64,
    value: f64,
    disabled: bool,
    dragging: bool,
    track_bounds: Rc<Cell<Bounds<Pixels>>>,
    focus_handle: FocusHandle,
    tokens: ThemeTokens,
    on_change: Option<ChangeHandler>,
    format_value: Option<Rc<dyn Fn(f64) -> String>>,
}

impl Slider {
    pub fn new(min: f64, max: f64, step: f64, value: f64, tokens: &ThemeTokens, cx: &mut Context<Self>) -> Self {
        let clamped = snap_clamp(value, min, max, step);
        Self {
            min,
            max,
            step: step.max(0.01),
            value: clamped,
            disabled: false,
            dragging: false,
            track_bounds: Rc::new(Cell::new(Bounds::default())),
            focus_handle: cx.focus_handle(),
            tokens: tokens.clone(),
            on_change: None,
            format_value: None,
        }
    }

    pub fn on_change(
        mut self,
        handler: impl Fn(f64, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }

    pub fn format_value(mut self, f: impl Fn(f64) -> String + 'static) -> Self {
        self.format_value = Some(Rc::new(f));
        self
    }

    pub fn set_tokens(&mut self, tokens: ThemeTokens, cx: &mut Context<Self>) {
        self.tokens = tokens;
        cx.notify();
    }

    pub fn set_value(&mut self, value: f64, cx: &mut Context<Self>) {
        self.value = snap_clamp(value, self.min, self.max, self.step);
        cx.notify();
    }

    pub fn value(&self) -> f64 {
        self.value
    }

    pub fn set_disabled(&mut self, disabled: bool, cx: &mut Context<Self>) {
        self.disabled = disabled;
        cx.notify();
    }

    fn update_from_x(&mut self, x: Pixels, window: &mut Window, cx: &mut Context<Self>) {
        let b = self.track_bounds.get();
        let w = f32::from(b.size.width);
        if w <= 1.0 {
            return;
        }
        let frac = ((f32::from(x) - f32::from(b.origin.x)) / w).clamp(0.0, 1.0) as f64;
        let raw = self.min + frac * (self.max - self.min);
        let next = snap_clamp(raw, self.min, self.max, self.step);
        if (next - self.value).abs() > 1e-9 {
            self.value = next;
            if let Some(ref cb) = self.on_change {
                let cb = cb.clone();
                cb(next, window, cx);
            }
            cx.notify();
        }
    }

    fn step_by(&mut self, delta_steps: f64, window: &mut Window, cx: &mut Context<Self>) {
        let next = snap_clamp(
            self.value + delta_steps * self.step,
            self.min,
            self.max,
            self.step,
        );
        if (next - self.value).abs() > 1e-9 {
            self.value = next;
            if let Some(ref cb) = self.on_change {
                let cb = cb.clone();
                cb(next, window, cx);
            }
            cx.notify();
        }
    }
}

fn snap_clamp(val: f64, min: f64, max: f64, step: f64) -> f64 {
    if !val.is_finite() {
        return min;
    }
    let clamped = val.clamp(min, max);
    if step <= 0.0 {
        return clamped;
    }
    let steps = ((clamped - min) / step).round();
    (min + steps * step).clamp(min, max)
}

impl Focusable for Slider {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for Slider {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = &self.tokens;
        let span = (self.max - self.min).max(1e-9);
        let pct = (((self.value - self.min) / span) * 100.0).clamp(0.0, 100.0) as f32;
        let focused = self.focus_handle.is_focused(window);
        let disabled = self.disabled;
        let bounds_cell = self.track_bounds.clone();

        let label = match &self.format_value {
            Some(fmt) => fmt(self.value),
            None => format!("{:.0}", self.value),
        };

        div()
            .id("slider")
            .track_focus(&self.focus_handle)
            .flex()
            .items_center()
            .gap(px(10.0))
            .when(disabled, |el| el.opacity(0.5))
            .when(!disabled, |el| {
                el.on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                    match ev.keystroke.key.as_str() {
                        "left" | "down" => {
                            this.step_by(-1.0, window, cx);
                            cx.stop_propagation();
                        }
                        "right" | "up" => {
                            this.step_by(1.0, window, cx);
                            cx.stop_propagation();
                        }
                        "home" => {
                            let min = this.min;
                            this.set_value(min, cx);
                            if let Some(ref cb) = this.on_change {
                                let cb = cb.clone();
                                cb(min, window, cx);
                            }
                            cx.stop_propagation();
                        }
                        "end" => {
                            let max = this.max;
                            this.set_value(max, cx);
                            if let Some(ref cb) = this.on_change {
                                let cb = cb.clone();
                                cb(max, window, cx);
                            }
                            cx.stop_propagation();
                        }
                        _ => {}
                    }
                }))
            })
            .child(
                div()
                    .relative()
                    .flex_1()
                    .h(px(20.0))
                    .flex()
                    .items_center()
                    .when(!disabled, |el| {
                        el.cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                                    this.focus_handle.focus(window, cx);
                                    this.dragging = true;
                                    this.update_from_x(ev.position.x, window, cx);
                                }),
                            )
                            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, window, cx| {
                                if this.dragging && ev.pressed_button == Some(MouseButton::Left) {
                                    this.update_from_x(ev.position.x, window, cx);
                                } else if this.dragging {
                                    this.dragging = false;
                                }
                            }))
                            .on_mouse_up(
                                MouseButton::Left,
                                cx.listener(|this, _: &MouseUpEvent, _window, cx| {
                                    this.dragging = false;
                                    cx.notify();
                                }),
                            )
                    })
                    .child(
                        canvas(
                            move |bounds, _window, _cx| {
                                bounds_cell.set(bounds);
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .inset_0(),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(4.0))
                            .rounded(px(999.0))
                            .bg(Hsla::from(with_alpha(t.text, 0.14)))
                            .relative()
                            .child(
                                div()
                                    .h_full()
                                    .w(gpui::relative(pct / 100.0))
                                    .rounded(px(999.0))
                                    .bg(Hsla::from(t.accent_fill)),
                            ),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(gpui::relative(pct / 100.0))
                            .ml(px(-7.0))
                            .w(px(14.0))
                            .h(px(14.0))
                            .rounded(px(999.0))
                            .bg(Hsla::from(t.accent_fill))
                            .border_2()
                            .border_color(Hsla::from(if focused { t.text } else { t.surface })),
                    ),
            )
            .child(
                div()
                    .min_w(px(36.0))
                    .text_right()
                    .text_size(t.scale.px(11.5))
                    .text_color(Hsla::from(t.muted))
                    .child(label),
            )
    }
}
