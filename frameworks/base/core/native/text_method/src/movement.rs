// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ArrowKeyMovementMethod on the live TextView selection and layout.
use super::{key_listener::key_character_map, meta_key, word_iterator::WordIterator};
use native_handler_runtime::CallbackFailure;
use crate::native_key_event::KeyEvent;
use crate::native_motion_event::MotionEvent;
use crate::native_spannable::{selection::{self, SelectionLayout}, NoCopySpan, Span, SpanKind, SpanObject,
    Spannable, TextRange};
use once_cell::sync::Lazy;
use std::{any::Any, sync::{Arc, Mutex}};

/// The original TextView properties used by MovementMethod and Touch.
pub trait MovementTouchTarget {
    /// Current focused state of the TextView.
    fn focused(&self) -> bool;
    /// Whether the touch already focused and selected the contents.
    fn did_touch_focus_select(&self) -> bool;
    /// Requests focus on the same TextView.
    fn request_focus(&self) -> Result<bool, CallbackFailure>;
    /// Keeps selection dragging in the current parent's input target.
    fn disallow_interception(&self) -> Result<(), CallbackFailure>;
    /// Resolves the touched position through the current text layout.
    fn offset_at(&self, x: f32, y: f32) -> Result<i32, CallbackFailure>;
    /// Actual text view scroll coordinates.
    fn scroll(&self) -> [i32; 2];
    /// The same context's scaled touch slop.
    fn touch_slop(&self) -> Result<i32, CallbackFailure>;
    /// Scrolls to the requested coordinates, bounded by the visible lines.
    fn scroll_for_drag(&self, x: i32, y: i32) -> Result<(), CallbackFailure>;
    /// Cancels the original View long press and its Editor action-up completion.
    fn cancel_long_press(&self) -> Result<(), CallbackFailure>;
    /// Keeps the collapsed caret inside the current viewport.
    fn move_cursor_to_visible_offset(&self) -> Result<(), CallbackFailure>;
}

/// The View properties used by hardware cursor and page movement.
pub trait MovementKeyTarget {
    /// Whether layout offsets require translation to the buffer.
    fn has_offset_mapping(&self) -> bool;
    /// Height of the current global visible rectangle, or zero if clipped out.
    fn page_height(&self) -> Result<i32, CallbackFailure>;
}

/// TextView's original movement initialization, selection policy and focus
/// hooks on its same Spannable allocation; text and span state stay in that owner.
pub trait MovementMethod: Send + Sync {
    /// Initializes movement state on the actual caller's Spannable, propagating
    /// its original selection/span callback failures.
    fn initialize(&self, text: &dyn Spannable) -> Result<(), CallbackFailure>;
    /// Reports whether this method permits arbitrary text selection.
    fn can_select_arbitrarily(&self) -> bool;
    /// Runs the original focus hook with the actual direction and Layout
    /// presence; any selection changes affect this same text allocation.
    fn on_take_focus(&self, text: &dyn Spannable, direction: i32, has_layout: bool)
        -> Result<(), CallbackFailure>;
    /// Delivers the touch to this same original movement method and buffer.
    fn on_touch_event(&self, widget: &dyn MovementTouchTarget, text: &dyn Spannable,
        event: &MotionEvent) -> Result<bool, CallbackFailure>;
    /// Original MovementMethod.onKeyDown on the same Spannable.
    fn on_key_down(&self, widget: &dyn MovementKeyTarget, text: &dyn Spannable,
        layout: &dyn SelectionLayout, key_code: i32, event: &KeyEvent)
        -> Result<bool, CallbackFailure>;
    /// Original MovementMethod.onKeyOther, which handles repeated movement.
    fn on_key_other(&self, widget: &dyn MovementKeyTarget, text: &dyn Spannable,
        layout: &dyn SelectionLayout, event: &KeyEvent) -> Result<bool, CallbackFailure>;
    /// Original MovementMethod.onKeyUp on the same Spannable.
    fn on_key_up(&self, text: &dyn Spannable, key_code: i32) -> Result<bool, CallbackFailure>;
}
/// Original ArrowKeyMovementMethod class instance, shared across its TextViews.
pub struct ArrowKeyMovementMethod { _allocation: u8 }
static INSTANCE: Lazy<Arc<ArrowKeyMovementMethod>> =
    Lazy::new(|| Arc::new(ArrowKeyMovementMethod { _allocation: 0 }));
