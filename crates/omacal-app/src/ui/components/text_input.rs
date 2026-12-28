use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

use gpui::prelude::FluentBuilder;
use gpui::{
    canvas, div, fill, point, px, size, App, Bounds, ClipboardItem, Context, ElementInputHandler,
    EntityInputHandler, FocusHandle, Focusable, Hsla, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement,
    Pixels, Point, Render, ShapedLine, SharedString, Styled, TextRun, UTF16Selection, Window,
};

use crate::ui::theme_gpui::{with_alpha, ThemeTokens};

/// Tracks whichever text editor (`TextInput` or `TextArea`) currently has focus
/// so global single-key shortcuts never fire while the user is typing.
#[derive(Clone, Default)]
pub struct ActiveTextInputFocus(pub Option<FocusHandle>);

impl gpui::Global for ActiveTextInputFocus {}

pub fn is_text_input_focused(window: &Window, cx: &App) -> bool {
    cx.try_global::<ActiveTextInputFocus>()
        .and_then(|g| g.0.as_ref())
        .is_some_and(|fh| fh.is_focused(window))
}

pub fn mark_text_input_focused(fh: &FocusHandle, cx: &mut App) {
    cx.set_global(ActiveTextInputFocus(Some(fh.clone())));
}

type ChangeHandler = Rc<dyn Fn(&str, &mut Window, &mut App)>;
type ActionHandler = Rc<dyn Fn(&mut Window, &mut App)>;

pub struct TextInput {
    value: String,
    placeholder: SharedString,
    selected_range: Range<usize>,
    selection_reversed: bool,
    marked_range: Option<Range<usize>>,
    scroll_offset_x: Pixels,
    selecting: bool,
    disabled: bool,
    invalid: bool,
    last_layout: Rc<std::cell::RefCell<Option<ShapedLine>>>,
    last_bounds: Rc<Cell<Bounds<Pixels>>>,
    focus_handle: FocusHandle,
    tokens: ThemeTokens,
    on_change: Option<ChangeHandler>,
    on_submit: Option<ActionHandler>,
    on_escape: Option<ActionHandler>,
}

