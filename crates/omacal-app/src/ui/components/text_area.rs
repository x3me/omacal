use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

use gpui::prelude::FluentBuilder;
use gpui::{
    canvas, div, fill, point, px, size, App, Bounds, ClipboardItem, Context, ElementInputHandler,
    EntityInputHandler, FocusHandle, Focusable, Hsla, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement,
    Pixels, Point, Render, ScrollDelta, ScrollEvent, SharedString, Styled, TextAlign,
    TextRun, UTF16Selection, Window, WrappedLine,
};

use crate::ui::theme_gpui::{with_alpha, ThemeTokens};

use super::text_input::{
    clamp_to_char_boundary, mark_text_input_focused, next_char_boundary, next_word_boundary,
    prev_char_boundary, prev_word_boundary, word_bounds_at,
};

#[derive(Clone, Debug, PartialEq, Eq)]
struct UndoSnapshot {
    value: String,
    selected_range: Range<usize>,
    selection_reversed: bool,
}

type ChangeHandler = Rc<dyn Fn(&str, &mut Window, &mut App)>;
type ActionHandler = Rc<dyn Fn(&mut Window, &mut App)>;

pub struct TextArea {
    value: String,
    placeholder: SharedString,
    selected_range: Range<usize>,
    selection_reversed: bool,
    marked_range: Option<Range<usize>>,
    undo_stack: Vec<UndoSnapshot>,
    redo_stack: Vec<UndoSnapshot>,
    last_insert_at: Option<usize>,
    last_insert_ws: bool,
    scroll_y: Pixels,
    min_height_px: f32,
    max_height_px: f32,
    selecting: bool,
    disabled: bool,
    last_lines: Rc<std::cell::RefCell<Vec<WrappedLine>>>,
    last_line_height: Rc<Cell<Pixels>>,
    last_bounds: Rc<Cell<Bounds<Pixels>>>,
    focus_handle: FocusHandle,
    tokens: ThemeTokens,
    on_change: Option<ChangeHandler>,
    on_submit_chord: Option<ActionHandler>,
    on_escape: Option<ActionHandler>,
}

