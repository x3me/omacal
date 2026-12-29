use std::rc::Rc;

use gpui::prelude::FluentBuilder;
use gpui::{
    anchored, deferred, div, px, Anchor, App, AppContext, Context, Entity, Hsla,
    InteractiveElement, IntoElement, MouseButton, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled, Window, WindowControlArea,
};

use crate::ui::components::{Button, ButtonSize, ButtonVariant};
use crate::ui::logic::format::{
    active_group_index, caldav_reauth_message, long_month, reauth_message, sync_light,
    tz_change_message, zoned_at, SyncState,
};
use crate::ui::logic::views::View;
use crate::ui::logic::weekwindow::{range_weeks_in, row_week_in};
use crate::ui::state::{CalendarStore, OverlayLayer, SettingsTab};
use crate::ui::theme_gpui::{with_alpha, ThemeTokens};

use super::view_switcher::ViewSwitcher;

#[derive(Default)]
pub struct HeaderUiState {
    pub tz_banner_dismissed: bool,
    pub update_banner_dismissed: bool,
    pub update_in_flight: bool,
    pub update_error: Option<String>,
    pub restarting: bool,
    pub connect_menu_open: bool,
}

pub type StepCallback = Rc<dyn Fn(i8, &mut Window, &mut App)>;
pub type ViewCallback = Rc<dyn Fn(View, &mut Window, &mut App)>;
pub type SettingsCallback = Rc<dyn Fn(SettingsTab, &mut Window, &mut App)>;
pub type UnitCallback = Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(Clone)]
pub struct HeaderCallbacks {
    pub on_step: StepCallback,
    pub on_today: UnitCallback,
    pub on_pick_view: ViewCallback,
    pub on_toggle_list: UnitCallback,
    pub on_quick_add: UnitCallback,
    pub on_search: UnitCallback,
    pub on_open_tasks: UnitCallback,
    pub on_open_settings: SettingsCallback,
    pub on_whats_new: UnitCallback,
    pub on_update: UnitCallback,
    pub on_toggle_connect_menu: UnitCallback,
    pub on_close_connect_menu: UnitCallback,
    pub on_dismiss_tz: UnitCallback,
    pub on_dismiss_update: UnitCallback,
    pub on_restart: UnitCallback,
}

fn format_zone_offset(now_ms: i64, tz: &jiff::tz::TimeZone) -> String {
    let z = zoned_at(now_ms, tz);
    let secs = z.offset().seconds();
    let sign = if secs >= 0 { '+' } else { '-' };
    let abs = secs.abs();
    let h = abs / 3600;
    let m = (abs % 3600) / 60;
    if m == 0 {
        format!("UTC{sign}{h}")
    } else {
        format!("UTC{sign}{h}:{m:02}")
    }
}

