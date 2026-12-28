use gpui::prelude::FluentBuilder;
use gpui::{
    div, px, App, Context, Entity, FocusHandle, Focusable, FontWeight, Hsla, InteractiveElement,
    IntoElement, MouseButton, ParentElement, Render, SharedString, Styled, Subscription, Window,
};

use crate::ui::components::{Button, ButtonSize, ButtonVariant};
use crate::ui::logic::eventform::{
    edit_reach, mailable_guests, only_show_as_changed_in, preview_span_in, to_event_input_in,
    EditReach, EventFormResult, Scope, SendUpdates,
};
use crate::ui::state::{CalendarStore, OverlayLayer, PendingSaveConfirm};
use crate::ui::theme_gpui::with_alpha;

pub struct SaveConfirmView {
    store: Entity<CalendarStore>,
    focus_handle: FocusHandle,
    _sub: Subscription,
}

impl SaveConfirmView {
    pub fn new(store: Entity<CalendarStore>, cx: &mut Context<Self>) -> Self {
        let sub = cx.observe(&store, |_, _, cx| cx.notify());
        Self {
            store,
            focus_handle: cx.focus_handle(),
            _sub: sub,
        }
    }

    fn confirm(&self, notify: SendUpdates, cx: &mut Context<Self>) {
        self.store.update(cx, |s, cx| {
            let Some(pending) = s.overlays.iter().rev().find_map(|o| match o {
                OverlayLayer::SaveConfirm(p) => Some(p.clone()),
                _ => None,
            }) else {
                return;
            };
            let editing = s.overlays.iter().rev().find_map(|o| match o {
                OverlayLayer::EventForm(req) => req.editing.clone(),
                _ => None,
            });
            let tz = s.tz();
            let zone = s.effective_timezone.clone();
            let fields = to_event_input_in(&pending.value, &pending.initial, &zone, &tz);
            let result = EventFormResult {
                calendar_id: pending.calendar_id,
                scope: pending.scope,
                fields,
                value: pending.value.clone(),
                notify,
            };

            s.overlays.retain(|o| {
                !matches!(o, OverlayLayer::SaveConfirm(_) | OverlayLayer::EventForm(_))
            });

            if pending.is_create || editing.is_none() {
                s.commit_create_event(result, cx);
            } else if let Some(occ) = editing {
                s.commit_update_event(
                    occ.detail.id,
                    occ.start_ms,
                    occ.detail.is_all_day,
                    occ.detail.is_recurring,
                    Some(occ.detail.calendar_id),
                    occ.end_ms,
                    result,
                    cx,
                );
            }
            cx.notify();
        });
    }

    fn cancel(&self, cx: &mut Context<Self>) {
        self.store.update(cx, |s, cx| {
            s.overlays
                .retain(|o| !matches!(o, OverlayLayer::SaveConfirm(_)));
            cx.notify();
        });
    }
}

impl Focusable for SaveConfirmView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

fn when_and_where_changed(pending: &PendingSaveConfirm, tz: &jiff::tz::TimeZone) -> bool {
    let v = &pending.value;
    let i = &pending.initial;
    v.date != i.date
        || v.end_date != i.end_date
        || v.start != i.start
        || v.end != i.end
        || v.is_all_day != i.is_all_day
        || v.repeat != i.repeat
        || v.weekly_days != i.weekly_days
        || v.repeat_interval != i.repeat_interval
        || v.repeat_end != i.repeat_end
        || v.recurrence != i.recurrence
        || v.location.trim() != i.location.trim()
        || v.video_call != i.video_call
        || preview_span_in(v, tz) != preview_span_in(i, tz)
}

