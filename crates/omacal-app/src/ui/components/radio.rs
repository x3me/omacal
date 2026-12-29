use std::rc::Rc;

use gpui::prelude::FluentBuilder;
use gpui::{
    div, px, App, ElementId, Hsla, InteractiveElement, IntoElement, KeyDownEvent, ParentElement,
    RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window,
};

use crate::ui::logic::keyboardnav::{cycle_choice_index, resolve_choice_key, ChoiceKeyAction};
use crate::ui::theme_gpui::{with_alpha, ThemeTokens};

type SelectHandler = Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct Radio {
    id: ElementId,
    selected: bool,
    disabled: bool,
    label: Option<SharedString>,
    tokens: ThemeTokens,
    on_select: Option<SelectHandler>,
}

impl Radio {
    pub fn new(id: impl Into<ElementId>, selected: bool, tokens: &ThemeTokens) -> Self {
        Self {
            id: id.into(),
            selected,
            disabled: false,
            label: None,
            tokens: tokens.clone(),
            on_select: None,
        }
    }

    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn on_select(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Radio {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let t = &self.tokens;
        let selected = self.selected;
        let disabled = self.disabled;
        let on_select = self.on_select;

        let ring_border = if selected {
            t.accent_fill
        } else {
            with_alpha(t.text, 0.28)
        };

        div()
            .id(self.id)
            .flex()
            .items_center()
            .gap(px(7.0))
            .when(disabled, |el| el.opacity(0.5))
            .when(!disabled, |el| {
                el.cursor_pointer().when_some(on_select, |el, cb| {
                    el.on_click(move |_, window, cx| cb(window, cx))
                })
            })
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(15.0))
                    .h(px(15.0))
                    .rounded(px(999.0))
                    .bg(Hsla::from(with_alpha(t.text, 0.04)))
                    .border_1()
                    .border_color(Hsla::from(ring_border))
                    .when(selected, |el| {
                        el.child(
                            div()
                                .w(px(7.0))
                                .h(px(7.0))
                                .rounded(px(999.0))
                                .bg(Hsla::from(t.accent_fill)),
                        )
                    }),
            )
            .when_some(self.label, |el, label| {
                el.child(
                    div()
                        .text_size(t.scale.px(12.5))
                        .text_color(Hsla::from(t.text))
                        .child(label),
                )
            })
    }
}

pub struct RadioOption<T> {
    pub value: T,
    pub label: SharedString,
}

type GroupChangeHandler<T> = Rc<dyn Fn(&T, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct RadioGroup<T: Clone + PartialEq + 'static> {
    id: ElementId,
    options: Vec<RadioOption<T>>,
    selected: T,
    horizontal: bool,
    disabled: bool,
    tokens: ThemeTokens,
    on_change: Option<GroupChangeHandler<T>>,
}

impl<T: Clone + PartialEq + 'static> RadioGroup<T> {
    pub fn new(
        id: impl Into<ElementId>,
        options: Vec<RadioOption<T>>,
        selected: T,
        tokens: &ThemeTokens,
    ) -> Self {
        Self {
            id: id.into(),
            options,
            selected,
            horizontal: false,
            disabled: false,
            tokens: tokens.clone(),
            on_change: None,
        }
    }

    pub fn horizontal(mut self, horizontal: bool) -> Self {
        self.horizontal = horizontal;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn on_change(
        mut self,
        handler: impl Fn(&T, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

impl<T: Clone + PartialEq + 'static> RenderOnce for RadioGroup<T> {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let t = self.tokens.clone();
        let selected = self.selected.clone();
        let on_change = self.on_change.clone();
        let disabled = self.disabled;
        let current_idx = self
            .options
            .iter()
            .position(|o| o.value == selected)
            .unwrap_or(0);
        let values: Vec<T> = self.options.iter().map(|o| o.value.clone()).collect();
        let on_key_change = on_change.clone();

        let container = div()
            .id(self.id.clone())
            .flex()
            .when(self.horizontal, |el| el.flex_row().flex_wrap().gap(px(14.0)))
            .when(!self.horizontal, |el| el.flex_col().gap(px(6.0)));

        container
            .when(!disabled, |el| {
                el.on_key_down(move |ev: &KeyDownEvent, window, cx| {
                    let key_name = match ev.keystroke.key.as_str() {
                        "left" => "ArrowLeft",
                        "right" => "ArrowRight",
                        "up" => "ArrowUp",
                        "down" => "ArrowDown",
                        "enter" => "Enter",
                        other => other,
                    };
                    if let ChoiceKeyAction::Move(delta) = resolve_choice_key(key_name, true) {
                        if !values.is_empty() {
                            let next = cycle_choice_index(current_idx, values.len(), delta);
                            if let Some(ref cb) = on_key_change {
                                cb(&values[next], window, cx);
                            }
                            cx.stop_propagation();
                        }
                    }
                })
            })
            .children(self.options.into_iter().enumerate().map(|(idx, opt)| {
                let is_sel = opt.value == selected;
                let cb = on_change.clone();
                let val = opt.value;
                Radio::new(SharedString::from(format!("{:?}-{idx}", self.id)), is_sel, &t)
                    .label(opt.label)
                    .disabled(disabled)
                    .on_select(move |window, cx| {
                        if let Some(ref f) = cb {
                            f(&val, window, cx);
                        }
                    })
            }))
    }
}
