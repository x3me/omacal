use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::prelude::FluentBuilder;
use gpui::{
    div, px, App, Bounds, Context, FocusHandle, Focusable, FontWeight, Hsla,
    InteractiveElement, IntoElement, KeyDownEvent, ParentElement, Pixels, Render, SharedString,
    StatefulInteractiveElement, Styled, Subscription, Window, WindowBackgroundAppearance,
    WindowBounds, WindowDecorations, WindowKind, WindowOptions,
};

use crate::backend::settings::{Setting, TimeFormat};
use crate::backend::theme::Palette;
use crate::backend::upcoming::{Feed, FeedEvent, FeedPanel};
use crate::ui::components::{Button, ButtonSize, ButtonVariant};
use crate::ui::logic::format::{format_date_with_weekday, zoned_at};
use crate::ui::logic::timeline::{
    agenda_sections, current_clock, joinable, layout, progress, unique_all_day, visible_range,
    AgendaSectionKind,
};
use crate::ui::theme_gpui::{
    color_mix_srgb, parse_hex_rgba, with_alpha, ThemeAppearanceConfig, ThemeTokens,
};
use crate::BackendHandle;

pub const MENUBAR_POPUP_WIDTH: f32 = 420.0;
pub const MENUBAR_POPUP_HEIGHT: f32 = 600.0;
pub const POPUP_REOPEN_COOLDOWN: Duration = Duration::from_millis(250);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PopupToggleAction {
    Close,
    Suppress,
    Open,
}

/// Prevents the macOS `NonactivatingPanel` `mouseDown`-blur / `mouseUp`-reopen
/// race when clicking the tray icon while the popup is open.
#[derive(Debug)]
pub struct PopupToggleGuard {
    last_closed_at: Option<Instant>,
    reopen_cooldown: Duration,
}

impl Default for PopupToggleGuard {
    fn default() -> Self {
        Self::new(POPUP_REOPEN_COOLDOWN)
    }
}

impl PopupToggleGuard {
    pub fn new(reopen_cooldown: Duration) -> Self {
        Self {
            last_closed_at: None,
            reopen_cooldown,
        }
    }

    pub fn decide(&mut self, now: Instant, window_alive: bool) -> PopupToggleAction {
        if window_alive {
            self.last_closed_at = Some(now);
            PopupToggleAction::Close
        } else if self
            .last_closed_at
            .is_some_and(|closed| now.saturating_duration_since(closed) < self.reopen_cooldown)
        {
            PopupToggleAction::Suppress
        } else {
            PopupToggleAction::Open
        }
    }

    pub fn mark_closed(&mut self, now: Instant) {
        self.last_closed_at = Some(now);
    }

    pub fn last_closed_at(&self) -> Option<Instant> {
        self.last_closed_at
    }
}

pub fn menubar_window_options(bounds: Bounds<Pixels>) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: None,
        focus: true,
        show: true,
        kind: WindowKind::PopUp,
        is_movable: false,
        window_background: WindowBackgroundAppearance::Opaque,
        window_decorations: Some(WindowDecorations::Client),
        app_id: Some("com.omacal.app".into()),
        ..Default::default()
    }
}

type CloseHandler = Rc<dyn Fn(&mut Window, &mut App)>;

pub struct MenubarPopup {
    backend: Option<BackendHandle>,
    feed: Option<Feed>,
    now_ms: i64,
    earlier_open: bool,
    tokens: ThemeTokens,
    use_omarchy_font: bool,
    omarchy_font: Option<String>,
    error: Option<String>,
    visible: bool,
    focus_handle: FocusHandle,
    guard: Option<Rc<RefCell<PopupToggleGuard>>>,
    on_close_override: Option<CloseHandler>,
    _subscriptions: Vec<Subscription>,
}

