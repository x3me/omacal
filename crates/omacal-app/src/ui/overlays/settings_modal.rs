use std::collections::HashMap;

use gpui::prelude::FluentBuilder;
use gpui::{
    div, px, App, AppContext, Context, Entity, FocusHandle, Focusable, FontWeight, Hsla,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, ParentElement, Render,
    SharedString, StatefulInteractiveElement, Styled, Subscription, Window,
};
use omacal_core::quiet::QuietMatch;

use crate::backend::accounts::AccountVm;
use crate::backend::hidden::HiddenEvent;
use crate::backend::settings::{
    list_timezones, open_date_format_guide, open_notification_settings, open_project_link,
    AppSettings, DateFormat, DefaultView, EventCornerStyle, LocationClick, MenubarEarlier,
    Setting, StartOnLogin, TemperatureUnit, TimeFormat, WeekStart, WindowFrame,
    DEFAULT_MENU_LABEL, HISTORY_SPANS,
};
use crate::backend::theme::{Appearance, Palette};
use crate::ui::components::{
    Button, ButtonSize, ButtonVariant, Checkbox, ColorSwatch, RadioGroup, RadioOption, Select,
    SelectOption, Slider, TextArea, TextInput,
};
use crate::ui::logic::format::{
    calendar_color, format_clock_in, hidden_when_in, matching_timezones, offerable_calendar_id,
    reminder_amount_of, reminder_max, reminder_unit_of, replaced_server, writable_calendars,
    ReminderUnit, DATE_FORMATS,
};
use crate::ui::logic::timeline::meeting_label;
use crate::ui::state::{CalendarStore, OverlayLayer, SettingsTab};
use crate::ui::theme_gpui::{parse_hex_rgba, rgba_from_u8, with_alpha, ThemeTokens};

use super::calendar_groups::CalendarGroupsPanelView;

const ALL_TABS: [(SettingsTab, &str); 7] = [
    (SettingsTab::General, "General"),
    (SettingsTab::Appearance, "Appearance"),
    (SettingsTab::Menubar, "Menu bar"),
    (SettingsTab::Calendars, "Calendars"),
    (SettingsTab::Accounts, "Accounts"),
    (SettingsTab::Notifications, "Notifications"),
    (SettingsTab::About, "About"),
];

