use std::collections::HashSet;

use gpui::prelude::FluentBuilder;
use gpui::{
    div, px, App, AppContext, Context, Entity, FocusHandle, Focusable, FontWeight, Hsla,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled, Subscription, Window,
};

use crate::backend::settings::{CalendarGroup, Setting};
use crate::ui::components::{
    Button, ButtonSize, ButtonVariant, Checkbox, ColorPalettePicker, ColorSwatch, TextInput,
};
use crate::ui::logic::format::{
    active_group_index, apply_group_refusal, calendars_by_account, group_chord_label, live_ids,
    shown_ids,
};
use crate::ui::state::CalendarStore;
use crate::ui::theme_gpui::with_alpha;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GroupActionTarget {
    New,
    Rename(usize),
    Delete(usize),
}

pub struct CalendarGroupsPanelView {
    store: Entity<CalendarStore>,
    focus_handle: FocusHandle,
    show_groups: bool,
    group_action: Option<GroupActionTarget>,
    group_input: Entity<TextInput>,
    editing_label_id: Option<i64>,
    label_input: Entity<TextInput>,
    picking_color_id: Option<i64>,
    busy_ids: HashSet<i64>,
    message: Option<(String, bool)>,
    _sub: Subscription,
}

impl CalendarGroupsPanelView {
    pub fn new(
        store: Entity<CalendarStore>,
        show_groups: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        let t = store.read(cx).tokens.clone();
        let group_input = cx.new(|cx| TextInput::new("", "Group name", &t, cx));
        let label_input = cx.new(|cx| TextInput::new("", "Calendar label", &t, cx));

        let mut me = Self {
            store: store.clone(),
            focus_handle: cx.focus_handle(),
            show_groups,
            group_action: None,
            group_input,
            editing_label_id: None,
            label_input,
            picking_color_id: None,
            busy_ids: HashSet::new(),
            message: None,
            _sub: cx.observe(&store, Self::on_store_changed),
        };
        me.rewire_inputs(cx);
        me
    }

    fn rewire_inputs(&mut self, cx: &mut Context<Self>) {
        let t = self.store.read(cx).tokens.clone();
        let weak_g1 = cx.weak_entity();
        let weak_g2 = cx.weak_entity();
        self.group_input = cx.new(|cx| {
            TextInput::new("", "Group name", &t, cx)
                .on_submit(move |_, cx| {
                    let _ = weak_g1.update(cx, |this, cx| this.commit_group_input(cx));
                })
                .on_escape(move |_, cx| {
                    let _ = weak_g2.update(cx, |this, cx| {
                        this.group_action = None;
                        cx.notify();
                    });
                })
        });

        let weak_l1 = cx.weak_entity();
        let weak_l2 = cx.weak_entity();
        self.label_input = cx.new(|cx| {
            TextInput::new("", "Calendar label", &t, cx)
                .on_submit(move |_, cx| {
                    let _ = weak_l1.update(cx, |this, cx| this.save_calendar_label(false, cx));
                })
                .on_escape(move |_, cx| {
                    let _ = weak_l2.update(cx, |this, cx| {
                        this.editing_label_id = None;
                        cx.notify();
                    });
                })
        });
    }

    fn on_store_changed(&mut self, store: Entity<CalendarStore>, cx: &mut Context<Self>) {
        let t = store.read(cx).tokens.clone();
        self.group_input
            .update(cx, |i, cx| i.set_tokens(t.clone(), cx));
        self.label_input.update(cx, |i, cx| i.set_tokens(t, cx));
        self.busy_ids.clear();
        cx.notify();
    }

    fn start_new_group(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.group_action = Some(GroupActionTarget::New);
        self.message = None;
        self.group_input.update(cx, |i, cx| {
            i.set_value("", cx);
            i.focus(window, cx);
        });
        cx.notify();
    }

    fn start_rename_group(
        &mut self,
        idx: usize,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.group_action = Some(GroupActionTarget::Rename(idx));
        self.message = None;
        self.group_input.update(cx, |i, cx| {
            i.set_value(name.to_string(), cx);
            i.select_all(cx);
            i.focus(window, cx);
        });
        cx.notify();
    }

