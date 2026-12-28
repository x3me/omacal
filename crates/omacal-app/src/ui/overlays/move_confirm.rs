use gpui::prelude::FluentBuilder;
use gpui::{
    div, px, App, Context, Entity, FocusHandle, Focusable, FontWeight, Hsla, InteractiveElement,
    IntoElement, MouseButton, ParentElement, Render, SharedString, StatefulInteractiveElement,
    Styled, Subscription, Window,
};

use crate::ui::components::{Button, ButtonSize, ButtonVariant, Radio};
use crate::ui::logic::eventform::{edit_reach, EditReach, Scope, SendUpdates};
use crate::ui::state::{CalendarStore, OverlayLayer};
use crate::ui::theme_gpui::with_alpha;

pub struct MoveConfirmView {
    store: Entity<CalendarStore>,
    focus_handle: FocusHandle,
    scope: Scope,
    _sub: Subscription,
}

impl MoveConfirmView {
    pub fn new(store: Entity<CalendarStore>, cx: &mut Context<Self>) -> Self {
        let sub = cx.observe(&store, |_, _, cx| cx.notify());
        Self {
            store,
            focus_handle: cx.focus_handle(),
            scope: Scope::This,
            _sub: sub,
        }
    }

    fn confirm(&self, notify: SendUpdates, cx: &mut Context<Self>) {
        let scope = self.scope;
        self.store.update(cx, |s, cx| {
            let Some(pending) = s.overlays.iter().rev().find_map(|o| match o {
                OverlayLayer::MoveConfirm(m) => Some(m.clone()),
                _ => None,
            }) else {
                return;
            };
            s.overlays
                .retain(|o| !matches!(o, OverlayLayer::MoveConfirm(_)));
            s.commit_move_event(
                &pending.occurrence.detail,
                pending.occurrence.start_ms,
                pending.occurrence.end_ms,
                pending.start_ms,
                pending.end_ms,
                scope,
                notify,
                cx,
            );
            cx.notify();
        });
    }

    fn cancel(&self, cx: &mut Context<Self>) {
        self.store.update(cx, |s, cx| {
            s.overlays
                .retain(|o| !matches!(o, OverlayLayer::MoveConfirm(_)));
            cx.notify();
        });
    }
}