const APPEARANCE_OPTIONS: [(Appearance, &str); 10] = [
    (Appearance::Auto, "Follow the desktop"),
    (Appearance::Light, "Light"),
    (Appearance::Dark, "Dark"),
    (Appearance::TokyoNight, "Tokyo Night"),
    (Appearance::CatppuccinMocha, "Catppuccin Mocha"),
    (Appearance::CatppuccinLatte, "Catppuccin Latte"),
    (Appearance::RosePineDawn, "Rosé Pine Dawn"),
    (Appearance::RetroBloom, "Retro Bloom"),
    (Appearance::Daylight, "Daylight"),
    (Appearance::DaylightDark, "Daylight Dark"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DefaultViewChoice {
    Fixed(DefaultView),
    Last,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WeekViewChoice {
    Fixed(WeekStart),
    Rolling(u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaldavKind {
    Icloud,
    Caldav,
}

#[derive(Debug, Clone)]
pub enum UpdateCheckState {
    Idle,
    Checking,
    UpToDate,
    Available(String),
    Failed(String),
}

pub struct SettingsModalView {
    store: Entity<CalendarStore>,
    active_tab: SettingsTab,
    focus_handle: FocusHandle,
    _sub: Subscription,

    // General state
    interval_input: Entity<TextInput>,
    interval_note: Option<(String, bool)>,
    duration_input: Entity<TextInput>,
    duration_note: Option<(String, bool)>,
    history_select: Entity<Select<i64>>,
    default_cal_select: Entity<Select<Option<i64>>>,
    location_click_select: Entity<Select<LocationClick>>,
    date_format_select: Entity<Select<DateFormat>>,
    time_format_select: Entity<Select<TimeFormat>>,
    start_on_login_select: Entity<Select<StartOnLogin>>,
    timezones: Vec<String>,
    tz_choice: String,
    tz_filter_input: Entity<TextInput>,
    tz_picker_open: bool,
    tz_restarting: bool,
    z2_choice: String,
    z2_filter_input: Entity<TextInput>,
    z2_picker_open: bool,

    // Appearance state
    previews: Vec<(Appearance, Palette)>,
    auto_light_select: Entity<Select<Appearance>>,
    auto_dark_select: Entity<Select<Appearance>>,
    window_frame_select: Entity<Select<WindowFrame>>,
    default_view_select: Entity<Select<DefaultViewChoice>>,
    week_view_select: Entity<Select<WeekViewChoice>>,
    scale_slider: Entity<Slider>,
    visible_start_select: Entity<Select<u8>>,
    visible_end_select: Entity<Select<u8>>,
    bg_trans_active_slider: Entity<Slider>,
    bg_trans_inactive_slider: Entity<Slider>,
    event_trans_slider: Entity<Slider>,
    temp_unit_select: Entity<Select<TemperatureUnit>>,
    weather_place_input: Entity<TextInput>,
    weather_place_note: Option<(String, bool)>,
    weather_place_busy: bool,
    hidden_events: Option<Vec<HiddenEvent>>,

    // Menu bar state
    menu_date_fmt_select: Entity<Select<String>>,
    menu_date_custom_input: Entity<TextInput>,
    menu_date_note: Option<String>,
    label_horizon_select: Entity<Select<u32>>,
    meeting_format_input: Entity<TextInput>,
    meeting_format_text: String,
    menubar_view_select: Entity<Select<bool>>,
    menubar_join_select: Entity<Select<u32>>,
    menubar_earlier_select: Entity<Select<MenubarEarlier>>,
    menubar_days_ahead_select: Entity<Select<u32>>,
    menubar_note_where: Option<(&'static str, String, bool)>,
    menubar_busy: bool,
    quiet_titles_area: Entity<TextArea>,
    quiet_text: String,
    quiet_match_select: Entity<Select<QuietMatch>>,
    quiet_note_where: Option<(&'static str, String, bool)>,

    // Calendars tab
    calendar_panel: Entity<CalendarGroupsPanelView>,

    // Accounts tab
    account_rows: Option<Vec<AccountVm>>,
    confirming_sign_out: Option<i64>,
    signing_out: bool,
    caldav_form: Option<CaldavKind>,
    reconnecting: Option<String>,
    caldav_url_input: Entity<TextInput>,
    caldav_email_input: Entity<TextInput>,
    caldav_user_input: Entity<TextInput>,
    caldav_password_input: Entity<TextInput>,
    caldav_busy: bool,
    webcal_form: bool,
    webcal_url_input: Entity<TextInput>,
    webcal_name_input: Entity<TextInput>,
    webcal_busy: bool,

    // Notifications tab
    fallback_amount_inputs: Vec<Entity<TextInput>>,
    fallback_unit_selects: Vec<Entity<Select<ReminderUnit>>>,

    // About tab
    update_check_state: UpdateCheckState,
    about_note: Option<String>,

    // Shared footer note
    note: Option<(String, bool)>,
}

impl SettingsModalView {
    pub fn new(
        store: Entity<CalendarStore>,
        initial_tab: SettingsTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (t, settings, calendars, accounts, tz_for_sample) = {
            let snap = store.read(cx);
            (
                snap.tokens.clone(),
                snap.settings.clone(),
                snap.calendars.clone(),
                snap.accounts.iter().map(clone_account_vm).collect::<Vec<_>>(),
                snap.tz(),
            )
        };
        let timezones = list_timezones();

        let s_ref = settings.as_ref();
        let interval_str = s_ref
            .map(|s| ((s.sync_interval_ms / 60_000).max(0)).to_string())
            .unwrap_or_else(|| "5".into());
        let duration_str = s_ref
            .map(|s| s.default_event_duration_minutes.to_string())
            .unwrap_or_else(|| "60".into());
        let tz_choice = s_ref
            .and_then(|s| s.display_timezone.clone())
            .unwrap_or_default();
        let z2_choice = s_ref
            .and_then(|s| s.second_timezone.clone())
            .unwrap_or_default();
        let meeting_format_text = s_ref
            .map(|s| s.menubar_label_format.clone())
            .unwrap_or_else(|| DEFAULT_MENU_LABEL.into());
        let quiet_text = s_ref
            .map(|s| s.quiet_titles.join("\n"))
            .unwrap_or_default();
        let menu_date_custom = s_ref
            .map(|s| s.menubar_date_custom.clone())
            .unwrap_or_else(|| "%-d".into());
        let weather_loc = s_ref
            .and_then(|s| s.weather_location.clone())
            .unwrap_or_default();
        let fallback_mins = s_ref
            .map(|s| s.fallback_reminder_minutes.clone())
            .unwrap_or_else(|| vec![60, 10]);

        let weak = cx.weak_entity();

        let interval_input = cx.new(|cx| {
            let w1 = weak.clone();
            let w2 = weak.clone();
            TextInput::new(interval_str, "Minutes", &t, cx)
                .on_change(move |_, _, cx| {
                    let _ = w1.update(cx, |this, cx| {
                        this.interval_note = None;
                        cx.notify();
                    });
                })
                .on_submit(move |_, cx| {
                    let _ = w2.update(cx, |this, cx| this.save_interval(cx));
                })
        });

        let duration_input = cx.new(|cx| {
            let w1 = weak.clone();
            let w2 = weak.clone();
            TextInput::new(duration_str, "Minutes", &t, cx)
                .on_change(move |_, _, cx| {
                    let _ = w1.update(cx, |this, cx| {
                        this.duration_note = None;
                        cx.notify();
                    });
                })
                .on_submit(move |_, cx| {
                    let _ = w2.update(cx, |this, cx| this.save_duration(cx));
                })
        });

        let history_opts: Vec<SelectOption<i64>> = HISTORY_SPANS
            .iter()
            .map(|&m| SelectOption {
                value: m,
                label: history_label(m).into(),
            })
            .collect();
        let history_select = cx.new(|cx| {
            let w = weak.clone();
            Select::new(
                history_opts,
                s_ref.map(|s| s.history_span).unwrap_or(24),
                &t,
                cx,
            )
            .min_width(140.0)
            .on_change(move |&val, _, cx| {
                let _ = w.update(cx, |this, cx| {
                    this.save_setting_simple(Setting::HistorySpan(val), cx);
                });
            })
        });

        let default_cal_select = cx.new(|cx| {
            let w = weak.clone();
            Select::new(
                default_cal_options(&calendars),
                s_ref.and_then(|s| s.default_calendar_id),
                &t,
                cx,
            )
            .min_width(220.0)
            .on_change(move |&val, _, cx| {
                let _ = w.update(cx, |this, cx| {
                    this.save_setting_simple(Setting::DefaultCalendarId(val), cx);
                });
            })
        });

        let desktop_str = s_ref.map(|s| s.desktop.as_str()).unwrap_or(default_desktop());
        let loc_opts = location_click_options(desktop_str);
        let loc_val = location_click_shown(s_ref);
        let location_click_select = cx.new(|cx| {
            let w = weak.clone();
            Select::new(loc_opts, loc_val, &t, cx)
                .min_width(200.0)
                .on_change(move |&val, _, cx| {
                    let _ = w.update(cx, |this, cx| {
                        this.save_setting_simple(Setting::LocationClick(val), cx);
                    });
                })
        });

        let date_opts: Vec<SelectOption<DateFormat>> = DATE_FORMATS
            .iter()
            .map(|&(value, label)| SelectOption {
                value,
                label: label.into(),
            })
            .collect();
        let date_format_select = cx.new(|cx| {
            let w = weak.clone();
            Select::new(
                date_opts,
                s_ref.map(|s| s.date_format).unwrap_or(DateFormat::Locale),
                &t,
                cx,
            )
            .min_width(180.0)
            .on_change(move |&val, _, cx| {
                let _ = w.update(cx, |this, cx| {
                    this.save_setting_simple(Setting::DateFormat(val), cx);
                });
            })
        });

        let sample_ms = jiff::civil::date(2026, 1, 1)
            .at(13, 30, 0, 0)
            .to_zoned(tz_for_sample.clone())
            .map_or(1_767_274_200_000, |z| z.timestamp().as_millisecond());
        let time_opts = vec![
            SelectOption {
                value: TimeFormat::H24,
                label: format_clock_in(sample_ms, TimeFormat::H24, &tz_for_sample).into(),
            },
            SelectOption {
                value: TimeFormat::H12,
                label: format_clock_in(sample_ms, TimeFormat::H12, &tz_for_sample).into(),
            },
        ];
        let time_format_select = cx.new(|cx| {
            let w = weak.clone();
            Select::new(
                time_opts,
                s_ref.map(|s| s.time_format).unwrap_or(TimeFormat::H24),
                &t,
                cx,
            )
            .min_width(130.0)
            .on_change(move |&val, _, cx| {
                let _ = w.update(cx, |this, cx| {
                    this.save_setting_simple(Setting::TimeFormat(val), cx);
                });
            })
        });

        let login_opts = vec![
            SelectOption {
                value: StartOnLogin::Off,
                label: "Don't start OmaCal".into(),
            },
            SelectOption {
                value: StartOnLogin::Open,
                label: "Start OmaCal".into(),
            },
            SelectOption {
                value: StartOnLogin::Background,
                label: "Start OmaCal in the background".into(),
            },
        ];
        let start_on_login_select = cx.new(|cx| {
            let w = weak.clone();
            Select::new(
                login_opts,
                s_ref.map(|s| s.start_on_login).unwrap_or(StartOnLogin::Off),
                &t,
                cx,
            )
            .min_width(230.0)
            .on_change(move |&val, _, cx| {
                let _ = w.update(cx, |this, cx| {
                    this.save_setting_simple(Setting::StartOnLogin(val), cx);
                });
            })
        });

        let tz_filter_input = cx.new(|cx| {
            let w = weak.clone();
            TextInput::new("", "Filter time zones…", &t, cx).on_change(move |_, _, cx| {
                let _ = w.update(cx, |_, cx| cx.notify());
            })
        });
        let z2_filter_input = cx.new(|cx| {
            let w = weak.clone();
            TextInput::new("", "Filter time zones…", &t, cx).on_change(move |_, _, cx| {
                let _ = w.update(cx, |_, cx| cx.notify());
            })
        });

        // Appearance controls
        let auto_light_select = cx.new(|cx| {
            let w = weak.clone();
            Select::new(
                auto_theme_options(false),
                s_ref
                    .map(|s| s.auto_light_theme)
                    .unwrap_or(Appearance::Daylight),
                &t,
                cx,
            )
            .min_width(190.0)
            .on_change(move |&val, _, cx| {
                let _ = w.update(cx, |this, cx| {
                    this.save_setting_simple(Setting::AutoLightTheme(val), cx);
                });
            })
        });
        let auto_dark_select = cx.new(|cx| {
            let w = weak.clone();
            Select::new(
                auto_theme_options(true),
                s_ref
                    .map(|s| s.auto_dark_theme)
                    .unwrap_or(Appearance::DaylightDark),
                &t,
                cx,
            )
            .min_width(190.0)
            .on_change(move |&val, _, cx| {
                let _ = w.update(cx, |this, cx| {
                    this.save_setting_simple(Setting::AutoDarkTheme(val), cx);
                });
            })
        });

        let frame_opts = vec![
            SelectOption {
                value: WindowFrame::Auto,
                label: "Follow the desktop".into(),
            },
            SelectOption {
                value: WindowFrame::Shown,
                label: "Shown".into(),
            },
            SelectOption {
                value: WindowFrame::Hidden,
                label: "Hidden".into(),
            },
        ];
        let window_frame_select = cx.new(|cx| {
            let w = weak.clone();
            Select::new(
                frame_opts,
                s_ref
                    .and_then(|s| s.window_frame)
                    .unwrap_or(WindowFrame::Auto),
                &t,
                cx,
            )
            .min_width(180.0)
            .on_change(move |&val, _, cx| {
                let _ = w.update(cx, |this, cx| {
                    this.save_setting_simple(Setting::WindowFrame(val), cx);
                });
            })
        });

        let def_view_opts = vec![
            SelectOption {
                value: DefaultViewChoice::Fixed(DefaultView::Day),
                label: "Day".into(),
            },
            SelectOption {
                value: DefaultViewChoice::Fixed(DefaultView::Week),
                label: "Week".into(),
            },
            SelectOption {
                value: DefaultViewChoice::Fixed(DefaultView::Month),
                label: "Month".into(),
            },
            SelectOption {
                value: DefaultViewChoice::Fixed(DefaultView::Year),
                label: "Year".into(),
            },
            SelectOption {
                value: DefaultViewChoice::Fixed(DefaultView::BigYear),
                label: "Big Year".into(),
            },
            SelectOption {
                value: DefaultViewChoice::Last,
                label: "Last view".into(),
            },
        ];
        let def_view_cur = if s_ref.is_some_and(|s| s.default_view_follows_last) {
            DefaultViewChoice::Last
        } else {
            DefaultViewChoice::Fixed(s_ref.map(|s| s.default_view).unwrap_or(DefaultView::Week))
        };
        let default_view_select = cx.new(|cx| {
            let w = weak.clone();
            Select::new(def_view_opts, def_view_cur, &t, cx)
                .min_width(160.0)
                .on_change(move |&val, _, cx| {
                    let _ = w.update(cx, |this, cx| {
                        let setting = match val {
                            DefaultViewChoice::Last => Setting::DefaultViewFollowsLast(true),
                            DefaultViewChoice::Fixed(v) => Setting::DefaultView(v),
                        };
                        this.save_setting_simple(setting, cx);
                    });
                })
        });

        let week_view_opts = vec![
            SelectOption {
                value: WeekViewChoice::Fixed(WeekStart::Monday),
                label: "Whole week, from Monday".into(),
            },
            SelectOption {
                value: WeekViewChoice::Fixed(WeekStart::Sunday),
                label: "Whole week, from Sunday".into(),
            },
            SelectOption {
                value: WeekViewChoice::Fixed(WeekStart::Saturday),
                label: "Whole week, from Saturday".into(),
            },
            SelectOption {
                value: WeekViewChoice::Rolling(3),
                label: "3 days from today".into(),
            },
            SelectOption {
                value: WeekViewChoice::Rolling(5),
                label: "5 days from today".into(),
            },
            SelectOption {
                value: WeekViewChoice::Rolling(7),
                label: "7 days from today".into(),
            },
        ];
        let week_view_cur = if s_ref.is_some_and(|s| s.week_starts_today) {
            WeekViewChoice::Rolling(s_ref.map(|s| s.week_view_days).unwrap_or(7))
        } else {
            WeekViewChoice::Fixed(s_ref.map(|s| s.week_start).unwrap_or(WeekStart::Monday))
        };
        let week_view_select = cx.new(|cx| {
            let w = weak.clone();
            Select::new(week_view_opts, week_view_cur, &t, cx)
                .min_width(220.0)
                .on_change(move |&val, _, cx| {
                    let _ = w.update(cx, |this, cx| this.save_week_view(val, cx));
                })
        });

        let scale_slider = cx.new(|cx| {
            let w = weak.clone();
            Slider::new(
                75.0,
                200.0,
                5.0,
                f64::from(s_ref.map(|s| s.interface_scale_percent).unwrap_or(100)),
                &t,
                cx,
            )
            .format_value(|v| format!("{:.0}%", v))
            .on_change(move |v, _, cx| {
                let _ = w.update(cx, |this, cx| {
                    this.save_setting_simple(
                        Setting::InterfaceScalePercent(v.round() as u32),
                        cx,
                    );
                });
            })
        });

        let tf = s_ref.map(|s| s.time_format).unwrap_or(TimeFormat::H24);
        let vis_start_val = s_ref.map(|s| s.visible_start_hour).unwrap_or(0);
        let vis_end_val = s_ref.map(|s| s.visible_end_hour).unwrap_or(24);
        let visible_start_select = cx.new(|cx| {
            let w = weak.clone();
            Select::new(visible_start_options(vis_end_val, tf), vis_start_val, &t, cx)
                .min_width(130.0)
                .on_change(move |&start, _, cx| {
                    let _ = w.update(cx, |this, cx| {
                        let end = this
                            .store
                            .read(cx)
                            .settings
                            .as_ref()
                            .map(|s| s.visible_end_hour)
                            .unwrap_or(24);
                        this.save_setting_simple(Setting::VisibleHours { start, end }, cx);
                    });
                })
        });
        let visible_end_select = cx.new(|cx| {
            let w = weak.clone();
            Select::new(visible_end_options(vis_start_val, tf), vis_end_val, &t, cx)
                .min_width(170.0)
                .on_change(move |&end, _, cx| {
                    let _ = w.update(cx, |this, cx| {
                        let start = this
                            .store
                            .read(cx)
                            .settings
                            .as_ref()
                            .map(|s| s.visible_start_hour)
                            .unwrap_or(0);
                        this.save_setting_simple(Setting::VisibleHours { start, end }, cx);
                    });
                })
        });

        let bg_trans_active_slider = cx.new(|cx| {
            let w = weak.clone();
            Slider::new(
                0.0,
                50.0,
                0.1,
                s_ref.map(|s| s.background_transparency).unwrap_or(0.0),
                &t,
                cx,
            )
            .format_value(format_pct)
            .on_change(move |v, _, cx| {
                let _ = w.update(cx, |this, cx| this.save_appearance_prefs(Some(v), None, None, None, cx));
            })
        });
        let bg_trans_inactive_slider = cx.new(|cx| {
            let w = weak.clone();
            Slider::new(
                0.0,
                50.0,
                0.1,
                s_ref
                    .map(|s| s.inactive_background_transparency)
                    .unwrap_or(0.0),
                &t,
                cx,
            )
            .format_value(format_pct)
            .on_change(move |v, _, cx| {
                let _ = w.update(cx, |this, cx| this.save_appearance_prefs(None, Some(v), None, None, cx));
            })
        });
        let event_trans_slider = cx.new(|cx| {
            let w = weak.clone();
            Slider::new(
                0.0,
                25.0,
                0.1,
                s_ref.map(|s| s.event_transparency).unwrap_or(0.0),
                &t,
                cx,
            )
            .format_value(format_pct)
            .on_change(move |v, _, cx| {
                let _ = w.update(cx, |this, cx| this.save_appearance_prefs(None, None, Some(v), None, cx));
            })
        });

        let temp_unit_select = cx.new(|cx| {
            let w = weak.clone();
            Select::new(
                vec![
                    SelectOption {
                        value: TemperatureUnit::Celsius,
                        label: "22°C".into(),
                    },
                    SelectOption {
                        value: TemperatureUnit::Fahrenheit,
                        label: "72°F".into(),
                    },
                ],
                s_ref
                    .map(|s| s.temperature_unit)
                    .unwrap_or(TemperatureUnit::Celsius),
                &t,
                cx,
            )
            .min_width(110.0)
            .on_change(move |&val, _, cx| {
                let _ = w.update(cx, |this, cx| {
                    this.save_setting_simple(Setting::TemperatureUnit(val), cx);
                });
            })
        });

        let weather_place_input = cx.new(|cx| {
            let w1 = weak.clone();
            let w2 = weak.clone();
            TextInput::new(weather_loc, "From your connection", &t, cx)
                .on_change(move |_, _, cx| {
                    let _ = w1.update(cx, |this, cx| {
                        this.weather_place_note = None;
                        cx.notify();
                    });
                })
                .on_submit(move |_, cx| {
                    let _ = w2.update(cx, |this, cx| {
                        let txt = this.weather_place_input.read(cx).value().to_string();
                        this.save_weather_place(Some(txt), cx);
                    });
                })
        });

        // Menu bar controls
        let mut menu_date_opts = vec![SelectOption {
            value: "general".to_string(),
            label: "Follow General date format".into(),
        }];
        for (df, lbl) in DATE_FORMATS {
            let v = match df {
                DateFormat::Locale => "locale",
                DateFormat::Mdy => "mdy",
                DateFormat::Dmy => "dmy",
                DateFormat::Iso => "iso",
                DateFormat::LongMdy => "long-mdy",
                DateFormat::LongDmy => "long-dmy",
            };
            menu_date_opts.push(SelectOption {
                value: v.to_string(),
                label: lbl.into(),
            });
        }
        menu_date_opts.push(SelectOption {
            value: "custom".to_string(),
            label: "Custom".into(),
        });
        let menu_date_fmt_select = cx.new(|cx| {
            let w = weak.clone();
            Select::new(
                menu_date_opts,
                s_ref
                    .map(|s| s.menubar_date_format.clone())
                    .unwrap_or_else(|| "general".into()),
                &t,
                cx,
            )
            .min_width(210.0)
            .on_change(move |val, _, cx| {
                let fmt = val.clone();
                let _ = w.update(cx, |this, cx| {
                    let custom = this.menu_date_custom_input.read(cx).value().to_string();
                    this.save_menu_date(fmt, custom, cx);
                });
            })
        });

        let menu_date_custom_input = cx.new(|cx| {
            let w = weak.clone();
            TextInput::new(menu_date_custom, "%-d", &t, cx).on_submit(move |_, cx| {
                let _ = w.update(cx, |this, cx| {
                    let custom = this.menu_date_custom_input.read(cx).value().to_string();
                    this.save_menu_date("custom".into(), custom, cx);
                });
            })
        });

        let label_horizon_opts = vec![
            SelectOption { value: 1, label: "1 hour".into() },
            SelectOption { value: 4, label: "4 hours".into() },
            SelectOption { value: 12, label: "12 hours".into() },
            SelectOption { value: 24, label: "24 hours".into() },
            SelectOption { value: 72, label: "3 days".into() },
            SelectOption { value: 168, label: "A week".into() },
            SelectOption { value: 336, label: "2 weeks".into() },
        ];
        let label_horizon_select = cx.new(|cx| {
            let w = weak.clone();
            Select::new(
                label_horizon_opts,
                s_ref.map(|s| s.menubar_label_hours).unwrap_or(24),
                &t,
                cx,
            )
            .min_width(150.0)
            .on_change(move |&hours, _, cx| {
                let _ = w.update(cx, |this, cx| {
                    this.save_menubar_prefs(None, None, None, Some(hours), "horizon", cx);
                });
            })
        });

        let meeting_format_input = cx.new(|cx| {
            let w = weak.clone();
            TextInput::new(meeting_format_text.clone(), DEFAULT_MENU_LABEL, &t, cx).on_change(
                move |txt, _, cx| {
                    let s = txt.to_string();
                    let _ = w.update(cx, |this, cx| {
                        this.meeting_format_text = s;
                        if let Some(("format", _, true)) = this.menubar_note_where {
                            let saved = this
                                .store
                                .read(cx)
                                .settings
                                .as_ref()
                                .map(|st| st.menubar_label_format.as_str())
                                .unwrap_or(DEFAULT_MENU_LABEL);
                            if this.meeting_format_text == saved {
                                this.menubar_note_where = None;
                            }
                        }
                        cx.notify();
                    });
                },
            )
        });

        let menubar_view_select = cx.new(|cx| {
            let w = weak.clone();
            Select::new(
                vec![
                    SelectOption { value: false, label: "Agenda list".into() },
                    SelectOption { value: true, label: "Full day view".into() },
                ],
                s_ref.map(|s| s.menubar_day_view).unwrap_or(false),
                &t,
                cx,
            )
            .min_width(160.0)
            .on_change(move |&day_view, _, cx| {
                let _ = w.update(cx, |this, cx| {
                    this.save_menubar_prefs(Some(day_view), None, None, None, "view", cx);
                });
            })
        });

        let join_opts: Vec<SelectOption<u32>> = [0u32, 1, 5, 10, 15, 30, 60]
            .into_iter()
            .map(|m| SelectOption {
                value: m,
                label: if m == 0 {
                    "At start time".into()
                } else {
                    format!("{m} minutes before").into()
                },
            })
            .collect();
        let menubar_join_select = cx.new(|cx| {
            let w = weak.clone();
            Select::new(
                join_opts,
                s_ref.map(|s| s.menubar_join_minutes).unwrap_or(5),
                &t,
                cx,
            )
            .min_width(180.0)
            .on_change(move |&jm, _, cx| {
                let _ = w.update(cx, |this, cx| {
                    this.save_menubar_prefs(None, None, Some(jm), None, "join", cx);
                });
            })
        });

        let menubar_earlier_select = cx.new(|cx| {
            let w = weak.clone();
            Select::new(
                vec![
                    SelectOption {
                        value: MenubarEarlier::Folded,
                        label: "Folded into one line".into(),
                    },
                    SelectOption {
                        value: MenubarEarlier::Off,
                        label: "Hidden".into(),
                    },
                ],
                s_ref
                    .map(|s| s.menubar_earlier)
                    .unwrap_or(MenubarEarlier::Folded),
                &t,
                cx,
            )
            .min_width(190.0)
            .on_change(move |&earlier, _, cx| {
                let _ = w.update(cx, |this, cx| {
                    this.save_menubar_sections(Some(earlier), None, None, "earlier", cx);
                });
            })
        });

        let ahead_opts: Vec<SelectOption<u32>> = (0u32..=6)
            .map(|n| SelectOption {
                value: n,
                label: match n {
                    0 => "None".into(),
                    1 => "1 day".into(),
                    _ => format!("{n} days").into(),
                },
            })
            .collect();
        let menubar_days_ahead_select = cx.new(|cx| {
            let w = weak.clone();
            Select::new(
                ahead_opts,
                s_ref.map(|s| s.menubar_days_ahead).unwrap_or(0),
                &t,
                cx,
            )
            .min_width(140.0)
            .on_change(move |&days, _, cx| {
                let _ = w.update(cx, |this, cx| {
                    this.save_menubar_sections(None, None, Some(days), "days", cx);
                });
            })
        });

        let quiet_titles_area = cx.new(|cx| {
            let w = weak.clone();
            TextArea::new(quiet_text.clone(), "Unavailable", &t, cx)
                .min_height_px(76.0)
                .max_height_px(140.0)
                .on_change(move |txt, _, cx| {
                    let s = txt.to_string();
                    let _ = w.update(cx, |this, cx| {
                        this.quiet_text = s;
                        cx.notify();
                    });
                })
        });

        let quiet_match_select = cx.new(|cx| {
            let w = weak.clone();
            Select::new(
                vec![
                    SelectOption {
                        value: QuietMatch::Exact,
                        label: "Exact title".into(),
                    },
                    SelectOption {
                        value: QuietMatch::Contains,
                        label: "Title contains".into(),
                    },
                ],
                s_ref.map(|s| s.quiet_match).unwrap_or(QuietMatch::Exact),
                &t,
                cx,
            )
            .min_width(160.0)
            .on_change(move |&matching, _, cx| {
                let _ = w.update(cx, |this, cx| {
                    this.save_quiet(None, Some(matching), None, None, "match", cx);
                });
            })
        });

        let calendar_panel = cx.new(|cx| CalendarGroupsPanelView::new(store.clone(), false, cx));

        let caldav_url_input = cx.new(|cx| TextInput::new("", "https://dav.example.com/", &t, cx));
        let caldav_email_input = cx.new(|cx| TextInput::new("", "Email or account name", &t, cx));
        let caldav_user_input =
            cx.new(|cx| TextInput::new("", "Username (when it differs from email)", &t, cx));
        let caldav_password_input = cx.new(|cx| TextInput::new("", "Password", &t, cx));
        let webcal_url_input =
            cx.new(|cx| TextInput::new("", "webcal://example.com/calendar.ics", &t, cx));
        let webcal_name_input = cx.new(|cx| TextInput::new("", "Name (optional)", &t, cx));

        let mut me = Self {
            store: store.clone(),
            active_tab: initial_tab,
            focus_handle: cx.focus_handle(),
            _sub: cx.observe(&store, Self::on_store_changed),
            interval_input,
            interval_note: None,
            duration_input,
            duration_note: None,
            history_select,
            default_cal_select,
            location_click_select,
            date_format_select,
            time_format_select,
            start_on_login_select,
            timezones,
            tz_choice,
            tz_filter_input,
            tz_picker_open: false,
            tz_restarting: false,
            z2_choice,
            z2_filter_input,
            z2_picker_open: false,
            previews: Vec::new(),
            auto_light_select,
            auto_dark_select,
            window_frame_select,
            default_view_select,
            week_view_select,
            scale_slider,
            visible_start_select,
            visible_end_select,
            bg_trans_active_slider,
            bg_trans_inactive_slider,
            event_trans_slider,
            temp_unit_select,
            weather_place_input,
            weather_place_note: None,
            weather_place_busy: false,
            hidden_events: None,
            menu_date_fmt_select,
            menu_date_custom_input,
            menu_date_note: None,
            label_horizon_select,
            meeting_format_input,
            meeting_format_text,
            menubar_view_select,
            menubar_join_select,
            menubar_earlier_select,
            menubar_days_ahead_select,
            menubar_note_where: None,
            menubar_busy: false,
            quiet_titles_area,
            quiet_text,
            quiet_match_select,
            quiet_note_where: None,
            calendar_panel,
            account_rows: if accounts.is_empty() {
                None
            } else {
                Some(accounts)
            },
            confirming_sign_out: None,
            signing_out: false,
            caldav_form: None,
            reconnecting: None,
            caldav_url_input,
            caldav_email_input,
            caldav_user_input,
            caldav_password_input,
            caldav_busy: false,
            webcal_form: false,
            webcal_url_input,
            webcal_name_input,
            webcal_busy: false,
            fallback_amount_inputs: Vec::new(),
            fallback_unit_selects: Vec::new(),
            update_check_state: UpdateCheckState::Idle,
            about_note: None,
            note: None,
        };

        me.rebuild_fallback_widgets(&fallback_mins, &t, cx);
        me.focus_handle.focus(window, cx);
        me.load_async_data(cx);
        me
    }

    pub fn active_tab(&self) -> SettingsTab {
        self.active_tab
    }

    pub fn set_tab(&mut self, tab: SettingsTab, cx: &mut Context<Self>) {
        self.active_tab = tab;
        self.note = None;
        if tab == SettingsTab::Appearance {
            self.load_previews(cx);
            self.load_hidden_events(cx);
        } else if tab == SettingsTab::Accounts {
            self.load_accounts(cx);
        }
        cx.notify();
    }

    pub fn interval_text(&self, cx: &App) -> String {
        self.interval_input.read(cx).value().to_string()
    }

    pub fn set_interval_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.interval_note = None;
        self.interval_input
            .update(cx, |i, cx| i.set_value(text.to_string(), cx));
    }

    pub fn interval_note(&self) -> Option<&(String, bool)> {
        self.interval_note.as_ref()
    }

    pub fn duration_text(&self, cx: &App) -> String {
        self.duration_input.read(cx).value().to_string()
    }

    pub fn set_duration_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.duration_note = None;
        self.duration_input
            .update(cx, |i, cx| i.set_value(text.to_string(), cx));
    }

    pub fn duration_note(&self) -> Option<&(String, bool)> {
        self.duration_note.as_ref()
    }

    pub fn set_quiet_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.quiet_text = text.to_string();
        self.quiet_titles_area
            .update(cx, |a, cx| a.set_value(text.to_string(), cx));
        cx.notify();
    }

    pub fn quiet_text(&self) -> &str {
        &self.quiet_text
    }

    pub fn quiet_note(&self) -> Option<&(&'static str, String, bool)> {
        self.quiet_note_where.as_ref()
    }

    pub fn hidden_event_count(&self) -> usize {
        self.hidden_events.as_ref().map_or(0, Vec::len)
    }

    pub fn account_count(&self, cx: &App) -> usize {
        self.account_rows
            .as_ref()
            .map(|r| r.len())
            .unwrap_or_else(|| {
                self.store
                    .read(cx)
                    .status
                    .as_ref()
                    .map_or(0, |s| s.accounts.len())
            })
    }

    pub fn is_caldav_form_open(&self) -> Option<CaldavKind> {
        self.caldav_form
    }

    pub fn is_webcal_form_open(&self) -> bool {
        self.webcal_form
    }

    pub fn close(&self, cx: &mut Context<Self>) {
        self.store.update(cx, |s, cx| {
            s.overlays
                .retain(|o| !matches!(o, OverlayLayer::SettingsModal(_)));
            cx.notify();
        });
    }

    fn load_async_data(&mut self, cx: &mut Context<Self>) {
        self.store.update(cx, |s, cx| s.refresh_settings(cx));
        self.load_previews(cx);
        self.load_hidden_events(cx);
        self.load_accounts(cx);
    }

    fn load_previews(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.store.read(cx).backend.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let res = backend
                .run(|state| async move { crate::appearance_previews(&state).await })
                .await;
            let _ = this.update(cx, |view, cx| {
                if let Ok(list) = res {
                    view.previews = list
                        .into_iter()
                        .map(|p| (p.appearance, p.palette))
                        .collect();
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn load_hidden_events(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.store.read(cx).backend.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let res = backend
                .run(|state| async move { crate::hidden::hidden_events(&state).await })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.hidden_events = Some(res.unwrap_or_default());
                cx.notify();
            });
        })
        .detach();
    }

    fn load_accounts(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.store.read(cx).backend.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let res = backend
                .run(|state| async move { crate::accounts::list_accounts(&state).await })
                .await;
            let _ = this.update(cx, |view, cx| {
                if let Ok(rows) = res {
                    view.account_rows = Some(rows);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn on_store_changed(&mut self, store: Entity<CalendarStore>, cx: &mut Context<Self>) {
        let (t, settings_opt, calendars) = {
            let s = store.read(cx);
            (s.tokens.clone(), s.settings.clone(), s.calendars.clone())
        };
        for inp in [
            &self.interval_input,
            &self.duration_input,
            &self.tz_filter_input,
            &self.z2_filter_input,
            &self.weather_place_input,
            &self.menu_date_custom_input,
            &self.meeting_format_input,
            &self.caldav_url_input,
            &self.caldav_email_input,
            &self.caldav_user_input,
            &self.caldav_password_input,
            &self.webcal_url_input,
            &self.webcal_name_input,
        ] {
            inp.update(cx, |i, cx| i.set_tokens(t.clone(), cx));
        }
        self.quiet_titles_area
            .update(cx, |a, cx| a.set_tokens(t.clone(), cx));

        self.history_select
            .update(cx, |sel, cx| sel.set_tokens(t.clone(), cx));
        self.default_cal_select.update(cx, |sel, cx| {
            sel.set_tokens(t.clone(), cx);
            sel.set_options(default_cal_options(&calendars), cx);
        });
        self.location_click_select
            .update(cx, |sel, cx| sel.set_tokens(t.clone(), cx));
        self.date_format_select
            .update(cx, |sel, cx| sel.set_tokens(t.clone(), cx));
        self.time_format_select
            .update(cx, |sel, cx| sel.set_tokens(t.clone(), cx));
        self.start_on_login_select
            .update(cx, |sel, cx| sel.set_tokens(t.clone(), cx));
        self.auto_light_select
            .update(cx, |sel, cx| sel.set_tokens(t.clone(), cx));
        self.auto_dark_select
            .update(cx, |sel, cx| sel.set_tokens(t.clone(), cx));
        self.window_frame_select
            .update(cx, |sel, cx| sel.set_tokens(t.clone(), cx));
        self.default_view_select
            .update(cx, |sel, cx| sel.set_tokens(t.clone(), cx));
        self.week_view_select
            .update(cx, |sel, cx| sel.set_tokens(t.clone(), cx));
        self.scale_slider
            .update(cx, |sl, cx| sl.set_tokens(t.clone(), cx));
        self.visible_start_select
            .update(cx, |sel, cx| sel.set_tokens(t.clone(), cx));
        self.visible_end_select
            .update(cx, |sel, cx| sel.set_tokens(t.clone(), cx));
        self.bg_trans_active_slider
            .update(cx, |sl, cx| sl.set_tokens(t.clone(), cx));
        self.bg_trans_inactive_slider
            .update(cx, |sl, cx| sl.set_tokens(t.clone(), cx));
        self.event_trans_slider
            .update(cx, |sl, cx| sl.set_tokens(t.clone(), cx));
        self.temp_unit_select
            .update(cx, |sel, cx| sel.set_tokens(t.clone(), cx));
        self.menu_date_fmt_select
            .update(cx, |sel, cx| sel.set_tokens(t.clone(), cx));
        self.label_horizon_select
            .update(cx, |sel, cx| sel.set_tokens(t.clone(), cx));
        self.menubar_view_select
            .update(cx, |sel, cx| sel.set_tokens(t.clone(), cx));
        self.menubar_join_select
            .update(cx, |sel, cx| sel.set_tokens(t.clone(), cx));
        self.menubar_earlier_select
            .update(cx, |sel, cx| sel.set_tokens(t.clone(), cx));
        self.menubar_days_ahead_select
            .update(cx, |sel, cx| sel.set_tokens(t.clone(), cx));
        self.quiet_match_select
            .update(cx, |sel, cx| sel.set_tokens(t.clone(), cx));

        if let Some(s) = settings_opt {
            self.sync_widgets_from_settings(&s, &t, cx);
        }
        cx.notify();
    }

    fn sync_widgets_from_settings(
        &mut self,
        s: &AppSettings,
        t: &ThemeTokens,
        cx: &mut Context<Self>,
    ) {
        self.history_select
            .update(cx, |sel, cx| sel.set_selected(s.history_span, cx));
        self.default_cal_select
            .update(cx, |sel, cx| sel.set_selected(s.default_calendar_id, cx));
        self.location_click_select.update(cx, |sel, cx| {
            sel.set_selected(location_click_shown(Some(s)), cx)
        });
        self.date_format_select
            .update(cx, |sel, cx| sel.set_selected(s.date_format, cx));
        self.time_format_select
            .update(cx, |sel, cx| sel.set_selected(s.time_format, cx));
        self.start_on_login_select
            .update(cx, |sel, cx| sel.set_selected(s.start_on_login, cx));

        self.auto_light_select
            .update(cx, |sel, cx| sel.set_selected(s.auto_light_theme, cx));
        self.auto_dark_select
            .update(cx, |sel, cx| sel.set_selected(s.auto_dark_theme, cx));
        if let Some(wf) = s.window_frame {
            self.window_frame_select
                .update(cx, |sel, cx| sel.set_selected(wf, cx));
        }
        let def_view_cur = if s.default_view_follows_last {
            DefaultViewChoice::Last
        } else {
            DefaultViewChoice::Fixed(s.default_view)
        };
        self.default_view_select
            .update(cx, |sel, cx| sel.set_selected(def_view_cur, cx));
        let week_view_cur = if s.week_starts_today {
            WeekViewChoice::Rolling(s.week_view_days)
        } else {
            WeekViewChoice::Fixed(s.week_start)
        };
        self.week_view_select
            .update(cx, |sel, cx| sel.set_selected(week_view_cur, cx));
        self.scale_slider.update(cx, |sl, cx| {
            sl.set_value(f64::from(s.interface_scale_percent), cx)
        });
        self.visible_start_select.update(cx, |sel, cx| {
            sel.set_options(visible_start_options(s.visible_end_hour, s.time_format), cx);
            sel.set_selected(s.visible_start_hour, cx);
        });
        self.visible_end_select.update(cx, |sel, cx| {
            sel.set_options(visible_end_options(s.visible_start_hour, s.time_format), cx);
            sel.set_selected(s.visible_end_hour, cx);
        });
        self.bg_trans_active_slider
            .update(cx, |sl, cx| sl.set_value(s.background_transparency, cx));
        self.bg_trans_inactive_slider.update(cx, |sl, cx| {
            sl.set_value(s.inactive_background_transparency, cx)
        });
        self.event_trans_slider
            .update(cx, |sl, cx| sl.set_value(s.event_transparency, cx));
        self.temp_unit_select
            .update(cx, |sel, cx| sel.set_selected(s.temperature_unit, cx));

        self.menu_date_fmt_select.update(cx, |sel, cx| {
            sel.set_selected(s.menubar_date_format.clone(), cx)
        });
        self.label_horizon_select
            .update(cx, |sel, cx| sel.set_selected(s.menubar_label_hours, cx));
        self.menubar_view_select
            .update(cx, |sel, cx| sel.set_selected(s.menubar_day_view, cx));
        self.menubar_join_select
            .update(cx, |sel, cx| sel.set_selected(s.menubar_join_minutes, cx));
        self.menubar_earlier_select
            .update(cx, |sel, cx| sel.set_selected(s.menubar_earlier, cx));
        self.menubar_days_ahead_select
            .update(cx, |sel, cx| sel.set_selected(s.menubar_days_ahead, cx));
        self.quiet_match_select
            .update(cx, |sel, cx| sel.set_selected(s.quiet_match, cx));

        self.rebuild_fallback_widgets(&s.fallback_reminder_minutes, t, cx);
    }

    fn rebuild_fallback_widgets(
        &mut self,
        minutes: &[i64],
        t: &ThemeTokens,
        cx: &mut Context<Self>,
    ) {
        self.fallback_amount_inputs.clear();
        self.fallback_unit_selects.clear();
        let weak = cx.weak_entity();
        let unit_opts = vec![
            SelectOption {
                value: ReminderUnit::Minutes,
                label: "minutes".into(),
            },
            SelectOption {
                value: ReminderUnit::Hours,
                label: "hours".into(),
            },
            SelectOption {
                value: ReminderUnit::Days,
                label: "days".into(),
            },
            SelectOption {
                value: ReminderUnit::Weeks,
                label: "weeks".into(),
            },
        ];

        for (i, &m) in minutes.iter().enumerate() {
            let amt = reminder_amount_of(m);
            let unit = reminder_unit_of(m);
            let w_amt1 = weak.clone();
            let w_amt2 = weak.clone();
            let inp = cx.new(|cx| {
                TextInput::new(amt.to_string(), "15", t, cx)
                    .on_submit(move |_, cx| {
                        let _ = w_amt1.update(cx, |this, cx| this.commit_fallback_row_amount(i, cx));
                    })
                    .on_change(move |txt, _, cx| {
                        if let Ok(n) = txt.trim().parse::<i64>() {
                            let _ = w_amt2.update(cx, |this, cx| {
                                this.update_fallback_row_amount(i, n, cx);
                            });
                        }
                    })
            });
            let w_unit = weak.clone();
            let sel = cx.new(|cx| {
                Select::new(unit_opts.clone(), unit, t, cx)
                    .min_width(105.0)
                    .on_change(move |&next_unit, _, cx| {
                        let _ = w_unit.update(cx, |this, cx| {
                            this.update_fallback_row_unit(i, next_unit, cx);
                        });
                    })
            });
            self.fallback_amount_inputs.push(inp);
            self.fallback_unit_selects.push(sel);
        }
    }

    pub fn save_interval(&mut self, cx: &mut Context<Self>) {
        let raw = self.interval_input.read(cx).value().trim().to_string();
        let Ok(minutes) = raw.parse::<i64>() else {
            self.interval_note = Some(("Enter a whole number of minutes.".into(), true));
            cx.notify();
            return;
        };
        let Some(backend) = self.store.read(cx).backend.clone() else {
            return;
        };
        self.interval_note = None;
        let ms = minutes.saturating_mul(60_000);
        cx.spawn(async move |this, cx| {
            let b = backend.clone();
            let res = backend
                .run(move |_| async move {
                    crate::settings::set_setting(&b, Setting::SyncIntervalMs(ms)).await
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                match res {
                    Ok(s) => {
                        view.store.update(cx, |st, cx| {
                            st.apply_settings_snapshot(s);
                            cx.notify();
                        });
                        view.interval_note = Some(("Saved.".into(), false));
                    }
                    Err(e) => {
                        view.interval_note = Some((e, true));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn save_duration(&mut self, cx: &mut Context<Self>) {
        let raw = self.duration_input.read(cx).value().trim().to_string();
        let Ok(minutes) = raw.parse::<u32>() else {
            self.duration_note = Some(("Enter a positive whole number of minutes.".into(), true));
            cx.notify();
            return;
        };
        if minutes == 0 {
            self.duration_note = Some(("Enter a positive whole number of minutes.".into(), true));
            cx.notify();
            return;
        }
        let Some(backend) = self.store.read(cx).backend.clone() else {
            return;
        };
        self.duration_note = None;
        cx.spawn(async move |this, cx| {
            let b = backend.clone();
            let res = backend
                .run(move |_| async move {
                    crate::settings::set_setting(&b, Setting::DefaultEventDurationMinutes(minutes))
                        .await
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                match res {
                    Ok(s) => {
                        let stored = s.default_event_duration_minutes.to_string();
                        view.duration_input
                            .update(cx, |inp, cx| inp.set_value(stored, cx));
                        view.store.update(cx, |st, cx| {
                            st.apply_settings_snapshot(s);
                            cx.notify();
                        });
                        view.duration_note = Some(("Saved.".into(), false));
                    }
                    Err(e) => {
                        view.duration_note = Some((e, true));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn save_setting_simple(&mut self, setting: Setting, cx: &mut Context<Self>) {
        let Some(backend) = self.store.read(cx).backend.clone() else {
            return;
        };
        let is_auto_pair = matches!(
            setting,
            Setting::AutoLightTheme(_) | Setting::AutoDarkTheme(_)
        );
        let is_font = matches!(setting, Setting::UseOmarchyFont(_));
        self.note = None;
        cx.spawn(async move |this, cx| {
            let b = backend.clone();
            let res = backend
                .run(move |_| async move { crate::settings::set_setting(&b, setting).await })
                .await;
            let _ = this.update(cx, |view, cx| {
                match res {
                    Ok(s) => {
                        view.store.update(cx, |st, cx| {
                            st.apply_settings_snapshot(s);
                            if is_font {
                                st.refresh_font(cx);
                            }
                            st.load_active_view(cx);
                            cx.notify();
                        });
                        if is_auto_pair {
                            view.load_previews(cx);
                        }
                    }
                    Err(e) => {
                        view.note = Some((e, true));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn save_week_view(&mut self, choice: WeekViewChoice, cx: &mut Context<Self>) {
        let Some(backend) = self.store.read(cx).backend.clone() else {
            return;
        };
        self.note = None;
        cx.spawn(async move |this, cx| {
            let b = backend.clone();
            let res = backend
                .run(move |_| async move {
                    match choice {
                        WeekViewChoice::Rolling(days) => {
                            crate::settings::set_setting(&b, Setting::WeekViewDays(days)).await?;
                            crate::settings::set_setting(&b, Setting::WeekStartsToday(true)).await
                        }
                        WeekViewChoice::Fixed(ws) => {
                            crate::settings::set_setting(&b, Setting::WeekStart(ws)).await
                        }
                    }
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                match res {
                    Ok(s) => {
                        view.store.update(cx, |st, cx| {
                            st.apply_settings_snapshot(s);
                            st.load_active_view(cx);
                            cx.notify();
                        });
                    }
                    Err(e) => view.note = Some((e, true)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn save_appearance_prefs(
        &mut self,
        bg_active: Option<f64>,
        bg_inactive: Option<f64>,
        ev_trans: Option<f64>,
        corners: Option<EventCornerStyle>,
        cx: &mut Context<Self>,
    ) {
        let Some(cur) = self.store.read(cx).settings.clone() else {
            return;
        };
        let next_bg = bg_active.unwrap_or(cur.background_transparency);
        let next_in = bg_inactive.unwrap_or(cur.inactive_background_transparency);
        let next_ev = ev_trans.unwrap_or(cur.event_transparency);
        let next_co = corners.unwrap_or(cur.event_corner_style);
        self.save_setting_simple(
            Setting::AppearancePreferences {
                background_transparency: next_bg,
                event_transparency: next_ev,
                event_corner_style: next_co,
                inactive_background_transparency: Some(next_in),
            },
            cx,
        );
    }

    fn apply_display_tz(&mut self, cx: &mut Context<Self>) {
        let tz = self.tz_choice.clone();
        self.tz_restarting = true;
        self.note = None;
        cx.notify();
        let Some(backend) = self.store.read(cx).backend.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let b = backend.clone();
            let tz_opt = (!tz.is_empty()).then_some(tz);
            let res = backend
                .run(move |_| async move { crate::settings::set_display_timezone(&b, tz_opt).await })
                .await;
            let _ = this.update(cx, |view, cx| {
                if let Err(e) = res {
                    view.tz_restarting = false;
                    view.note = Some((e, true));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn apply_second_tz(&mut self, cx: &mut Context<Self>) {
        let tz_opt = (!self.z2_choice.is_empty()).then_some(self.z2_choice.clone());
        self.save_setting_simple(Setting::SecondTimezone(tz_opt), cx);
    }

    fn save_weather_place(&mut self, name: Option<String>, cx: &mut Context<Self>) {
        if self.weather_place_busy {
            return;
        }
        let Some(backend) = self.store.read(cx).backend.clone() else {
            return;
        };
        self.weather_place_busy = true;
        self.weather_place_note = None;
        let trimmed = name
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        cx.notify();

        cx.spawn(async move |this, cx| {
            let b = backend.clone();
            let res = backend
                .run(move |_| async move { crate::weather::set_weather_location(&b, trimmed).await })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.weather_place_busy = false;
                match res {
                    Ok(s) => {
                        let msg = match &s.weather_location {
                            Some(loc) => format!("Forecast for {loc}"),
                            None => "Back to your connection’s location".to_string(),
                        };
                        let place_val = s.weather_location.clone().unwrap_or_default();
                        view.weather_place_input
                            .update(cx, |i, cx| i.set_value(place_val, cx));
                        view.weather_place_note = Some((msg, false));
                        view.store.update(cx, |st, cx| {
                            st.apply_settings_snapshot(s);
                            st.refresh_weather(cx);
                            cx.notify();
                        });
                    }
                    Err(e) => {
                        view.weather_place_note =
                            Some((e.trim_start_matches("Error: ").to_string(), true));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn save_show_date(&mut self, on: bool, cx: &mut Context<Self>) {
        self.menu_date_note = Some("Applying…".into());
        cx.notify();
        let Some(backend) = self.store.read(cx).backend.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let b = backend.clone();
            let res = backend
                .run(move |_| async move { crate::settings::set_setting(&b, Setting::ShowDate(on)).await })
                .await;
            let _ = this.update(cx, |view, cx| {
                match res {
                    Ok(s) => {
                        view.menu_date_note = Some("Saved".into());
                        view.store.update(cx, |st, cx| {
                            st.apply_settings_snapshot(s);
                            cx.notify();
                        });
                    }
                    Err(e) => view.menu_date_note = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn save_menu_date(&mut self, format: String, custom: String, cx: &mut Context<Self>) {
        let Some(backend) = self.store.read(cx).backend.clone() else {
            return;
        };
        self.menu_date_note = None;
        cx.spawn(async move |this, cx| {
            let b = backend.clone();
            let res = backend
                .run(move |_| async move {
                    crate::settings::set_setting(&b, Setting::MenubarDateFormat { format, custom })
                        .await
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                match res {
                    Ok(s) => {
                        let cust = s.menubar_date_custom.clone();
                        view.menu_date_custom_input
                            .update(cx, |i, cx| i.set_value(cust, cx));
                        view.menu_date_note = None;
                        view.store.update(cx, |st, cx| {
                            st.apply_settings_snapshot(s);
                            cx.notify();
                        });
                    }
                    Err(e) => view.menu_date_note = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn save_menubar_prefs(
        &mut self,
        day_view: Option<bool>,
        label: Option<bool>,
        join_minutes: Option<u32>,
        label_hours: Option<u32>,
        where_key: &'static str,
        cx: &mut Context<Self>,
    ) {
        let Some(cur) = self.store.read(cx).settings.clone() else {
            return;
        };
        let Some(backend) = self.store.read(cx).backend.clone() else {
            return;
        };
        let setting = Setting::MenubarPreferences {
            day_view: day_view.unwrap_or(cur.menubar_day_view),
            label: label.unwrap_or(cur.menubar_label),
            join_minutes: join_minutes.unwrap_or(cur.menubar_join_minutes),
            label_hours: label_hours.unwrap_or(cur.menubar_label_hours),
        };
        self.menubar_busy = true;
        self.menubar_note_where = Some((where_key, "Applying…".into(), false));
        cx.notify();

        cx.spawn(async move |this, cx| {
            let b = backend.clone();
            let res = backend
                .run(move |_| async move { crate::settings::set_setting(&b, setting).await })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.menubar_busy = false;
                match res {
                    Ok(s) => {
                        view.menubar_note_where = Some((where_key, "Saved".into(), false));
                        view.store.update(cx, |st, cx| {
                            st.apply_settings_snapshot(s);
                            cx.notify();
                        });
                    }
                    Err(e) => view.menubar_note_where = Some((where_key, e, true)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn save_meeting_format(&mut self, template: String, cx: &mut Context<Self>) {
        let Some(backend) = self.store.read(cx).backend.clone() else {
            return;
        };
        self.menubar_busy = true;
        self.menubar_note_where = Some(("format", "Applying…".into(), false));
        cx.notify();
        cx.spawn(async move |this, cx| {
            let b = backend.clone();
            let res = backend
                .run(move |_| async move {
                    crate::settings::set_setting(&b, Setting::MenubarLabelFormat(template)).await
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.menubar_busy = false;
                match res {
                    Ok(s) => {
                        view.meeting_format_text = s.menubar_label_format.clone();
                        view.meeting_format_input.update(cx, |i, cx| {
                            i.set_value(s.menubar_label_format.clone(), cx)
                        });
                        view.menubar_note_where = Some(("format", "Saved".into(), false));
                        view.store.update(cx, |st, cx| {
                            st.apply_settings_snapshot(s);
                            cx.notify();
                        });
                    }
                    Err(e) => view.menubar_note_where = Some(("format", e, true)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn save_menubar_sections(
        &mut self,
        earlier: Option<MenubarEarlier>,
        tomorrow: Option<bool>,
        days_ahead: Option<u32>,
        where_key: &'static str,
        cx: &mut Context<Self>,
    ) {
        let Some(cur) = self.store.read(cx).settings.clone() else {
            return;
        };
        let Some(backend) = self.store.read(cx).backend.clone() else {
            return;
        };
        let setting = Setting::MenubarSections {
            earlier: earlier
                .unwrap_or(cur.menubar_earlier)
                .as_str()
                .to_string(),
            tomorrow: tomorrow.unwrap_or(cur.menubar_tomorrow),
            days_ahead: days_ahead.unwrap_or(cur.menubar_days_ahead),
        };
        self.menubar_busy = true;
        self.menubar_note_where = Some((where_key, "Applying…".into(), false));
        cx.notify();

        cx.spawn(async move |this, cx| {
            let b = backend.clone();
            let res = backend
                .run(move |_| async move { crate::settings::set_setting(&b, setting).await })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.menubar_busy = false;
                match res {
                    Ok(s) => {
                        view.menubar_note_where = Some((where_key, "Saved".into(), false));
                        view.store.update(cx, |st, cx| {
                            st.apply_settings_snapshot(s);
                            cx.notify();
                        });
                    }
                    Err(e) => view.menubar_note_where = Some((where_key, e, true)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn quiet_list(&self) -> Vec<String> {
        self.quiet_text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_string)
            .collect()
    }

    pub fn save_quiet_titles(&mut self, cx: &mut Context<Self>) {
        let list = self.quiet_list();
        self.save_quiet(Some(list), None, None, None, "titles", cx);
    }

    fn save_quiet(
        &mut self,
        titles: Option<Vec<String>>,
        matching: Option<QuietMatch>,
        menubar: Option<bool>,
        reminders: Option<bool>,
        where_key: &'static str,
        cx: &mut Context<Self>,
    ) {
        let Some(cur) = self.store.read(cx).settings.clone() else {
            return;
        };
        let Some(backend) = self.store.read(cx).backend.clone() else {
            return;
        };
        let setting = Setting::QuietEvents {
            titles: titles.unwrap_or_else(|| cur.quiet_titles.clone()),
            matching: matching.unwrap_or(cur.quiet_match),
            menubar: menubar.unwrap_or(cur.quiet_menubar),
            reminders: reminders.unwrap_or(cur.quiet_reminders),
        };
        self.menubar_busy = true;
        self.quiet_note_where = Some((where_key, "Applying…".into(), false));
        cx.notify();

        cx.spawn(async move |this, cx| {
            let b = backend.clone();
            let res = backend
                .run(move |_| async move { crate::settings::set_setting(&b, setting).await })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.menubar_busy = false;
                match res {
                    Ok(s) => {
                        if where_key == "titles" {
                            view.quiet_text = s.quiet_titles.join("\n");
                            view.quiet_titles_area
                                .update(cx, |a, cx| a.set_value(view.quiet_text.clone(), cx));
                        }
                        view.quiet_note_where = Some((where_key, "Saved".into(), false));
                        view.store.update(cx, |st, cx| {
                            st.apply_settings_snapshot(s);
                            cx.notify();
                        });
                    }
                    Err(e) => view.quiet_note_where = Some((where_key, e, true)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn unhide_one(&mut self, calendar_id: i64, gid: String, cx: &mut Context<Self>) {
        let Some(backend) = self.store.read(cx).backend.clone() else {
            return;
        };
        self.note = None;
        cx.spawn(async move |this, cx| {
            let g = gid.clone();
            let res = backend
                .run(move |state| async move { crate::hidden::unhide_event(&state, calendar_id, g).await })
                .await;
            let _ = this.update(cx, |view, cx| {
                match res {
                    Ok(()) => {
                        if let Some(ref mut list) = view.hidden_events {
                            list.retain(|h| !(h.calendar_id == calendar_id && h.gid == gid));
                        }
                        view.store.update(cx, |st, cx| st.load_active_view(cx));
                    }
                    Err(e) => view.note = Some((e, true)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn save_fallback(&mut self, minutes: Vec<i64>, cx: &mut Context<Self>) {
        let Some(backend) = self.store.read(cx).backend.clone() else {
            return;
        };
        self.note = None;
        cx.spawn(async move |this, cx| {
            let b = backend.clone();
            let res = backend
                .run(move |_| async move {
                    crate::settings::set_setting(&b, Setting::FallbackReminderMinutes(minutes)).await
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                match res {
                    Ok(s) => {
                        let t = view.store.read(cx).tokens.clone();
                        let mins = s.fallback_reminder_minutes.clone();
                        view.rebuild_fallback_widgets(&mins, &t, cx);
                        view.store.update(cx, |st, cx| {
                            st.apply_settings_snapshot(s);
                            cx.notify();
                        });
                    }
                    Err(e) => view.note = Some((e, true)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn update_fallback_row_amount(&mut self, idx: usize, amount: i64, cx: &mut Context<Self>) {
        let Some(cur) = self.store.read(cx).settings.as_ref().map(|s| s.fallback_reminder_minutes.clone()) else {
            return;
        };
        if idx >= cur.len() || amount < 0 {
            return;
        }
        let unit = reminder_unit_of(cur[idx]);
        let capped = amount.min(reminder_max(unit));
        let mut next = cur;
        next[idx] = capped * unit.minutes();
        self.save_fallback(next, cx);
    }

    fn commit_fallback_row_amount(&mut self, idx: usize, cx: &mut Context<Self>) {
        let Some(inp) = self.fallback_amount_inputs.get(idx) else {
            return;
        };
        if let Ok(n) = inp.read(cx).value().trim().parse::<i64>() {
            self.update_fallback_row_amount(idx, n, cx);
        }
    }

    fn update_fallback_row_unit(&mut self, idx: usize, unit: ReminderUnit, cx: &mut Context<Self>) {
        let Some(cur) = self.store.read(cx).settings.as_ref().map(|s| s.fallback_reminder_minutes.clone()) else {
            return;
        };
        if idx >= cur.len() {
            return;
        }
        let amt = reminder_amount_of(cur[idx]).min(reminder_max(unit));
        let mut next = cur;
        next[idx] = amt * unit.minutes();
        self.save_fallback(next, cx);
    }

    pub fn open_caldav_form(&mut self, kind: CaldavKind, cx: &mut Context<Self>) {
        self.note = None;
        self.webcal_form = false;
        self.reconnecting = None;
        self.caldav_form = Some(kind);
        self.caldav_url_input.update(cx, |i, cx| i.set_value("", cx));
        self.caldav_email_input.update(cx, |i, cx| {
            i.set_disabled(false, cx);
            i.set_value("", cx);
        });
        self.caldav_user_input.update(cx, |i, cx| i.set_value("", cx));
        self.caldav_password_input
            .update(cx, |i, cx| i.set_value("", cx));
        cx.notify();
    }

    fn open_reconnect(&mut self, row: &AccountVm, cx: &mut Context<Self>) {
        self.note = None;
        self.webcal_form = false;
        let is_icloud = row
            .server_url
            .as_deref()
            .is_some_and(|u| u.trim_end_matches('/') == omacal_caldav::ICLOUD_BASE.trim_end_matches('/'));
        self.caldav_form = Some(if is_icloud {
            CaldavKind::Icloud
        } else {
            CaldavKind::Caldav
        });
        self.reconnecting = Some(row.email.clone());
        let url = if is_icloud {
            String::new()
        } else {
            row.server_url.clone().unwrap_or_default()
        };
        let email = row.email.clone();
        let user = row.username.clone().unwrap_or_default();
        self.caldav_url_input
            .update(cx, |i, cx| i.set_value(url, cx));
        self.caldav_email_input.update(cx, |i, cx| {
            i.set_value(email, cx);
            i.set_disabled(true, cx);
        });
        self.caldav_user_input
            .update(cx, |i, cx| i.set_value(user, cx));
        self.caldav_password_input
            .update(cx, |i, cx| i.set_value("", cx));
        cx.notify();
    }

    fn submit_caldav(&mut self, cx: &mut Context<Self>) {
        let Some(kind) = self.caldav_form else {
            return;
        };
        if self.caldav_busy {
            return;
        }
        let Some(backend) = self.store.read(cx).backend.clone() else {
            return;
        };
        let kind_str = match kind {
            CaldavKind::Icloud => "icloud".to_string(),
            CaldavKind::Caldav => "caldav".to_string(),
        };
        let server_url = if kind == CaldavKind::Caldav {
            Some(self.caldav_url_input.read(cx).value().to_string())
        } else {
            None
        };
        let email = self.caldav_email_input.read(cx).value().to_string();
        let username = if kind == CaldavKind::Caldav {
            Some(self.caldav_user_input.read(cx).value().to_string())
        } else {
            None
        };
        let password = self.caldav_password_input.read(cx).value().to_string();
        let again = self.reconnecting.is_some();

        self.note = None;
        self.caldav_busy = true;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let res = backend
                .run(move |state| async move {
                    crate::caldav_account::connect_caldav(
                        &state, kind_str, server_url, email, username, password,
                    )
                    .await
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.caldav_busy = false;
                match res {
                    Ok(email) => {
                        view.caldav_form = None;
                        view.reconnecting = None;
                        view.caldav_email_input
                            .update(cx, |i, cx| i.set_disabled(false, cx));
                        let msg = if again {
                            format!("{email} reconnected. Its calendars sync again.")
                        } else {
                            format!("{email} connected. Its calendars are in the list — pick which to show under Calendars.")
                        };
                        view.note = Some((msg, false));
                        view.load_accounts(cx);
                        view.store.update(cx, |st, cx| {
                            st.refresh_accounts(cx);
                            st.refresh_calendars(cx);
                            st.sync_now(None, cx);
                        });
                    }
                    Err(e) => view.note = Some((e, true)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn open_webcal_form(&mut self, cx: &mut Context<Self>) {
        self.note = None;
        self.caldav_form = None;
        self.reconnecting = None;
        self.webcal_form = true;
        self.webcal_url_input
            .update(cx, |i, cx| i.set_value("", cx));
        self.webcal_name_input
            .update(cx, |i, cx| i.set_value("", cx));
        cx.notify();
    }

    fn submit_webcal(&mut self, cx: &mut Context<Self>) {
        if !self.webcal_form || self.webcal_busy {
            return;
        }
        let Some(backend) = self.store.read(cx).backend.clone() else {
            return;
        };
        let url = self.webcal_url_input.read(cx).value().to_string();
        let raw_name = self.webcal_name_input.read(cx).value().trim().to_string();
        let name = (!raw_name.is_empty()).then_some(raw_name);
        self.note = None;
        self.webcal_busy = true;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let res = backend
                .run(move |state| async move {
                    crate::webcal_subscription::subscribe_webcal(&state, url, name).await
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.webcal_busy = false;
                match res {
                    Ok(cal_id) => {
                        view.webcal_form = false;
                        view.webcal_url_input
                            .update(cx, |i, cx| i.set_value("", cx));
                        view.webcal_name_input
                            .update(cx, |i, cx| i.set_value("", cx));
                        view.note = Some((
                            "Subscribed. The feed syncs with everything else — pick which to show under Calendars.".into(),
                            false,
                        ));
                        view.load_accounts(cx);
                        view.store.update(cx, |st, cx| {
                            st.refresh_accounts(cx);
                            st.refresh_calendars(cx);
                            st.sync_now(Some(cal_id), cx);
                        });
                    }
                    Err(e) => view.note = Some((e, true)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn do_sign_out(&mut self, row: AccountVm, cx: &mut Context<Self>) {
        if self.signing_out {
            return;
        }
        let Some(backend) = self.store.read(cx).backend.clone() else {
            return;
        };
        self.note = None;
        self.signing_out = true;
        cx.notify();

        let id = row.id;
        let provider = row.provider.clone();
        let email = row.email.clone();
        cx.spawn(async move |this, cx| {
            let res = backend
                .run(move |state| async move { crate::accounts::sign_out(&state, id).await })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.signing_out = false;
                match res {
                    Ok(accounts) => {
                        view.confirming_sign_out = None;
                        view.account_rows = Some(accounts.iter().map(clone_account_vm).collect());
                        let msg = match provider.as_str() {
                            "caldav" => format!("{email} signed out and its local data removed. To revoke the password itself, visit your provider (for iCloud: account.apple.com)."),
                            "webcal" => format!("{email} unsubscribed and its local data removed. The feed itself is untouched."),
                            _ => format!("{email} signed out, its access revoked, and its local data removed."),
                        };
                        view.note = Some((msg, false));
                        view.store.update(cx, |st, cx| {
                            st.accounts = accounts;
                            st.refresh_after_sync(cx);
                        });
                    }
                    Err(e) => view.note = Some((e, true)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn check_updates_now(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = self.store.read(cx).backend.clone() else {
            return;
        };
        self.update_check_state = UpdateCheckState::Checking;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let res = crate::update::check_for_update(&backend).await;
            let _ = this.update(cx, |view, cx| {
                view.update_check_state = match res {
                    Ok(Some(notice)) => {
                        let ver = notice.version.clone();
                        view.store.update(cx, |st, cx| {
                            if let Some(ref mut status) = st.status {
                                status.update = Some(notice);
                            }
                            cx.notify();
                        });
                        UpdateCheckState::Available(ver)
                    }
                    Ok(None) => UpdateCheckState::UpToDate,
                    Err(e) => UpdateCheckState::Failed(e.trim_start_matches("Error: ").to_string()),
                };
                cx.notify();
            });
        })
        .detach();
    }

    fn render_general_tab(&mut self, s: Option<&AppSettings>, t: &ThemeTokens, cx: &mut Context<Self>) -> impl IntoElement {
        let snap = self.store.read(cx);
        let calendars = snap.calendars.clone();
        let floor_min = s
            .map(|st| (st.min_sync_interval_ms / 60_000).max(1))
            .unwrap_or(1);
        let def_cal_id = offerable_calendar_id(s.and_then(|st| st.default_calendar_id), &calendars);
        let def_cal_color = calendar_color(def_cal_id, &calendars);
        let tz_stored = s
            .and_then(|st| st.display_timezone.as_deref())
            .unwrap_or("")
            .to_string();
        let tz_valid = self.tz_choice.is_empty() || self.timezones.iter().any(|z| z == &self.tz_choice);
        let tz_changed = s.is_some() && tz_valid && self.tz_choice != tz_stored;

        let z2_stored = s
            .and_then(|st| st.second_timezone.as_deref())
            .unwrap_or("")
            .to_string();
        let z2_valid = self.z2_choice.is_empty() || self.timezones.iter().any(|z| z == &self.z2_choice);
        let z2_changed = s.is_some() && z2_valid && self.z2_choice != z2_stored;
        let desktop = s.map(|st| st.desktop.as_str()).unwrap_or(default_desktop());
        let quit_on_close = s.is_some_and(|st| st.quit_on_close);
        let disabled = s.is_none();

        let tz_query = self.tz_filter_input.read(cx).value().to_string();
        let tz_matches = matching_timezones(&self.timezones, &tz_query);
        let z2_query = self.z2_filter_input.read(cx).value().to_string();
        let z2_matches = matching_timezones(&self.timezones, &z2_query);

        div()
            .id("settings-pane-general")
            .flex()
            .flex_col()
            .gap(px(12.0))
            // Sync interval
            .child(field_label("Sync every", t))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(div().w(px(76.0)).child(self.interval_input.clone()))
                    .child(unit_label("minutes", t))
                    .child(
                        Button::new("set-sync-save", t)
                            .label("Save")
                            .size(ButtonSize::Sm)
                            .disabled(disabled)
                            .on_click(cx.listener(|this, _, _, cx| this.save_interval(cx))),
                    )
                    .when_some(self.interval_note.clone(), |el, (msg, is_err)| {
                        el.child(row_note(msg, is_err, t))
                    }),
            )
            .child(hint_text(
                format!(
                    "Not less than {floor_min} minute{} — Google's quota is finite, and a desktop app has no business polling faster.",
                    if floor_min == 1 { "" } else { "s" }
                ),
                t,
            ))
            // History span
            .child(div().mt(px(8.0)).child(field_label("Keep history", t)))
            .child(self.history_select.clone())
            .child(hint_text(
                "How far back events are fetched. A year ahead is kept either way. A longer span downloads more of a calendar when it changes.",
                t,
            ))
            // Default calendar
            .child(div().mt(px(8.0)).child(field_label("New events land on", t)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(ColorSwatch::from_hex(def_cal_color, t).size_px(10.0).square(true))
                    .child(self.default_cal_select.clone()),
            )
            .child(hint_text(
                "Only calendars OmaCal can write to are offered; if the choice ever stops being writable, creates fall back to your primary.",
                t,
            ))
            // Default meeting duration
            .child(field_label("Default meeting duration", t))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(div().w(px(76.0)).child(self.duration_input.clone()))
                    .child(unit_label("minutes", t))
                    .child(
                        Button::new("set-dur-save", t)
                            .label("Save")
                            .size(ButtonSize::Sm)
                            .disabled(disabled)
                            .on_click(cx.listener(|this, _, _, cx| this.save_duration(cx))),
                    )
                    .when_some(self.duration_note.clone(), |el, (msg, is_err)| {
                        el.child(row_note(msg, is_err, t))
                    }),
            )
            .child(hint_text(
                "Used when a new event has a start time but no end time selected yet. Dragging a range still uses the range you chose.",
                t,
            ))
            // Location click
            .child(field_label("Clicking a location", t))
            .child(self.location_click_select.clone())
            .child(hint_text(
                match desktop {
                    "omarchy" => "In an event's details. A map window floats over the calendar on the web map your desktop opens map links with.",
                    "macos" => "In an event's details. Apple Maps opens at the place.",
                    _ => "In an event's details. Opens your desktop's default map or OpenStreetMap in your browser.",
                },
                t,
            ))
            // Date format
            .child(div().mt(px(8.0)).child(field_label("Show dates as", t)))
            .child(self.date_format_select.clone())
            .child(hint_text(
                "Used for displayed dates throughout OmaCal. Native date pickers follow your system’s format.",
                t,
            ))
            // Time format
            .child(field_label("Show times as", t))
            .child(self.time_format_select.clone())
            .child(hint_text(
                "Applies everywhere OmaCal prints a time, including the hour ruler down the side of Day and Week.",
                t,
            ))
            // Display timezone
            .child(div().mt(px(8.0)).child(field_label("Time zone", t)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        Button::new("set-tz-toggle", t)
                            .label(if self.tz_choice.is_empty() {
                                "System default ▾".to_string()
                            } else {
                                format!("{} ▾", self.tz_choice)
                            })
                            .variant(ButtonVariant::Outline)
                            .disabled(disabled || self.tz_restarting)
                            .on_click(cx.listener(|this, _, w, cx| {
                                this.tz_picker_open = !this.tz_picker_open;
                                this.z2_picker_open = false;
                                if this.tz_picker_open {
                                    this.tz_filter_input.update(cx, |i, cx| i.focus(w, cx));
                                }
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("set-tz-apply", t)
                            .label(if self.tz_restarting {
                                "Restarting…"
                            } else {
                                "Apply & restart"
                            })
                            .variant(ButtonVariant::Secondary)
                            .disabled(!tz_changed || self.tz_restarting)
                            .on_click(cx.listener(|this, _, _, cx| this.apply_display_tz(cx))),
                    ),
            )
            .when(self.tz_picker_open, |el| {
                el.child(self.render_tz_dropdown("tz-primary", "System default", &tz_matches, true, t, cx))
            })
            .child(hint_text(
                "Every time OmaCal shows reads in this zone — the grid, reminders, the bar widget's feed. Applying restarts OmaCal.",
                t,
            ))
            // Second timezone
            .child(field_label("Second time zone", t))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        Button::new("set-z2-toggle", t)
                            .label(if self.z2_choice.is_empty() {
                                "Off ▾".to_string()
                            } else {
                                format!("{} ▾", self.z2_choice)
                            })
                            .variant(ButtonVariant::Outline)
                            .disabled(disabled)
                            .on_click(cx.listener(|this, _, w, cx| {
                                this.z2_picker_open = !this.z2_picker_open;
                                this.tz_picker_open = false;
                                if this.z2_picker_open {
                                    this.z2_filter_input.update(cx, |i, cx| i.focus(w, cx));
                                }
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("set-z2-apply", t)
                            .label("Apply")
                            .variant(ButtonVariant::Secondary)
                            .disabled(!z2_changed)
                            .on_click(cx.listener(|this, _, _, cx| this.apply_second_tz(cx))),
                    ),
            )
            .when(self.z2_picker_open, |el| {
                el.child(self.render_tz_dropdown("tz-second", "Off", &z2_matches, false, t, cx))
            })
            .child(hint_text(
                "A second clock beside the first — on the Week and Day hour ruler, and under the event form's times. No restart needed.",
                t,
            ))
            // Quit on close
            .child(
                div().mt(px(4.0)).child({
                    let weak = cx.weak_entity();
                    Checkbox::new("set-quit-on-close", quit_on_close, t)
                        .label("Closing the window quits OmaCal")
                        .disabled(disabled)
                        .on_toggle(move |on, _, cx| {
                            let _ = weak.update(cx, |this, cx| {
                                this.save_setting_simple(Setting::QuitOnClose(on), cx);
                            });
                        })
                }),
            )
            .child(hint_text(
                "Off by default: closing hides the window and OmaCal keeps running so reminders still arrive.",
                t,
            ))
            // Start on login
            .child(field_label("When you log in", t))
            .child(self.start_on_login_select.clone())
            .child(hint_text(
                "Running in the background keeps reminders firing and the bar widget fed without opening a window.",
                t,
            ))
    }

    fn render_tz_dropdown(
        &self,
        id_prefix: &'static str,
        empty_label: &'static str,
        matches: &[String],
        is_primary: bool,
        t: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let filter_inp = if is_primary {
            self.tz_filter_input.clone()
        } else {
            self.z2_filter_input.clone()
        };
        let current = if is_primary {
            self.tz_choice.clone()
        } else {
            self.z2_choice.clone()
        };

        div()
            .id((id_prefix, 0usize))
            .w(px(320.0))
            .p(px(6.0))
            .rounded(px(8.0))
            .bg(Hsla::from(t.bg))
            .border_1()
            .border_color(Hsla::from(t.hairline))
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(filter_inp)
            .child(
                div()
                    .id((id_prefix, 1usize))
                    .max_h(px(160.0))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(1.0))
                    .child(
                        div()
                            .id((id_prefix, 2usize))
                            .px(px(8.0))
                            .py(px(4.0))
                            .rounded(px(4.0))
                            .cursor_pointer()
                            .text_size(px(12.0))
                            .when(current.is_empty(), |el| {
                                el.bg(Hsla::from(t.accent_fill))
                                    .text_color(Hsla::from(t.on_accent))
                            })
                            .when(!current.is_empty(), |el| {
                                el.text_color(Hsla::from(t.text))
                                    .hover(|s| s.bg(Hsla::from(with_alpha(t.text, 0.08))))
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if is_primary {
                                    this.tz_choice.clear();
                                    this.tz_picker_open = false;
                                } else {
                                    this.z2_choice.clear();
                                    this.z2_picker_open = false;
                                }
                                cx.notify();
                            }))
                            .child(empty_label),
                    )
                    .children(matches.iter().take(80).enumerate().map(|(i, zone)| {
                        let z = zone.clone();
                        let sel = current == *zone;
                        div()
                            .id((id_prefix, 10 + i))
                            .px(px(8.0))
                            .py(px(4.0))
                            .rounded(px(4.0))
                            .cursor_pointer()
                            .text_size(px(12.0))
                            .when(sel, |el| {
                                el.bg(Hsla::from(t.accent_fill))
                                    .text_color(Hsla::from(t.on_accent))
                            })
                            .when(!sel, |el| {
                                el.text_color(Hsla::from(t.text))
                                    .hover(|s| s.bg(Hsla::from(with_alpha(t.text, 0.08))))
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if is_primary {
                                    this.tz_choice = z.clone();
                                    this.tz_picker_open = false;
                                } else {
                                    this.z2_choice = z.clone();
                                    this.z2_picker_open = false;
                                }
                                cx.notify();
                            }))
                            .child(SharedString::from(zone.clone()))
                    })),
            )
    }

    fn render_appearance_tab(
        &mut self,
        s: Option<&AppSettings>,
        t: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let disabled = s.is_none();
        let desktop = s.map(|st| st.desktop.as_str()).unwrap_or(default_desktop());
        let is_omarchy = desktop == "omarchy";
        let current_app = s.map(|st| st.appearance).unwrap_or(Appearance::Auto);
        let theme_opts: Vec<(Appearance, &str)> = APPEARANCE_OPTIONS
            .iter()
            .copied()
            .filter(|(id, _)| {
                if is_omarchy {
                    matches!(id, Appearance::Auto | Appearance::Light | Appearance::Dark)
                } else {
                    !matches!(id, Appearance::Light | Appearance::Dark)
                }
            })
            .collect();

        let scale_pct = s.map(|st| st.interface_scale_percent).unwrap_or(100);
        let transparent_win = s.is_some_and(|st| st.transparent_window);
        let weather_on = s.is_none_or(|st| st.weather_enabled);
        let time_fmt = s.map(|st| st.time_format).unwrap_or(TimeFormat::H24);
        let tz = self.store.read(cx).tz();
        let hidden = self.hidden_events.clone().unwrap_or_default();
        let corners = s
            .map(|st| st.event_corner_style)
            .unwrap_or(EventCornerStyle::Rounded);

        div()
            .id("settings-pane-appearance")
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(field_label("Theme", t))
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_wrap()
                    .gap(px(10.0))
                    .children(theme_opts.into_iter().enumerate().map(|(idx, (app_id, label))| {
                        let chosen = current_app == app_id;
                        let pal = self
                            .previews
                            .iter()
                            .find(|(a, _)| *a == app_id)
                            .map(|(_, p)| p);
                        let p_bg = pal
                            .map(|p| parse_hex_rgba(&p.bg, t.surface))
                            .unwrap_or(t.surface);
                        let p_surf = pal
                            .map(|p| parse_hex_rgba(&p.surface, t.surface))
                            .unwrap_or(t.surface);
                        let p_text = pal
                            .map(|p| parse_hex_rgba(&p.text, t.text))
                            .unwrap_or(t.text);
                        let p_acc = pal
                            .map(|p| parse_hex_rgba(&p.accent, t.accent))
                            .unwrap_or(t.accent);

                        div()
                            .id(("theme-card", idx))
                            .relative()
                            .w(px(136.0))
                            .p(px(7.0))
                            .rounded(px(8.0))
                            .border_1()
                            .border_color(Hsla::from(if chosen {
                                t.accent
                            } else {
                                with_alpha(t.text, 0.14)
                            }))
                            .when(!disabled, |el| {
                                el.cursor_pointer()
                                    .hover(|st| st.border_color(Hsla::from(with_alpha(t.accent, 0.6))))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.save_setting_simple(Setting::Appearance(app_id), cx);
                                    }))
                            })
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .p(px(8.0))
                                    .rounded(px(5.0))
                                    .bg(Hsla::from(p_bg))
                                    .border_1()
                                    .border_color(Hsla::from(with_alpha(p_text, 0.12)))
                                    .flex()
                                    .flex_col()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(6.0))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .h(px(4.0))
                                                    .rounded(px(2.0))
                                                    .bg(Hsla::from(with_alpha(p_text, 0.85))),
                                            )
                                            .child(
                                                div()
                                                    .w(px(10.0))
                                                    .h(px(10.0))
                                                    .rounded(px(3.0))
                                                    .bg(Hsla::from(p_acc)),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .gap(px(4.0))
                                            .child(div().flex_1().h(px(18.0)).rounded(px(3.0)).bg(Hsla::from(p_surf)))
                                            .child(div().flex_1().h(px(18.0)).rounded(px(3.0)).bg(Hsla::from(p_surf)))
                                            .child(div().flex_1().h(px(18.0)).rounded(px(3.0)).bg(Hsla::from(p_surf))),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(Hsla::from(t.text))
                                    .child(label),
                            )
                            .when(chosen, |el| {
                                el.child(
                                    div()
                                        .absolute()
                                        .top(px(-6.0))
                                        .right(px(-6.0))
                                        .w(px(18.0))
                                        .h(px(18.0))
                                        .rounded(px(999.0))
                                        .bg(Hsla::from(t.accent_fill))
                                        .text_color(Hsla::from(t.on_accent))
                                        .text_size(px(11.0))
                                        .font_weight(FontWeight::BOLD)
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child("✓"),
                                )
                            })
                    })),
            )
            .when(current_app == Appearance::Auto && !is_omarchy, |el| {
                el.child(field_label("In light mode", t))
                    .child(self.auto_light_select.clone())
                    .child(field_label("In dark mode", t))
                    .child(self.auto_dark_select.clone())
            })
            .child(hint_text(
                if is_omarchy {
                    "Following the desktop wears your Omarchy theme and follows it as you switch."
                } else {
                    "Following the desktop wears your light or dark theme as the system is set, and switches when that changes."
                },
                t,
            ))
            .when(is_omarchy, |el| {
                let weak = cx.weak_entity();
                let checked = s.is_some_and(|st| st.use_omarchy_font);
                el.child(
                    Checkbox::new("set-omarchy-font", checked, t)
                        .label("Use the Omarchy font")
                        .disabled(disabled)
                        .on_toggle(move |on, _, cx| {
                            let _ = weak.update(cx, |this, cx| {
                                this.save_setting_simple(Setting::UseOmarchyFont(on), cx);
                            });
                        }),
                )
                .child(hint_text(
                    "Draws OmaCal in the font you chose for Omarchy. Omarchy's fonts are monospace, so titles in narrow event blocks cut off sooner.",
                    t,
                ))
            })
            .when(s.is_some_and(|st| st.window_frame.is_some()), |el| {
                el.child(field_label("Window frame", t))
                    .child(self.window_frame_select.clone())
                    .child(hint_text(
                        "Following the desktop hides the frame on Hyprland and shows it on other Linux desktops.",
                        t,
                    ))
            })
            .child(field_label("Open OmaCal on", t))
            .child(self.default_view_select.clone())
            .child(hint_text(
                "Which of the five views OmaCal opens next time. Last view reopens wherever you left off.",
                t,
            ))
            .child(field_label("Week view", t))
            .child(self.week_view_select.clone())
            .child({
                let weak = cx.weak_entity();
                Checkbox::new(
                    "set-show-week-numbers",
                    s.is_some_and(|st| st.show_week_numbers),
                    t,
                )
                .label("Show week numbers")
                .disabled(disabled)
                .on_toggle(move |on, _, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        this.save_setting_simple(Setting::ShowWeekNumbers(on), cx);
                    });
                })
            })
            .child({
                let weak = cx.weak_entity();
                Checkbox::new(
                    "set-hide-weekends",
                    s.is_some_and(|st| st.hide_weekends),
                    t,
                )
                .label("Hide weekends")
                .disabled(disabled)
                .on_toggle(move |on, _, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        this.save_setting_simple(Setting::HideWeekends(on), cx);
                    });
                })
            })
            // Interface scale
            .child(section_header("Interface scale", t))
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(div().w(px(90.0)).text_size(px(12.5)).text_color(Hsla::from(t.text)).child("Size"))
                    .child(div().flex_1().child(self.scale_slider.clone()))
                    .when(scale_pct != 100, |el| {
                        el.child(
                            Button::new("set-scale-reset", t)
                                .label("Back to 100%")
                                .size(ButtonSize::Xs)
                                .variant(ButtonVariant::Ghost)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.save_setting_simple(Setting::InterfaceScalePercent(100), cx);
                                })),
                        )
                    }),
            )
            // Visible hours
            .child(section_header("Visible hours", t))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(12.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(unit_label("Start time", t))
                            .child(self.visible_start_select.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(unit_label("End time", t))
                            .child(self.visible_end_select.clone()),
                    ),
            )
            .child({
                let weak = cx.weak_entity();
                Checkbox::new(
                    "set-visible-hours-fit",
                    s.is_some_and(|st| st.visible_hours_fit),
                    t,
                )
                .label("Fit these hours to the window")
                .disabled(disabled)
                .on_toggle(move |on, _, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        this.save_setting_simple(Setting::VisibleHoursFit(on), cx);
                    });
                })
            })
            // Calendar background transparency (Linux only)
            .when(transparent_win, |el| {
                el.child(section_header("Calendar background", t))
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .child(div().w(px(110.0)).text_size(px(12.0)).text_color(Hsla::from(t.text)).child("Active window"))
                            .child(div().flex_1().child(self.bg_trans_active_slider.clone())),
                    )
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .child(div().w(px(110.0)).text_size(px(12.0)).text_color(Hsla::from(t.text)).child("Inactive window"))
                            .child(div().flex_1().child(self.bg_trans_inactive_slider.clone())),
                    )
            })
            // Event styling
            .child(section_header("Event styling", t))
            .child({
                let weak = cx.weak_entity();
                Checkbox::new(
                    "set-combine-identical",
                    s.is_some_and(|st| st.combine_identical_events),
                    t,
                )
                .label("Combine identical events")
                .disabled(disabled)
                .on_toggle(move |on, _, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        this.save_setting_simple(Setting::CombineIdenticalEvents(on), cx);
                    });
                })
            })
            .child({
                let weak = cx.weak_entity();
                Checkbox::new(
                    "set-show-declined",
                    s.is_some_and(|st| st.show_declined_events),
                    t,
                )
                .label("Show meetings I've declined")
                .disabled(disabled)
                .on_toggle(move |on, _, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        this.save_setting_simple(Setting::ShowDeclinedEvents(on), cx);
                    });
                })
            })
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(field_label("Hidden events", t))
                    .when(hidden.is_empty(), |el| el.child(hint_text("None.", t)))
                    .children(hidden.into_iter().enumerate().map(|(idx, h)| {
                        let cid = h.calendar_id;
                        let gid = h.gid.clone();
                        let title = h.title.clone().unwrap_or_else(|| "(no title)".into());
                        let meta = format!(
                            "{} · {}{}",
                            hidden_when_in(&h, time_fmt, &tz),
                            h.calendar,
                            h.organizer_email
                                .as_deref()
                                .map(|e| format!(" · {e}"))
                                .unwrap_or_default()
                        );
                        div()
                            .id(("hidden-ev-row", idx))
                            .w_full()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(px(12.5))
                                            .text_color(Hsla::from(t.text))
                                            .child(SharedString::from(title)),
                                    )
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(px(11.0))
                                            .text_color(Hsla::from(t.muted))
                                            .child(SharedString::from(meta)),
                                    ),
                            )
                            .child(
                                Button::new(("unhide-ev-btn", idx), t)
                                    .label("Show again")
                                    .size(ButtonSize::Xs)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.unhide_one(cid, gid.clone(), cx);
                                    })),
                            )
                    })),
            )
            .when(transparent_win, |el| {
                el.child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .child(div().w(px(110.0)).text_size(px(12.0)).text_color(Hsla::from(t.text)).child("Event transparency"))
                        .child(div().flex_1().child(self.event_trans_slider.clone())),
                )
            })
            .child(field_label("Corner shape", t))
            .child({
                let weak = cx.weak_entity();
                RadioGroup::new(
                    "set-event-corners",
                    vec![
                        RadioOption {
                            value: EventCornerStyle::Rounded,
                            label: "Rounded".into(),
                        },
                        RadioOption {
                            value: EventCornerStyle::Square,
                            label: "Square".into(),
                        },
                    ],
                    corners,
                    t,
                )
                .horizontal(true)
                .disabled(disabled)
                .on_change(move |&style, _, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        this.save_appearance_prefs(None, None, None, Some(style), cx);
                    });
                })
            })
            // Weather & Photon
            .child(section_header("Weather & places", t))
            .child({
                let weak = cx.weak_entity();
                Checkbox::new("set-weather-enabled", weather_on, t)
                    .label("Weather in the day headers")
                    .disabled(disabled)
                    .on_toggle(move |on, _, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            this.save_setting_simple(Setting::WeatherEnabled(on), cx);
                        });
                    })
            })
            .child({
                let weak = cx.weak_entity();
                Checkbox::new(
                    "set-photon-places",
                    s.is_some_and(|st| st.photon_places),
                    t,
                )
                .label("Suggest places from OpenStreetMap (Photon)")
                .disabled(disabled)
                .on_toggle(move |on, _, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        this.save_setting_simple(Setting::PhotonPlaces(on), cx);
                    });
                })
            })
            .when(weather_on, |el| {
                let has_loc = s.is_some_and(|st| st.weather_location.is_some());
                let place_empty = self.weather_place_input.read(cx).value().trim().is_empty();
                el.child(field_label("Show temperature as", t))
                    .child(self.temp_unit_select.clone())
                    .child(field_label("Weather location", t))
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(div().flex_1().max_w(px(240.0)).child(self.weather_place_input.clone()))
                            .child(
                                Button::new("set-weather-place-btn", t)
                                    .label("Set")
                                    .disabled(disabled || self.weather_place_busy || place_empty)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let val = this.weather_place_input.read(cx).value().to_string();
                                        this.save_weather_place(Some(val), cx);
                                    })),
                            )
                            .when(has_loc, |el| {
                                el.child(
                                    Button::new("clear-weather-place-btn", t)
                                        .label("Use my connection")
                                        .variant(ButtonVariant::Outline)
                                        .disabled(self.weather_place_busy)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.save_weather_place(None, cx);
                                        })),
                                )
                            }),
                    )
                    .when_some(self.weather_place_note.clone(), |el, (msg, is_err)| {
                        el.child(row_note(msg, is_err, t))
                    })
            })
    }

    fn render_menubar_tab(
        &mut self,
        s: Option<&AppSettings>,
        t: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let disabled = s.is_none();
        let desktop = s.map(|st| st.desktop.as_str()).unwrap_or(default_desktop());
        let tray_on = s.is_none_or(|st| st.tray_icon);
        let show_date = s.is_some_and(|st| st.show_date);
        let is_custom_date = s.is_some_and(|st| st.menubar_date_format == "custom");
        let label_on = s.is_none_or(|st| st.menubar_label);
        let tomorrow_on = s.is_none_or(|st| st.menubar_tomorrow);
        let quiet_mb = s.is_none_or(|st| st.quiet_menubar);
        let quiet_rem = s.is_none_or(|st| st.quiet_reminders);
        let time_fmt = s.map(|st| st.time_format).unwrap_or(TimeFormat::H24);
        let tz = self.store.read(cx).tz();
        let sample_ms = jiff::civil::date(2026, 1, 1)
            .at(13, 30, 0, 0)
            .to_zoned(tz.clone())
            .map_or(1_767_274_200_000, |z| z.timestamp().as_millisecond());
        let saved_fmt = s
            .map(|st| st.menubar_label_format.as_str())
            .unwrap_or(DEFAULT_MENU_LABEL);
        let format_dirty = s.is_some() && self.meeting_format_text != saved_fmt;
        let can_reset_fmt = s.is_some()
            && !(self.meeting_format_text == DEFAULT_MENU_LABEL && saved_fmt == DEFAULT_MENU_LABEL);

        let sample_start_str = format_clock_in(sample_ms, time_fmt, &tz);
        let sample_end_str = format_clock_in(sample_ms + 30 * 60_000, time_fmt, &tz);
        let preview_values = HashMap::from([
            ("title", "Design sync"),
            ("time", sample_start_str.as_str()),
            ("end_time", sample_end_str.as_str()),
            ("countdown", "in 5m"),
            ("calendar", "Work"),
        ]);
        let preview_text = meeting_label(&self.meeting_format_text, &preview_values);

        let quiet_dirty = s.is_some_and(|st| self.quiet_list() != st.quiet_titles);

        let mb_note = |key: &str| {
            self.menubar_note_where
                .as_ref()
                .filter(|(k, _, _)| *k == key)
                .map(|(_, msg, err)| (msg.clone(), *err))
        };
        let q_note = |key: &str| {
            self.quiet_note_where
                .as_ref()
                .filter(|(k, _, _)| *k == key)
                .map(|(_, msg, err)| (msg.clone(), *err))
        };

        div()
            .id("settings-pane-menubar")
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child({
                let weak = cx.weak_entity();
                Checkbox::new("set-tray-icon", tray_on, t)
                    .label("Show the tray icon")
                    .disabled(disabled)
                    .on_toggle(move |on, _, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            this.save_setting_simple(Setting::TrayIcon(on), cx);
                        });
                    })
            })
            .child(hint_text(
                match desktop {
                    "macos" => "On macOS this is the menu-bar item itself: the agenda popup, the meeting label and the Join button all go with it.",
                    "omarchy" => "The bar widget is separate and stays — the tray icon is the redundant one once the widget is there.",
                    _ => "The tray provides Quit and Sync. Keep another way to access these actions available when hiding it.",
                },
                t,
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child({
                        let weak = cx.weak_entity();
                        Checkbox::new("set-show-date", show_date, t)
                            .label("Show today's date")
                            .disabled(disabled)
                            .on_toggle(move |on, _, cx| {
                                let _ = weak.update(cx, |this, cx| this.save_show_date(on, cx));
                            })
                    })
                    .when_some(self.menu_date_note.clone(), |el, msg| {
                        el.child(row_note(msg, false, t))
                    }),
            )
            .when(show_date, |el| {
                el.child(field_label("Menu-bar date format", t))
                    .child(self.menu_date_fmt_select.clone())
                    .when(is_custom_date, |el| {
                        el.child(field_label("Custom date format", t))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(div().w(px(180.0)).child(self.menu_date_custom_input.clone()))
                                    .child(
                                        Button::new("set-menu-date-custom-save", t)
                                            .label("Save")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                let custom = this.menu_date_custom_input.read(cx).value().to_string();
                                                this.save_menu_date("custom".into(), custom, cx);
                                            })),
                                    )
                                    .child(
                                        Button::new("set-date-guide-link", t)
                                            .label("Formatting guide")
                                            .variant(ButtonVariant::Ghost)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                if let Err(e) = open_date_format_guide() {
                                                    this.menu_date_note = Some(e);
                                                    cx.notify();
                                                }
                                            })),
                                    ),
                            )
                            .child(hint_text("%-d → 7 · %d → 07 · %b %-d → Sep 7.", t))
                    })
            })
            // Menu bar calendar
            .child(section_header("Menu bar calendar", t))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child({
                        let weak = cx.weak_entity();
                        Checkbox::new("set-menubar-label", label_on, t)
                            .label("Show meeting title and countdown")
                            .disabled(disabled || self.menubar_busy)
                            .on_toggle(move |on, _, cx| {
                                let _ = weak.update(cx, |this, cx| {
                                    this.save_menubar_prefs(None, Some(on), None, None, "label", cx);
                                });
                            })
                    })
                    .when_some(mb_note("label"), |el, (msg, err)| {
                        el.child(row_note(msg, err, t))
                    }),
            )
            .child(field_label("Show the next meeting within", t))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(self.label_horizon_select.clone())
                    .when_some(mb_note("horizon"), |el, (msg, err)| {
                        el.child(row_note(msg, err, t))
                    }),
            )
            .child(field_label("Meeting label format", t))
            .child(div().w_full().child(self.meeting_format_input.clone()))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        Button::new("set-format-save", t)
                            .label("Save format")
                            .disabled(disabled || self.menubar_busy || !format_dirty)
                            .on_click(cx.listener(|this, _, _, cx| {
                                let tpl = this.meeting_format_text.clone();
                                this.save_meeting_format(tpl, cx);
                            })),
                    )
                    .child(
                        Button::new("set-format-reset", t)
                            .label("Reset format")
                            .variant(ButtonVariant::Outline)
                            .disabled(disabled || self.menubar_busy || !can_reset_fmt)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.save_meeting_format(DEFAULT_MENU_LABEL.into(), cx);
                            })),
                    )
                    .when(format_dirty, |el| el.child(row_note("Unsaved".into(), false, t)))
                    .when(!format_dirty, |el| {
                        el.when_some(mb_note("format").filter(|(_, e)| !e), |el, (msg, _)| {
                            el.child(row_note(msg, false, t))
                        })
                    }),
            )
            .when_some(mb_note("format").filter(|(_, e)| *e), |el, (msg, _)| {
                el.child(banner_note(msg, true, t))
            })
            .child(hint_text(
                format!("Placeholders: {{title}}, {{time}}, {{end_time}}, {{countdown}}, {{calendar}}. Preview: {preview_text}"),
                t,
            ))
            .child(field_label("Popup view", t))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(self.menubar_view_select.clone())
                    .when_some(mb_note("view"), |el, (msg, err)| {
                        el.child(row_note(msg, err, t))
                    }),
            )
            .child(field_label("Show Join before a meeting", t))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(self.menubar_join_select.clone())
                    .when_some(mb_note("join"), |el, (msg, err)| {
                        el.child(row_note(msg, err, t))
                    }),
            )
            // Agenda popup sections
            .child(section_header("Agenda popup", t))
            .child(hint_text(
                "Today is always shown in full. When today is over, the next day with anything takes its place.",
                t,
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(unit_label("Earlier today", t))
                    .child(self.menubar_earlier_select.clone())
                    .when_some(mb_note("earlier"), |el, (msg, err)| {
                        el.child(row_note(msg, err, t))
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child({
                        let weak = cx.weak_entity();
                        Checkbox::new("set-menubar-tomorrow", tomorrow_on, t)
                            .label("Tomorrow")
                            .disabled(disabled || self.menubar_busy)
                            .on_toggle(move |on, _, cx| {
                                let _ = weak.update(cx, |this, cx| {
                                    this.save_menubar_sections(None, Some(on), None, "tomorrow", cx);
                                });
                            })
                    })
                    .when_some(mb_note("tomorrow"), |el, (msg, err)| {
                        el.child(row_note(msg, err, t))
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(unit_label("Further days", t))
                    .child(self.menubar_days_ahead_select.clone())
                    .when_some(mb_note("days"), |el, (msg, err)| {
                        el.child(row_note(msg, err, t))
                    }),
            )
            // Quiet events
            .child(section_header("Quiet events", t))
            .child(hint_text(
                "Events with these titles stay on your calendar and in search; the menu bar and reminders leave them out. One title per line.",
                t,
            ))
            .child(field_label("Titles", t))
            .child(div().w_full().child(self.quiet_titles_area.clone()))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        Button::new("set-quiet-save", t)
                            .label("Save titles")
                            .disabled(disabled || self.menubar_busy || !quiet_dirty)
                            .on_click(cx.listener(|this, _, _, cx| this.save_quiet_titles(cx))),
                    )
                    .when(quiet_dirty, |el| el.child(row_note("Unsaved".into(), false, t)))
                    .when(!quiet_dirty, |el| {
                        el.when_some(q_note("titles").filter(|(_, e)| !e), |el, (msg, _)| {
                            el.child(row_note(msg, false, t))
                        })
                    }),
            )
            .when_some(q_note("titles").filter(|(_, e)| *e), |el, (msg, _)| {
                el.child(banner_note(msg, true, t))
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(unit_label("Match", t))
                    .child(self.quiet_match_select.clone())
                    .when_some(q_note("match"), |el, (msg, err)| {
                        el.child(row_note(msg, err, t))
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child({
                        let weak = cx.weak_entity();
                        Checkbox::new("set-quiet-menubar", quiet_mb, t)
                            .label("Hide from the menu bar")
                            .disabled(disabled || self.menubar_busy)
                            .on_toggle(move |on, _, cx| {
                                let _ = weak.update(cx, |this, cx| {
                                    this.save_quiet(None, None, Some(on), None, "menubar", cx);
                                });
                            })
                    })
                    .when_some(q_note("menubar"), |el, (msg, err)| {
                        el.child(row_note(msg, err, t))
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child({
                        let weak = cx.weak_entity();
                        Checkbox::new("set-quiet-reminders", quiet_rem, t)
                            .label("Hide from reminders")
                            .disabled(disabled || self.menubar_busy)
                            .on_toggle(move |on, _, cx| {
                                let _ = weak.update(cx, |this, cx| {
                                    this.save_quiet(None, None, None, Some(on), "reminders", cx);
                                });
                            })
                    })
                    .when_some(q_note("reminders"), |el, (msg, err)| {
                        el.child(row_note(msg, err, t))
                    }),
            )
    }

    fn render_calendars_tab(&self, t: &ThemeTokens, cx: &App) -> impl IntoElement {
        let empty = self.store.read(cx).calendars.is_empty();
        div()
            .id("settings-pane-calendars")
            .w_full()
            .flex()
            .flex_col()
            .when(empty, |el| {
                el.child(hint_text(
                    "No calendars yet. Connect an account first.",
                    t,
                ))
            })
            .when(!empty, |el| el.child(self.calendar_panel.clone()))
    }

    fn render_accounts_tab(&mut self, t: &ThemeTokens, cx: &mut Context<Self>) -> impl IntoElement {
        let (demo, busy, signing_in, status_accounts) = {
            let s = self.store.read(cx);
            (
                s.status.as_ref().is_some_and(|st| st.demo),
                s.busy,
                s.signing_in,
                s.status
                    .as_ref()
                    .map(|st| st.accounts.clone())
                    .unwrap_or_default(),
            )
        };
        let rows: Vec<AccountVm> = self
            .account_rows
            .as_ref()
            .map(|r| r.iter().map(clone_account_vm).collect())
            .unwrap_or_else(|| {
                status_accounts
                    .into_iter()
                    .enumerate()
                    .map(|(i, email)| AccountVm {
                        id: -1 - (i as i64),
                        email,
                        provider: "google".into(),
                        server_url: None,
                        username: None,
                        needs_reconnect: false,
                    })
                    .collect()
            });
        let form_kind = self.caldav_form;
        let caldav_url = self.caldav_url_input.read(cx).value().to_string();
        let caldav_email = self.caldav_email_input.read(cx).value().to_string();
        let webcal_url = self.webcal_url_input.read(cx).value().to_string();
        let replaces = form_kind.and_then(|k| {
            let srv = match k {
                CaldavKind::Icloud => omacal_caldav::ICLOUD_BASE,
                CaldavKind::Caldav => caldav_url.as_str(),
            };
            replaced_server(&rows, &caldav_email, srv)
        });
        let s_store = self.store.clone();
        let s_cancel = self.store.clone();

        div()
            .id("settings-pane-accounts")
            .w_full()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .when(demo, |el| {
                el.child(
                    div()
                        .id("accounts-demo-notice")
                        .w_full()
                        .p(px(10.0))
                        .rounded(px(6.0))
                        .bg(Hsla::from(with_alpha(t.demo, 0.14)))
                        .border_1()
                        .border_color(Hsla::from(with_alpha(t.demo, 0.45)))
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(11.5))
                                .font_weight(FontWeight::BOLD)
                                .text_color(Hsla::from(t.demo))
                                .child("DEMO DATA"),
                        )
                        .child(
                            div()
                                .flex_1()
                                .text_size(px(12.0))
                                .text_color(Hsla::from(t.text))
                                .child("Demo mode uses synthetic calendars and accounts. Connecting or signing out is disabled."),
                        ),
                )
            })
            .when(rows.is_empty(), |el| {
                el.child(hint_text("No account is connected.", t))
            })
            .when(!rows.is_empty(), |el| {
                el.child(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .children(rows.iter().enumerate().map(|(idx, row)| {
                            let rid = row.id;
                            let prov_lbl = match row.provider.as_str() {
                                "caldav" => "CALDAV",
                                "webcal" => "WEBCAL",
                                _ => "GOOGLE",
                            };
                            let confirming = self.confirming_sign_out == Some(rid);
                            let r_clone = clone_account_vm(row);
                            let r_rec = clone_account_vm(row);
                            div()
                                .id(("acct-row", idx))
                                .w_full()
                                .py(px(6.0))
                                .flex()
                                .items_center()
                                .gap(px(10.0))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(12.5))
                                        .text_color(Hsla::from(t.text))
                                        .child(SharedString::from(row.email.clone())),
                                )
                                .child(
                                    div()
                                        .text_size(px(10.5))
                                        .text_color(Hsla::from(t.muted))
                                        .child(prov_lbl),
                                )
                                .when(rid >= 0 && !confirming && row.provider == "caldav", |el| {
                                    el.child(
                                        Button::new(("acct-reconn", idx), t)
                                            .label("Reconnect…")
                                            .size(ButtonSize::Xs)
                                            .variant(if row.needs_reconnect {
                                                ButtonVariant::Primary
                                            } else {
                                                ButtonVariant::Secondary
                                            })
                                            .disabled(busy || self.caldav_busy || self.webcal_busy)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.open_reconnect(&r_rec, cx);
                                            })),
                                    )
                                })
                                .when(rid >= 0 && !confirming, |el| {
                                    el.child(
                                        Button::new(("acct-signout", idx), t)
                                            .label("Sign out…")
                                            .size(ButtonSize::Xs)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.confirming_sign_out = Some(rid);
                                                cx.notify();
                                            })),
                                    )
                                })
                                .when(rid >= 0 && confirming, |el| {
                                    el.child(
                                        Button::new(("acct-signout-yes", idx), t)
                                            .label(if self.signing_out {
                                                "Signing out…"
                                            } else {
                                                "Really sign out"
                                            })
                                            .size(ButtonSize::Xs)
                                            .variant(ButtonVariant::Danger)
                                            .disabled(self.signing_out)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.do_sign_out(clone_account_vm(&r_clone), cx);
                                            })),
                                    )
                                    .child(
                                        Button::new(("acct-signout-no", idx), t)
                                            .label("Keep")
                                            .size(ButtonSize::Xs)
                                            .variant(ButtonVariant::Ghost)
                                            .disabled(self.signing_out)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.confirming_sign_out = None;
                                                cx.notify();
                                            })),
                                    )
                                })
                        })),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(8.0))
                    .child(
                        Button::new("acct-add-google", t)
                            .label("Add Google account")
                            .disabled(busy || self.caldav_busy || self.webcal_busy)
                            .on_click(move |_, _, cx| {
                                s_store.update(cx, |s, cx| s.sign_in(cx));
                            }),
                    )
                    .child(
                        Button::new("acct-add-icloud", t)
                            .label("Add iCloud account")
                            .disabled(busy || self.caldav_busy || self.webcal_busy)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.open_caldav_form(CaldavKind::Icloud, cx);
                            })),
                    )
                    .child(
                        Button::new("acct-add-caldav", t)
                            .label("Add CalDAV account")
                            .disabled(busy || self.caldav_busy || self.webcal_busy)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.open_caldav_form(CaldavKind::Caldav, cx);
                            })),
                    )
                    .child(
                        Button::new("acct-add-webcal", t)
                            .label("Add WebCal account")
                            .disabled(busy || self.caldav_busy || self.webcal_busy)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.open_webcal_form(cx);
                            })),
                    )
                    .when(signing_in, |el| {
                        el.child(
                            Button::new("acct-cancel-signin", t)
                                .label("Cancel sign-in")
                                .variant(ButtonVariant::Outline)
                                .on_click(move |_, _, cx| {
                                    s_cancel.read(cx).cancel_sign_in();
                                    s_cancel.update(cx, |s, cx| {
                                        s.signing_in = false;
                                        cx.notify();
                                    });
                                }),
                        )
                    }),
            )
            .when(signing_in, |el| {
                el.child(hint_text("Waiting for Google sign-in in your browser.", t))
            })
            .child(hint_text(
                "Signing out removes the account's local data. For Google, the app's access is revoked too.",
                t,
            ))
            // CalDAV / iCloud form
            .when_some(form_kind, |el, kind| {
                let reconnecting = self.reconnecting.clone();
                let is_http = kind == CaldavKind::Caldav
                    && caldav_url.trim_start().to_ascii_lowercase().starts_with("http://");
                el.child(
                    div()
                        .id("acct-caldav-form")
                        .w_full()
                        .mt(px(8.0))
                        .p(px(12.0))
                        .rounded(px(8.0))
                        .bg(Hsla::from(t.bg))
                        .border_1()
                        .border_color(Hsla::from(t.hairline))
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .when(kind == CaldavKind::Caldav, |el| {
                            el.child(self.caldav_url_input.clone())
                        })
                        .when_some(reconnecting.clone(), |el, email| {
                            el.child(hint_text(format!("Enter the password again for {email}."), t))
                        })
                        .child(self.caldav_email_input.clone())
                        .when(kind == CaldavKind::Caldav, |el| {
                            el.child(self.caldav_user_input.clone())
                        })
                        .child(self.caldav_password_input.clone())
                        .when(kind == CaldavKind::Icloud, |el| {
                            el.child(hint_text(
                                "Not your Apple ID password: create an app-specific password at appleid.apple.com → Sign-In and Security.",
                                t,
                            ))
                        })
                        .when(is_http, |el| {
                            el.child(hint_text(
                                "Plain http is accepted only for a server on this machine or your own network.",
                                t,
                            ))
                        })
                        .when_some(replaces, |el, old_host| {
                            el.child(hint_text(
                                format!("{caldav_email} is connected to {old_host} now. This replaces it."),
                                t,
                            ))
                        })
                        .child(
                            div()
                                .flex()
                                .gap(px(8.0))
                                .child(
                                    Button::new("acct-caldav-submit", t)
                                        .label(if self.caldav_busy {
                                            "Connecting…"
                                        } else if reconnecting.is_some() {
                                            "Reconnect"
                                        } else {
                                            "Connect"
                                        })
                                        .variant(ButtonVariant::Primary)
                                        .disabled(self.caldav_busy)
                                        .on_click(cx.listener(|this, _, _, cx| this.submit_caldav(cx))),
                                )
                                .child(
                                    Button::new("acct-caldav-cancel", t)
                                        .label("Cancel")
                                        .variant(ButtonVariant::Ghost)
                                        .disabled(self.caldav_busy)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.caldav_form = None;
                                            this.reconnecting = None;
                                            this.caldav_email_input
                                                .update(cx, |i, cx| i.set_disabled(false, cx));
                                            cx.notify();
                                        })),
                                ),
                        ),
                )
            })
            // WebCal subscription form
            .when(self.webcal_form, |el| {
                let is_http = webcal_url.trim_start().to_ascii_lowercase().starts_with("http://");
                el.child(
                    div()
                        .id("acct-webcal-form")
                        .w_full()
                        .mt(px(8.0))
                        .p(px(12.0))
                        .rounded(px(8.0))
                        .bg(Hsla::from(t.bg))
                        .border_1()
                        .border_color(Hsla::from(t.hairline))
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .child(self.webcal_url_input.clone())
                        .child(self.webcal_name_input.clone())
                        .when(is_http, |el| {
                            el.child(hint_text(
                                "Plain http is accepted only for a server on this machine or your own network.",
                                t,
                            ))
                        })
                        .child(hint_text(
                            "Read-only: the feed syncs with everything else and cannot be edited from OmaCal.",
                            t,
                        ))
                        .child(
                            div()
                                .flex()
                                .gap(px(8.0))
                                .child(
                                    Button::new("acct-webcal-submit", t)
                                        .label(if self.webcal_busy {
                                            "Subscribing…"
                                        } else {
                                            "Subscribe"
                                        })
                                        .variant(ButtonVariant::Primary)
                                        .disabled(self.webcal_busy)
                                        .on_click(cx.listener(|this, _, _, cx| this.submit_webcal(cx))),
                                )
                                .child(
                                    Button::new("acct-webcal-cancel", t)
                                        .label("Cancel")
                                        .variant(ButtonVariant::Ghost)
                                        .disabled(self.webcal_busy)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.webcal_form = false;
                                            cx.notify();
                                        })),
                                ),
                        ),
                )
            })
    }

    fn render_notifications_tab(
        &mut self,
        s: Option<&AppSettings>,
        t: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let disabled = s.is_none();
        let desktop = s.map(|st| st.desktop.as_str()).unwrap_or(default_desktop());
        let notif_on = s.is_none_or(|st| st.notifications_enabled);
        let task_notif_on = s.is_none_or(|st| st.task_notifications_enabled);
        let keep_on = s.is_some_and(|st| st.keep_reminders_on_screen);
        let fallback = s
            .map(|st| st.fallback_reminder_minutes.clone())
            .unwrap_or_default();

        div()
            .id("settings-pane-notifications")
            .w_full()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child({
                let weak = cx.weak_entity();
                Checkbox::new("set-notif-enabled", notif_on, t)
                    .label("Show reminders")
                    .disabled(disabled)
                    .on_toggle(move |on, _, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            this.save_setting_simple(Setting::NotificationsEnabled(on), cx);
                        });
                    })
            })
            .child({
                let weak = cx.weak_entity();
                Checkbox::new("set-task-notif-enabled", task_notif_on, t)
                    .label("Announce tasks when they are due")
                    .disabled(disabled)
                    .on_toggle(move |on, _, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            this.save_setting_simple(Setting::TaskNotificationsEnabled(on), cx);
                        });
                    })
            })
            .child(hint_text(
                "A task with a time announces itself once, when it is due. Tasks due on a date rather than at a time say nothing.",
                t,
            ))
            .when(desktop != "macos", |el| {
                let weak = cx.weak_entity();
                el.child(
                    Checkbox::new("set-keep-reminders", keep_on, t)
                        .label("Keep reminders on screen until dismissed")
                        .disabled(disabled)
                        .on_toggle(move |on, _, cx| {
                            let _ = weak.update(cx, |this, cx| {
                                this.save_setting_simple(Setting::KeepRemindersOnScreen(on), cx);
                            });
                        }),
                )
                .child(hint_text(
                    "Reminders and task announcements stay until you click or close them, rather than fading after a few seconds.",
                    t,
                ))
            })
            .when(desktop == "macos", |el| {
                el.child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(12.0))
                        .child(div().flex_1().child(hint_text(
                            "To keep notifications on screen until you act, choose Alerts for OmaCal in System Settings > Notifications.",
                            t,
                        )))
                        .child(
                            Button::new("set-macos-notif-open", t)
                                .label("Open")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.note = None;
                                    if let Err(e) = open_notification_settings() {
                                        this.note = Some((e, true));
                                        cx.notify();
                                    }
                                })),
                        ),
                )
            })
            // Fallback reminders
            .child(section_header("Fallback reminders", t))
            .child(hint_text(
                "When an event has no reminders of its own and its calendar offers no defaults, notify:",
                t,
            ))
            .children(
                self.fallback_amount_inputs
                    .iter()
                    .zip(self.fallback_unit_selects.iter())
                    .enumerate()
                    .map(|(idx, (inp, sel))| {
                        let list_cur = fallback.clone();
                        div()
                            .id(("fallback-row", idx))
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(unit_label("Notify me", t))
                            .child(div().w(px(58.0)).child(inp.clone()))
                            .child(sel.clone())
                            .child(unit_label("before", t))
                            .child(
                                Button::new(("fallback-rm", idx), t)
                                    .label("×")
                                    .size(ButtonSize::Xs)
                                    .variant(ButtonVariant::Ghost)
                                    .disabled(disabled)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let next: Vec<i64> = list_cur
                                            .iter()
                                            .enumerate()
                                            .filter_map(|(j, &m)| (j != idx).then_some(m))
                                            .collect();
                                        this.save_fallback(next, cx);
                                    })),
                            )
                    }),
            )
            .when(fallback.len() < 5, |el| {
                let list_cur = fallback.clone();
                el.child(
                    Button::new("fallback-add-btn", t)
                        .label("+ Add notification")
                        .variant(ButtonVariant::Outline)
                        .disabled(disabled)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let mut next = list_cur.clone();
                            next.push(15);
                            this.save_fallback(next, cx);
                        })),
                )
            })
            .child(hint_text(
                "Timed events only, and never over an event's or calendar's own reminders — clear the list to turn this off.",
                t,
            ))
    }

    fn render_about_tab(
        &mut self,
        s: Option<&AppSettings>,
        t: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let disabled = s.is_none();
        let update_check = s.is_none_or(|st| st.update_check);
        let self_update = self
            .store
            .read(cx)
            .status
            .as_ref()
            .is_some_and(|st| st.self_update);
        let checking = matches!(self.update_check_state, UpdateCheckState::Checking);
        let s_install = self.store.clone();
        let s_whats_new = self.store.clone();

        // Stylized app icon mark matching src-tauri/icons/icon.svg
        let mark = div()
            .w(px(72.0))
            .h(px(72.0))
            .rounded(px(16.0))
            .bg(Hsla::from(rgba_from_u8(0x0f, 0x14, 0x20, 1.0)))
            .p(px(15.0))
            .flex()
            .flex_col()
            .justify_between()
            .child(
                div()
                    .w_full()
                    .h(px(8.0))
                    .rounded(px(4.0))
                    .bg(Hsla::from(rgba_from_u8(0x8d, 0xa9, 0xf0, 1.0))),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .child(
                        div()
                            .w(px(8.0))
                            .h(px(8.0))
                            .rounded(px(999.0))
                            .bg(Hsla::from(rgba_from_u8(0xf9, 0x73, 0x16, 1.0))),
                    )
                    .child(
                        div()
                            .flex_1()
                            .h(px(8.0))
                            .rounded(px(4.0))
                            .bg(Hsla::from(rgba_from_u8(0x8d, 0xa9, 0xf0, 1.0))),
                    ),
            )
            .child(
                div()
                    .w(px(28.0))
                    .h(px(8.0))
                    .rounded(px(4.0))
                    .bg(Hsla::from(rgba_from_u8(0x8d, 0xa9, 0xf0, 1.0))),
            );

        div()
            .id("settings-pane-about")
            .w_full()
            .max_w(px(480.0))
            .mx_auto()
            .flex()
            .flex_col()
            .items_start()
            .gap(px(12.0))
            .child(div().w_full().flex().justify_center().py(px(8.0)).child(mark))
            .child(prose_p(
                "OmaCal is a native desktop calendar for Google Calendar, iCloud and any CalDAV server. Your events live in a database on this machine and your account tokens in your keyring, so nothing of yours passes through a server of ours.",
                t,
            ))
            .child(prose_p(
                "It is made by Extreme Labs and it is open source, under the MIT licence. Pull requests, issues and feedback are all welcome.",
                t,
            ))
            .child(prose_p(
                "The Tokyo Night, Catppuccin and Rosé Pine themes are their authors' palettes — folke's Tokyo Night, and the Catppuccin and Rosé Pine projects — used with thanks.",
                t,
            ))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        Button::new("about-repo-link", t)
                            .label("GitHub repository")
                            .variant(ButtonVariant::Outline)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.about_note = None;
                                if let Err(e) = open_project_link("repository".into()) {
                                    this.about_note = Some(e);
                                    cx.notify();
                                }
                            })),
                    )
                    .child(
                        Button::new("about-site-link", t)
                            .label("omacal.app")
                            .variant(ButtonVariant::Outline)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.about_note = None;
                                if let Err(e) = open_project_link("site".into()) {
                                    this.about_note = Some(e);
                                    cx.notify();
                                }
                            })),
                    )
                    .child(
                        Button::new("about-shortcuts-btn", t)
                            .label("Keyboard shortcuts")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.store.update(cx, |st, cx| {
                                    st.overlays
                                        .retain(|o| !matches!(o, OverlayLayer::SettingsModal(_)));
                                    st.push_overlay(OverlayLayer::ShortcutSheet);
                                    cx.notify();
                                });
                            })),
                    ),
            )
            .child(
                div()
                    .mt(px(8.0))
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .child({
                        let weak = cx.weak_entity();
                        Checkbox::new("about-update-check", update_check, t)
                            .label("Check for updates")
                            .disabled(disabled)
                            .on_toggle(move |on, _, cx| {
                                let _ = weak.update(cx, |this, cx| {
                                    this.save_setting_simple(Setting::UpdateCheck(on), cx);
                                });
                            })
                    })
                    .child(
                        Button::new("about-check-now", t)
                            .label(if checking { "Checking…" } else { "Check now" })
                            .disabled(checking)
                            .on_click(cx.listener(|this, _, _, cx| this.check_updates_now(cx))),
                    ),
            )
            .child(match &self.update_check_state {
                UpdateCheckState::Idle | UpdateCheckState::Checking => div().into_any_element(),
                UpdateCheckState::UpToDate => div()
                    .text_size(px(12.0))
                    .text_color(Hsla::from(t.muted))
                    .child("You have the latest version.")
                    .into_any_element(),
                UpdateCheckState::Failed(msg) => div()
                    .text_size(px(12.0))
                    .text_color(Hsla::from(t.error))
                    .child(SharedString::from(msg.clone()))
                    .into_any_element(),
                UpdateCheckState::Available(ver) => {
                    let msg = if self_update {
                        format!("OmaCal {ver} is available.")
                    } else {
                        format!("OmaCal {ver} is available. Re-run the install command to update.")
                    };
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(Hsla::from(t.text))
                                .child(SharedString::from(msg)),
                        )
                        .when(self_update, |el| {
                            el.child(
                                Button::new("about-update-install", t)
                                    .label("Update")
                                    .variant(ButtonVariant::Primary)
                                    .on_click(move |_, _, cx| {
                                        s_install.update(cx, |st, cx| st.install_update(cx));
                                    }),
                            )
                        })
                        .child(
                            Button::new("about-whats-new", t)
                                .label("What's new")
                                .variant(ButtonVariant::Outline)
                                .on_click(move |_, _, cx| {
                                    if let Some(ref b) = s_whats_new.read(cx).backend {
                                        let _ = crate::update::open_latest_release(&b.state);
                                    }
                                }),
                        )
                        .into_any_element()
                }
            })
            .child(hint_text(
                "Once a day, or when you press Check now, asks GitHub's public release list whether a newer version is out.",
                t,
            ))
            .when_some(self.about_note.clone(), |el, err| {
                el.child(banner_note(err, true, t))
            })
    }
}

