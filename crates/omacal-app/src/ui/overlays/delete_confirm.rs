use gpui::prelude::FluentBuilder;
use gpui::{
    div, px, App, Context, Entity, FocusHandle, Focusable, FontWeight, Hsla, InteractiveElement,
    IntoElement, MouseButton, ParentElement, Render, SharedString, StatefulInteractiveElement,
    Styled, Subscription, Window,
};

use crate::ui::components::{Button, ButtonSize, ButtonVariant, Radio};
use crate::ui::logic::eventform::Scope;
use crate::ui::logic::format::can_hide_event;
use crate::ui::state::{CalendarStore, OverlayLayer};
use crate::ui::theme_gpui::with_alpha;

pub struct DeleteConfirmView {
    store: Entity<CalendarStore>,
    focus_handle: FocusHandle,
    scope: Scope,
    _sub: Subscription,
}

impl DeleteConfirmView {
    pub fn new(store: Entity<CalendarStore>, cx: &mut Context<Self>) -> Self {
        let sub = cx.observe(&store, |_, _, cx| cx.notify());
        Self {
            store,
            focus_handle: cx.focus_handle(),
            scope: Scope::This,
            _sub: sub,
        }
    }

    fn confirm(&self, cx: &mut Context<Self>) {
        let scope = self.scope;
        self.store.update(cx, |s, cx| {
            let Some(pending) = s.overlays.iter().rev().find_map(|o| match o {
                OverlayLayer::DeleteConfirm(d) => Some(d.clone()),
                _ => None,
            }) else {
                return;
            };
            s.overlays.retain(|o| {
                !matches!(
                    o,
                    OverlayLayer::DeleteConfirm(_) | OverlayLayer::EventPopover(_)
                )
            });
            s.commit_delete_event(
                pending.occurrence.detail.id,
                pending.occurrence.start_ms,
                scope,
                pending.occurrence.detail.calendar_id,
                cx,
            );
            cx.notify();
        });
    }

    fn hide_instead(&self, cx: &mut Context<Self>) {
        self.store.update(cx, |s, cx| {
            let Some(pending) = s.overlays.iter().rev().find_map(|o| match o {
                OverlayLayer::DeleteConfirm(d) => Some(d.clone()),
                _ => None,
            }) else {
                return;
            };
            let id = pending.occurrence.detail.id;
            s.overlays.retain(|o| {
                !matches!(
                    o,
                    OverlayLayer::DeleteConfirm(_) | OverlayLayer::EventPopover(_)
                )
            });
            s.hide_event(id, cx);
            cx.notify();
        });
    }

    fn cancel(&self, cx: &mut Context<Self>) {
        self.store.update(cx, |s, cx| {
            s.overlays
                .retain(|o| !matches!(o, OverlayLayer::DeleteConfirm(_)));
            cx.notify();
        });
    }
}

impl Focusable for DeleteConfirmView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for DeleteConfirmView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (t, pending_opt) = {
            let s = self.store.read(cx);
            let p = s.overlays.iter().rev().find_map(|o| match o {
                OverlayLayer::DeleteConfirm(d) => Some(d.clone()),
                _ => None,
            });
            (s.tokens.clone(), p)
        };

        let Some(pending) = pending_opt else {
            return div().into_any_element();
        };

        let detail = &pending.occurrence.detail;
        let title = detail.title.as_deref().unwrap_or("(no title)");
        let guests = detail.attendees.iter().filter(|a| !a.is_self).count();
        let own_copy = detail.mails_guests && !detail.is_organizer;
        let organizer = detail
            .organizer_email
            .as_deref()
            .unwrap_or("the organizer");
        let hide_offered = can_hide_event(
            detail.is_organizer,
            detail.attendees.iter().any(|a| a.is_self),
        );

        let mut scope_options = vec![(
            Scope::This,
            "This event",
            "removes this one occurrence. The rest of the series stays.",
        )];
        if !own_copy {
            scope_options.push((
                Scope::Following,
                "This and following",
                "deletes nothing. It shortens the series to end just before this occurrence.",
            ));
        }
        scope_options.push((
            Scope::All,
            "All events",
            "removes the whole series, including the occurrences that have already happened.",
        ));

        let guest_notice = if !detail.mails_guests {
            (guests > 0).then(|| {
                "OmaCal emails nobody about this; a server that handles scheduling may.".to_string()
            })
        } else if own_copy {
            Some(format!(
                "You are a guest on this event, so removing it declines it: Google tells {organizer}, and {organizer} and the other guests keep it. OmaCal then hides it, unless \"Show meetings I've declined\" is on in Settings → Appearance."
            ))
        } else if guests > 0 {
            let prefix = if detail.is_recurring {
                "Whichever you choose, "
            } else {
                ""
            };
            let verb_guests = if guests == 1 {
                "guest is"
            } else {
                "guests are"
            };
            Some(format!("{prefix}{guests} {verb_guests} told by email."))
        } else {
            None
        };

        let hide_notice = hide_offered.then(|| {
            let occ = if detail.is_recurring {
                ", every occurrence,"
            } else {
                ""
            };
            format!(
                "Or hide it instead: OmaCal stops showing it{occ} and nobody is told. Settings → Appearance can show it again."
            )
        });

        div()
            .id("delete-confirm-backdrop")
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
                    .id("delete-confirm-dialog")
                    .debug_selector(|| "delete-confirm-dialog".into())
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
                    .gap(px(8.0))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .text_size(t.scale.px(14.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(Hsla::from(t.text))
                            .child(SharedString::from(format!("Delete “{title}”?"))),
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
                                        .id(("del-scope-row", si))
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
                                            Radio::new(("del-scope", si), selected, &t).on_select(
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
                    .when_some(guest_notice, |el, msg| {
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
                    .when_some(hide_notice, |el, msg| {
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
                            .text_size(px(10.5))
                            .text_color(Hsla::from(t.muted))
                            .child("This cannot be undone."),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .justify_end()
                            .gap(px(6.0))
                            .mt(px(2.0))
                            .child(
                                Button::new("delete-confirm-cancel", &t)
                                    .label("Cancel")
                                    .size(ButtonSize::Sm)
                                    .variant(ButtonVariant::Ghost)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.cancel(cx);
                                    })),
                            )
                            .when(hide_offered, |el| {
                                el.child(
                                    Button::new("delete-confirm-hide", &t)
                                        .label("Hide instead")
                                        .size(ButtonSize::Sm)
                                        .variant(ButtonVariant::Ghost)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.hide_instead(cx);
                                        })),
                                )
                            })
                            .child(
                                Button::new("delete-confirm-go", &t)
                                    .label(if own_copy {
                                        "Remove from my calendar"
                                    } else {
                                        "Delete"
                                    })
                                    .size(ButtonSize::Sm)
                                    .variant(ButtonVariant::Primary)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.confirm(cx);
                                    })),
                            ),
                    ),
            )
            .into_any_element()
    }
}
