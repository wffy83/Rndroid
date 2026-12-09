// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Selection marker identities, memory watcher and physical caret moves.
use native_handler_runtime::CallbackFailure;
use crate::native_spannable::{Editable, NoCopySpan, Span, SpanKind, SpanObject, Spannable,
    Text, TextChange, TextRange, TextWatcher};
use once_cell::sync::Lazy;
use std::any::Any;
use std::sync::{Arc, Weak};

// Original class initializer order: MEMORY first, then public START and END.
static MARKERS: Lazy<[Arc<NoCopySpan>; 3]> = Lazy::new(||
    [NoCopySpan::new(), NoCopySpan::new(), NoCopySpan::new()]);
/// The actual shared SELECTION_START object, not an integer position/marker ID.
pub fn start_marker() -> Span { NoCopySpan::span(&MARKERS[1]) }
/// The actual shared SELECTION_END object.
pub fn end_marker() -> Span { NoCopySpan::span(&MARKERS[2]) }
fn memory_marker() -> Span { NoCopySpan::span(&MARKERS[0]) }
fn position(text: Option<&dyn Text>, marker: Span) -> Result<i32, CallbackFailure> {
    match text.and_then(Text::spanned) { Some(text) => text.span_start(&marker), None => Ok(-1) }
}
/// Original getSelectionStart; null/non-Spanned returns -1.
pub fn get_selection_start(text: Option<&dyn Text>) -> Result<i32, CallbackFailure> { position(text, start_marker()) }
/// Original getSelectionEnd uses the END marker's START offset.
pub fn get_selection_end(text: Option<&dyn Text>) -> Result<i32, CallbackFailure> { position(text, end_marker()) }
fn get_memory(text: &dyn Text) -> Result<i32, CallbackFailure> { position(Some(text), memory_marker()) }
fn remove_memory(text: &dyn Spannable) -> Result<(), CallbackFailure> {
    text.remove_span(&memory_marker(), 0)?;
    let snapshot = text.get_spans_rooted(TextRange { start: 0, end: text.len()? }, Some(SpanKind::of::<MemoryTextWatcher>()), true)?;
    for span in &snapshot { text.remove_span(span.span(), 0)?; }
    Ok(())
}
fn update_memory(text: &dyn Spannable, memory: i32) -> Result<(), CallbackFailure> {
    if memory > -1 {
        let current = get_memory(text.as_spanned().as_text())?;
        if memory != current {
            text.set_span(memory_marker(), TextRange { start: memory, end: memory }, 0x22)?;
            if current == -1 {
                let watcher = Arc::new_cyclic(|same| MemoryTextWatcher { same: same.clone() });
                text.set_span(Span::new(watcher), TextRange { start: 0, end: text.len()? }, 0x12)?;
            }
        }
        Ok(())
    } else { remove_memory(text) }
}
/// Original two-endpoint setSelection; START commit/callback precedes END.
pub fn set_selection_range(text: &dyn Spannable, start: i32, end: i32) -> Result<(), CallbackFailure> {
    set_with_memory(text, [start, end], -1)
}
fn set_with_memory(text: &dyn Spannable, range: [i32; 2], memory: i32) -> Result<(), CallbackFailure> {
    let old_start = get_selection_start(Some(text.as_spanned().as_text()))?;
    let old_end = get_selection_end(Some(text.as_spanned().as_text()))?;
    let [start, end] = range;
    if old_start != start || old_end != end {
        text.set_span(start_marker(), TextRange { start, end: start }, 0x22 | 0x200)?;
        text.set_span(end_marker(), TextRange { start: end, end }, 0x22)?;
        update_memory(text, memory)?;
    }
    Ok(())
}
/// Original collapsed setSelection.
pub fn set_selection(text: &dyn Spannable, index: i32) -> Result<(), CallbackFailure> { set_selection_range(text, index, index) }
/// Original selectAll.
pub fn select_all(text: &dyn Spannable) -> Result<(), CallbackFailure> { set_selection_range(text, 0, text.len()?) }
/// Original extendSelection, updating memory even when the edge did not change.
pub fn extend_selection(text: &dyn Spannable, index: i32) -> Result<(), CallbackFailure> { extend_with_memory(text, index, -1) }
fn extend_with_memory(text: &dyn Spannable, index: i32, memory: i32) -> Result<(), CallbackFailure> {
    if text.span_start(&end_marker())? != index {
        text.set_span(end_marker(), TextRange { start: index, end: index }, 0x22)?;
    }
    update_memory(text, memory)
}
/// Original removeSelection; START's INTERMEDIATE bit suppresses its removal callback.
pub fn remove_selection(text: &dyn Spannable) -> Result<(), CallbackFailure> {
    text.remove_span(&start_marker(), 0x200)?; text.remove_span(&end_marker(), 0)?; remove_memory(text)
}
/// Original MemoryTextWatcher; snapshot Arc keeps the actual `this` alive.
pub struct MemoryTextWatcher { same: Weak<Self> }
impl SpanObject for MemoryTextWatcher {
    fn as_any(&self) -> &dyn Any { self }
    fn text_watcher(&self) -> Option<&dyn TextWatcher> { Some(self) }
}
impl TextWatcher for MemoryTextWatcher {
    fn before_text_changed(&self, _text: &dyn Text, _change: TextChange) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_text_changed(&self, _text: &dyn Text, _change: TextChange) -> Result<(), CallbackFailure> { Ok(()) }
    fn after_text_changed(&self, text: &dyn Editable) -> Result<(), CallbackFailure> {
        text.remove_span(&memory_marker(), 0)?;
        let same = self.same.upgrade().expect("same actual MemoryTextWatcher callback allocation");
        text.remove_span(&Span::new(same), 0)
    }
}
/// Same actual Layout virtual queries required by Selection, not another layout engine.
pub trait SelectionLayout {
    /// Original getLineForOffset.
    fn line_for_offset(&self, offset: i32) -> Result<i32, CallbackFailure>;
    /// Original getLineCount.
    fn line_count(&self) -> Result<i32, CallbackFailure>;
    /// Original getLineTop.
    fn line_top(&self, line: i32) -> Result<i32, CallbackFailure>;
    /// Original getParagraphDirection.
    fn paragraph_direction(&self, line: i32) -> Result<i32, CallbackFailure>;
    /// Original getPrimaryHorizontal.
    fn primary_horizontal(&self, offset: i32) -> Result<f32, CallbackFailure>;
    /// Original getOffsetForHorizontal.
    fn offset_for_horizontal(&self, line: i32, x: f32) -> Result<i32, CallbackFailure>;
    /// Original getLineStart.
    fn line_start(&self, line: i32) -> Result<i32, CallbackFailure>;
    /// Original getLineEnd.
    fn line_end(&self, line: i32) -> Result<i32, CallbackFailure>;
    /// Original physical getOffsetToLeftOf.
    fn offset_to_left_of(&self, offset: i32) -> Result<i32, CallbackFailure>;
    /// Original physical getOffsetToRightOf.
    fn offset_to_right_of(&self, offset: i32) -> Result<i32, CallbackFailure>;
}
fn move_and_memory(text: &dyn Spannable, layout: &dyn SelectionLayout, line: i32,
    end: i32, direction: i32, extend: bool) -> Result<(), CallbackFailure> {
    let (offset, memory) = if layout.paragraph_direction(line)? == layout.paragraph_direction(line + direction)? {
        let memory = get_memory(text.as_spanned().as_text())?;
        let memory = if memory > -1 { memory } else { end };
        (layout.offset_for_horizontal(line + direction, layout.primary_horizontal(memory)?)?, memory)
    } else { (layout.line_start(line + direction)?, -1) };
    if extend { extend_with_memory(text, offset, memory) } else { set_with_memory(text, [offset, offset], memory) }
}
/// Original moveUp.
pub fn move_up(text: &dyn Spannable, layout: &dyn SelectionLayout) -> Result<bool, CallbackFailure> {
    let start = get_selection_start(Some(text.as_spanned().as_text()))?;
    let end = get_selection_end(Some(text.as_spanned().as_text()))?;
    if start != end {
        let minimum = start.min(end); let maximum = start.max(end);
        set_selection(text, minimum)?; return Ok(!(minimum == 0 && maximum == text.len()?));
    }
    let line = layout.line_for_offset(end)?;
    if line > 0 { move_and_memory(text, layout, line, end, -1, false)?; return Ok(true); }
    if end != 0 { set_selection(text, 0)?; return Ok(true); }
    Ok(false)
}
/// Original moveDown.
pub fn move_down(text: &dyn Spannable, layout: &dyn SelectionLayout) -> Result<bool, CallbackFailure> {
    let start = get_selection_start(Some(text.as_spanned().as_text()))?;
    let end = get_selection_end(Some(text.as_spanned().as_text()))?;
    if start != end {
        let minimum = start.min(end); let maximum = start.max(end);
        set_selection(text, maximum)?; return Ok(!(minimum == 0 && maximum == text.len()?));
    }
    let line = layout.line_for_offset(end)?;
    if line < layout.line_count()? - 1 { move_and_memory(text, layout, line, end, 1, false)?; return Ok(true); }
    if end != text.len()? { set_selection(text, text.len()?)?; return Ok(true); }
    Ok(false)
}
fn choose_horizontal(layout: &dyn SelectionLayout, direction: i32, offsets: [i32; 2]) -> Result<i32, CallbackFailure> {
    let [first, second] = offsets;
    let line1 = layout.line_for_offset(first)?; let line2 = layout.line_for_offset(second)?;
    if line1 == line2 {
        let x1 = layout.primary_horizontal(first)?; let x2 = layout.primary_horizontal(second)?;
        Ok(if (direction < 0 && x1 < x2) || (direction >= 0 && x1 > x2) { first } else { second })
    } else {
        let line = layout.line_for_offset(first)?;
        Ok(if layout.paragraph_direction(line)? == direction { first.max(second) } else { first.min(second) })
    }
}
fn move_horizontal(text: &dyn Spannable, layout: &dyn SelectionLayout, direction: i32) -> Result<bool, CallbackFailure> {
    let start = get_selection_start(Some(text.as_spanned().as_text()))?;
    let end = get_selection_end(Some(text.as_spanned().as_text()))?;
    if start != end { set_selection(text, choose_horizontal(layout, direction, [start, end])?)?; return Ok(true); }
    let offset = if direction < 0 { layout.offset_to_left_of(end)? } else { layout.offset_to_right_of(end)? };
    if offset != end { set_selection(text, offset)?; return Ok(true); }
    Ok(false)
}
/// Original moveLeft.
pub fn move_left(text: &dyn Spannable, layout: &dyn SelectionLayout) -> Result<bool, CallbackFailure> { move_horizontal(text, layout, -1) }
/// Original moveRight.
pub fn move_right(text: &dyn Spannable, layout: &dyn SelectionLayout) -> Result<bool, CallbackFailure> { move_horizontal(text, layout, 1) }
/// Original extendUp returns true even when no movement occurred.
pub fn extend_up(text: &dyn Spannable, layout: &dyn SelectionLayout) -> Result<bool, CallbackFailure> {
    let end = get_selection_end(Some(text.as_spanned().as_text()))?; let line = layout.line_for_offset(end)?;
    if line > 0 { move_and_memory(text, layout, line, end, -1, true)?; }
    else if end != 0 { extend_selection(text, 0)?; }
    Ok(true)
}
/// Original extendDown returns true even when no movement occurred.
pub fn extend_down(text: &dyn Spannable, layout: &dyn SelectionLayout) -> Result<bool, CallbackFailure> {
    let end = get_selection_end(Some(text.as_spanned().as_text()))?; let line = layout.line_for_offset(end)?;
    if line < layout.line_count()? - 1 { move_and_memory(text, layout, line, end, 1, true)?; }
    else if end != text.len()? { extend_selection(text, text.len()?)?; }
    Ok(true)
}
/// Original extendLeft.
pub fn extend_left(text: &dyn Spannable, layout: &dyn SelectionLayout) -> Result<bool, CallbackFailure> {
    let end = get_selection_end(Some(text.as_spanned().as_text()))?; let to = layout.offset_to_left_of(end)?;
    if to != end { extend_selection(text, to)?; } Ok(true)
}
/// Original extendRight.
pub fn extend_right(text: &dyn Spannable, layout: &dyn SelectionLayout) -> Result<bool, CallbackFailure> {
    let end = get_selection_end(Some(text.as_spanned().as_text()))?; let to = layout.offset_to_right_of(end)?;
    if to != end { extend_selection(text, to)?; } Ok(true)
}
fn edge(text: &dyn Spannable, layout: &dyn SelectionLayout, direction: i32) -> Result<i32, CallbackFailure> {
    let point = get_selection_end(Some(text.as_spanned().as_text()))?; let line = layout.line_for_offset(point)?;
    if direction * layout.paragraph_direction(line)? < 0 { layout.line_start(line) }
    else { let end = layout.line_end(line)?; Ok(if line == layout.line_count()? - 1 { end } else { end - 1 }) }
}
/// Original moveToLeftEdge.
pub fn move_to_left_edge(text: &dyn Spannable, layout: &dyn SelectionLayout) -> Result<bool, CallbackFailure> {
    set_selection(text, edge(text, layout, -1)?)?; Ok(true)
}
/// Original moveToRightEdge.
pub fn move_to_right_edge(text: &dyn Spannable, layout: &dyn SelectionLayout) -> Result<bool, CallbackFailure> {
    set_selection(text, edge(text, layout, 1)?)?; Ok(true)
}
/// Original extendToLeftEdge.
pub fn extend_to_left_edge(text: &dyn Spannable, layout: &dyn SelectionLayout) -> Result<bool, CallbackFailure> {
    extend_selection(text, edge(text, layout, -1)?)?; Ok(true)
}
/// Original extendToRightEdge.
pub fn extend_to_right_edge(text: &dyn Spannable, layout: &dyn SelectionLayout) -> Result<bool, CallbackFailure> {
    extend_selection(text, edge(text, layout, 1)?)?; Ok(true)
}
/// Same original word/grapheme iterator, not another ICU or caret implementation.
pub trait PositionIterator {
    /// Original preceding, with -1 for DONE.
    fn preceding(&self, offset: i32) -> Result<i32, CallbackFailure>;
    /// Original following, with -1 for DONE.
    fn following(&self, offset: i32) -> Result<i32, CallbackFailure>;
}
/// Original moveToPreceding returns true even for DONE.
pub fn move_to_preceding(text: &dyn Spannable, iterator: &dyn PositionIterator, extend: bool) -> Result<bool, CallbackFailure> {
    let offset = iterator.preceding(get_selection_end(Some(text.as_spanned().as_text()))?)?;
    if offset != -1 { if extend { extend_selection(text, offset)?; } else { set_selection(text, offset)?; } } Ok(true)
}
/// Original moveToFollowing returns true even for DONE.
pub fn move_to_following(text: &dyn Spannable, iterator: &dyn PositionIterator, extend: bool) -> Result<bool, CallbackFailure> {
    let offset = iterator.following(get_selection_end(Some(text.as_spanned().as_text()))?)?;
    if offset != -1 { if extend { extend_selection(text, offset)?; } else { set_selection(text, offset)?; } } Ok(true)
}
fn paragraph_start(text: &dyn Spannable, end: i32) -> Result<i32, CallbackFailure> {
    let found = crate::native_spannable::text_utils::last_index_of_from(Some(text.as_spanned().as_text()),
        b'\n' as u16, end.wrapping_sub(1))?;
    Ok(if found == -1 { 0 } else { found })
}
fn paragraph_end(text: &dyn Spannable, end: i32) -> Result<i32, CallbackFailure> {
    let found = crate::native_spannable::text_utils::index_of_from(Some(text.as_spanned().as_text()),
        b'\n' as u16, end.wrapping_add(1))?;
    if found == -1 { text.len() } else { Ok(found) }
}
/// Original moveToParagraphStart.
pub fn move_to_paragraph_start(text: &dyn Spannable, layout: &dyn SelectionLayout) -> Result<bool, CallbackFailure> {
    let start = get_selection_start(Some(text.as_spanned().as_text()))?;
    let end = get_selection_end(Some(text.as_spanned().as_text()))?;
    if start != end { set_selection(text, choose_horizontal(layout, -1, [start, end])?)?; return Ok(true); }
    let offset = paragraph_start(text, start)?;
    if offset != end { set_selection(text, offset)?; return Ok(true); } Ok(false)
}
/// Original moveToParagraphEnd.
pub fn move_to_paragraph_end(text: &dyn Spannable, layout: &dyn SelectionLayout) -> Result<bool, CallbackFailure> {
    let start = get_selection_start(Some(text.as_spanned().as_text()))?;
    let end = get_selection_end(Some(text.as_spanned().as_text()))?;
    if start != end { set_selection(text, choose_horizontal(layout, 1, [start, end])?)?; return Ok(true); }
    let offset = paragraph_end(text, end)?;
    if offset != end { set_selection(text, offset)?; return Ok(true); } Ok(false)
}
/// Original extendToParagraphStart.
pub fn extend_to_paragraph_start(text: &dyn Spannable) -> Result<bool, CallbackFailure> {
    let end = get_selection_end(Some(text.as_spanned().as_text()))?; let offset = paragraph_start(text, end)?;
    if offset != end { extend_selection(text, offset)?; return Ok(true); } Ok(false)
}
/// Original extendToParagraphEnd.
pub fn extend_to_paragraph_end(text: &dyn Spannable) -> Result<bool, CallbackFailure> {
    let end = get_selection_end(Some(text.as_spanned().as_text()))?; let offset = paragraph_end(text, end)?;
    if offset != end { extend_selection(text, offset)?; return Ok(true); } Ok(false)
}
