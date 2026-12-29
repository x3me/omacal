use std::ops::Range;
use std::sync::Arc;

use gpui::prelude::FluentBuilder;
use gpui::{
    deferred, div, px, App, AppContext, ClipboardItem, Context, Entity, FocusHandle, Focusable,
    FontWeight, Hsla, InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent,
    ParentElement, Pixels, Point, Render, SharedString, StatefulInteractiveElement, Styled,
    Subscription, Window,
};
use jiff::tz::TimeZone;

use crate::backend::events::EventDetail;
use crate::backend::settings::{DateFormat, LocationClick, TimeFormat};
use crate::ui::components::{
    clamped_popover_origin, Button, ButtonSize, ButtonVariant, Select, SelectOption,
    SelectableText,
};
use crate::ui::logic::drag::Size;
use crate::ui::logic::eventform::{
    blank_value_in, duplicated_value, guest_role_suffix, human_organizer_email,
    is_organizer_guest, left_out_by_your_no, occurrence_date, rule_in_words,
    value_from_detail_in, Occurrence,
};
use crate::ui::logic::format::{
    can_hide_event, format_clock_in, offerable_calendar_id, second_clock_in, short_month,
    short_weekday, zoned_at,
};
use crate::ui::logic::keyboardnav::{match_event_shortcut, mod_label, EventShortcutId};
use crate::ui::logic::location::meeting_url;
use crate::ui::logic::sanitize::{description_segments, Segment};
use crate::ui::state::{
    CalendarStore, FormRequest, OverlayLayer, PendingDeleteConfirm, PopoverState, RsvpAnswer,
    RsvpScope,
};
use crate::ui::theme_gpui::{parse_hex_rgba, with_alpha};
use crate::ui::views::open_occurrence;

pub struct EventPopoverView {
    store: Entity<CalendarStore>,
    focus_handle: FocusHandle,
    event_key: (i64, i64),
    title_text: Entity<SelectableText>,
    desc_text: Option<Entity<SelectableText>>,
    copy_select: Option<Entity<Select<i64>>>,

    pending_scope_for: Option<RsvpAnswer>,
    asking_own_no: bool,
    web_link: Option<String>,
    web_link_error: Option<String>,
    refreshing: bool,
    note: Option<(String, bool)>,
    location_menu_pos: Option<Point<Pixels>>,

    _sub: Subscription,
}

impl EventPopoverView {
    pub(crate) fn new(
        store: Entity<CalendarStore>,
        pop: &PopoverState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let t = store.read(cx).tokens.clone();
        let title = pop
            .detail
            .title
            .clone()
            .unwrap_or_else(|| "(no title)".into());
        let title_text = cx.new(|cx| SelectableText::new(title, &t, cx));

        let segments = description_segments(pop.detail.description.as_deref());
        let desc_text = if segments.is_empty() {
            None
        } else {
            let mut full = String::new();
            let mut links: Vec<(Range<usize>, String)> = Vec::new();
            for seg in segments {
                match seg {
                    Segment::Text { value } => full.push_str(&value),
                    Segment::Link { value, href } => {
                        let start = full.len();
                        full.push_str(&value);
                        let end = full.len();
                        links.push((start..end, href));
                    }
                }
            }
            let store_link = store.clone();
            Some(cx.new(|cx| {
                SelectableText::new(full, &t, cx)
                    .with_links(links)
                    .on_link_click(move |url, _w, cx| {
                        store_link.update(cx, |s, _| {
                            s.open_link(url.to_string());
                        });
                    })
            }))
        };

        let copy_select = Self::build_copy_select(&store, pop, cx);

        let focus_handle = cx.focus_handle();
        focus_handle.focus(window, cx);

        let mut me = Self {
            store: store.clone(),
            focus_handle,
            event_key: (pop.detail.id, pop.start_ms),
            title_text,
            desc_text,
            copy_select,
            pending_scope_for: None,
            asking_own_no: false,
            web_link: None,
            web_link_error: None,
            refreshing: false,
            note: None,
            location_menu_pos: None,
            _sub: cx.observe(&store, Self::on_store_changed),
        };
        me.fetch_web_link(pop.detail.id, pop.start_ms, pop.detail.has_web_link, cx);
        me
    }

    pub(crate) fn matches(&self, pop: &PopoverState) -> bool {
        self.event_key == (pop.detail.id, pop.start_ms)
    }

    fn build_copy_select(
        store: &Entity<CalendarStore>,
        pop: &PopoverState,
        cx: &mut Context<Self>,
    ) -> Option<Entity<Select<i64>>> {
        if pop.copies.len() <= 1 {
            return None;
        }
        let s = store.read(cx);
        let t = s.tokens.clone();
        let cals = s.calendars.clone();
        let opts: Vec<SelectOption<i64>> = pop
            .copies
            .iter()
            .map(|c| {
                let label = match cals.iter().find(|cal| cal.id == c.calendar_id) {
                    Some(cal) => format!("{} · {}", cal.summary, cal.account_email),
                    None => format!("Calendar {}", c.calendar_id),
                };
                SelectOption {
                    value: c.id,
                    label: SharedString::from(label),
                }
            })
            .collect();
        let copies = pop.copies.clone();
        let anchor = pop.anchor;
        let store_sw = store.clone();
        Some(cx.new(|cx| {
            Select::new(opts, pop.detail.id, &t, cx)
                .min_width(220.0)
                .on_change(move |picked_id, _w, cx| {
                    if let Some(copy) = copies.iter().find(|c| c.id == *picked_id).cloned() {
                        open_occurrence(
                            &store_sw,
                            copy.id,
                            copy.start_ms,
                            copy.end_ms,
                            anchor,
                            copies.clone(),
                            false,
                            cx,
                        );
                    }
                })
        }))
    }