    fn commit_group_input(&mut self, cx: &mut Context<Self>) {
        let name = self.group_input.read(cx).value().trim().to_string();
        if name.is_empty() {
            return;
        }
        let target = self.group_action;
        self.group_action = None;
        self.store.update(cx, |s, cx| {
            let shown = shown_ids(&s.calendars);
            let mut next = s.calendar_groups.clone();
            match target {
                Some(GroupActionTarget::New) => {
                    if !shown.is_empty() {
                        next.push(CalendarGroup {
                            name,
                            calendar_ids: shown,
                        });
                    }
                }
                Some(GroupActionTarget::Rename(idx)) => {
                    if let Some(g) = next.get_mut(idx) {
                        g.name = name;
                    }
                }
                _ => return,
            }
            s.calendar_groups = next.clone();
            s.set_setting(Setting::CalendarGroups(next), cx);
            cx.notify();
        });
    }

    fn apply_group(&mut self, idx: usize, cx: &mut Context<Self>) {
        self.store.update(cx, |s, cx| {
            let Some(group) = s.calendar_groups.get(idx).cloned() else {
                return;
            };
            if let Some(msg) = apply_group_refusal(&group, &s.calendars) {
                self.message = Some((msg.to_string(), true));
                cx.notify();
                return;
            }
            let ids = live_ids(&group, &s.calendars);
            s.set_calendars_shown(ids, cx);
        });
    }

    fn update_group_to_shown(&mut self, idx: usize, cx: &mut Context<Self>) {
        self.store.update(cx, |s, cx| {
            let shown = shown_ids(&s.calendars);
            if shown.is_empty() {
                return;
            }
            let mut next = s.calendar_groups.clone();
            if let Some(g) = next.get_mut(idx) {
                g.calendar_ids = shown;
            }
            s.calendar_groups = next.clone();
            s.set_setting(Setting::CalendarGroups(next), cx);
            cx.notify();
        });
    }

    fn delete_group(&mut self, idx: usize, cx: &mut Context<Self>) {
        self.group_action = None;
        self.store.update(cx, |s, cx| {
            let mut next = s.calendar_groups.clone();
            if idx < next.len() {
                next.remove(idx);
                s.calendar_groups = next.clone();
                s.set_setting(Setting::CalendarGroups(next), cx);
                cx.notify();
            }
        });
    }

    fn save_calendar_label(&mut self, reset: bool, cx: &mut Context<Self>) {
        let Some(cal_id) = self.editing_label_id else {
            return;
        };
        let label = if reset {
            None
        } else {
            let t = self.label_input.read(cx).value().trim().to_string();
            (!t.is_empty()).then_some(t)
        };
        self.editing_label_id = None;
        self.store.update(cx, |s, cx| {
            s.set_calendar_label(cal_id, label, cx);
        });
        cx.notify();
    }
}

