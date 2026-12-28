use std::rc::Rc;

use gpui::prelude::FluentBuilder;
use gpui::{
    div, px, App, ElementId, FontWeight, Hsla, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window,
};

use crate::ui::theme_gpui::{with_alpha, ThemeTokens};

type ToggleHandler = Rc<dyn Fn(bool, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct Checkbox {
    id: ElementId,
    checked: bool,
    disabled: bool,
    label: Option<SharedString>,
    tokens: ThemeTokens,
    on_toggle: Option<ToggleHandler>,
}

impl Checkbox {
    pub fn new(id: impl Into<ElementId>, checked: bool, tokens: &ThemeTokens) -> Self {
        Self {
            id: id.into(),
            checked,
            disabled: false,
            label: None,
            tokens: tokens.clone(),
            on_toggle: None,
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

    pub fn on_toggle(
        mut self,
        handler: impl Fn(bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_toggle = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Checkbox {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let t = &self.tokens;
        let checked = self.checked;
        let disabled = self.disabled;
        let on_toggle = self.on_toggle;

        let box_bg = if checked {
            t.accent_fill
        } else {
            with_alpha(t.text, 0.05)
        };
        let box_border = if checked {
            t.accent_fill
        } else {
            with_alpha(t.text, 0.25)
        };

        div()
            .id(self.id)
            .flex()
            .items_center()
            .gap(px(8.0))
            .when(disabled, |el| el.opacity(0.5))
            .when(!disabled, |el| {
                el.cursor_pointer().when_some(on_toggle, |el, cb| {
                    el.on_click(move |_, window, cx| cb(!checked, window, cx))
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
                    .rounded(px(4.0))
                    .bg(Hsla::from(box_bg))
                    .border_1()
                    .border_color(Hsla::from(box_border))
                    .text_color(Hsla::from(t.on_accent))
                    .text_size(px(10.5))
                    .font_weight(FontWeight::BOLD)
                    .when(checked, |el| el.child("✓")),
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