impl Render for SaveConfirmView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (t, pending_opt, tz, zone) = {
            let s = self.store.read(cx);
            let p = s.overlays.iter().rev().find_map(|o| match o {
                OverlayLayer::SaveConfirm(p) => Some(p.clone()),
                _ => None,
            });
            (s.tokens.clone(), p, s.tz(), s.effective_timezone.clone())
        };

        let Some(pending) = pending_opt else {
            return div().into_any_element();
        };

        let verb = if pending.is_create { "Create" } else { "Save" };
        let title = if pending.value.title.trim().is_empty() {
            "(no title)".to_string()
        } else {
            pending.value.title.trim().to_string()
        };
        let guests = mailable_guests(&pending.value, &pending.initial);
        let reach = edit_reach(pending.value.is_organizer, pending.value.guests_can_modify);
        let notify_first = pending.is_create
            || (when_and_where_changed(&pending, &tz)
                && !only_show_as_changed_in(
                    &pending.value,
                    &pending.initial,
                    &zone,
                    Scope::This,
                    &tz,
                ));

        let notice = if reach == EditReach::OwnCopy {
            "You are a guest on this event. Saving changes only your copy — the organizer and the other guests keep theirs, and nobody is told.".to_string()
        } else {
            let prefix = if reach == EditReach::Shared {
                "The organizer lets guests change this event, so the save reaches everyone. "
            } else {
                ""
            };
            let noun = if guests == 1 { "guest" } else { "guests" };
            format!("{prefix}{guests} {noun} can be told by email, or not — the two buttons below are the choice.")
        };

        div()
            .id("save-confirm-backdrop")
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
                    .id("save-confirm-dialog")
                    .debug_selector(|| "save-confirm-dialog".into())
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
                            .child(SharedString::from(format!("{verb} “{title}”?"))),
                    )
                    .child(
                        div()
                            .px(px(8.0))
                            .py(px(6.0))
                            .rounded(px(5.0))
                            .bg(Hsla::from(with_alpha(t.text, 0.06)))
                            .text_size(px(11.0))
                            .text_color(Hsla::from(t.text))
                            .child(SharedString::from(notice)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .justify_end()
                            .gap(px(6.0))
                            .child(
                                Button::new("save-confirm-cancel", &t)
                                    .label("Cancel")
                                    .size(ButtonSize::Sm)
                                    .variant(ButtonVariant::Ghost)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.cancel(cx);
                                    })),
                            )
                            .when(reach == EditReach::OwnCopy, |el| {
                                el.child(
                                    div()
                                        .debug_selector(|| "save-confirm-confirm".into())
                                        .child(
                                            Button::new("save-confirm-own-copy", &t)
                                                .label(format!("{verb} my copy"))
                                                .size(ButtonSize::Sm)
                                                .variant(ButtonVariant::Primary)
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.confirm(SendUpdates::None, cx);
                                                })),
                                        ),
                                )
                            })
                            .when(reach != EditReach::OwnCopy && notify_first, |el| {
                                el.child(
                                    Button::new("save-confirm-no-notify", &t)
                                        .label(format!("{verb} without notifying"))
                                        .size(ButtonSize::Sm)
                                        .variant(ButtonVariant::Outline)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.confirm(SendUpdates::None, cx);
                                        })),
                                )
                                .child(
                                    div()
                                        .debug_selector(|| "save-confirm-confirm".into())
                                        .child(
                                            Button::new("save-confirm-notify", &t)
                                                .label(format!("{verb} and notify guests"))
                                                .size(ButtonSize::Sm)
                                                .variant(ButtonVariant::Primary)
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.confirm(SendUpdates::All, cx);
                                                })),
                                        ),
                                )
                            })
                            .when(reach != EditReach::OwnCopy && !notify_first, |el| {
                                el.child(
                                    Button::new("save-confirm-notify", &t)
                                        .label(format!("{verb} and notify guests"))
                                        .size(ButtonSize::Sm)
                                        .variant(ButtonVariant::Outline)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.confirm(SendUpdates::All, cx);
                                        })),
                                )
                                .child(
                                    div()
                                        .debug_selector(|| "save-confirm-confirm".into())
                                        .child(
                                            Button::new("save-confirm-no-notify", &t)
                                                .label(format!("{verb} without notifying"))
                                                .size(ButtonSize::Sm)
                                                .variant(ButtonVariant::Primary)
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.confirm(SendUpdates::None, cx);
                                                })),
                                        ),
                                )
                            }),
                    ),
            )
            .into_any_element()
    }
}
