use std::rc::Rc;

use gpui::prelude::FluentBuilder;
use gpui::{
    div, px, App, ElementId, Hsla, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    Rgba, SharedString, StatefulInteractiveElement, Styled, Window,
};

use crate::ui::theme_gpui::{parse_hex_rgba, with_alpha, ThemeTokens};

pub const CALENDAR_COLOURS: [(&str, &str); 10] = [
    ("Blue", "#5b8def"),
    ("Teal", "#2aa198"),
    ("Green", "#5aa84f"),
    ("Olive", "#8a9a3b"),
    ("Amber", "#e2a03f"),
    ("Orange", "#e07b39"),
    ("Red", "#e2564a"),
    ("Pink", "#e06c9f"),
    ("Purple", "#9a7bd0"),
    ("Slate", "#7b8a9a"),
];

pub fn resolve_calendar_rgba(hex: Option<&str>, tokens: &ThemeTokens) -> Rgba {
    match hex.map(str::trim).filter(|s| !s.is_empty()) {
        Some(h) => parse_hex_rgba(h, tokens.accent),
        None => tokens.accent,
    }
}

#[derive(IntoElement)]
pub struct ColorSwatch {
    color: Rgba,
    size_px: f32,
    selected: bool,
    ring_color: Option<Rgba>,
    square: bool,
}

impl ColorSwatch {
    pub fn from_hex(hex: Option<&str>, tokens: &ThemeTokens) -> Self {
        Self {
            color: resolve_calendar_rgba(hex, tokens),
            size_px: 10.0,
            selected: false,
            ring_color: Some(tokens.text),
            square: false,
        }
    }

    pub fn from_rgba(color: Rgba) -> Self {
        Self {
            color,
            size_px: 10.0,
            selected: false,
            ring_color: None,
            square: false,
        }
    }

    pub fn size_px(mut self, size_px: f32) -> Self {
        self.size_px = size_px;
        self
    }

    pub fn selected(mut self, selected: bool, ring: Rgba) -> Self {
        self.selected = selected;
        self.ring_color = Some(ring);
        self
    }

    pub fn square(mut self, square: bool) -> Self {
        self.square = square;
        self
    }
}

impl RenderOnce for ColorSwatch {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let radius = if self.square {
            px(2.0)
        } else {
            px(self.size_px)
        };
        let border = if self.selected {
            self.ring_color.unwrap_or(self.color)
        } else {
            with_alpha(self.color, 0.0)
        };

        div()
            .flex_none()
            .w(px(self.size_px))
            .h(px(self.size_px))
            .rounded(radius)
            .bg(Hsla::from(self.color))
            .when(self.selected, |el| el.border_2().border_color(Hsla::from(border)))
    }
}

type PickHandler = Rc<dyn Fn(Option<String>, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct ColorPalettePicker {
    id: ElementId,
    selected_override: Option<String>,
    tokens: ThemeTokens,
    on_pick: Option<PickHandler>,
}

impl ColorPalettePicker {
    pub fn new(
        id: impl Into<ElementId>,
        selected_override: Option<String>,
        tokens: &ThemeTokens,
    ) -> Self {
        Self {
            id: id.into(),
            selected_override,
            tokens: tokens.clone(),
            on_pick: None,
        }
    }

    pub fn on_pick(
        mut self,
        handler: impl Fn(Option<String>, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_pick = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for ColorPalettePicker {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let t = &self.tokens;
        let selected = self.selected_override.clone();
        let on_pick = self.on_pick.clone();

        div()
            .id(self.id.clone())
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.0))
            .children(CALENDAR_COLOURS.iter().enumerate().map(|(idx, (_name, hex))| {
                let is_sel = selected
                    .as_deref()
                    .is_some_and(|s| s.eq_ignore_ascii_case(hex));
                let cb = on_pick.clone();
                let hex_str = (*hex).to_string();
                let sw_id = SharedString::from(format!("{:?}-{idx}", self.id));

                div()
                    .id(sw_id)
                    .p(px(2.0))
                    .rounded(px(999.0))
                    .cursor_pointer()
                    .when(is_sel, |el| el.border_1().border_color(Hsla::from(t.text)))
                    .hover(|s| s.bg(Hsla::from(with_alpha(t.text, 0.08))))
                    .on_click(move |_, window, cx| {
                        if let Some(ref f) = cb {
                            f(Some(hex_str.clone()), window, cx);
                        }
                    })
                    .child(ColorSwatch::from_hex(Some(hex), t).size_px(14.0))
            }))
            .when(selected.is_some(), |el| {
                let cb = on_pick.clone();
                el.child(
                    div()
                        .id(SharedString::from(format!("{:?}-reset", self.id)))
                        .px(px(6.0))
                        .py(px(2.0))
                        .rounded(px(4.0))
                        .text_size(px(11.0))
                        .text_color(Hsla::from(t.muted))
                        .cursor_pointer()
                        .hover(|s| s.bg(Hsla::from(with_alpha(t.text, 0.08))).text_color(Hsla::from(t.text)))
                        .on_click(move |_, window, cx| {
                            if let Some(ref f) = cb {
                                f(None, window, cx);
                            }
                        })
                        .child("Reset"),
                )
            })
    }
}