impl Focusable for MoveConfirmView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for MoveConfirmView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (t, pending_opt) = {
            let s = self.store.read(cx);
            let p = s.overlays.iter().rev().find_map(|o| match o {
                OverlayLayer::MoveConfirm(m) => Some(m.clone()),
                _ => None,
            });
            (s.tokens.clone(), p)
        };

        let Some(pending) = pending_opt else {
            return div().into_any_element();
        };

        let detail = &pending.occurrence.detail;
        let title = detail.title.as_deref().unwrap_or("(no title)");
        let guests = if detail.mails_guests {
            detail.attendees.iter().filter(|a| !a.is_self).count()
        } else {
            0
        };
        let reach = edit_reach(detail.is_organizer, detail.guests_can_modify);
        let own_copy = detail.mails_guests && reach == EditReach::OwnCopy;
        let organizer = detail
            .organizer_email
            .as_deref()
            .unwrap_or("the organizer");

        let scope_options = [
            (
                Scope::This,
                "This event",
                "moves this one occurrence. The rest of the series stays.",
            ),
            (
                Scope::Following,
                "This and following",
                "ends the series before this occurrence and starts a new one at the new time.",
            ),
            (
                Scope::All,
                "All events",
                "shifts every occurrence by the same amount, earlier ones included. It does not move them all onto this day.",
            ),
        ];

        let notice = if own_copy {
            Some(format!(
                "You are a guest on this event. Moving it changes only your copy — {organizer} and the other guests keep the original time, and nobody is told."
            ))
        } else if guests > 0 {
            let prefix = if reach == EditReach::Shared {
                "The organizer lets guests change this event, so the move reaches everyone. "
            } else {
                ""
            };
            let noun = if guests == 1 { "guest" } else { "guests" };
            Some(format!(
                "{prefix}{guests} {noun} can be told by email, or not — the two buttons below are the choice."
            ))
        } else {
            None
        };

        div()
            .id("move-confirm-backdrop")
            .absolute()
            .inset_0()
            .bg(Hsla::from(with_alpha(
                gpui::Rgba {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: 1.0,
                },
                0.22,
            )))
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.cancel(cx);
                    cx.stop_propagation();
                }),
            )
            .child(
                div()
                    .id("move-confirm-dialog")
                    .debug_selector(|| "move-confirm-dialog".into())
                    .track_focus(&self.focus_handle)
                    .w(px(340.0))
                    .max_w(px(420.0))
                    .p(px(14.0))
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
                    .gap(px(10.0))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .text_size(t.scale.px(14.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(Hsla::from(t.text))
                            .child(SharedString::from(format!("Move “{title}”?"))),
                    )
                    .when(detail.is_recurring, |el| {
                        el.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(6.0))
                                .children(scope_options.into_iter().enumerate().map(|(si, (val, bold, desc))| {
                                    let selected = self.scope == val;
                                    let weak_row = cx.weak_entity();
                                    let weak_rad = cx.weak_entity();
                                    div()
                                        .id(("move-scope-row", si))
                                        .flex()
                                        .items_start()
                                        .gap(px(6.0))
                                        .cursor_pointer()
                                        .on_click(move |_, _, cx| {
                                            let _ = weak_row.update(cx, |this, cx| {
                                                this.scope = val;
                                                cx.notify();
                                            });
                                        })
                                        .child(
                                            Radio::new(("move-scope", si), selected, &t).on_select(
                                                move |_, cx| {
                                                    let _ = weak_rad.update(cx, |this, cx| {
                                                        this.scope = val;
                                                        cx.notify();
                                                    });
                                                },
                                            ),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .text_size(px(11.0))
                                                .text_color(Hsla::from(t.muted))
                                                .child(SharedString::from(format!("{bold} — {desc}"))),
                                        )
                                })),
                        )
                    })
                    .when_some(notice, |el, msg| {
                        el.child(
                            div()
                                .px(px(8.0))
                                .py(px(6.0))
                                .rounded(px(5.0))
                                .bg(Hsla::from(with_alpha(t.text, 0.06)))
                                .text_size(px(11.0))
                                .text_color(Hsla::from(t.text))
                                .child(SharedString::from(msg)),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .justify_end()
                            .gap(px(6.0))
                            .child(
                                Button::new("move-confirm-cancel", &t)
                                    .label("Cancel")
                                    .size(ButtonSize::Sm)
                                    .variant(ButtonVariant::Ghost)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.cancel(cx);
                                    })),
                            )
                            .when(own_copy, |el| {
                                el.child(
                                    Button::new("move-confirm-own-copy", &t)
                                        .label("Move my copy")
                                        .size(ButtonSize::Sm)
                                        .variant(ButtonVariant::Primary)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.confirm(SendUpdates::None, cx);
                                        })),
                                )
                            })
                            .when(!own_copy && guests > 0, |el| {
                                el.child(
                                    Button::new("move-confirm-no-notify", &t)
                                        .label("Move without notifying")
                                        .size(ButtonSize::Sm)
                                        .variant(ButtonVariant::Outline)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.confirm(SendUpdates::None, cx);
                                        })),
                                )
                                .child(
                                    Button::new("move-confirm-notify", &t)
                                        .label("Move and notify guests")
                                        .size(ButtonSize::Sm)
                                        .variant(ButtonVariant::Primary)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.confirm(SendUpdates::All, cx);
                                        })),
                                )
                            })
                            .when(!own_copy && guests == 0, |el| {
                                el.child(
                                    Button::new("move-confirm-go", &t)
                                        .label("Move")
                                        .size(ButtonSize::Sm)
                                        .variant(ButtonVariant::Primary)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.confirm(SendUpdates::None, cx);
                                        })),
                                )
                            }),
                    ),
            )
            .into_any_element()
    }
}