impl TextArea {
    pub fn new(
        initial: impl Into<String>,
        placeholder: impl Into<SharedString>,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> Self {
        let value = initial.into();
        let len = value.len();
        Self {
            value,
            placeholder: placeholder.into(),
            selected_range: len..len,
            selection_reversed: false,
            marked_range: None,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            last_insert_at: None,
            last_insert_ws: false,
            scroll_y: px(0.0),
            min_height_px: 88.0,
            max_height_px: 200.0,
            selecting: false,
            disabled: false,
            last_lines: Rc::new(std::cell::RefCell::new(Vec::new())),
            last_line_height: Rc::new(Cell::new(px(18.0))),
            last_bounds: Rc::new(Cell::new(Bounds::default())),
            focus_handle: cx.focus_handle(),
            tokens: tokens.clone(),
            on_change: None,
            on_submit_chord: None,
            on_escape: None,
        }
    }

    pub fn min_height_px(mut self, h: f32) -> Self {
        self.min_height_px = h;
        self
    }

    pub fn max_height_px(mut self, h: f32) -> Self {
        self.max_height_px = h;
        self
    }

    pub fn on_change(
        mut self,
        handler: impl Fn(&str, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }

    pub fn on_submit_chord(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_submit_chord = Some(Rc::new(handler));
        self
    }

    pub fn on_escape(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_escape = Some(Rc::new(handler));
        self
    }

    pub fn set_tokens(&mut self, tokens: ThemeTokens, cx: &mut Context<Self>) {
        self.tokens = tokens;
        cx.notify();
    }

    pub fn value(&self) -> &str {
        &self.value
    }

    pub fn set_value(&mut self, value: impl Into<String>, cx: &mut Context<Self>) {
        let next = value.into();
        if self.value == next {
            return;
        }
        self.value = next;
        let len = self.value.len();
        self.selected_range = len..len;
        self.selection_reversed = false;
        self.marked_range = None;
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.last_insert_at = None;
        self.last_insert_ws = false;
        cx.notify();
    }

    pub fn set_disabled(&mut self, disabled: bool, cx: &mut Context<Self>) {
        self.disabled = disabled;
        cx.notify();
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    pub fn select_all(&mut self, cx: &mut Context<Self>) {
        self.selected_range = 0..self.value.len();
        self.selection_reversed = false;
        cx.notify();
    }

    fn push_undo(&mut self) {
        let snap = UndoSnapshot {
            value: self.value.clone(),
            selected_range: self.selected_range.clone(),
            selection_reversed: self.selection_reversed,
        };
        if self.undo_stack.last() != Some(&snap) {
            self.undo_stack.push(snap);
            if self.undo_stack.len() > 200 {
                self.undo_stack.remove(0);
            }
        }
        self.redo_stack.clear();
    }

    pub fn undo(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(prev) = self.undo_stack.pop() else {
            return false;
        };
        self.redo_stack.push(UndoSnapshot {
            value: self.value.clone(),
            selected_range: self.selected_range.clone(),
            selection_reversed: self.selection_reversed,
        });
        self.value = prev.value;
        self.selected_range = prev.selected_range;
        self.selection_reversed = prev.selection_reversed;
        self.marked_range = None;
        self.last_insert_at = None;
        window.notify_text_input_changed(&self.focus_handle);
        self.emit_change(window, cx);
        cx.notify();
        true
    }

    pub fn redo(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(next) = self.redo_stack.pop() else {
            return false;
        };
        self.undo_stack.push(UndoSnapshot {
            value: self.value.clone(),
            selected_range: self.selected_range.clone(),
            selection_reversed: self.selection_reversed,
        });
        self.value = next.value;
        self.selected_range = next.selected_range;
        self.selection_reversed = next.selection_reversed;
        self.marked_range = None;
        self.last_insert_at = None;
        window.notify_text_input_changed(&self.focus_handle);
        self.emit_change(window, cx);
        cx.notify();
        true
    }

    fn cursor_offset(&self) -> usize {
        if self.selection_reversed {
            self.selected_range.start
        } else {
            self.selected_range.end
        }
    }

    fn move_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        let clamped = clamp_to_char_boundary(&self.value, offset);
        self.selected_range = clamped..clamped;
        self.selection_reversed = false;
        self.last_insert_at = None;
        cx.notify();
    }

    fn select_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        let offset = clamp_to_char_boundary(&self.value, offset);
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

    fn emit_change(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ref cb) = self.on_change {
            let cb = cb.clone();
            let v = self.value.clone();
            cb(&v, window, cx);
        }
    }

    fn copy(&self, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() {
            let slice = &self.value[self.selected_range.clone()];
            cx.write_to_clipboard(ClipboardItem::new_string(slice.to_string()));
        }
    }

    fn cut(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() {
            self.copy(cx);
            self.replace_text_in_range(None, "", window, cx);
        }
    }

    fn paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(item) = cx.read_from_clipboard() {
            if let Some(text) = item.text() {
                self.replace_text_in_range(None, &text, window, cx);
            }
        }
    }

    fn index_for_position(&self, pos: Point<Pixels>) -> usize {
        if self.value.is_empty() {
            return 0;
        }
        let bounds = self.last_bounds.get();
        let line_h = self.last_line_height.get();
        let lines = self.last_lines.borrow();
        let mut y = bounds.origin.y - self.scroll_y;
        let mut line_start = 0usize;

        for line in lines.iter() {
            let h = line.size(line_h).height;
            let bottom = y + h;
            if pos.y <= bottom {
                let rel = point((pos.x - bounds.origin.x).max(px(0.0)), (pos.y - y).max(px(0.0)));
                let within = match line.closest_index_for_position(rel, line_h) {
                    Ok(ix) | Err(ix) => ix,
                };
                return clamp_to_char_boundary(&self.value, line_start + within);
            }
            y = bottom;
            line_start += line.len() + 1;
        }
        self.value.len()
    }

    fn position_for_index(&self, index: usize) -> Point<Pixels> {
        let bounds = self.last_bounds.get();
        let line_h = self.last_line_height.get();
        let lines = self.last_lines.borrow();
        let mut y = bounds.origin.y - self.scroll_y;
        let mut line_start = 0usize;

        for line in lines.iter() {
            let line_end = line_start + line.len();
            if index <= line_end {
                let rel = line
                    .position_for_index(index - line_start, line_h)
                    .unwrap_or(point(px(0.0), px(0.0)));
                return point(bounds.origin.x + rel.x, y + rel.y);
            }
            y += line.size(line_h).height;
            line_start = line_end + 1;
        }
        point(bounds.origin.x, y)
    }