impl Focusable for SettingsModalView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for SettingsModalView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (t, s_opt, version) = {
            let st = self.store.read(cx);
            (
                st.tokens.clone(),
                st.settings.clone(),
                st.status
                    .as_ref()
                    .map(|st| st.version.clone())
                    .unwrap_or_default(),
            )
        };

        let active_tab = self.active_tab;
        let body_el = match active_tab {
            SettingsTab::General => self
                .render_general_tab(s_opt.as_ref(), &t, cx)
                .into_any_element(),
            SettingsTab::Appearance => self
                .render_appearance_tab(s_opt.as_ref(), &t, cx)
                .into_any_element(),
            SettingsTab::Menubar => self
                .render_menubar_tab(s_opt.as_ref(), &t, cx)
                .into_any_element(),
            SettingsTab::Calendars => self.render_calendars_tab(&t, cx).into_any_element(),
            SettingsTab::Accounts => self.render_accounts_tab(&t, cx).into_any_element(),
            SettingsTab::Notifications => self
                .render_notifications_tab(s_opt.as_ref(), &t, cx)
                .into_any_element(),
            SettingsTab::About => self
                .render_about_tab(s_opt.as_ref(), &t, cx)
                .into_any_element(),
        };

        let modal = div()
            .id("settings-modal-dialog")
            .debug_selector(|| "settings-modal-dialog".into())
            .track_focus(&self.focus_handle)
            .w(px(650.0))
            .max_w(px(680.0))
            .h(px(580.0))
            .max_h(px(640.0))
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
                    0.5,
                )),
                offset: gpui::point(px(0.0), px(12.0)),
                blur_radius: px(40.0),
                spread_radius: px(0.0),
                inset: false,
            }])
            .overflow_hidden()
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _, cx| {
                if ev.keystroke.key == "left" || ev.keystroke.key == "right" {
                    let cur = ALL_TABS
                        .iter()
                        .position(|(tab, _)| *tab == this.active_tab)
                        .unwrap_or(0);
                    let next = if ev.keystroke.key == "right" {
                        (cur + 1) % ALL_TABS.len()
                    } else {
                        (cur + ALL_TABS.len() - 1) % ALL_TABS.len()
                    };
                    this.set_tab(ALL_TABS[next].0, cx);
                    cx.stop_propagation();
                }
            }))
            // Tab bar
            .child(
                div()
                    .id("settings-tabs")
                    .px(px(8.0))
                    .pt(px(8.0))
                    .border_b_1()
                    .border_color(Hsla::from(t.hairline))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(2.0))
                    .children(ALL_TABS.iter().enumerate().map(|(i, &(tab_id, label))| {
                        let is_on = active_tab == tab_id;
                        div()
                            .id(("settings-tab", i))
                            .px(px(12.0))
                            .py(px(6.0))
                            .rounded_t(px(6.0))
                            .cursor_pointer()
                            .when(is_on, |el| {
                                el.bg(Hsla::from(with_alpha(t.text, 0.08)))
                                    .text_color(Hsla::from(t.text))
                                    .font_weight(FontWeight::MEDIUM)
                            })
                            .when(!is_on, |el| {
                                el.text_color(Hsla::from(t.muted))
                                    .hover(|s| s.text_color(Hsla::from(t.text)))
                            })
                            .text_size(px(12.5))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.set_tab(tab_id, cx);
                            }))
                            .child(label)
                    }))
                    .child(div().flex_1())
                    .child(
                        Button::new("settings-close-btn", &t)
                            .label("×")
                            .size(ButtonSize::Xs)
                            .variant(ButtonVariant::Ghost)
                            .on_click(cx.listener(|this, _, _, cx| this.close(cx))),
                    ),
            )
            // Scrollable pane content
            .child(
                div()
                    .id("settings-pane-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p(px(24.0))
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .child(body_el)
                    .when_some(self.note.clone(), |el, (msg, is_err)| {
                        el.child(banner_note(msg, is_err, &t))
                    }),
            )
            // Footer version
            .when(!version.is_empty(), |el| {
                el.child(
                    div()
                        .id("settings-version-footer")
                        .px(px(24.0))
                        .py(px(12.0))
                        .border_t_1()
                        .border_color(Hsla::from(t.hairline))
                        .text_size(px(11.5))
                        .text_color(Hsla::from(t.muted))
                        .child(SharedString::from(format!("OmaCal {version}"))),
                )
            });

        div()
            .id("settings-modal-backdrop")
            .absolute()
            .inset_0()
            .bg(Hsla::from(with_alpha(
                gpui::Rgba {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: 1.0,
                },
                0.35,
            )))
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.close(cx);
                    cx.stop_propagation();
                }),
            )
            .child(modal)
            .into_any_element()
    }
}