impl MenubarPopup {
    pub fn new(
        backend: Option<BackendHandle>,
        palette: Palette,
        guard: Option<Rc<RefCell<PopupToggleGuard>>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut popup = Self::new_inner(backend, None, palette, crate::now_ms(), guard, window, cx);
        popup.refresh(cx);
        popup.spawn_visible_timers(cx);
        popup
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new_with_feed(
        backend: Option<BackendHandle>,
        feed: Feed,
        palette: Palette,
        now_ms: i64,
        guard: Option<Rc<RefCell<PopupToggleGuard>>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let popup =
            Self::new_inner(backend, Some(feed), palette, now_ms, guard, window, cx);
        popup.spawn_visible_timers(cx);
        popup
    }

    fn new_inner(
        backend: Option<BackendHandle>,
        feed: Option<Feed>,
        palette: Palette,
        now_ms: i64,
        guard: Option<Rc<RefCell<PopupToggleGuard>>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus_handle = cx.focus_handle();
        focus_handle.focus(window, cx);

        let guard_blur = guard.clone();
        let activation_sub = cx.observe_window_activation(window, move |this, window, cx| {
            let active = window.is_window_active();
            this.visible = active;
            if active {
                this.now_ms = crate::now_ms();
                this.refresh(cx);
            } else {
                if let Some(ref g) = guard_blur {
                    g.borrow_mut().mark_closed(Instant::now());
                }
                if let Some(ref cb) = this.on_close_override {
                    let cb = cb.clone();
                    cb(window, cx);
                } else {
                    window.remove_window();
                }
            }
        });

        let tokens = ThemeTokens::from_palette(&palette, ThemeAppearanceConfig::default());
        let mut popup = Self {
            backend,
            feed,
            now_ms,
            earlier_open: false,
            tokens,
            use_omarchy_font: false,
            omarchy_font: None,
            error: None,
            visible: true,
            focus_handle,
            guard,
            on_close_override: None,
            _subscriptions: vec![activation_sub],
        };
        popup.refresh_font(cx);
        popup
    }

    pub fn on_close(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_close_override = Some(Rc::new(handler));
        self
    }

    pub fn set_palette(&mut self, palette: Palette, cx: &mut Context<Self>) {
        self.tokens = ThemeTokens::from_palette(&palette, ThemeAppearanceConfig::default());
        cx.notify();
    }

    pub fn set_feed(&mut self, feed: Feed, now_ms: i64, cx: &mut Context<Self>) {
        self.feed = Some(feed);
        self.now_ms = now_ms;
        self.error = None;
        cx.notify();
    }

    pub fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
    }

    pub fn is_visible(&self) -> bool {
        self.visible
    }

    pub fn is_day_view(&self) -> bool {
        self.feed
            .as_ref()
            .and_then(|f| f.panel.as_ref())
            .is_some_and(|p| p.day_view)
    }

    pub fn is_truncated(&self) -> bool {
        self.feed
            .as_ref()
            .and_then(|f| f.panel.as_ref())
            .is_some_and(|p| p.truncated)
    }

    pub fn is_earlier_open(&self) -> bool {
        self.earlier_open
    }

    pub fn toggle_earlier(&mut self, cx: &mut Context<Self>) {
        self.earlier_open = !self.earlier_open;
        cx.notify();
    }

    pub fn has_join_banner(&self) -> bool {
        self.joinable_event().is_some()
    }

    pub fn section_titles(&self) -> Vec<String> {
        let Some(feed) = &self.feed else {
            return Vec::new();
        };
        let Some(panel) = &feed.panel else {
            return Vec::new();
        };
        agenda_sections(panel, self.now_ms, self.earlier_open, feed.combine_identical_events)
            .into_iter()
            .map(|s| s.title)
            .collect()
    }

    pub fn timeline_block_count(&self) -> usize {
        let Some(panel) = self.feed.as_ref().and_then(|f| f.panel.as_ref()) else {
            return 0;
        };
        let (start, end) = visible_range(panel);
        layout(&unique_all_day(&panel.events), start, end, 24 * 60_000).len()
    }

    pub fn due_task_count(&self) -> usize {
        self.feed.as_ref().map_or(0, |f| f.tasks.len())
    }

    fn joinable_event(&self) -> Option<FeedEvent> {
        let feed = self.feed.as_ref()?;
        let mins = feed.panel.as_ref().map_or(5, |p| p.join_minutes);
        joinable(&feed.events, self.now_ms, mins).cloned()
    }

    pub fn set_omarchy_font(
        &mut self,
        use_font: bool,
        font: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.use_omarchy_font = use_font;
        self.omarchy_font = font;
        cx.notify();
    }

    pub fn active_omarchy_font(&self) -> Option<&str> {
        self.omarchy_font.as_deref().filter(|_| self.use_omarchy_font)
    }

