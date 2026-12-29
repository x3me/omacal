use gpui::{div, px, App, Hsla, IntoElement, ParentElement, RenderOnce, Rgba, Styled, Window};

#[derive(IntoElement)]
pub struct LockGlyph {
    color: Rgba,
    size_px: f32,
}

impl LockGlyph {
    pub fn new(color: Rgba) -> Self {
        Self {
            color,
            size_px: 10.0,
        }
    }

    pub fn size_px(mut self, size_px: f32) -> Self {
        self.size_px = size_px;
        self
    }
}

impl RenderOnce for LockGlyph {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let w = self.size_px;
        let body_h = (w * 0.6).max(4.0);
        let shackle_w = (w * 0.62).max(4.0);
        let shackle_h = (w * 0.42).max(3.0);

        div()
            .flex_none()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .w(px(w))
            .h(px(w))
            .child(
                div()
                    .w(px(shackle_w))
                    .h(px(shackle_h))
                    .rounded_t(px(shackle_w))
                    .border_t_1()
                    .border_l_1()
                    .border_r_1()
                    .border_color(Hsla::from(self.color)),
            )
            .child(
                div()
                    .w(px(w * 0.85))
                    .h(px(body_h))
                    .rounded(px(1.5))
                    .bg(Hsla::from(self.color)),
            )
    }
}
