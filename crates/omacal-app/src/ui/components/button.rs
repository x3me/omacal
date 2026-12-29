use std::rc::Rc;

use gpui::prelude::FluentBuilder;
use gpui::{
    div, px, AnyElement, App, ClickEvent, ElementId, FontWeight, Hsla, InteractiveElement,
    IntoElement, ParentElement, RenderOnce, SharedString, StatefulInteractiveElement, Styled,
    Window,
};

use crate::ui::theme_gpui::{color_mix_srgb, with_alpha, ThemeTokens};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ButtonVariant {
    #[default]
    Secondary,
    Primary,
    Ghost,
    Outline,
    Danger,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ButtonSize {
    Xs,
    #[default]
    Sm,
    Md,
}

type ClickHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct Button {
    id: ElementId,
    label: Option<SharedString>,
    leading: Option<AnyElement>,
    variant: ButtonVariant,
    size: ButtonSize,
    active: bool,
    disabled: bool,
    full_width: bool,
    tokens: ThemeTokens,
    on_click: Option<ClickHandler>,
}

impl Button {
    pub fn new(id: impl Into<ElementId>, tokens: &ThemeTokens) -> Self {
        Self {
            id: id.into(),
            label: None,
            leading: None,
            variant: ButtonVariant::Secondary,
            size: ButtonSize::Sm,
            active: false,
            disabled: false,
            full_width: false,
            tokens: tokens.clone(),
            on_click: None,
        }
    }

    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn leading(mut self, el: impl IntoElement) -> Self {
        self.leading = Some(el.into_any_element());
        self
    }

    pub fn variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    pub fn size(mut self, size: ButtonSize) -> Self {
        self.size = size;
        self
    }

    pub fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn full_width(mut self, full_width: bool) -> Self {
        self.full_width = full_width;
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Button {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let t = &self.tokens;
        let subtle_bg = with_alpha(t.text, 0.06);
        let subtle_hover = with_alpha(t.text, 0.12);

        let (bg, hover_bg, fg, border_color, weight) = if self.active {
            (
                t.accent_fill,
                color_mix_srgb(t.accent_fill, t.text, 88.0),
                t.on_accent,
                with_alpha(t.accent_fill, 0.0),
                FontWeight::SEMIBOLD,
            )
        } else {
            match self.variant {
                ButtonVariant::Primary => (
                    t.accent_fill,
                    color_mix_srgb(t.accent_fill, t.text, 88.0),
                    t.on_accent,
                    with_alpha(t.accent_fill, 0.0),
                    FontWeight::SEMIBOLD,
                ),
                ButtonVariant::Secondary => (
                    subtle_bg,
                    subtle_hover,
                    t.muted,
                    with_alpha(t.hairline, 0.0),
                    FontWeight::NORMAL,
                ),
                ButtonVariant::Ghost => (
                    with_alpha(t.bg, 0.0),
                    subtle_bg,
                    t.muted,
                    with_alpha(t.hairline, 0.0),
                    FontWeight::NORMAL,
                ),
                ButtonVariant::Outline => (
                    with_alpha(t.bg, 0.0),
                    subtle_bg,
                    t.text,
                    with_alpha(t.text, 0.14),
                    FontWeight::NORMAL,
                ),
                ButtonVariant::Danger => (
                    with_alpha(t.error, 0.14),
                    with_alpha(t.error, 0.24),
                    t.error,
                    with_alpha(t.error, 0.35),
                    FontWeight::SEMIBOLD,
                ),
            }
        };

        let (px_h, py_v, font_px) = match self.size {
            ButtonSize::Xs => (6.0, 2.0, 11.0),
            ButtonSize::Sm => (10.0, 4.0, 12.0),
            ButtonSize::Md => (12.0, 6.0, 12.5),
        };

        let on_click = self.on_click;
        let disabled = self.disabled;

        div()
            .id(self.id)
            .flex()
            .items_center()
            .justify_center()
            .gap(px(5.0))
            .px(t.scale.px(px_h))
            .py(t.scale.px(py_v))
            .rounded(px(6.0))
            .bg(Hsla::from(bg))
            .border_1()
            .border_color(Hsla::from(border_color))
            .text_color(Hsla::from(fg))
            .text_size(t.scale.px(font_px))
            .font_weight(weight)
            .whitespace_nowrap()
            .when(self.full_width, |el| el.w_full().justify_start())
            .when(disabled, |el| el.opacity(0.5))
            .when(!disabled, |el| {
                el.cursor_pointer()
                    .hover(|s| s.bg(Hsla::from(hover_bg)).text_color(Hsla::from(if self.active || matches!(self.variant, ButtonVariant::Primary | ButtonVariant::Danger) { fg } else { t.text })))
                    .when_some(on_click, |el, cb| {
                        el.on_click(move |ev, window, cx| cb(ev, window, cx))
                    })
            })
            .when_some(self.leading, |el, icon| el.child(icon))
            .when_some(self.label, |el, text| el.child(text))
    }
}
