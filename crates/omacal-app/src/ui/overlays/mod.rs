pub mod calendar_groups;
pub mod calendar_popover;
pub mod command_palette;
pub mod delete_confirm;
pub mod event_form;
pub mod event_popover;
pub mod import_panel;
pub mod invite_tray;
pub mod login_prompt;
pub mod move_confirm;
pub mod proposal_panel;
pub mod quick_event;
pub mod save_confirm;
pub mod search_overlay;
pub mod shortcut_sheet;
pub mod toast;
pub mod weather_popover;

pub use login_prompt::render_login_prompt;
pub use toast::{render_toasts, schedule_toast_timers, ToastUiState};

use gpui::{
    deferred, div, px, AnyElement, App, AppContext, Entity, FocusHandle, Focusable, FontWeight,
    Hsla, InteractiveElement, IntoElement, MouseButton, ParentElement, SharedString, Styled, Window,
};

use crate::ui::components::{Button, ButtonSize, ButtonVariant};
use crate::ui::logic::drag::Rect;
use crate::ui::state::{CalendarStore, OverlayLayer};
use crate::ui::theme_gpui::with_alpha;

use calendar_popover::CalendarPopoverView;
use command_palette::{CommandPaletteView, PaletteDispatchFn};
use delete_confirm::DeleteConfirmView;
use event_form::EventFormView;
use event_popover::EventPopoverView;
use import_panel::ImportPanelView;
use invite_tray::InviteTrayView;
use move_confirm::MoveConfirmView;
use proposal_panel::render_proposal_panel;
use quick_event::QuickEventModalView;
use save_confirm::SaveConfirmView;
use search_overlay::SearchOverlayView;
use shortcut_sheet::render_shortcut_sheet;
use weather_popover::render_weather_popover;

pub fn drag_rect_fallback(window: &Window) -> Rect {
    let vp = window.viewport_size();
    Rect {
        top: f32::from(vp.height) as f64 * 0.3,
        left: f32::from(vp.width) as f64 * 0.4,
        width: 140.0,
        height: 28.0,
    }
}

pub fn keystroke_code_guess(key: &str) -> String {
    if key.len() == 1 {
        let ch = key.chars().next().unwrap();
        if ch.is_ascii_alphabetic() {
            return format!("Key{}", ch.to_ascii_uppercase());
        }
        if ch.is_ascii_digit() {
            return format!("Digit{ch}");
        }
    }
    String::new()
}

#[derive(Default)]
pub struct OverlayHost {
    save_confirm: Option<Entity<SaveConfirmView>>,
    move_confirm: Option<Entity<MoveConfirmView>>,
    delete_confirm: Option<Entity<DeleteConfirmView>>,
    event_popover: Option<Entity<EventPopoverView>>,
    event_form: Option<(String, Entity<EventFormView>)>,
    quick_event: Option<((i64, i64), Entity<QuickEventModalView>)>,
    search_overlay: Option<Entity<SearchOverlayView>>,
    command_palette: Option<Entity<CommandPaletteView>>,
    invite_tray: Option<Entity<InviteTrayView>>,
    calendar_popover: Option<Entity<CalendarPopoverView>>,
    group_switcher: Option<Entity<CalendarPopoverView>>,
    import_panel: Option<(String, Entity<ImportPanelView>)>,
}