    fn on_store_changed(&mut self, store: Entity<CalendarStore>, cx: &mut Context<Self>) {
        let t = store.read(cx).tokens.clone();
        self.title_text
            .update(cx, |st, cx| st.set_tokens(t.clone(), cx));
        if let Some(ref d) = self.desc_text {
            d.update(cx, |st, cx| st.set_tokens(t.clone(), cx));
        }
        if let Some(ref sel) = self.copy_select {
            sel.update(cx, |s, cx| s.set_tokens(t, cx));
        }
        cx.notify();
    }

    fn fetch_web_link(
        &mut self,
        id: i64,
        start_ms: i64,
        has_web_link: bool,
        cx: &mut Context<Self>,
    ) {
        if !has_web_link {
            return;
        }
        let Some(backend) = self.store.read(cx).backend.clone() else {
            return;
        };
        let weak = cx.weak_entity();
        cx.spawn(async move |_this, cx| {
            let res = backend
                .run(move |state| async move { crate::backend::event_link::event_link(&state, id, start_ms).await })
                .await;
            let _ = weak.update(cx, |this, cx| {
                match res {
                    Ok(url) => this.web_link = Some(url),
                    Err(e) => this.web_link_error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn current_popover(&self, cx: &App) -> Option<PopoverState> {
        self.store.read(cx).overlays.iter().rev().find_map(|o| match o {
            OverlayLayer::EventPopover(p) => Some(p.clone()),
            _ => None,
        })
    }

    fn close(&self, cx: &mut Context<Self>) {
        self.store.update(cx, |s, cx| {
            s.overlays
                .retain(|o| !matches!(o, OverlayLayer::EventPopover(_)));
            cx.notify();
        });
    }

    fn copy_to_clipboard(&mut self, value: &str, label: &str, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(value.to_string()));
        self.note = Some((format!("Copied {label}"), false));
        cx.notify();
    }

    fn trigger_edit(&self, cx: &mut Context<Self>) {
        let Some(pop) = self.current_popover(cx) else {
            return;
        };
        self.store.update(cx, |s, cx| {
            if !pop.detail.can_edit || s.pending_queue.is_pending(pop.detail.id, pop.start_ms) {
                return;
            }
            let tz = s.tz();
            if let Ok(val) = value_from_detail_in(&pop.detail, pop.start_ms, pop.end_ms, &tz) {
                let initial = val.clone();
                s.overlays
                    .retain(|o| !matches!(o, OverlayLayer::EventPopover(_)));
                s.push_overlay(OverlayLayer::EventForm(FormRequest {
                    value: val,
                    initial,
                    editing: Some(Occurrence {
                        detail: pop.detail,
                        start_ms: pop.start_ms,
                        end_ms: pop.end_ms,
                    }),
                }));
                cx.notify();
            }
        });
    }

    fn trigger_duplicate(&self, cx: &mut Context<Self>) {
        let Some(pop) = self.current_popover(cx) else {
            return;
        };
        self.store.update(cx, |s, cx| {
            let Some(cal_id) = offerable_calendar_id(s.default_calendar_id, &s.calendars) else {
                return;
            };
            let tz = s.tz();
            let Ok(src) = value_from_detail_in(&pop.detail, pop.start_ms, pop.end_ms, &tz) else {
                return;
            };
            let blank = blank_value_in(
                crate::now_ms(),
                Some(cal_id),
                Some(pop.start_ms),
                Some(i64::from(s.default_event_duration_minutes)),
                &tz,
            );
            let val = duplicated_value(&src, &blank);
            let initial = val.clone();
            s.overlays
                .retain(|o| !matches!(o, OverlayLayer::EventPopover(_)));
            s.push_overlay(OverlayLayer::EventForm(FormRequest {
                value: val,
                initial,
                editing: None,
            }));
            cx.notify();
        });
    }

    fn trigger_delete(&self, cx: &mut Context<Self>) {
        let Some(pop) = self.current_popover(cx) else {
            return;
        };
        self.store.update(cx, |s, cx| {
            if !pop.detail.can_edit || s.pending_queue.is_pending(pop.detail.id, pop.start_ms) {
                return;
            }
            s.overlays
                .retain(|o| !matches!(o, OverlayLayer::DeleteConfirm(_)));
            s.push_overlay(OverlayLayer::DeleteConfirm(PendingDeleteConfirm {
                occurrence: Occurrence {
                    detail: pop.detail,
                    start_ms: pop.start_ms,
                    end_ms: pop.end_ms,
                },
                anchor: pop.anchor,
            }));
            cx.notify();
        });
    }

    fn trigger_hide(&self, cx: &mut Context<Self>) {
        let Some(pop) = self.current_popover(cx) else {
            return;
        };
        let hideable = can_hide_event(
            pop.detail.is_organizer,
            pop.detail.attendees.iter().any(|a| a.is_self),
        );
        if !hideable {
            return;
        }
        self.store.update(cx, |s, cx| {
            s.overlays
                .retain(|o| !matches!(o, OverlayLayer::EventPopover(_)));
            s.hide_event(pop.detail.id, cx);
            cx.notify();
        });
    }

    fn trigger_refresh(&mut self, cx: &mut Context<Self>) {
        if self.refreshing {
            return;
        }
        let Some(pop) = self.current_popover(cx) else {
            return;
        };
        let Some(backend) = self.store.read(cx).backend.clone() else {
            return;
        };
        self.refreshing = true;
        self.note = None;
        cx.notify();
        let id = pop.detail.id;
        let weak = cx.weak_entity();
        cx.spawn(async move |_this, cx| {
            let res = backend
                .run(move |state| async move { crate::backend::events::refresh_event(&state, id).await })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.refreshing = false;
                match res {
                    Ok(fresh) => {
                        let fresh = Arc::new(fresh);
                        this.store.update(cx, |s, cx| {
                            if let Some(OverlayLayer::EventPopover(ref mut p)) = s
                                .overlays
                                .iter_mut()
                                .rev()
                                .find(|o| matches!(o, OverlayLayer::EventPopover(_)))
                            {
                                p.detail = fresh;
                            }
                            cx.notify();
                        });
                    }
                    Err(e) => {
                        this.note = Some((e, true));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn ask_rsvp(&mut self, ans: RsvpAnswer, cx: &mut Context<Self>) {
        let Some(pop) = self.current_popover(cx) else {
            return;
        };
        if !pop.detail.can_respond {
            return;
        }
        if ans == RsvpAnswer::Declined && !left_out_by_your_no(&pop.detail).is_empty() {
            self.asking_own_no = true;
            self.pending_scope_for = None;
            cx.notify();
            return;
        }
        self.answer_rsvp(ans, &pop, cx);
    }

    fn answer_rsvp(&mut self, ans: RsvpAnswer, pop: &PopoverState, cx: &mut Context<Self>) {
        if !pop.detail.is_recurring || pop.detail.is_series_exception {
            self.send_rsvp(ans, RsvpScope::This, pop, cx);
        } else {
            self.pending_scope_for = Some(ans);
            cx.notify();
        }
    }

    fn send_rsvp(
        &mut self,
        ans: RsvpAnswer,
        scope: RsvpScope,
        pop: &PopoverState,
        cx: &mut Context<Self>,
    ) {
        self.pending_scope_for = None;
        self.asking_own_no = false;
        self.note = None;
        let title = pop
            .detail
            .title
            .clone()
            .unwrap_or_else(|| "(no title)".into());
        self.store.update(cx, |s, cx| {
            s.respond_to_event(pop.detail.id, ans, scope, pop.start_ms, title, cx);
        });
        cx.notify();
    }

    fn copy_event_occurrence(&mut self, pop: &PopoverState, when_line: &str, cx: &mut Context<Self>) {
        let tz = self.store.read(cx).tz();
        if let Ok(val) = value_from_detail_in(&pop.detail, pop.start_ms, pop.end_ms, &tz) {
            let line = [
                pop.detail.title.as_deref().unwrap_or("(no title)"),
                when_line,
                pop.detail.location.as_deref().unwrap_or(""),
            ]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
            cx.write_to_clipboard(ClipboardItem::new_string(line));
            let paste_hint = format!("Event copied, {}+V to paste", mod_label());
            self.store.update(cx, |s, cx| {
                s.copied_event = Some(val);
                s.overlays
                    .retain(|o| !matches!(o, OverlayLayer::EventPopover(_)));
                s.push_toast(paste_hint, None);
                cx.notify();
            });
        }
    }

    fn format_when_line(
        detail: &EventDetail,
        occ_start_ms: i64,
        occ_end_ms: i64,
        time_fmt: TimeFormat,
        date_fmt: DateFormat,
        tz: &TimeZone,
    ) -> String {
        let day_of_date = |ymd: &str, with_year: bool| -> String {
            let Ok(d) = ymd.parse::<jiff::civil::Date>() else {
                return ymd.to_string();
            };
            if date_fmt != DateFormat::Locale {
                return date_fmt.display(d);
            }
            if with_year {
                format!(
                    "{}, {} {}, {}",
                    short_weekday(d.weekday()),
                    short_month(d.month()),
                    d.day(),
                    d.year()
                )
            } else {
                format!(
                    "{}, {} {}",
                    short_weekday(d.weekday()),
                    short_month(d.month()),
                    d.day()
                )
            }
        };

        if detail.is_all_day {
            let first = occurrence_date(detail.start_date.as_deref(), detail.start_ms, occ_start_ms)
                .unwrap_or_else(|_| zoned_at(occ_start_ms, tz).date().to_string());
            let last = occurrence_date(
                detail.end_date.as_deref().or(detail.start_date.as_deref()),
                detail.start_ms,
                occ_start_ms,
            )
            .unwrap_or_else(|_| first.clone());
            if let (Ok(d1), Ok(d2)) = (
                first.parse::<jiff::civil::Date>(),
                last.parse::<jiff::civil::Date>(),
            ) {
                let n = d2
                    .since((jiff::Unit::Day, d1))
                    .map(|s| s.get_days() + 1)
                    .unwrap_or(1);
                if n <= 1 {
                    return day_of_date(&first, false);
                }
                let cross_year = d1.year() != d2.year();
                return format!(
                    "{} – {} · {n} days",
                    day_of_date(&first, cross_year),
                    day_of_date(&last, cross_year)
                );
            }
        }

        let z_s = zoned_at(occ_start_ms, tz);
        let z_e_last = zoned_at(occ_end_ms - 1, tz);
        let day_fmt = |z: &jiff::Zoned, with_year: bool| -> String {
            let d = z.date();
            if date_fmt != DateFormat::Locale {
                return date_fmt.display(d);
            }
            if with_year {
                format!(
                    "{}, {} {}, {}",
                    short_weekday(d.weekday()),
                    short_month(d.month()),
                    d.day(),
                    d.year()
                )
            } else {
                format!(
                    "{}, {} {}",
                    short_weekday(d.weekday()),
                    short_month(d.month()),
                    d.day()
                )
            }
        };

        let s_clock = format_clock_in(occ_start_ms, time_fmt, tz);
        let e_clock = format_clock_in(occ_end_ms, time_fmt, tz);
        if occ_end_ms > occ_start_ms && z_s.date() != z_e_last.date() {
            let cross_year = z_s.year() != z_e_last.year();
            let z_e = zoned_at(occ_end_ms, tz);
            format!(
                "{} {s_clock} – {} {e_clock}",
                day_fmt(&z_s, cross_year),
                day_fmt(&z_e, cross_year)
            )
        } else {
            format!("{} · {s_clock}–{e_clock}", day_fmt(&z_s, false))
        }
    }
}

impl Focusable for EventPopoverView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for EventPopoverView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(pop) = self.current_popover(cx) else {
            return div().into_any_element();
        };

        let (
            t,
            calendars,
            time_fmt,
            date_fmt,
            tz,
            second_tz,
            loc_click,
            locked,
            queued_resp,
            resp_pending,
            resp_fail,
            can_duplicate,
        ) = {
            let s = self.store.read(cx);
            let tz = s.tz();
            let locked = s.pending_queue.is_pending(pop.detail.id, pop.start_ms);
            let queued_resp = s
                .pending_responses
                .pending_response(pop.detail.id, pop.start_ms);
            let resp_pending = s.pending_responses.is_pending(pop.detail.id, None);
            let resp_fail = s
                .pending_responses
                .failure_for(pop.detail.id, Some(pop.start_ms))
                .cloned();
            let can_dup = offerable_calendar_id(s.default_calendar_id, &s.calendars).is_some();
            (
                s.tokens.clone(),
                s.calendars.clone(),
                s.time_format,
                s.date_format,
                tz,
                s.second_timezone.clone(),
                s.location_click,
                locked,
                queued_resp,
                resp_pending,
                resp_fail,
                can_dup,
            )
        };

        let detail = pop.detail.clone();
        let when_line =
            Self::format_when_line(&detail, pop.start_ms, pop.end_ms, time_fmt, date_fmt, &tz);
        let second_clock = if detail.is_all_day {
            None
        } else {
            second_clock_in(
                pop.start_ms,
                pop.end_ms,
                second_tz.as_deref(),
                time_fmt,
                &tz,
            )
        };

        let cadence = if !detail.is_recurring {
            None
        } else {
            let word = match detail.repeat.as_str() {
                "daily" => Some("daily"),
                "weekdays" => Some("every weekday (Mon–Fri)"),
                "weekly" => Some("weekly"),
                "monthly" => Some("monthly"),
                "yearly" => Some("yearly"),
                _ => None,
            };
            if let (Some(w), true) = (word, detail.repeat_interval <= 1) {
                Some(format!("Repeats {w}"))
            } else if detail.recurrence.is_some() {
                let s = rule_in_words(detail.recurrence.as_deref(), date_fmt);
                Some(if s.is_empty() {
                    "Repeats on a custom schedule".to_string()
                } else {
                    s
                })
            } else {
                Some("Part of a repeating series".to_string())
            }
        };

        let join_url = detail
            .conference_uri
            .clone()
            .or_else(|| meeting_url(detail.location.as_deref()))
            .or_else(|| meeting_url(detail.description.as_deref()));

        let location_shown = detail.location.as_deref().map(str::trim).and_then(|loc| {
            if loc.is_empty() {
                return None;
            }
            let lower = loc.to_ascii_lowercase();
            if (lower.starts_with("http://") || lower.starts_with("https://"))
                && detail
                    .description
                    .as_deref()
                    .is_some_and(|d| d.contains(loc))
            {
                return None;
            }
            if join_url.as_deref() == Some(loc) {
                return None;
            }
            Some(loc.to_string())
        });

        let event_cal = calendars
            .iter()
            .find(|c| c.id == detail.calendar_id)
            .cloned();
        let hideable = can_hide_event(
            detail.is_organizer,
            detail.attendees.iter().any(|a| a.is_self),
        );

        let organizer_email = human_organizer_email(detail.organizer_email.as_deref());
        let extra_organizer = organizer_email.filter(|org| {
            !detail
                .attendees
                .iter()
                .any(|a| is_organizer_guest(&a.email, Some(org)))
                && !(detail.is_organizer && detail.attendees.is_empty())
        });
        let others_count = detail.attendees.iter().filter(|a| !a.is_self).count();
        let declined_count = detail
            .attendees
            .iter()
            .filter(|a| !a.is_self && a.response_status == "declined")
            .count();
        let declined_tally = (declined_count > 0).then(|| {
            if declined_count == others_count {
                if others_count == 1 {
                    "The other guest declined".to_string()
                } else {
                    "Every guest declined".to_string()
                }
            } else {
                format!("{declined_count} of {others_count} guests declined")
            }
        });

        let shown_rsvp = queued_resp
            .map(|r| r.as_str().to_string())
            .or_else(|| detail.self_response.clone());

        let left_out = left_out_by_your_no(&detail);
        let left_out_words = if left_out.len() == 1 {
            format!(
                "{} isn’t told and still has it on their calendar.",
                left_out[0]
                    .display_name
                    .as_deref()
                    .unwrap_or(&left_out[0].email)
            )
        } else {
            format!(
                "your {} guests aren’t told and still have it on their calendars.",
                left_out.len()
            )
        };

        let origin = clamped_popover_origin(
            pop.anchor,
            Size {
                width: 340.0,
                height: 420.0,
            },
            window,
            8.0,
        );

        let when_copy = when_line.clone();
        let when_copy_kbd = when_line.clone();
        let join_url_kbd = join_url.clone();
        let detail_id = detail.id;
        let has_web_link = detail.has_web_link;
        let pop_for_copy = pop.clone();
        let pop_for_scope = pop.clone();

        let location_opens_map = location_shown
            .as_deref()
            .is_some_and(|l| !l.contains("://") && loc_click != LocationClick::Copy);
        let location_is_place = location_shown.as_deref().is_some_and(|l| !l.contains("://"));

        let card = div()
            .id("event-popover-card")
            .debug_selector(|| "event-popover-card".into())
            .track_focus(&self.focus_handle)
            .w(px(336.0))
            .max_h(px(520.0))
            .overflow_y_scroll()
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
            .on_key_down(cx.listener(move |this, ev: &KeyDownEvent, _w, cx| {
                let m = &ev.keystroke.modifiers;
                let key_str = ev.keystroke.key_char.as_deref().unwrap_or(&ev.keystroke.key);
                if m.secondary(cx) && !m.alt && !m.shift && key_str.eq_ignore_ascii_case("c") {
                    this.copy_event_occurrence(&pop_for_copy, &when_copy_kbd, cx);
                    cx.stop_propagation();
                    return;
                }
                if m.secondary(cx) || m.control || m.alt || m.shift {
                    return;
                }
                if this.location_menu_pos.is_some() {
                    if ev.keystroke.key == "escape" {
                        this.location_menu_pos = None;
                        cx.notify();
                        cx.stop_propagation();
                    }
                    return;
                }
                let code_guess = super::keystroke_code_guess(&ev.keystroke.key);
                let hit = match_event_shortcut(key_str, &code_guess)
                    .or_else(|| match_event_shortcut(&ev.keystroke.key, &code_guess));
                let Some(shortcut) = hit else { return };
                match shortcut.id {
                    EventShortcutId::Edit => {
                        this.trigger_edit(cx);
                        cx.stop_propagation();
                    }
                    EventShortcutId::Delete => {
                        this.trigger_delete(cx);
                        cx.stop_propagation();
                    }
                    EventShortcutId::Hide => {
                        this.trigger_hide(cx);
                        cx.stop_propagation();
                    }
                    EventShortcutId::Yes => {
                        this.ask_rsvp(RsvpAnswer::Accepted, cx);
                        cx.stop_propagation();
                    }
                    EventShortcutId::Maybe => {
                        this.ask_rsvp(RsvpAnswer::Tentative, cx);
                        cx.stop_propagation();
                    }
                    EventShortcutId::No => {
                        this.ask_rsvp(RsvpAnswer::Declined, cx);
                        cx.stop_propagation();
                    }
                    EventShortcutId::Join => {
                        if join_url_kbd.is_some() {
                            this.store.update(cx, |s, cx| s.open_conference(detail_id, cx));
                            cx.stop_propagation();
                        }
                    }
                    EventShortcutId::Link => {
                        if has_web_link {
                            if let Some(ref url) = this.web_link.clone() {
                                this.copy_to_clipboard(url, "event link", cx);
                            } else if let Some(ref err) = this.web_link_error {
                                this.note = Some((err.clone(), true));
                                cx.notify();
                            }
                            cx.stop_propagation();
                        }
                    }
                }
            }))
            // Title row + calendar badge
            .child(
                div()
                    .flex()
                    .items_start()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(t.scale.px(14.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(self.title_text.clone()),
                    )
                    .when_some(
                        event_cal.filter(|_| self.copy_select.is_none()),
                        |el, cal| {
                            let dot_col = parse_hex_rgba(
                                cal.color_hex.as_deref().unwrap_or(""),
                                t.accent,
                            );
                            let cal_name = cal.summary.clone();
                            el.child(
                                div()
                                    .id("popover-cal-badge")
                                    .w(px(24.0))
                                    .h(px(24.0))
                                    .rounded(px(6.0))
                                    .bg(Hsla::from(with_alpha(t.text, 0.05)))
                                    .border_1()
                                    .border_color(Hsla::from(t.hairline))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.copy_to_clipboard(&cal_name, "calendar name", cx);
                                    }))
                                    .child(
                                        div()
                                            .w(px(11.0))
                                            .h(px(11.0))
                                            .rounded(px(999.0))
                                            .bg(Hsla::from(dot_col)),
                                    ),
                            )
                        },
                    ),
            )
            // Date / time + second zone
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .id("popover-when")
                            .cursor_pointer()
                            .text_size(px(11.5))
                            .text_color(Hsla::from(t.muted))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.copy_to_clipboard(&when_copy, "date and time", cx);
                            }))
                            .child(SharedString::from(when_line)),
                    )
                    .when_some(second_clock, |el, sc| {
                        el.child(
                            div()
                                .id("popover-second-zone")
                                .debug_selector(|| "popover-second-zone".into())
                                .text_size(px(11.0))
                                .text_color(Hsla::from(t.muted))
                                .child(SharedString::from(format!(
                                    "{}–{} {}",
                                    sc.start, sc.end, sc.label
                                ))),
                        )
                    }),
            )
            // Recurrence summary
            .when_some(cadence, |el, cad| {
                let cad_c = cad.clone();
                el.child(
                    div()
                        .id("popover-cadence")
                        .cursor_pointer()
                        .text_size(px(11.0))
                        .text_color(Hsla::from(t.muted))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.copy_to_clipboard(&cad_c, "repeat schedule", cx);
                        }))
                        .child(SharedString::from(cad)),
                )
            })
            // Notes / sanitized HTML description
            .when_some(self.desc_text.clone(), |el, desc_ent| {
                let raw_desc = detail.description.clone().unwrap_or_default();
                el.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(3.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .text_size(px(9.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(Hsla::from(t.muted))
                                        .child("NOTES"),
                                )
                                .child(
                                    Button::new("popover-copy-notes", &t)
                                        .label("Copy")
                                        .size(ButtonSize::Xs)
                                        .variant(ButtonVariant::Ghost)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.copy_to_clipboard(&raw_desc, "description", cx);
                                        })),
                                ),
                        )
                        .child(desc_ent),
                )
            })
            // Location (click + right-click menu)
            .when_some(location_shown, |el, loc| {
                let loc_click_val = loc.clone();
                el.child(
                    div()
                        .id("popover-location")
                        .cursor_pointer()
                        .text_size(px(11.5))
                        .text_color(Hsla::from(if location_opens_map {
                            t.accent
                        } else {
                            t.muted
                        }))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if location_opens_map {
                                this.store
                                    .update(cx, |s, cx| s.open_location(detail_id, cx));
                            } else {
                                this.copy_to_clipboard(&loc_click_val, "location", cx);
                            }
                        }))
                        .when(location_is_place, |el| {
                            el.on_mouse_down(
                                MouseButton::Right,
                                cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                                    this.location_menu_pos = Some(ev.position);
                                    cx.notify();
                                    cx.stop_propagation();
                                }),
                            )
                        })
                        .child(SharedString::from(loc)),
                )
            })
            // Join video call + Copy link
            .when_some(join_url, |el, jurl| {
                el.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            Button::new("popover-join-btn", &t)
                                .label("Join video call")
                                .size(ButtonSize::Xs)
                                .variant(ButtonVariant::Primary)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.store
                                        .update(cx, |s, cx| s.open_conference(detail_id, cx));
                                })),
                        )
                        .child(
                            Button::new("popover-copy-join", &t)
                                .label("Copy link")
                                .size(ButtonSize::Xs)
                                .variant(ButtonVariant::Outline)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.copy_to_clipboard(&jurl, "meeting link", cx);
                                })),
                        ),
                )
            })
            // Attendees list
            .when(
                !detail.attendees.is_empty() || extra_organizer.is_some(),
                |el| {
                    el.when_some(declined_tally, |el, tally| {
                        el.child(
                            div()
                                .text_size(px(11.0))
                                .font_weight(if declined_count == others_count {
                                    FontWeight::SEMIBOLD
                                } else {
                                    FontWeight::NORMAL
                                })
                                .text_color(Hsla::from(if declined_count == others_count {
                                    t.text
                                } else {
                                    t.muted
                                }))
                                .child(SharedString::from(tally)),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(3.0))
                            .when_some(extra_organizer, |el, org| {
                                let org_owned = org.to_string();
                                el.child(
                                    div()
                                        .id("popover-extra-org")
                                        .cursor_pointer()
                                        .text_size(px(11.0))
                                        .text_color(Hsla::from(t.muted))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.copy_to_clipboard(
                                                &org_owned,
                                                "organizer email",
                                                cx,
                                            );
                                        }))
                                        .child(SharedString::from(format!("{org} (organizer)"))),
                                )
                            })
                            .children(detail.attendees.iter().enumerate().map(|(ai, att)| {
                                let mark = match att.response_status.as_str() {
                                    "accepted" => "✓",
                                    "declined" => "✕",
                                    "tentative" => "?",
                                    _ => "",
                                };
                                let is_accepted = att.response_status == "accepted";
                                let is_declined = att.response_status == "declined";
                                let suffix = guest_role_suffix(
                                    att.is_self,
                                    is_organizer_guest(&att.email, organizer_email),
                                );
                                let opt_tag = if att.optional { " · optional" } else { "" };
                                let label = format!(
                                    "{}{}{}",
                                    att.display_name.as_deref().unwrap_or(&att.email),
                                    suffix,
                                    opt_tag
                                );
                                let email_copy = att.email.clone();
                                div()
                                    .id(("popover-guest", ai))
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.copy_to_clipboard(&email_copy, "guest email", cx);
                                    }))
                                    .child(
                                        div()
                                            .flex_none()
                                            .w(px(13.0))
                                            .h(px(13.0))
                                            .rounded(px(999.0))
                                            .border_1()
                                            .border_color(Hsla::from(if is_accepted {
                                                t.text
                                            } else {
                                                t.muted
                                            }))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_size(px(8.0))
                                            .text_color(Hsla::from(if is_accepted {
                                                t.text
                                            } else {
                                                t.muted
                                            }))
                                            .child(mark),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(px(11.0))
                                            .text_color(Hsla::from(if is_accepted {
                                                t.text
                                            } else {
                                                t.muted
                                            }))
                                            .when(is_declined, |el| el.line_through())
                                            .child(SharedString::from(label)),
                                    )
                            })),
                    )
                },
            )
            // RSVP controls
            .when(detail.can_respond, |el| {
                let locked_rsvp =
                    resp_pending || self.pending_scope_for.is_some() || self.asking_own_no;
                let pop_own = pop.clone();
                el.when(self.asking_own_no, |el| {
                    el.child(
                        div()
                            .p(px(8.0))
                            .rounded(px(6.0))
                            .bg(Hsla::from(with_alpha(t.text, 0.05)))
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(Hsla::from(t.text))
                                    .child(SharedString::from(format!(
                                        "You organise this. A No only changes your answer: {left_out_words}"
                                    ))),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .gap(px(6.0))
                                    .when(detail.can_edit && !locked, |el| {
                                        el.child(
                                            Button::new("own-no-cancel-mtg", &t)
                                                .label("Cancel the meeting")
                                                .size(ButtonSize::Xs)
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.asking_own_no = false;
                                                    this.trigger_delete(cx);
                                                })),
                                        )
                                    })
                                    .child(
                                        Button::new("own-no-mark-out", &t)
                                            .label("Just mark me out")
                                            .size(ButtonSize::Xs)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.asking_own_no = false;
                                                this.answer_rsvp(
                                                    RsvpAnswer::Declined,
                                                    &pop_own,
                                                    cx,
                                                );
                                            })),
                                    )
                                    .child(
                                        Button::new("own-no-back", &t)
                                            .label("✕")
                                            .size(ButtonSize::Xs)
                                            .variant(ButtonVariant::Ghost)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.asking_own_no = false;
                                                cx.notify();
                                            })),
                                    ),
                            ),
                    )
                })
                .when_some(self.pending_scope_for, |el, ans| {
                    let word = match ans {
                        RsvpAnswer::Accepted => "accepted",
                        RsvpAnswer::Tentative => "maybe",
                        RsvpAnswer::Declined => "declined",
                    };
                    let p1 = pop_for_scope.clone();
                    let p2 = pop_for_scope.clone();
                    el.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .text_size(px(11.0))
                            .text_color(Hsla::from(t.muted))
                            .child(SharedString::from(format!("{word} —")))
                            .child(
                                Button::new("rsvp-scope-this", &t)
                                    .label("This one")
                                    .size(ButtonSize::Xs)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.send_rsvp(ans, RsvpScope::This, &p1, cx);
                                    })),
                            )
                            .child(
                                Button::new("rsvp-scope-all", &t)
                                    .label("All of them")
                                    .size(ButtonSize::Xs)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.send_rsvp(ans, RsvpScope::All, &p2, cx);
                                    })),
                            )
                            .child(
                                Button::new("rsvp-scope-cancel", &t)
                                    .label("✕")
                                    .size(ButtonSize::Xs)
                                    .variant(ButtonVariant::Ghost)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.pending_scope_for = None;
                                        cx.notify();
                                    })),
                            ),
                    )
                })
                .child(
                    div()
                        .flex()
                        .gap(px(6.0))
                        .child(
                            div().flex_1().child(
                                Button::new("rsvp-yes", &t)
                                    .label("Yes")
                                    .full_width(true)
                                    .active(shown_rsvp.as_deref() == Some("accepted"))
                                    .disabled(locked_rsvp)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.ask_rsvp(RsvpAnswer::Accepted, cx);
                                    })),
                            ),
                        )
                        .child(
                            div().flex_1().child(
                                Button::new("rsvp-maybe", &t)
                                    .label("Maybe")
                                    .full_width(true)
                                    .active(shown_rsvp.as_deref() == Some("tentative"))
                                    .disabled(locked_rsvp)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.ask_rsvp(RsvpAnswer::Tentative, cx);
                                    })),
                            ),
                        )
                        .child(
                            div().flex_1().child(
                                Button::new("rsvp-no", &t)
                                    .label("No")
                                    .full_width(true)
                                    .active(shown_rsvp.as_deref() == Some("declined"))
                                    .disabled(locked_rsvp)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.ask_rsvp(RsvpAnswer::Declined, cx);
                                    })),
                            ),
                        ),
                )
            })
            // Combined copy switcher
            .when_some(self.copy_select.clone(), |el, sel| {
                el.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .pt(px(4.0))
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(Hsla::from(t.muted))
                                .child("Calendar copy"),
                        )
                        .child(sel)
                        .child(
                            div()
                                .text_size(px(10.5))
                                .text_color(Hsla::from(t.muted))
                                .child("Changes apply only to this calendar’s copy."),
                        ),
                )
            })
            // Action bar
            .child(
                div()
                    .pt(px(8.0))
                    .mt(px(2.0))
                    .border_t_1()
                    .border_color(Hsla::from(t.hairline))
                    .flex()
                    .flex_wrap()
                    .gap(px(6.0))
                    .when(detail.can_edit && !locked, |el| {
                        el.child(
                            Button::new("popover-edit-btn", &t)
                                .label("Edit")
                                .size(ButtonSize::Xs)
                                .variant(ButtonVariant::Outline)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.trigger_edit(cx);
                                })),
                        )
                    })
                    .when(can_duplicate, |el| {
                        el.child(
                            Button::new("popover-dup-btn", &t)
                                .label("Duplicate")
                                .size(ButtonSize::Xs)
                                .variant(ButtonVariant::Outline)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.trigger_duplicate(cx);
                                })),
                        )
                    })
                    .child(
                        Button::new("popover-export-btn", &t)
                            .label("Export")
                            .size(ButtonSize::Xs)
                            .variant(ButtonVariant::Outline)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let s_ms = pop.start_ms;
                                let e_ms = pop.end_ms;
                                this.store.update(cx, |s, cx| {
                                    s.export_event(detail_id, s_ms, e_ms, cx);
                                });
                            })),
                    )
                    .when(detail.has_web_link, |el| {
                        el.child(
                            Button::new("popover-copy-link", &t)
                                .label("Copy link")
                                .size(ButtonSize::Xs)
                                .variant(ButtonVariant::Outline)
                                .disabled(self.web_link.is_none() && self.web_link_error.is_none())
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Some(url) = this.web_link.clone() {
                                        this.copy_to_clipboard(&url, "event link", cx);
                                    } else if let Some(err) = this.web_link_error.clone() {
                                        this.note = Some((err, true));
                                        cx.notify();
                                    }
                                })),
                        )
                        .child(
                            Button::new("popover-open-google", &t)
                                .label("Open in Google")
                                .size(ButtonSize::Xs)
                                .variant(ButtonVariant::Outline)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let s_ms = pop.start_ms;
                                    this.store.update(cx, |s, cx| {
                                        s.open_event_link(detail_id, s_ms, cx);
                                    });
                                })),
                        )
                    })
                    .child(
                        Button::new("popover-refresh-btn", &t)
                            .label(if self.refreshing { "Refreshing…" } else { "Refresh" })
                            .size(ButtonSize::Xs)
                            .variant(ButtonVariant::Outline)
                            .disabled(self.refreshing)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.trigger_refresh(cx);
                            })),
                    )
                    .when(detail.can_edit && !locked, |el| {
                        el.child(
                            Button::new("popover-delete-btn", &t)
                                .label("Delete")
                                .size(ButtonSize::Xs)
                                .variant(ButtonVariant::Outline)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.trigger_delete(cx);
                                })),
                        )
                    })
                    .when(hideable, |el| {
                        el.child(
                            Button::new("popover-hide-btn", &t)
                                .label("Hide")
                                .size(ButtonSize::Xs)
                                .variant(ButtonVariant::Outline)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.trigger_hide(cx);
                                })),
                        )
                    }),
            )
            // Inline response failure or local note
            .when_some(resp_fail, |el, fail| {
                let fkey = fail.key.clone();
                el.child(
                    div()
                        .p(px(6.0))
                        .rounded(px(5.0))
                        .bg(Hsla::from(with_alpha(t.error, 0.1)))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(6.0))
                        .child(
                            div()
                                .flex_1()
                                .text_size(px(10.5))
                                .text_color(Hsla::from(t.error))
                                .child(SharedString::from(fail.message)),
                        )
                        .child(
                            Button::new("popover-dismiss-rsvp-err", &t)
                                .label("×")
                                .size(ButtonSize::Xs)
                                .variant(ButtonVariant::Ghost)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.store.update(cx, |s, cx| {
                                        s.pending_responses.dismiss_failure(&fkey);
                                        cx.notify();
                                    });
                                })),
                        ),
                )
            })
            .when_some(self.note.clone(), |el, (msg, is_err)| {
                el.child(
                    div()
                        .p(px(6.0))
                        .rounded(px(5.0))
                        .bg(Hsla::from(if is_err {
                            with_alpha(t.error, 0.1)
                        } else {
                            with_alpha(t.text, 0.06)
                        }))
                        .text_size(px(10.5))
                        .text_color(Hsla::from(if is_err { t.error } else { t.muted }))
                        .child(SharedString::from(msg)),
                )
            });

        let loc_menu = self.location_menu_pos.map(|pos| {
            let loc_str = detail.location.clone().unwrap_or_default();
            deferred(
                div()
                    .id("popover-loc-menu")
                    .absolute()
                    .left(pos.x)
                    .top(pos.y)
                    .min_w(px(150.0))
                    .p(px(4.0))
                    .rounded(px(8.0))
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
                            0.35,
                        )),
                        offset: gpui::point(px(0.0), px(8.0)),
                        blur_radius: px(24.0),
                        spread_radius: px(0.0),
                        inset: false,
                    }])
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        Button::new("loc-menu-map", &t)
                            .label("Open on a map")
                            .size(ButtonSize::Xs)
                            .variant(ButtonVariant::Ghost)
                            .full_width(true)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.location_menu_pos = None;
                                this.store
                                    .update(cx, |s, cx| s.open_location(detail_id, cx));
                            })),
                    )
                    .child(
                        Button::new("loc-menu-copy", &t)
                            .label("Copy location")
                            .size(ButtonSize::Xs)
                            .variant(ButtonVariant::Ghost)
                            .full_width(true)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.location_menu_pos = None;
                                this.copy_to_clipboard(&loc_str, "location", cx);
                            })),
                    ),
            )
            .with_priority(15)
        });

        div()
            .id("event-popover-root")
            .absolute()
            .inset_0()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.location_menu_pos.is_some() {
                        this.location_menu_pos = None;
                        cx.notify();
                    } else {
                        this.close(cx);
                    }
                    cx.stop_propagation();
                }),
            )
            .child(
                div()
                    .absolute()
                    .left(origin.x)
                    .top(origin.y)
                    .child(card),
            )
            .when_some(loc_menu, |el, m| el.child(m))
            .into_any_element()
    }
}
