// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/text/Layout.java
// Copyright (C) 2006 The Android Open Source Project

//! Original Layout superclass queries over the actual subclass object. The
//! subclass keeps its original line table/state; no second layout authority.
mod geometry;
mod drawing;
mod selection;
mod highlight;
pub use highlight::{HighlightPaint, HighlightPaths, HighlightPaints, Highlights};
use super::{android_bidi::{self, Directions}, text_line::{Set, TextLine},
    tab_stops::TabStops, Alignment, TextDirection};
use native_handler_runtime::CallbackFailure;
use crate::native_spannable::{SpanKind, SpanLease, TextLease, TextRange, TextRef};
use crate::native_text_paint::TextPaint;
use std::sync::{Arc, Mutex};

/// Owns the actual Layout. Its fields already own their text and paint data.
#[derive(Clone)]
pub struct LayoutLease { layout: Arc<dyn Layout> }
impl LayoutLease {
    /// Transfers the actual allocation into an independent Layout reference.
    pub fn new(layout: Arc<dyn Layout>) -> Self { Self { layout } }
    /// Borrows the original concrete Layout through its superclass methods.
    pub fn layout(&self) -> &dyn Layout { self.layout.as_ref() }
    /// Shares the actual allocation with its original field owner.
    pub fn resident(&self) -> Arc<dyn Layout> { self.layout.clone() }

    /// Borrows the held receiver without issuing a publisher or selecting fields.
    pub fn read(&self) -> LayoutRead<'_> { LayoutRead::new(&self.layout) }
    /// Original getText independently owns the actual text chosen at this read.
    pub fn text(&self) -> Result<Option<TextLease>, CallbackFailure> { self.read().text() }
}
/// A synchronous borrow of an already owned Layout, confined to its owner.
/// Each original getter reads the current real field at that call point.
pub struct LayoutRead<'a> { layout: &'a Arc<dyn Layout>, _owner: std::marker::PhantomData<std::rc::Rc<()>> }
impl<'a> LayoutRead<'a> {
    /// Borrows the actual strong receiver. No metadata grants its lifetime.
    pub fn new(layout: &'a Arc<dyn Layout>) -> Self { Self { layout, _owner: std::marker::PhantomData } }
    /// Runs a synchronous operation on the borrowed receiver.
    pub fn with<R>(&self, operation: impl FnOnce(&Self) -> Result<R, CallbackFailure>) -> Result<R, CallbackFailure> {
        operation(self)
    }

    /// Reads the live original mText, retaining that actual old value for use.
    pub fn read_text(&self) -> Result<Option<LayoutTextRead>, CallbackFailure> {
        Ok(self.layout.resident_text().map(|text| text.rooted()))
    }
    /// Original getText returns this same independently owned sequence.
    pub fn text(&self) -> Result<Option<TextLease>, CallbackFailure> { self.read_text() }
}
impl<'a> std::ops::Deref for LayoutRead<'a> {
    type Target = dyn Layout + 'a;
    fn deref(&self) -> &Self::Target { self.layout.as_ref() }
}
/// A selected Layout text field is simply the actual owned text data.
pub type LayoutTextRead = TextLease;

/// Original abstract Layout, projected on the same Boring/Static/Dynamic object.
/// Virtual reads keep their original failures; final fields are read in place.
pub trait Layout: Send + Sync {
    /// Original concrete BoringLayout class fact and SAME allocation, used by
    /// TextView's saved-layout alias. It is not a converted/rebuilt layout.
    fn boring_layout(self: Arc<Self>) -> Option<Arc<super::BoringLayout>> { None }
    /// Original BoringLayout class fact for its two cached line-advance overrides.
    fn boring_value(&self) -> Option<&super::BoringLayout> { None }
    /// Original DynamicLayout class/cast on the SAME object, used by Editor's
    /// display-list block consumer; no replacement line table is constructed.
    fn dynamic_layout(self: Arc<Self>) -> Option<Arc<super::dynamic_layout::DynamicLayout>> { None }
    /// Original mText resident field. Public callers use `text` for escape roots.
    fn resident_text(&self) -> Option<TextRef>;
    /// Original nullable mPaint field, never a copied measurement Paint.
    fn paint(&self) -> Option<Arc<Mutex<TextPaint>>>;
    /// Original per-Layout mWorkPaint allocation.
    fn work_paint(&self) -> Arc<Mutex<TextPaint>>;
    /// Same actual subclass projected onto the original style-callback Layout.
    fn style_layout(&self) -> &dyn crate::native_text_style_interfaces::StyleLayout;
    /// Original lazily assigned mLineBackgroundSpans, on this same Layout.
    fn line_background_spans(&self) -> Arc<super::SpanSet>;
    /// Original final width getter.
    fn width(&self) -> i32;
    /// Original Layout.increaseWidthTo mutates the superclass width on this
    /// actual object and rejects only a reduction at the original point.
    fn increase_width_to(&self, width: i32) -> Result<(), CallbackFailure>;
    /// Original nullable alignment field.
    fn alignment(&self) -> Option<Alignment>;
    /// Original spacing multiplier.
    fn spacing_multiplier(&self) -> f32;
    /// Original spacing addition.
    fn spacing_add(&self) -> f32;
    /// Original text-direction heuristic field.
    fn text_direction(&self) -> Option<TextDirection>;
    /// Original mSpannedText class fact, not a speculative span query.
    fn is_spanned_text(&self) -> bool;
    /// Original current justification mode.
    fn justification_mode(&self) -> i32;
    /// Original abstract line count.
    fn line_count(&self) -> Result<i32, CallbackFailure>;
    /// Original abstract line top, including the line-count sentinel.
    fn line_top(&self, line: i32) -> Result<i32, CallbackFailure>;
    /// Original abstract line descent.
    fn line_descent(&self, line: i32) -> Result<i32, CallbackFailure>;
    /// Original abstract line start, including the final text-length sentinel.
    fn line_start(&self, line: i32) -> Result<i32, CallbackFailure>;
    /// Original abstract paragraph direction.
    fn paragraph_direction(&self, line: i32) -> Result<i32, CallbackFailure>;
    /// Original abstract line tab flag.
    fn line_contains_tab(&self, line: i32) -> Result<bool, CallbackFailure>;
    /// Original nullable Directions result.
    fn line_directions(&self, line: i32) -> Result<Option<Arc<Directions>>, CallbackFailure>;
    /// Original top padding getter.
    fn top_padding(&self) -> Result<i32, CallbackFailure>;
    /// Original bottom padding getter.
    fn bottom_padding(&self) -> Result<i32, CallbackFailure>;
    /// Original ellipsis start relative to the line.
    fn ellipsis_start(&self, line: i32) -> Result<i32, CallbackFailure>;
    /// Original ellipsis count.
    fn ellipsis_count(&self, line: i32) -> Result<i32, CallbackFailure>;
    /// Original superclass non-ellipsizing width.
    fn ellipsized_width(&self) -> i32 { self.width() }
    /// Original superclass no-start-hyphen edit.
    fn start_hyphen_edit(&self, _line: i32) -> Result<i32, CallbackFailure> { Ok(0) }
    /// Original superclass no-end-hyphen edit.
    fn end_hyphen_edit(&self, _line: i32) -> Result<i32, CallbackFailure> { Ok(0) }
    /// Original superclass zero indent; StaticLayout supplies its real override.
    fn indent_adjust(&self, _line: i32, _alignment: Alignment) -> Result<i32, CallbackFailure> { Ok(0) }
    /// Original superclass fallback-line-spacing flag.
    fn fallback_line_spacing_enabled(&self) -> Result<bool, CallbackFailure> { Ok(false) }
    /// Original superclass zero extra line spacing.
    fn line_extra(&self, _line: i32) -> Result<i32, CallbackFailure> { Ok(0) }

