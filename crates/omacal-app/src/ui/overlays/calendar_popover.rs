use gpui::{
    div, px, App, AppContext, Context, Entity, FocusHandle, Focusable, FontWeight, Hsla,
    InteractiveElement, IntoElement, MouseButton, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled, Subscription, Window,
};

use crate::ui::components::{Button, ButtonSize, ButtonVariant};
use crate::ui::state::{CalendarStore, OverlayLayer};
use crate::ui::theme_gpui::with_alpha;

use super::calendar_groups::CalendarGroupsPanelView;

pub struct CalendarPopoverView {
    store: Entity<CalendarStore>,
    focus_handle: FocusHandle,
    panel: Entity<CalendarGroupsPanelView>,
    title: SharedString,
    _sub: Subscription,
}

impl CalendarPopoverView {
    pub fn new(
        store: Entity<CalendarStore>,
        title: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) -> Self {
        let panel = cx.new(|cx| CalendarGroupsPanelView::new(store.clone(), true, cx));
        Self {
            store: store.clone(),
            focus_handle: cx.focus_handle(),
            panel,
            title: title.into(),
            _sub: cx.observe(&store, |_, _, cx| cx.notify()),
        }
    }

    fn close(&self, cx: &mut Context<Self>) {
        self.store.update(cx, |s, cx| {
            s.overlays.retain(|o| {
                !matches!(
                    o,
                    OverlayLayer::CalendarPopover | OverlayLayer::CalendarGroupSwitcher
                )
            });
            cx.notify();
        });
    }
}

impl Focusable for CalendarPopoverView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for CalendarPopoverView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.store.read(cx).tokens.clone();

        let dialog = div()
            .id("calendar-popover-dialog")
            .debug_selector(|| "calendar-popover-dialog".into())
            .track_focus(&self.focus_handle)
            .w(px(360.0))
            .max_h(px(540.0))
            .overflow_y_scroll()
            .p(px(12.0))
            .rounded(px(10.0))
            .bg(Hsla::from(t.surface))
            .border_1()
            .border_color(Hsla::from(t.hairline))
            .shadow(vec![gpui::BoxShadow {
                color: Hsla::from(with_alpha(
                    gpui::Rgba {
                        r: 0.0,
                        g: 0.0,
                        b: 0.0,
                        a: 1.0,
                    },
                    0.45,
                )),
                offset: gpui::point(px(0.0), px(8.0)),
                blur_radius: px(28.0),
                spread_radius: px(0.0),
                inset: false,
            }])
            .flex()
            .flex_col()
            .gap(px(8.0))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(t.scale.px(13.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(Hsla::from(t.text))
                            .child(self.title.clone()),
                    )
                    .child(
                        Button::new("cal-pop-close", &t)
                            .label("×")
                            .size(ButtonSize::Xs)
                            .variant(ButtonVariant::Ghost)
                            .on_click(cx.listener(|this, _, _, cx| this.close(cx))),
                    ),
            )
            .child(self.panel.clone());

        div()
            .id("calendar-popover-backdrop")
            .absolute()
            .inset_0()
            .pt(px(54.0))
            .pr(px(24.0))
            .flex()
            .justify_end()
            .items_start()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.close(cx);
                    cx.stop_propagation();
                }),
            )
            .child(dialog)
            .into_any_element()
    }
}
