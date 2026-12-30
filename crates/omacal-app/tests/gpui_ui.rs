#![cfg(feature = "test-support")]

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use gpui::{
    point, px, size, AppContext, Bounds, Focusable, Keystroke, Modifiers, QuitMode,
    VisualTestContext,
};
use omacal_lib::test_support::{
    hidden_events_count, hide_event, make_rect, menubar_feed, read_settings, seed_demo,
    tray_rect_to_gpui_bounds, AppStatus, Appearance, Feed, FeedAgendaDay, FeedEvent, FeedPanel,
    FeedTask, FeedToday, Palette, Setting, TimeFormat,
};
use omacal_lib::ui::app_window::OmacalApp;
use omacal_lib::ui::logic::views::View;
use omacal_lib::ui::menubar_window::{
    MenubarPopup, PopupToggleAction, PopupToggleGuard, MENUBAR_POPUP_HEIGHT, MENUBAR_POPUP_WIDTH,
};
use omacal_lib::ui::overlays::settings_modal::{CaldavKind, SettingsModalView};
use omacal_lib::ui::state::{CalendarStore, SettingsTab};
use omacal_lib::{BackendEvent, BackendHandle};

fn secondary_modifiers() -> Modifiers {
    if cfg!(target_os = "macos") {
        Modifiers {
            platform: true,
            ..Default::default()
        }
    } else {
        Modifiers {
            control: true,
            ..Default::default()
        }
    }
}

fn key(k: &str) -> Keystroke {
    Keystroke {
        modifiers: Modifiers::default(),
        key: k.into(),
        key_char: if k.len() == 1 { Some(k.into()) } else { None },
    }
}

fn secondary_key(k: &str) -> Keystroke {
    Keystroke {
        modifiers: secondary_modifiers(),
        key: k.into(),
        key_char: None,
    }
}

fn setup_rt_and_pool() -> (tokio::runtime::Runtime, sqlx::SqlitePool) {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    let pool = rt.block_on(omacal_store::connect_memory()).unwrap();
    (rt, pool)
}

fn teardown_rt(vcx: &mut VisualTestContext, rt: &tokio::runtime::Runtime) {
    vcx.run_until_parked();
    for win in vcx.windows() {
        let _ = vcx.update_window(win, |_, w, _| w.remove_window());
    }
    for _ in 0..8 {
        vcx.run_until_parked();
        rt.block_on(tokio::task::yield_now());
        std::thread::sleep(Duration::from_millis(3));
    }
    vcx.run_until_parked();
}