pub fn render_header(
    store: &Entity<CalendarStore>,
    ui: &mut HeaderUiState,
    callbacks: &HeaderCallbacks,
    _window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let snap = store.read(cx);
    let t = snap.tokens.clone();
    let view = snap.view;
    let tz = snap.tz();
    let now_ms = crate::now_ms();
    let panned_week_start_ms = snap.panned_week_start_ms();
    let title_ms = if view == View::Week {
        panned_week_start_ms
    } else {
        snap.anchor_ms
    };
    let year_shown = if view == View::BigYear {
        snap.big_year_num
    } else {
        snap.year_num
    };

    let (title_prefix, title_year) = match view {
        View::Year | View::BigYear => (String::new(), format!("{year_shown}")),
        _ => {
            let z = zoned_at(title_ms, &tz);
            (
                format!("{} ", long_month(z.month())),
                format!("{}", z.year()),
            )
        }
    };

    let week_number_label = (view == View::Week && snap.show_week_numbers).then(|| {
        let week_num_start_ms = if snap.hide_weekends {
            crate::ui::logic::weekwindow::weekday_on_or_after_in(panned_week_start_ms, &tz)
        } else {
            panned_week_start_ms
        };
        let panned = snap.week_pan_days % 7 != 0;
        let days = if snap.week_starts_today {
            snap.week_view_days as usize
        } else {
            7
        };
        if snap.week_starts_today || panned {
            range_weeks_in(week_num_start_ms, days, &tz)
        } else {
            format!("Week {}", row_week_in(week_num_start_ms, &tz))
        }
    });

    let connected = snap
        .status
        .as_ref()
        .is_some_and(|s| !s.accounts.is_empty());
    let demo = snap.status.as_ref().is_some_and(|s| s.demo);
    let overlay_titlebar = snap
        .status
        .as_ref()
        .is_some_and(|s| s.overlay_titlebar);
    let self_update = snap.status.as_ref().is_some_and(|s| s.self_update);
    let reauth = snap
        .status
        .as_ref()
        .map(|s| s.needs_reauth.clone())
        .unwrap_or_default();
    let caldav_reauth = snap
        .status
        .as_ref()
        .map(|s| s.caldav_reauth.clone())
        .unwrap_or_default();
    let tz_change = snap
        .status
        .as_ref()
        .and_then(|s| s.system_tz_change.clone());
    let update = snap.status.as_ref().and_then(|s| s.update.clone());
    let last_sync_ms = snap.status.as_ref().and_then(|s| s.last_sync_ms);

    let active_error = snap
        .write_error
        .clone()
        .or_else(|| snap.error.clone())
        .or_else(|| snap.sync_error.clone());
    let has_reopen = snap.reopen_draft.is_some() && snap.write_error.is_some();

    let (sync_state, sync_label) = sync_light(
        connected,
        snap.busy || snap.syncing,
        active_error.as_deref(),
        !reauth.is_empty() || !caldav_reauth.is_empty(),
        last_sync_ms,
        now_ms,
    );

    let light_color = match sync_state {
        SyncState::Syncing => t.accent,
        SyncState::Failed => t.error,
        SyncState::Synced => t.sync_ok,
        SyncState::Never => t.sync_idle,
    };

    let invite_count = snap.invites.len() + snap.declines.len() + snap.changes.len();
    let has_groups_btn = !snap.calendars.is_empty()
        && (!snap.calendar_groups.is_empty()
            || snap
                .overlays
                .iter()
                .any(|o| matches!(o, OverlayLayer::CalendarGroupSwitcher)));
    let group_label = if has_groups_btn {
        if let Some(idx) = active_group_index(&snap.calendar_groups, &snap.calendars) {
            snap.calendar_groups[idx].name.clone()
        } else if snap
            .calendars
            .iter()
            .all(|c| !c.sync_enabled || c.selected)
        {
            "All calendars".to_string()
        } else {
            "Custom".to_string()
        }
    } else {
        String::new()
    };

    let zone_name = snap.effective_timezone.clone();
    let zone_offset = format_zone_offset(now_ms, &tz);
    let pending_resp_count = snap.pending_responses.pending_count();
    let pending_change_count = snap.pending_queue.count();
    let resp_failures = snap.pending_responses.failures().to_vec();
    let signing_in = snap.signing_in;
    let busy = snap.busy;
    let syncing = snap.syncing;
    let filmstrip_mode = snap.filmstrip_mode;
    let has_calendars = !snap.calendars.is_empty();
    let menu_open = snap
        .overlays
        .iter()
        .any(|o| matches!(o, OverlayLayer::HamburgerMenu));

    let store_prev = store.clone();
    let store_next = store.clone();
    let store_today = store.clone();
    let store_list = store.clone();
    let store_groups = store.clone();
    let store_invite = store.clone();
    let store_menu = store.clone();
    let store_cancel = store.clone();
    let store_dismiss_err = store.clone();
    let store_reopen = store.clone();
    let store_reauth = store.clone();
    let store_sync = store.clone();
    let store_resp_err = store.clone();

    let cb_step_prev = callbacks.on_step.clone();
    let cb_step_next = callbacks.on_step.clone();
    let cb_today = callbacks.on_today.clone();
    let cb_pick_view = callbacks.on_pick_view.clone();
    let cb_toggle_list = callbacks.on_toggle_list.clone();
    let cb_quick_add = callbacks.on_quick_add.clone();
    let cb_search = callbacks.on_search.clone();
    let cb_tasks = callbacks.on_open_tasks.clone();
    let cb_settings_menu = callbacks.on_open_settings.clone();
    let cb_settings_caldav = callbacks.on_open_settings.clone();
    let cb_settings_connect = callbacks.on_open_settings.clone();
    let cb_whats_new = callbacks.on_whats_new.clone();
    let cb_whats_new_pkg = callbacks.on_whats_new.clone();
    let cb_update = callbacks.on_update.clone();
    let cb_toggle_connect = callbacks.on_toggle_connect_menu.clone();
    let cb_close_connect_g = callbacks.on_close_connect_menu.clone();
    let cb_close_connect_i = callbacks.on_close_connect_menu.clone();
    let cb_close_connect_c = callbacks.on_close_connect_menu.clone();
    let cb_close_connect_w = callbacks.on_close_connect_menu.clone();
    let cb_dismiss_tz = callbacks.on_dismiss_tz.clone();
    let cb_dismiss_upd = callbacks.on_dismiss_update.clone();
    let cb_restart = callbacks.on_restart.clone();

    let connect_open = ui.connect_menu_open;
    let update_in_flight = ui.update_in_flight;
    let update_error = ui.update_error.clone();
    let restarting = ui.restarting;
    let tz_banner_dismissed = ui.tz_banner_dismissed;
    let update_banner_dismissed = ui.update_banner_dismissed;

    div()
        .id("app-header-container")
        .w_full()
        .flex()
        .flex_col()
        .child(
            div()
                .id("app-header")
                .relative()
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .gap(t.scale.px(12.0))
                .pt(t.scale.px(14.0))
                .pb(t.scale.px(12.0))
                .when(overlay_titlebar, |el| el.pl(t.scale.px(60.0)))
                .window_control_area(WindowControlArea::Drag)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.scale.px(8.0))
                        .child(
                            div()
                                .id("header-title")
                                .min_w(t.scale.px(176.0))
                                .flex()
                                .items_baseline()
                                .whitespace_nowrap()
                                .text_size(t.scale.px(t.heading_size))
                                .font_weight(gpui::FontWeight(t.heading_weight as f32))
                                .window_control_area(WindowControlArea::Drag)
                                .when(!title_prefix.is_empty(), |el| {
                                    el.child(
                                        div()
                                            .text_color(Hsla::from(t.text))
                                            .child(SharedString::from(title_prefix)),
                                    )
                                })
                                .child(
                                    div()
                                        .text_color(Hsla::from(if t.title_year_accent {
                                            t.accent
                                        } else {
                                            t.text
                                        }))
                                        .child(SharedString::from(title_year)),
                                ),
                        )
                        .when_some(week_number_label, |el, lbl| {
                            el.child(
                                div()
                                    .id("header-week-number")
                                    .text_size(t.scale.px(11.0))
                                    .text_color(Hsla::from(t.muted))
                                    .whitespace_nowrap()
                                    .child(SharedString::from(lbl)),
                            )
                        })
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(1.0))
                                .child(
                                    Button::new("nav-prev", &t)
                                        .label("‹")
                                        .size(ButtonSize::Sm)
                                        .on_click(move |_, window, cx| {
                                            store_prev.update(cx, |s, _| s.keyboard_active = false);
                                            cb_step_prev(-1, window, cx);
                                        }),
                                )
                                .child(
                                    Button::new("nav-next", &t)
                                        .label("›")
                                        .size(ButtonSize::Sm)
                                        .on_click(move |_, window, cx| {
                                            store_next.update(cx, |s, _| s.keyboard_active = false);
                                            cb_step_next(1, window, cx);
                                        }),
                                ),
                        )
                        .child(
                            Button::new("nav-today", &t)
                                .label("Today")
                                .variant(ButtonVariant::Outline)
                                .on_click(move |_, window, cx| {
                                    store_today.update(cx, |s, _| s.keyboard_active = false);
                                    cb_today(window, cx);
                                }),
                        )
                        .child(
                            ViewSwitcher::new("view-switcher", view, &t).on_pick(
                                move |v, window, cx| {
                                    cb_pick_view(v, window, cx);
                                },
                            ),
                        )
                        .when(view.is_listable(), |el| {
                            el.child(
                                Button::new("list-toggle", &t)
                                    .label(if filmstrip_mode { "☰" } else { "▦" })
                                    .active(filmstrip_mode)
                                    .on_click(move |_, window, cx| {
                                        let _ = &store_list;
                                        cb_toggle_list(window, cx);
                                    }),
                            )
                        })
                        .when(has_groups_btn, |el| {
                            el.child(
                                Button::new("group-switcher", &t)
                                    .label(format!("{group_label} ▾"))
                                    .on_click(move |_, _window, cx| {
                                        store_groups.update(cx, |s, cx| {
                                            if let Some(pos) = s.overlays.iter().position(|o| {
                                                matches!(o, OverlayLayer::CalendarGroupSwitcher)
                                            }) {
                                                s.overlays.remove(pos);
                                            } else {
                                                s.push_overlay(OverlayLayer::CalendarGroupSwitcher);
                                            }
                                            cx.notify();
                                        });
                                    }),
                            )
                        }),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.scale.px(8.0))
                        .child(
                            div()
                                .id("header-tz")
                                .text_size(t.scale.px(11.0))
                                .text_color(Hsla::from(t.muted))
                                .whitespace_nowrap()
                                .tooltip({
                                    let tip = format!("{zone_name} · {zone_offset}");
                                    let tip_t = t.clone();
                                    move |_window, cx| {
                                        cx.new(|_| TextTooltip::new(tip.clone(), &tip_t)).into()
                                    }
                                })
                                .child(SharedString::from(zone_name.clone())),
                        )
                        .when(demo, |el| {
                            el.child(
                                div()
                                    .id("header-demo-badge")
                                    .text_size(t.scale.px(11.5))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(Hsla::from(t.demo))
                                    .whitespace_nowrap()
                                    .child("DEMO DATA"),
                            )
                        })
                        .when(invite_count > 0, |el| {
                            el.child(
                                Button::new("invite-tray-btn", &t)
                                    .label(format!("{invite_count}"))
                                    .variant(ButtonVariant::Outline)
                                    .on_click(move |_, _window, cx| {
                                        store_invite.update(cx, |s, cx| {
                                            if let Some(pos) = s
                                                .overlays
                                                .iter()
                                                .position(|o| matches!(o, OverlayLayer::InviteTray))
                                            {
                                                s.overlays.remove(pos);
                                            } else {
                                                s.push_overlay(OverlayLayer::InviteTray);
                                            }
                                            cx.notify();
                                        });
                                    }),
                            )
                        })
                        .child(
                            div()
                                .id("sync-status-light")
                                .w(px(8.0))
                                .h(px(8.0))
                                .rounded(px(999.0))
                                .bg(Hsla::from(light_color))
                                .tooltip({
                                    let tip = sync_label.clone();
                                    let tip_t = t.clone();
                                    move |_window, cx| {
                                        cx.new(|_| TextTooltip::new(tip.clone(), &tip_t)).into()
                                    }
                                }),
                        )
                        .when(!connected && !demo, |el| {
                            let cb_icloud = cb_settings_connect.clone();
                            let cb_caldav = cb_settings_connect.clone();
                            let cb_webcal = cb_settings_connect.clone();
                            el.child(
                                div()
                                    .relative()
                                    .child(
                                        Button::new("connect-calendar-btn", &t)
                                            .label(if busy {
                                                "Connecting…"
                                            } else {
                                                "Connect calendar…"
                                            })
                                            .variant(ButtonVariant::Primary)
                                            .disabled(busy)
                                            .on_click(move |_, window, cx| {
                                                cb_toggle_connect(window, cx);
                                            }),
                                    )
                                    .when(connect_open, |el| {
                                        let s_g = store.clone();
                                        let menu = div()
                                            .id("connect-menu-panel")
                                            .min_w(px(160.0))
                                            .flex()
                                            .flex_col()
                                            .gap(px(2.0))
                                            .p(px(6.0))
                                            .bg(Hsla::from(t.surface))
                                            .border_1()
                                            .border_color(Hsla::from(t.hairline))
                                            .rounded(px(8.0))
                                            .child(
                                                Button::new("conn-google", &t)
                                                    .label("Google Calendar")
                                                    .variant(ButtonVariant::Ghost)
                                                    .full_width(true)
                                                    .on_click(move |_, window, cx| {
                                                        cb_close_connect_g(window, cx);
                                                        s_g.update(cx, |st, cx| st.sign_in(cx));
                                                    }),
                                            )
                                            .child(
                                                Button::new("conn-icloud", &t)
                                                    .label("iCloud")
                                                    .variant(ButtonVariant::Ghost)
                                                    .full_width(true)
                                                    .on_click(move |_, window, cx| {
                                                        cb_close_connect_i(window, cx);
                                                        cb_icloud(SettingsTab::Accounts, window, cx);
                                                    }),
                                            )
                                            .child(
                                                Button::new("conn-caldav", &t)
                                                    .label("CalDAV server")
                                                    .variant(ButtonVariant::Ghost)
                                                    .full_width(true)
                                                    .on_click(move |_, window, cx| {
                                                        cb_close_connect_c(window, cx);
                                                        cb_caldav(SettingsTab::Accounts, window, cx);
                                                    }),
                                            )
                                            .child(
                                                Button::new("conn-webcal", &t)
                                                    .label("WebCal feed")
                                                    .variant(ButtonVariant::Ghost)
                                                    .full_width(true)
                                                    .on_click(move |_, window, cx| {
                                                        cb_close_connect_w(window, cx);
                                                        cb_webcal(SettingsTab::Accounts, window, cx);
                                                    }),
                                            );
                                        el.child(
                                            deferred(
                                                anchored()
                                                    .anchor(Anchor::TopRight)
                                                    .offset(gpui::point(px(0.0), px(4.0)))
                                                    .snap_to_window_with_margin(gpui::Edges::all(px(8.0)))
                                                    .child(menu),
                                            )
                                            .with_priority(3),
                                        )
                                    }),
                            )
                        })
                        .child(
                            Button::new("header-quick-add", &t)
                                .label("＋")
                                .on_click(move |_, window, cx| cb_quick_add(window, cx)),
                        )
                        .child(
                            Button::new("header-search", &t)
                                .label("⌕")
                                .on_click(move |_, window, cx| cb_search(window, cx)),
                        )
                        .child(
                            div()
                                .relative()
                                .debug_selector(|| "header-menu-btn".into())
                                .child(
                                    Button::new("header-menu-btn", &t)
                                        .label("☰")
                                        .active(menu_open)
                                        .on_click(move |_, _window, cx| {
                                            store_menu.update(cx, |s, cx| {
                                                if let Some(pos) = s.overlays.iter().position(|o| {
                                                    matches!(o, OverlayLayer::HamburgerMenu)
                                                }) {
                                                    s.overlays.remove(pos);
                                                } else {
                                                    s.push_overlay(OverlayLayer::HamburgerMenu);
                                                }
                                                cx.notify();
                                            });
                                        }),
                                )
                                .when(menu_open, |el| {
                                    let s_cal = store.clone();
                                    let s_sync = store_sync.clone();
                                    let s_add_g = store.clone();
                                    let s_sign_in = store.clone();
                                    let s_shortcuts = store.clone();
                                    let s_close = store.clone();
                                    let cb_settings_connect_menu = cb_settings_menu.clone();
                                    let menu = div()
                                        .id("hamburger-menu-panel")
                                        .debug_selector(|| "hamburger-menu-panel".into())
                                        .min_w(px(164.0))
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.0))
                                        .p(px(6.0))
                                        .bg(Hsla::from(t.surface))
                                        .border_1()
                                        .border_color(Hsla::from(t.hairline))
                                        .rounded(px(8.0))
                                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                            cx.stop_propagation();
                                        })
                                        .when(has_calendars, |el| {
                                            el.child(
                                                Button::new("menu-calendars", &t)
                                                    .label("Calendars…")
                                                    .variant(ButtonVariant::Ghost)
                                                    .full_width(true)
                                                    .on_click(move |_, _window, cx| {
                                                        s_cal.update(cx, |s, cx| {
                                                            s.overlays.retain(|o| {
                                                                !matches!(
                                                                    o,
                                                                    OverlayLayer::HamburgerMenu
                                                                        | OverlayLayer::CalendarPopover
                                                                )
                                                            });
                                                            s.push_overlay(
                                                                OverlayLayer::CalendarPopover,
                                                            );
                                                            cx.notify();
                                                        });
                                                    }),
                                            )
                                        })
                                        .when(connected && !demo, |el| {
                                            el.child(
                                                Button::new("menu-sync-now", &t)
                                                    .label("Sync now")
                                                    .variant(ButtonVariant::Ghost)
                                                    .full_width(true)
                                                    .disabled(busy || syncing)
                                                    .on_click(move |_, _window, cx| {
                                                        s_sync.update(cx, |s, cx| {
                                                            s.overlays.retain(|o| {
                                                                !matches!(
                                                                    o,
                                                                    OverlayLayer::HamburgerMenu
                                                                )
                                                            });
                                                            s.sync_now(None, cx);
                                                        });
                                                    }),
                                            )
                                            .child(
                                                Button::new("menu-add-google", &t)
                                                    .label("Add Google account")
                                                    .variant(ButtonVariant::Ghost)
                                                    .full_width(true)
                                                    .disabled(busy)
                                                    .on_click(move |_, _window, cx| {
                                                        s_add_g.update(cx, |s, cx| {
                                                            s.overlays.retain(|o| {
                                                                !matches!(
                                                                    o,
                                                                    OverlayLayer::HamburgerMenu
                                                                )
                                                            });
                                                            s.sign_in(cx);
                                                        });
                                                    }),
                                            )
                                        })
                                        .when(!(connected && !demo), |el| {
                                            let lbl = if demo {
                                                "Sign in"
                                            } else {
                                                "Connect calendar"
                                            };
                                            el.child(
                                                div()
                                                    .w_full()
                                                    .debug_selector(|| "menu-connect".into())
                                                    .child(
                                                        Button::new("menu-connect", &t)
                                                            .label(lbl)
                                                            .variant(ButtonVariant::Ghost)
                                                            .full_width(true)
                                                            .disabled(busy)
                                                            .on_click(move |_, window, cx| {
                                                                if demo {
                                                                    s_sign_in.update(cx, |s, cx| {
                                                                        s.overlays.retain(|o| {
                                                                            !matches!(
                                                                                o,
                                                                                OverlayLayer::HamburgerMenu
                                                                            )
                                                                        });
                                                                        s.sign_in(cx);
                                                                    });
                                                                } else {
                                                                    s_sign_in.update(cx, |s, cx| {
                                                                        s.overlays.retain(|o| {
                                                                            !matches!(
                                                                                o,
                                                                                OverlayLayer::HamburgerMenu
                                                                            )
                                                                        });
                                                                        cx.notify();
                                                                    });
                                                                    cb_settings_connect_menu(
                                                                        SettingsTab::Accounts,
                                                                        window,
                                                                        cx,
                                                                    );
                                                                }
                                                            }),
                                                    ),
                                            )
                                        })
                                        .child(
                                            Button::new("menu-tasks", &t)
                                                .label("Tasks…")
                                                .variant(ButtonVariant::Ghost)
                                                .full_width(true)
                                                .on_click(move |_, window, cx| {
                                                    cb_tasks(window, cx);
                                                }),
                                        )
                                        .child(
                                            div()
                                                .w_full()
                                                .debug_selector(|| "menu-shortcuts".into())
                                                .child(
                                                    Button::new("menu-shortcuts", &t)
                                                        .label("Keyboard shortcuts")
                                                        .variant(ButtonVariant::Ghost)
                                                        .full_width(true)
                                                        .on_click(move |_, _window, cx| {
                                                            s_shortcuts.update(cx, |s, cx| {
                                                                s.overlays.retain(|o| {
                                                                    !matches!(
                                                                        o,
                                                                        OverlayLayer::HamburgerMenu
                                                                            | OverlayLayer::ShortcutSheet
                                                                    )
                                                                });
                                                                s.push_overlay(
                                                                    OverlayLayer::ShortcutSheet,
                                                                );
                                                                cx.notify();
                                                            });
                                                        }),
                                                ),
                                        )
                                        .child(
                                            Button::new("menu-settings", &t)
                                                .label("Settings…")
                                                .variant(ButtonVariant::Ghost)
                                                .full_width(true)
                                                .on_click(move |_, window, cx| {
                                                    cb_settings_menu(
                                                        SettingsTab::General,
                                                        window,
                                                        cx,
                                                    );
                                                }),
                                        );

                                    let scrim = div()
                                        .id("hamburger-menu-scrim")
                                        .absolute()
                                        .inset_0()
                                        .occlude()
                                        .on_scroll(|_, _, cx| cx.stop_propagation())
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            move |_, _window, cx| {
                                                s_close.update(cx, |s, cx| {
                                                    s.overlays.retain(|o| {
                                                        !matches!(o, OverlayLayer::HamburgerMenu)
                                                    });
                                                    cx.notify();
                                                });
                                            },
                                        );

                                    el.child(deferred(scrim).with_priority(2)).child(
                                        deferred(
                                            anchored()
                                                .anchor(Anchor::TopRight)
                                                .offset(gpui::point(px(0.0), px(4.0)))
                                                .snap_to_window_with_margin(gpui::Edges::all(
                                                    px(8.0),
                                                ))
                                                .child(menu),
                                        )
                                        .with_priority(3),
                                    )
                                }),
                        ),
                ),
        )
        // Floating async response/change status & failure notices
        .when(
            pending_resp_count > 0 || pending_change_count > 0 || !resp_failures.is_empty(),
            |el| {
                el.child(
                    div()
                        .flex()
                        .flex_col()
                        .items_end()
                        .gap(px(4.0))
                        .mb(px(6.0))
                        .when(pending_resp_count > 0, |el| {
                            let noun = if pending_resp_count == 1 {
                                "response"
                            } else {
                                "responses"
                            };
                            el.child(status_pill(
                                format!("Saving {pending_resp_count} {noun}…"),
                                &t,
                            ))
                        })
                        .when(pending_change_count > 0, |el| {
                            let noun = if pending_change_count == 1 {
                                "change"
                            } else {
                                "changes"
                            };
                            el.child(status_pill(
                                format!("Saving {pending_change_count} {noun}…"),
                                &t,
                            ))
                        })
                        .when(!resp_failures.is_empty(), |el| {
                            el.child(
                                div()
                                    .p(px(8.0))
                                    .rounded(px(6.0))
                                    .bg(Hsla::from(t.surface))
                                    .border_1()
                                    .border_color(Hsla::from(t.hairline))
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.0))
                                    .children(resp_failures.into_iter().enumerate().map(
                                        |(idx, fail)| {
                                            let s_err = store_resp_err.clone();
                                            let key = fail.key.clone();
                                            div()
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .gap(px(8.0))
                                                .text_size(px(12.0))
                                                .text_color(Hsla::from(t.error))
                                                .child(SharedString::from(fail.message))
                                                .child(
                                                    Button::new(("dismiss-resp-err", idx), &t)
                                                        .label("×")
                                                        .size(ButtonSize::Xs)
                                                        .variant(ButtonVariant::Ghost)
                                                        .on_click(move |_, _window, cx| {
                                                            s_err.update(cx, |s, cx| {
                                                                s.pending_responses
                                                                    .dismiss_failure(&key);
                                                                cx.notify();
                                                            });
                                                        }),
                                                )
                                        },
                                    )),
                            )
                        }),
                )
            },
        )
        // Header banners
        .when(signing_in, |el| {
            el.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .mb(px(8.0))
                    .text_size(t.scale.px(12.5))
                    .text_color(Hsla::from(t.text))
                    .child("Waiting for Google sign-in. Closed the browser tab?")
                    .child(
                        Button::new("cancel-signin-btn", &t)
                            .label("Cancel sign-in")
                            .variant(ButtonVariant::Outline)
                            .on_click(move |_, _window, cx| {
                                store_cancel.read(cx).cancel_sign_in();
                                store_cancel.update(cx, |s, cx| {
                                    s.signing_in = false;
                                    cx.notify();
                                });
                            }),
                    ),
            )
        })
        .when_some(active_error, |el, msg| {
            el.child(banner_row(
                "header-error-banner",
                msg,
                true,
                &t,
                has_reopen.then(|| {
                    (
                        "Reopen".to_string(),
                        Rc::new(move |_: &mut Window, cx: &mut App| {
                            store_reopen.update(cx, |s, cx| {
                                if let Some(draft) = s.reopen_draft.take() {
                                    let initial = draft.clone();
                                    s.push_overlay(OverlayLayer::EventForm(
                                        crate::ui::state::FormRequest {
                                            value: draft,
                                            initial,
                                            editing: None,
                                        },
                                    ));
                                    s.write_error = None;
                                    cx.notify();
                                }
                            });
                        }) as Rc<dyn Fn(&mut Window, &mut App)>,
                    )
                }),
                Some(Rc::new(move |_: &mut Window, cx: &mut App| {
                    store_dismiss_err.update(cx, |s, cx| {
                        s.write_error = None;
                        s.error = None;
                        s.sync_error = None;
                        s.reopen_draft = None;
                        cx.notify();
                    });
                })),
            ))
        })
        .when(!reauth.is_empty() && !demo, |el| {
            let msg = reauth_message(&reauth);
            el.child(banner_row(
                "header-reauth-banner",
                msg,
                true,
                &t,
                Some((
                    if busy {
                        "Connecting…".into()
                    } else {
                        "Reconnect".into()
                    },
                    Rc::new(move |_, cx| {
                        store_reauth.update(cx, |s, cx| s.sign_in(cx));
                    }),
                )),
                None,
            ))
        })
        .when(!caldav_reauth.is_empty() && !demo, |el| {
            let msg = caldav_reauth_message(&caldav_reauth);
            el.child(banner_row(
                "header-caldav-reauth-banner",
                msg,
                true,
                &t,
                Some((
                    "Reconnect".into(),
                    Rc::new(move |window, cx| {
                        cb_settings_caldav(SettingsTab::Accounts, window, cx);
                    }),
                )),
                None,
            ))
        })
        .when(tz_change.is_some() && !tz_banner_dismissed, |el| {
            let new_zone = tz_change.unwrap_or_default();
            let msg = tz_change_message(&new_zone, &zone_name);
            el.child(banner_row(
                "header-tz-banner",
                msg,
                true,
                &t,
                Some((
                    if restarting {
                        "Restarting…".into()
                    } else {
                        "Restart".into()
                    },
                    Rc::new(move |window, cx| {
                        cb_restart(window, cx);
                    }),
                )),
                Some(Rc::new(move |window, cx| {
                    cb_dismiss_tz(window, cx);
                })),
            ))
        })
        .when(update.is_some() && !update_banner_dismissed, |el| {
            let upd = update.unwrap();
            let msg = if self_update {
                update_error
                    .clone()
                    .unwrap_or_else(|| format!("OmaCal {} is available.", upd.version))
            } else {
                format!(
                    "OmaCal {} is available. Re-run the install command to update.",
                    upd.version
                )
            };
            el.child(
                div()
                    .id("header-update-banner")
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(10.0))
                    .mb(px(8.0))
                    .px(px(10.0))
                    .py(px(6.0))
                    .rounded(px(6.0))
                    .bg(Hsla::from(with_alpha(t.accent, 0.10)))
                    .border_1()
                    .border_color(Hsla::from(t.hairline))
                    .text_size(t.scale.px(12.5))
                    .text_color(Hsla::from(t.text))
                    .child(div().flex_1().child(SharedString::from(msg)))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .when(self_update, |el| {
                                let cb_upd = cb_update.clone();
                                el.child(
                                    Button::new("update-install-btn", &t)
                                        .label(if update_in_flight {
                                            "Updating…"
                                        } else {
                                            "Update"
                                        })
                                        .variant(ButtonVariant::Primary)
                                        .disabled(update_in_flight)
                                        .on_click(move |_, window, cx| {
                                            cb_upd(window, cx);
                                        }),
                                )
                            })
                            .child(
                                Button::new("update-whats-new-btn", &t)
                                    .label("What's new")
                                    .variant(ButtonVariant::Outline)
                                    .on_click(move |_, window, cx| {
                                        if self_update {
                                            cb_whats_new(window, cx);
                                        } else {
                                            cb_whats_new_pkg(window, cx);
                                        }
                                    }),
                            )
                            .child(
                                Button::new("update-dismiss-btn", &t)
                                    .label("×")
                                    .variant(ButtonVariant::Ghost)
                                    .size(ButtonSize::Xs)
                                    .on_click(move |_, window, cx| {
                                        cb_dismiss_upd(window, cx);
                                    }),
                            ),
                    ),
            )
        })
}