impl OverlayHost {
    pub fn render(
        &mut self,
        store: &Entity<CalendarStore>,
        app_focus: &FocusHandle,
        on_palette_action: &PaletteDispatchFn,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let (overlays, t) = {
            let snap = store.read(cx);
            (snap.overlays.clone(), snap.tokens.clone())
        };

        let mut has_save = false;
        let mut has_move = false;
        let mut has_delete = false;
        let mut pop_state = None;
        let mut form_req = None;
        let mut qe_key = None;
        let mut has_search = false;
        let mut has_palette = false;
        let mut has_invite = false;
        let mut has_cal_pop = false;
        let mut has_grp_sw = false;
        let mut import_path = None;

        for layer in &overlays {
            match layer {
                OverlayLayer::SaveConfirm(_) => has_save = true,
                OverlayLayer::MoveConfirm(_) => has_move = true,
                OverlayLayer::DeleteConfirm(_) => has_delete = true,
                OverlayLayer::EventPopover(p) => pop_state = Some(p.clone()),
                OverlayLayer::EventForm(r) => form_req = Some(r.clone()),
                OverlayLayer::QuickEventModal {
                    now_ms,
                    anchor_day_ms,
                } => qe_key = Some((*now_ms, *anchor_day_ms)),
                OverlayLayer::SearchOverlay => has_search = true,
                OverlayLayer::CommandPalette => has_palette = true,
                OverlayLayer::InviteTray => has_invite = true,
                OverlayLayer::CalendarPopover => has_cal_pop = true,
                OverlayLayer::CalendarGroupSwitcher => has_grp_sw = true,
                OverlayLayer::ImportPanel { path } => import_path = Some(path.clone()),
                _ => {}
            }
        }

        let mut any_closed = false;
        if !has_save && self.save_confirm.take().is_some() {
            any_closed = true;
        }
        if !has_move && self.move_confirm.take().is_some() {
            any_closed = true;
        }
        if !has_delete && self.delete_confirm.take().is_some() {
            any_closed = true;
        }
        if pop_state.is_none() && self.event_popover.take().is_some() {
            any_closed = true;
        }
        if form_req.is_none() && self.event_form.take().is_some() {
            any_closed = true;
        }
        if qe_key.is_none() && self.quick_event.take().is_some() {
            any_closed = true;
        }
        if !has_search && self.search_overlay.take().is_some() {
            any_closed = true;
        }
        if !has_palette && self.command_palette.take().is_some() {
            any_closed = true;
        }
        if !has_invite && self.invite_tray.take().is_some() {
            any_closed = true;
        }
        if !has_cal_pop && self.calendar_popover.take().is_some() {
            any_closed = true;
        }
        if !has_grp_sw && self.group_switcher.take().is_some() {
            any_closed = true;
        }
        if import_path.is_none() && self.import_panel.take().is_some() {
            any_closed = true;
        }

        if any_closed {
            let next_focus = self
                .save_confirm
                .as_ref()
                .map(|e| e.read(cx).focus_handle(cx))
                .or_else(|| self.move_confirm.as_ref().map(|e| e.read(cx).focus_handle(cx)))
                .or_else(|| self.delete_confirm.as_ref().map(|e| e.read(cx).focus_handle(cx)))
                .or_else(|| self.quick_event.as_ref().map(|(_, e)| e.read(cx).focus_handle(cx)))
                .or_else(|| self.search_overlay.as_ref().map(|e| e.read(cx).focus_handle(cx)))
                .or_else(|| self.command_palette.as_ref().map(|e| e.read(cx).focus_handle(cx)))
                .or_else(|| self.event_form.as_ref().map(|(_, e)| e.read(cx).focus_handle(cx)))
                .or_else(|| self.event_popover.as_ref().map(|e| e.read(cx).focus_handle(cx)))
                .or_else(|| self.calendar_popover.as_ref().map(|e| e.read(cx).focus_handle(cx)))
                .or_else(|| self.group_switcher.as_ref().map(|e| e.read(cx).focus_handle(cx)))
                .or_else(|| self.invite_tray.as_ref().map(|e| e.read(cx).focus_handle(cx)))
                .or_else(|| self.import_panel.as_ref().map(|(_, e)| e.read(cx).focus_handle(cx)));
            if let Some(fh) = next_focus {
                fh.focus(window, cx);
            } else {
                app_focus.focus(window, cx);
            }
        }

        let mut non_menu: Vec<(usize, OverlayLayer)> = overlays
            .into_iter()
            .enumerate()
            .filter(|(_, o)| !matches!(o, OverlayLayer::HamburgerMenu))
            .collect();
        non_menu.sort_by_key(|(_, o)| o.escape_rank());

        if non_menu.is_empty() {
            return div().into_any_element();
        }

        let mut rendered = Vec::with_capacity(non_menu.len());
        for (idx, layer) in non_menu {
            let rank = layer.escape_rank() as usize;
            let el: AnyElement = match layer {
                OverlayLayer::SaveConfirm(_) => {
                    let ent = self
                        .save_confirm
                        .get_or_insert_with(|| cx.new(|cx| SaveConfirmView::new(store.clone(), cx)))
                        .clone();
                    ent.into_any_element()
                }
                OverlayLayer::MoveConfirm(_) => {
                    let ent = self
                        .move_confirm
                        .get_or_insert_with(|| cx.new(|cx| MoveConfirmView::new(store.clone(), cx)))
                        .clone();
                    ent.into_any_element()
                }
                OverlayLayer::DeleteConfirm(_) => {
                    let ent = self
                        .delete_confirm
                        .get_or_insert_with(|| {
                            cx.new(|cx| DeleteConfirmView::new(store.clone(), cx))
                        })
                        .clone();
                    ent.into_any_element()
                }
                OverlayLayer::EventForm(req) => {
                    let key = format!(
                        "{:?}:{}:{}:{}:{}",
                        req.editing.as_ref().map(|e| (e.detail.id, e.start_ms)),
                        req.initial.is_edit,
                        req.initial.date,
                        req.initial.start,
                        req.initial.title
                    );
                    let need_new = self
                        .event_form
                        .as_ref()
                        .is_none_or(|(k, _)| k != &key);
                    if need_new {
                        let ent = cx.new(|cx| EventFormView::new(store.clone(), &req, window, cx));
                        self.event_form = Some((key, ent));
                    }
                    self.event_form.as_ref().unwrap().1.clone().into_any_element()
                }
                OverlayLayer::EventPopover(pop) => {
                    let need_new = self
                        .event_popover
                        .as_ref()
                        .is_none_or(|e| !e.read(cx).matches(&pop));
                    if need_new {
                        let ent =
                            cx.new(|cx| EventPopoverView::new(store.clone(), &pop, window, cx));
                        self.event_popover = Some(ent);
                    }
                    self.event_popover.as_ref().unwrap().clone().into_any_element()
                }
                OverlayLayer::QuickEventModal {
                    now_ms,
                    anchor_day_ms,
                } => {
                    let key = (now_ms, anchor_day_ms);
                    let need_new = self.quick_event.as_ref().is_none_or(|(k, _)| *k != key);
                    if need_new {
                        let ent = cx.new(|cx| {
                            QuickEventModalView::new(
                                store.clone(),
                                now_ms,
                                anchor_day_ms,
                                window,
                                cx,
                            )
                        });
                        self.quick_event = Some((key, ent));
                    }
                    self.quick_event.as_ref().unwrap().1.clone().into_any_element()
                }
                OverlayLayer::ImportPanel { path } => {
                    let need_new = self
                        .import_panel
                        .as_ref()
                        .is_none_or(|(p, _)| p != &path);
                    if need_new {
                        let path_key = path.clone();
                        let ent =
                            cx.new(|cx| ImportPanelView::new(store.clone(), path, window, cx));
                        self.import_panel = Some((path_key, ent));
                    }
                    // Ensure key matches path
                    let ent = self.import_panel.as_ref().unwrap().1.clone();
                    ent.into_any_element()
                }
                OverlayLayer::ProposalPanel(prop) => {
                    render_proposal_panel(store, &prop, window, cx).into_any_element()
                }
                OverlayLayer::SearchOverlay => {
                    let ent = self
                        .search_overlay
                        .get_or_insert_with(|| {
                            cx.new(|cx| SearchOverlayView::new(store.clone(), window, cx))
                        })
                        .clone();
                    ent.into_any_element()
                }
                OverlayLayer::CommandPalette => {
                    let ent = self
                        .command_palette
                        .get_or_insert_with(|| {
                            cx.new(|cx| {
                                CommandPaletteView::new(
                                    store.clone(),
                                    on_palette_action.clone(),
                                    window,
                                    cx,
                                )
                            })
                        })
                        .clone();
                    ent.into_any_element()
                }
                OverlayLayer::SettingsModal(tab) => {
                    let s_close = store.clone();
                    let s_btn = store.clone();
                    let modal = div()
                        .id(("overlay-settings-slot", idx))
                        .min_w(px(360.0))
                        .max_w(px(520.0))
                        .p(px(16.0))
                        .rounded(px(10.0))
                        .bg(Hsla::from(t.surface))
                        .border_1()
                        .border_color(Hsla::from(t.hairline))
                        .flex()
                        .flex_col()
                        .gap(px(10.0))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .text_size(t.scale.px(14.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(Hsla::from(t.text))
                                        .child(SharedString::from(format!("Settings — {tab:?}"))),
                                )
                                .child(
                                    Button::new("settings-slot-close", &t)
                                        .label("×")
                                        .variant(ButtonVariant::Ghost)
                                        .size(ButtonSize::Xs)
                                        .on_click(move |_, _, cx| {
                                            s_btn.update(cx, |s, cx| {
                                                s.pop_top_overlay();
                                                cx.notify();
                                            });
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(12.5))
                                .text_color(Hsla::from(t.muted))
                                .child("Settings modal slot (M6)."),
                        );

                    div()
                        .id(("settings-slot-backdrop", idx))
                        .absolute()
                        .inset_0()
                        .bg(Hsla::from(with_alpha(
                            gpui::Rgba {
                                r: 0.0,
                                g: 0.0,
                                b: 0.0,
                                a: 1.0,
                            },
                            0.28,
                        )))
                        .flex()
                        .items_center()
                        .justify_center()
                        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                            s_close.update(cx, |s, cx| {
                                s.pop_top_overlay();
                                cx.notify();
                            });
                        })
                        .child(modal)
                        .into_any_element()
                }
                OverlayLayer::ShortcutSheet => {
                    render_shortcut_sheet(store, window, cx).into_any_element()
                }
                OverlayLayer::CalendarPopover => {
                    let ent = self
                        .calendar_popover
                        .get_or_insert_with(|| {
                            cx.new(|cx| CalendarPopoverView::new(store.clone(), "Calendars", cx))
                        })
                        .clone();
                    ent.into_any_element()
                }
                OverlayLayer::CalendarGroupSwitcher => {
                    let ent = self
                        .group_switcher
                        .get_or_insert_with(|| {
                            cx.new(|cx| {
                                CalendarPopoverView::new(store.clone(), "Calendar groups", cx)
                            })
                        })
                        .clone();
                    ent.into_any_element()
                }
                OverlayLayer::InviteTray => {
                    let ent = self
                        .invite_tray
                        .get_or_insert_with(|| cx.new(|cx| InviteTrayView::new(store.clone(), cx)))
                        .clone();
                    ent.into_any_element()
                }
                OverlayLayer::WeatherPopover(wp) => {
                    render_weather_popover(store, &wp, window, cx).into_any_element()
                }
                OverlayLayer::HamburgerMenu => unreachable!(),
            };
            rendered.push(deferred(el).with_priority(rank + 2));
        }

        div()
            .id("overlay-host-root")
            .absolute()
            .inset_0()
            .children(rendered)
            .into_any_element()
    }
}