#[gpui::test]
fn settings_modal_all_7_tabs_and_live_mutations(cx: &mut gpui::TestAppContext) {
    let (rt, pool) = setup_rt_and_pool();
    let now_ms = 1_788_775_200_000_i64; // 2026-09-07 10:00:00 UTC

    rt.block_on(async {
        // Seed Google, CalDAV, and WebCal accounts + calendars + an event to hide
        sqlx::query(
            "INSERT INTO accounts (id, google_sub, email, created_at, provider, server_url, username)
             VALUES (1, 'g-1', 'me@gmail.com', 0, 'google', NULL, NULL),
                    (2, 'caldav:me@icloud.com', 'me@icloud.com', 0, 'caldav', 'https://caldav.icloud.com/', 'me@icloud.com'),
                    (3, 'webcal:holidays', 'https://example.com/holidays.ics', 0, 'webcal', 'https://example.com/holidays.ics', NULL)",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO calendars (id, account_id, google_id, summary, color_hex, timezone, access_role, is_primary, selected, sync_enabled)
             VALUES (1, 1, 'primary', 'Work', '#5b8def', 'UTC', 'owner', 1, 1, 1),
                    (2, 2, 'home', 'Personal', '#2aa198', 'UTC', 'owner', 0, 1, 1)",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO events (id, calendar_id, google_id, summary, start_utc, end_utc, start_tz, end_tz, is_all_day, status, updated_at)
             VALUES (10, 1, 'spam-ev', 'Spam Webinar', ?1, ?2, 'UTC', 'UTC', 0, 'confirmed', 0)",
        )
        .bind(now_ms + 3_600_000)
        .bind(now_ms + 7_200_000)
        .execute(&pool)
        .await
        .unwrap();
    });

    let (backend, _rx) = BackendHandle::for_test_with_demo(pool.clone(), rt.handle().clone(), true);
    rt.block_on(hide_event(&backend.state, 10)).unwrap();
    assert_eq!(rt.block_on(hidden_events_count(&backend.state)), 1);

    let dark = Palette::named(Appearance::DaylightDark).unwrap();
    let initial_settings = rt.block_on(read_settings(&pool));

    let store = cx.new(|cx| {
        let mut s = CalendarStore::new(dark, "UTC".into(), Some(backend.clone()), now_ms);
        s.apply_settings_snapshot(initial_settings);
        s.status = Some(AppStatus {
            accounts: vec![
                "me@gmail.com".into(),
                "me@icloud.com".into(),
                "https://example.com/holidays.ics".into(),
            ],
            needs_reauth: vec![],
            caldav_reauth: vec![],
            update: None,
            version: "6.22.0".into(),
            system_tz_change: None,
            last_sync_ms: None,
            demo: true,
            overlay_titlebar: cfg!(target_os = "macos"),
            self_update: false,
        });
        s.bootstrap(cx);
        s
    });

    let (modal, vcx) = cx.add_window_view(|window, cx| {
        SettingsModalView::new(store.clone(), SettingsTab::General, window, cx)
    });
    vcx.run_until_parked();

    // 1. General tab: sync interval validation + persistence
    vcx.read(|cx| {
        assert_eq!(modal.read(cx).active_tab(), SettingsTab::General);
        assert_eq!(modal.read(cx).account_count(cx), 3);
    });

    modal.update(vcx, |m, cx| {
        m.set_interval_text("0", cx);
        m.save_interval(cx);
    });
    vcx.run_until_parked();
    vcx.read(|cx| {
        let note = modal.read(cx).interval_note().expect("refusal note");
        assert!(note.1, "0 minutes must be refused as an error");
        assert!(note.0.contains("once a minute"));
    });

    modal.update(vcx, |m, cx| {
        m.set_interval_text("abc", cx);
        m.save_interval(cx);
    });
    vcx.run_until_parked();
    vcx.read(|cx| {
        let note = modal.read(cx).interval_note().expect("non-integer refusal");
        assert!(note.1);
    });

    modal.update(vcx, |m, cx| {
        m.set_interval_text("10", cx);
        m.save_interval(cx);
        m.set_duration_text("45", cx);
        m.save_duration(cx);
    });
    vcx.run_until_parked();
    vcx.read(|cx| {
        let note = modal.read(cx).interval_note().expect("saved note");
        assert!(!note.1);
        assert_eq!(note.0, "Saved.");
        let d_note = modal.read(cx).duration_note().expect("duration saved");
        assert!(!d_note.1);
    });
    let persisted = rt.block_on(read_settings(&pool));
    assert_eq!(persisted.sync_interval_ms, 600_000);
    assert_eq!(persisted.default_event_duration_minutes, 45);

    // QuitOnClose mirrors into AppState::quit_on_close
    store.update(vcx, |s, cx| s.set_setting(Setting::QuitOnClose(true), cx));
    vcx.run_until_parked();
    assert!(backend.state.quit_on_close.load(Ordering::SeqCst));

    // 2. Appearance tab: live theme mutation, scale, hidden event count
    modal.update(vcx, |m, cx| m.set_tab(SettingsTab::Appearance, cx));
    vcx.run_until_parked();
    vcx.read(|cx| {
        assert_eq!(modal.read(cx).active_tab(), SettingsTab::Appearance);
        assert_eq!(modal.read(cx).hidden_event_count(), 1);
    });

    store.update(vcx, |s, cx| {
        s.set_setting(Setting::Appearance(Appearance::Daylight), cx);
        s.set_setting(Setting::InterfaceScalePercent(125), cx);
    });
    vcx.run_until_parked();
    // Apply emitted ThemeChanged from rx
    while let Ok(ev) = _rx.try_recv() {
        store.update(vcx, |s, cx| s.apply_backend_event(&ev, cx));
    }
    vcx.run_until_parked();
    vcx.read(|cx| {
        assert!(!store.read(cx).tokens.is_dark);
        assert_eq!(store.read(cx).tokens.scale.scale_percent, 125);
    });

    // 3. Menu bar tab: quiet_titles persistence and refusal on >50 lines
    modal.update(vcx, |m, cx| m.set_tab(SettingsTab::Menubar, cx));
    vcx.run_until_parked();
    vcx.read(|cx| assert_eq!(modal.read(cx).active_tab(), SettingsTab::Menubar));

    modal.update(vcx, |m, cx| {
        m.set_quiet_text("Unavailable\nHold", cx);
        m.save_quiet_titles(cx);
    });
    vcx.run_until_parked();
    let persisted = rt.block_on(read_settings(&pool));
    assert_eq!(persisted.quiet_titles, vec!["Unavailable", "Hold"]);

    let too_many: String = (0..51).map(|i| format!("Block {i}")).collect::<Vec<_>>().join("\n");
    modal.update(vcx, |m, cx| {
        m.set_quiet_text(&too_many, cx);
        m.save_quiet_titles(cx);
    });
    vcx.run_until_parked();
    vcx.read(|cx| {
        let qn = modal.read(cx).quiet_note().expect("quiet error note");
        assert!(qn.2);
    });
    let persisted_after = rt.block_on(read_settings(&pool));
    assert_eq!(persisted_after.quiet_titles, vec!["Unavailable", "Hold"]);

    // 4. Calendars tab
    modal.update(vcx, |m, cx| m.set_tab(SettingsTab::Calendars, cx));
    vcx.run_until_parked();
    vcx.read(|cx| assert_eq!(modal.read(cx).active_tab(), SettingsTab::Calendars));

    // 5. Accounts tab: CalDAV & WebCal forms
    modal.update(vcx, |m, cx| m.set_tab(SettingsTab::Accounts, cx));
    vcx.run_until_parked();
    vcx.read(|cx| assert_eq!(modal.read(cx).active_tab(), SettingsTab::Accounts));
    modal.update(vcx, |m, cx| m.open_caldav_form(CaldavKind::Icloud, cx));
    vcx.read(|cx| assert_eq!(modal.read(cx).is_caldav_form_open(), Some(CaldavKind::Icloud)));
    modal.update(vcx, |m, cx| m.open_webcal_form(cx));
    vcx.read(|cx| {
        assert!(modal.read(cx).is_webcal_form_open());
        assert_eq!(modal.read(cx).is_caldav_form_open(), None);
    });

    // 6. Notifications tab
    modal.update(vcx, |m, cx| m.set_tab(SettingsTab::Notifications, cx));
    vcx.run_until_parked();
    vcx.read(|cx| assert_eq!(modal.read(cx).active_tab(), SettingsTab::Notifications));
    store.update(vcx, |s, cx| {
        s.set_setting(Setting::FallbackReminderMinutes(vec![60, 15, 5]), cx);
    });
    vcx.run_until_parked();
    assert_eq!(
        rt.block_on(read_settings(&pool)).fallback_reminder_minutes,
        vec![60, 15, 5]
    );

    // 7. About tab
    modal.update(vcx, |m, cx| m.set_tab(SettingsTab::About, cx));
    vcx.run_until_parked();
    vcx.read(|cx| assert_eq!(modal.read(cx).active_tab(), SettingsTab::About));
    teardown_rt(vcx, &rt);
}