impl ArrowKeyMovementMethod {
    /// Returns the same class-static singleton; each TextView keeps its own text.
    pub fn get_instance() -> Arc<Self> { INSTANCE.clone() }
}
impl MovementMethod for ArrowKeyMovementMethod {
    fn on_key_down(&self, widget: &dyn MovementKeyTarget, text: &dyn Spannable,
        layout: &dyn SelectionLayout, key_code: i32, event: &KeyEvent)
        -> Result<bool, CallbackFailure> {
        let meta = movement_meta_state(text, event)?;
        let handled = handle_movement_key(widget, text, layout, key_code, meta)?;
        if handled {
            finish_movement(text)?;
        }
        Ok(handled)
    }

    fn on_key_other(&self, widget: &dyn MovementKeyTarget, text: &dyn Spannable,
        layout: &dyn SelectionLayout, event: &KeyEvent) -> Result<bool, CallbackFailure> {
        let meta = movement_meta_state(text, event)?;
        let code = event.key_code();
        if code == 0 || event.action() != 2 {
            return Ok(false);
        }
        let mut handled = false;
        for _ in 0..event.repeat_count() {
            if !handle_movement_key(widget, text, layout, code, meta)? {
                break;
            }
            handled = true;
        }
        if handled {
            finish_movement(text)?;
        }
        Ok(handled)
    }
    /// BaseMovementMethod.onKeyUp always returns false.
    fn on_key_up(&self, _text: &dyn Spannable, _key_code: i32) -> Result<bool, CallbackFailure> { Ok(false) }
    fn initialize(&self, text: &dyn Spannable) -> Result<(), CallbackFailure> {
        crate::native_spannable::selection::set_selection(text, 0)
    }
    fn can_select_arbitrarily(&self) -> bool { true }
    fn on_take_focus(&self, text: &dyn Spannable, direction: i32, has_layout: bool)
        -> Result<(), CallbackFailure> {
        if direction & (2 | 130) == 0 || !has_layout {
            let end = text.len()?;
            crate::native_spannable::selection::set_selection(text, end)?;
        }
        Ok(())
    }

    fn on_touch_event(&self, widget: &dyn MovementTouchTarget, text: &dyn Spannable,
        event: &MotionEvent) -> Result<bool, CallbackFailure> {
        let action = event.action();
        let was_selecting = is_selecting(text)?;
        let (handled, initial) = touch_drag(widget, text, event)?;
        if widget.did_touch_focus_select() {
            return Ok(handled);
        }
        if action == 0 && is_selecting(text)? {
            if !widget.focused() && !widget.request_focus()? {
                return Ok(handled);
            }
            let point = event.point(0)?;
            let offset = widget.offset_at(point.x, point.y)?;
            text.set_span(LAST_TAP_DOWN.clone(), TextRange { start: offset, end: offset }, 0x22)?;
            widget.disallow_interception()?;
        } else if widget.focused() {
            if action == 2 && handled && is_selecting(text)? {
                widget.cancel_long_press()?;
                extend_touch_selection(widget, text, event)?;
                return Ok(true);
            }
            if action == 1 {
                if initial.is_some_and(|initial| initial.into_iter().zip(widget.scroll())
                    .any(|(old, next)| old >= 0 && old != next)) {
                    widget.move_cursor_to_visible_offset()?;
                    return Ok(true);
                }
                if was_selecting {
                    extend_touch_selection(widget, text, event)?;
                    text.remove_span(&LAST_TAP_DOWN, 0)?;
                }
                super::meta_key::adjust_after_keypress(Some(text))?;
                super::meta_key::reset_locked(Some(text))?;
                return Ok(true);
            }
        }
        Ok(handled)
    }
}

static LAST_TAP_DOWN: Lazy<Span> = Lazy::new(|| Span::new(NoCopySpan::new()));

fn movement_meta_state(text: &dyn Spannable, event: &KeyEvent) -> Result<i32, CallbackFailure> {
    let mut state = event.meta_state();
    if !matches!(key_character_map(event)?.key_character_map_keyboard_type(), 4 | 5) {
        state |= meta_key::get_meta_states(Some(text.as_text()))?;
    }
    const ALT_AND_SYM_LOCKED: i32 = 0x600;
    const SHIFT_MASK: i32 = 0xc1;
    Ok(KeyEvent::normalize_meta_state(state & !ALT_AND_SYM_LOCKED) & !SHIFT_MASK)
}

