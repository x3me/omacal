use std::rc::Rc;
use std::time::Instant;

use gpui::prelude::FluentBuilder;
use gpui::{
    div, px, App, Context, Decorations, Entity, ExternalPaths, FocusHandle, Focusable,
    FontWeight, Hsla, InteractiveElement, IntoElement, KeyDownEvent, ParentElement,
    PinchEvent, Render, ScrollDelta, ScrollEvent, SharedString, StatefulInteractiveElement,
    Styled, Subscription, Window, WindowControlArea,
};
use jiff::ToSpan;

use crate::backend::settings::{decorated, on_hyprland, Setting, WindowFrame};
use crate::ui::components::is_text_input_focused;
use crate::ui::logic::daylayout::{
    hour_px_after_pinch, hour_px_after_wheel, hour_px_stepped, HOUR_PX_DEFAULT,
};
use crate::ui::logic::eventform::{blank_value_in, pasted_value};
use crate::ui::logic::format::{
    apply_group_refusal, group_index_for_digit_char, is_ics, live_ids, offerable_calendar_id,
    zoned_at,
};
use crate::ui::logic::keyboardnav::{match_shortcut, ShortcutId};
use crate::ui::logic::views::View;
use crate::ui::logic::weekwindow::step_days_in;
use crate::ui::overlays::{
    render_active_overlays, render_login_prompt, render_toasts, schedule_toast_timers, ToastUiState,
};
use crate::ui::state::{CalendarStore, FormRequest, OverlayLayer, SettingsTab, YEAR_MAX, YEAR_MIN};
use crate::ui::theme_gpui::with_alpha;
use crate::ui::views::{render_header, HeaderCallbacks, HeaderUiState};
use crate::{sync_loop, system_theme, update, BackendEvent};

pub fn should_show_linux_csd_fallback(
    is_macos: bool,
    frame: WindowFrame,
    hyprland: bool,
    decorations: Decorations,
) -> bool {
    if is_macos {
        return false;
    }
    decorated(frame, hyprland) && matches!(decorations, Decorations::Client { .. })
}

pub struct OmacalApp {
    pub store: Entity<CalendarStore>,
    header_ui: HeaderUiState,
    toast_ui: ToastUiState,
    focus_handle: FocusHandle,
    last_rem_scale: u32,
    bench_epoch: Option<Instant>,
    bench_printed: bool,
    pinch_start_hour_px: Option<f64>,
    _subscriptions: Vec<Subscription>,
}

impl OmacalApp {
    pub fn new(
        store: Entity<CalendarStore>,
        bench_epoch: Option<Instant>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let initial_scale = store.read(cx).tokens.scale.scale_percent;
        if initial_scale != 100 {
            window.set_rem_size(store.read(cx).tokens.scale.rem_size());
        }

        let backend = store.read(cx).backend.clone();
        if cfg!(target_os = "macos") {
            if let Some(ref b) = backend {
                let scheme = system_theme::from_window_appearance(window.appearance());
                system_theme::changed(b, scheme);
            }
        }

        let state_for_close = backend.as_ref().map(|b| b.state.clone());
        window.on_window_should_close(cx, move |_window, cx| {
            let quit = state_for_close
                .as_ref()
                .is_some_and(|s| s.quit_on_close.load(std::sync::atomic::Ordering::Relaxed));
            if quit {
                cx.quit();
            }
            true
        });

        let store_sub = cx.observe(&store, |this, store, cx| {
            schedule_toast_timers(&store, &mut this.toast_ui, cx);
            cx.notify();
        });

        let focus_store = store.clone();
        let focus_backend = backend.clone();
        let activation_sub = cx.observe_window_activation(window, move |_this, window, cx| {
            let active = window.is_window_active();
            focus_store.update(cx, |s, cx| {
                s.set_window_active(active);
                if active {
                    s.snap_today_if_midnight(crate::now_ms());
                }
                cx.notify();
            });
            if active {
                if let Some(ref b) = focus_backend {
                    sync_loop::request_now(b);
                    update::check_on_focus(b);
                }
                focus_store.update(cx, |s, cx| {
                    s.refresh_palette(cx);
                });
            }
        });

        let appearance_backend = backend;
        let appearance_sub = cx.observe_window_appearance(window, move |_this, window, _cx| {
            if cfg!(target_os = "macos") {
                if let Some(ref b) = appearance_backend {
                    let scheme = system_theme::from_window_appearance(window.appearance());
                    system_theme::changed(b, scheme);
                }
            }
        });

        let focus_handle = cx.focus_handle();
        focus_handle.focus(window, cx);

        Self {
            store,
            header_ui: HeaderUiState::default(),
            toast_ui: ToastUiState::default(),
            focus_handle,
            last_rem_scale: initial_scale,
            bench_epoch,
            bench_printed: false,
            pinch_start_hour_px: None,
            _subscriptions: vec![store_sub, activation_sub, appearance_sub],
        }
    }