impl TextInput {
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
            scroll_offset_x: px(0.0),
            selecting: false,
            disabled: false,
            invalid: false,
            last_layout: Rc::new(std::cell::RefCell::new(None)),
            last_bounds: Rc::new(Cell::new(Bounds::default())),
            focus_handle: cx.focus_handle(),
            tokens: tokens.clone(),
            on_change: None,
            on_submit: None,
            on_escape: None,
        }
    }

    pub fn on_change(
        mut self,
        handler: impl Fn(&str, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }

    pub fn on_submit(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_submit = Some(Rc::new(handler));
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
        cx.notify();
    }

    pub fn set_disabled(&mut self, disabled: bool, cx: &mut Context<Self>) {
        self.disabled = disabled;
        cx.notify();
    }

    pub fn set_invalid(&mut self, invalid: bool, cx: &mut Context<Self>) {
        self.invalid = invalid;
        cx.notify();
    }

    pub fn select_all(&mut self, cx: &mut Context<Self>) {
        self.selected_range = 0..self.value.len();
        self.selection_reversed = false;
        cx.notify();
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.focus_handle.focus(window, cx);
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
                let single_line = text.replace(['\r', '\n'], " ");
                self.replace_text_in_range(None, &single_line, window, cx);
            }
        }
    }

    fn index_for_mouse_x(&self, x: Pixels) -> usize {
        let bounds = self.last_bounds.get();
        let layout_ref = self.last_layout.borrow();
        let Some(layout) = layout_ref.as_ref() else {
            return self.value.len();
        };
        let local_x = x - bounds.origin.x + self.scroll_offset_x;
        if local_x <= px(0.0) {
            0
        } else {
            layout.closest_index_for_x(local_x).min(self.value.len())
        }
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

impl EntityInputHandler for TextInput {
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

        let clean = new_text.replace(['\r', '\n'], " ");
        self.value.replace_range(range.clone(), &clean);
        let next_pos = range.start + clean.len();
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

        let clean = new_text.replace(['\r', '\n'], " ");
        self.value.replace_range(range.clone(), &clean);
        if clean.is_empty() {
            self.marked_range = None;
        } else {
            self.marked_range = Some(range.start..range.start + clean.len());
        }
        self.selected_range = new_selected_range_utf16
            .as_ref()
            .map(|r| {
                let s = self.offset_from_utf16(self.offset_to_utf16(range.start) + r.start);
                let e = self.offset_from_utf16(self.offset_to_utf16(range.start) + r.end);
                s..e
            })
            .unwrap_or_else(|| {
                let end = range.start + clean.len();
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
        let layout_ref = self.last_layout.borrow();
        let layout = layout_ref.as_ref()?;
        let start_x = layout.x_for_index(range.start);
        let end_x = layout.x_for_index(range.end);
        Some(Bounds::from_corners(
            point(element_bounds.left() + start_x - self.scroll_offset_x, element_bounds.top()),
            point(
                element_bounds.left() + end_x - self.scroll_offset_x,
                element_bounds.bottom(),
            ),
        ))
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let idx = self.index_for_mouse_x(point.x);
        Some(self.offset_to_utf16(idx))
    }
}

impl Focusable for TextInput {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for TextInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = &self.tokens;
        let focused = self.focus_handle.is_focused(window);
        if focused {
            mark_text_input_focused(&self.focus_handle, cx);
        }

        let border = if self.invalid {
            t.error
        } else if focused {
            t.accent
        } else {
            t.hairline
        };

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
        let layout_rc = self.last_layout.clone();
        let bounds_rc = self.last_bounds.clone();
        let scroll_x = self.scroll_offset_x;
        let disabled = self.disabled;
        let entity = cx.entity();
        let focus_handle = self.focus_handle.clone();

        div()
            .id("text-input")
            .track_focus(&self.focus_handle)
            .w_full()
            .px(t.scale.px(8.0))
            .py(t.scale.px(4.5))
            .rounded(px(5.0))
            .bg(Hsla::from(with_alpha(t.text, 0.05)))
            .border_1()
            .border_color(Hsla::from(border))
            .text_size(t.scale.px(12.5))
            .text_color(Hsla::from(t.text))
            .when(disabled, |el| el.opacity(0.5))
            .when(!disabled, |el| {
                el.cursor_text()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                            this.focus_handle.focus(window, cx);
                            mark_text_input_focused(&this.focus_handle, cx);
                            let idx = this.index_for_mouse_x(ev.position.x);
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
                            let idx = this.index_for_mouse_x(ev.position.x);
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
                                "left" if cfg!(target_os = "macos") => {
                                    if m.shift {
                                        this.select_to(0, cx);
                                    } else {
                                        this.move_to(0, cx);
                                    }
                                    cx.stop_propagation();
                                    return;
                                }
                                "right" if cfg!(target_os = "macos") => {
                                    let len = this.value.len();
                                    if m.shift {
                                        this.select_to(len, cx);
                                    } else {
                                        this.move_to(len, cx);
                                    }
                                    cx.stop_propagation();
                                    return;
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
                            "home" => {
                                if m.shift {
                                    this.select_to(0, cx);
                                } else {
                                    this.move_to(0, cx);
                                }
                                cx.stop_propagation();
                            }
                            "end" => {
                                let len = this.value.len();
                                if m.shift {
                                    this.select_to(len, cx);
                                } else {
                                    this.move_to(len, cx);
                                }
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
                            "enter" => {
                                if let Some(ref cb) = this.on_submit {
                                    let cb = cb.clone();
                                    cb(window, cx);
                                    cx.stop_propagation();
                                }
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
                div()
                    .w_full()
                    .h(t.scale.px(18.0))
                    .overflow_hidden()
                    .child(
                        canvas(
                            move |bounds, window, _cx| {
                                bounds_rc.set(bounds);
                                let style = window.text_style();
                                let font_size = style.font_size.to_pixels(window.rem_size());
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
                                let shaped = window.text_system().shape_line(
                                    display_text,
                                    font_size,
                                    &[run],
                                    None,
                                );
                                *layout_rc.borrow_mut() = Some(shaped.clone());
                                (bounds, shaped)
                            },
                            move |bounds, (_, shaped), window, cx| {
                                window.handle_input(
                                    &focus_handle,
                                    ElementInputHandler::new(bounds, entity.clone()),
                                    cx,
                                );
                                let line_height = bounds.size.height;

                                if focused && !selected_range.is_empty() && !is_empty {
                                    let x1 = shaped.x_for_index(selected_range.start) - scroll_x;
                                    let x2 = shaped.x_for_index(selected_range.end) - scroll_x;
                                    let sel_bounds = Bounds::from_corners(
                                        point(bounds.origin.x + x1, bounds.origin.y + px(1.0)),
                                        point(bounds.origin.x + x2, bounds.bottom() - px(1.0)),
                                    );
                                    window.paint_quad(fill(sel_bounds, Hsla::from(sel_bg)));
                                }

                                let origin = point(bounds.origin.x - scroll_x, bounds.origin.y);
                                let _ = shaped.paint(
                                    origin,
                                    line_height,
                                    gpui::TextAlign::Left,
                                    None,
                                    window,
                                    cx,
                                );

                                if focused && selected_range.is_empty() {
                                    let cx_px = if is_empty {
                                        px(0.0)
                                    } else {
                                        shaped.x_for_index(cursor)
                                    };
                                    let caret_x = (bounds.origin.x + cx_px - scroll_x)
                                        .clamp(bounds.origin.x, bounds.right() - px(1.5));
                                    let caret_bounds = Bounds::new(
                                        point(caret_x, bounds.origin.y + px(1.0)),
                                        size(px(1.5), (line_height - px(2.0)).max(px(10.0))),
                                    );
                                    window.paint_quad(fill(caret_bounds, Hsla::from(caret_color)));
                                }
                            },
                        )
                        .size_full(),
                    ),
            )
    }
}

pub(crate) fn clamp_to_char_boundary(s: &str, idx: usize) -> usize {
    let mut i = idx.min(s.len());
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

pub(crate) fn prev_char_boundary(s: &str, idx: usize) -> usize {
    let mut i = clamp_to_char_boundary(s, idx);
    if i == 0 {
        return 0;
    }
    i -= 1;
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

pub(crate) fn next_char_boundary(s: &str, idx: usize) -> usize {
    let mut i = clamp_to_char_boundary(s, idx);
    if i >= s.len() {
        return s.len();
    }
    i += 1;
    while i < s.len() && !s.is_char_boundary(i) {
        i += 1;
    }
    i
}

pub(crate) fn prev_word_boundary(s: &str, idx: usize) -> usize {
    let mut i = clamp_to_char_boundary(s, idx);
    if i == 0 {
        return 0;
    }
    while i > 0 {
        let prev = prev_char_boundary(s, i);
        if s[prev..i].chars().all(char::is_whitespace) {
            i = prev;
        } else {
            break;
        }
    }
    while i > 0 {
        let prev = prev_char_boundary(s, i);
        if !s[prev..i].chars().all(char::is_whitespace) {
            i = prev;
        } else {
            break;
        }
    }
    i
}

pub(crate) fn next_word_boundary(s: &str, idx: usize) -> usize {
    let mut i = clamp_to_char_boundary(s, idx);
    while i < s.len() {
        let next = next_char_boundary(s, i);
        if s[i..next].chars().all(char::is_whitespace) {
            i = next;
        } else {
            break;
        }
    }
    while i < s.len() {
        let next = next_char_boundary(s, i);
        if !s[i..next].chars().all(char::is_whitespace) {
            i = next;
        } else {
            break;
        }
    }
    i
}

pub(crate) fn word_bounds_at(s: &str, idx: usize) -> (usize, usize) {
    let i = clamp_to_char_boundary(s, idx);
    if s.is_empty() {
        return (0, 0);
    }
    let mut start = i;
    while start > 0 {
        let p = prev_char_boundary(s, start);
        let ch = s[p..start].chars().next().unwrap_or(' ');
        if ch.is_alphanumeric() || ch == '_' {
            start = p;
        } else {
            break;
        }
    }
    let mut end = i;
    while end < s.len() {
        let n = next_char_boundary(s, end);
        let ch = s[end..n].chars().next().unwrap_or(' ');
        if ch.is_alphanumeric() || ch == '_' {
            end = n;
        } else {
            break;
        }
    }
    (start, end)
}
