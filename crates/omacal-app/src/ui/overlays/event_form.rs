use std::collections::HashSet;
use std::time::Duration;

use gpui::prelude::FluentBuilder;
use gpui::{
    div, px, App, AppContext, Context, Entity, FocusHandle, Focusable, Hsla,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, ParentElement, Render,
    SharedString, StatefulInteractiveElement, Styled, Subscription, Window,
};
use omacal_store::CalendarRow;

use crate::backend::events::KnownGuestRow;
use crate::backend::geocode::PlaceHit;
use crate::ui::components::{
    duration_note, Button, ButtonSize, ButtonVariant, Checkbox, DateField, DstTimeStatus, Radio,
    Select, SelectOption, TextArea, TextInput, TimeField,
};
use crate::ui::logic::eventform::{
    add_guest, edit_reach, end_after_start_in, guest_role_suffix, is_address, is_calendar_address,
    is_organizer_guest, mailable_guests, normalized_weekly_days, only_show_as_changed_in,
    preview_span_in, removable_guest, remove_guest, renamed_guest, repeat_end_problem,
    repeat_interval_problem, repeat_interval_unit, rule_in_words, shifted_end_date,
    takes_interval, time_problem_in, to_event_input_in, toggled_all_day, toggled_guest_optional,
    toggled_weekly_day, video_call_problem, weekday_code_for_date, EventFormResult,
    EventFormValue, FormShowAs, FormVisibility, RepeatEnd, Scope, SendUpdates, VideoCall,
    VideoProvider, VideoSource, WeekdayCode, CUSTOM_REPEAT, REPEAT_OPTIONS,
};
use crate::ui::logic::format::{
    offerable_calendar_id, reminder_amount_of, reminder_max, reminder_unit_of,
    writable_calendars, zone_abbrev, zone_clock, ReminderUnit,
};
use crate::ui::logic::location::contains_http_url;
use crate::ui::state::{CalendarStore, FormRequest, OverlayLayer, PendingSaveConfirm};
use crate::ui::theme_gpui::{parse_hex_rgba, with_alpha};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InvalidField {
    Start,
    End,
    Guest,
    Video,
    RepeatInterval,
    RepeatEnd,
}

pub struct EventFormView {
    store: Entity<CalendarStore>,
    focus_handle: FocusHandle,
    value: EventFormValue,
    initial: EventFormValue,
    scope: Scope,
    zoom_draft: String,

    title_input: Entity<TextInput>,
    calendar_select: Entity<Select<i64>>,
    start_date_field: Entity<DateField>,
    end_date_field: Entity<DateField>,
    start_time_field: Entity<TimeField>,
    end_time_field: Entity<TimeField>,
    location_input: Entity<TextInput>,
    video_select: Entity<Select<String>>,
    zoom_input: Entity<TextInput>,
    show_as_select: Entity<Select<String>>,
    visibility_select: Entity<Select<String>>,
    description_area: Entity<TextArea>,
    repeat_select: Entity<Select<String>>,
    repeat_interval_input: Entity<TextInput>,
    repeat_end_select: Entity<Select<String>>,
    repeat_end_date_field: Entity<DateField>,
    repeat_end_count_input: Entity<TextInput>,
    guest_input: Entity<TextInput>,

    reminder_inputs: Vec<(Entity<TextInput>, Entity<Select<String>>)>,
    caldav_name_inputs: Vec<(String, Entity<TextInput>)>,

    place_hits: Vec<PlaceHit>,
    place_hi: Option<usize>,
    place_dismissed: bool,
    place_gen: u64,

    guest_hi: Option<usize>,
    guest_dismissed: bool,

    error: Option<String>,
    invalid_field: Option<InvalidField>,
    synced_span_sig: (String, String, String, String),

    _sub: Subscription,
}

impl EventFormView {
    pub(crate) fn new(
        store: Entity<CalendarStore>,
        req: &FormRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (t, calendars, week_start, time_fmt, tz) = {
            let s = store.read(cx);
            (
                s.tokens.clone(),
                s.calendars.clone(),
                s.week_start,
                s.time_format,
                s.tz(),
            )
        };

        let mut value = req.value.clone();
        value.calendar_id = offerable_calendar_id(value.calendar_id, &calendars);
        let initial = req.initial.clone();
        let zoom_draft = match &value.video_call {
            Some(vc) if vc.provider == VideoProvider::Zoom => vc.uri.clone().unwrap_or_default(),
            _ => String::new(),
        };

        let title_input = cx.new(|cx| TextInput::new(value.title.clone(), "Add a title", &t, cx));

        let movable = Self::movable_calendars(&calendars, &initial);
        let cal_opts: Vec<SelectOption<i64>> = movable
            .iter()
            .map(|c| SelectOption {
                value: c.id,
                label: SharedString::from(format!("{} · {}", c.summary, c.account_email)),
            })
            .collect();
        let picked_cal = value
            .calendar_id
            .or_else(|| cal_opts.first().map(|o| o.value))
            .unwrap_or(0);
        let calendar_select =
            cx.new(|cx| Select::new(cal_opts, picked_cal, &t, cx).min_width(180.0));

        let start_date_field =
            cx.new(|cx| DateField::new(value.date.clone(), week_start, tz.clone(), &t, cx));
        let end_date_field =
            cx.new(|cx| DateField::new(value.end_date.clone(), week_start, tz.clone(), &t, cx));

        let start_time_field = cx.new(|cx| {
            let mut tf = TimeField::new(value.start.clone(), "09:00", time_fmt, tz.clone(), &t, cx)
                .required(true);
            tf.set_date_context(Some(value.date.clone()), false, cx);
            tf
        });
        let end_time_field = cx.new(|cx| {
            let s_val = value.start.clone();
            let same_day = value.end_date == value.date;
            let mut tf = TimeField::new(value.end.clone(), "10:00", time_fmt, tz.clone(), &t, cx)
                .required(true)
                .note(move |slot| {
                    if same_day {
                        duration_note(&s_val, slot)
                    } else {
                        None
                    }
                });
            tf.set_date_context(Some(value.end_date.clone()), false, cx);
            tf
        });

        let location_input =
            cx.new(|cx| TextInput::new(value.location.clone(), "Add a location", &t, cx));

        let provider_str = calendars
            .iter()
            .find(|c| Some(c.id) == value.calendar_id)
            .map(|c| c.provider.as_str())
            .unwrap_or("google");
        let video_choice = Self::video_choice_str(&value);
        let video_select = cx.new(|cx| {
            Select::new(
                Self::video_options(provider_str, &video_choice),
                video_choice.clone(),
                &t,
                cx,
            )
            .min_width(160.0)
        });
        let zoom_input = cx.new(|cx| {
            TextInput::new(zoom_draft.clone(), "https://zoom.us/j/…", &t, cx)
        });

        let show_as_str = match value.show_as {
            FormShowAs::Free => "free",
            FormShowAs::Busy => "busy",
        };
        let show_as_select = cx.new(|cx| {
            Select::new(
                vec![
                    SelectOption {
                        value: "busy".to_string(),
                        label: SharedString::from("Busy"),
                    },
                    SelectOption {
                        value: "free".to_string(),
                        label: SharedString::from("Free"),
                    },
                ],
                show_as_str.to_string(),
                &t,
                cx,
            )
            .min_width(110.0)
        });

        let vis_str = match value.visibility {
            FormVisibility::Default => "default",
            FormVisibility::Public => "public",
            FormVisibility::Private => "private",
            FormVisibility::Confidential => "confidential",
        };
        let mut vis_opts = Vec::new();
        if initial.visibility == FormVisibility::Confidential {
            vis_opts.push(SelectOption {
                value: "confidential".to_string(),
                label: SharedString::from("Confidential"),
            });
        }
        vis_opts.extend([
            SelectOption {
                value: "default".to_string(),
                label: SharedString::from("Default"),
            },
            SelectOption {
                value: "public".to_string(),
                label: SharedString::from("Public"),
            },
            SelectOption {
                value: "private".to_string(),
                label: SharedString::from("Private"),
            },
        ]);
        let visibility_select =
            cx.new(|cx| Select::new(vis_opts, vis_str.to_string(), &t, cx).min_width(110.0));

        let description_area = cx.new(|cx| {
            TextArea::new(value.description.clone(), "Description", &t, cx)
                .min_height_px(68.0)
                .max_height_px(180.0)
        });

        let mut rep_opts = Vec::new();
        if initial.repeat == CUSTOM_REPEAT {
            let words = rule_in_words(initial.recurrence.as_deref(), store.read(cx).date_format);
            rep_opts.push(SelectOption {
                value: CUSTOM_REPEAT.to_string(),
                label: SharedString::from(format!("Custom · {words}")),
            });
        }
        for &(k, lbl) in REPEAT_OPTIONS {
            rep_opts.push(SelectOption {
                value: k.to_string(),
                label: SharedString::from(lbl),
            });
        }
        let repeat_select = cx.new(|cx| {
            Select::new(rep_opts, value.repeat.clone(), &t, cx).min_width(180.0)
        });
        let repeat_interval_input = cx.new(|cx| {
            TextInput::new(
                value.repeat_interval.unwrap_or(1).to_string(),
                "1",
                &t,
                cx,
            )
        });
        let rep_end_kind = match &value.repeat_end {
            RepeatEnd::Never => "never",
            RepeatEnd::On { .. } => "on",
            RepeatEnd::After { .. } => "after",
        };
        let repeat_end_select = cx.new(|cx| {
            Select::new(
                vec![
                    SelectOption {
                        value: "never".to_string(),
                        label: SharedString::from("Never"),
                    },
                    SelectOption {
                        value: "on".to_string(),
                        label: SharedString::from("On date"),
                    },
                    SelectOption {
                        value: "after".to_string(),
                        label: SharedString::from("After"),
                    },
                ],
                rep_end_kind.to_string(),
                &t,
                cx,
            )
            .min_width(100.0)
        });
        let rep_end_date = match &value.repeat_end {
            RepeatEnd::On { date } => date.clone(),
            _ => value.date.clone(),
        };
        let repeat_end_date_field =
            cx.new(|cx| DateField::new(rep_end_date, week_start, tz.clone(), &t, cx));
        let rep_end_count = match &value.repeat_end {
            RepeatEnd::After { count } => count.to_string(),
            _ => "10".to_string(),
        };
        let repeat_end_count_input = cx.new(|cx| TextInput::new(rep_end_count, "10", &t, cx));

        let guest_ph = if provider_str == "caldav" {
            "name@example.com or urn:uuid:…"
        } else {
            "name@example.com"
        };
        let guest_input = cx.new(|cx| TextInput::new("", guest_ph, &t, cx));

        let synced_span_sig = (
            value.date.clone(),
            value.end_date.clone(),
            value.start.clone(),
            value.end.clone(),
        );

        let mut me = Self {
            store: store.clone(),
            focus_handle: cx.focus_handle(),
            value,
            initial,
            scope: Scope::This,
            zoom_draft,
            title_input,
            calendar_select,
            start_date_field,
            end_date_field,
            start_time_field,
            end_time_field,
            location_input,
            video_select,
            zoom_input,
            show_as_select,
            visibility_select,
            description_area,
            repeat_select,
            repeat_interval_input,
            repeat_end_select,
            repeat_end_date_field,
            repeat_end_count_input,
            guest_input,
            reminder_inputs: Vec::new(),
            caldav_name_inputs: Vec::new(),
            place_hits: Vec::new(),
            place_hi: None,
            place_dismissed: false,
            place_gen: 0,
            guest_hi: None,
            guest_dismissed: false,
            error: None,
            invalid_field: None,
            synced_span_sig,
            _sub: cx.observe(&store, Self::on_store_changed),
        };
        me.wire_callbacks(cx);
        me.title_input.update(cx, |inp, cx| inp.focus(window, cx));
        me.rebuild_reminder_inputs(cx);
        me.rebuild_caldav_name_inputs(cx);
        me.store.update(cx, |s, cx| {
            s.refresh_known_guests(cx);
        });
        me
    }