    fn move_vertical(&mut self, dir: i8, select: bool, cx: &mut Context<Self>) {
        let cur = self.cursor_offset();
        let line_h = self.last_line_height.get();
        let pos = self.position_for_index(cur);
        let target_y = if dir < 0 {
            pos.y - line_h * 0.5
        } else {
            pos.y + line_h * 1.5
        };
        let next = self.index_for_position(point(pos.x, target_y));
        if select {
            self.select_to(next, cx);
        } else {
            self.move_to(next, cx);
        }
    }

    fn line_bounds_at(&self, offset: usize) -> (usize, usize) {
        let idx = clamp_to_char_boundary(&self.value, offset);
        let start = self.value[..idx].rfind('\n').map_or(0, |p| p + 1);
        let end = self.value[idx..]
            .find('\n')
            .map_or(self.value.len(), |p| idx + p);
        (start, end)
    }

    fn offset_to_utf16(&self, offset: usize) -> usize {
        let clamped = clamp_to_char_boundary(&self.value, offset);
        self.value[..clamped].encode_utf16().count()
    }

    fn offset_from_utf16(&self, utf16_offset: usize) -> usize {
        let mut utf16_count = 0usize;
        for (byte_idx, ch) in self.value.char_indices() {
            if utf16_count >= utf16_offset {
                return byte_idx;
            }
            utf16_count += ch.len_utf16();
        }
        self.value.len()
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }

    fn range_from_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(range.start)..self.offset_from_utf16(range.end)
    }
}

impl EntityInputHandler for TextArea {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        adjusted_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        adjusted_range.replace(self.range_to_utf16(&range));
        Some(self.value[range].to_string())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.selected_range),
            reversed: self.selection_reversed,
        })
    }

    fn marked_text_range(&self, _window: &mut Window, _cx: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked_range.as_ref().map(|r| self.range_to_utf16(r))
    }

    fn unmark_text(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {
        self.marked_range = None;
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.disabled {
            return;
        }
        let range = range_utf16
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .or_else(|| self.marked_range.clone())
            .unwrap_or_else(|| self.selected_range.clone());
        let range = clamp_to_char_boundary(&self.value, range.start)
            ..clamp_to_char_boundary(&self.value, range.end);

        let clean = new_text.replace("\r\n", "\n").replace('\r', "\n");
        let is_single_char_typing = range.is_empty()
            && clean.chars().count() == 1
            && clean != "\n";
        let is_ws = clean.chars().all(char::is_whitespace);
        let coalesce = is_single_char_typing
            && self.last_insert_at == Some(range.start)
            && !(!self.last_insert_ws && is_ws);
        if !coalesce {
            self.push_undo();
        }
        self.value.replace_range(range.clone(), &clean);
        let next_pos = range.start + clean.len();
        if is_single_char_typing {
            self.last_insert_at = Some(next_pos);
            self.last_insert_ws = is_ws;
        } else {
            self.last_insert_at = None;
        }
        self.selected_range = next_pos..next_pos;
        self.selection_reversed = false;
        self.marked_range = None;
        window.notify_text_input_changed(&self.focus_handle);
        self.emit_change(window, cx);
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.disabled {
            return;
        }
        let range = range_utf16
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .or_else(|| self.marked_range.clone())
            .unwrap_or_else(|| self.selected_range.clone());
        let range = clamp_to_char_boundary(&self.value, range.start)
            ..clamp_to_char_boundary(&self.value, range.end);

        self.push_undo();
        self.value.replace_range(range.clone(), new_text);
        if new_text.is_empty() {
            self.marked_range = None;
        } else {
            self.marked_range = Some(range.start..range.start + new_text.len());
        }
        self.selected_range = new_selected_range_utf16
            .as_ref()
            .map(|r| {
                let s = self.offset_from_utf16(self.offset_to_utf16(range.start) + r.start);
                let e = self.offset_from_utf16(self.offset_to_utf16(range.start) + r.end);
                s..e
            })
            .unwrap_or_else(|| {
                let end = range.start + new_text.len();
                end..end
            });
        self.selection_reversed = false;
        window.notify_text_input_changed(&self.focus_handle);
        self.emit_change(window, cx);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        element_bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let range = self.range_from_utf16(&range_utf16);
        let p = self.position_for_index(range.start);
        Some(Bounds::new(
            p,
            size(px(8.0), self.last_line_height.get()),
        ).intersect(&element_bounds))
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.offset_to_utf16(self.index_for_position(point)))
    }
}

