use gpui::{div, px, App, FontWeight, Hsla, IntoElement, ParentElement, RenderOnce, Styled, Window};

use crate::ui::logic::taskdates::{priority_label, PriorityLevel};
use crate::ui::theme_gpui::ThemeTokens;

#[derive(IntoElement)]
pub struct PriorityMarks {
    priority: i64,
    tokens: ThemeTokens,
    badge: bool,
}

impl PriorityMarks {
    pub fn new(priority: i64, tokens: &ThemeTokens) -> Self {
        Self {
            priority,
            tokens: tokens.clone(),
            badge: false,
        }
    }

    pub fn badge(mut self, badge: bool) -> Self {
        self.badge = badge;
        self
    }
}

impl RenderOnce for PriorityMarks {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let Some(level) = priority_label(self.priority) else {
            return div();
        };

        let t = &self.tokens;
        let (fg, bg) = match level {
            PriorityLevel::High => (
                if self.badge { t.prio_high_ink } else { t.prio_high },
                Some(t.prio_high),
            ),
            PriorityLevel::Medium => (t.prio_medium, None),
            PriorityLevel::Low => (t.prio_low, None),
        };

        let mut el = div()
            .flex_none()
            .text_size(px(10.5))
            .font_weight(FontWeight::BOLD)
            .text_color(Hsla::from(fg));

        if self.badge {
            if let Some(bg_col) = bg {
                el = el
                    .px(px(4.0))
                    .py(px(1.0))
                    .rounded(px(3.0))
                    .bg(Hsla::from(bg_col));
            }
        }

        el.child(level.marks())
    }
}