fn finish_movement(text: &dyn Spannable) -> Result<(), CallbackFailure> {
    meta_key::adjust_after_keypress(Some(text))?;
    meta_key::reset_locked(Some(text))
}

enum Movement {
    Left,
    Right,
    Up,
    Down,
    LeftWord,
    RightWord,
    LineStart,
    LineEnd,
    Top,
    Bottom,
    PreviousParagraph,
    NextParagraph,
    PageUp,
    PageDown,
}

fn handle_movement_key(widget: &dyn MovementKeyTarget, text: &dyn Spannable,
    layout: &dyn SelectionLayout, code: i32, meta: i32) -> Result<bool, CallbackFailure> {
    use Movement::*;
    const DPAD_UP: i32 = 19;
    const DPAD_DOWN: i32 = 20;
    const DPAD_LEFT: i32 = 21;
    const DPAD_RIGHT: i32 = 22;
    const PAGE_UP: i32 = 92;
    const PAGE_DOWN: i32 = 93;
    const MOVE_HOME: i32 = 122;
    const MOVE_END: i32 = 123;
    const ALT: i32 = 0x02;
    const CTRL: i32 = 0x1000;
    let modifiers = if KeyEvent::meta_state_has_modifiers(meta, 0)? {
        0
    } else if KeyEvent::meta_state_has_modifiers(meta, CTRL)? {
        CTRL
    } else if KeyEvent::meta_state_has_modifiers(meta, ALT)? {
        ALT
    } else {
        return Ok(false);
    };
    let movement = match (code, modifiers) {
        (DPAD_LEFT, 0) => Left,
        (DPAD_RIGHT, 0) => Right,
        (DPAD_UP, 0) => Up,
        (DPAD_DOWN, 0) => Down,
        (DPAD_LEFT, CTRL) => LeftWord,
        (DPAD_RIGHT, CTRL) => RightWord,
        (DPAD_LEFT, ALT) | (MOVE_HOME, 0) => LineStart,
        (DPAD_RIGHT, ALT) | (MOVE_END, 0) => LineEnd,
        (DPAD_UP | PAGE_UP, ALT) | (MOVE_HOME, CTRL) => Top,
        (DPAD_DOWN | PAGE_DOWN, ALT) | (MOVE_END, CTRL) => Bottom,
        (DPAD_UP, CTRL) => PreviousParagraph,
        (DPAD_DOWN, CTRL) => NextParagraph,
        (PAGE_UP, 0) => PageUp,
        (PAGE_DOWN, 0) => PageDown,
        _ => return Ok(false),
    };
    if !matches!(movement, Top | Bottom | LeftWord | RightWord) && widget.has_offset_mapping() {
        return Ok(false);
    }
    let selecting = is_selecting(text)?;
    match movement {
        Left if selecting => selection::extend_left(text, layout),
        Left => selection::move_left(text, layout),
        Right if selecting => selection::extend_right(text, layout),
        Right => selection::move_right(text, layout),
        Up if selecting => selection::extend_up(text, layout),
        Up => selection::move_up(text, layout),
        Down if selecting => selection::extend_down(text, layout),
        Down => selection::move_down(text, layout),
        LineStart if selecting => selection::extend_to_left_edge(text, layout),
        LineStart => selection::move_to_left_edge(text, layout),
        LineEnd if selecting => selection::extend_to_right_edge(text, layout),
        LineEnd => selection::move_to_right_edge(text, layout),
        PreviousParagraph if selecting => selection::extend_to_paragraph_start(text),
        PreviousParagraph => selection::move_to_paragraph_start(text, layout),
        NextParagraph if selecting => selection::extend_to_paragraph_end(text),
        NextParagraph => selection::move_to_paragraph_end(text, layout),
        Top | Bottom => {
            let edge = if matches!(movement, Top) { 0 } else { text.len()? };
            if selecting {
                selection::extend_selection(text, edge)?;
            } else {
                selection::set_selection(text, edge)?;
            }
            Ok(true)
        }
        LeftWord | RightWord => {
            let source = text.as_text();
            let end = selection::get_selection_end(Some(source))?;
            let words = WordIterator::new(source, TextRange { start: end, end })?;
            if matches!(movement, LeftWord) {
                selection::move_to_preceding(text, &words, selecting)
            } else {
                selection::move_to_following(text, &words, selecting)
            }
        }
        PageUp | PageDown => move_page(widget, text, layout, selecting, matches!(movement, PageDown)),
    }
}