struct TextTooltip {
    text: SharedString,
    tokens: ThemeTokens,
}

impl TextTooltip {
    fn new(text: impl Into<SharedString>, tokens: &ThemeTokens) -> Self {
        Self {
            text: text.into(),
            tokens: tokens.clone(),
        }
    }
}

impl Render for TextTooltip {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(8.0))
            .py(px(4.0))
            .rounded(px(6.0))
            .bg(Hsla::from(self.tokens.surface))
            .border_1()
            .border_color(Hsla::from(self.tokens.hairline))
            .text_size(px(11.5))
            .text_color(Hsla::from(self.tokens.text))
            .child(self.text.clone())
    }
}

fn status_pill(text: String, t: &ThemeTokens) -> impl IntoElement {
    div()
        .px(px(8.0))
        .py(px(4.0))
        .rounded(px(6.0))
        .bg(Hsla::from(t.surface))
        .border_1()
        .border_color(Hsla::from(t.hairline))
        .text_size(px(11.0))
        .text_color(Hsla::from(t.muted))
        .child(SharedString::from(text))
}

fn banner_row(
    id: &'static str,
    text: String,
    is_error: bool,
    t: &ThemeTokens,
    action: Option<(String, UnitCallback)>,
    on_dismiss: Option<UnitCallback>,
) -> impl IntoElement {
    let bg = if is_error {
        t.error_wash()
    } else {
        with_alpha(t.accent, 0.10)
    };
    let fg = if is_error { t.error } else { t.text };

    div()
        .id(id)
        .flex()
        .items_center()
        .justify_between()
        .gap(px(10.0))
        .mb(px(8.0))
        .px(px(10.0))
        .py(px(6.0))
        .rounded(px(6.0))
        .bg(Hsla::from(bg))
        .border_1()
        .border_color(Hsla::from(with_alpha(fg, 0.25)))
        .text_size(t.scale.px(12.5))
        .text_color(Hsla::from(fg))
        .child(div().flex_1().child(SharedString::from(text)))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .when_some(action, |el, (label, cb)| {
                    el.child(
                        Button::new((id, 1usize), t)
                            .label(label)
                            .variant(ButtonVariant::Primary)
                            .on_click(move |_, window, cx| cb(window, cx)),
                    )
                })
                .when_some(on_dismiss, |el, cb| {
                    el.child(
                        Button::new((id, 2usize), t)
                            .label("×")
                            .variant(ButtonVariant::Ghost)
                            .size(ButtonSize::Xs)
                            .on_click(move |_, window, cx| cb(window, cx)),
                    )
                }),
        )
}