#[gpui::test]
fn menubar_popup_agenda_day_toggle_earlier_fold_truncation_and_keys(
    cx: &mut gpui::TestAppContext,
) {
    let (rt, pool) = setup_rt_and_pool();

    // Seed 205 events on today so upcoming::current hits the 200-event cap and sets truncated=true
    let now_dt = jiff::Timestamp::now()
        .to_zoned(jiff::tz::TimeZone::system())
        .date();
    let day_start = now_dt
        .to_zoned(jiff::tz::TimeZone::system())
        .unwrap()
        .timestamp()
        .as_millisecond();
    let now_ms = day_start + 12 * 3_600_000;

    rt.block_on(async {
        sqlx::query("INSERT INTO accounts (id, google_sub, email, created_at) VALUES (1, 'g1', 'u@x.com', 0)")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO calendars (id, account_id, google_id, summary, color_hex, timezone, access_role, selected, sync_enabled)
             VALUES (1, 1, 'primary', 'Work', '#5b8def', 'UTC', 'owner', 1, 1)",
        )
        .execute(&pool)
        .await
        .unwrap();
        for i in 0..205_i64 {
            let start = day_start + (i % 20) * 1_800_000;
            sqlx::query(
                "INSERT INTO events (calendar_id, google_id, summary, start_utc, end_utc, start_tz, end_tz, is_all_day, status, updated_at)
                 VALUES (1, ?1, ?2, ?3, ?4, 'UTC', 'UTC', 0, 'confirmed', 0)",
            )
            .bind(format!("ev-{i}"))
            .bind(format!("Meeting {i}"))
            .bind(start)
            .bind(start + 900_000)
            .execute(&pool)
            .await
            .unwrap();
        }
    });

    let (backend, _rx) = BackendHandle::for_test(pool.clone(), rt.handle().clone());
    let real_feed = rt.block_on(menubar_feed(&backend.state)).unwrap();
    assert!(
        real_feed.panel.as_ref().is_some_and(|p| p.truncated),
        "205 events on one day must trigger the 200-event truncation notice"
    );

    // Deterministic feed with earlier, ongoing, joinable upcoming, due task, and truncated=true
    let earlier_ev = FeedEvent {
        title: Some("Morning Sync".into()),
        start_ms: now_ms - 7_200_000,
        end_ms: now_ms - 3_600_000,
        all_day: false,
        tz: "UTC".into(),
        location: None,
        attendees: 2,
        response: Some("accepted".into()),
        conference: None,
        colors: vec![],
        color: Some("#5b8def".into()),
        calendar: Some("Work".into()),
    };
    let ongoing_ev = FeedEvent {
        title: Some("Design Review".into()),
        start_ms: now_ms - 900_000,
        end_ms: now_ms + 900_000,
        all_day: false,
        tz: "UTC".into(),
        location: None,
        attendees: 4,
        response: Some("accepted".into()),
        conference: None,
        colors: vec![],
        color: Some("#2aa198".into()),
        calendar: Some("Work".into()),
    };
    let joinable_ev = FeedEvent {
        title: Some("Product Call".into()),
        start_ms: now_ms + 180_000,
        end_ms: now_ms + 2_100_000,
        all_day: false,
        tz: "UTC".into(),
        location: None,
        attendees: 3,
        response: Some("accepted".into()),
        conference: Some("https://meet.google.com/abc-defg-hij".into()),
        colors: vec![],
        color: Some("#e2a03f".into()),
        calendar: Some("Work".into()),
    };

    let feed = Feed {
        combine_identical_events: false,
        tray_icon: true,
        version: 1,
        generated_ms: now_ms,
        events: vec![ongoing_ev.clone(), joinable_ev.clone()],
        tasks: vec![FeedTask {
            title: "Ship M6".into(),
            due_ms: now_ms - 60_000,
            all_day: false,
            overdue: true,
            list: Some("Work".into()),
            color: Some("#e2564a".into()),
            priority: 1,
        }],
        today: Some(FeedToday {
            label: "7".into(),
            day: 7,
            show: true,
        }),
        panel: Some(FeedPanel {
            agenda_days: vec![FeedAgendaDay {
                date_label: "TODAY".into(),
                events: vec![earlier_ev.clone(), ongoing_ev.clone(), joinable_ev.clone()],
            }],
            truncated: true,
            visible_start_ms: day_start,
            visible_end_ms: day_start + 86_400_000,
            day_start_ms: day_start,
            day_end_ms: day_start + 86_400_000,
            date: now_dt.to_string(),
            date_label: "Mon".into(),
            utc_offset_seconds: 0,
            date_format: omacal_lib::test_support::DateFormat::Iso,
            clocks: HashMap::new(),
            hours: vec![],
            timezone: "UTC".into(),
            time_format: TimeFormat::H24,
            day_view: false,
            label: true,
            label_format: "{title} @ {time}  {countdown}".into(),
            join_minutes: 5,
            label_hours: 24,
            earlier: "folded".into(),
            tomorrow: true,
            days_ahead: 0,
            per_day: 6,
            events: vec![earlier_ev, ongoing_ev, joinable_ev],
        }),
    };

    let dark = Palette::named(Appearance::DaylightDark).unwrap();
    let closed_count = Rc::new(Cell::new(0usize));
    let closed_flag = closed_count.clone();

    let (popup, vcx) = cx.add_window_view(|window, cx| {
        MenubarPopup::new_with_feed(None, feed, dark.clone(), now_ms, None, window, cx).on_close(
            move |_, _| {
                closed_flag.set(closed_flag.get() + 1);
            },
        )
    });
    vcx.run_until_parked();

    vcx.read(|cx| {
        let p = popup.read(cx);
        assert!(!p.is_day_view());
        assert!(p.is_truncated());
        assert!(p.has_join_banner());
        assert!(!p.is_earlier_open());
        assert_eq!(p.due_task_count(), 1);
        assert_eq!(
            p.section_titles(),
            vec!["EARLIER TODAY", "ONGOING", "UPCOMING"]
        );
    });

    // Unfold earlier today
    popup.update(vcx, |p, cx| p.toggle_earlier(cx));
    vcx.run_until_parked();
    vcx.read(|cx| assert!(popup.read(cx).is_earlier_open()));

    // Toggle Agenda -> Day timeline view on the deterministic 3-event feed
    popup.update(vcx, |p, cx| p.change_view(true, cx));
    vcx.run_until_parked();
    vcx.read(|cx| {
        let p = popup.read(cx);
        assert!(p.is_day_view());
        assert_eq!(p.timeline_block_count(), 3);
    });

    // Focus popup and test Esc close + 'j' join shortcut
    let win = vcx.windows()[0];
    vcx.update_window(win, |_, window, cx| {
        popup.read(cx).focus_handle(cx).focus(window, cx);
    })
    .unwrap();
    vcx.dispatch_keystroke(win, key("escape"));
    vcx.run_until_parked();
    assert_eq!(closed_count.get(), 1);

    vcx.dispatch_keystroke(win, key("j"));
    vcx.run_until_parked();
    assert_eq!(closed_count.get(), 2);
    teardown_rt(vcx, &rt);

    // Verify backend-connected MenubarPopup persists menubar_day_view in SQLite
    let (_rt2, pool2) = setup_rt_and_pool();
    let (backend2, _rx2) = BackendHandle::for_test(pool2.clone(), rt.handle().clone());
    let (db_popup, db_vcx) = cx.add_window_view(|window, cx| {
        MenubarPopup::new(Some(backend2), dark, None, window, cx)
    });
    db_vcx.run_until_parked();
    db_popup.update(db_vcx, |p, cx| p.change_view(true, cx));
    db_vcx.run_until_parked();
    assert!(rt.block_on(read_settings(&pool2)).menubar_day_view);
    teardown_rt(db_vcx, &rt);

    // Verify PopupToggleGuard prevents NonactivatingPanel blur/reopen race
    let mut guard = PopupToggleGuard::new(Duration::from_millis(250));
    let t0 = Instant::now();
    assert_eq!(guard.decide(t0, false), PopupToggleAction::Open);
    assert_eq!(
        guard.decide(t0 + Duration::from_millis(50), true),
        PopupToggleAction::Close
    );
    assert_eq!(
        guard.decide(t0 + Duration::from_millis(80), false),
        PopupToggleAction::Suppress
    );
    guard.mark_closed(t0 + Duration::from_millis(400));
    assert_eq!(
        guard.decide(t0 + Duration::from_millis(500), false),
        PopupToggleAction::Suppress
    );
    assert_eq!(
        guard.decide(t0 + Duration::from_millis(700), false),
        PopupToggleAction::Open
    );

    // Verify Retina DPI rect clamping
    let visible = Bounds::new(point(px(0.0), px(25.0)), size(px(1440.0), px(875.0)));
    let rect = make_rect(2600.0, 0.0, 80, 44);
    let bounds = tray_rect_to_gpui_bounds(
        rect,
        2.0,
        size(px(MENUBAR_POPUP_WIDTH), px(MENUBAR_POPUP_HEIGHT)),
        visible,
    );
    assert_eq!(bounds.origin.x, px(920.0));
    assert_eq!(bounds.origin.y, px(25.0));
    assert_eq!(bounds.size.width, px(420.0));
    assert_eq!(bounds.size.height, px(600.0));
}

