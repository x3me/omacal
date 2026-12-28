use std::rc::Rc;

use gpui::prelude::FluentBuilder;
use gpui::{
    anchored, deferred, div, px, Anchor, App, Context, FocusHandle, Focusable, Hsla,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, ParentElement, Render,
    SharedString, StatefulInteractiveElement, Styled, Window,
};

use crate::ui::theme_gpui::{with_alpha, ThemeTokens};

#[derive(Clone, Debug)]
pub struct SelectOption<T> {
    pub value: T,
    pub label: SharedString,
}

type SelectChangeHandler<T> = Rc<dyn Fn(&T, &mut Window, &mut App)>;

pub struct Select<T: Clone + PartialEq + 'static> {
    options: Vec<SelectOption<T>>,
    selected: T,
    open: bool,
    disabled: bool,
    highlighted: usize,
    focus_handle: FocusHandle,
    tokens: ThemeTokens,
    on_change: Option<SelectChangeHandler<T>>,
    min_width: f32,
}

impl<T: Clone + PartialEq + 'static> Select<T> {
    pub fn new(
        options: Vec<SelectOption<T>>,
        selected: T,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> Self {
        let highlighted = options.iter().position(|o| o.value == selected).unwrap_or(0);
        Self {
            options,
            selected,
            open: false,
            disabled: false,
            highlighted,
            focus_handle: cx.focus_handle(),
            tokens: tokens.clone(),
            on_change: None,
            min_width: 140.0,
        }
    }

    pub fn on_change(
        mut self,
        handler: impl Fn(&T, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }

    pub fn min_width(mut self, width: f32) -> Self {
        self.min_width = width;
        self
    }

    pub fn set_tokens(&mut self, tokens: ThemeTokens, cx: &mut Context<Self>) {
        self.tokens = tokens;
        cx.notify();
    }

    pub fn set_options(&mut self, options: Vec<SelectOption<T>>, cx: &mut Context<Self>) {
        self.options = options;
        self.highlighted = self
            .options
            .iter()
            .position(|o| o.value == self.selected)
            .unwrap_or(0);
        cx.notify();
    }

    pub fn set_selected(&mut self, value: T, cx: &mut Context<Self>) {
        self.selected = value;
        if let Some(pos) = self.options.iter().position(|o| o.value == self.selected) {
            self.highlighted = pos;
        }
        cx.notify();
    }

    pub fn selected(&self) -> &T {
        &self.selected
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
        cx.notify();
    }

    fn pick(&mut self, idx: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(opt) = self.options.get(idx) else {
            return;
        };
        self.selected = opt.value.clone();
        self.highlighted = idx;
        self.open = false;
        if let Some(ref cb) = self.on_change {
            let cb = cb.clone();
            let val = self.selected.clone();
            cb(&val, window, cx);
        }
        cx.notify();
    }
}

impl<T: Clone + PartialEq + 'static> Focusable for Select<T> {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl<T: Clone + PartialEq + 'static> Render for Select<T> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = &self.tokens;
        let current_label = self
            .options
            .iter()
            .find(|o| o.value == self.selected)
            .map(|o| o.label.clone())
            .unwrap_or_else(|| SharedString::from("Select…"));
        let focused = self.focus_handle.is_focused(window);
        let disabled = self.disabled;
        let is_open = self.open;

        div()
            .id("select-root")
            .relative()
            .track_focus(&self.focus_handle)
            .when(!disabled, |el| {
                el.on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                    match ev.keystroke.key.as_str() {
                        "escape" if this.open => {
                            this.open = false;
                            cx.notify();
                            cx.stop_propagation();
                        }
                        "down" => {
                            if !this.open {
                                this.open = true;
                                this.highlighted = this
                                    .options
                                    .iter()
                                    .position(|o| o.value == this.selected)
                                    .unwrap_or(0);
                            } else if !this.options.is_empty() {
                                this.highlighted = (this.highlighted + 1) % this.options.len();
                            }
                            cx.notify();
                            cx.stop_propagation();
                        }
                        "up" => {
                            if !this.open {
                                this.open = true;
                            } else if !this.options.is_empty() {
                                this.highlighted = if this.highlighted == 0 {
                                    this.options.len() - 1
                                } else {
                                    this.highlighted - 1
                                };
                            }
                            cx.notify();
                            cx.stop_propagation();
                        }
                        "enter" | "space" => {
                            if this.open {
                                let idx = this.highlighted;
                                this.pick(idx, window, cx);
                            } else {
                                this.open = true;
                                cx.notify();
                            }
                            cx.stop_propagation();
                        }
                        _ => {}
                    }
                }))
            })
            .child(
                div()
                    .id("select-trigger")
                    .min_w(t.scale.px(self.min_width))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .px(t.scale.px(8.0))
                    .py(t.scale.px(4.0))
                    .rounded(px(5.0))
                    .bg(Hsla::from(with_alpha(t.text, 0.05)))
                    .border_1()
                    .border_color(Hsla::from(if focused || is_open {
                        t.accent
                    } else {
                        t.hairline
                    }))
                    .text_size(t.scale.px(12.5))
                    .text_color(Hsla::from(t.text))
                    .when(disabled, |el| el.opacity(0.5))
                    .when(!disabled, |el| {
                        el.cursor_pointer()
                            .hover(|s| s.bg(Hsla::from(with_alpha(t.text, 0.08))))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.focus_handle.focus(window, cx);
                                this.open = !this.open;
                                cx.notify();
                            }))
                    })
                    .child(div().truncate().child(current_label))
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(10.0))
                            .text_color(Hsla::from(t.muted))
                            .child("▾"),
                    ),
            )
            .when(is_open, |el| {
                let options = self.options.clone();
                let selected = self.selected.clone();
                let highlighted = self.highlighted;
                let t = self.tokens.clone();
                let min_w = self.min_width;

                let menu = div()
                    .id("select-menu")
                    .min_w(t.scale.px(min_w))
                    .max_h(px(220.0))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(1.0))
                    .p(px(4.0))
                    .bg(Hsla::from(t.surface))
                    .border_1()
                    .border_color(Hsla::from(t.hairline))
                    .rounded(px(8.0))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .children(options.into_iter().enumerate().map(|(idx, opt)| {
                        let is_sel = opt.value == selected;
                        let is_hi = idx == highlighted;
                        div()
                            .id(("select-opt", idx))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .px(px(8.0))
                            .py(px(5.0))
                            .rounded(px(4.0))
                            .cursor_pointer()
                            .text_size(t.scale.px(12.0))
                            .when(is_sel, |el| {
                                el.bg(Hsla::from(t.accent_fill))
                                    .text_color(Hsla::from(t.on_accent))
                            })
                            .when(!is_sel && is_hi, |el| {
                                el.bg(Hsla::from(with_alpha(t.text, 0.10)))
                                    .text_color(Hsla::from(t.text))
                            })
                            .when(!is_sel && !is_hi, |el| {
                                el.text_color(Hsla::from(t.text))
                                    .hover(|s| s.bg(Hsla::from(with_alpha(t.text, 0.08))))
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.pick(idx, window, cx);
                            }))
                            .child(opt.label)
                            .when(is_sel, |el| el.child("✓"))
                    }));

                let scrim = div()
                    .id("select-scrim")
                    .absolute()
                    .inset_0()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _window, cx| {
                            this.open = false;
                            cx.notify();
                        }),
                    );

                el.child(deferred(scrim).with_priority(2)).child(
                    deferred(
                        anchored()
                            .anchor(Anchor::TopLeft)
                            .offset(gpui::point(px(0.0), px(4.0)))
                            .snap_to_window_with_margin(gpui::Edges::all(px(8.0)))
                            .child(menu),
                    )
                    .with_priority(3),
                )
            })
    }
}