fn clone_account_vm(a: &AccountVm) -> AccountVm {
    AccountVm {
        id: a.id,
        email: a.email.clone(),
        provider: a.provider.clone(),
        server_url: a.server_url.clone(),
        username: a.username.clone(),
        needs_reconnect: a.needs_reconnect,
    }
}

fn default_desktop() -> &'static str {
    if cfg!(target_os = "macos") {
        "macos"
    } else if crate::theme::omarchy_theme_dir().is_some() {
        "omarchy"
    } else {
        "linux"
    }
}

fn history_label(months: i64) -> &'static str {
    match months {
        6 => "6 months",
        24 => "2 years",
        60 => "5 years",
        0 => "Everything",
        _ => "2 years",
    }
}

fn default_cal_options(cals: &[omacal_store::CalendarRow]) -> Vec<SelectOption<Option<i64>>> {
    let writable = writable_calendars(cals);
    let primary = cals.iter().find(|c| c.is_primary);
    let effective = primary.or_else(|| writable.first().copied());
    let primary_label = match effective {
        Some(c) => format!("Your primary — {}", c.summary),
        None => "Your primary calendar".into(),
    };
    let mut out = vec![SelectOption {
        value: None,
        label: primary_label.into(),
    }];
    for c in writable {
        out.push(SelectOption {
            value: Some(c.id),
            label: c.summary.clone().into(),
        });
    }
    out
}