    fn movable_calendars<'a>(
        calendars: &'a [CalendarRow],
        initial: &EventFormValue,
    ) -> Vec<&'a CalendarRow> {
        let offerable = writable_calendars(calendars);
        if initial.is_edit {
            if let Some(acc) = calendars
                .iter()
                .find(|c| Some(c.id) == initial.calendar_id)
                .map(|c| c.account_id)
            {
                return offerable
                    .into_iter()
                    .filter(|c| c.account_id == acc)
                    .collect();
            }
        }
        offerable
    }

    fn video_choice_str(val: &EventFormValue) -> String {
        match val.video_call.as_ref().map(|v| v.provider) {
            Some(VideoProvider::GoogleMeet) => "googleMeet".into(),
            Some(VideoProvider::Zoom) => "zoom".into(),
            Some(VideoProvider::Other) => "other".into(),
            None => "none".into(),
        }
    }

    fn video_options(provider: &str, current: &str) -> Vec<SelectOption<String>> {
        let mut opts = vec![SelectOption {
            value: "none".into(),
            label: SharedString::from("Add Video Call"),
        }];
        if provider == "google" || current == "googleMeet" {
            opts.push(SelectOption {
                value: "googleMeet".into(),
                label: SharedString::from("Google Meet"),
            });
        }
        opts.push(SelectOption {
            value: "zoom".into(),
            label: SharedString::from("Zoom"),
        });
        if current == "other" {
            opts.push(SelectOption {
                value: "other".into(),
                label: SharedString::from("Existing video call"),
            });
        }
        opts
    }

    fn wire_callbacks(&mut self, cx: &mut Context<Self>) {
        let weak = cx.weak_entity();
        self.title_input = cx.new(|cx| {
            let t = self.store.read(cx).tokens.clone();
            let w1 = weak.clone();
            let w2 = weak.clone();
            TextInput::new(self.value.title.clone(), "Add a title", &t, cx)
                .on_change(move |txt, _, cx| {
                    let s = txt.to_string();
                    let _ = w1.update(cx, |this, cx| {
                        this.value.title = s;
                        this.clear_error_and_sync(cx);
                    });
                })
                .on_submit(move |_, cx| {
                    let _ = w2.update(cx, |this, cx| this.submit(cx));
                })
        });

        let w = weak.clone();
        let movable = Self::movable_calendars(&self.store.read(cx).calendars, &self.initial);
        let cal_opts: Vec<SelectOption<i64>> = movable
            .iter()
            .map(|c| SelectOption {
                value: c.id,
                label: SharedString::from(format!("{} · {}", c.summary, c.account_email)),
            })
            .collect();
        let picked_cal = self
            .value
            .calendar_id
            .or_else(|| cal_opts.first().map(|o| o.value))
            .unwrap_or(0);
        let t = self.store.read(cx).tokens.clone();
        self.calendar_select = cx.new(|cx| {
            Select::new(cal_opts, picked_cal, &t, cx)
                .min_width(180.0)
                .on_change(move |id, _, cx| {
                    let id = *id;
                    let _ = w.update(cx, |this, cx| {
                        this.value.calendar_id = Some(id);
                        if this.initial.is_edit
                            && this.initial.is_recurring
                            && Some(id) != this.initial.calendar_id
                        {
                            this.scope = Scope::All;
                        }
                        let provider = this
                            .store
                            .read(cx)
                            .calendars
                            .iter()
                            .find(|c| c.id == id)
                            .map(|c| c.provider.clone())
                            .unwrap_or_else(|| "google".into());
                        let cur_vc = Self::video_choice_str(&this.value);
                        let opts = Self::video_options(&provider, &cur_vc);
                        this.video_select.update(cx, |vs, cx| vs.set_options(opts, cx));
                        this.clear_error_and_sync(cx);
                    });
                })
        });

        let w_sd = weak.clone();
        let ws = self.store.read(cx).week_start;
        let tz = self.store.read(cx).tz();
        self.start_date_field = cx.new(|cx| {
            DateField::new(self.value.date.clone(), ws, tz.clone(), &t, cx).on_change(
                move |next, _, cx| {
                    let next = next.to_string();
                    let _ = w_sd.update(cx, |this, cx| {
                        this.move_start_date(&next, cx);
                    });
                },
            )
        });

        let w_ed = weak.clone();
        self.end_date_field = cx.new(|cx| {
            DateField::new(self.value.end_date.clone(), ws, tz.clone(), &t, cx).on_change(
                move |next, _, cx| {
                    let next = next.to_string();
                    let _ = w_ed.update(cx, |this, cx| {
                        this.value.end_date = next.clone();
                        this.end_time_field.update(cx, |tf, cx| {
                            tf.set_date_context(Some(next), false, cx);
                        });
                        this.clear_error_and_sync(cx);
                    });
                },
            )
        });

        let time_fmt = self.store.read(cx).time_format;
        let w_st = weak.clone();
        self.start_time_field = cx.new(|cx| {
            let mut tf =
                TimeField::new(self.value.start.clone(), "09:00", time_fmt, tz.clone(), &t, cx)
                    .required(true)
                    .on_change(move |next, _, cx| {
                        let next = next.to_string();
                        let _ = w_st.update(cx, |this, cx| {
                            this.value.start = next;
                            this.clear_error_and_sync(cx);
                        });
                    });
            tf.set_date_context(Some(self.value.date.clone()), false, cx);
            tf
        });

        let w_et = weak.clone();
        self.end_time_field = cx.new(|cx| {
            let mut tf =
                TimeField::new(self.value.end.clone(), "10:00", time_fmt, tz.clone(), &t, cx)
                    .required(true)
                    .on_change(move |next, _, cx| {
                        let next = next.to_string();
                        let _ = w_et.update(cx, |this, cx| {
                            this.value.end = next;
                            this.clear_error_and_sync(cx);
                        });
                    });
            tf.set_date_context(Some(self.value.end_date.clone()), false, cx);
            tf
        });

        let w_loc = weak.clone();
        let w_loc_submit = weak.clone();
        self.location_input = cx.new(|cx| {
            TextInput::new(self.value.location.clone(), "Add a location", &t, cx)
                .on_change(move |txt, _, cx| {
                    let s = txt.to_string();
                    let _ = w_loc.update(cx, |this, cx| {
                        this.value.location = s;
                        this.place_dismissed = false;
                        this.place_hi = None;
                        this.schedule_place_search(cx);
                        this.clear_error_and_sync(cx);
                    });
                })
                .on_submit(move |_, cx| {
                    let _ = w_loc_submit.update(cx, |this, cx| {
                        if let Some(hit) = this.place_hi.and_then(|i| this.place_hits.get(i).cloned()) {
                            this.pick_place(&hit, cx);
                        }
                    });
                })
        });

        let w_vid = weak.clone();
        let cur_provider = self
            .store
            .read(cx)
            .calendars
            .iter()
            .find(|c| Some(c.id) == self.value.calendar_id)
            .map(|c| c.provider.clone())
            .unwrap_or_else(|| "google".into());
        let cur_vc = Self::video_choice_str(&self.value);
        self.video_select = cx.new(|cx| {
            Select::new(Self::video_options(&cur_provider, &cur_vc), cur_vc, &t, cx)
                .min_width(160.0)
                .on_change(move |choice, _, cx| {
                    let choice = choice.clone();
                    let _ = w_vid.update(cx, |this, cx| {
                        this.choose_video_call(&choice, cx);
                    });
                })
        });

        let w_zoom = weak.clone();
        self.zoom_input = cx.new(|cx| {
            TextInput::new(self.zoom_draft.clone(), "https://zoom.us/j/…", &t, cx).on_change(
                move |txt, _, cx| {
                    let s = txt.to_string();
                    let _ = w_zoom.update(cx, |this, cx| {
                        this.zoom_draft = s.clone();
                        let uri = (!s.trim().is_empty()).then(|| s.trim().to_string());
                        let src = match &this.initial.video_call {
                            Some(iv) if iv.provider == VideoProvider::Zoom && iv.uri == uri => {
                                iv.source
                            }
                            _ => VideoSource::New,
                        };
                        this.value.video_call = Some(VideoCall {
                            provider: VideoProvider::Zoom,
                            uri,
                            source: src,
                        });
                        this.clear_error_and_sync(cx);
                    });
                },
            )
        });

        let w_sa = weak.clone();
        let sa_cur = if self.value.show_as == FormShowAs::Free {
            "free"
        } else {
            "busy"
        };
        self.show_as_select = cx.new(|cx| {
            Select::new(
                vec![
                    SelectOption {
                        value: "busy".into(),
                        label: SharedString::from("Busy"),
                    },
                    SelectOption {
                        value: "free".into(),
                        label: SharedString::from("Free"),
                    },
                ],
                sa_cur.to_string(),
                &t,
                cx,
            )
            .min_width(110.0)
            .on_change(move |v, _, cx| {
                let free = v == "free";
                let _ = w_sa.update(cx, |this, cx| {
                    this.value.show_as = if free {
                        FormShowAs::Free
                    } else {
                        FormShowAs::Busy
                    };
                    this.clear_error_and_sync(cx);
                });
            })
        });

        let w_vis = weak.clone();
        let vis_cur = match self.value.visibility {
            FormVisibility::Default => "default",
            FormVisibility::Public => "public",
            FormVisibility::Private => "private",
            FormVisibility::Confidential => "confidential",
        };
        let mut vis_opts = Vec::new();
        if self.initial.visibility == FormVisibility::Confidential {
            vis_opts.push(SelectOption {
                value: "confidential".into(),
                label: SharedString::from("Confidential"),
            });
        }
        vis_opts.extend([
            SelectOption {
                value: "default".into(),
                label: SharedString::from("Default"),
            },
            SelectOption {
                value: "public".into(),
                label: SharedString::from("Public"),
            },
            SelectOption {
                value: "private".into(),
                label: SharedString::from("Private"),
            },
        ]);
        self.visibility_select = cx.new(|cx| {
            Select::new(vis_opts, vis_cur.to_string(), &t, cx)
                .min_width(110.0)
                .on_change(move |v, _, cx| {
                    let next = match v.as_str() {
                        "public" => FormVisibility::Public,
                        "private" => FormVisibility::Private,
                        "confidential" => FormVisibility::Confidential,
                        _ => FormVisibility::Default,
                    };
                    let _ = w_vis.update(cx, |this, cx| {
                        if next == FormVisibility::Confidential
                            && this.initial.visibility != FormVisibility::Confidential
                        {
                            return;
                        }
                        this.value.visibility = next;
                        this.clear_error_and_sync(cx);
                    });
                })
        });

        let w_desc1 = weak.clone();
        let w_desc2 = weak.clone();
        self.description_area = cx.new(|cx| {
            TextArea::new(self.value.description.clone(), "Description", &t, cx)
                .min_height_px(68.0)
                .max_height_px(180.0)
                .on_change(move |txt, _, cx| {
                    let s = txt.to_string();
                    let _ = w_desc1.update(cx, |this, cx| {
                        this.value.description = s;
                        this.clear_error_and_sync(cx);
                    });
                })
                .on_submit_chord(move |_, cx| {
                    let _ = w_desc2.update(cx, |this, cx| this.submit(cx));
                })
        });

        let w_rep = weak.clone();
        let mut rep_opts = Vec::new();
        if self.initial.repeat == CUSTOM_REPEAT {
            let words = rule_in_words(
                self.initial.recurrence.as_deref(),
                self.store.read(cx).date_format,
            );
            rep_opts.push(SelectOption {
                value: CUSTOM_REPEAT.into(),
                label: SharedString::from(format!("Custom · {words}")),
            });
        }
        for &(k, lbl) in REPEAT_OPTIONS {
            rep_opts.push(SelectOption {
                value: k.into(),
                label: SharedString::from(lbl),
            });
        }
        self.repeat_select = cx.new(|cx| {
            Select::new(rep_opts, self.value.repeat.clone(), &t, cx)
                .min_width(180.0)
                .on_change(move |r, _, cx| {
                    let r = r.clone();
                    let _ = w_rep.update(cx, |this, cx| {
                        if r == CUSTOM_REPEAT {
                            return;
                        }
                        this.value.repeat = r;
                        this.clear_error_and_sync(cx);
                    });
                })
        });

        let w_int = weak.clone();
        self.repeat_interval_input = cx.new(|cx| {
            TextInput::new(
                self.value.repeat_interval.unwrap_or(1).to_string(),
                "1",
                &t,
                cx,
            )
            .on_change(move |txt, _, cx| {
                let parsed = txt.trim().parse::<u32>().ok();
                let _ = w_int.update(cx, |this, cx| {
                    this.value.repeat_interval = parsed;
                    this.clear_error_and_sync(cx);
                });
            })
        });

        let w_rek = weak.clone();
        let rek = match &self.value.repeat_end {
            RepeatEnd::Never => "never",
            RepeatEnd::On { .. } => "on",
            RepeatEnd::After { .. } => "after",
        };
        self.repeat_end_select = cx.new(|cx| {
            Select::new(
                vec![
                    SelectOption {
                        value: "never".into(),
                        label: SharedString::from("Never"),
                    },
                    SelectOption {
                        value: "on".into(),
                        label: SharedString::from("On date"),
                    },
                    SelectOption {
                        value: "after".into(),
                        label: SharedString::from("After"),
                    },
                ],
                rek.to_string(),
                &t,
                cx,
            )
            .min_width(100.0)
            .on_change(move |kind, _, cx| {
                let kind = kind.clone();
                let _ = w_rek.update(cx, |this, cx| {
                    match kind.as_str() {
                        "on" => {
                            if !matches!(this.value.repeat_end, RepeatEnd::On { .. }) {
                                let d = this.value.date.clone();
                                this.value.repeat_end = RepeatEnd::On { date: d.clone() };
                                this.repeat_end_date_field.update(cx, |df, cx| df.set_value(d, cx));
                            }
                        }
                        "after" => {
                            if !matches!(this.value.repeat_end, RepeatEnd::After { .. }) {
                                this.value.repeat_end = RepeatEnd::After { count: 10 };
                                this.repeat_end_count_input
                                    .update(cx, |inp, cx| inp.set_value("10", cx));
                            }
                        }
                        _ => {
                            this.value.repeat_end = RepeatEnd::Never;
                        }
                    }
                    this.clear_error_and_sync(cx);
                });
            })
        });

        let w_red = weak.clone();
        let red_init = match &self.value.repeat_end {
            RepeatEnd::On { date } => date.clone(),
            _ => self.value.date.clone(),
        };
        self.repeat_end_date_field = cx.new(|cx| {
            DateField::new(red_init, ws, tz.clone(), &t, cx).on_change(move |next, _, cx| {
                let next = next.to_string();
                let _ = w_red.update(cx, |this, cx| {
                    this.value.repeat_end = RepeatEnd::On { date: next };
                    this.clear_error_and_sync(cx);
                });
            })
        });

        let w_rec = weak.clone();
        let rec_init = match &self.value.repeat_end {
            RepeatEnd::After { count } => count.to_string(),
            _ => "10".to_string(),
        };
        self.repeat_end_count_input = cx.new(|cx| {
            TextInput::new(rec_init, "10", &t, cx).on_change(move |txt, _, cx| {
                let parsed = txt.trim().parse::<u32>().unwrap_or(0);
                let _ = w_rec.update(cx, |this, cx| {
                    this.value.repeat_end = RepeatEnd::After { count: parsed };
                    this.clear_error_and_sync(cx);
                });
            })
        });

        let w_g1 = weak.clone();
        let w_g2 = weak.clone();
        let guest_ph = if cur_provider == "caldav" {
            "name@example.com or urn:uuid:…"
        } else {
            "name@example.com"
        };
        self.guest_input = cx.new(|cx| {
            TextInput::new("", guest_ph, &t, cx)
                .on_change(move |_, _, cx| {
                    let _ = w_g1.update(cx, |this, cx| {
                        this.guest_dismissed = false;
                        this.guest_hi = None;
                        this.error = None;
                        if this.invalid_field == Some(InvalidField::Guest) {
                            this.invalid_field = None;
                        }
                        cx.notify();
                    });
                })
                .on_submit(move |_, cx| {
                    let _ = w_g2.update(cx, |this, cx| {
                        let matches = this.guest_matches(cx);
                        if let Some(hi) = this.guest_hi.and_then(|i| matches.get(i).cloned()) {
                            this.pick_guest(&hi, cx);
                        } else {
                            this.add_typed_guest(cx);
                        }
                    });
                })
        });
    }

    fn rebuild_reminder_inputs(&mut self, cx: &mut Context<Self>) {
        let t = self.store.read(cx).tokens.clone();
        let weak = cx.weak_entity();
        self.reminder_inputs = self
            .value
            .popup_reminders
            .iter()
            .enumerate()
            .map(|(idx, &mins)| {
                let amt = reminder_amount_of(mins);
                let unit = reminder_unit_of(mins);
                let w1 = weak.clone();
                let w2 = weak.clone();
                let amt_inp = cx.new(|cx| {
                    TextInput::new(amt.to_string(), "15", &t, cx).on_change(move |txt, _, cx| {
                        if let Ok(n) = txt.trim().parse::<i64>() {
                            if n >= 0 {
                                let _ = w1.update(cx, |this, cx| {
                                    if let Some(cur) = this.value.popup_reminders.get(idx).copied() {
                                        let u = reminder_unit_of(cur);
                                        this.value.popup_reminders[idx] = n * u.minutes();
                                        this.clear_error_and_sync(cx);
                                    }
                                });
                            }
                        }
                    })
                });
                let unit_sel = cx.new(|cx| {
                    Select::new(
                        vec![
                            SelectOption {
                                value: "minutes".into(),
                                label: SharedString::from("minutes"),
                            },
                            SelectOption {
                                value: "hours".into(),
                                label: SharedString::from("hours"),
                            },
                            SelectOption {
                                value: "days".into(),
                                label: SharedString::from("days"),
                            },
                            SelectOption {
                                value: "weeks".into(),
                                label: SharedString::from("weeks"),
                            },
                        ],
                        unit.as_str().to_string(),
                        &t,
                        cx,
                    )
                    .min_width(94.0)
                    .on_change(move |u_str, _, cx| {
                        let unit_m = match u_str.as_str() {
                            "hours" => ReminderUnit::Hours.minutes(),
                            "days" => ReminderUnit::Days.minutes(),
                            "weeks" => ReminderUnit::Weeks.minutes(),
                            _ => ReminderUnit::Minutes.minutes(),
                        };
                        let _ = w2.update(cx, |this, cx| {
                            if let Some(cur) = this.value.popup_reminders.get(idx).copied() {
                                let a = reminder_amount_of(cur);
                                this.value.popup_reminders[idx] = a * unit_m;
                                this.clear_error_and_sync(cx);
                            }
                        });
                    })
                });
                (amt_inp, unit_sel)
            })
            .collect();
    }

    fn rebuild_caldav_name_inputs(&mut self, cx: &mut Context<Self>) {
        let t = self.store.read(cx).tokens.clone();
        let weak = cx.weak_entity();
        self.caldav_name_inputs = self
            .value
            .guests
            .iter()
            .map(|g| {
                let email = g.email.clone();
                let email_cb = email.clone();
                let w = weak.clone();
                let inp = cx.new(|cx| {
                    TextInput::new(g.display_name.clone().unwrap_or_default(), "Name", &t, cx)
                        .on_change(move |txt, _, cx| {
                            let s = txt.to_string();
                            let em = email_cb.clone();
                            let _ = w.update(cx, |this, cx| {
                                this.value.guests = renamed_guest(&this.value.guests, &em, &s);
                                this.clear_error_and_sync(cx);
                            });
                        })
                });
                (email, inp)
            })
            .collect();
    }

    fn on_store_changed(&mut self, store: Entity<CalendarStore>, cx: &mut Context<Self>) {
        let t = store.read(cx).tokens.clone();
        self.title_input.update(cx, |i, cx| i.set_tokens(t.clone(), cx));
        self.calendar_select.update(cx, |s, cx| s.set_tokens(t.clone(), cx));
        self.start_date_field.update(cx, |d, cx| d.set_tokens(t.clone(), cx));
        self.end_date_field.update(cx, |d, cx| d.set_tokens(t.clone(), cx));
        self.start_time_field.update(cx, |tf, cx| tf.set_tokens(t.clone(), cx));
        self.end_time_field.update(cx, |tf, cx| tf.set_tokens(t.clone(), cx));
        self.location_input.update(cx, |i, cx| i.set_tokens(t.clone(), cx));
        self.video_select.update(cx, |s, cx| s.set_tokens(t.clone(), cx));
        self.zoom_input.update(cx, |i, cx| i.set_tokens(t.clone(), cx));
        self.show_as_select.update(cx, |s, cx| s.set_tokens(t.clone(), cx));
        self.visibility_select.update(cx, |s, cx| s.set_tokens(t.clone(), cx));
        self.description_area.update(cx, |a, cx| a.set_tokens(t.clone(), cx));
        self.repeat_select.update(cx, |s, cx| s.set_tokens(t.clone(), cx));
        self.repeat_interval_input.update(cx, |i, cx| i.set_tokens(t.clone(), cx));
        self.repeat_end_select.update(cx, |s, cx| s.set_tokens(t.clone(), cx));
        self.repeat_end_date_field.update(cx, |d, cx| d.set_tokens(t.clone(), cx));
        self.repeat_end_count_input.update(cx, |i, cx| i.set_tokens(t.clone(), cx));
        self.guest_input.update(cx, |i, cx| i.set_tokens(t.clone(), cx));
        for (a, u) in &self.reminder_inputs {
            a.update(cx, |i, cx| i.set_tokens(t.clone(), cx));
            u.update(cx, |s, cx| s.set_tokens(t.clone(), cx));
        }
        for (_, i) in &self.caldav_name_inputs {
            i.update(cx, |inp, cx| inp.set_tokens(t.clone(), cx));
        }

        // Check if WeekGrid dragged the draft ghost externally
        if let Some(OverlayLayer::EventForm(req)) = store
            .read(cx)
            .overlays
            .iter()
            .rev()
            .find(|o| matches!(o, OverlayLayer::EventForm(_)))
        {
            let ext_sig = (
                req.value.date.clone(),
                req.value.end_date.clone(),
                req.value.start.clone(),
                req.value.end.clone(),
            );
            if ext_sig != self.synced_span_sig {
                self.synced_span_sig = ext_sig;
                self.value.date = req.value.date.clone();
                self.value.end_date = req.value.end_date.clone();
                self.value.start = req.value.start.clone();
                self.value.end = req.value.end.clone();
                self.value.source_start_ms = req.value.source_start_ms;
                self.value.source_end_ms = req.value.source_end_ms;
                self.start_date_field
                    .update(cx, |df, cx| df.set_value(self.value.date.clone(), cx));
                self.end_date_field
                    .update(cx, |df, cx| df.set_value(self.value.end_date.clone(), cx));
                self.start_time_field
                    .update(cx, |tf, cx| tf.set_value(self.value.start.clone(), cx));
                self.end_time_field
                    .update(cx, |tf, cx| tf.set_value(self.value.end.clone(), cx));
            }
        }
        cx.notify();
    }

    fn clear_error_and_sync(&mut self, cx: &mut Context<Self>) {
        self.error = None;
        self.invalid_field = None;
        self.synced_span_sig = (
            self.value.date.clone(),
            self.value.end_date.clone(),
            self.value.start.clone(),
            self.value.end.clone(),
        );
        let val = self.value.clone();
        self.store.update(cx, |s, cx| {
            if let Some(OverlayLayer::EventForm(ref mut req)) = s
                .overlays
                .iter_mut()
                .rev()
                .find(|o| matches!(o, OverlayLayer::EventForm(_)))
            {
                req.value = val;
            }
            cx.notify();
        });
        cx.notify();
    }

    fn move_start_date(&mut self, next: &str, cx: &mut Context<Self>) {
        let prev_date = self.value.date.clone();
        let prev_day = weekday_code_for_date(&prev_date);
        let next_day = weekday_code_for_date(next);
        self.value.end_date = shifted_end_date(&prev_date, next, &self.value.end_date);
        if let RepeatEnd::On { ref date } = self.value.repeat_end {
            let shifted = shifted_end_date(&prev_date, next, date);
            self.value.repeat_end = RepeatEnd::On {
                date: shifted.clone(),
            };
            self.repeat_end_date_field
                .update(cx, |df, cx| df.set_value(shifted, cx));
        }
        self.value.date = next.to_string();
        if self.value.repeat != "weekly"
            || (self.value.weekly_days.len() == 1 && self.value.weekly_days[0] == prev_day)
        {
            self.value.weekly_days = vec![next_day];
        } else if !self.value.weekly_days.contains(&next_day) {
            let mut days = self.value.weekly_days.clone();
            days.push(next_day);
            self.value.weekly_days = normalized_weekly_days(&days);
        }
        self.end_date_field
            .update(cx, |df, cx| df.set_value(self.value.end_date.clone(), cx));
        self.start_time_field.update(cx, |tf, cx| {
            tf.set_date_context(Some(self.value.date.clone()), false, cx);
        });
        self.end_time_field.update(cx, |tf, cx| {
            tf.set_date_context(Some(self.value.end_date.clone()), false, cx);
        });
        self.clear_error_and_sync(cx);
    }

    fn choose_video_call(&mut self, choice: &str, cx: &mut Context<Self>) {
        match choice {
            "none" => self.value.video_call = None,
            "googleMeet" => {
                self.value.video_call = match &self.initial.video_call {
                    Some(iv) if iv.provider == VideoProvider::GoogleMeet => Some(iv.clone()),
                    _ => Some(VideoCall {
                        provider: VideoProvider::GoogleMeet,
                        uri: None,
                        source: VideoSource::New,
                    }),
                };
            }
            "zoom" => {
                let uri = if !self.zoom_draft.trim().is_empty() {
                    Some(self.zoom_draft.trim().to_string())
                } else {
                    match &self.initial.video_call {
                        Some(iv) if iv.provider == VideoProvider::Zoom => iv.uri.clone(),
                        _ => None,
                    }
                };
                let src = match &self.initial.video_call {
                    Some(iv) if iv.provider == VideoProvider::Zoom && iv.uri == uri => iv.source,
                    _ => VideoSource::New,
                };
                self.value.video_call = Some(VideoCall {
                    provider: VideoProvider::Zoom,
                    uri,
                    source: src,
                });
            }
            _ => {}
        }
        self.clear_error_and_sync(cx);
    }

    fn schedule_place_search(&mut self, cx: &mut Context<Self>) {
        self.place_gen += 1;
        let gen = self.place_gen;
        let q = self.value.location.trim().to_string();
        if self.place_dismissed || q.chars().count() < 2 || contains_http_url(Some(&q)) {
            self.place_hits.clear();
            return;
        }
        let weak = cx.weak_entity();
        let bg = cx.background_executor().clone();
        cx.spawn(async move |_this, cx| {
            bg.timer(Duration::from_millis(300)).await;
            let _ = weak.update(cx, |this, cx| {
                if this.place_gen != gen {
                    return;
                }
                let q_inner = q.clone();
                let w2 = cx.weak_entity();
                this.store.update(cx, |s, cx| {
                    s.search_places(
                        q_inner.clone(),
                        move |_store, res, cx| {
                            let _ = w2.update(cx, |this, cx| {
                                if this.place_gen != gen {
                                    return;
                                }
                                match res {
                                    Ok(hits) => {
                                        if hits.iter().any(|h| h.label == q_inner) {
                                            this.place_hits.clear();
                                        } else {
                                            this.place_hits = hits;
                                        }
                                    }
                                    Err(_) => this.place_hits.clear(),
                                }
                                cx.notify();
                            });
                        },
                        cx,
                    );
                });
            });
        })
        .detach();
    }

    fn pick_place(&mut self, hit: &PlaceHit, cx: &mut Context<Self>) {
        self.value.location = hit.label.clone();
        self.location_input
            .update(cx, |inp, cx| inp.set_value(hit.label.clone(), cx));
        self.place_dismissed = true;
        self.place_hi = None;
        self.place_hits.clear();
        self.clear_error_and_sync(cx);
    }

    fn guest_matches(&self, cx: &App) -> Vec<KnownGuestRow> {
        if self.guest_dismissed {
            return Vec::new();
        }
        let q = self.guest_input.read(cx).value().trim().to_lowercase();
        if q.chars().count() < 2 {
            return Vec::new();
        }
        let people = &self.store.read(cx).known_guests;
        if people.iter().any(|p| p.email.to_lowercase() == q) {
            return Vec::new();
        }
        let taken: HashSet<String> = self
            .value
            .guests
            .iter()
            .map(|g| g.email.to_lowercase())
            .collect();
        people
            .iter()
            .filter(|p| !taken.contains(&p.email.to_lowercase()))
            .filter(|p| {
                p.email.to_lowercase().contains(&q)
                    || p.display_name
                        .as_deref()
                        .is_some_and(|n| n.to_lowercase().contains(&q))
            })
            .take(6)
            .cloned()
            .collect()
    }

    fn pick_guest(&mut self, p: &KnownGuestRow, cx: &mut Context<Self>) {
        if let Some(next) = add_guest(&self.value.guests, &p.email, p.display_name.as_deref()) {
            self.value.guests = next;
            self.rebuild_caldav_name_inputs(cx);
        }
        self.guest_input
            .update(cx, |inp, cx| inp.set_value("", cx));
        self.guest_hi = None;
        self.clear_error_and_sync(cx);
    }

    fn add_typed_guest(&mut self, cx: &mut Context<Self>) -> bool {
        let typed = self.guest_input.read(cx).value().trim().to_string();
        if typed.is_empty() {
            return true;
        }
        let matches = self.guest_matches(cx);
        if matches.len() == 1 && !is_address(&typed) && !is_calendar_address(&typed) {
            self.pick_guest(&matches[0], cx);
            return true;
        }
        let provider = self.current_provider(cx);
        let valid = if provider == "caldav" {
            is_calendar_address(&typed)
        } else {
            is_address(&typed)
        };
        if !valid {
            self.error = Some(if provider == "caldav" {
                format!("{typed} is not an address. Use an email address, or a URI such as urn:uuid:….")
            } else {
                format!("{typed} is not an email address.")
            });
            self.invalid_field = Some(InvalidField::Guest);
            cx.notify();
            return false;
        }
        if let Some(next) = add_guest(&self.value.guests, &typed, None) {
            self.value.guests = next;
            self.rebuild_caldav_name_inputs(cx);
        }
        self.guest_input
            .update(cx, |inp, cx| inp.set_value("", cx));
        self.clear_error_and_sync(cx);
        true
    }

    fn current_provider(&self, cx: &App) -> String {
        self.store
            .read(cx)
            .calendars
            .iter()
            .find(|c| Some(c.id) == self.value.calendar_id)
            .map(|c| c.provider.clone())
            .unwrap_or_else(|| "google".into())
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        self.error = None;
        self.invalid_field = None;

        if !self.guest_input.read(cx).value().trim().is_empty() && !self.add_typed_guest(cx) {
            return;
        }
        let Some(cal_id) = self.value.calendar_id else {
            self.error = Some("There is no calendar here you can write to.".into());
            cx.notify();
            return;
        };
        if !self.value.is_all_day {
            if self.start_time_field.read(cx).is_invalid() {
                self.error =
                    Some("Type a time like 9:30 or 21:30, or pick one from the list.".into());
                self.invalid_field = Some(InvalidField::Start);
                cx.notify();
                return;
            }
            if self.end_time_field.read(cx).is_invalid() {
                self.error =
                    Some("Type a time like 9:30 or 21:30, or pick one from the list.".into());
                self.invalid_field = Some(InvalidField::End);
                cx.notify();
                return;
            }
        }
        let provider = self.current_provider(cx);
        if let Some(msg) = video_call_problem(&self.value, &provider) {
            self.error = Some(msg);
            self.invalid_field = Some(InvalidField::Video);
            cx.notify();
            return;
        }

        let tz = self.store.read(cx).tz();
        if let Some(prob) = time_problem_in(&self.value, &tz) {
            self.error = Some(prob.message);
            self.invalid_field = Some(if prob.field == "start" {
                InvalidField::Start
            } else {
                InvalidField::End
            });
            cx.notify();
            return;
        }
        if !end_after_start_in(&self.value, &tz) {
            self.error = Some(if self.value.is_all_day {
                "The last day cannot be before the first day.".into()
            } else {
                "The end time must be after the start time.".into()
            });
            cx.notify();
            return;
        }
        if let Some(msg) = repeat_interval_problem(&self.value) {
            self.error = Some(msg);
            self.invalid_field = Some(InvalidField::RepeatInterval);
            cx.notify();
            return;
        }
        if let Some(msg) = repeat_end_problem(&self.value) {
            self.error = Some(msg);
            self.invalid_field = Some(InvalidField::RepeatEnd);
            cx.notify();
            return;
        }

        let zone = self.store.read(cx).effective_timezone.clone();
        let guests = mailable_guests(&self.value, &self.initial);
        let skip_ask = guests == 0
            || provider != "google"
            || only_show_as_changed_in(&self.value, &self.initial, &zone, self.scope, &tz);

        if skip_ask {
            let fields = to_event_input_in(&self.value, &self.initial, &zone, &tz);
            let result = EventFormResult {
                calendar_id: cal_id,
                scope: self.scope,
                fields,
                value: self.value.clone(),
                notify: SendUpdates::None,
            };
            self.store.update(cx, |s, cx| {
                let editing = s.overlays.iter().rev().find_map(|o| match o {
                    OverlayLayer::EventForm(req) => req.editing.clone(),
                    _ => None,
                });
                s.overlays
                    .retain(|o| !matches!(o, OverlayLayer::EventForm(_)));
                if !self.initial.is_edit || editing.is_none() {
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
        } else {
            let val = self.value.clone();
            let init = self.initial.clone();
            let scope = self.scope;
            let is_create = !self.initial.is_edit;
            self.store.update(cx, |s, cx| {
                s.overlays
                    .retain(|o| !matches!(o, OverlayLayer::SaveConfirm(_)));
                s.push_overlay(OverlayLayer::SaveConfirm(PendingSaveConfirm {
                    value: val,
                    initial: init,
                    calendar_id: cal_id,
                    scope,
                    is_create,
                    pending_token: None,
                }));
                cx.notify();
            });
        }
    }

    fn cancel(&self, cx: &mut Context<Self>) {
        self.store.update(cx, |s, cx| {
            s.overlays
                .retain(|o| !matches!(o, OverlayLayer::EventForm(_)));
            cx.notify();
        });
    }

    fn trigger_import_ics(&self, cx: &mut Context<Self>) {
        let store = self.store.clone();
        cx.spawn(async move |_this, cx| {
            if let Ok(Some(path)) = crate::desktop::file_dialog::pick_ics_file(cx).await {
                store.update(cx, |s, cx| {
                    s.overlays
                        .retain(|o| !matches!(o, OverlayLayer::EventForm(_)));
                    s.open_ics(path, cx);
                });
            }
        })
        .detach();
    }
}

impl Focusable for EventFormView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for EventFormView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (t, calendars, time_fmt, tz, second_tz) = {
            let s = self.store.read(cx);
            (
                s.tokens.clone(),
                s.calendars.clone(),
                s.time_format,
                s.tz(),
                s.second_timezone.clone(),
            )
        };

        let movable = Self::movable_calendars(&calendars, &self.initial);
        let cal_color = self
            .value
            .calendar_id
            .and_then(|id| calendars.iter().find(|c| c.id == id))
            .and_then(|c| c.color_hex.as_deref())
            .unwrap_or("");
        let cal_rgba = parse_hex_rgba(cal_color, t.accent);

        let provider = self.current_provider(cx);
        let video_choice = Self::video_choice_str(&self.value);
        let video_uri = self
            .value
            .video_call
            .as_ref()
            .and_then(|v| v.uri.clone());

        let zwhen = second_tz.as_deref().and_then(|stz| {
            let (s_ms, e_ms) = preview_span_in(&self.value, &tz)?;
            let sc = zone_clock(s_ms, stz, time_fmt);
            let ec = zone_clock(e_ms, stz, time_fmt);
            (!sc.is_empty() && !ec.is_empty())
                .then(|| format!("{sc}–{ec} {}", zone_abbrev(stz, s_ms)))
        });

        let start_dst = if self.value.is_all_day {
            DstTimeStatus::Valid
        } else {
            self.start_time_field.read(cx).dst_status()
        };
        let end_dst = if self.value.is_all_day {
            DstTimeStatus::Valid
        } else {
            self.end_time_field.read(cx).dst_status()
        };

        let guests = mailable_guests(&self.value, &self.initial);
        let verb = if self.initial.is_edit {
            "Save"
        } else {
            "Create"
        };
        let moving_cal = self.initial.is_edit && self.value.calendar_id != self.initial.calendar_id;
        let show_scope = self.initial.is_edit && self.initial.is_recurring;
        let self_on_event = self.value.guests.iter().any(|g| {
            self.value
                .self_email
                .as_deref()
                .is_some_and(|s| g.email.eq_ignore_ascii_case(s))
        });

        let guest_matches = self.guest_matches(cx);
        let changed = self.value != self.initial;
        let _reach = edit_reach(self.value.is_organizer, self.value.guests_can_modify);

        let card_box = |id: &'static str| {
            div()
                .id(id)
                .p(px(9.0))
                .rounded(px(8.0))
                .bg(Hsla::from(with_alpha(t.text, 0.04)))
                .flex()
                .flex_col()
                .gap(px(8.0))
        };

        let dialog = div()
            .id("event-form-dialog")
            .debug_selector(|| "event-form-dialog".into())
            .track_focus(&self.focus_handle)
            .w(px(360.0))
            .max_h(px(620.0))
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
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                if ev.keystroke.modifiers.secondary(cx)
                    && !ev.keystroke.modifiers.alt
                    && !ev.keystroke.modifiers.shift
                    && ev.keystroke.key == "enter"
                {
                    this.submit(cx);
                    cx.stop_propagation();
                    return;
                }

                let key = ev.keystroke.key.as_str();
                if matches!(key, "down" | "up")
                    && !ev.keystroke.modifiers.secondary(cx)
                    && !ev.keystroke.modifiers.alt
                    && !ev.keystroke.modifiers.control
                {
                    let down = key == "down";
                    let step = |cur: Option<usize>, len: usize| -> Option<usize> {
                        if len == 0 {
                            None
                        } else if down {
                            Some(cur.map_or(0, |i| (i + 1).min(len - 1)))
                        } else {
                            match cur {
                                None | Some(0) => None,
                                Some(i) => Some(i.min(len - 1) - 1),
                            }
                        }
                    };
                    if this.location_input.read(cx).focus_handle(cx).is_focused(window)
                        && !this.place_hits.is_empty()
                    {
                        this.place_hi = step(this.place_hi, this.place_hits.len());
                        cx.notify();
                        cx.stop_propagation();
                        return;
                    }
                    if this.guest_input.read(cx).focus_handle(cx).is_focused(window) {
                        let matches = this.guest_matches(cx);
                        if !matches.is_empty() {
                            this.guest_hi = step(this.guest_hi, matches.len());
                            cx.notify();
                            cx.stop_propagation();
                        }
                    }
                }
            }))
            // Title + Calendar selector
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .w(px(10.0))
                            .h(px(10.0))
                            .flex_none()
                            .rounded(px(999.0))
                            .bg(Hsla::from(cal_rgba)),
                    )
                    .child(div().flex_1().min_w_0().child(self.title_input.clone())),
            )
            .when(!movable.is_empty(), |el| {
                el.child(self.calendar_select.clone())
            })
            // When card
            .child(
                card_box("ef-when-card")
                    .child({
                        let weak = cx.weak_entity();
                        Checkbox::new("ef-allday", self.value.is_all_day, &t)
                            .label("All day")
                            .on_toggle(move |on, _, cx| {
                                let _ = weak.update(cx, |this, cx| {
                                    this.value = toggled_all_day(&this.value, on);
                                    this.clear_error_and_sync(cx);
                                });
                            })
                    })
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(field_lab(
                                        if self.value.is_all_day {
                                            "First day"
                                        } else {
                                            "Date"
                                        },
                                        &t,
                                    ))
                                    .child(self.start_date_field.clone()),
                            )
                            .when(!self.value.is_all_day, |el| {
                                el.child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.0))
                                        .child(field_lab("Start", &t))
                                        .child(self.start_time_field.clone())
                                        .when_some(start_dst.badge_label(), |el, b| {
                                            el.child(
                                                div()
                                                    .text_size(px(10.0))
                                                    .text_color(Hsla::from(t.error))
                                                    .child(b),
                                            )
                                        }),
                                )
                            })
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(field_lab(
                                        if self.value.is_all_day {
                                            "Last day"
                                        } else {
                                            "End date"
                                        },
                                        &t,
                                    ))
                                    .child(self.end_date_field.clone()),
                            )
                            .when(!self.value.is_all_day, |el| {
                                el.child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.0))
                                        .child(field_lab("End", &t))
                                        .child(self.end_time_field.clone())
                                        .when_some(end_dst.badge_label(), |el, b| {
                                            el.child(
                                                div()
                                                    .text_size(px(10.0))
                                                    .text_color(Hsla::from(t.error))
                                                    .child(b),
                                            )
                                        }),
                                )
                            }),
                    )
                    .when_some(zwhen, |el, zw| {
                        el.child(
                            div()
                                .text_size(px(11.0))
                                .text_color(Hsla::from(t.muted))
                                .child(SharedString::from(zw)),
                        )
                    }),
            )
            // Location & Video call card
            .child(
                card_box("ef-where-card")
                    .child(
                        div()
                            .relative()
                            .flex()
                            .flex_col()
                            .gap(px(3.0))
                            .child(field_lab("Location", &t))
                            .child(self.location_input.clone())
                            .when(!self.place_hits.is_empty(), |el| {
                                let hits = self.place_hits.clone();
                                let hi = self.place_hi;
                                el.child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.0))
                                        .p(px(4.0))
                                        .rounded(px(6.0))
                                        .bg(Hsla::from(t.surface))
                                        .border_1()
                                        .border_color(Hsla::from(t.hairline))
                                        .children(hits.into_iter().enumerate().map(|(i, h)| {
                                            let active = hi == Some(i);
                                            let h_click = h.clone();
                                            div()
                                                .id(("ef-place-hit", i))
                                                .px(px(6.0))
                                                .py(px(4.0))
                                                .rounded(px(4.0))
                                                .cursor_pointer()
                                                .when(active, |el| {
                                                    el.bg(Hsla::from(with_alpha(t.text, 0.08)))
                                                })
                                                .hover(|s| {
                                                    s.bg(Hsla::from(with_alpha(t.text, 0.07)))
                                                })
                                                .text_size(px(11.5))
                                                .text_color(Hsla::from(t.text))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.pick_place(&h_click, cx);
                                                }))
                                                .child(SharedString::from(h.label))
                                        })),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(field_lab("Video call", &t))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(div().flex_1().child(self.video_select.clone()))
                                    .when_some(video_uri, |el, uri| {
                                        el.child(
                                            Button::new("ef-open-video", &t)
                                                .label("Open ↗")
                                                .size(ButtonSize::Xs)
                                                .variant(ButtonVariant::Ghost)
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.store.update(cx, |s, _| {
                                                        s.open_link(uri.clone());
                                                    });
                                                })),
                                        )
                                    }),
                            )
                            .when(
                                video_choice == "googleMeet"
                                    && self
                                        .value
                                        .video_call
                                        .as_ref()
                                        .is_some_and(|v| v.uri.is_none()),
                                |el| {
                                    el.child(
                                        div()
                                            .text_size(px(10.0))
                                            .text_color(Hsla::from(t.muted))
                                            .child("A unique Google Meet link will be generated when you save."),
                                    )
                                },
                            )
                            .when(video_choice == "zoom", |el| {
                                el.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(div().flex_1().child(self.zoom_input.clone()))
                                        .child(
                                            Button::new("ef-sched-zoom", &t)
                                                .label("Schedule ↗")
                                                .size(ButtonSize::Xs)
                                                .variant(ButtonVariant::Ghost)
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.store.update(cx, |s, _| {
                                                        s.open_link(
                                                            "https://zoom.us/meeting/schedule"
                                                                .into(),
                                                        );
                                                    });
                                                })),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_size(px(10.0))
                                        .text_color(Hsla::from(t.muted))
                                        .child("Schedule in Zoom, then paste its invite link here."),
                                )
                            })
                            .when(video_choice == "other", |el| {
                                el.child(
                                    div()
                                        .text_size(px(10.0))
                                        .text_color(Hsla::from(t.muted))
                                        .child("This event’s existing video call will be preserved."),
                                )
                            }),
                    ),
            )
            // Reminders card
            .child(
                card_box("ef-notify-card")
                    .child(field_lab("Notify", &t))
                    .children(self.reminder_inputs.iter().enumerate().map(|(idx, (amt, unit))| {
                        let mins = self.value.popup_reminders.get(idx).copied().unwrap_or(15);
                        let _max = reminder_max(reminder_unit_of(mins));
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(Hsla::from(t.muted))
                                    .child("Notify me"),
                            )
                            .child(div().w(px(52.0)).child(amt.clone()))
                            .child(unit.clone())
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(Hsla::from(t.muted))
                                    .child("before"),
                            )
                            .child(
                                div().ml_auto().child(
                                    Button::new(("ef-rem-del", idx), &t)
                                        .label("⊗")
                                        .size(ButtonSize::Xs)
                                        .variant(ButtonVariant::Ghost)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if idx < this.value.popup_reminders.len() {
                                                this.value.popup_reminders.remove(idx);
                                                this.rebuild_reminder_inputs(cx);
                                                this.clear_error_and_sync(cx);
                                            }
                                        })),
                                ),
                            )
                    }))
                    .when(
                        self.value.popup_reminders.len() + self.value.email_reminders.len() < 5,
                        |el| {
                            el.child(
                                Button::new("ef-rem-add", &t)
                                    .label("+ Add notification")
                                    .size(ButtonSize::Xs)
                                    .variant(ButtonVariant::Outline)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.value.popup_reminders.push(15);
                                        this.rebuild_reminder_inputs(cx);
                                        this.clear_error_and_sync(cx);
                                    })),
                            )
                        },
                    )
                    .when(
                        !self.initial.is_edit && self.value.popup_reminders.is_empty(),
                        |el| {
                            el.child(
                                div()
                                    .text_size(px(10.0))
                                    .text_color(Hsla::from(t.muted))
                                    .child("Your calendar’s default reminders apply"),
                            )
                        },
                    ),
            )
            // Show as & Visibility card
            .child(
                div()
                    .p(px(9.0))
                    .rounded(px(8.0))
                    .bg(Hsla::from(with_alpha(t.text, 0.04)))
                    .flex()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(3.0))
                            .child(field_lab("Show as", &t))
                            .child(self.show_as_select.clone()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(3.0))
                            .child(field_lab("Visibility", &t))
                            .child(self.visibility_select.clone()),
                    ),
            )
            // Description card (wrapped TextArea)
            .child(
                card_box("ef-desc-card")
                    .child(field_lab("Description", &t))
                    .child(self.description_area.clone()),
            )
            // Repeat card
            .child(
                card_box("ef-repeat-card")
                    .child(field_lab("Repeat", &t))
                    .child(self.repeat_select.clone())
                    .when(takes_interval(&self.value.repeat), |el| {
                        let (sing, plur) =
                            repeat_interval_unit(&self.value.repeat).unwrap_or(("week", "weeks"));
                        let noun = if self.value.repeat_interval == Some(1) {
                            sing
                        } else {
                            plur
                        };
                        el.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(field_lab("Every", &t))
                                .child(div().w(px(56.0)).child(self.repeat_interval_input.clone()))
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(Hsla::from(t.muted))
                                        .child(noun),
                                ),
                        )
                    })
                    .when(self.value.repeat == "weekly", |el| {
                        el.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(4.0))
                                .child(field_lab("Repeat on", &t))
                                .child(
                                    div().flex().gap(px(4.0)).children(
                                        WeekdayCode::ALL.into_iter().enumerate().map(|(wi, wd)| {
                                            let active = self.value.weekly_days.contains(&wd);
                                            Button::new(("ef-wd", wi), &t)
                                                .label(wd.short())
                                                .size(ButtonSize::Xs)
                                                .active(active)
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.value =
                                                        toggled_weekly_day(&this.value, wd);
                                                    this.start_date_field.update(cx, |df, cx| {
                                                        df.set_value(this.value.date.clone(), cx);
                                                    });
                                                    this.end_date_field.update(cx, |df, cx| {
                                                        df.set_value(
                                                            this.value.end_date.clone(),
                                                            cx,
                                                        );
                                                    });
                                                    this.clear_error_and_sync(cx);
                                                }))
                                        }),
                                    ),
                                ),
                        )
                    })
                    .when(
                        self.value.repeat != "never" && self.value.repeat != CUSTOM_REPEAT,
                        |el| {
                            el.child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.0))
                                    .child(field_lab("Ends", &t))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(6.0))
                                            .child(self.repeat_end_select.clone())
                                            .when(
                                                matches!(
                                                    self.value.repeat_end,
                                                    RepeatEnd::On { .. }
                                                ),
                                                |el| el.child(self.repeat_end_date_field.clone()),
                                            )
                                            .when(
                                                matches!(
                                                    self.value.repeat_end,
                                                    RepeatEnd::After { .. }
                                                ),
                                                |el| {
                                                    el.child(
                                                        div()
                                                            .w(px(56.0))
                                                            .child(self.repeat_end_count_input.clone()),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(px(10.5))
                                                            .text_color(Hsla::from(t.muted))
                                                            .child("occurrences"),
                                                    )
                                                },
                                            ),
                                    ),
                            )
                        },
                    )
                    .when(self.initial.repeat == CUSTOM_REPEAT, |el| {
                        el.child(
                            div()
                                .text_size(px(10.0))
                                .text_color(Hsla::from(t.muted))
                                .child("OmaCal cannot write this rule. Choosing any other option replaces it."),
                        )
                    }),
            )
            // Scope radios on recurring edit
            .when(show_scope, |el| {
                let scopes = [
                    (Scope::This, "This event", moving_cal),
                    (Scope::Following, "This and following", moving_cal),
                    (Scope::All, "All events", false),
                ];
                el.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .children(scopes.into_iter().enumerate().map(|(si, (val, lbl, dis))| {
                            let weak = cx.weak_entity();
                            Radio::new(("ef-scope", si), self.scope == val, &t)
                                .label(lbl)
                                .disabled(dis)
                                .on_select(move |_, cx| {
                                    let _ = weak.update(cx, |this, cx| {
                                        this.scope = val;
                                        cx.notify();
                                    });
                                })
                        }))
                        .when(moving_cal, |el| {
                            el.child(
                                div()
                                    .text_size(px(10.0))
                                    .text_color(Hsla::from(t.muted))
                                    .child("Another calendar was chosen, and a series moves whole: this applies to every occurrence."),
                            )
                        })
                        .when(!moving_cal && self.scope == Scope::All, |el| {
                            el.child(
                                div()
                                    .text_size(px(10.0))
                                    .text_color(Hsla::from(t.muted))
                                    .child("All events shifts the whole series: moving this one from 09:00 to 10:00 moves every occurrence an hour later, earlier ones included. It does not move them all onto this date."),
                            )
                        }),
                )
            })
            // Guests / Attendees card
            .child(
                card_box("ef-guests-card")
                    .child(field_lab(
                        if provider == "caldav" {
                            "Attendees"
                        } else {
                            "Guests"
                        },
                        &t,
                    ))
                    .children(self.value.guests.iter().enumerate().map(|(gi, g)| {
                        let is_self = self
                            .value
                            .self_email
                            .as_deref()
                            .is_some_and(|s| g.email.eq_ignore_ascii_case(s));
                        let is_org =
                            is_organizer_guest(&g.email, self.value.organizer_email.as_deref());
                        let suffix = guest_role_suffix(is_self, is_org);
                        let email_opt = g.email.clone();
                        let email_rem = g.email.clone();
                        let name_inp = (provider == "caldav")
                            .then(|| {
                                self.caldav_name_inputs
                                    .iter()
                                    .find(|(e, _)| e.eq_ignore_ascii_case(&g.email))
                                    .map(|(_, i)| i.clone())
                            })
                            .flatten();
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(11.0))
                                    .text_color(Hsla::from(t.text))
                                    .child(SharedString::from(format!("{}{}", g.email, suffix))),
                            )
                            .when_some(name_inp, |el, inp| {
                                el.child(div().w(px(90.0)).child(inp))
                            })
                            .when(provider != "caldav", |el| {
                                el.when_some(g.display_name.clone(), |el, dn| {
                                    el.child(
                                        div()
                                            .text_size(px(10.5))
                                            .text_color(Hsla::from(t.muted))
                                            .truncate()
                                            .child(SharedString::from(dn)),
                                    )
                                })
                            })
                            .child({
                                let weak = cx.weak_entity();
                                Checkbox::new(("ef-g-opt", gi), g.optional, &t)
                                    .label("Optional")
                                    .on_toggle(move |_, _, cx| {
                                        let _ = weak.update(cx, |this, cx| {
                                            this.value.guests = toggled_guest_optional(
                                                &this.value.guests,
                                                &email_opt,
                                            );
                                            this.clear_error_and_sync(cx);
                                        });
                                    })
                            })
                            .when(
                                removable_guest(&g.email, self.value.organizer_email.as_deref()),
                                |el| {
                                    el.child(
                                        Button::new(("ef-g-rem", gi), &t)
                                            .label("×")
                                            .size(ButtonSize::Xs)
                                            .variant(ButtonVariant::Ghost)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.value.guests =
                                                    remove_guest(&this.value.guests, &email_rem);
                                                this.rebuild_caldav_name_inputs(cx);
                                                this.clear_error_and_sync(cx);
                                            })),
                                    )
                                },
                            )
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(div().flex_1().min_w_0().child(self.guest_input.clone()))
                            .child(
                                Button::new("ef-g-add", &t)
                                    .label("Add")
                                    .size(ButtonSize::Xs)
                                    .variant(ButtonVariant::Outline)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.add_typed_guest(cx);
                                    })),
                            ),
                    )
                    .when(!guest_matches.is_empty(), |el| {
                        let hi = self.guest_hi;
                        el.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .p(px(4.0))
                                .rounded(px(6.0))
                                .bg(Hsla::from(t.surface))
                                .border_1()
                                .border_color(Hsla::from(t.hairline))
                                .children(guest_matches.into_iter().enumerate().map(|(i, p)| {
                                    let active = hi == Some(i);
                                    let label = match &p.display_name {
                                        Some(dn) => format!("{dn} · {}", p.email),
                                        None => p.email.clone(),
                                    };
                                    div()
                                        .id(("ef-guest-hit", i))
                                        .px(px(6.0))
                                        .py(px(4.0))
                                        .rounded(px(4.0))
                                        .cursor_pointer()
                                        .when(active, |el| {
                                            el.bg(Hsla::from(with_alpha(t.text, 0.08)))
                                        })
                                        .hover(|s| s.bg(Hsla::from(with_alpha(t.text, 0.07))))
                                        .text_size(px(11.5))
                                        .text_color(Hsla::from(t.text))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.pick_guest(&p, cx);
                                        }))
                                        .child(SharedString::from(label))
                                })),
                        )
                    })
                    .when(self_on_event, |el| {
                        el.child(
                            div()
                                .text_size(px(10.0))
                                .text_color(Hsla::from(t.muted))
                                .child("Removing yourself takes you off the event. That is not the same as declining — to say you cannot come, use the event's RSVP buttons."),
                        )
                    })
                    .when(provider == "caldav", |el| {
                        el.child(
                            div()
                                .text_size(px(10.0))
                                .text_color(Hsla::from(t.muted))
                                .child("Attendees are recorded on the event. OmaCal does not send invitations; a server that handles scheduling may."),
                        )
                    }),
            )
            .when(guests > 0 && provider == "google", |el| {
                let noun = if guests == 1 { "guest" } else { "guests" };
                el.child(
                    div()
                        .px(px(8.0))
                        .py(px(6.0))
                        .rounded(px(5.0))
                        .bg(Hsla::from(with_alpha(t.text, 0.06)))
                        .text_size(px(10.5))
                        .text_color(Hsla::from(t.text))
                        .child(SharedString::from(format!(
                            "{guests} {noun} can be told by email, or not. {verb} asks."
                        ))),
                )
            })
            .when_some(self.error.clone(), |el, err| {
                el.child(
                    div()
                        .id("event-form-error")
                        .px(px(8.0))
                        .py(px(6.0))
                        .rounded(px(5.0))
                        .bg(Hsla::from(t.error_wash()))
                        .text_size(px(11.0))
                        .text_color(Hsla::from(t.error))
                        .child(SharedString::from(err)),
                )
            })
            // Footer actions
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .mt(px(4.0))
                    .when(!self.initial.is_edit, |el| {
                        el.child(
                            Button::new("ef-import-ics", &t)
                                .label("Import .ics…")
                                .size(ButtonSize::Sm)
                                .variant(ButtonVariant::Ghost)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.trigger_import_ics(cx);
                                })),
                        )
                    })
                    .child(div().flex_1())
                    .child(
                        Button::new("ef-cancel-btn", &t)
                            .label("Cancel")
                            .size(ButtonSize::Sm)
                            .variant(ButtonVariant::Ghost)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.cancel(cx);
                            })),
                    )
                    .child(
                        Button::new("ef-submit-btn", &t)
                            .label(verb)
                            .size(ButtonSize::Sm)
                            .variant(ButtonVariant::Primary)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.submit(cx);
                            })),
                    ),
            );

        div()
            .id("event-form-backdrop")
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    if !changed {
                        this.cancel(cx);
                    }
                    cx.stop_propagation();
                }),
            )
            .child(dialog)
            .into_any_element()
    }
}

fn field_lab(text: &str, t: &crate::ui::theme_gpui::ThemeTokens) -> impl IntoElement {
    div()
        .text_size(px(9.5))
        .text_color(Hsla::from(t.muted))
        .child(SharedString::from(text.to_string()))
}
