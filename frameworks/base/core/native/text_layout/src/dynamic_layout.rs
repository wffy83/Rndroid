// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/text/DynamicLayout.java
// Copyright (C) 2006 The Android Open Source Project

//! Original DynamicLayout: one actual base/display text pair and incremental
//! line table. Its reflow uses the original shared StaticLayout cache and the
//! same Minikin owner; this is not another shaping or span authority.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
mod builder;
mod packed;
mod reflow;
mod watcher;
mod blocks;
pub use builder::Builder;
use super::{Alignment, Layout, SpanSet, TextDirection, android_bidi::Directions,
    auto_grow::PrimitiveArray, ellipsizer::Ellipsizer};
use native_handler_runtime::CallbackFailure;
use crate::native_spannable::{Span, SpanKind, Text, TextRange, TextRef, TruncateAt};
use crate::native_text_paint::TextPaint;
use std::sync::{Arc, Mutex};

/// Original invalid text-display-list block index.
pub const INVALID_BLOCK_INDEX: i32 = -1;
type BlockArray = Arc<PrimitiveArray<i32>>;
struct Fields {
    base: Option<TextRef>, display: Option<TextRef>, paint: Option<Arc<Mutex<TextPaint>>>,
    width: i32, alignment: Option<Alignment>, direction: Option<TextDirection>,
    spacing_mult: f32, spacing_add: f32, include_pad: bool, fallback: bool,
    ellipsized: bool, ellipsized_width: i32, ellipsize_at: Option<TruncateAt>,
    strategy: i32, frequency: i32, justification: i32, top_padding: i32, bottom_padding: i32,
    ints: Option<packed::Ints>, objects: Option<packed::Objects<Option<Arc<Directions>>>>,
    watcher: Option<Arc<watcher::ChangeWatcher>>,
    block_end_lines: Option<BlockArray>, block_indices: Option<BlockArray>,
    blocks_always_redrawn: Option<Arc<crate::native_array_set::IntegerSet>>,
    number_of_blocks: i32, index_first_changed_block: i32,
}
/// Same original DynamicLayout allocation with its own line/block arrays.
/// Resident text keeps no outward lease and cannot form a TV/layout root ring.
pub struct DynamicLayout {
    fields: Mutex<Fields>, source: Option<TextRef>, ellipsizer: Option<Arc<Ellipsizer>>,
    work_paint: Arc<Mutex<TextPaint>>, background_spans: Mutex<Option<Arc<SpanSet>>>,
    temp_rect: Mutex<crate::native_rect::Rect>
}
/// Complete original deprecated constructor arguments. No annotation-derived
/// default/guard is applied to nullable text/Paint/alignment/heuristic.
pub struct LegacyArguments {
    /// Same base and live transformed display sequences.
    pub base: Option<TextRef>,
    /// Nullable original display sequence.
    pub display: Option<TextRef>,
    /// Original shared TextPaint.
    pub paint: Option<Arc<Mutex<TextPaint>>>,
    /// Original outer width.
    pub width: i32,
    /// Nullable original alignment.
    pub alignment: Option<Alignment>,
    /// Nullable original heuristic.
    pub direction: Option<TextDirection>,
    /// Multiplier then addition.
    pub spacing: [f32; 2],
    /// Original include-pad flag.
    pub include_pad: bool,
    /// Original break strategy.
    pub strategy: i32,
    /// Original hyphenation frequency.
    pub frequency: i32,
    /// Original justification mode.
    pub justification: i32,
    /// Nullable ellipsis method.
    pub ellipsize: Option<TruncateAt>,
    /// Original ellipsized width, including the deprecated zero default.
    pub ellipsized_width: i32,
}
impl DynamicLayout {
    // Only the original mBase/mDisplay stores. No line/block/Android control
    // state is moved into source metadata; these fields never hold leases.
    fn publish_text_fields(&self, base: Option<Option<TextRef>>, display: Option<Option<TextRef>>)
        -> Result<(), CallbackFailure> {
        let retired = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (base.map(|value| std::mem::replace(&mut fields.base, value)),
                display.map(|value| std::mem::replace(&mut fields.display, value)))
        };
        drop(retired);
        Ok(())
    }
    unsafe fn superclass(display: Option<TextRef>, paint: Option<Arc<Mutex<TextPaint>>>,
        width: i32, alignment: Option<Alignment>, direction: Option<TextDirection>,
        spacing: [f32; 2], ellipsize: Option<TruncateAt>) -> Result<Arc<Self>, CallbackFailure> {
        let ellipsizer = ellipsize.map(|_| Ellipsizer::new(display.clone()));
        let work_paint = Arc::new(Mutex::new(TextPaint::new(1)?));
        if width < 0 { return Err(native_throwable_sdk::illegal_argument_message(Some(
            &format!("Layout: {width} < 0").to_utf16_vec()))); }
        if let Some(paint) = &paint {
            let mut paint = paint.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            paint.background_color = 0; paint.baseline_shift = 0;
        }
        let layout = Arc::new(Self { source: display.clone(), fields: Mutex::new(Fields { base: None, display, paint, width,
            alignment, direction, spacing_mult: spacing[0], spacing_add: spacing[1], include_pad: false,
            fallback: false, ellipsized: false, ellipsized_width: 0, ellipsize_at: None,
            strategy: 0, frequency: 0, justification: 0, top_padding: 0, bottom_padding: 0,
            ints: None, objects: None, watcher: None, block_end_lines: None, block_indices: None,
            blocks_always_redrawn: None, number_of_blocks: 0, index_first_changed_block: 0 }),
            ellipsizer, work_paint, background_spans: Mutex::new(None),
            temp_rect: Mutex::new(crate::native_rect::Rect::default()) });
        Ok(layout)
    }
    unsafe fn construct(builder: &Builder) -> Result<Arc<Self>, CallbackFailure> {
        let settings = builder.snapshot();
        let layout = Self::superclass(settings.display, settings.paint, settings.width,
            settings.alignment, settings.direction, [settings.spacing_mult, settings.spacing_add], settings.ellipsize)?;
        let settings = builder.snapshot();
        layout.publish_text_fields(None, Some(settings.display))?;
        {
            let mut fields = layout.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.include_pad = settings.include_pad;
            fields.strategy = settings.strategy; fields.justification = settings.justification;
            fields.frequency = settings.frequency;
        }
        layout.generate(builder)?;
        Ok(layout)
    }
    /// Original complete deprecated constructor: superclass precedes Builder
    /// obtain, body settings differ from Builder defaults, recycle is normal-only.
    /// # Safety
    /// Same serial layout owner and actual text/Paint/callback/code roots.
    pub unsafe fn from_legacy(arguments: LegacyArguments) -> Result<crate::native_text_layout::LayoutLease, CallbackFailure> {
        let layout = Self::superclass(arguments.display.clone(), arguments.paint.clone(), arguments.width,
            arguments.alignment, arguments.direction, arguments.spacing, arguments.ellipsize)?;
        let builder = Builder::obtain(arguments.base, arguments.paint, arguments.width)?;
        builder.set_alignment(arguments.alignment).set_text_direction(arguments.direction)
            .set_line_spacing(arguments.spacing[1], arguments.spacing[0])
            .set_ellipsized_width(arguments.ellipsized_width).set_ellipsize(arguments.ellipsize);
        layout.publish_text_fields(None, Some(arguments.display))?;
        {
            let mut fields = layout.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.include_pad = arguments.include_pad;
            fields.strategy = arguments.strategy; fields.justification = arguments.justification;
            fields.frequency = arguments.frequency;
        }
        layout.generate(&builder)?;
        let lease = crate::native_text_layout::LayoutLease::new(layout);
        builder.recycle()?;
        Ok(lease)
    }
    unsafe fn generate(self: &Arc<Self>, builder: &Builder) -> Result<(), CallbackFailure> {
        let settings = builder.snapshot();
        self.publish_text_fields(Some(settings.base.clone()), None)?;
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.fallback = settings.fallback;
        }
        let columns = if settings.ellipsize.is_some() { 7 } else { 5 };
        let ints = packed::Ints::new(columns).map_err(packed::Error::into_failure)?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ints = Some(ints);
        if let Some(ellipsizer) = &self.ellipsizer {
            let actual: Arc<dyn Layout> = self.clone();
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.ellipsized_width = settings.ellipsized_width; fields.ellipsize_at = settings.ellipsize;
            drop(fields);
            ellipsizer.attach(Arc::downgrade(&actual), settings.ellipsized_width, settings.ellipsize);
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ellipsized = true;
        } else {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.ellipsized_width = settings.width; fields.ellipsize_at = None;
        }
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).objects = Some(packed::Objects::new(1));
        let mut start = zeroes(columns)?;
        if settings.ellipsize.is_some() { start[5] = i32::MIN; }
        let fm = {
            let paint = settings.paint.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let handle = paint.lock().unwrap_or_else(std::sync::PoisonError::into_inner).paint.as_native_handle();
            crate::native_graphics_paint::font_metrics_int(handle, None)
        };
        *settings.metrics.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = fm;
        let ascent = fm.ascent; let descent = fm.descent;
        start[0] = 1 << 30; start[1] = 0; start[2] = descent;
        self.with_ints_mut(|ints| ints.insert(0, Some(&start)))?;
        start[1] = descent.wrapping_sub(ascent);
        self.with_ints_mut(|ints| ints.insert(1, Some(&start)))?;
        self.with_objects_mut(|objects| objects.insert(0, Some(&[Some(super::android_bidi::all_ltr())])))?;
        let display = self.display();
        let length = display.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.text().len()?;
        self.reflow(settings.base.as_ref().map(TextRef::text), 0, 0, length)?;
        if let Some(base) = settings.base.as_ref().filter(|base| base.text().spannable().is_some()) {
            let watcher = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).watcher.clone();
            let watcher = match watcher {
                Some(watcher) => watcher, None => {
                    let watcher = watcher::ChangeWatcher::new(self);
                    self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).watcher = Some(watcher.clone());
                    watcher
                }
            };
            let spanned = base.text().spannable().expect("actual Spannable base class");
            let length = base.text().len()?;
            let old = spanned.get_spans_rooted(TextRange { start: 0, end: length },
                Some(SpanKind::of::<watcher::ChangeWatcher>()), true)?;
            for span in &old { spanned.remove_span(span.span(), 0)?; }
            spanned.set_span(Span::new(watcher), TextRange { start: 0, end: length }, 0x80_0012)?;
        }
        Ok(())
    }
    fn display(&self) -> Option<TextRef> { self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).display.clone() }
    fn with_ints_mut<R>(&self, body: impl FnOnce(&mut packed::Ints) -> Result<R, packed::Error>) -> Result<R, CallbackFailure> {
        let result = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            body(fields.ints.as_mut().expect("original initialized packed ints"))
        }; result.map_err(packed::Error::into_failure)
    }
    fn with_objects_mut<R>(&self, body: impl FnOnce(&mut packed::Objects<Option<Arc<Directions>>>)
        -> Result<R, packed::Error>) -> Result<R, CallbackFailure> {
        let result = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            body(fields.objects.as_mut().expect("original initialized packed objects"))
        }; result.map_err(packed::Error::into_failure)
    }
    fn int_value(&self, row: i32, column: i32) -> Result<i32, CallbackFailure> {
        let result = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .ints.as_ref().expect("original initialized packed ints").get(row, column);
        result.map_err(packed::Error::into_failure)
    }
}
impl Layout for DynamicLayout {
    fn dynamic_layout(self: Arc<Self>) -> Option<Arc<Self>> { Some(self) }
    fn resident_text(&self) -> Option<TextRef> {
        match &self.ellipsizer { Some(ellipsizer) => Some(ellipsizer.reference()), None => self.source.clone() }
    }
    fn paint(&self) -> Option<Arc<Mutex<TextPaint>>> { self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).paint.clone() }
    fn work_paint(&self) -> Arc<Mutex<TextPaint>> { self.work_paint.clone() }
    fn style_layout(&self) -> &dyn crate::native_text_style_interfaces::StyleLayout { self }
    fn line_background_spans(&self) -> Arc<SpanSet> {
        self.background_spans.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .get_or_insert_with(|| Arc::new(SpanSet::new(SpanKind::LineBackground))).clone()
    }
    fn width(&self) -> i32 { self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).width }
    fn increase_width_to(&self, width: i32) -> Result<(), CallbackFailure> {
        let previous = self.width();
        if width < previous { return Err(native_throwable_sdk::runtime_exception_message(Some(
            &"attempted to reduce Layout width".to_utf16_vec()))); }
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).width = width; Ok(())
    }
    fn alignment(&self) -> Option<Alignment> { self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).alignment }
    fn spacing_multiplier(&self) -> f32 { self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).spacing_mult }
    fn spacing_add(&self) -> f32 { self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).spacing_add }
    fn text_direction(&self) -> Option<TextDirection> { self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).direction }
    fn is_spanned_text(&self) -> bool { self.source.as_ref().map_or(false, |text| text.text().spanned().is_some()) }
    fn justification_mode(&self) -> i32 { self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).justification }
    fn line_count(&self) -> Result<i32, CallbackFailure> {
        Ok(self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ints.as_ref()
            .expect("original initialized packed ints").size().wrapping_sub(1))
    }
    fn line_top(&self, line: i32) -> Result<i32, CallbackFailure> { self.int_value(line, 1) }
    fn line_descent(&self, line: i32) -> Result<i32, CallbackFailure> { self.int_value(line, 2) }
    fn line_extra(&self, line: i32) -> Result<i32, CallbackFailure> { self.int_value(line, 3) }
    fn line_start(&self, line: i32) -> Result<i32, CallbackFailure> { Ok(self.int_value(line, 0)? & 0x1fff_ffff) }
    fn paragraph_direction(&self, line: i32) -> Result<i32, CallbackFailure> { Ok(self.int_value(line, 0)? >> 30) }
    fn line_contains_tab(&self, line: i32) -> Result<bool, CallbackFailure> { Ok(self.int_value(line, 0)? & 0x2000_0000 != 0) }
    fn line_directions(&self, line: i32) -> Result<Option<Arc<Directions>>, CallbackFailure> {
        self.with_objects_mut(|objects| objects.get(line, 0))
    }
    fn top_padding(&self) -> Result<i32, CallbackFailure> { Ok(self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).top_padding) }
    fn bottom_padding(&self) -> Result<i32, CallbackFailure> { Ok(self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).bottom_padding) }
    fn ellipsis_start(&self, line: i32) -> Result<i32, CallbackFailure> {
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ellipsize_at.is_none() { Ok(0) } else { self.int_value(line, 5) }
    }
    fn ellipsis_count(&self, line: i32) -> Result<i32, CallbackFailure> {
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ellipsize_at.is_none() { Ok(0) } else { self.int_value(line, 6) }
    }
    fn ellipsized_width(&self) -> i32 { self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ellipsized_width }
    fn fallback_line_spacing_enabled(&self) -> Result<bool, CallbackFailure> { Ok(self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).fallback) }
    fn start_hyphen_edit(&self, line: i32) -> Result<i32, CallbackFailure> { Ok((self.int_value(line, 4)? & 0x18) >> 3) }
    fn end_hyphen_edit(&self, line: i32) -> Result<i32, CallbackFailure> { Ok(self.int_value(line, 4)? & 7) }
}
impl crate::native_text_style_interfaces::StyleLayout for DynamicLayout {
    fn line_for_offset(&self, offset: i32) -> Result<i32, CallbackFailure> { Layout::line_for_offset(self, offset) }
    fn line_top(&self, line: i32) -> Result<i32, CallbackFailure> { Layout::line_top(self, line) }
    fn line_bottom(&self, line: i32, spacing: bool) -> Result<i32, CallbackFailure> { Layout::line_bottom(self, line, spacing) }
    fn line_extra(&self, line: i32) -> Result<i32, CallbackFailure> { Layout::line_extra(self, line) }
}

fn zeroes(length: i32) -> Result<Vec<i32>, CallbackFailure> {
    if length < 0 { return Err(native_throwable_sdk::negative_array_size_message(Some(
        &length.to_string().to_utf16_vec()))); }
    let mut values = Vec::new(); values.try_reserve_exact(length as usize)
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    values.resize(length as usize, 0); Ok(values)
}