    pub fn refresh_font(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.backend.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let res = backend
                .run(|state| async move {
                    let on = crate::settings::use_omarchy_font(&state.pool).await;
                    let font = if on {
                        crate::font::get_omarchy_font(&state).await.ok().flatten()
                    } else {
                        None
                    };
                    Ok::<_, String>((on, font))
                })
                .await;
            let _ = this.update(cx, |popup, cx| {
                if let Ok((on, font)) = res {
                    popup.use_omarchy_font = on;
                    popup.omarchy_font = font;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.refresh_font(cx);
        let Some(backend) = self.backend.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let res = backend
                .run(|state| async move { crate::menubar::menubar_feed(&state).await })
                .await;
            let _ = this.update(cx, |popup, cx| {
                match res {
                    Ok(feed) => {
                        popup.feed = Some(feed);
                        popup.now_ms = crate::now_ms();
                        popup.error = None;
                    }
                    Err(e) => popup.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn change_view(&mut self, day_view: bool, cx: &mut Context<Self>) {
        if let Some(ref mut feed) = self.feed {
            if let Some(ref mut panel) = feed.panel {
                panel.day_view = day_view;
            }
        }
        cx.notify();
        let Some(backend) = self.backend.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let b = backend.clone();
            let res = backend
                .run(move |_| async move {
                    crate::settings::set_setting(&b, Setting::MenubarDayView(day_view)).await
                })
                .await;
            let _ = this.update(cx, |popup, cx| {
                match res {
                    Ok(_) => popup.refresh(cx),
                    Err(e) => {
                        popup.error = Some(e);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub fn timer_tick(&mut self, refresh_feed: bool, cx: &mut Context<Self>) {
        if !self.visible {
            return;
        }
        self.now_ms = crate::now_ms();
        if refresh_feed {
            self.refresh(cx);
        } else {
            cx.notify();
        }
    }

    fn spawn_visible_timers(&self, cx: &mut Context<Self>) {
        let weak = cx.weak_entity();
        let exec = cx.background_executor().clone();
        cx.spawn(async move |_this, cx| {
            let mut ticks = 0u32;
            loop {
                exec.timer(Duration::from_secs(1)).await;
                ticks = (ticks + 1) % 15;
                let keep_going = weak.update(cx, |popup, cx| {
                    popup.timer_tick(ticks == 0, cx);
                });
                if keep_going.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    pub fn close_popup(&self, window: &mut Window, cx: &mut App) {
        if let Some(ref g) = self.guard {
            g.borrow_mut().mark_closed(Instant::now());
        }
        if let Some(ref cb) = self.on_close_override {
            let cb = cb.clone();
            cb(window, cx);
        } else {
            window.remove_window();
        }
    }

    pub fn run_action(&mut self, action: String, window: &mut Window, cx: &mut Context<Self>) {
        if action == "close" {
            self.close_popup(window, cx);
            return;
        }
        let close_after = action != "sync";
        if let Some(backend) = self.backend.clone() {
            let act = action.clone();
            cx.spawn(async move |this, cx| {
                let res = crate::menubar::menubar_action(&backend, act).await;
                let _ = this.update(cx, |popup, cx| {
                    if let Err(e) = res {
                        popup.error = Some(e);
                    } else {
                        popup.error = None;
                    }
                    cx.notify();
                });
            })
            .detach();
        }
        if close_after {
            self.close_popup(window, cx);
        }
    }

    fn panel_tz(panel: Option<&FeedPanel>) -> jiff::tz::TimeZone {
        panel
            .and_then(|p| jiff::tz::TimeZone::get(&p.timezone).ok())
            .unwrap_or_else(jiff::tz::TimeZone::system)
    }

    fn clock_str(&self, ms: i64, panel: Option<&FeedPanel>) -> String {
        match panel {
            Some(p) => current_clock(
                ms,
                p.time_format == TimeFormat::H12,
                p.utc_offset_seconds,
            ),
            None => current_clock(ms, false, 0),
        }
    }

    fn date_key(ms: i64, panel: &FeedPanel) -> String {
        let tz = Self::panel_tz(Some(panel));
        zoned_at(ms, &tz).date().to_string()
    }
}

impl Focusable for MenubarPopup {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for MenubarPopup {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.tokens.clone();
        let panel_opt = self.feed.as_ref().and_then(|f| f.panel.clone());
        let day_view = panel_opt.as_ref().is_some_and(|p| p.day_view);
        let truncated = panel_opt.as_ref().is_some_and(|p| p.truncated);
        let call = self.joinable_event();
        let now_ms = self.now_ms;

        let heading = match &panel_opt {
            Some(p) => {
                let tz = Self::panel_tz(Some(p));
                format_date_with_weekday(p.day_start_ms, p.date_format, &tz)
            }
            None => "Today".to_string(),
        };
        let clock_now = self.clock_str(now_ms, panel_opt.as_ref());

        let today_timed = panel_opt
            .as_ref()
            .map(|p| {
                unique_all_day(&p.events)
                    .into_iter()
                    .filter(|e| !e.all_day)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let active_event = today_timed
            .iter()
            .find(|e| e.start_ms <= now_ms && e.end_ms > now_ms)
            .cloned();

        let all_day = panel_opt
            .as_ref()
            .map(|p| {
                unique_all_day(&p.events)
                    .into_iter()
                    .filter(|e| e.all_day)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();

        let sections = match (&self.feed, &panel_opt) {
            (Some(feed), Some(panel)) => {
                agenda_sections(panel, now_ms, self.earlier_open, feed.combine_identical_events)
            }
            _ => Vec::new(),
        };
        let has_ongoing = sections.iter().any(|s| s.title == "ONGOING");
        let tasks = self
            .feed
            .as_ref()
            .map(|f| f.tasks.clone())
            .unwrap_or_default();

        let render_now_marker = |t: &ThemeTokens, active: Option<&FeedEvent>| {
            let pct = active
                .map(|ev| (progress(ev, now_ms) * 100.0).clamp(0.0, 100.0) as f32)
                .unwrap_or(0.0);
            div()
                .id("menubar-now-marker")
                .w_full()
                .py(px(4.0))
                .my(px(4.0))
                .flex()
                .items_center()
                .gap(px(10.0))
                .child(
                    div()
                        .text_size(px(11.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(Hsla::from(t.text))
                        .child("NOW"),
                )
                .child(
                    div()
                        .flex_1()
                        .h(px(3.0))
                        .rounded(px(2.0))
                        .bg(Hsla::from(with_alpha(t.text, 0.15)))
                        .overflow_hidden()
                        .child(
                            div()
                                .h_full()
                                .w(gpui::relative(pct / 100.0))
                                .rounded(px(2.0))
                                .bg(Hsla::from(t.now)),
                        ),
                )
        };

        let active_font = self.active_omarchy_font().map(str::to_string);

        div()
            .id("menubar-popup-root")
            .debug_selector(|| "menubar-popup-root".into())
            .when_some(active_font, |el, font| {
                el.font_family(SharedString::from(font))
            })
            .track_focus(&self.focus_handle)
            .size_full()
            .p(px(16.0))
            .bg(Hsla::from(t.bg))
            .text_color(Hsla::from(t.text))
            .border_1()
            .border_color(Hsla::from(t.hairline))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                let key = ev.keystroke.key.to_lowercase();
                if key == "escape" {
                    this.run_action("close".into(), window, cx);
                    cx.stop_propagation();
                } else if key == "j" && this.has_join_banner() {
                    this.run_action("join".into(), window, cx);
                    cx.stop_propagation();
                }
            }))
            // Header
            .child(
                div()
                    .w_full()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(px(17.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(Hsla::from(t.text))
                                    .child("OmaCal"),
                            )
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .text_color(Hsla::from(t.muted))
                                    .child(SharedString::from(format!("{heading} · {clock_now}"))),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .child(
                                Button::new("mb-quick-add", &t)
                                    .label("+")
                                    .variant(ButtonVariant::Ghost)
                                    .size(ButtonSize::Sm)
                                    .on_click(cx.listener(|this, _, w, cx| {
                                        this.run_action("quick-add".into(), w, cx);
                                    })),
                            )
                            .child(
                                Button::new("mb-prefs", &t)
                                    .label("⚙")
                                    .variant(ButtonVariant::Ghost)
                                    .size(ButtonSize::Sm)
                                    .on_click(cx.listener(|this, _, w, cx| {
                                        this.run_action("preferences".into(), w, cx);
                                    })),
                            )
                            .child(
                                Button::new("mb-close", &t)
                                    .label("×")
                                    .variant(ButtonVariant::Ghost)
                                    .size(ButtonSize::Sm)
                                    .on_click(cx.listener(|this, _, w, cx| {
                                        this.run_action("close".into(), w, cx);
                                    })),
                            ),
                    ),
            )
            // Agenda / Day toggle nav
            .child(
                div()
                    .id("mb-view-nav")
                    .w_full()
                    .flex_none()
                    .p(px(3.0))
                    .rounded(px(6.0))
                    .bg(Hsla::from(t.surface))
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .child(
                        Button::new("mb-tab-agenda", &t)
                            .label("Agenda")
                            .variant(ButtonVariant::Ghost)
                            .active(!day_view)
                            .full_width(true)
                            .on_click(cx.listener(|this, _, _, cx| this.change_view(false, cx))),
                    )
                    .child(
                        Button::new("mb-tab-day", &t)
                            .label("Day")
                            .variant(ButtonVariant::Ghost)
                            .active(day_view)
                            .full_width(true)
                            .on_click(cx.listener(|this, _, _, cx| this.change_view(true, cx))),
                    ),
            )
            // Join meeting banner
            .when_some(call, |el, ev| {
                let title = ev.title.unwrap_or_else(|| "(no title)".into());
                el.child(
                    Button::new("mb-join-btn", &t)
                        .label(format!("Join · {title}"))
                        .variant(ButtonVariant::Primary)
                        .full_width(true)
                        .on_click(cx.listener(|this, _, w, cx| {
                            this.run_action("join".into(), w, cx);
                        })),
                )
            })
            // Error banner
            .when_some(self.error.clone(), |el, err| {
                el.child(
                    div()
                        .px(px(8.0))
                        .py(px(6.0))
                        .rounded(px(6.0))
                        .bg(Hsla::from(t.error_wash()))
                        .text_size(px(12.0))
                        .text_color(Hsla::from(t.error))
                        .child(SharedString::from(err)),
                )
            })
            // 200-event truncation notice
            .when(truncated, |el| {
                el.child(
                    div()
                        .id("mb-truncated-notice")
                        .text_size(px(11.5))
                        .text_color(Hsla::from(t.muted))
                        .child("Showing the first 200 events. Open OmaCal for the complete day."),
                )
            })
            // Scrollable body
            .child(
                div()
                    .id("mb-scroll-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .when(self.feed.is_none(), |el| {
                        el.child(
                            div()
                                .py(px(14.0))
                                .text_size(px(13.0))
                                .text_color(Hsla::from(t.muted))
                                .child("Loading calendar…"),
                        )
                    })
                    .when_some(panel_opt.clone().filter(|_| day_view), |el, panel| {
                        let (range_start, range_end) = visible_range(&panel);
                        let grid_h = ((range_end - range_start) as f32 / 60_000.0).max(240.0);
                        let rows = layout(
                            &unique_all_day(&panel.events),
                            range_start,
                            range_end,
                            24 * 60_000,
                        );
                        let hour_count =
                            ((range_end - range_start) as f64 / 3_600_000.0).ceil() as usize;
                        let hours: Vec<i64> = (0..hour_count)
                            .map(|i| range_start + (i as i64) * 3_600_000)
                            .collect();
                        let day_ymd = Self::date_key(panel.day_start_ms, &panel);
                        let show_now = now_ms >= range_start && now_ms < range_end;
                        let now_top_px = if range_end > range_start {
                            ((now_ms - range_start) as f32 / (range_end - range_start) as f32)
                                * grid_h
                        } else {
                            0.0
                        };

                        el.when(!all_day.is_empty(), |el| {
                            el.child(
                                div()
                                    .pt(px(8.0))
                                    .border_t_1()
                                    .border_color(Hsla::from(t.hairline))
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.0))
                                    .child(
                                        div()
                                            .text_size(px(10.5))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(Hsla::from(t.muted))
                                            .child("ALL DAY"),
                                    )
                                    .children(all_day.iter().enumerate().map(|(i, ev)| {
                                        let d = day_ymd.clone();
                                        let title = ev.title.clone().unwrap_or_else(|| "(no title)".into());
                                        Button::new(("mb-day-allday", i), &t)
                                            .label(title)
                                            .variant(ButtonVariant::Ghost)
                                            .full_width(true)
                                            .on_click(cx.listener(move |this, _, w, cx| {
                                                this.run_action(d.clone(), w, cx);
                                            }))
                                    })),
                            )
                        })
                        .child(
                            div()
                                .id("mb-day-timeline")
                                .relative()
                                .w_full()
                                .h(px(grid_h))
                                .mt(px(8.0))
                                .children(hours.into_iter().enumerate().map(|(hi, h_ms)| {
                                    let top_px = ((h_ms - range_start) as f32
                                        / (range_end - range_start).max(1) as f32)
                                        * grid_h;
                                    let clk = self.clock_str(h_ms, Some(&panel));
                                    div()
                                        .id(("mb-tl-hour", hi))
                                        .absolute()
                                        .top(px(top_px))
                                        .left_0()
                                        .right_0()
                                        .border_t_1()
                                        .border_color(Hsla::from(t.hairline))
                                        .child(
                                            div()
                                                .text_size(px(10.0))
                                                .text_color(Hsla::from(t.muted))
                                                .child(SharedString::from(clk)),
                                        )
                                }))
                                .children(rows.into_iter().enumerate().map(|(bi, blk)| {
                                    let top_px = (blk.top as f32) * grid_h;
                                    let h_px = ((blk.height as f32) * grid_h).max(18.0);
                                    let compact = h_px < 40.0;
                                    let past = blk.event.end_ms <= now_ms;
                                    let ev_col = blk
                                        .event
                                        .color
                                        .as_deref()
                                        .map(|hex| parse_hex_rgba(hex, t.accent))
                                        .unwrap_or(t.accent);
                                    let fill = color_mix_srgb(ev_col, t.bg, 20.0);
                                    let title = blk
                                        .event
                                        .title
                                        .clone()
                                        .unwrap_or_else(|| "(no title)".into());
                                    let sub = format!(
                                        "{} – {}{}",
                                        self.clock_str(blk.event.start_ms, Some(&panel)),
                                        self.clock_str(blk.event.end_ms, Some(&panel)),
                                        if blk.event.conference.is_some() {
                                            " · ▣"
                                        } else {
                                            ""
                                        }
                                    );
                                    let d = day_ymd.clone();
                                    let gutter = 64.0_f32;
                                    let total_w = 360.0 - gutter;
                                    let lane_w = total_w / (blk.lanes.max(1) as f32);
                                    let left_px = gutter + (blk.lane as f32) * lane_w;
                                    let width_px = (lane_w - 3.0).max(40.0);

                                    div()
                                        .id(("mb-tl-block", bi))
                                        .absolute()
                                        .top(px(top_px))
                                        .left(px(left_px))
                                        .w(px(width_px))
                                        .h(px(h_px))
                                        .px(px(6.0))
                                        .py(px(3.0))
                                        .rounded(px(4.0))
                                        .border_l_3()
                                        .border_color(Hsla::from(ev_col))
                                        .bg(Hsla::from(fill))
                                        .when(past, |el| el.opacity(0.5))
                                        .overflow_hidden()
                                        .cursor_pointer()
                                        .on_click(cx.listener(move |this, _, w, cx| {
                                            this.run_action(d.clone(), w, cx);
                                        }))
                                        .child(
                                            div()
                                                .truncate()
                                                .text_size(px(12.0))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(Hsla::from(t.text))
                                                .child(SharedString::from(title)),
                                        )
                                        .when(!compact, |el| {
                                            el.child(
                                                div()
                                                    .truncate()
                                                    .text_size(px(10.0))
                                                    .text_color(Hsla::from(t.muted))
                                                    .child(SharedString::from(sub)),
                                            )
                                        })
                                }))
                                .when(show_now, |el| {
                                    let clk = self.clock_str(now_ms, Some(&panel));
                                    el.child(
                                        div()
                                            .id("mb-tl-now-line")
                                            .absolute()
                                            .top(px(now_top_px))
                                            .left(px(60.0))
                                            .right_0()
                                            .border_t_2()
                                            .border_color(Hsla::from(t.now))
                                            .child(
                                                div()
                                                    .absolute()
                                                    .left(px(-52.0))
                                                    .top(px(-8.0))
                                                    .text_size(px(10.0))
                                                    .text_color(Hsla::from(t.text))
                                                    .child(SharedString::from(clk)),
                                            ),
                                    )
                                }),
                        )
                    })
                    .when_some(panel_opt.clone().filter(|_| !day_view), |el, panel| {
                        let empty = sections.is_empty();
                        el.when(empty, |el| {
                            el.child(
                                div()
                                    .py(px(14.0))
                                    .text_size(px(13.0))
                                    .text_color(Hsla::from(t.muted))
                                    .child("Nothing coming up"),
                            )
                        })
                        .children(sections.into_iter().enumerate().map(|(si, sec)| {
                            match sec.kind {
                                AgendaSectionKind::Folded { count } => div()
                                    .id(("mb-sec-fold", si))
                                    .w_full()
                                    .child(
                                        Button::new(("mb-fold-btn", si), &t)
                                            .label(format!("{count} earlier today · show"))
                                            .variant(ButtonVariant::Ghost)
                                            .full_width(true)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.toggle_earlier(cx);
                                            })),
                                    ),
                                AgendaSectionKind::Rows if sec.title == "ALL DAY" => {
                                    let d = Self::date_key(sec.anchor_ms, &panel);
                                    div()
                                        .id(("mb-sec-allday", si))
                                        .pt(px(8.0))
                                        .border_t_1()
                                        .border_color(Hsla::from(t.hairline))
                                        .flex()
                                        .flex_col()
                                        .gap(px(4.0))
                                        .child(
                                            div()
                                                .text_size(px(10.5))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(Hsla::from(t.muted))
                                                .child("ALL DAY"),
                                        )
                                        .children(sec.rows.into_iter().enumerate().map(|(ri, ev)| {
                                            let day = d.clone();
                                            let title = ev.title.clone().unwrap_or_else(|| "(no title)".into());
                                            Button::new(("mb-allday-row", ri), &t)
                                                .label(title)
                                                .variant(ButtonVariant::Ghost)
                                                .full_width(true)
                                                .on_click(cx.listener(move |this, _, w, cx| {
                                                    this.run_action(day.clone(), w, cx);
                                                }))
                                        }))
                                }
                                AgendaSectionKind::Rows => {
                                    let show_label = sec.title != "ONGOING" && sec.title != "UPCOMING";
                                    let show_now = sec.title == "ONGOING"
                                        || (sec.title == "UPCOMING" && !has_ongoing);
                                    let more_day = Self::date_key(sec.anchor_ms, &panel);
                                    let sec_title = sec.title.clone();
                                    let sec_more = sec.more;
                                    let anchor_ms = sec.anchor_ms;
                                    div()
                                        .id(("mb-sec", si))
                                        .flex()
                                        .flex_col()
                                        .gap(px(4.0))
                                        .when(show_label, |el| {
                                            el.child(
                                                div()
                                                    .mt(px(8.0))
                                                    .text_size(px(10.5))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(Hsla::from(t.muted))
                                                    .child(SharedString::from(sec_title)),
                                            )
                                        })
                                        .when(show_now, |el| {
                                            el.child(render_now_marker(&t, active_event.as_ref()))
                                        })
                                        .children(sec.rows.into_iter().enumerate().map(|(ri, ev)| {
                                            let past = ev.end_ms <= now_ms;
                                            let ev_col = ev
                                                .color
                                                .as_deref()
                                                .map(|hex| parse_hex_rgba(hex, t.accent))
                                                .unwrap_or(t.accent);
                                            let time_lbl = if ev.all_day {
                                                "All day".to_string()
                                            } else {
                                                self.clock_str(ev.start_ms, Some(&panel))
                                            };
                                            let title = ev
                                                .title
                                                .clone()
                                                .unwrap_or_else(|| "(no title)".into());
                                            let status_sub = if ev.all_day {
                                                ev.calendar.clone().unwrap_or_default()
                                            } else {
                                                let base = if ev.end_ms <= now_ms {
                                                    "Ended".to_string()
                                                } else if ev.start_ms <= now_ms {
                                                    format!(
                                                        "{}m left",
                                                        ((ev.end_ms - now_ms) + 59_999) / 60_000
                                                    )
                                                } else {
                                                    self.clock_str(ev.end_ms, Some(&panel))
                                                };
                                                match ev.calendar.as_deref() {
                                                    Some(c) if !c.is_empty() => format!("{base} · {c}"),
                                                    _ => base,
                                                }
                                            };
                                            let jump_date = Self::date_key(
                                                if ev.all_day { anchor_ms } else { ev.start_ms },
                                                &panel,
                                            );
                                            div()
                                                .id(("mb-ag-row", si * 100 + ri))
                                                .w_full()
                                                .px(px(8.0))
                                                .py(px(10.0))
                                                .rounded(px(5.0))
                                                .border_l_3()
                                                .border_color(Hsla::from(ev_col))
                                                .when(past, |el| el.opacity(0.5))
                                                .cursor_pointer()
                                                .hover(|s| s.bg(Hsla::from(t.surface)))
                                                .flex()
                                                .items_center()
                                                .gap(px(12.0))
                                                .on_click(cx.listener(move |this, _, w, cx| {
                                                    this.run_action(jump_date.clone(), w, cx);
                                                }))
                                                .child(
                                                    div()
                                                        .w(px(64.0))
                                                        .flex_none()
                                                        .text_size(px(12.0))
                                                        .text_color(Hsla::from(t.text))
                                                        .child(SharedString::from(time_lbl)),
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
                                                                .truncate()
                                                                .text_size(px(13.0))
                                                                .font_weight(FontWeight::SEMIBOLD)
                                                                .text_color(Hsla::from(t.text))
                                                                .child(SharedString::from(title)),
                                                        )
                                                        .when(!status_sub.is_empty(), |el| {
                                                            el.child(
                                                                div()
                                                                    .truncate()
                                                                    .text_size(px(11.0))
                                                                    .text_color(Hsla::from(t.muted))
                                                                    .child(SharedString::from(status_sub)),
                                                            )
                                                        }),
                                                )
                                                .when(!ev.colors.is_empty(), |el| {
                                                    el.child(
                                                        div()
                                                            .flex()
                                                            .items_center()
                                                            .gap(px(3.0))
                                                            .children(ev.colors.iter().take(5).map(|hex| {
                                                                div()
                                                                    .w(px(6.0))
                                                                    .h(px(6.0))
                                                                    .rounded(px(999.0))
                                                                    .bg(Hsla::from(parse_hex_rgba(hex, t.accent)))
                                                            })),
                                                    )
                                                })
                                        }))
                                        .when(sec_more > 0, |el| {
                                            el.child(
                                                Button::new(("mb-sec-more", si), &t)
                                                    .label(format!("+{sec_more} more · open OmaCal"))
                                                    .variant(ButtonVariant::Ghost)
                                                    .full_width(true)
                                                    .on_click(cx.listener(move |this, _, w, cx| {
                                                        this.run_action(more_day.clone(), w, cx);
                                                    })),
                                            )
                                        })
                                }
                            }
                        }))
                    })
                    // Due tasks
                    .when(!tasks.is_empty(), |el| {
                        el.child(
                            div()
                                .id("mb-due-tasks")
                                .pt(px(10.0))
                                .mt(px(8.0))
                                .border_t_1()
                                .border_color(Hsla::from(t.hairline))
                                .flex()
                                .flex_col()
                                .gap(px(4.0))
                                .child(
                                    div()
                                        .text_size(px(10.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(Hsla::from(t.muted))
                                        .child("DUE"),
                                )
                                .children(tasks.into_iter().enumerate().map(|(ti, tk)| {
                                    let lbl = if tk.overdue {
                                        format!("⚠ {}", tk.title)
                                    } else {
                                        tk.title
                                    };
                                    Button::new(("mb-task-row", ti), &t)
                                        .label(lbl)
                                        .variant(ButtonVariant::Ghost)
                                        .full_width(true)
                                        .on_click(cx.listener(|this, _, w, cx| {
                                            this.run_action("open".into(), w, cx);
                                        }))
                                })),
                        )
                    }),
            )
            // Footer
            .child(
                div()
                    .w_full()
                    .flex_none()
                    .pt(px(8.0))
                    .border_t_1()
                    .border_color(Hsla::from(t.hairline))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        Button::new("mb-open-app", &t)
                            .label("Open OmaCal")
                            .variant(ButtonVariant::Ghost)
                            .on_click(cx.listener(|this, _, w, cx| {
                                this.run_action("open".into(), w, cx);
                            })),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::new("mb-sync", &t)
                            .label("Sync")
                            .variant(ButtonVariant::Ghost)
                            .on_click(cx.listener(|this, _, w, cx| {
                                this.run_action("sync".into(), w, cx);
                            })),
                    )
                    .child(
                        Button::new("mb-quit", &t)
                            .label("Quit")
                            .variant(ButtonVariant::Ghost)
                            .on_click(cx.listener(|this, _, w, cx| {
                                this.run_action("quit".into(), w, cx);
                            })),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn popup_toggle_guard_prevents_blur_reopen_race() {
        let mut g = PopupToggleGuard::new(Duration::from_millis(250));
        let t0 = Instant::now();

        assert_eq!(g.decide(t0, false), PopupToggleAction::Open);

        // Clicking tray icon while open closes it and starts cooldown
        assert_eq!(g.decide(t0 + Duration::from_millis(100), true), PopupToggleAction::Close);
        // Immediate click within cooldown is suppressed
        assert_eq!(
            g.decide(t0 + Duration::from_millis(200), false),
            PopupToggleAction::Suppress
        );

        // Blur closes window, then mouseDown/mouseUp arrives within 250ms -> suppressed
        g.mark_closed(t0 + Duration::from_millis(500));
        assert_eq!(
            g.decide(t0 + Duration::from_millis(600), false),
            PopupToggleAction::Suppress
        );
        // After cooldown -> opens cleanly
        assert_eq!(
            g.decide(t0 + Duration::from_millis(800), false),
            PopupToggleAction::Open
        );
    }
}
