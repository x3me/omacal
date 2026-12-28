use std::ops::Range;
use std::rc::Rc;

use gpui::{
    div, px, App, ClipboardItem, Context, FocusHandle, Focusable, HighlightStyle, Hsla,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement, Render, SharedString, Styled, StyledText, TextLayout, UnderlineStyle,
    Window,
};

use crate::ui::theme_gpui::{with_alpha, ThemeTokens};

use super::text_input::{clamp_to_char_boundary, word_bounds_at};

type LinkClickHandler = Rc<dyn Fn(&str, &mut Window, &mut App)>;

/// Read-only selectable and copyable wrapped text block (for EventPopover details/description).
pub struct SelectableText {
    text: String,
    links: Vec<(Range<usize>, String)>,
    selected_range: Range<usize>,
    selection_reversed: bool,
    selecting: bool,
    last_layout: TextLayout,
    focus_handle: FocusHandle,
    tokens: ThemeTokens,
    on_link_click: Option<LinkClickHandler>,
}

impl SelectableText {
    pub fn new(text: impl Into<String>, tokens: &ThemeTokens, cx: &mut Context<Self>) -> Self {
        Self {
            text: text.into(),
            links: Vec::new(),
            selected_range: 0..0,
            selection_reversed: false,
            selecting: false,
            last_layout: TextLayout::default(),
            focus_handle: cx.focus_handle(),
            tokens: tokens.clone(),
            on_link_click: None,
        }
    }

    pub fn with_links(mut self, links: Vec<(Range<usize>, String)>) -> Self {
        self.links = links;
        self
    }

    pub fn on_link_click(
        mut self,
        handler: impl Fn(&str, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_link_click = Some(Rc::new(handler));
        self
    }

    pub fn set_tokens(&mut self, tokens: ThemeTokens, cx: &mut Context<Self>) {
        self.tokens = tokens;
        cx.notify();
    }

    pub fn set_text(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        self.text = text.into();
        self.selected_range = 0..0;
        self.selection_reversed = false;
        self.links.clear();
        cx.notify();
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn selected_text(&self) -> &str {
        &self.text[self.selected_range.clone()]
    }

    pub fn select_all(&mut self, cx: &mut Context<Self>) {
        self.selected_range = 0..self.text.len();
        self.selection_reversed = false;
        cx.notify();
    }

    pub fn copy_selection(&self, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.text[self.selected_range.clone()].to_string(),
            ));
        }
    }

    fn select_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        let offset = clamp_to_char_boundary(&self.text, offset);
        if self.selection_reversed {
            if offset <= self.selected_range.end {
                self.selected_range.start = offset;
            } else {
                self.selection_reversed = false;
                self.selected_range = self.selected_range.end..offset;
            }
        } else if offset >= self.selected_range.start {
            self.selected_range.end = offset;
        } else {
            self.selection_reversed = true;
            self.selected_range = offset..self.selected_range.start;
        }
        cx.notify();
    }

    fn index_for_point(&self, point: gpui::Point<gpui::Pixels>) -> usize {
        let raw = match self.last_layout.index_for_position(point) {
            Ok(i) | Err(i) => i,
        };
        clamp_to_char_boundary(&self.text, raw)
    }

    fn link_at(&self, index: usize) -> Option<&str> {
        self.links
            .iter()
            .find(|(r, _)| index >= r.start && index < r.end)
            .map(|(_, url)| url.as_str())
    }
}

impl Focusable for SelectableText {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for SelectableText {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = &self.tokens;
        let sel_bg = Hsla::from(with_alpha(t.accent, 0.30));
        let link_color = Hsla::from(t.accent);

        let mut highlights: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
        for (range, _) in &self.links {
            let s = clamp_to_char_boundary(&self.text, range.start);
            let e = clamp_to_char_boundary(&self.text, range.end);
            if s < e {
                highlights.push((
                    s..e,
                    HighlightStyle {
                        color: Some(link_color),
                        underline: Some(UnderlineStyle {
                            thickness: px(1.0),
                            color: Some(link_color),
                            wavy: false,
                        }),
                        ..Default::default()
                    },
                ));
            }
        }
        if !self.selected_range.is_empty() {
            let s = clamp_to_char_boundary(&self.text, self.selected_range.start);
            let e = clamp_to_char_boundary(&self.text, self.selected_range.end);
            if s < e {
                highlights.push((
                    s..e,
                    HighlightStyle {
                        background_color: Some(sel_bg),
                        ..Default::default()
                    },
                ));
            }
        }