fn location_click_options(desktop: &str) -> Vec<SelectOption<LocationClick>> {
    let mut out = Vec::new();
    if desktop == "omarchy" {
        out.push(SelectOption {
            value: LocationClick::MapWindow,
            label: "Opens a map window".into(),
        });
    }
    out.push(SelectOption {
        value: LocationClick::MapApp,
        label: if desktop == "macos" {
            "Opens Apple Maps".into()
        } else {
            "Opens the default map".into()
        },
    });
    out.push(SelectOption {
        value: LocationClick::Copy,
        label: "Copies it".into(),
    });
    out
}

fn location_click_shown(s: Option<&AppSettings>) -> LocationClick {
    let c = s.map(|st| st.location_click).unwrap_or(LocationClick::MapApp);
    if c == LocationClick::MapWindow && s.is_some_and(|st| st.desktop != "omarchy") {
        LocationClick::MapApp
    } else {
        c
    }
}

fn auto_theme_options(dark: bool) -> Vec<SelectOption<Appearance>> {
    APPEARANCE_OPTIONS
        .iter()
        .copied()
        .filter(|(id, _)| {
            !matches!(id, Appearance::Auto | Appearance::Light | Appearance::Dark)
                && id.suits(dark)
        })
        .map(|(value, label)| SelectOption {
            value,
            label: label.into(),
        })
        .collect()
}

