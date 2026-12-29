use std::collections::HashSet;

use gpui::prelude::FluentBuilder;
use gpui::{
    deferred, div, px, App, Entity, FontWeight, Hsla, InteractiveElement, IntoElement, MouseButton,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, Window,
};

use crate::ui::components::{Button, ButtonSize, ButtonVariant};
use crate::ui::state::{CalendarStore, FormRequest, OverlayLayer, ToastAction};
use crate::ui::theme_gpui::{with_alpha, ThemeTokens};

#[derive(Default)]
pub struct ToastUiState {
    pub hovered_ids: HashSet<u64>,
    pub scheduled_ids: HashSet<u64>,
}

pub fn schedule_toast_timers(
    store: &Entity<CalendarStore>,
    ui: &mut ToastUiState,
    cx: &mut App,
) {
    let items = store.read(cx).toast_queue.clone();
    let active_ids: HashSet<u64> = items.iter().map(|t| t.id).collect();
    ui.scheduled_ids.retain(|id| active_ids.contains(id));
    ui.hovered_ids.retain(|id| active_ids.contains(id));

    for item in items {
        if ui.scheduled_ids.contains(&item.id) || ui.hovered_ids.contains(&item.id) {
            continue;
        }
        ui.scheduled_ids.insert(item.id);
        let id = item.id;
        let delay = if item.action.is_some() {
            std::time::Duration::from_millis(8000)
        } else {
            std::time::Duration::from_millis(4000)
        };
        let weak = store.downgrade();
        let bg_exec = cx.background_executor().clone();
        cx.spawn(async move |cx| {
            bg_exec.timer(delay).await;
            let _ = weak.update(cx, |s, cx| {
                s.dismiss_toast(id);
                cx.notify();
            });
        })
        .detach();
    }
}

pub fn render_toasts(
    store: &Entity<CalendarStore>,
    tokens: &ThemeTokens,
    on_hover_change: impl Fn(u64, bool, &mut App) + Clone + 'static,
    _window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let items = store.read(cx).toast_queue.clone();
    if items.is_empty() {
        return div().into_any_element();
    }

    let t = tokens.clone();
    let stack = div()
        .id("toast-stack")
        .absolute()
        .right(px(16.0))
        .bottom(px(16.0))
        .max_w(px(380.0))
        .flex()
        .flex_col()
        .gap(px(8.0))
        .children(items.into_iter().map(|item| {
            let id = item.id;
            let s_dismiss = store.clone();
            let s_action = store.clone();
            let hover_cb = on_hover_change.clone();

            let action_label = item.action.as_ref().map(|a| match a {
                ToastAction::ReopenDraft => "Reopen",
                ToastAction::OpenUrl(_) => "Open",
            });
            let action_kind = item.action.clone();

            div()
                .id(("toast-item", id))
                .flex()
                .items_center()
                .gap(px(8.0))
                .px(px(12.0))
                .py(px(9.0))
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
                        0.42,
                    )),
                    offset: gpui::point(px(0.0), px(8.0)),
                    blur_radius: px(24.0),
                    spread_radius: px(0.0),
                    inset: false,
                }])
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_hover(move |hovered, _window, cx| {
                    hover_cb(id, *hovered, cx);
                })
                .child(
                    div()
                        .flex_none()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(Hsla::from(t.accent))
                        .child("✓"),
                )
                .child(
                    div()
                        .flex_1()
                        .text_size(t.scale.px(12.5))
                        .text_color(Hsla::from(t.text))
                        .child(SharedString::from(item.text)),
                )
                .when_some(action_label, |el, lbl| {
                    let act = action_kind.clone();
                    el.child(
                        Button::new(("toast-action", id), &t)
                            .label(lbl)
                            .variant(ButtonVariant::Outline)
                            .size(ButtonSize::Xs)
                            .on_click(move |_, _window, cx| {
                                s_action.update(cx, |s, cx| {
                                    s.dismiss_toast(id);
                                    if let Some(ref kind) = act {
                                        match kind {
                                            ToastAction::ReopenDraft => {
                                                if let Some(draft) = s.reopen_draft.take() {
                                                    let initial = draft.clone();
                                                    s.push_overlay(OverlayLayer::EventForm(
                                                        FormRequest {
                                                            value: draft,
                                                            initial,
                                                            editing: None,
                                                        },
                                                    ));
                                                }
                                            }
                                            ToastAction::OpenUrl(url) => {
                                                s.open_link(url.clone());
                                            }
                                        }
                                    }
                                    cx.notify();
                                });
                            }),
                    )
                })
                .child(
                    Button::new(("toast-dismiss", id), &t)
                        .label("×")
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::Xs)
                        .on_click(move |_, _window, cx| {
                            s_dismiss.update(cx, |s, cx| {
                                s.dismiss_toast(id);
                                cx.notify();
                            });
                        }),
                )
        }));

    deferred(stack).with_priority(10).into_any_element()
}