impl Focusable for TextArea {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for TextArea {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = &self.tokens;
        let focused = self.focus_handle.is_focused(window);
        if focused {
            mark_text_input_focused(&self.focus_handle, cx);
        }

        let value = self.value.clone();
        let placeholder = self.placeholder.clone();
        let selected_range = self.selected_range.clone();
        let cursor = self.cursor_offset();
        let is_empty = value.is_empty();
        let text_color = if is_empty {
            with_alpha(t.muted, 0.75)
        } else {
            t.text
        };
        let sel_bg = with_alpha(t.accent, 0.30);
        let caret_color = t.accent;
        let lines_rc = self.last_lines.clone();
        let lines_rc_paint = self.last_lines.clone();
        let lh_rc = self.last_line_height.clone();
        let bounds_rc = self.last_bounds.clone();
        let scroll_y = self.scroll_y;
        let disabled = self.disabled;
        let entity = cx.entity();
        let focus_handle = self.focus_handle.clone();

        div()
            .id("text-area")
            .track_focus(&self.focus_handle)
            .w_full()
            .h(t.scale.px(self.min_height_px))
            .min_h(t.scale.px(self.min_height_px))
            .max_h(t.scale.px(self.max_height_px))
            .p(t.scale.px(8.0))
            .rounded(px(5.0))
            .bg(Hsla::from(with_alpha(t.text, 0.05)))
            .border_1()
            .border_color(Hsla::from(if focused { t.accent } else { t.hairline }))
            .text_size(t.scale.px(12.5))
            .text_color(Hsla::from(t.text))
            .overflow_hidden()
            .when(disabled, |el| el.opacity(0.5))
            .when(!disabled, |el| {
                el.cursor_text()
                    .on_scroll(cx.listener(|this, ev: &ScrollEvent, _window, cx| {
                        let dy = match ev.delta {
                            ScrollDelta::Pixels(p) => -p.y,
                            ScrollDelta::Lines(l) => px(-l.y * 18.0),
                        };
                        let total_h = this
                            .last_lines
                            .borrow()
                            .iter()
                            .fold(px(0.0), |acc, l| acc + l.size(this.last_line_height.get()).height);
                        let max_scroll = (total_h - this.last_bounds.get().size.height).max(px(0.0));
                        this.scroll_y = (this.scroll_y + dy).clamp(px(0.0), max_scroll);
                        cx.notify();
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                            this.focus_handle.focus(window, cx);
                            mark_text_input_focused(&this.focus_handle, cx);
                            let idx = this.index_for_position(ev.position);
                            if ev.click_count >= 3 {
                                this.select_all(cx);
                            } else if ev.click_count == 2 {
                                let (s, e) = word_bounds_at(&this.value, idx);
                                this.selected_range = s..e;
                                this.selection_reversed = false;
                                cx.notify();
                            } else if ev.modifiers.shift {
                                this.select_to(idx, cx);
                            } else {
                                this.selecting = true;
                                this.move_to(idx, cx);
                            }
                            cx.stop_propagation();
                        }),
                    )
                    .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _window, cx| {
                        if this.selecting && ev.pressed_button == Some(MouseButton::Left) {
                            let idx = this.index_for_position(ev.position);
                            this.select_to(idx, cx);
                        } else if this.selecting {
                            this.selecting = false;
                        }
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _: &MouseUpEvent, _window, _cx| {
                            this.selecting = false;
                        }),
                    )
                    .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                        let m = &ev.keystroke.modifiers;
                        let secondary = m.secondary(cx);
                        let key = ev.keystroke.key.as_str();

                        if secondary && !m.alt {
                            match key {
                                "a" => {
                                    this.select_all(cx);
                                    cx.stop_propagation();
                                    return;
                                }
                                "c" => {
                                    this.copy(cx);
                                    cx.stop_propagation();
                                    return;
                                }
                                "x" => {
                                    this.cut(window, cx);
                                    cx.stop_propagation();
                                    return;
                                }
                                "v" => {
                                    this.paste(window, cx);
                                    cx.stop_propagation();
                                    return;
                                }
                                "z" if m.shift => {
                                    this.redo(window, cx);
                                    cx.stop_propagation();
                                    return;
                                }
                                "z" => {
                                    this.undo(window, cx);
                                    cx.stop_propagation();
                                    return;
                                }
                                "y" => {
                                    this.redo(window, cx);
                                    cx.stop_propagation();
                                    return;
                                }
                                "enter" => {
                                    if let Some(ref cb) = this.on_submit_chord {
                                        let cb = cb.clone();
                                        cb(window, cx);
                                        cx.stop_propagation();
                                        return;
                                    }
                                }
                                _ => {}
                            }
                        }

                        match key {
                            "left" => {
                                let cur = this.cursor_offset();
                                let next = if m.alt || (m.control && !cfg!(target_os = "macos")) {
                                    prev_word_boundary(&this.value, cur)
                                } else if !this.selected_range.is_empty() && !m.shift {
                                    this.selected_range.start
                                } else {
                                    prev_char_boundary(&this.value, cur)
                                };
                                if m.shift {
                                    this.select_to(next, cx);
                                } else {
                                    this.move_to(next, cx);
                                }
                                cx.stop_propagation();
                            }
                            "right" => {
                                let cur = this.cursor_offset();
                                let next = if m.alt || (m.control && !cfg!(target_os = "macos")) {
                                    next_word_boundary(&this.value, cur)
                                } else if !this.selected_range.is_empty() && !m.shift {
                                    this.selected_range.end
                                } else {
                                    next_char_boundary(&this.value, cur)
                                };
                                if m.shift {
                                    this.select_to(next, cx);
                                } else {
                                    this.move_to(next, cx);
                                }
                                cx.stop_propagation();
                            }
                            "up" => {
                                this.move_vertical(-1, m.shift, cx);
                                cx.stop_propagation();
                            }
                            "down" => {
                                this.move_vertical(1, m.shift, cx);
                                cx.stop_propagation();
                            }
                            "home" => {
                                let (ls, _) = this.line_bounds_at(this.cursor_offset());
                                if m.shift {
                                    this.select_to(ls, cx);
                                } else {
                                    this.move_to(ls, cx);
                                }
                                cx.stop_propagation();
                            }
                            "end" => {
                                let (_, le) = this.line_bounds_at(this.cursor_offset());
                                if m.shift {
                                    this.select_to(le, cx);
                                } else {
                                    this.move_to(le, cx);
                                }
                                cx.stop_propagation();
                            }
                            "enter" => {
                                this.replace_text_in_range(None, "\n", window, cx);
                                cx.stop_propagation();
                            }
                            "backspace" => {
                                if this.selected_range.is_empty() {
                                    let cur = this.cursor_offset();
                                    let prev = if m.alt || (m.control && !cfg!(target_os = "macos")) {
                                        prev_word_boundary(&this.value, cur)
                                    } else {
                                        prev_char_boundary(&this.value, cur)
                                    };
                                    if prev < cur {
                                        this.selected_range = prev..cur;
                                        this.replace_text_in_range(None, "", window, cx);
                                    }
                                } else {
                                    this.replace_text_in_range(None, "", window, cx);
                                }
                                cx.stop_propagation();
                            }
                            "delete" => {
                                if this.selected_range.is_empty() {
                                    let cur = this.cursor_offset();
                                    let next = next_char_boundary(&this.value, cur);
                                    if next > cur {
                                        this.selected_range = cur..next;
                                        this.replace_text_in_range(None, "", window, cx);
                                    }
                                } else {
                                    this.replace_text_in_range(None, "", window, cx);
                                }
                                cx.stop_propagation();
                            }
                            "escape" => {
                                if let Some(ref cb) = this.on_escape {
                                    let cb = cb.clone();
                                    cb(window, cx);
                                    cx.stop_propagation();
                                }
                            }
                            _ => {}
                        }
                    }))
            })
            .child(
                canvas(
                    move |bounds, window, _cx| {
                        bounds_rc.set(bounds);
                        let style = window.text_style();
                        let font_size = style.font_size.to_pixels(window.rem_size());
                        let line_height = window.pixel_snap(
                            style.line_height.to_pixels(font_size.into(), window.rem_size()),
                        );
                        lh_rc.set(line_height);
                        let display_text: SharedString = if is_empty {
                            placeholder.clone()
                        } else {
                            value.clone().into()
                        };
                        let run = TextRun {
                            len: display_text.len(),
                            font: style.font(),
                            color: Hsla::from(text_color),
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        };
                        let wrap_w = bounds.size.width.max(px(40.0));
                        let shaped: Vec<WrappedLine> = window
                            .text_system()
                            .shape_text(display_text, font_size, &[run], Some(wrap_w), None)
                            .unwrap_or_default()
                            .into_iter()
                            .collect();
                        *lines_rc.borrow_mut() = shaped;
                        (bounds, line_height)
                    },
                    move |bounds, (_, line_height), window, cx| {
                        window.handle_input(
                            &focus_handle,
                            ElementInputHandler::new(bounds, entity.clone()),
                            cx,
                        );
                        let lines = lines_rc_paint.borrow();
                        let mut y = bounds.origin.y - scroll_y;
                        let mut line_start = 0usize;

                        for line in lines.iter() {
                            let line_end = line_start + line.len();
                            let line_size = line.size(line_height);

                            if focused && !is_empty && !selected_range.is_empty() {
                                let sel_s = selected_range.start.max(line_start);
                                let sel_e = selected_range.end.min(line_end);
                                if sel_s < sel_e {
                                    let p1 = line
                                        .position_for_index(sel_s - line_start, line_height)
                                        .unwrap_or(point(px(0.0), px(0.0)));
                                    let p2 = line
                                        .position_for_index(sel_e - line_start, line_height)
                                        .unwrap_or(point(line_size.width, px(0.0)));
                                    if (p1.y - p2.y).abs() < px(1.0) {
                                        let rect = Bounds::from_corners(
                                            point(bounds.origin.x + p1.x, y + p1.y),
                                            point(bounds.origin.x + p2.x, y + p2.y + line_height),
                                        );
                                        window.paint_quad(fill(rect, Hsla::from(sel_bg)));
                                    } else {
                                        let first_rect = Bounds::from_corners(
                                            point(bounds.origin.x + p1.x, y + p1.y),
                                            point(bounds.right(), y + p1.y + line_height),
                                        );
                                        window.paint_quad(fill(first_rect, Hsla::from(sel_bg)));
                                        let mut mid_y = p1.y + line_height;
                                        while mid_y + px(1.0) < p2.y {
                                            let mid_rect = Bounds::from_corners(
                                                point(bounds.origin.x, y + mid_y),
                                                point(bounds.right(), y + mid_y + line_height),
                                            );
                                            window.paint_quad(fill(mid_rect, Hsla::from(sel_bg)));
                                            mid_y += line_height;
                                        }
                                        let last_rect = Bounds::from_corners(
                                            point(bounds.origin.x, y + p2.y),
                                            point(bounds.origin.x + p2.x, y + p2.y + line_height),
                                        );
                                        window.paint_quad(fill(last_rect, Hsla::from(sel_bg)));
                                    }
                                }
                            }

                            let _ = line.paint(
                                point(bounds.origin.x, y),
                                line_height,
                                TextAlign::Left,
                                Some(bounds),
                                window,
                                cx,
                            );

                            if focused && selected_range.is_empty() && cursor >= line_start && cursor <= line_end {
                                let rel = if is_empty {
                                    point(px(0.0), px(0.0))
                                } else {
                                    line.position_for_index(cursor - line_start, line_height)
                                        .unwrap_or(point(px(0.0), px(0.0)))
                                };
                                let caret = Bounds::new(
                                    point(bounds.origin.x + rel.x, y + rel.y + px(1.0)),
                                    size(px(1.5), (line_height - px(2.0)).max(px(10.0))),
                                );
                                window.paint_quad(fill(caret, Hsla::from(caret_color)));
                            }

                            y += line_size.height;
                            line_start = line_end + 1;
                        }
                    },
                )
                .size_full(),
            )
    }
}