fn visible_start_options(end_hour: u8, tf: TimeFormat) -> Vec<SelectOption<u8>> {
    let tz = jiff::tz::TimeZone::UTC;
    (0..end_hour)
        .map(|h| {
            let ms = jiff::civil::date(2020, 1, 1)
                .at(h as i8, 0, 0, 0)
                .to_zoned(tz.clone())
                .map_or(0, |z| z.timestamp().as_millisecond());
            SelectOption {
                value: h,
                label: format_clock_in(ms, tf, &tz).into(),
            }
        })
        .collect()
}

fn visible_end_options(start_hour: u8, tf: TimeFormat) -> Vec<SelectOption<u8>> {
    let tz = jiff::tz::TimeZone::UTC;
    ((start_hour + 1)..=24)
        .map(|h| {
            let label = if h == 24 {
                "Midnight (end of day)".to_string()
            } else {
                let ms = jiff::civil::date(2020, 1, 1)
                    .at(h as i8, 0, 0, 0)
                    .to_zoned(tz.clone())
                    .map_or(0, |z| z.timestamp().as_millisecond());
                format_clock_in(ms, tf, &tz)
            };
            SelectOption {
                value: h,
                label: label.into(),
            }
        })
        .collect()
}

fn format_pct(v: f64) -> String {
    let rounded = (v * 10.0).round() / 10.0;
    if (rounded.fract()).abs() < 1e-6 {
        format!("{:.0}%", rounded)
    } else {
        format!("{:.1}%", rounded)
    }
}