#[gpui::test]
fn quit_mode_explicit_window_close_and_reopen(cx: &mut gpui::TestAppContext) {
    let (rt, pool) = setup_rt_and_pool();
    let (backend, _rx) = BackendHandle::for_test(pool, rt.handle().clone());
    let dark = Palette::named(Appearance::DaylightDark).unwrap();

    cx.update(|app| app.set_quit_mode(QuitMode::Explicit));

    let store = cx.new(|_| {
        CalendarStore::new(dark, "UTC".into(), Some(backend.clone()), 1_788_775_200_000)
    });

    let (app1, vcx1) = cx.add_window_view(|w, cx| OmacalApp::new(store.clone(), None, w, cx));
    app1.update(vcx1, |app, cx| app.switch_view(View::Month, cx));
    vcx1.run_until_parked();

    assert!(vcx1.simulate_close());
    let win1 = vcx1.windows()[0];
    vcx1.update_window(win1, |_, w, _| w.remove_window()).unwrap();
    vcx1.run_until_parked();
    assert!(vcx1.windows().is_empty());

    // Reopen window attached to preserved store
    let (app2, vcx2) = cx.add_window_view(|w, cx| OmacalApp::new(store.clone(), None, w, cx));
    vcx2.read(|cx| {
        assert_eq!(app2.read(cx).store.read(cx).view, View::Month);
    });

    // Enable quit_on_close and verify close runs cleanly
    backend.state.quit_on_close.store(true, Ordering::SeqCst);
    assert!(vcx2.simulate_close());
    vcx2.run_until_parked();
    teardown_rt(vcx2, &rt);
}