    pub fn apply_event(&mut self, event: &BackendEvent, cx: &mut Context<Self>) {
        self.store.update(cx, |s, cx| {
            s.apply_backend_event(event, cx);
        });
    }

    pub fn switch_view(&mut self, next: View, cx: &mut Context<Self>) {
        self.store.update(cx, |s, cx| {
            s.switch_view(next);
            s.load_active_view(cx);
            s.set_setting(Setting::LastView(next.into_default_view()), cx);
            cx.notify();
        });
    }

    pub fn step_period(&mut self, dir: i8, cx: &mut Context<Self>) {
        self.store.update(cx, |s, cx| {
            let tz = s.tz();
            match s.view {
                View::Day => {
                    s.anchor_ms = step_days_in(s.anchor_ms, i64::from(dir), s.hide_weekends, &tz);
                }
                View::Week => {
                    if s.week_starts_today {
                        let span = i64::from(s.week_view_days) * i64::from(dir);
                        s.anchor_ms = step_days_in(s.anchor_ms, span, s.hide_weekends, &tz);
                    } else {
                        let z = zoned_at(s.anchor_ms, &tz);
                        if let Ok(next_d) = z.date().checked_add((7 * i64::from(dir)).days()) {
                            if let Ok(next_z) = next_d.at(0, 0, 0, 0).to_zoned(tz.clone()) {
                                s.anchor_ms = next_z.timestamp().as_millisecond();
                            }
                        }
                    }
                }
                View::Month => {
                    let z = zoned_at(s.anchor_ms, &tz);
                    let total = i32::from(z.year()) * 12 + (i32::from(z.month()) - 1) + i32::from(dir);
                    let ny = total.div_euclid(12) as i16;
                    let nm = (total.rem_euclid(12) + 1) as i8;
                    if let Ok(first) = jiff::civil::Date::new(ny, nm, 1) {
                        let nd = z.day().min(first.days_in_month());
                        if let Ok(d) = jiff::civil::Date::new(ny, nm, nd) {
                            if let Ok(nz) = d.at(0, 0, 0, 0).to_zoned(tz.clone()) {
                                s.anchor_ms = nz.timestamp().as_millisecond();
                            }
                        }
                    }
                }
                View::Year => {
                    s.year_num = (s.year_num + i32::from(dir)).clamp(YEAR_MIN, YEAR_MAX);
                }
                View::BigYear => {
                    s.big_year_num = (s.big_year_num + i32::from(dir)).clamp(YEAR_MIN, YEAR_MAX);
                }
            }
            s.load_active_view(cx);
            cx.notify();
        });
    }

    pub fn go_today(&mut self, cx: &mut Context<Self>) {
        self.store.update(cx, |s, cx| {
            s.go_today(crate::now_ms());
            s.load_active_view(cx);
            cx.notify();
        });
    }

    pub fn toggle_list_mode(&mut self, cx: &mut Context<Self>) {
        self.store.update(cx, |s, cx| {
            if s.toggle_filmstrip() {
                let on = s.filmstrip_mode;
                s.set_setting(Setting::ListMode(on), cx);
                cx.notify();
            }
        });
    }

    pub fn toggle_tasks(&mut self, cx: &mut Context<Self>) {
        self.store.update(cx, |s, cx| {
            s.tasks_open = !s.tasks_open;
            s.overlays
                .retain(|o| !matches!(o, OverlayLayer::HamburgerMenu));
            cx.notify();
        });
    }

