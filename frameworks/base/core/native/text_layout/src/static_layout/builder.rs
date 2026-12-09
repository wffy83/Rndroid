// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original StaticLayout.Builder and its three-slot synchronized pool.
#[allow(unused_imports)] // Some consumers are feature/test gated.
#[cfg(native_framework_libcore)]
use crate::native_system_properties;
use native_utf16::EncodeUtf16 as _;
use super::*;
use crate::native_graphics_paint::FontMetricsInt;

struct Pool { values: [Option<Arc<Builder>>; 3], size: usize }
static POOL: Mutex<Pool> = Mutex::new(Pool { values: [None, None, None], size: 0 });
#[derive(Clone)]
pub(super) struct Settings {
    pub text: Option<TextRef>, pub range: TextRange, pub paint: Option<Arc<Mutex<TextPaint>>>,
    pub width: i32, pub alignment: Option<Alignment>, pub direction: Option<TextDirection>,
    pub spacing_mult: f32, pub spacing_add: f32, pub include_pad: bool, pub fallback: bool,
    pub ellipsized_width: i32, pub ellipsize: Option<TruncateAt>, pub max_lines: i32,
    pub strategy: i32, pub frequency: i32, pub justification: i32,
    pub line_break: Option<Arc<LineBreakConfig>>, pub left_indents: Option<Indents>,
    pub right_indents: Option<Indents>, pub add_last_spacing: bool,
    pub metrics: Arc<Mutex<FontMetricsInt>>,
}
/// The original same mutable Builder object, including aliases retained after
/// recycle. Native monitors are short field borrows, never callback locks.
pub struct Builder { fields: Mutex<Settings> }
impl Builder {
    /// Original pool acquire, followed by its specified field assignments.
    /// There is no source/Paint/range validation at this entry.
    pub fn obtain(text: Option<TextRef>, range: TextRange, paint: Option<Arc<Mutex<TextPaint>>>, width: i32)
        -> Result<Arc<Self>, CallbackFailure> {
        let old = {
            let mut pool = POOL.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if pool.size == 0 { None } else {
                pool.size -= 1; let index = pool.size; pool.values[index].take()
            }
        };
        let (metrics, add_last_spacing, left_indents, right_indents) = old.as_ref().map(|builder| {
            let fields = builder.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.metrics.clone(), fields.add_last_spacing, fields.left_indents.clone(), fields.right_indents.clone())
        }).unwrap_or_else(|| (Arc::new(Mutex::new(FontMetricsInt::default())), false, None, None));
        let fields = Settings { text, range, paint, width, alignment: Some(Alignment::Normal),
            direction: Some(TextDirection::FirstStrongLtr), spacing_mult: 1.0, spacing_add: 0.0,
            include_pad: true, fallback: false, ellipsized_width: width, ellipsize: None,
            max_lines: i32::MAX, strategy: 0, frequency: 0, justification: 0,
            line_break: Some(LineBreakConfig::none()), left_indents, right_indents,
            add_last_spacing, metrics };
        Ok(match old { Some(builder) => {
            let retired = std::mem::replace(&mut *builder.fields.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner), fields);
            drop(retired); builder
        }, None => Arc::new(Self { fields: Mutex::new(fields) }) })
    }
    pub(super) fn snapshot(&self) -> Settings {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
    /// Original setText(source) dereferences live source.length before fields.
    pub fn set_text(&self, source: Option<TextRef>) -> Result<&Self, CallbackFailure> {
        let text = source.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let length = text.text().len()?;
        self.commit_text(source, TextRange { start: 0, end: length });
        Ok(self)
    }
    /// Original hidden assignment-only range overload.
    pub fn set_text_range(&self, source: Option<TextRef>, range: TextRange) -> Result<&Self, CallbackFailure> {
        self.commit_text(source, range); Ok(self)
    }
    fn commit_text(&self, source: Option<TextRef>, range: TextRange) {
        let old = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.range = range;
            std::mem::replace(&mut fields.text, source)
        };
        drop(old);
    }
    /// Original hidden Paint field assignment.
    pub fn set_paint(&self, paint: Option<Arc<Mutex<TextPaint>>>) -> &Self {
        let retired = std::mem::replace(&mut self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).paint, paint);
        drop(retired); self
    }
    /// Original width assignment; only a null ellipsize updates ellipsized width.
    pub fn set_width(&self, width: i32) -> &Self {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.width = width; if fields.ellipsize.is_none() { fields.ellipsized_width = width; } self
    }
    /// Original nullable Alignment assignment.
    pub fn set_alignment(&self, value: Option<Alignment>) -> &Self {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).alignment = value; self
    }
    /// Original nullable heuristic assignment.
    pub fn set_text_direction(&self, value: Option<TextDirection>) -> &Self {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).direction = value; self
    }
    /// Original addition-then-multiplier field assignments.
    pub fn set_line_spacing(&self, addition: f32, multiplier: f32) -> &Self {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.spacing_add = addition; fields.spacing_mult = multiplier; self
    }
    /// Original include-pad assignment.
    pub fn set_include_pad(&self, value: bool) -> &Self {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).include_pad = value; self
    }
    /// Original fallback-line-spacing assignment.
    pub fn set_use_line_spacing_from_fallbacks(&self, value: bool) -> &Self {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).fallback = value; self
    }
    /// Original explicit ellipsized width assignment.
    pub fn set_ellipsized_width(&self, value: i32) -> &Self {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ellipsized_width = value; self
    }
    /// Original nullable TruncateAt assignment.
    pub fn set_ellipsize(&self, value: Option<TruncateAt>) -> &Self {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ellipsize = value; self
    }
    /// Original maximum line count assignment, with no annotation-derived guard.
    pub fn set_max_lines(&self, value: i32) -> &Self {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).max_lines = value; self
    }
    /// Original break strategy assignment.
    pub fn set_break_strategy(&self, value: i32) -> &Self {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).strategy = value; self
    }
    /// Original hyphenation frequency assignment.
    pub fn set_hyphenation_frequency(&self, value: i32) -> &Self {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).frequency = value; self
    }
    /// Original SAME nullable indent arrays, no element copy.
    pub fn set_indents(&self, left: Option<Indents>, right: Option<Indents>) -> &Self {
        let retired = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (std::mem::replace(&mut fields.left_indents, left), std::mem::replace(&mut fields.right_indents, right))
        }; drop(retired); self
    }
    /// Original justification assignment.
    pub fn set_justification_mode(&self, value: i32) -> &Self {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).justification = value; self
    }
    /// Original hidden flag; obtain intentionally does not reset a recycled value.
    pub fn set_add_last_line_line_spacing(&self, value: bool) -> &Self {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).add_last_spacing = value; self
    }
    /// Original SAME nullable config assignment.
    pub fn set_line_break_config(&self, value: Option<Arc<LineBreakConfig>>) -> &Self {
        let retired = std::mem::replace(&mut self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).line_break, value); drop(retired); self
    }
    /// Original visible-for-testing getter and null dereference point.
    pub fn line_break_word_style(&self) -> Result<i32, CallbackFailure> {
        Ok(self.snapshot().line_break.ok_or_else(native_throwable_sdk::null_pointer_failure)?.line_break_word_style())
    }
    /// Original build: revise -> constructor/generate -> normal-only recycle.
    /// # Safety
    /// The original caller serializes Native text/Paint uses and keeps actual
    /// source/span targets rooted through callbacks.
    pub unsafe fn build(self: &Arc<Self>) -> Result<crate::native_text_layout::LayoutLease, CallbackFailure> {
        self.revise_line_break_config()?;
        let result = StaticLayout::construct(self)?;
        // The real Layout already owns its text fields.
        let result = crate::native_text_layout::LayoutLease::new(result);
        self.recycle()?;
        Ok(result)
    }
    pub(super) fn recycle(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        // recycle's original clear order differs from finish: Paint, Text,
        // left/right indents. Retire outside the field lock, source last.
        let retired = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.paint.take(), fields.text.take(), fields.left_indents.take(), fields.right_indents.take())
        }; drop(retired);
        let mut pool = POOL.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if pool.values[..pool.size].iter().flatten().any(|value| Arc::ptr_eq(value, self)) {
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &"Already in the pool!".to_utf16_vec())));
        }
        if pool.size < 3 { let index = pool.size; pool.values[index] = Some(self.clone()); pool.size += 1; }
        Ok(())
    }
    /// Original DynamicLayout cleanup, also used before pool release.
    pub fn finish(&self) {
        let retired = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.text.take(), fields.paint.take(), fields.left_indents.take(), fields.right_indents.take())
        }; drop(retired);
    }
    unsafe fn revise_line_break_config(&self) -> Result<(), CallbackFailure> {
        let config = self.snapshot().line_break.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let automatic = config.auto_phrase_breaking();
        let word_style = config.line_break_word_style();
        if automatic && word_style != crate::native_line_break_config::LINE_BREAK_WORD_STYLE_PHRASE && self.should_enable_phrase()? {
            // Actual fields are re-read after the virtual desired-width pass.
            let config = self.snapshot().line_break.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            self.set_line_break_config(Some(LineBreakConfig::with_auto_phrase(config.line_break_style(),
                crate::native_line_break_config::LINE_BREAK_WORD_STYLE_PHRASE, config.auto_phrase_breaking())));
        }
        Ok(())
    }
    unsafe fn should_enable_phrase(&self) -> Result<bool, CallbackFailure> {
        let current = self.snapshot();
        let source = current.text;
        if match source.as_ref() { None => true, Some(source) => source.text().len()? == 0 } { return Ok(false); }
        if self.snapshot().width <= 0 { return Ok(false); }
        let limit = native_system_properties::get_int("android.phrase.linecount.threshold", 3)
            .map_err(CallbackFailure::new)?;
        let fields = self.snapshot();
        let (text, range, paint, direction) = (fields.text, fields.range, fields.paint, fields.direction);
        let width = super::super::desired_width_with_limit(text.clone(), range, paint, direction, f32::MAX)? as f64;
        // Java evaluates current mWidth after getDesiredWidth returns.
        let lines = (width / self.snapshot().width as f64).ceil() as i32;
        Ok(lines > 0 && lines <= limit)
    }
}