#[gpui::test]
fn end_to_end_keyboard_overlays_and_views(cx: &mut gpui::TestAppContext) {
    let (rt, pool) = setup_rt_and_pool();
    let now_ms = 1_788_775_200_000_i64;
    rt.block_on(seed_demo(&pool, now_ms)).unwrap();

    let (backend, _rx) = BackendHandle::for_test_with_demo(pool, rt.handle().clone(), true);
    let dark = Palette::named(Appearance::DaylightDark).unwrap();

    let store = cx.new(|cx| {
        let mut s = CalendarStore::new(dark, "UTC".into(), Some(backend), now_ms);
        s.status = Some(AppStatus {
            accounts: vec![],
            needs_reauth: vec![],
            caldav_reauth: vec![],
            update: None,
            version: "6.22.0".into(),
            system_tz_change: None,
            last_sync_ms: None,
            demo: true,
            overlay_titlebar: false,
            self_update: false,
        });
        s.bootstrap(cx);
        s
    });

    let (_app, vcx) = cx.add_window_view(|w, cx| OmacalApp::new(store.clone(), None, w, cx));
    vcx.run_until_parked();

    let win = vcx.windows()[0];

    // Switch views 1..5 via keyboard
    vcx.dispatch_keystroke(win, key("1"));
    vcx.run_until_parked();
    vcx.read(|cx| assert_eq!(store.read(cx).view, View::Day));

    vcx.dispatch_keystroke(win, key("3"));
    vcx.run_until_parked();
    vcx.read(|cx| assert_eq!(store.read(cx).view, View::Month));

    // Toggle filmstrip on Month, then verify it no-ops on Year
    vcx.dispatch_keystroke(win, key("f"));
    vcx.run_until_parked();
    vcx.read(|cx| assert!(store.read(cx).filmstrip_mode));

    vcx.dispatch_keystroke(win, key("4"));
    vcx.run_until_parked();
    vcx.read(|cx| assert_eq!(store.read(cx).view, View::Year));
    vcx.dispatch_keystroke(win, key("f"));
    vcx.run_until_parked();
    vcx.read(|cx| assert!(store.read(cx).filmstrip_mode));

    vcx.dispatch_keystroke(win, key("5"));
    vcx.run_until_parked();
    vcx.read(|cx| assert_eq!(store.read(cx).view, View::BigYear));

    // Back to Week & turn off filmstrip
    vcx.dispatch_keystroke(win, key("2"));
    vcx.run_until_parked();
    vcx.dispatch_keystroke(win, key("f"));
    vcx.run_until_parked();
    vcx.read(|cx| {
        assert_eq!(store.read(cx).view, View::Week);
        assert!(!store.read(cx).filmstrip_mode);
    });

    // Toggle Tasks sidebar with X
    vcx.dispatch_keystroke(win, key("x"));
    vcx.run_until_parked();
    vcx.read(|cx| assert!(store.read(cx).tasks_open));

    // Open Quick Add (Q) and close with Escape
    vcx.dispatch_keystroke(win, key("q"));
    vcx.run_until_parked();
    vcx.read(|cx| assert!(store.read(cx).has_overlays()));
    vcx.dispatch_keystroke(win, key("escape"));
    vcx.run_until_parked();
    vcx.read(|cx| assert!(!store.read(cx).has_overlays()));

    // Open Search (/) and close with Escape
    vcx.dispatch_keystroke(win, key("/"));
    vcx.run_until_parked();
    vcx.read(|cx| assert!(store.read(cx).has_overlays()));
    vcx.dispatch_keystroke(win, key("escape"));
    vcx.run_until_parked();
    vcx.read(|cx| assert!(!store.read(cx).has_overlays()));

    // Open Command Palette (Cmd/Ctrl + K) and toggle close
    vcx.dispatch_keystroke(win, secondary_key("k"));
    vcx.run_until_parked();
    vcx.read(|cx| assert!(store.read(cx).has_overlays()));
    vcx.dispatch_keystroke(win, secondary_key("k"));
    vcx.run_until_parked();
    vcx.read(|cx| assert!(!store.read(cx).has_overlays()));

    // Open ShortcutSheet (?) and close with Escape
    vcx.dispatch_keystroke(win, key("?"));
    vcx.run_until_parked();
    vcx.read(|cx| assert!(store.read(cx).has_overlays()));
    vcx.dispatch_keystroke(win, key("escape"));
    vcx.run_until_parked();
    vcx.read(|cx| assert!(!store.read(cx).has_overlays()));

    // Open Settings via Cmd/Ctrl + , and close with Escape
    vcx.dispatch_keystroke(win, secondary_key(","));
    vcx.run_until_parked();
    vcx.read(|cx| assert!(store.read(cx).has_overlays()));
    vcx.dispatch_keystroke(win, key("escape"));
    vcx.run_until_parked();
    vcx.read(|cx| assert!(!store.read(cx).has_overlays()));

    // Open Settings About via F1 and close with Escape
    vcx.dispatch_keystroke(win, key("f1"));
    vcx.run_until_parked();
    vcx.read(|cx| assert!(store.read(cx).has_overlays()));
    vcx.dispatch_keystroke(win, key("escape"));
    vcx.run_until_parked();
    vcx.read(|cx| assert!(!store.read(cx).has_overlays()));

    // Live BackendEvent::ThemeChanged repaints tokens immediately
    let light = Palette::named(Appearance::Daylight).unwrap();
    store.update(vcx, |s, cx| {
        s.apply_backend_event(&BackendEvent::ThemeChanged(light.clone()), cx);
    });
    vcx.run_until_parked();
    vcx.read(|cx| {
        assert_eq!(store.read(cx).palette, light);
        assert!(!store.read(cx).tokens.is_dark);
    });
    teardown_rt(vcx, &rt);
}

