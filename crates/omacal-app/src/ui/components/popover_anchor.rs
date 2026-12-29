use std::rc::Rc;

use gpui::{
    anchored, deferred, div, px, Anchor, AnyElement, App, Bounds, ClickEvent, Corners, ElementId,
    Hsla, InteractiveElement, IntoElement, ParentElement, Pixels, Point, RenderOnce, SharedString,
    StatefulInteractiveElement, Styled, Window,
};

use crate::ui::logic::drag::{place_dropdown, place_popover, Rect, Size};
use crate::ui::theme_gpui::{with_alpha, ThemeTokens};

pub fn bounds_to_rect(b: Bounds<Pixels>) -> Rect {
    Rect {
        top: f32::from(b.origin.y) as f64,
        left: f32::from(b.origin.x) as f64,
        width: f32::from(b.size.width) as f64,
        height: f32::from(b.size.height) as f64,
    }
}

pub fn viewport_size(window: &Window) -> Size {
    let s = window.viewport_size();
    Size {
        width: f32::from(s.width) as f64,
        height: f32::from(s.height) as f64,
    }
}

pub fn clamped_popover_origin(anchor: Rect, popup: Size, window: &Window, gap: f64) -> Point<Pixels> {
    let pt = place_popover(anchor, popup, viewport_size(window), gap);
    gpui::point(px(pt.left as f32), px(pt.top as f32))
}

pub fn clamped_dropdown_origin(
    field: Rect,
    popup: Size,
    window: &Window,
    gap: f64,
    margin: f64,
) -> Point<Pixels> {
    let pt = place_dropdown(field, popup, viewport_size(window), gap, margin);
    gpui::point(px(pt.left as f32), px(pt.top as f32))
}

type DismissHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// Renders a floating overlay surface anchored at a window coordinate with an
/// invisible click-away scrim underneath so outside clicks dismiss cleanly.
#[derive(IntoElement)]
pub struct PopoverAnchor {
    id: ElementId,
    position: Option<Point<Pixels>>,
    anchor_corner: Anchor,
    offset: Point<Pixels>,
    priority: usize,
    tokens: ThemeTokens,
    content: Option<AnyElement>,
    on_dismiss: Option<DismissHandler>,
}

impl PopoverAnchor {
    pub fn new(id: impl Into<ElementId>, tokens: &ThemeTokens) -> Self {
        Self {
            id: id.into(),
            position: None,
            anchor_corner: Anchor::TopLeft,
            offset: gpui::point(px(0.0), px(4.0)),
            priority: 1,
            tokens: tokens.clone(),
            content: None,
            on_dismiss: None,
        }
    }

    pub fn position(mut self, pos: Point<Pixels>) -> Self {
        self.position = Some(pos);
        self
    }

    pub fn anchor(mut self, corner: Anchor) -> Self {
        self.anchor_corner = corner;
        self
    }

    pub fn offset(mut self, offset: Point<Pixels>) -> Self {
        self.offset = offset;
        self
    }

    pub fn priority(mut self, priority: usize) -> Self {
        self.priority = priority;
        self
    }

    pub fn child(mut self, el: impl IntoElement) -> Self {
        self.content = Some(el.into_any_element());
        self
    }

    pub fn on_dismiss(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_dismiss = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for PopoverAnchor {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let t = &self.tokens;
        let on_dismiss = self.on_dismiss;
        let id = self.id;
        let content = self.content;

        let mut card = div()
            .id(SharedString::from(format!("{:?}-card", id)))
            .bg(Hsla::from(t.surface))
            .border_1()
            .border_color(Hsla::from(t.hairline))
            .rounded(px(8.0))
            .shadow(vec![gpui::BoxShadow {
                color: Hsla::from(with_alpha(
                    gpui::Rgba {
                        r: 0.0,
                        g: 0.0,
                        b: 0.0,
                        a: 1.0,
                    },
                    0.38,
                )),
                offset: gpui::point(px(0.0), px(8.0)),
                blur_radius: px(24.0),
                spread_radius: px(0.0),
                inset: false,
            }])
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            });

        if let Some(el) = content {
            card = card.child(el);
        }

        let mut anchored_el = anchored()
            .anchor(self.anchor_corner)
            .offset(self.offset)
            .snap_to_window_with_margin(gpui::Edges::all(px(8.0)));
        if let Some(pos) = self.position {
            anchored_el = anchored_el.position(pos);
        }
        anchored_el = anchored_el.child(card);

        let scrim = div()
            .id(SharedString::from(format!("{:?}-scrim", id)))
            .absolute()
            .inset_0()
            .on_click(move |ev, window, cx| {
                if let Some(ref cb) = on_dismiss {
                    cb(ev, window, cx);
                }
                cx.stop_propagation();
            });

        let layer = div()
            .absolute()
            .inset_0()
            .child(scrim)
            .child(anchored_el);

        deferred(layer).with_priority(self.priority)
    }
}

pub fn surface_card_radii() -> Corners<Pixels> {
    Corners::all(px(8.0))
}