    /// Original getLineRangeForDraw and its negative-end empty sentinel.
    /// # Safety
    /// The hierarchy owner retains the same Canvas/Layout during virtual calls.
    unsafe fn line_range_for_draw(&self, canvas: &crate::native_render_node::canvas::DrawingCanvas<'_>)
        -> Result<[i32; 2], CallbackFailure> {
        drawing::line_range_for_draw(self, canvas)
    }



    /// Original getHeight dispatches both line getters on the actual subclass.
    fn height(&self) -> Result<i32, CallbackFailure> { self.line_top(self.line_count()?) }
    /// Original Layout.getHeight(boolean) ignores the cap argument.
    fn height_with_cap(&self, _cap: bool) -> Result<i32, CallbackFailure> { self.height() }
    /// Original getLineEnd is the next line-start virtual call.
    fn line_end(&self, line: i32) -> Result<i32, CallbackFailure> { self.line_start(line.wrapping_add(1)) }
    /// Original bottom overload, preserving both virtual calls' order.
    fn line_bottom(&self, line: i32, include_spacing: bool) -> Result<i32, CallbackFailure> {
        let next = self.line_top(line.wrapping_add(1))?;
        Ok(if include_spacing { next } else { next.wrapping_sub(self.line_extra(line)?) })
    }
    /// Original baseline uses the same next-line top and current descent.
    fn line_baseline(&self, line: i32) -> Result<i32, CallbackFailure> {
        Ok(self.line_top(line.wrapping_add(1))?.wrapping_sub(self.line_descent(line)?))
    }
    /// Original signed ascent query.
    fn line_ascent(&self, line: i32) -> Result<i32, CallbackFailure> {
        let top = self.line_top(line)?;
        Ok(top.wrapping_sub(self.line_top(line.wrapping_add(1))?.wrapping_sub(self.line_descent(line)?)))
    }
    /// Original bounds writes occur before the independent baseline query.
    fn line_bounds(&self, line: i32, bounds: Option<&mut [i32; 4]>) -> Result<i32, CallbackFailure> {
        if let Some(bounds) = bounds {
            bounds[0] = 0; bounds[1] = self.line_top(line)?;
            bounds[2] = self.width(); bounds[3] = self.line_top(line.wrapping_add(1))?;
        }
        self.line_baseline(line)
    }
    /// Original binary search by vertical position, with no extra range guard.
    fn line_for_vertical(&self, vertical: i32) -> Result<i32, CallbackFailure> {
        let mut high = self.line_count()?; let mut low = -1_i32;
        while high.wrapping_sub(low) > 1 {
            let guess = high.wrapping_add(low) / 2;
            if self.line_top(guess)? > vertical { high = guess; } else { low = guess; }
        }
        Ok(low.max(0))
    }
    /// Original binary search by text offset, including before/after-text values.
    fn line_for_offset(&self, offset: i32) -> Result<i32, CallbackFailure> {
        let mut high = self.line_count()?; let mut low = -1_i32;
        while high.wrapping_sub(low) > 1 {
            let guess = high.wrapping_add(low) / 2;
            if self.line_start(guess)? > offset { high = guess; } else { low = guess; }
        }
        Ok(low.max(0))
    }




    /// Original bidi-level boundary query, using singleton Directions identity.
    fn is_level_boundary(&self, offset: i32) -> Result<bool, CallbackFailure> {
        let line = self.line_for_offset(offset)?; let dirs = required_directions(self, line)?;
        if is_uniform(&dirs) { return Ok(false); }
        let start = self.line_start(line)?; let end = self.line_end(line)?;
        if offset == start || offset == end {
            let level = i32::from(self.paragraph_direction(line)? != 1);
            let run = if offset == start { 0 } else { dirs.run_count() - 1 };
            return Ok(dirs.run_level(run) != level);
        }
        Ok((0..dirs.run_count()).any(|index| dirs.run_start(index) == offset.wrapping_sub(start)))
    }
    /// Original out-of-range RTL query returns false after searching all runs.
    fn is_rtl_char_at(&self, offset: i32) -> Result<bool, CallbackFailure> {
        let line = self.line_for_offset(offset)?; let dirs = required_directions(self, line)?;
        if Arc::ptr_eq(&dirs, &android_bidi::all_ltr()) { return Ok(false); }
        if Arc::ptr_eq(&dirs, &android_bidi::all_rtl()) { return Ok(true); }
        let start = self.line_start(line)?;
        for run in 0..dirs.run_count() {
            let at = start.wrapping_add(dirs.run_start(run));
            if offset >= at && offset < at.wrapping_add(dirs.run_length(run)) { return Ok(dirs.is_run_rtl(run)); }
        }
        Ok(false)
    }
    /// Original run-range fallback starts at zero, even on a later line.
    fn run_range(&self, offset: i32) -> Result<TextRange, CallbackFailure> {
        let line = self.line_for_offset(offset)?; let dirs = required_directions(self, line)?;
        if is_uniform(&dirs) { return Ok(TextRange { start: 0, end: self.line_end(line)? }); }
        let start = self.line_start(line)?;
        for run in 0..dirs.run_count() {
            let at = start.wrapping_add(dirs.run_start(run)); let end = at.wrapping_add(dirs.run_length(run));
            if offset >= at && offset < end { return Ok(TextRange { start: at, end }); }
        }
        Ok(TextRange { start: 0, end: self.line_end(line)? })
    }
    /// Original trailing-previous choice at embedding-level transitions.
    fn primary_is_trailing_previous(&self, mut offset: i32) -> Result<bool, CallbackFailure> {
        let line = self.line_for_offset(offset)?; let start = self.line_start(line)?;
        let end = self.line_end(line)?; let dirs = required_directions(self, line)?;
        let mut at = -1;
        for run in 0..dirs.run_count() {
            let here = start.wrapping_add(dirs.run_start(run));
            let limit = here.wrapping_add(dirs.run_length(run)).min(end);
            if offset >= here && offset < limit { if offset > here { return Ok(false); }
                at = dirs.run_level(run); break; }
        }
        if at == -1 { at = i32::from(self.paragraph_direction(line)? != 1); }
        let mut before = -1;
        if offset == start { before = i32::from(self.paragraph_direction(line)? != 1); }
        else {
            offset = offset.wrapping_sub(1);
            for run in 0..dirs.run_count() {
                let here = start.wrapping_add(dirs.run_start(run));
                let limit = here.wrapping_add(dirs.run_length(run)).min(end);
                if offset >= here && offset < limit { before = dirs.run_level(run); break; }
            }
        }
        Ok(before < at)
    }



}

impl LayoutRead<'_> {
    /// Original Layout.drawText over the selected line range.
    /// # Safety
    /// The original UI owner serializes Canvas/field operations, but no field
    /// monitor spans virtual text, style, Layout or Canvas callbacks.
    unsafe fn draw_text_body(&self, canvas: &crate::native_render_node::canvas::DrawingCanvas<'_>,
        range: [i32; 2]) -> Result<(), CallbackFailure> {
        drawing::draw_text(self, canvas, range)
    }
    /// Original LineBackgroundSpan pass and normal-only cache recycle.
    /// # Safety
    /// Same actual Layout/Canvas/Paint and text roots survive callbacks/errors.
    unsafe fn draw_background_body(&self, canvas: &crate::native_render_node::canvas::DrawingCanvas<'_>,
        range: [i32; 2]) -> Result<(), CallbackFailure> {
        drawing::draw_background(self, canvas, range)
    }
    /// Original full Layout.draw sequence, with actual live highlight lists.
    /// # Safety
    /// Same original hierarchy/layout/list sources survive all callbacks and
    /// returned errors. Paint/Path field guards end before Canvas/Shader calls.
    unsafe fn draw_body(&self, canvas: &crate::native_render_node::canvas::DrawingCanvas<'_>,
        highlights: &Highlights<'_>) -> Result<(), CallbackFailure> {
        let range = self.line_range_for_draw(canvas)?;
        if range[1] < 0 { return Ok(()); }
        self.draw_without_text(canvas, highlights, range)?;
        self.draw_text(canvas, range)
    }
    /// Original drawBackground/highlight/selection pass without text.
    /// # Safety
    /// Same original whole/source and serial drawing contract as draw.
    unsafe fn draw_without_text_body(&self, canvas: &crate::native_render_node::canvas::DrawingCanvas<'_>,
        highlights: &Highlights<'_>, range: [i32; 2]) -> Result<(), CallbackFailure> {
        highlight::draw_without_text(self, canvas, highlights, range)
    }
    /// Original cursor path, including live shared meta-marker state reads.
    /// # Safety
    /// Actual Layout, destination Path and editable/source leases survive the
    /// original serial callbacks; no Path element guard spans a virtual read.
    unsafe fn cursor_path_body(&self, point: i32, path: Option<&mut crate::native_graphics_path::Path>,
        editing: Option<&dyn crate::native_spannable::Text>) -> Result<(), CallbackFailure> {
        selection::cursor_path(self, point, path, editing)
    }
    /// Original selection rectangles, dispatched in original visual-run order.
    /// # Safety
    /// Same actual Layout/text/Paint roots and bounded serial callback contract.
    unsafe fn selection_body(&self, range: TextRange,
        consumer: &mut dyn FnMut([f32; 4], i32) -> Result<(), CallbackFailure>) -> Result<(), CallbackFailure> {
        selection::selection(self, range, consumer)
    }
    /// Original getSelectionPath resets first even when start==end.
    /// # Safety
    /// Same owner as selection, with a live exclusive actual Path.
    unsafe fn selection_path_body(&self, range: TextRange, path: Option<&mut crate::native_graphics_path::Path>)
        -> Result<(), CallbackFailure> {
        let path = path.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        path.reset();
        self.selection(range, &mut |bounds, _direction| {
            path.add_rect(bounds, crate::native_graphics_path::Direction::Clockwise); Ok(())
        })
    }
    /// Original per-character four-coordinate bounds and partial output writes.
    /// # Safety
    /// Output is the original caller's bounded nonaliasing internal float array;
    /// it is not a substitute public array/foreign callback SDK lease.
    unsafe fn fill_character_bounds_body(&self, range: TextRange, output: Option<&mut [f32]>, offset: i32)
        -> Result<(), CallbackFailure> {
        geometry::fill_character_bounds(self, range, output, offset)
    }
    /// Original final-line exception and newline/trailing-space trimming.
    fn line_visible_end_body(&self, line: i32) -> Result<i32, CallbackFailure> {
        let start = self.line_start(line)?; let end = self.line_start(line.wrapping_add(1))?;
        visible_end(self, line, start, end)
    }
    /// Original last AlignmentSpan, including a legitimately null virtual result.
    fn paragraph_alignment_body(&self, line: i32) -> Result<Option<Alignment>, CallbackFailure> {
        let mut align = self.alignment();
        if self.is_spanned_text() {
            let text = required_text(self)?;
            let result = (|| {
                let spans = paragraph_spans(text.text(), TextRange { start: self.line_start(line)?,
                    end: self.line_end(line)? }, SpanKind::Alignment)?;
                let result = match spans.last() { Some(span) => span.call(|object|
                    object.alignment_span().expect("actual AlignmentSpan").alignment()), None => Ok(align) };
                result
            })();
            align = result?;
        }
        Ok(align)
    }
    /// Original effective leading margin and LeadingMarginSpan2 first-line rule.
    fn paragraph_leading_margin_body(&self, line: i32) -> Result<i32, CallbackFailure> {
        if !self.is_spanned_text() { return Ok(0); }
        let text = required_text(self)?;
        let spanned = text.text().spanned().expect("original mSpannedText");
        let start = self.line_start(line)?; let end = self.line_end(line)?;
        let span_end = spanned.next_span_transition(start, end, Some(SpanKind::LeadingMargin))?;
        let spans = paragraph_spans(text.text(), TextRange { start, end: span_end }, SpanKind::LeadingMargin)?;
        if spans.is_empty() { return Ok(0); }
        let mut first = start == 0 || text.text().char_at(start.wrapping_sub(1))? == 10;
        for span in &spans {
            let margin = span.span().object().leading_margin_span().expect("actual margin facet");
            if margin.is_span2() {
                let span_start = spanned.span_start(span.span())?;
                let span_line = self.line_for_offset(span_start)?;
                let count = span.call(|_| margin.leading_margin_line_count())?
                    .expect("actual LeadingMarginSpan2 int result");
                first |= line < span_line.wrapping_add(count);
            }
        }
        let mut margin = 0_i32;
        for span in &spans { margin = margin.wrapping_add(span.call(|object|
            object.leading_margin_span().expect("actual margin facet").leading_margin(first))?); }
        Ok(margin)
    }
    /// Original LTR-only paragraph left inset.
    fn paragraph_left_body(&self, line: i32) -> Result<i32, CallbackFailure> {
        if self.paragraph_direction(line)? == -1 || !self.is_spanned_text() { Ok(0) }
        else { self.paragraph_leading_margin(line) }
    }
    /// Original RTL-only paragraph right inset.
    fn paragraph_right_body(&self, line: i32) -> Result<i32, CallbackFailure> {
        let right = self.width();
        if self.paragraph_direction(line)? == 1 || !self.is_spanned_text() { Ok(right) }
        else { Ok(right.wrapping_sub(self.paragraph_leading_margin(line)?)) }
    }
    /// Original unsigned maximum excludes trailing spaces but includes margin.
    /// # Safety
    /// The actual Layout owner serializes its shared work Paint and Canvas uses.
    unsafe fn line_max_body(&self, line: i32) -> Result<f32, CallbackFailure> {
        if let Some(boring) = self.layout.boring_value() { return Ok(boring.line_max()); }
        let margin = self.paragraph_leading_margin(line)? as f32;
        let signed = extent(self, line, false, None)?;
        Ok(margin + if signed >= 0.0 { signed } else { -signed })
    }
    /// Original full line width includes trailing whitespace and leading margin.
    /// # Safety
    /// Same serialized Layout/work Paint contract as line_max.
    unsafe fn line_width_body(&self, line: i32) -> Result<f32, CallbackFailure> {
        if let Some(boring) = self.layout.boring_value() { return Ok(if line == 0 { boring.line_max() } else { 0.0 }); }
        let margin = self.paragraph_leading_margin(line)? as f32;
        let signed = extent(self, line, true, None)?;
        Ok(margin + if signed >= 0.0 { signed } else { -signed })
    }
    /// Original getLineLeft resolves nullable alignment to CENTER, then calls
    /// the actual subclass line_max override (not a parallel measurement).
    /// # Safety
    /// Same Layout/work Paint serialization as line_max.
    unsafe fn line_left_body(&self, line: i32) -> Result<f32, CallbackFailure> {
        let direction = self.paragraph_direction(line)?;
        let align = physical_alignment(self.paragraph_alignment(line)?, direction);
        match align {
            Alignment::Center => { let left = self.paragraph_left(line)?;
                let maximum = self.line_max(line)?; Ok((left as f32 + (self.width() as f32 - maximum) / 2.0).floor()) },
            Alignment::Right => Ok(self.width() as f32 - self.line_max(line)?),
            _ => Ok(0.0),
        }
    }
    /// Original getLineRight uses the independently observed paragraph right.
    /// # Safety
    /// Same Layout/work Paint serialization as line_max.
    unsafe fn line_right_body(&self, line: i32) -> Result<f32, CallbackFailure> {
        let direction = self.paragraph_direction(line)?;
        let align = physical_alignment(self.paragraph_alignment(line)?, direction);
        match align {
            Alignment::Center => { let right = self.paragraph_right(line)?;
                let maximum = self.line_max(line)?; Ok((right as f32 - (self.width() as f32 - maximum) / 2.0).ceil()) },
            Alignment::Right => Ok(self.width() as f32), _ => self.line_max(line),
        }
    }
    /// Original nullable paragraph alignment is only switched here; unlike
    /// line_left/right, shouldClampCursor throws when that value is null.
    fn should_clamp_cursor_body(&self, line: i32) -> Result<bool, CallbackFailure> {
        match self.paragraph_alignment(line)?.ok_or_else(native_throwable_sdk::null_pointer_failure)? {
            Alignment::Left => Ok(true), Alignment::Normal => Ok(self.paragraph_direction(line)? > 0), _ => Ok(false),
        }
    }
    /// Original linear-time trailing-previous flags, including the final offset.
    fn trailing_previous_all_offsets_body(&self, line: i32) -> Result<Vec<bool>, CallbackFailure> {
        geometry::trailing_previous_all_offsets(self, line)
    }
    /// Original primary horizontal position, optionally width-clamped.
    /// # Safety
    /// The actual Layout caller serializes shared work Paint/TextLine use.
    unsafe fn primary_horizontal_body(&self, offset: i32, clamped: bool) -> Result<f32, CallbackFailure> {
        let trailing = self.primary_is_trailing_previous(offset)?;
        geometry::horizontal(self, offset, trailing, clamped)
    }
    /// Original secondary horizontal position uses the opposite trailing level.
    /// # Safety
    /// Same shared Layout serialization as primary_horizontal.
    unsafe fn secondary_horizontal_body(&self, offset: i32, clamped: bool) -> Result<f32, CallbackFailure> {
        let trailing = self.primary_is_trailing_previous(offset)?;
        geometry::horizontal(self, offset, !trailing, clamped)
    }
    /// Original visual movement to the left, including a paragraph-direction change.
    /// # Safety
    /// Same shared Layout/TextLine serialization as primary_horizontal.
    unsafe fn offset_to_left_of_body(&self, offset: i32) -> Result<i32, CallbackFailure> {
        geometry::offset_left_right(self, offset, true)
    }
    /// Original visual movement to the right.
    /// # Safety
    /// Same shared Layout/TextLine serialization as primary_horizontal.
    unsafe fn offset_to_right_of_body(&self, offset: i32) -> Result<i32, CallbackFailure> {
        geometry::offset_left_right(self, offset, false)
    }
    /// Original visual-run binary search, with cluster/replacement normalization.
    /// # Safety
    /// Same shared Layout/TextLine serialization as primary_horizontal.
    unsafe fn offset_for_horizontal_body(&self, line: i32, horizontal: f32, primary: bool)
        -> Result<i32, CallbackFailure> {
        geometry::offset_for_horizontal(self, line, horizontal, primary)
    }
}

fn physical_alignment(align: Option<Alignment>, direction: i32) -> Alignment {
    match align.unwrap_or(Alignment::Center) {
        Alignment::Normal => if direction == -1 { Alignment::Right } else { Alignment::Left },
        Alignment::Opposite => if direction == -1 { Alignment::Left } else { Alignment::Right },
        other => other,
    }
}
fn required_text(layout: &LayoutRead<'_>) -> Result<LayoutTextRead, CallbackFailure> {
    layout.read_text()?.ok_or_else(native_throwable_sdk::null_pointer_failure)
}
fn required_directions<L: Layout + ?Sized>(layout: &L, line: i32) -> Result<Arc<Directions>, CallbackFailure> {
    layout.line_directions(line)?.ok_or_else(native_throwable_sdk::null_pointer_failure)
}
fn is_uniform(dirs: &Arc<Directions>) -> bool {
    Arc::ptr_eq(dirs, &android_bidi::all_ltr()) || Arc::ptr_eq(dirs, &android_bidi::all_rtl())
}
pub(super) fn paragraph_spans(text: &dyn crate::native_spannable::Text, range: TextRange,
    kind: SpanKind) -> Result<Vec<SpanLease>, CallbackFailure> {
    // Layout.getParagraphSpans excludes noninitial empty paragraphs, unlike
    // getSpans; the zero-offset empty paragraph still queries its real spans.
    if range.start == range.end && range.start > 0 { return Ok(Vec::new()); }
    text.spanned().ok_or_else(native_throwable_sdk::null_pointer_failure)?
        .get_spans_rooted(range, Some(kind),
            !text.as_any().is::<crate::native_spannable::SpannableStringBuilder>())
}
fn visible_end(layout: &LayoutRead<'_>, line: i32, start: i32, mut end: i32)
    -> Result<i32, CallbackFailure> {
    let text = layout.read_text()?;
    if line == layout.line_count()?.wrapping_sub(1) { return Ok(end); }
    while end > start {
        let ch = text.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.text().char_at(end.wrapping_sub(1))?;
        if ch == 10 { return Ok(end.wrapping_sub(1)); }
        if !super::text_line::is_line_end_space(ch) { break; }
        end = end.wrapping_sub(1);
    }
    Ok(end)
}
unsafe fn tabs_for(layout: &LayoutRead<'_>, has_tabs: bool, range: TextRange)
    -> Result<Option<Arc<TabStops>>, CallbackFailure> {
    if !has_tabs || !layout.is_spanned_text() { return Ok(None); }
    let text = required_text(layout)?;
    let spans = paragraph_spans(text.text(), range, SpanKind::TabStop)?;
    let result = if spans.is_empty() { Ok(None) }
        else { TabStops::new(20.0, Some(&spans)).map(|tabs| Some(Arc::new(tabs))) };
    result
}
unsafe fn extent(layout: &LayoutRead<'_>, line: i32, full: bool,
    explicit_tabs: Option<Option<Arc<TabStops>>>) -> Result<f32, CallbackFailure> {
    let start = layout.line_start(line)?;
    let end = if full { layout.line_end(line)? } else { layout.line_visible_end(line)? };
    let has_tabs = layout.line_contains_tab(line)?;
    let tabs = match explicit_tabs.as_ref() { Some(tabs) => tabs.clone(),
        None => tabs_for(layout, has_tabs, TextRange { start, end })? };
    let directions = layout.line_directions(line)?;
    if explicit_tabs.is_none() && directions.is_none() { return Ok(0.0); }
    let direction = layout.paragraph_direction(line)?;
    let mut text_line = TextLine::obtain()?;
    let paint = layout.work_paint();
    copy_work_paint(layout, &paint)?;
    configure_hyphens(layout, &paint, line)?;
    let result = (|| {
        text_line.set(Set { paint: Some(paint), text: layout.resident_text(),
            range: TextRange { start, end }, direction, directions, has_tabs, tabs,
            ellipsis: TextRange { start: layout.ellipsis_start(line)?,
                end: layout.ellipsis_start(line)?.wrapping_add(layout.ellipsis_count(line)?) },
            fallback: layout.fallback_line_spacing_enabled()? })?;
        if justification_required(layout, line)? { text_line.justify(justify_width(layout, line)?)?; }
        text_line.metrics(None)
    })();
    match result {
        Ok(width) => { TextLine::recycle(text_line); Ok(width) },
        Err(error) => Err(error),
    }
}
unsafe fn copy_work_paint(layout: &LayoutRead<'_>, paint: &Arc<Mutex<TextPaint>>)
    -> Result<(), CallbackFailure> {
    let original = layout.paint().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    // Paint.set(this) is explicitly a no-op. A paragraph callback may have
    // supplied this same work Paint to its actual subclass's replaceWith;
    // taking the two identical Rust field monitors would otherwise deadlock.
    if Arc::ptr_eq(&original, paint) { return Ok(()); }
    paint.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
        .set(&original.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
    Ok(())
}
unsafe fn configure_hyphens(layout: &LayoutRead<'_>, paint: &Arc<Mutex<TextPaint>>, line: i32)
    -> Result<(), CallbackFailure> {
    // Each original virtual getter precedes its own native setter. The first
    // setter remains committed if the second getter throws or reenters.
    let start = layout.start_hyphen_edit(line)?;
    {
        let mut paint = paint.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let handle = paint.paint.as_native_handle();
        crate::native_graphics_paint::set_hyphen_edits(handle, start as u32,
            crate::native_graphics_paint::end_hyphen_edit(handle));
    }
    let end = layout.end_hyphen_edit(line)?;
    {
        let mut paint = paint.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let handle = paint.paint.as_native_handle();
        crate::native_graphics_paint::set_hyphen_edits(handle,
            crate::native_graphics_paint::start_hyphen_edit(handle), end as u32);
    }
    Ok(())
}
fn justification_required(layout: &LayoutRead<'_>, line: i32) -> Result<bool, CallbackFailure> {
    if layout.justification_mode() == 0 { return Ok(false); }
    let end = layout.line_end(line)?; let text = required_text(layout)?;
    Ok(end < text.text().len()? && text.text().char_at(end.wrapping_sub(1))? != 10)
}
fn justify_width(layout: &LayoutRead<'_>, line: i32) -> Result<f32, CallbackFailure> {
    let mut align = layout.alignment(); let mut left = 0_i32; let mut right = layout.width();
    let dir = layout.paragraph_direction(line)?;
    if layout.is_spanned_text() {
        let text = required_text(layout)?;
        {
            let spanned = text.text().spanned().expect("actual mSpannedText");
            let start = layout.line_start(line)?;
            let first = start == 0 || text.text().char_at(start.wrapping_sub(1))? == 10;
            let spans = if first {
                let end = spanned.next_span_transition(start, text.text().len()?, Some(SpanKind::ParagraphStyle))?;
                paragraph_spans(text.text(), TextRange { start, end }, SpanKind::ParagraphStyle)?
            } else { Vec::new() };
            if first { for span in spans.iter().rev() {
                if let Some(alignment) = span.span().object().alignment_span() {
                    align = span.call(|_| alignment.alignment())?; break;
                }
            } }
            let mut use_first = first;
            for span in &spans {
                if let Some(margin) = span.span().object().leading_margin_span().filter(|margin| margin.is_span2()) {
                    let count = span.call(|_| margin.leading_margin_line_count())?.expect("actual Span2 int");
                    let start_line = layout.line_for_offset(spanned.span_start(span.span())?)?;
                    if line < start_line.wrapping_add(count) { use_first = true; break; }
                }
            }
            for span in &spans { if let Some(margin) = span.span().object().leading_margin_span() {
                let value = span.call(|_| margin.leading_margin(use_first))?;
                if dir == -1 { right = right.wrapping_sub(value); } else { left = left.wrapping_add(value); }
            } }
        }
    }
    align = match align { Some(Alignment::Left) => Some(if dir == 1 { Alignment::Normal } else { Alignment::Opposite }),
        Some(Alignment::Right) => Some(if dir == 1 { Alignment::Opposite } else { Alignment::Normal }), other => other };
    let indent = match align {
        Some(Alignment::Normal) => if dir == 1 { layout.indent_adjust(line, Alignment::Left)? }
            else { layout.indent_adjust(line, Alignment::Right)?.wrapping_neg() },
        Some(Alignment::Opposite) => if dir == 1 { layout.indent_adjust(line, Alignment::Right)?.wrapping_neg() }
            else { layout.indent_adjust(line, Alignment::Left)? },
        _ => layout.indent_adjust(line, Alignment::Center)?,
    };
    Ok(right.wrapping_sub(left).wrapping_sub(indent) as f32)
}

/// Original Layout.getDesiredWidthWithLimit over live paragraphs and spans.
/// # Safety
/// The original serialized Layout caller owns the shared Paint through all
/// virtual text/span callbacks and the synchronous mature shaping calls.
pub unsafe fn desired_width_with_limit(source: Option<TextRef>, range: TextRange,
    paint: Option<Arc<Mutex<TextPaint>>>, direction: Option<TextDirection>, upper_limit: f32)
    -> Result<f32, CallbackFailure> {
    let mut needed = 0.0; let mut index = range.start;
    while index <= range.end {
        let mut next = crate::native_text_utils::index_of_range(source.as_ref().map(TextRef::text),
            10, TextRange { start: index, end: range.end })?;
        if next < 0 { next = range.end; }
        let width = measure_paragraph(paint.clone(), source.clone(), TextRange { start: index, end: next }, direction)?;
        if width > upper_limit { return Ok(upper_limit); }
        if width > needed { needed = width; }
        index = next.wrapping_add(1);
    }
    Ok(needed)
}
unsafe fn measure_paragraph(paint: Option<Arc<Mutex<TextPaint>>>, text: Option<TextRef>,
    range: TextRange, direction: Option<TextDirection>) -> Result<f32, CallbackFailure> {
    let mut paragraph = None;
    let mut text_line = TextLine::obtain()?;
    let result = (|| {

        let mut measured = super::measured_paragraph::MeasuredParagraph::obtain()?;
        measured.build_for_bidi(text.clone(), range, direction)?;
        paragraph = Some(measured);
        let measured = paragraph.as_ref().expect("original mt assignment after build");
        let chars = measured.chars().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let length = chars.elements().len() as i32;
        let directions = measured.directions(TextRange { start: 0, end: length });
        let dir = measured.paragraph_direction();
        let mut has_tabs = false; let mut tabs = None; let mut margin = 0_i32;
        let actual_text = text.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.text();
        if actual_text.spanned().is_some() {
            let spans = paragraph_spans(actual_text, range, SpanKind::LeadingMargin)?;
            for span in &spans { margin = margin.wrapping_add(span.call(|object|
                object.leading_margin_span().expect("actual leading margin").leading_margin(true))?); }
        }
        for index in 0..length {
            // End the element borrow before any Spanned virtual call.
            let ch = chars.elements()[index as usize];
            if ch == 9 {
                has_tabs = true;
                if let Some(spanned) = actual_text.spanned() {
                    let end = spanned.next_span_transition(range.start, range.end, Some(SpanKind::TabStop))?;
                    let spans = paragraph_spans(actual_text, TextRange { start: range.start, end }, SpanKind::TabStop)?;
                    let result = if spans.is_empty() { Ok(None) }
                        else { TabStops::new(20.0, Some(&spans)).map(|tabs| Some(Arc::new(tabs))) };
                    tabs = result?;
                }
                break;
            }
        }
        text_line.set(Set { paint, text, range, direction: dir, directions: Some(directions),
            has_tabs, tabs, ellipsis: TextRange { start: 0, end: 0 }, fallback: false })?;
        text_line.metrics(None).map(|width| margin as f32 + width.abs())
    })();
    // This original method, unlike the instance extent queries, has a finally.
    TextLine::recycle(text_line);
    if let Some(paragraph) = paragraph { super::measured_paragraph::MeasuredParagraph::recycle(paragraph); }
    result
}

impl crate::native_spannable::selection::SelectionLayout for LayoutRead<'_> {
    fn line_for_offset(&self, offset: i32) -> Result<i32, CallbackFailure> { self.layout.line_for_offset(offset) }
    fn line_count(&self) -> Result<i32, CallbackFailure> { self.layout.line_count() }
    fn line_top(&self, line: i32) -> Result<i32, CallbackFailure> { self.layout.line_top(line) }
    fn paragraph_direction(&self, line: i32) -> Result<i32, CallbackFailure> { self.layout.paragraph_direction(line) }
    fn primary_horizontal(&self, offset: i32) -> Result<f32, CallbackFailure> { unsafe { LayoutRead::primary_horizontal(self, offset, false) } }
    fn offset_for_horizontal(&self, line: i32, horizontal: f32) -> Result<i32, CallbackFailure> { unsafe { LayoutRead::offset_for_horizontal(self, line, horizontal, true) } }
    fn line_start(&self, line: i32) -> Result<i32, CallbackFailure> { self.layout.line_start(line) }
    fn line_end(&self, line: i32) -> Result<i32, CallbackFailure> { self.layout.line_end(line) }
    fn offset_to_left_of(&self, offset: i32) -> Result<i32, CallbackFailure> { unsafe { LayoutRead::offset_to_left_of(self, offset) } }
    fn offset_to_right_of(&self, offset: i32) -> Result<i32, CallbackFailure> { unsafe { LayoutRead::offset_to_right_of(self, offset) } }
}


// Same virtual Native subclass calls; only their finite reader's existing CF
// guard is attached. No new snapshot/source is selected on error or retirement.
macro_rules! read_forward {
    ($($name:ident($($arg:ident:$ty:ty),*) -> $out:ty;)*) => { impl LayoutRead<'_> { $(
        #[doc = concat!("Original same-object Layout::", stringify!($name), " under this finite read.")]
        pub fn $name(&self, $($arg:$ty),*) -> Result<$out, CallbackFailure> {
            self.layout.$name($($arg),*)
        }
    )* } };
}
read_forward! {
    increase_width_to(width:i32)->();
    line_count()->i32;
    line_top(line:i32)->i32;
    line_descent(line:i32)->i32;
    line_start(line:i32)->i32;
    paragraph_direction(line:i32)->i32;
    line_contains_tab(line:i32)->bool;
    line_directions(line:i32)->Option<Arc<Directions>>;
    top_padding()->i32;
    bottom_padding()->i32;
    ellipsis_start(line:i32)->i32;
    ellipsis_count(line:i32)->i32;
    start_hyphen_edit(line:i32)->i32;
    end_hyphen_edit(line:i32)->i32;
    indent_adjust(line:i32,alignment:Alignment)->i32;
    fallback_line_spacing_enabled()->bool;
    line_extra(line:i32)->i32;
    height()->i32;
    height_with_cap(cap:bool)->i32;
    line_end(line:i32)->i32;
    line_bottom(line:i32,include_spacing:bool)->i32;
    line_baseline(line:i32)->i32;
    line_ascent(line:i32)->i32;
    line_bounds(line:i32,bounds:Option<&mut [i32;4]>)->i32;
    line_for_vertical(vertical:i32)->i32;
    line_for_offset(offset:i32)->i32;
    is_level_boundary(offset:i32)->bool;
    is_rtl_char_at(offset:i32)->bool;
    run_range(offset:i32)->TextRange;
    primary_is_trailing_previous(offset:i32)->bool;
}

macro_rules! read_safe_operation {
    ($($name:ident => $body:ident($($arg:ident:$ty:ty),*) -> $out:ty;)*) => { impl LayoutRead<'_> { $(
        #[doc = concat!("Original same-object Layout::", stringify!($name), " under the selected read.")]
        pub fn $name(&self, $($arg:$ty),*) -> Result<$out, CallbackFailure> {
            self.$body($($arg),*)
        }
    )* } };
}
macro_rules! read_unsafe_operation {
    ($($name:ident => $body:ident($($arg:ident:$ty:ty),*) -> $out:ty;)*) => { impl LayoutRead<'_> { $(
        #[doc = concat!("Original same-object Layout::", stringify!($name), " under the selected read.")]
        /// # Safety
        /// Invoke on the original Layout/hierarchy owner, serializing shared
        /// Paint/Canvas/output state. Retain this same selected target/source
        /// and code through callbacks, failure readout and release RETURN.
        pub unsafe fn $name(&self, $($arg:$ty),*) -> Result<$out, CallbackFailure> {
            self.$body($($arg),*)
        }
    )* } };
}
read_safe_operation! {
    line_visible_end=>line_visible_end_body(line:i32)->i32;
    paragraph_alignment=>paragraph_alignment_body(line:i32)->Option<Alignment>;
    paragraph_leading_margin=>paragraph_leading_margin_body(line:i32)->i32;
    paragraph_left=>paragraph_left_body(line:i32)->i32;
    paragraph_right=>paragraph_right_body(line:i32)->i32;
    should_clamp_cursor=>should_clamp_cursor_body(line:i32)->bool;
    trailing_previous_all_offsets=>trailing_previous_all_offsets_body(line:i32)->Vec<bool>;
}
read_unsafe_operation! {
    draw_text=>draw_text_body(canvas:&crate::native_render_node::canvas::DrawingCanvas<'_>,range:[i32;2])->();
    draw_background=>draw_background_body(canvas:&crate::native_render_node::canvas::DrawingCanvas<'_>,range:[i32;2])->();
    draw=>draw_body(canvas:&crate::native_render_node::canvas::DrawingCanvas<'_>,highlights:&Highlights<'_>)->();
    draw_without_text=>draw_without_text_body(canvas:&crate::native_render_node::canvas::DrawingCanvas<'_>,highlights:&Highlights<'_>,range:[i32;2])->();
    cursor_path=>cursor_path_body(point:i32,path:Option<&mut crate::native_graphics_path::Path>,editing:Option<&dyn crate::native_spannable::Text>)->();
    selection=>selection_body(range:TextRange,consumer:&mut dyn FnMut([f32;4],i32)->Result<(),CallbackFailure>)->();
    selection_path=>selection_path_body(range:TextRange,path:Option<&mut crate::native_graphics_path::Path>)->();
    fill_character_bounds=>fill_character_bounds_body(range:TextRange,output:Option<&mut [f32]>,offset:i32)->();
    line_max=>line_max_body(line:i32)->f32;
    line_width=>line_width_body(line:i32)->f32;
    line_left=>line_left_body(line:i32)->f32;
    line_right=>line_right_body(line:i32)->f32;
    primary_horizontal=>primary_horizontal_body(offset:i32,clamped:bool)->f32;
    secondary_horizontal=>secondary_horizontal_body(offset:i32,clamped:bool)->f32;
    offset_to_left_of=>offset_to_left_of_body(offset:i32)->i32;
    offset_to_right_of=>offset_to_right_of_body(offset:i32)->i32;
    offset_for_horizontal=>offset_for_horizontal_body(line:i32,horizontal:f32,primary:bool)->i32;
}