#[gpui::test]
fn gate2_omarchy_font_weather_8day_and_hamburger_parity(cx: &mut gpui::TestAppContext) {
    cx.executor().allow_parking();
    let (rt, pool) = setup_rt_and_pool();
    let _tok = rt.enter();
    let now_ms = 1_785_715_200_000_i64 + 3 * 86_400_000 + 10 * 3_600_000; // 2026-08-06 10:00Z
    rt.block_on(seed_demo(&pool, now_ms)).unwrap();

    let (backend, _rx) = BackendHandle::for_test_with_demo(pool, rt.handle().clone(), true);
    let dark = Palette::named(Appearance::DaylightDark).unwrap();

    let store = cx.new(|cx| {
        let mut s = CalendarStore::new(dark.clone(), "UTC".into(), Some(backend), now_ms);
        s.status = Some(AppStatus {
            accounts: vec![],
            needs_reauth: vec![],
            caldav_reauth: vec![],
            update: None,
            version: "6.22.0".into(),
            system_tz_change: None,
            last_sync_ms: None,
            demo: true,
            overlay_titlebar: false,
            self_update: false,
        });
        s.bootstrap(cx);
        s
    });

    let (app, vcx) = cx.add_window_view(|w, cx| OmacalApp::new(store.clone(), None, w, cx));
    for _ in 0..400 {
        vcx.run_until_parked();
        if vcx.read(|cx| {
            let s = store.read(cx);
            s.settings.is_some()
                && s.status.is_some()
                && s.week.is_some()
                && s.weather.is_some()
        }) {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }

    // 1. omarchy_font wiring on CalendarStore + OmacalApp root
    store.update(vcx, |s, cx| {
        s.use_omarchy_font = true;
        s.omarchy_font = Some("JetBrains Mono".into());
        cx.notify();
    });
    vcx.run_until_parked();
    vcx.read(|cx| {
        assert_eq!(store.read(cx).active_omarchy_font(), Some("JetBrains Mono"));
    });
    assert!(vcx.debug_bounds("omacal-app-root").is_some());

    // Disable use_omarchy_font clears active font
    store.update(vcx, |s, cx| {
        s.use_omarchy_font = false;
        cx.notify();
    });
    vcx.run_until_parked();
    vcx.read(|cx| assert_eq!(store.read(cx).active_omarchy_font(), None));

    // 2. WeatherPopover 8-day forecast rendering & day selection
    let tz = vcx.read(|cx| store.read(cx).tz());
    let anchor_local = vcx.read(|cx| store.read(cx).panned_week_start_ms());
    let base_date = jiff::Timestamp::from_millisecond(anchor_local)
        .unwrap()
        .to_zoned(tz.clone())
        .date();
    store.update(vcx, |s, cx| {
        s.week = None;
        s.load_active_view(cx);
    });
    for _ in 0..400 {
        vcx.run_until_parked();
        if vcx.read(|cx| {
            store
                .read(cx)
                .week
                .as_ref()
                .is_some_and(|w| w.days.iter().any(|d| d.start_ms == anchor_local))
        }) {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    store.update(vcx, |s, cx| {
        s.set_test_weather_8day(base_date, now_ms, cx);
    });
    vcx.run_until_parked();

    let wx_btn = (0..7)
        .find_map(|di| vcx.debug_bounds(Box::leak(format!("wx-btn-{di}").into_boxed_str())))
        .expect("weather badge rendered in WeekGrid header");
    vcx.simulate_click(wx_btn.center(), Modifiers::none());
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("weather-popover-card").is_some());
    assert!(vcx.debug_bounds("weather-forecast-list").is_some());
    for i in 0..8 {
        assert!(
            vcx.debug_bounds(Box::leak(format!("weather-forecast-day-{i}").into_boxed_str()))
                .is_some(),
            "missing 8-day forecast row {i}"
        );
    }
    let win = vcx.windows()[0];
    vcx.dispatch_keystroke(win, key("escape"));
    vcx.run_until_parked();

    // 3. Hamburger menu parity: "Keyboard shortcuts" and "Sign in" / "Connect calendar"
    let menu_btn = vcx
        .debug_bounds("header-menu-btn")
        .expect("hamburger menu button rendered");
    vcx.simulate_click(menu_btn.center(), Modifiers::none());
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("hamburger-menu-panel").is_some());
    assert!(vcx.debug_bounds("menu-connect").is_some());
    let shortcuts_btn = vcx
        .debug_bounds("menu-shortcuts")
        .expect("menu-shortcuts rendered inside hamburger menu");
    vcx.simulate_click(shortcuts_btn.center(), Modifiers::none());
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("shortcut-sheet-dialog").is_some());
    vcx.dispatch_keystroke(win, key("escape"));
    vcx.run_until_parked();
    vcx.read(|cx| assert!(!store.read(cx).has_overlays()));

    // Verify disconnected (!connected && !demo) also renders menu-connect in hamburger menu
    store.update(vcx, |s, cx| {
        if let Some(ref mut st) = s.status {
            st.demo = false;
            st.accounts.clear();
        }
        cx.notify();
    });
    vcx.run_until_parked();
    vcx.simulate_click(menu_btn.center(), Modifiers::none());
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("menu-connect").is_some());
    vcx.dispatch_keystroke(win, key("escape"));
    vcx.run_until_parked();

    // 4. Singleton overlay deduplication: triggering twice yields 1 overlay closed by 1 Escape
    store.update(vcx, |s, cx| {
        s.apply_backend_event(&BackendEvent::QuickAddRequested, cx);
        s.apply_backend_event(&BackendEvent::QuickAddRequested, cx);
    });
    vcx.run_until_parked();
    vcx.dispatch_keystroke(win, key("escape"));
    vcx.run_until_parked();
    vcx.read(|cx| assert!(!store.read(cx).has_overlays()));

    app.update(vcx, |a, cx| {
        a.open_search(cx);
        a.open_search(cx);
    });
    vcx.run_until_parked();
    vcx.dispatch_keystroke(win, key("escape"));
    vcx.run_until_parked();
    vcx.read(|cx| assert!(!store.read(cx).has_overlays()));

    teardown_rt(vcx, &rt);
}

