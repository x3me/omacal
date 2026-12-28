use std::collections::{HashMap, HashSet};

use gpui::prelude::FluentBuilder;
use gpui::{
    div, px, App, Context, Entity, FocusHandle, Focusable, FontWeight, Hsla, InteractiveElement,
    IntoElement, MouseButton, ParentElement, Render, SharedString, StatefulInteractiveElement,
    Styled, Subscription, Window,
};

use crate::backend::invites::{ChangeNotice, DeclineNotice, PendingInvite};
use crate::ui::components::{Button, ButtonSize, ButtonVariant};
use super::drag_rect_fallback;
use crate::ui::logic::format::{format_clock_in, format_date_with_weekday, short_month, short_weekday};
use crate::ui::logic::views::View;
use crate::ui::state::{CalendarStore, OverlayLayer, RsvpAnswer, RsvpScope};
use crate::ui::theme_gpui::{parse_hex_rgba, with_alpha};
use crate::ui::views::open_occurrence;

#[derive(Clone)]
struct JumpTarget {
    event_id: Option<i64>,
    start_ms: i64,
    end_ms: i64,
    all_day_date: Option<String>,
}

pub struct InviteTrayView {
    store: Entity<CalendarStore>,
    focus_handle: FocusHandle,
    acked_invites: HashSet<i64>,
    acked_declines: HashSet<String>,
    acked_changes: HashSet<String>,
    local_errors: HashMap<i64, String>,
    _sub: Subscription,
}

impl InviteTrayView {
    pub fn new(store: Entity<CalendarStore>, cx: &mut Context<Self>) -> Self {
        let sub = cx.observe(&store, |_, _, cx| cx.notify());
        Self {
            store,
            focus_handle: cx.focus_handle(),
            acked_invites: HashSet::new(),
            acked_declines: HashSet::new(),
            acked_changes: HashSet::new(),
            local_errors: HashMap::new(),
            _sub: sub,
        }
    }

    fn close(&self, cx: &mut Context<Self>) {
        self.store.update(cx, |s, cx| {
            s.overlays
                .retain(|o| !matches!(o, OverlayLayer::InviteTray));
            cx.notify();
        });
    }

    fn decline_key(d: &DeclineNotice) -> String {
        format!("{}:{}:{}", d.calendar_id, d.gid, d.email)
    }

    fn change_key(c: &ChangeNotice) -> String {
        format!("{}:{}", c.calendar_id, c.gid)
    }

    fn jump(&self, to: JumpTarget, window: &Window, cx: &mut Context<Self>) {
        let anchor = drag_rect_fallback(window);
        self.store.update(cx, |s, cx| {
            s.overlays
                .retain(|o| !matches!(o, OverlayLayer::InviteTray));
            let tz = s.tz();
            let day_ms = if let Some(ref ymd) = to.all_day_date {
                ymd.parse::<jiff::civil::Date>()
                    .ok()
                    .and_then(|d| d.at(0, 0, 0, 0).to_zoned(tz.clone()).ok())
                    .map_or(to.start_ms, |z| z.timestamp().as_millisecond())
            } else {
                crate::ui::logic::format::zoned_at(to.start_ms, &tz)
                    .date()
                    .at(0, 0, 0, 0)
                    .to_zoned(tz)
                    .map_or(to.start_ms, |z| z.timestamp().as_millisecond())
            };
            s.anchor_ms = day_ms;
            if !s.view.is_listable() {
                s.switch_view(View::Week);
            }
            s.load_active_view(cx);
            cx.notify();
        });
        if let Some(ev_id) = to.event_id {
            open_occurrence(
                &self.store,
                ev_id,
                to.start_ms,
                to.end_ms,
                anchor,
                Vec::new(),
                false,
                cx,
            );
        }
    }

    fn answer_invite(&mut self, inv: &PendingInvite, ans: RsvpAnswer, cx: &mut Context<Self>) {
        self.acked_invites.insert(inv.id);
        self.local_errors.remove(&inv.id);
        let title = inv.title.clone().unwrap_or_else(|| "(no title)".into());
        let id = inv.id;
        let start_ms = inv.start_ms;
        self.store.update(cx, |s, cx| {
            s.respond_to_event(id, ans, RsvpScope::All, start_ms, title, cx);
        });
        cx.notify();
    }

