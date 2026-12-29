use std::rc::Rc;

use gpui::prelude::FluentBuilder;
use gpui::{
    div, px, App, ElementId, FontWeight, Hsla, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window,
};

use crate::ui::logic::views::View;
use crate::ui::theme_gpui::{color_mix_srgb, with_alpha, ThemeTokens};

type PickHandler = Rc<dyn Fn(View, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct ViewSwitcher {
    id: ElementId,
    view: View,
    tokens: ThemeTokens,
    on_pick: Option<PickHandler>,
}

impl ViewSwitcher {
    pub fn new(id: impl Into<ElementId>, view: View, tokens: &ThemeTokens) -> Self {
        Self {
            id: id.into(),
            view,
            tokens: tokens.clone(),
            on_pick: None,
        }
    }

    pub fn on_pick(mut self, handler: impl Fn(View, &mut Window, &mut App) + 'static) -> Self {
        self.on_pick = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for ViewSwitcher {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let t = &self.tokens;
        let current = self.view;
        let on_pick = self.on_pick;
        let len = View::ALL.len();

        div()
            .id(self.id.clone())
            .flex()
            .items_center()
            .gap(px(1.0))
            .children(View::ALL.into_iter().enumerate().map(|(idx, slot)| {
                let active = slot == current;
                let cb = on_pick.clone();
                let is_first = idx == 0;
                let is_last = idx + 1 == len;

                let bg = if active {
                    t.accent_fill
                } else {
                    with_alpha(t.text, 0.06)
                };
                let hover_bg = if active {
                    color_mix_srgb(t.accent_fill, t.text, 88.0)
                } else {
                    with_alpha(t.text, 0.12)
                };
                let fg = if active { t.on_accent } else { t.muted };
                let weight = if active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                };

                div()
                    .id(SharedString::from(format!("{:?}-{idx}", self.id)))
                    .px(t.scale.px(10.0))
                    .py(t.scale.px(4.0))
                    .bg(Hsla::from(bg))
                    .text_size(t.scale.px(12.0))
                    .font_weight(weight)
                    .text_color(Hsla::from(fg))
                    .whitespace_nowrap()
                    .cursor_pointer()
                    .when(is_first, |el| el.rounded_l(px(6.0)))
                    .when(is_last, |el| el.rounded_r(px(6.0)))
                    .hover(move |s| {
                        s.bg(Hsla::from(hover_bg)).text_color(Hsla::from(if active {
                            t.on_accent
                        } else {
                            t.text
                        }))
                    })
                    .on_click(move |_, window, cx| {
                        if let Some(ref f) = cb {
                            f(slot, window, cx);
                        }
                    })
                    .child(slot.label())
            }))
    }
}