    pub fn open_quick_add(&mut self, cx: &mut Context<Self>) {
        self.store.update(cx, |s, cx| {
            let now_ms = crate::now_ms();
            s.push_overlay(OverlayLayer::QuickEventModal {
                now_ms,
                anchor_day_ms: s.anchor_ms,
            });
            cx.notify();
        });
    }

    pub fn open_search(&mut self, cx: &mut Context<Self>) {
        self.store.update(cx, |s, cx| {
            s.push_overlay(OverlayLayer::SearchOverlay);
            cx.notify();
        });
    }

    pub fn open_settings(&mut self, tab: SettingsTab, cx: &mut Context<Self>) {
        self.store.update(cx, |s, cx| {
            s.overlays
                .retain(|o| !matches!(o, OverlayLayer::HamburgerMenu));
            s.push_overlay(OverlayLayer::SettingsModal(tab));
            cx.notify();
        });
    }

    pub fn open_new_event(&mut self, cx: &mut Context<Self>) {
        self.store.update(cx, |s, cx| {
            let cal_id = offerable_calendar_id(s.default_calendar_id, &s.calendars);
            let tz = s.tz();
            let val = blank_value_in(
                crate::now_ms(),
                cal_id,
                Some(s.anchor_ms),
                Some(i64::from(s.default_event_duration_minutes)),
                &tz,
            );
            let initial = val.clone();
            s.push_overlay(OverlayLayer::EventForm(FormRequest {
                value: val,
                initial,
                editing: None,
            }));
            cx.notify();
        });
    }

    pub fn paste_copied(&mut self, cx: &mut Context<Self>) {
        self.store.update(cx, |s, cx| {
            let Some(copied) = s.copied_event.clone() else {
                return;
            };
            let cal_id = offerable_calendar_id(
                copied.calendar_id.or(s.default_calendar_id),
                &s.calendars,
            );
            let tz = s.tz();
            let blank = blank_value_in(
                crate::now_ms(),
                cal_id,
                Some(s.anchor_ms),
                Some(i64::from(s.default_event_duration_minutes)),
                &tz,
            );
            let val = pasted_value(&copied, &blank);
            let initial = val.clone();
            s.push_overlay(OverlayLayer::EventForm(FormRequest {
                value: val,
                initial,
                editing: None,
            }));
            cx.notify();
        });
    }

    pub fn apply_group(&mut self, idx: usize, cx: &mut Context<Self>) {
        self.store.update(cx, |s, cx| {
            let Some(group) = s.calendar_groups.get(idx).cloned() else {
                return;
            };
            if let Some(msg) = apply_group_refusal(&group, &s.calendars) {
                s.error = Some(msg.into());
                cx.notify();
                return;
            }
            let ids = live_ids(&group, &s.calendars);
            s.set_calendars_shown(ids, cx);
        });
    }

    fn apply_zoom_step(&mut self, dir: Option<i8>, cx: &mut Context<Self>) {
        self.store.update(cx, |s, cx| {
            if !matches!(s.view, View::Day | View::Week) || s.filmstrip_mode {
                return;
            }
            let next = match dir {
                None => HOUR_PX_DEFAULT,
                Some(d) => hour_px_stepped(s.hour_px, d),
            };
            s.hour_px = next;
            s.set_setting(Setting::HourHeight(next.round() as i64), cx);
            cx.notify();
        });
    }

    fn open_whats_new(&mut self, cx: &mut Context<Self>) {
        let backend = self.store.read(cx).backend.clone();
        if let Some(b) = backend {
            if let Err(e) = update::open_latest_release(&b.state) {
                self.store.update(cx, |s, cx| {
                    s.error = Some(e);
                    cx.notify();
                });
            }
        }
    }