    fn dismiss_invite(&mut self, id: i64, cx: &mut Context<Self>) {
        self.acked_invites.insert(id);
        let Some(backend) = self.store.read(cx).backend.clone() else {
            return;
        };
        let weak = cx.weak_entity();
        cx.spawn(async move |_this, cx| {
            let res = backend
                .run(move |state| async move { crate::backend::invites::dismiss_invite(&state, id).await })
                .await;
            let _ = weak.update(cx, |this, cx| {
                match res {
                    Ok(()) => this.store.update(cx, |s, cx| s.refresh_invites(cx)),
                    Err(e) => {
                        this.acked_invites.remove(&id);
                        this.local_errors.insert(id, e);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn dismiss_decline(&mut self, d: DeclineNotice, cx: &mut Context<Self>) {
        let key = Self::decline_key(&d);
        self.acked_declines.insert(key.clone());
        let Some(backend) = self.store.read(cx).backend.clone() else {
            return;
        };
        let weak = cx.weak_entity();
        cx.spawn(async move |_this, cx| {
            let res = backend
                .run(move |state| async move {
                    crate::backend::invites::dismiss_decline_notice(
                        &state,
                        d.calendar_id,
                        d.gid,
                        d.email,
                    )
                    .await
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                match res {
                    Ok(()) => this.store.update(cx, |s, cx| s.refresh_invites(cx)),
                    Err(_) => {
                        this.acked_declines.remove(&key);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn dismiss_all_declines(&mut self, batch: Vec<DeclineNotice>, cx: &mut Context<Self>) {
        let keys: Vec<String> = batch.iter().map(Self::decline_key).collect();
        for k in &keys {
            self.acked_declines.insert(k.clone());
        }
        let Some(backend) = self.store.read(cx).backend.clone() else {
            return;
        };
        let weak = cx.weak_entity();
        cx.spawn(async move |_this, cx| {
            let res = backend
                .run(|state| async move {
                    crate::backend::invites::dismiss_all_decline_notices(&state).await
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                match res {
                    Ok(_) => this.store.update(cx, |s, cx| s.refresh_invites(cx)),
                    Err(_) => {
                        for k in &keys {
                            this.acked_declines.remove(k);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn answer_change(&mut self, c: ChangeNotice, ans: RsvpAnswer, cx: &mut Context<Self>) {
        let Some(ev_id) = c.event_id else { return };
        let Some(resp_ms) = c.respond_start_ms else {
            return;
        };
        let key = Self::change_key(&c);
        self.acked_changes.insert(key.clone());
        let scope = if c.respond_scope == "all" {
            RsvpScope::All
        } else {
            RsvpScope::This
        };
        let title = c.title.clone().unwrap_or_else(|| "(no title)".into());
        self.store.update(cx, |s, cx| {
            s.respond_to_event(ev_id, ans, scope, resp_ms, title, cx);
        });
        let Some(backend) = self.store.read(cx).backend.clone() else {
            return;
        };
        let cal_id = c.calendar_id;
        let gid = c.gid;
        let weak = cx.weak_entity();
        cx.spawn(async move |_this, cx| {
            let res = backend
                .run(move |state| async move {
                    crate::backend::invites::dismiss_change_notice(&state, cal_id, gid).await
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                if res.is_ok() {
                    this.store.update(cx, |s, cx| s.refresh_invites(cx));
                } else {
                    this.acked_changes.remove(&key);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn dismiss_change(&mut self, c: ChangeNotice, cx: &mut Context<Self>) {
        let key = Self::change_key(&c);
        self.acked_changes.insert(key.clone());
        let Some(backend) = self.store.read(cx).backend.clone() else {
            return;
        };
        let weak = cx.weak_entity();
        cx.spawn(async move |_this, cx| {
            let res = backend
                .run(move |state| async move {
                    crate::backend::invites::dismiss_change_notice(&state, c.calendar_id, c.gid)
                        .await
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                match res {
                    Ok(()) => this.store.update(cx, |s, cx| s.refresh_invites(cx)),
                    Err(_) => {
                        this.acked_changes.remove(&key);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn dismiss_all_changes(&mut self, kind: &'static str, batch: Vec<ChangeNotice>, cx: &mut Context<Self>) {
        let keys: Vec<String> = batch.iter().map(Self::change_key).collect();
        for k in &keys {
            self.acked_changes.insert(k.clone());
        }
        let Some(backend) = self.store.read(cx).backend.clone() else {
            return;
        };
        let weak = cx.weak_entity();
        cx.spawn(async move |_this, cx| {
            let res = backend
                .run(move |state| async move {
                    crate::backend::invites::dismiss_all_change_notices(&state, kind.to_string())
                        .await
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                match res {
                    Ok(_) => this.store.update(cx, |s, cx| s.refresh_invites(cx)),
                    Err(_) => {
                        for k in &keys {
                            this.acked_changes.remove(k);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

impl Focusable for InviteTrayView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for InviteTrayView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (t, invites, declines, changes, time_fmt, date_fmt, tz, resp_failures) = {
            let s = self.store.read(cx);
            (
                s.tokens.clone(),
                s.invites.clone(),
                s.declines.clone(),
                s.changes.clone(),
                s.time_format,
                s.date_format,
                s.tz(),
                s.pending_responses.failures().to_vec(),
            )
        };

        let pending_inv_filter = &self.store.read(cx).pending_responses;
        let shown_invites: Vec<PendingInvite> = invites
            .into_iter()
            .filter(|inv| {
                !self.acked_invites.contains(&inv.id)
                    && !pending_inv_filter.is_pending(inv.id, Some(inv.start_ms))
            })
            .collect();
        let shown_declines: Vec<DeclineNotice> = declines
            .into_iter()
            .filter(|d| !self.acked_declines.contains(&Self::decline_key(d)))
            .collect();
        let shown_moved: Vec<ChangeNotice> = changes
            .iter()
            .filter(|c| c.kind == "moved" && !self.acked_changes.contains(&Self::change_key(c)))
            .cloned()
            .collect();
        let shown_cancelled: Vec<ChangeNotice> = changes
            .into_iter()
            .filter(|c| {
                c.kind == "cancelled" && !self.acked_changes.contains(&Self::change_key(c))
            })
            .collect();

        let date_words = |ymd: &str| -> String {
            let Ok(d) = ymd.parse::<jiff::civil::Date>() else {
                return ymd.to_string();
            };
            if date_fmt != crate::backend::settings::DateFormat::Locale {
                return date_fmt.display(d);
            }
            format!(
                "{}, {} {}",
                short_weekday(d.weekday()),
                short_month(d.month()),
                d.day()
            )
        };

        let format_span = |is_all_day: bool,
                           sd: Option<&str>,
                           ed: Option<&str>,
                           s_ms: i64,
                           e_ms: i64|
         -> String {
            if is_all_day {
                if let (Some(a), Some(b)) = (sd, ed) {
                    if a == b {
                        return format!("{} · All day", date_words(a));
                    }
                    return format!("{} – {} · All day", date_words(a), date_words(b));
                }
            }
            format!(
                "{} · {} – {}",
                format_date_with_weekday(s_ms, date_fmt, &tz),
                format_clock_in(s_ms, time_fmt, &tz),
                format_clock_in(e_ms, time_fmt, &tz)
            )
        };

        let format_slot = |date_str: Option<&str>, ms: i64, all_day: bool| -> String {
            if all_day {
                if let Some(ds) = date_str {
                    return date_words(ds);
                }
            }
            format!(
                "{} · {}",
                format_date_with_weekday(ms, date_fmt, &tz),
                format_clock_in(ms, time_fmt, &tz)
            )
        };

        let total =
            shown_invites.len() + shown_declines.len() + shown_moved.len() + shown_cancelled.len();

        let panel = div()
            .id("invite-tray-dialog")
            .debug_selector(|| "invite-tray-dialog".into())
            .track_focus(&self.focus_handle)
            .w(px(410.0))
            .max_h(px(520.0))
            .overflow_y_scroll()
            .p(px(8.0))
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
            .gap(px(4.0))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .px(px(8.0))
                    .py(px(6.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(t.scale.px(13.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(Hsla::from(t.text))
                            .child("Invitations and replies"),
                    )
                    .child(
                        Button::new("invite-tray-close", &t)
                            .label("×")
                            .size(ButtonSize::Xs)
                            .variant(ButtonVariant::Ghost)
                            .on_click(cx.listener(|this, _, _, cx| this.close(cx))),
                    ),
            )
            .when(total == 0, |el| {
                el.child(
                    div()
                        .px(px(8.0))
                        .py(px(10.0))
                        .text_size(px(12.0))
                        .text_color(Hsla::from(t.muted))
                        .child("No pending invitations or updates."),
                )
            })
            // Unanswered invitations
            .children(shown_invites.iter().map(|inv| {
                let col = parse_hex_rgba(inv.color.as_deref().unwrap_or(""), t.accent);
                let title = inv.title.clone().unwrap_or_else(|| "(no title)".into());
                let when_str = if let Some(ref next) = inv.next {
                    format_span(
                        inv.is_all_day,
                        next.date.as_deref(),
                        next.end_date.as_deref(),
                        next.start_ms,
                        next.end_ms,
                    )
                } else {
                    format_span(
                        inv.is_all_day,
                        inv.start_date.as_deref(),
                        inv.end_date.as_deref(),
                        inv.start_ms,
                        inv.end_ms,
                    )
                };
                let jump_to = if let Some(ref next) = inv.next {
                    JumpTarget {
                        event_id: Some(next.event_id),
                        start_ms: next.start_ms,
                        end_ms: next.end_ms,
                        all_day_date: next.date.clone(),
                    }
                } else {
                    JumpTarget {
                        event_id: None,
                        start_ms: inv.start_ms,
                        end_ms: inv.end_ms,
                        all_day_date: inv.is_all_day.then(|| inv.start_date.clone()).flatten(),
                    }
                };
                let err_msg = resp_failures
                    .iter()
                    .find(|f| f.id == inv.id)
                    .map(|f| f.message.clone())
                    .or_else(|| self.local_errors.get(&inv.id).cloned());
                let inv_y = inv.clone();
                let inv_m = inv.clone();
                let inv_n = inv.clone();
                let inv_id = inv.id;

                div()
                    .id(("invite-row", inv.id as u64))
                    .debug_selector(move || format!("invite-row-{inv_id}"))
                    .px(px(8.0))
                    .py(px(7.0))
                    .rounded(px(6.0))
                    .hover(|s| s.bg(Hsla::from(with_alpha(t.text, 0.04))))
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        div()
                            .w(px(3.0))
                            .h(px(28.0))
                            .flex_none()
                            .rounded(px(2.0))
                            .bg(Hsla::from(col)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .id(("invite-jump", inv.id as u64))
                                    .cursor_pointer()
                                    .flex()
                                    .flex_col()
                                    .on_click(cx.listener(move |this, _, w, cx| {
                                        this.jump(jump_to.clone(), w, cx);
                                    }))
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(t.scale.px(12.5))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(Hsla::from(t.text))
                                            .child(SharedString::from(title)),
                                    )
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(px(11.0))
                                            .text_color(Hsla::from(t.muted))
                                            .child(SharedString::from(when_str)),
                                    )
                                    .when_some(inv.organizer_email.clone(), |el, org| {
                                        el.child(
                                            div()
                                                .truncate()
                                                .text_size(px(11.0))
                                                .text_color(Hsla::from(t.muted))
                                                .child(SharedString::from(format!("from {org}"))),
                                        )
                                    }),
                            )
                            .when_some(err_msg, |el, msg| {
                                el.child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(Hsla::from(t.error))
                                        .child(SharedString::from(msg)),
                                )
                            }),
                    )
                    .when(inv.can_respond, |el| {
                        el.child(
                            div()
                                .flex_none()
                                .flex()
                                .gap(px(4.0))
                                .child(
                                    div()
                                        .debug_selector(move || format!("invite-yes-{inv_id}"))
                                        .child(
                                            Button::new(("inv-yes", inv.id as u64), &t)
                                                .label("Yes")
                                                .size(ButtonSize::Xs)
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.answer_invite(
                                                        &inv_y,
                                                        RsvpAnswer::Accepted,
                                                        cx,
                                                    );
                                                })),
                                        ),
                                )
                                .child(
                                    Button::new(("inv-maybe", inv.id as u64), &t)
                                        .label("Maybe")
                                        .size(ButtonSize::Xs)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.answer_invite(&inv_m, RsvpAnswer::Tentative, cx);
                                        })),
                                )
                                .child(
                                    Button::new(("inv-no", inv.id as u64), &t)
                                        .label("No")
                                        .size(ButtonSize::Xs)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.answer_invite(&inv_n, RsvpAnswer::Declined, cx);
                                        })),
                                ),
                        )
                    })
                    .when(!inv.can_respond, |el| {
                        el.child(
                            div()
                                .flex_none()
                                .text_size(px(10.5))
                                .text_color(Hsla::from(t.muted))
                                .child("answer at your provider"),
                        )
                    })
                    .child(
                        div()
                            .debug_selector(move || format!("invite-dismiss-{inv_id}"))
                            .child(
                                Button::new(("inv-ack", inv.id as u64), &t)
                                    .label("×")
                                    .size(ButtonSize::Xs)
                                    .variant(ButtonVariant::Ghost)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.dismiss_invite(inv_id, cx);
                                    })),
                            ),
                    )
            }))
            // Declined your meeting
            .when(!shown_declines.is_empty(), |el| {
                let batch = shown_declines.clone();
                el.child(
                    div()
                        .mt(px(4.0))
                        .pt(px(6.0))
                        .border_t_1()
                        .border_color(Hsla::from(t.hairline))
                        .px(px(8.0))
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(10.5))
                                .text_color(Hsla::from(t.muted))
                                .child("Declined your meeting"),
                        )
                        .when(shown_declines.len() > 1, |el| {
                            el.child(
                                Button::new("declines-dismiss-all", &t)
                                    .label("Dismiss all")
                                    .size(ButtonSize::Xs)
                                    .variant(ButtonVariant::Ghost)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.dismiss_all_declines(batch.clone(), cx);
                                    })),
                            )
                        }),
                )
                .children(shown_declines.into_iter().enumerate().map(|(di, d)| {
                    let col = parse_hex_rgba(d.color.as_deref().unwrap_or(""), t.accent);
                    let who = d
                        .display_name
                        .clone()
                        .unwrap_or_else(|| d.email.clone());
                    let title = d.title.clone().unwrap_or_else(|| "(no title)".into());
                    let when_str = format_span(
                        d.is_all_day,
                        d.start_date.as_deref(),
                        d.end_date.as_deref(),
                        d.start_ms,
                        d.end_ms,
                    );
                    let jump_to = JumpTarget {
                        event_id: None,
                        start_ms: d.start_ms,
                        end_ms: d.end_ms,
                        all_day_date: d.is_all_day.then(|| d.start_date.clone()).flatten(),
                    };
                    let d_ack = d.clone();
                    div()
                        .id(("decline-row", di))
                        .px(px(8.0))
                        .py(px(6.0))
                        .rounded(px(6.0))
                        .hover(|s| s.bg(Hsla::from(with_alpha(t.text, 0.04))))
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .child(
                            div()
                                .w(px(3.0))
                                .h(px(24.0))
                                .flex_none()
                                .rounded(px(2.0))
                                .bg(Hsla::from(col)),
                        )
                        .child(
                            div()
                                .id(("decline-jump", di))
                                .flex_1()
                                .min_w_0()
                                .cursor_pointer()
                                .flex()
                                .flex_col()
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    this.jump(jump_to.clone(), w, cx);
                                }))
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(t.scale.px(12.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(Hsla::from(t.text))
                                        .child(SharedString::from(format!("{who} declined"))),
                                )
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(px(11.0))
                                        .text_color(Hsla::from(t.muted))
                                        .child(SharedString::from(format!("{title} · {when_str}"))),
                                ),
                        )
                        .child(
                            Button::new(("decline-ack", di), &t)
                                .label("×")
                                .size(ButtonSize::Xs)
                                .variant(ButtonVariant::Ghost)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.dismiss_decline(d_ack.clone(), cx);
                                })),
                        )
                }))
            })
            // Rescheduled
            .when(!shown_moved.is_empty(), |el| {
                let batch = shown_moved.clone();
                el.child(
                    div()
                        .mt(px(4.0))
                        .pt(px(6.0))
                        .border_t_1()
                        .border_color(Hsla::from(t.hairline))
                        .px(px(8.0))
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(10.5))
                                .text_color(Hsla::from(t.muted))
                                .child("Rescheduled"),
                        )
                        .when(shown_moved.len() > 1, |el| {
                            el.child(
                                Button::new("moved-dismiss-all", &t)
                                    .label("Dismiss all")
                                    .size(ButtonSize::Xs)
                                    .variant(ButtonVariant::Ghost)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.dismiss_all_changes("moved", batch.clone(), cx);
                                    })),
                            )
                        }),
                )
                .children(shown_moved.into_iter().enumerate().map(|(mi, c)| {
                    let col = parse_hex_rgba(c.color.as_deref().unwrap_or(""), t.accent);
                    let title = c.title.clone().unwrap_or_else(|| "(no title)".into());
                    let old_s = format_slot(
                        c.old_start_date.as_deref(),
                        c.old_start_ms,
                        c.is_all_day,
                    );
                    let new_s = match c.new_start_ms {
                        Some(ns) => format_slot(c.new_start_date.as_deref(), ns, c.is_all_day),
                        None => String::new(),
                    };
                    let jump_to = if let Some(ref next) = c.next {
                        JumpTarget {
                            event_id: Some(next.event_id),
                            start_ms: next.start_ms,
                            end_ms: next.end_ms,
                            all_day_date: next.date.clone(),
                        }
                    } else if let Some(ns) = c.new_start_ms {
                        JumpTarget {
                            event_id: None,
                            start_ms: ns,
                            end_ms: c.new_end_ms.unwrap_or(ns),
                            all_day_date: c.is_all_day.then(|| c.new_start_date.clone()).flatten(),
                        }
                    } else {
                        JumpTarget {
                            event_id: None,
                            start_ms: c.old_start_ms,
                            end_ms: c.old_end_ms.unwrap_or(c.old_start_ms),
                            all_day_date: c.is_all_day.then(|| c.old_start_date.clone()).flatten(),
                        }
                    };
                    let c_y = c.clone();
                    let c_m = c.clone();
                    let c_n = c.clone();
                    let c_ack = c.clone();

                    div()
                        .id(("moved-row", mi))
                        .px(px(8.0))
                        .py(px(6.0))
                        .rounded(px(6.0))
                        .hover(|s| s.bg(Hsla::from(with_alpha(t.text, 0.04))))
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .child(
                            div()
                                .w(px(3.0))
                                .h(px(24.0))
                                .flex_none()
                                .rounded(px(2.0))
                                .bg(Hsla::from(col)),
                        )
                        .child(
                            div()
                                .id(("moved-jump", mi))
                                .flex_1()
                                .min_w_0()
                                .cursor_pointer()
                                .flex()
                                .flex_col()
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    this.jump(jump_to.clone(), w, cx);
                                }))
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(t.scale.px(12.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(Hsla::from(t.text))
                                        .child(SharedString::from(title)),
                                )
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(px(11.0))
                                        .text_color(Hsla::from(t.muted))
                                        .child(SharedString::from(format!("{old_s} → {new_s}"))),
                                ),
                        )
                        .when(c.can_respond && c.event_id.is_some(), |el| {
                            el.child(
                                div()
                                    .flex_none()
                                    .flex()
                                    .gap(px(4.0))
                                    .child(
                                        Button::new(("mv-yes", mi), &t)
                                            .label("Yes")
                                            .size(ButtonSize::Xs)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.answer_change(
                                                    c_y.clone(),
                                                    RsvpAnswer::Accepted,
                                                    cx,
                                                );
                                            })),
                                    )
                                    .child(
                                        Button::new(("mv-maybe", mi), &t)
                                            .label("Maybe")
                                            .size(ButtonSize::Xs)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.answer_change(
                                                    c_m.clone(),
                                                    RsvpAnswer::Tentative,
                                                    cx,
                                                );
                                            })),
                                    )
                                    .child(
                                        Button::new(("mv-no", mi), &t)
                                            .label("No")
                                            .size(ButtonSize::Xs)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.answer_change(
                                                    c_n.clone(),
                                                    RsvpAnswer::Declined,
                                                    cx,
                                                );
                                            })),
                                    ),
                            )
                        })
                        .child(
                            Button::new(("mv-ack", mi), &t)
                                .label("×")
                                .size(ButtonSize::Xs)
                                .variant(ButtonVariant::Ghost)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.dismiss_change(c_ack.clone(), cx);
                                })),
                        )
                }))
            })
            // Cancelled
            .when(!shown_cancelled.is_empty(), |el| {
                let batch = shown_cancelled.clone();
                el.child(
                    div()
                        .mt(px(4.0))
                        .pt(px(6.0))
                        .border_t_1()
                        .border_color(Hsla::from(t.hairline))
                        .px(px(8.0))
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(10.5))
                                .text_color(Hsla::from(t.muted))
                                .child("Cancelled"),
                        )
                        .when(shown_cancelled.len() > 1, |el| {
                            el.child(
                                Button::new("cancelled-dismiss-all", &t)
                                    .label("Dismiss all")
                                    .size(ButtonSize::Xs)
                                    .variant(ButtonVariant::Ghost)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.dismiss_all_changes("cancelled", batch.clone(), cx);
                                    })),
                            )
                        }),
                )
                .children(shown_cancelled.into_iter().enumerate().map(|(ci, c)| {
                    let col = parse_hex_rgba(c.color.as_deref().unwrap_or(""), t.accent);
                    let title = c.title.clone().unwrap_or_else(|| "(no title)".into());
                    let was_s = format_slot(
                        c.old_start_date.as_deref(),
                        c.old_start_ms,
                        c.is_all_day,
                    );
                    let jump_to = JumpTarget {
                        event_id: None,
                        start_ms: c.old_start_ms,
                        end_ms: c.old_end_ms.unwrap_or(c.old_start_ms),
                        all_day_date: c.is_all_day.then(|| c.old_start_date.clone()).flatten(),
                    };
                    let c_ack = c.clone();
                    div()
                        .id(("cancelled-row", ci))
                        .px(px(8.0))
                        .py(px(6.0))
                        .rounded(px(6.0))
                        .hover(|s| s.bg(Hsla::from(with_alpha(t.text, 0.04))))
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .child(
                            div()
                                .w(px(3.0))
                                .h(px(24.0))
                                .flex_none()
                                .rounded(px(2.0))
                                .bg(Hsla::from(col)),
                        )
                        .child(
                            div()
                                .id(("cancelled-jump", ci))
                                .flex_1()
                                .min_w_0()
                                .cursor_pointer()
                                .flex()
                                .flex_col()
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    this.jump(jump_to.clone(), w, cx);
                                }))
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(t.scale.px(12.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(Hsla::from(t.text))
                                        .child(SharedString::from(title)),
                                )
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(px(11.0))
                                        .text_color(Hsla::from(t.muted))
                                        .child(SharedString::from(format!("was {was_s}"))),
                                ),
                        )
                        .child(
                            Button::new(("cn-ack", ci), &t)
                                .label("×")
                                .size(ButtonSize::Xs)
                                .variant(ButtonVariant::Ghost)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.dismiss_change(c_ack.clone(), cx);
                                })),
                        )
                }))
            });

        div()
            .id("invite-tray-backdrop")
            .absolute()
            .inset_0()
            .pt(px(54.0))
            .pr(px(48.0))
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
            .child(panel)
            .into_any_element()
    }
}