fn field_label(text: impl Into<SharedString>, t: &ThemeTokens) -> impl IntoElement {
    div()
        .text_size(px(10.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(Hsla::from(t.muted))
        .child(text.into())
}

fn unit_label(text: impl Into<SharedString>, t: &ThemeTokens) -> impl IntoElement {
    div()
        .text_size(px(12.0))
        .text_color(Hsla::from(t.muted))
        .child(text.into())
}

fn hint_text(text: impl Into<SharedString>, t: &ThemeTokens) -> impl IntoElement {
    div()
        .text_size(px(11.0))
        .text_color(Hsla::from(with_alpha(t.muted, 0.9)))
        .child(text.into())
}

fn section_header(text: impl Into<SharedString>, t: &ThemeTokens) -> impl IntoElement {
    div()
        .w_full()
        .mt(px(8.0))
        .pt(px(12.0))
        .border_t_1()
        .border_color(Hsla::from(t.hairline))
        .text_size(px(13.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(Hsla::from(t.text))
        .child(text.into())
}

fn row_note(msg: String, is_err: bool, t: &ThemeTokens) -> impl IntoElement {
    div()
        .text_size(px(11.5))
        .text_color(Hsla::from(if is_err { t.error } else { t.accent }))
        .child(SharedString::from(msg))
}

fn banner_note(msg: String, is_err: bool, t: &ThemeTokens) -> impl IntoElement {
    div()
        .w_full()
        .px(px(8.0))
        .py(px(6.0))
        .rounded(px(5.0))
        .bg(Hsla::from(if is_err {
            t.error_wash()
        } else {
            with_alpha(t.text, 0.06)
        }))
        .text_size(px(11.5))
        .text_color(Hsla::from(if is_err { t.error } else { t.muted }))
        .child(SharedString::from(msg))
}

fn prose_p(text: &'static str, t: &ThemeTokens) -> impl IntoElement {
    div()
        .text_size(px(12.5))
        .text_color(Hsla::from(t.text))
        .child(text)
}