fn move_page(widget: &dyn MovementKeyTarget, text: &dyn Spannable, layout: &dyn SelectionLayout,
    selecting: bool, down: bool) -> Result<bool, CallbackFailure> {
    let selection_end = || selection::get_selection_end(Some(text.as_text()));
    let mut previous = selection_end()?;
    let current_y = layout.line_top(layout.line_for_offset(previous)?)?;
    let page_height = widget.page_height()?;
    let target_y = if down { current_y.wrapping_add(page_height) }
        else { current_y.wrapping_sub(page_height) };
    let mut handled = false;
    loop {
        match (down, selecting) {
            (false, false) => selection::move_up(text, layout)?,
            (false, true) => selection::extend_up(text, layout)?,
            (true, false) => selection::move_down(text, layout)?,
            (true, true) => selection::extend_down(text, layout)?,
        };
        let next = selection_end()?;
        if next == previous {
            break;
        }
        handled = true;
        let y = layout.line_top(layout.line_for_offset(next)?)?;
        if (down && y >= target_y) || (!down && y <= target_y) {
            break;
        }
        previous = next;
    }
    Ok(handled)
}

fn is_selecting(text: &dyn Spannable) -> Result<bool, CallbackFailure> {
    let text = Some(text.as_text());
    Ok(super::meta_key::get_meta_state(text, super::meta_key::SHIFT)? == 1
        || super::meta_key::get_meta_state(text, super::meta_key::SELECTING)? != 0)
}

fn extend_touch_selection(widget: &dyn MovementTouchTarget, text: &dyn Spannable,
    event: &MotionEvent) -> Result<(), CallbackFailure> {
    let start = text.span_start(&LAST_TAP_DOWN)?;
    let point = event.point(0)?;
    let end = widget.offset_at(point.x, point.y)?;
    selection::set_selection_range(text, start.min(end), start.max(end))
}

struct DragState {
    initial_scroll: [i32; 2],
    current: Mutex<DragPosition>,
}

struct DragPosition {
    x: f32,
    y: f32,
    far_enough: bool,
    used: bool,
}

impl SpanObject for DragState {
    fn as_any(&self) -> &dyn Any { self }
    fn no_copy(&self) -> bool { true }
}

fn touch_drag(widget: &dyn MovementTouchTarget, text: &dyn Spannable, event: &MotionEvent)
    -> Result<(bool, Option<[i32; 2]>), CallbackFailure> {
    let action = event.action_masked();
    if !matches!(action, 0 | 1 | 2) { return Ok((false, None)); }
    let states = text.get_spans_rooted(TextRange { start: 0, end: text.len()? },
        Some(SpanKind::of::<DragState>()), true)?;
    let state = states.first().and_then(|entry| entry.span().object().as_any().downcast_ref::<DragState>());
    if action != 2 {
        for span in &states { text.remove_span(span.span(), 0)?; }
        if action == 0 {
            let point = event.point(0)?;
            let state = DragState { initial_scroll: widget.scroll(), current: Mutex::new(DragPosition {
                x: point.x, y: point.y, far_enough: false, used: false,
            }) };
            text.set_span(Span::new(Arc::new(state)), TextRange { start: 0, end: 0 }, 0x11)?;
            return Ok((true, None));
        }
        return Ok(match state {
            Some(state) => (state.current.lock().unwrap_or_else(
                std::sync::PoisonError::into_inner).used, Some(state.initial_scroll)),
            _ => (false, None),
        });
    }
    let Some(state) = state else { return Ok((false, None)); };
    let point = event.point(0)?;
    let slop = widget.touch_slop()? as f32;
    let (dx, dy) = {
        let mut current = state.current.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let dx = point.x - current.x;
        let dy = point.y - current.y;
        current.far_enough |= dx.abs() >= slop || dy.abs() >= slop;
        if !current.far_enough { return Ok((false, None)); }
        current.used = true;
        current.x = point.x;
        current.y = point.y;
        (dx, dy)
    };
    let [x, y] = widget.scroll();
    let (dx, dy) = if event.meta_state() & 1 != 0 || is_selecting(text)? { (dx, dy) } else { (-dx, -dy) };
    widget.scroll_for_drag(x.wrapping_add(dx as i32), y.wrapping_add(dy as i32))?;
    if widget.scroll() != [x, y] { widget.cancel_long_press()?; }
    Ok((true, None))
}