impl Focusable for CalendarGroupsPanelView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for CalendarGroupsPanelView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (t, calendars, groups) = {
            let s = self.store.read(cx);
            (
                s.tokens.clone(),
                s.calendars.clone(),
                s.calendar_groups.clone(),
            )
        };

        let active_group = active_group_index(&groups, &calendars);
        let shown = shown_ids(&calendars);
        let nothing_shown = shown.is_empty();
        let tickable: Vec<_> = calendars.iter().filter(|c| c.sync_enabled).collect();
        let all_shown = !tickable.is_empty() && tickable.iter().all(|c| c.selected);
        let tickable_ids: Vec<i64> = tickable.iter().map(|c| c.id).collect();
        let acct_groups = calendars_by_account(&calendars);

        div()
            .id("calendar-groups-panel")
            .track_focus(&self.focus_handle)
            .flex()
            .flex_col()
            .gap(px(4.0))
            // Saved calendar groups section
            .when(self.show_groups, |el| {
                el.children(groups.iter().enumerate().map(|(gi, grp)| {
                    let is_active = active_group == Some(gi);
                    let is_renaming = self.group_action == Some(GroupActionTarget::Rename(gi));
                    let is_deleting = self.group_action == Some(GroupActionTarget::Delete(gi));
                    let gname = grp.name.clone();
                    let gname_ren = grp.name.clone();
                    let chord = group_chord_label(gi);

                    div()
                        .id(("cg-row", gi))
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .when(is_renaming, |el| {
                            el.child(div().flex_1().min_w_0().child(self.group_input.clone()))
                                .child(
                                    Button::new(("cg-ren-save", gi), &t)
                                        .label("Save")
                                        .size(ButtonSize::Xs)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.commit_group_input(cx);
                                        })),
                                )
                                .child(
                                    Button::new(("cg-ren-cancel", gi), &t)
                                        .label("Cancel")
                                        .size(ButtonSize::Xs)
                                        .variant(ButtonVariant::Ghost)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.group_action = None;
                                            cx.notify();
                                        })),
                                )
                        })
                        .when(is_deleting, |el| {
                            el.child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(12.0))
                                    .text_color(Hsla::from(t.text))
                                    .child(SharedString::from(format!("Delete “{gname}”?"))),
                            )
                            .child(
                                Button::new(("cg-del-yes", gi), &t)
                                    .label("Delete")
                                    .size(ButtonSize::Xs)
                                    .variant(ButtonVariant::Danger)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.delete_group(gi, cx);
                                    })),
                            )
                            .child(
                                Button::new(("cg-del-no", gi), &t)
                                    .label("Cancel")
                                    .size(ButtonSize::Xs)
                                    .variant(ButtonVariant::Ghost)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.group_action = None;
                                        cx.notify();
                                    })),
                            )
                        })
                        .when(!is_renaming && !is_deleting, |el| {
                            el.child(
                                div()
                                    .id(("cg-pick", gi))
                                    .flex_1()
                                    .min_w_0()
                                    .px(px(6.0))
                                    .py(px(4.0))
                                    .rounded(px(6.0))
                                    .cursor_pointer()
                                    .when(is_active, |el| {
                                        el.bg(Hsla::from(with_alpha(t.accent, 0.14)))
                                    })
                                    .hover(|s| s.bg(Hsla::from(with_alpha(t.text, 0.07))))
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.apply_group(gi, cx);
                                    }))
                                    .child(
                                        div()
                                            .w(px(12.0))
                                            .text_size(px(11.0))
                                            .text_color(Hsla::from(t.accent))
                                            .child(if is_active { "✓" } else { "" }),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(px(12.0))
                                            .font_weight(if is_active {
                                                FontWeight::SEMIBOLD
                                            } else {
                                                FontWeight::NORMAL
                                            })
                                            .text_color(Hsla::from(t.text))
                                            .child(SharedString::from(gname)),
                                    )
                                    .when_some(chord, |el, ch| {
                                        el.child(
                                            div()
                                                .text_size(px(11.0))
                                                .text_color(Hsla::from(t.muted))
                                                .child(SharedString::from(ch)),
                                        )
                                    }),
                            )
                            .child(
                                Button::new(("cg-ren", gi), &t)
                                    .label("✎")
                                    .size(ButtonSize::Xs)
                                    .variant(ButtonVariant::Ghost)
                                    .on_click(cx.listener(move |this, _, w, cx| {
                                        this.start_rename_group(gi, &gname_ren, w, cx);
                                    })),
                            )
                            .child(
                                Button::new(("cg-upd", gi), &t)
                                    .label("⟳")
                                    .size(ButtonSize::Xs)
                                    .variant(ButtonVariant::Ghost)
                                    .disabled(nothing_shown)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.update_group_to_shown(gi, cx);
                                    })),
                            )
                            .child(
                                Button::new(("cg-del", gi), &t)
                                    .label("✕")
                                    .size(ButtonSize::Xs)
                                    .variant(ButtonVariant::Ghost)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.group_action = Some(GroupActionTarget::Delete(gi));
                                        cx.notify();
                                    })),
                            )
                        })
                }))
            })
            // Calendars list header if groups exist
            .when(self.show_groups && !groups.is_empty(), |el| {
                el.child(
                    div()
                        .mt(px(4.0))
                        .pt(px(6.0))
                        .border_t_1()
                        .border_color(Hsla::from(t.hairline))
                        .px(px(6.0))
                        .text_size(px(10.5))
                        .text_color(Hsla::from(t.muted))
                        .child("Calendars"),
                )
            })
            // Show all / Hide all
            .when(tickable.len() > 1, |el| {
                el.child(
                    div()
                        .px(px(6.0))
                        .pb(px(6.0))
                        .mb(px(2.0))
                        .border_b_1()
                        .border_color(Hsla::from(t.hairline))
                        .child({
                            let weak = cx.weak_entity();
                            Checkbox::new("cal-list-all", all_shown, &t)
                                .label(if all_shown { "Hide all" } else { "Show all" })
                                .on_toggle(move |_, _, cx| {
                                    let ids = if all_shown {
                                        Vec::new()
                                    } else {
                                        tickable_ids.clone()
                                    };
                                    let _ = weak.update(cx, |this, cx| {
                                        this.store.update(cx, |s, cx| {
                                            s.set_calendars_shown(ids, cx);
                                        });
                                    });
                                })
                        }),
                )
            })
            // Account-grouped calendar rows
            .children(acct_groups.into_iter().map(|ag| {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .px(px(6.0))
                            .pt(px(6.0))
                            .pb(px(3.0))
                            .text_size(px(10.5))
                            .text_color(Hsla::from(t.muted))
                            .child(SharedString::from(ag.label)),
                    )
                    .children(ag.calendars.into_iter().map(|c| {
                        let cid = c.id;
                        let is_busy = self.busy_ids.contains(&cid);
                        let is_editing_lbl = self.editing_label_id == Some(cid);
                        let is_picking_col = self.picking_color_id == Some(cid);
                        let summary_for_lbl = c.label_override.clone().unwrap_or_else(|| c.summary.clone());
                        let has_override = c.label_override.is_some();
                        let provider_name = if c.provider_summary.is_empty() {
                            c.summary.clone()
                        } else {
                            c.provider_summary.clone()
                        };

                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .id(("cal-row", cid as u64))
                                    .px(px(6.0))
                                    .py(px(3.0))
                                    .rounded(px(5.0))
                                    .hover(|s| s.bg(Hsla::from(with_alpha(t.text, 0.05))))
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child({
                                        let weak = cx.weak_entity();
                                        Checkbox::new(("cal-sel", cid as u64), c.selected, &t)
                                            .disabled(!c.sync_enabled || is_busy)
                                            .on_toggle(move |next, _, cx| {
                                                let _ = weak.update(cx, |this, cx| {
                                                    this.busy_ids.insert(cid);
                                                    this.store.update(cx, |s, cx| {
                                                        s.set_calendar_selected(cid, next, cx);
                                                    });
                                                });
                                            })
                                    })
                                    .child(ColorSwatch::from_hex(c.color_hex.as_deref(), &t).size_px(8.0).square(true))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(px(12.5))
                                            .text_color(Hsla::from(t.text))
                                            .when(!c.sync_enabled, |el| el.opacity(0.45))
                                            .child(SharedString::from(c.summary)),
                                    )
                                    .child(
                                        Button::new(("cal-lbl-btn", cid as u64), &t)
                                            .label("Label…")
                                            .size(ButtonSize::Xs)
                                            .variant(ButtonVariant::Ghost)
                                            .disabled(is_busy)
                                            .on_click(cx.listener(move |this, _, w, cx| {
                                                this.editing_label_id = Some(cid);
                                                this.label_input.update(cx, |inp, cx| {
                                                    inp.set_value(summary_for_lbl.clone(), cx);
                                                    inp.focus(w, cx);
                                                });
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        div()
                                            .id(("cal-swatch-btn", cid as u64))
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.picking_color_id = if this.picking_color_id == Some(cid) {
                                                    None
                                                } else {
                                                    Some(cid)
                                                };
                                                cx.notify();
                                            }))
                                            .child(
                                                ColorSwatch::from_hex(c.color_hex.as_deref(), &t)
                                                    .size_px(14.0)
                                                    .square(true),
                                            ),
                                    )
                                    .child(
                                        Button::new(("cal-sync-btn", cid as u64), &t)
                                            .label(if c.sync_enabled { "Remove" } else { "Add" })
                                            .size(ButtonSize::Xs)
                                            .variant(ButtonVariant::Outline)
                                            .disabled(is_busy)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                let next = !c.sync_enabled;
                                                this.busy_ids.insert(cid);
                                                this.store.update(cx, |s, cx| {
                                                    s.set_calendar_sync(cid, next, cx);
                                                });
                                            })),
                                    ),
                            )
                            .when(is_editing_lbl, |el| {
                                el.child(
                                    div()
                                        .mx(px(6.0))
                                        .my(px(4.0))
                                        .p(px(6.0))
                                        .rounded(px(6.0))
                                        .bg(Hsla::from(with_alpha(t.text, 0.04)))
                                        .flex()
                                        .flex_col()
                                        .gap(px(6.0))
                                        .child(self.label_input.clone())
                                        .child(
                                            div()
                                                .flex()
                                                .flex_wrap()
                                                .gap(px(6.0))
                                                .child(
                                                    Button::new(("cal-lbl-save", cid as u64), &t)
                                                        .label("Save label")
                                                        .size(ButtonSize::Xs)
                                                        .on_click(cx.listener(|this, _, _, cx| {
                                                            this.save_calendar_label(false, cx);
                                                        })),
                                                )
                                                .child(
                                                    Button::new(("cal-lbl-reset", cid as u64), &t)
                                                        .label("Use provider name")
                                                        .size(ButtonSize::Xs)
                                                        .disabled(!has_override)
                                                        .on_click(cx.listener(|this, _, _, cx| {
                                                            this.save_calendar_label(true, cx);
                                                        })),
                                                )
                                                .child(
                                                    Button::new(("cal-lbl-cancel", cid as u64), &t)
                                                        .label("Cancel")
                                                        .size(ButtonSize::Xs)
                                                        .variant(ButtonVariant::Ghost)
                                                        .on_click(cx.listener(|this, _, _, cx| {
                                                            this.editing_label_id = None;
                                                            cx.notify();
                                                        })),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(10.5))
                                                .text_color(Hsla::from(t.muted))
                                                .child(SharedString::from(format!(
                                                    "Only in OmaCal. Provider name: {provider_name}"
                                                ))),
                                        ),
                                )
                            })
                            .when(is_picking_col, |el| {
                                el.child(
                                    div()
                                        .px(px(6.0))
                                        .py(px(6.0))
                                        .child({
                                            let weak = cx.weak_entity();
                                            ColorPalettePicker::new(
                                                ("cal-col-pick", cid as u64),
                                                c.color_override.clone(),
                                                &t,
                                            )
                                            .on_pick(move |hex, _, cx| {
                                                let _ = weak.update(cx, |this, cx| {
                                                    this.picking_color_id = None;
                                                    this.store.update(cx, |s, cx| {
                                                        s.set_calendar_color(cid, hex, cx);
                                                    });
                                                });
                                            })
                                        }),
                                )
                            })
                    }))
            }))
            .when_some(self.message.clone(), |el, (msg, is_err)| {
                el.child(
                    div()
                        .mx(px(6.0))
                        .mt(px(4.0))
                        .p(px(6.0))
                        .rounded(px(5.0))
                        .bg(Hsla::from(if is_err {
                            t.error_wash()
                        } else {
                            with_alpha(t.text, 0.06)
                        }))
                        .text_size(px(11.0))
                        .text_color(Hsla::from(if is_err { t.error } else { t.muted }))
                        .child(SharedString::from(msg)),
                )
            })
            .child(
                div()
                    .mx(px(6.0))
                    .my(px(4.0))
                    .text_size(px(10.5))
                    .text_color(Hsla::from(t.muted))
                    .child("Unticking hides a calendar. Removing stops syncing it and deletes its local events; you can add it back."),
            )
            // Save current as group footer
            .when(self.show_groups, |el| {
                el.child(
                    div()
                        .pt(px(6.0))
                        .mt(px(2.0))
                        .border_t_1()
                        .border_color(Hsla::from(t.hairline))
                        .when(self.group_action != Some(GroupActionTarget::New), |el| {
                            el.child(
                                Button::new("cg-save-current", &t)
                                    .label("Save current as group…")
                                    .size(ButtonSize::Xs)
                                    .variant(ButtonVariant::Ghost)
                                    .disabled(nothing_shown)
                                    .on_click(cx.listener(|this, _, w, cx| {
                                        this.start_new_group(w, cx);
                                    })),
                            )
                        })
                        .when(self.group_action == Some(GroupActionTarget::New), |el| {
                            el.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .child(div().flex_1().min_w_0().child(self.group_input.clone()))
                                    .child(
                                        Button::new("cg-new-save", &t)
                                            .label("Save")
                                            .size(ButtonSize::Xs)
                                            .disabled(nothing_shown)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.commit_group_input(cx);
                                            })),
                                    )
                                    .child(
                                        Button::new("cg-new-cancel", &t)
                                            .label("Cancel")
                                            .size(ButtonSize::Xs)
                                            .variant(ButtonVariant::Ghost)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.group_action = None;
                                                cx.notify();
                                            })),
                                    ),
                            )
                        })
                        .when(
                            nothing_shown
                                && (self.group_action == Some(GroupActionTarget::New)
                                    || !groups.is_empty()),
                            |el| {
                                el.child(
                                    div()
                                        .px(px(6.0))
                                        .pt(px(4.0))
                                        .text_size(px(11.0))
                                        .text_color(Hsla::from(t.muted))
                                        .child("Show at least one calendar to save a group."),
                                )
                            },
                        ),
                )
            })
    }
}