    fn run_self_update(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.store.read(cx).backend.clone() else {
            return;
        };
        self.header_ui.update_in_flight = true;
        self.header_ui.update_error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = update::install_update(&backend).await;
            let _ = this.update(cx, |app, cx| {
                if let Err(e) = res {
                    app.header_ui.update_in_flight = false;
                    app.header_ui.update_error = Some(e);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn handle_key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let m = &ev.keystroke.modifiers;
        let secondary = m.secondary(cx);
        let key_lower = ev.keystroke.key.to_lowercase();
        let has_overlays = self.store.read(cx).has_overlays();

        // Modal Escape stack: close one topmost layer per Escape keystroke.
        if key_lower == "escape" && !secondary && !m.control && !m.alt {
            if self.header_ui.connect_menu_open {
                self.header_ui.connect_menu_open = false;
                cx.notify();
                cx.stop_propagation();
                return;
            }
            let popped = self.store.update(cx, |s, cx| {
                let p = s.pop_top_overlay();
                if p.is_some() {
                    cx.notify();
                }
                p
            });
            if popped.is_some() {
                cx.stop_propagation();
                return;
            }
        }

        // Global Cmd/Ctrl + , (Settings)
        if secondary && !m.alt && !m.shift && key_lower == "," {
            if !has_overlays {
                self.open_settings(SettingsTab::General, cx);
            }
            cx.stop_propagation();
            return;
        }

        // Global Cmd/Ctrl + K or Cmd/Ctrl + Shift + P (Command Palette)
        if secondary
            && !m.alt
            && ((key_lower == "k" && !m.shift) || (key_lower == "p" && m.shift))
        {
            let palette_open = self
                .store
                .read(cx)
                .overlays
                .iter()
                .any(|o| matches!(o, OverlayLayer::CommandPalette));
            if palette_open {
                self.store.update(cx, |s, cx| {
                    s.overlays
                        .retain(|o| !matches!(o, OverlayLayer::CommandPalette));
                    cx.notify();
                });
                cx.stop_propagation();
                return;
            } else if !has_overlays {
                self.store.update(cx, |s, cx| {
                    s.push_overlay(OverlayLayer::CommandPalette);
                    cx.notify();
                });
                cx.stop_propagation();
                return;
            }
        }

        // Global Cmd/Ctrl + F (Search)
        if secondary && !m.alt && !m.shift && key_lower == "f" {
            if !has_overlays {
                self.open_search(cx);
            }
            cx.stop_propagation();
            return;
        }

        // Do not intercept bare typing or paste/navigation while inside a TextInput / TextArea.
        if is_text_input_focused(window, cx) {
            return;
        }

        // Cmd/Ctrl + V (Paste copied event)
        if secondary && !m.alt && !m.shift && key_lower == "v" {
            if !has_overlays && self.store.read(cx).copied_event.is_some() {
                self.paste_copied(cx);
                cx.stop_propagation();
            }
            return;
        }

        // Cmd/Ctrl + 1..9 (Calendar groups)
        if secondary && !m.alt && !m.shift {
            if let Some(idx) = group_index_for_digit_char(&key_lower) {
                if !has_overlays && idx < self.store.read(cx).calendar_groups.len() {
                    self.apply_group(idx, cx);
                    cx.stop_propagation();
                }
                return;
            }
        }

        // Cmd/Ctrl + = / + / - / 0 (Grid vertical zoom)
        if secondary && !m.alt && matches!(key_lower.as_str(), "=" | "+" | "-" | "0") {
            let dir = match key_lower.as_str() {
                "-" => Some(-1),
                "0" => None,
                _ => Some(1),
            };
            self.apply_zoom_step(dir, cx);
            cx.stop_propagation();
            return;
        }

        if secondary || m.control || m.alt || m.platform {
            return;
        }

        if has_overlays {
            return;
        }

        let code_guess = "";
        let key_str = ev.keystroke.key_char.as_deref().unwrap_or(&ev.keystroke.key);
        let Some(hit) = match_shortcut(key_str, code_guess)
            .or_else(|| match_shortcut(&ev.keystroke.key, code_guess))
        else {
            return;
        };

        match hit.id {
            ShortcutId::Day => self.switch_view(View::Day, cx),
            ShortcutId::Week => self.switch_view(View::Week, cx),
            ShortcutId::Month => self.switch_view(View::Month, cx),
            ShortcutId::Year => self.switch_view(View::Year, cx),
            ShortcutId::BigYear => self.switch_view(View::BigYear, cx),
            ShortcutId::Prev => self.step_period(-1, cx),
            ShortcutId::Next => self.step_period(1, cx),
            ShortcutId::Today => self.go_today(cx),
            ShortcutId::List => self.toggle_list_mode(cx),
            ShortcutId::Tasks => self.toggle_tasks(cx),
            ShortcutId::QuickCreate => self.open_quick_add(cx),
            ShortcutId::Search => self.open_search(cx),
            ShortcutId::Create => self.open_new_event(cx),
            ShortcutId::About => self.open_settings(SettingsTab::About, cx),
            ShortcutId::Help => {
                self.store.update(cx, |s, cx| {
                    s.push_overlay(OverlayLayer::ShortcutSheet);
                    cx.notify();
                });
            }
            ShortcutId::Fullscreen => {
                window.toggle_fullscreen();
            }
            // Day/Event cursor keys handled in M4 views + App cursor extension
            ShortcutId::PrevDay
            | ShortcutId::NextDay
            | ShortcutId::PrevEvent
            | ShortcutId::NextEvent
            | ShortcutId::OpenSelected
            | ShortcutId::DeleteSelected => {}
        }
        cx.stop_propagation();
    }

    fn maybe_record_startup_bench(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.bench_printed {
            return;
        }
        let Some(epoch) = self.bench_epoch else {
            return;
        };
        let s = self.store.read(cx);
        let ready = match s.view {
            View::Day | View::Week => s.week.is_some(),
            View::Month => s.month.is_some(),
            View::Year => s.year.is_some(),
            View::BigYear => s.big_year.is_some(),
        };
        if ready {
            self.bench_printed = true;
            window.on_next_frame(move |_window, _cx| {
                println!("OMACAL_BENCH_STARTUP_MS={:.2}", epoch.elapsed().as_secs_f64() * 1000.0);
            });
        }
    }
}

impl Focusable for OmacalApp {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for OmacalApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.maybe_record_startup_bench(window, cx);

        let scale_pct = self.store.read(cx).tokens.scale.scale_percent;
        if scale_pct != self.last_rem_scale {
            self.last_rem_scale = scale_pct;
            window.set_rem_size(self.store.read(cx).tokens.scale.rem_size());
        }

        let (
            t,
            view,
            filmstrip,
            tasks_open,
            tasks_width,
            tasks_count,
            frame,
            hour_px,
            anchor_date,
            active_summary,
        ) = {
            let snap = self.store.read(cx);
            let t = snap.tokens.clone();
            let view = snap.view;
            let filmstrip = snap.filmstrip_mode;
            let tasks_open = snap.tasks_open;
            let tasks_width = snap.tasks_width as f32;
            let tasks_count = snap.tasks.len();
            let frame = snap
                .settings
                .as_ref()
                .and_then(|s| s.window_frame)
                .unwrap_or(WindowFrame::Auto);
            let hour_px = snap.hour_px;
            let anchor_date = zoned_at(snap.anchor_ms, &snap.tz()).date().to_string();
            let active_summary = match view {
                View::Day | View::Week => {
                    let count = snap
                        .effective_week()
                        .map(|w| w.days.iter().map(|d| d.events.len()).sum::<usize>())
                        .unwrap_or(0);
                    format!(
                        "{} {} · {count} events loaded",
                        view.label(),
                        if filmstrip { "(List)" } else { "(Grid)" }
                    )
                }
                View::Month => {
                    let count = snap
                        .effective_month()
                        .map(|m| {
                            m.rows
                                .iter()
                                .map(|r| {
                                    r.bar_events.len()
                                        + r.cells.iter().map(|c| c.timed.len()).sum::<usize>()
                                })
                                .sum::<usize>()
                        })
                        .unwrap_or(0);
                    format!(
                        "Month {} · {count} events loaded",
                        if filmstrip { "(List)" } else { "(Grid)" }
                    )
                }
                View::Year => format!("Year {}", snap.year_num),
                View::BigYear => format!("Big Year {}", snap.big_year_num),
            };
            (
                t,
                view,
                filmstrip,
                tasks_open,
                tasks_width,
                tasks_count,
                frame,
                hour_px,
                anchor_date,
                active_summary,
            )
        };
        let show_csd = should_show_linux_csd_fallback(
            cfg!(target_os = "macos"),
            frame,
            on_hyprland(),
            window.window_decorations(),
        );
        let _ = (view, filmstrip);

        let entity_for_cb = cx.entity();
        let callbacks = HeaderCallbacks {
            on_step: {
                let e = entity_for_cb.clone();
                Rc::new(move |dir, _w, cx| e.update(cx, |app, cx| app.step_period(dir, cx)))
            },
            on_today: {
                let e = entity_for_cb.clone();
                Rc::new(move |_w, cx| e.update(cx, |app, cx| app.go_today(cx)))
            },
            on_pick_view: {
                let e = entity_for_cb.clone();
                Rc::new(move |v, _w, cx| e.update(cx, |app, cx| app.switch_view(v, cx)))
            },
            on_toggle_list: {
                let e = entity_for_cb.clone();
                Rc::new(move |_w, cx| e.update(cx, |app, cx| app.toggle_list_mode(cx)))
            },
            on_quick_add: {
                let e = entity_for_cb.clone();
                Rc::new(move |_w, cx| e.update(cx, |app, cx| app.open_quick_add(cx)))
            },
            on_search: {
                let e = entity_for_cb.clone();
                Rc::new(move |_w, cx| e.update(cx, |app, cx| app.open_search(cx)))
            },
            on_open_tasks: {
                let e = entity_for_cb.clone();
                Rc::new(move |_w, cx| e.update(cx, |app, cx| app.toggle_tasks(cx)))
            },
            on_open_settings: {
                let e = entity_for_cb.clone();
                Rc::new(move |tab, _w, cx| e.update(cx, |app, cx| app.open_settings(tab, cx)))
            },
            on_whats_new: {
                let e = entity_for_cb.clone();
                Rc::new(move |_w, cx| e.update(cx, |app, cx| app.open_whats_new(cx)))
            },
            on_update: {
                let e = entity_for_cb.clone();
                Rc::new(move |_w, cx| e.update(cx, |app, cx| app.run_self_update(cx)))
            },
            on_toggle_connect_menu: {
                let e = entity_for_cb.clone();
                Rc::new(move |_w, cx| {
                    e.update(cx, |app, cx| {
                        app.header_ui.connect_menu_open = !app.header_ui.connect_menu_open;
                        cx.notify();
                    });
                })
            },
            on_close_connect_menu: {
                let e = entity_for_cb.clone();
                Rc::new(move |_w, cx| {
                    e.update(cx, |app, cx| {
                        app.header_ui.connect_menu_open = false;
                        cx.notify();
                    });
                })
            },
            on_dismiss_tz: {
                let e = entity_for_cb.clone();
                Rc::new(move |_w, cx| {
                    e.update(cx, |app, cx| {
                        app.header_ui.tz_banner_dismissed = true;
                        cx.notify();
                    });
                })
            },
            on_dismiss_update: {
                let e = entity_for_cb.clone();
                Rc::new(move |_w, cx| {
                    e.update(cx, |app, cx| {
                        app.header_ui.update_banner_dismissed = true;
                        cx.notify();
                    });
                })
            },
            on_restart: {
                let e = entity_for_cb.clone();
                Rc::new(move |_w, cx| {
                    e.update(cx, |app, cx| {
                        app.header_ui.restarting = true;
                        app.store.read(cx).restart_app();
                        cx.notify();
                    });
                })
            },
        };

        let header_el = render_header(&self.store, &mut self.header_ui, &callbacks, window, cx);
        let overlays_el = render_active_overlays(&self.store, window, cx);
        let login_prompt_el = render_login_prompt(&self.store, &t, window, cx);
        let toast_el = render_toasts(
            &self.store,
            &t,
            {
                let e = entity_for_cb;
                move |id, hovered, cx| {
                    e.update(cx, |app, cx| {
                        if hovered {
                            app.toast_ui.hovered_ids.insert(id);
                        } else {
                            app.toast_ui.hovered_ids.remove(&id);
                            schedule_toast_timers(&app.store, &mut app.toast_ui, cx);
                        }
                    });
                }
            },
            window,
            cx,
        );

        let store_drop = self.store.clone();
        let store_csd_close = self.store.clone();

        div()
            .id("omacal-app-root")
            .track_focus(&self.focus_handle)
            .size_full()
            .flex()
            .flex_col()
            .bg(Hsla::from(t.calendar_canvas))
            .text_color(Hsla::from(t.text))
            .on_key_down(cx.listener(Self::handle_key_down))
            .on_scroll(cx.listener(|this, ev: &ScrollEvent, _window, cx| {
                let m = &ev.modifiers;
                if m.secondary(cx) {
                    let dy = match ev.delta {
                        ScrollDelta::Pixels(p) => f32::from(p.y) as f64,
                        ScrollDelta::Lines(l) => f64::from(l.y) * 24.0,
                    };
                    this.store.update(cx, |s, cx| {
                        if matches!(s.view, View::Day | View::Week) && !s.filmstrip_mode {
                            s.hour_px = hour_px_after_wheel(s.hour_px, -dy);
                            s.set_setting(Setting::HourHeight(s.hour_px.round() as i64), cx);
                            cx.notify();
                        }
                    });
                }
            }))
            .on_pinch(cx.listener(|this, ev: &PinchEvent, _window, cx| {
                let is_grid = {
                    let s = this.store.read(cx);
                    matches!(s.view, View::Day | View::Week) && !s.filmstrip_mode
                };
                if !is_grid {
                    return;
                }
                match ev.phase {
                    gpui::TouchPhase::Started => {
                        this.pinch_start_hour_px = Some(this.store.read(cx).hour_px);
                    }
                    gpui::TouchPhase::Moved => {
                        let base = this
                            .pinch_start_hour_px
                            .unwrap_or_else(|| this.store.read(cx).hour_px);
                        let next = hour_px_after_pinch(base, 1.0 + f64::from(ev.delta));
                        this.store.update(cx, |s, cx| {
                            s.hour_px = next;
                            cx.notify();
                        });
                    }
                    gpui::TouchPhase::Ended => {
                        this.pinch_start_hour_px = None;
                        this.store.update(cx, |s, cx| {
                            s.set_setting(Setting::HourHeight(s.hour_px.round() as i64), cx);
                        });
                    }
                    gpui::TouchPhase::Cancelled => {
                        if let Some(orig) = this.pinch_start_hour_px.take() {
                            this.store.update(cx, |s, cx| {
                                s.hour_px = orig;
                                cx.notify();
                            });
                        }
                    }
                }
            }))
            .on_drop::<ExternalPaths>(move |paths: &ExternalPaths, _window, cx| {
                for p in paths.paths() {
                    let s_path = p.to_string_lossy().to_string();
                    if is_ics(&s_path) {
                        store_drop.update(cx, |s, cx| s.open_ics(s_path.clone(), cx));
                        break;
                    }
                }
            })
            // Minimal Linux CSD fallback titlebar only when WindowDecorations::Server fell back to Client
            .when(show_csd, |el| {
                el.child(
                    div()
                        .id("linux-csd-bar")
                        .w_full()
                        .h(px(28.0))
                        .px(px(12.0))
                        .flex()
                        .items_center()
                        .justify_between()
                        .bg(Hsla::from(t.surface))
                        .border_b_1()
                        .border_color(Hsla::from(t.hairline))
                        .window_control_area(WindowControlArea::Drag)
                        .child(
                            div()
                                .text_size(px(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(Hsla::from(t.muted))
                                .window_control_area(WindowControlArea::Drag)
                                .child("OmaCal"),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .id("csd-min")
                                        .px(px(6.0))
                                        .py(px(2.0))
                                        .rounded(px(4.0))
                                        .cursor_pointer()
                                        .text_size(px(12.0))
                                        .text_color(Hsla::from(t.muted))
                                        .hover(|s| s.bg(Hsla::from(with_alpha(t.text, 0.08))).text_color(Hsla::from(t.text)))
                                        .on_click(|_, window, _| window.minimize_window())
                                        .child("−"),
                                )
                                .child(
                                    div()
                                        .id("csd-max")
                                        .px(px(6.0))
                                        .py(px(2.0))
                                        .rounded(px(4.0))
                                        .cursor_pointer()
                                        .text_size(px(12.0))
                                        .text_color(Hsla::from(t.muted))
                                        .hover(|s| s.bg(Hsla::from(with_alpha(t.text, 0.08))).text_color(Hsla::from(t.text)))
                                        .on_click(|_, window, _| window.zoom_window())
                                        .child("□"),
                                )
                                .child(
                                    div()
                                        .id("csd-close")
                                        .px(px(6.0))
                                        .py(px(2.0))
                                        .rounded(px(4.0))
                                        .cursor_pointer()
                                        .text_size(px(12.0))
                                        .text_color(Hsla::from(t.muted))
                                        .hover(|s| s.bg(Hsla::from(with_alpha(t.error, 0.18))).text_color(Hsla::from(t.error)))
                                        .on_click(move |_, window, cx| {
                                            let quit = store_csd_close
                                                .read(cx)
                                                .backend
                                                .as_ref()
                                                .is_some_and(|b| {
                                                    b.state
                                                        .quit_on_close
                                                        .load(std::sync::atomic::Ordering::Relaxed)
                                                });
                                            window.remove_window();
                                            if quit {
                                                cx.quit();
                                            }
                                        })
                                        .child("×"),
                                ),
                        ),
                )
            })
            // Main content area with 16px horizontal gutter matching App.svelte
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .px(t.scale.px(16.0))
                    .pb(t.scale.px(12.0))
                    .flex()
                    .flex_col()
                    .child(header_el)
                    .child(
                        div()
                            .id("main-workspace-slots")
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .flex()
                            .flex_row()
                            .gap(t.scale.px(12.0))
                            // M5 TasksSidebar slot
                            .when(tasks_open, |el| {
                                el.child(
                                    div()
                                        .id("tasks-sidebar-slot")
                                        .w(t.scale.px(tasks_width))
                                        .h_full()
                                        .rounded(px(8.0))
                                        .bg(Hsla::from(with_alpha(t.surface, 0.6)))
                                        .border_1()
                                        .border_color(Hsla::from(t.hairline))
                                        .p(px(12.0))
                                        .flex()
                                        .flex_col()
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .text_size(t.scale.px(13.0))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(Hsla::from(t.text))
                                                .child("Tasks"),
                                        )
                                        .child(
                                            div()
                                                .text_size(t.scale.px(12.0))
                                                .text_color(Hsla::from(t.muted))
                                                .child(SharedString::from(format!(
                                                    "{tasks_count} open tasks"
                                                ))),
                                        ),
                                )
                            })
                            // M4 ActiveView slot
                            .child(
                                div()
                                    .id("active-view-slot")
                                    .flex_1()
                                    .min_w_0()
                                    .h_full()
                                    .rounded(px(8.0))
                                    .border_1()
                                    .border_color(Hsla::from(t.hairline))
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .justify_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .text_size(t.scale.px(15.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(Hsla::from(t.text))
                                            .child(SharedString::from(active_summary)),
                                    )
                                    .child(
                                        div()
                                            .text_size(t.scale.px(12.0))
                                            .text_color(Hsla::from(t.muted))
                                            .child(SharedString::from(format!(
                                                "Hour height: {:.0}px · Anchor: {}",
                                                hour_px, anchor_date
                                            ))),
                                    ),
                            ),
                    ),
            )
            .child(overlays_el)
            .child(login_prompt_el)
            .child(toast_el)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_csd_fallback_decision_matrix() {
        // Never on macOS
        assert!(!should_show_linux_csd_fallback(
            true,
            WindowFrame::Shown,
            false,
            Decorations::Client {
                tiling: Default::default(),
            }
        ));
        // Never on Hyprland Auto or Hidden
        assert!(!should_show_linux_csd_fallback(
            false,
            WindowFrame::Auto,
            true,
            Decorations::Client {
                tiling: Default::default(),
            }
        ));
        assert!(!should_show_linux_csd_fallback(
            false,
            WindowFrame::Hidden,
            false,
            Decorations::Client {
                tiling: Default::default(),
            }
        ));
        // Server decorations need no CSD fallback
        assert!(!should_show_linux_csd_fallback(
            false,
            WindowFrame::Shown,
            false,
            Decorations::Server
        ));
        // Shown (or non-Hyprland Auto) falling back to Client decorations shows minimal CSD bar
        assert!(should_show_linux_csd_fallback(
            false,
            WindowFrame::Shown,
            false,
            Decorations::Client {
                tiling: Default::default(),
            }
        ));
        assert!(should_show_linux_csd_fallback(
            false,
            WindowFrame::Auto,
            false,
            Decorations::Client {
                tiling: Default::default(),
            }
        ));
    }
}