        let styled = if highlights.is_empty() {
            StyledText::new(SharedString::from(self.text.clone()))
        } else {
            highlights.sort_by_key(|(r, _)| r.start);
            // Flatten overlapping highlight ranges cleanly by clipping selection vs links
            let merged = normalize_highlights(&self.text, highlights);
            StyledText::new(SharedString::from(self.text.clone())).with_highlights(merged)
        };
        self.last_layout = styled.layout().clone();

        div()
            .id("selectable-text")
            .track_focus(&self.focus_handle)
            .w_full()
            .text_size(t.scale.px(12.5))
            .text_color(Hsla::from(t.text))
            .cursor_text()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                    this.focus_handle.focus(window, cx);
                    let idx = this.index_for_point(ev.position);
                    if ev.click_count >= 3 {
                        this.select_all(cx);
                    } else if ev.click_count == 2 {
                        let (s, e) = word_bounds_at(&this.text, idx);
                        this.selected_range = s..e;
                        this.selection_reversed = false;
                        cx.notify();
                    } else if ev.modifiers.shift {
                        this.select_to(idx, cx);
                    } else {
                        this.selecting = true;
                        this.selected_range = idx..idx;
                        this.selection_reversed = false;
                        cx.notify();
                    }
                    cx.stop_propagation();
                }),
            )
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _window, cx| {
                if this.selecting && ev.pressed_button == Some(MouseButton::Left) {
                    let idx = this.index_for_point(ev.position);
                    this.select_to(idx, cx);
                } else if this.selecting {
                    this.selecting = false;
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseUpEvent, window, cx| {
                    let was_empty = this.selected_range.is_empty();
                    this.selecting = false;
                    if was_empty {
                        let idx = this.index_for_point(ev.position);
                        if let Some(url) = this.link_at(idx).map(str::to_string) {
                            if let Some(ref cb) = this.on_link_click {
                                let cb = cb.clone();
                                cb(&url, window, cx);
                            }
                        }
                    }
                }),
            )
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _window, cx| {
                let m = &ev.keystroke.modifiers;
                if m.secondary(cx) && !m.alt {
                    match ev.keystroke.key.as_str() {
                        "a" => {
                            this.select_all(cx);
                            cx.stop_propagation();
                        }
                        "c" => {
                            this.copy_selection(cx);
                            cx.stop_propagation();
                        }
                        _ => {}
                    }
                }
            }))
            .child(styled)
    }
}

fn normalize_highlights(
    text: &str,
    mut highlights: Vec<(Range<usize>, HighlightStyle)>,
) -> Vec<(Range<usize>, HighlightStyle)> {
    // GPUI StyledText::compute_runs requires non-overlapping sorted ranges.
    highlights.sort_by_key(|(r, _)| (r.start, r.end));
    let mut out: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
    for (range, style) in highlights {
        let s = clamp_to_char_boundary(text, range.start);
        let e = clamp_to_char_boundary(text, range.end);
        if s >= e {
            continue;
        }
        if let Some((prev_r, prev_s)) = out.last_mut() {
            if s < prev_r.end {
                let overlap_s = s;
                let overlap_e = e.min(prev_r.end);
                let tail_s = prev_r.end;
                let prev_end = prev_r.end;
                let prev_style = *prev_s;
                prev_r.end = overlap_s;
                if prev_r.start >= prev_r.end {
                    out.pop();
                }
                let mut merged_style = prev_style;
                if style.background_color.is_some() {
                    merged_style.background_color = style.background_color;
                }
                if style.color.is_some() {
                    merged_style.color = style.color;
                }
                if style.underline.is_some() {
                    merged_style.underline = style.underline;
                }
                if overlap_s < overlap_e {
                    out.push((overlap_s..overlap_e, merged_style));
                }
                if overlap_e < prev_end {
                    out.push((overlap_e..prev_end, prev_style));
                }
                if tail_s < e {
                    out.push((tail_s..e, style));
                }
                continue;
            }
        }
        out.push((s..e, style));
    }
    out
}