#[gpui::test]
fn gate2_menubar_omarchy_font_root_rendering(cx: &mut gpui::TestAppContext) {
    let dark = Palette::named(Appearance::DaylightDark).unwrap();
    let (popup, popup_vcx) =
        cx.add_window_view(|w, cx| MenubarPopup::new(None, dark, None, w, cx));
    popup.update(popup_vcx, |p, cx| {
        p.set_omarchy_font(true, Some("Fira Code".into()), cx);
    });
    popup_vcx.run_until_parked();
    popup_vcx.read(|cx| {
        assert_eq!(popup.read(cx).active_omarchy_font(), Some("Fira Code"));
    });
    assert!(popup_vcx.debug_bounds("menubar-popup-root").is_some());
}

#[gpui::test]
fn trackpad_horizontal_scroll_advances_forward_on_negative_dx(cx: &mut gpui::TestAppContext) {
    let (rt, pool) = setup_rt_and_pool();
    let now_ms = 1_788_775_200_000_i64;
    rt.block_on(seed_demo(&pool, now_ms)).unwrap();
    let (backend, _rx) = BackendHandle::for_test_with_demo(pool, rt.handle().clone(), true);
    let dark = Palette::named(Appearance::DaylightDark).unwrap();
    let store = cx.new(|cx| {
        let mut s = CalendarStore::new(dark, "UTC".into(), Some(backend), now_ms);
        s.bootstrap(cx);
        s
    });

    let (_app, vcx) = cx.add_window_view(|w, cx| OmacalApp::new(store.clone(), None, w, cx));
    for _ in 0..400 {
        vcx.run_until_parked();
        if vcx.read(|cx| store.read(cx).week.is_some())
            && vcx.debug_bounds("week-grid-body").is_some()
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let body_bounds = vcx
        .debug_bounds("week-grid-body")
        .expect("week-grid-body rendered");

    // Swiping two fingers left on a trackpad (GPUI negative delta.x) pushes content left
    // and advances the calendar forward in time (week_pan_days > 0).
    let pan_before = vcx.read(|cx| store.read(cx).week_pan_days);
    vcx.simulate_event(gpui::ScrollEvent {
        position: body_bounds.center(),
        delta: gpui::ScrollDelta::Pixels(point(px(-220.0), px(0.0))),
        modifiers: Modifiers::none(),
        touch_phase: gpui::TouchPhase::Moved,
        source: gpui::ScrollSource::Pointer,
    });
    vcx.run_until_parked();
    let pan_after = vcx.read(|cx| store.read(cx).week_pan_days);
    assert!(
        pan_after > pan_before,
        "expected negative delta.x (swipe left) to advance calendar forward, got pan_before={pan_before} pan_after={pan_after}"
    );

    // Small horizontal nudge (< 0.5 day) followed by TouchPhase::Ended must snap back to same day.
    let pan_mid = vcx.read(|cx| store.read(cx).week_pan_days);
    vcx.simulate_event(gpui::ScrollEvent {
        position: body_bounds.center(),
        delta: gpui::ScrollDelta::Pixels(point(px(-20.0), px(0.0))),
        modifiers: Modifiers::none(),
        touch_phase: gpui::TouchPhase::Moved,
        source: gpui::ScrollSource::Pointer,
    });
    vcx.simulate_event(gpui::ScrollEvent {
        position: body_bounds.center(),
        delta: gpui::ScrollDelta::Pixels(point(px(0.0), px(0.0))),
        modifiers: Modifiers::none(),
        touch_phase: gpui::TouchPhase::Ended,
        source: gpui::ScrollSource::Pointer,
    });
    vcx.run_until_parked();
    assert_eq!(
        vcx.read(|cx| store.read(cx).week_pan_days),
        pan_mid,
        "expected sub-half-day horizontal scroll to snap back without advancing day"
    );

    teardown_rt(vcx, &rt);
}

#[gpui::test]
fn scrolling_inside_settings_modal_does_not_scroll_calendar(cx: &mut gpui::TestAppContext) {
    let (rt, pool) = setup_rt_and_pool();
    let now_ms = 1_788_775_200_000_i64;
    rt.block_on(seed_demo(&pool, now_ms)).unwrap();
    let (backend, _rx) = BackendHandle::for_test_with_demo(pool, rt.handle().clone(), true);
    let dark = Palette::named(Appearance::DaylightDark).unwrap();
    let store = cx.new(|cx| {
        let mut s = CalendarStore::new(dark, "UTC".into(), Some(backend), now_ms);
        s.bootstrap(cx);
        s
    });

    let (app, vcx) = cx.add_window_view(|w, cx| OmacalApp::new(store.clone(), None, w, cx));
    let week_grid = vcx.read(|cx| app.read(cx).week_grid.clone());
    for _ in 0..400 {
        vcx.run_until_parked();
        if vcx.read(|cx| store.read(cx).week.is_some())
            && vcx.debug_bounds("week-grid-body").is_some()
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let body_bounds = vcx
        .debug_bounds("week-grid-body")
        .expect("week-grid-body rendered");

    // Open Settings and scroll vertically over the modal; the calendar behind it must not scroll.
    app.update(vcx, |a, cx| a.open_settings(SettingsTab::General, cx));
    vcx.run_until_parked();
    let scroll_y_before = week_grid.update(vcx, |g, cx| g.bench_scroll_step(0.0, cx).0);
    vcx.simulate_event(gpui::ScrollEvent {
        position: body_bounds.center(),
        delta: gpui::ScrollDelta::Pixels(point(px(0.0), px(-180.0))),
        modifiers: Modifiers::none(),
        touch_phase: gpui::TouchPhase::Moved,
        source: gpui::ScrollSource::Pointer,
    });
    vcx.run_until_parked();
    let scroll_y_after = week_grid.update(vcx, |g, cx| g.bench_scroll_step(0.0, cx).0);
    assert!(
        (scroll_y_after - scroll_y_before).abs() < 0.5,
        "expected calendar scroll_y to stay unchanged while scrolling Settings, before={scroll_y_before} after={scroll_y_after}"
    );

    teardown_rt(vcx, &rt);
}
