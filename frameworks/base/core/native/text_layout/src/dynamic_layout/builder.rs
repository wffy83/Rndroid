// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original DynamicLayout.Builder and its separate original three-slot pool.
//! StaticLayout's reflow cache/pool is not reused as a Dynamic Builder pool.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{DynamicLayout, Alignment, TextDirection};
use crate::native_graphics_paint::FontMetricsInt;
use native_handler_runtime::CallbackFailure;
use crate::native_spannable::{TextRef, TruncateAt};
use crate::native_text_paint::TextPaint;
use std::sync::{Arc, Mutex};

struct Pool { values: [Option<Arc<Builder>>; 3], size: usize }
static POOL: Mutex<Pool> = Mutex::new(Pool { values: [None, None, None], size: 0 });
#[derive(Clone)]
pub(super) struct Settings {
    pub base: Option<TextRef>, pub display: Option<TextRef>, pub paint: Option<Arc<Mutex<TextPaint>>>,
    pub width: i32, pub alignment: Option<Alignment>, pub direction: Option<TextDirection>,
    pub spacing_mult: f32, pub spacing_add: f32, pub include_pad: bool, pub fallback: bool,
    pub ellipsized_width: i32, pub ellipsize: Option<TruncateAt>, pub strategy: i32,
    pub frequency: i32, pub justification: i32, pub metrics: Arc<Mutex<FontMetricsInt>>,
}
/// Same mutable original Builder object. Fields can be observed through
/// retained aliases after recycling; no fabricated one-shot consumed state.
pub struct Builder { fields: Mutex<Settings> }
impl Builder {
    /// Original acquire followed by field defaults. Nullable arguments are not
    /// rejected merely because the Java declaration has a NonNull annotation.
    pub fn obtain(base: Option<TextRef>, paint: Option<Arc<Mutex<TextPaint>>>, width: i32)
        -> Result<Arc<Self>, CallbackFailure> {
        let old = {
            let mut pool = POOL.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if pool.size == 0 { None } else {
                pool.size -= 1; let at = pool.size; pool.values[at].take()
            }
        };
        let metrics = old.as_ref().map(|builder| builder.snapshot().metrics)
            .unwrap_or_else(|| Arc::new(Mutex::new(FontMetricsInt::default())));
        let fields = Settings { base: base.clone(), display: base, paint, width,
            alignment: Some(Alignment::Normal), direction: Some(TextDirection::FirstStrongLtr),
            spacing_mult: 1.0, spacing_add: 0.0, include_pad: true, fallback: false,
            ellipsized_width: width, ellipsize: None, strategy: 0, frequency: 0,
            justification: 0, metrics };
        Ok(match old {
            Some(builder) => {
                let retired = std::mem::replace(&mut *builder.fields.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner), fields);
                drop(retired); builder
            }
            None => Arc::new(Self { fields: Mutex::new(fields) }),
        })
    }
    pub(super) fn snapshot(&self) -> Settings {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
    /// Original display-field assignment; base remains the SAME original text.
    pub fn set_display_text(&self, display: Option<TextRef>) -> Result<&Self, CallbackFailure> {
        let retired = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::replace(&mut fields.display, display)
        }; drop(retired); Ok(self)
    }
    /// Original nullable alignment assignment.
    pub fn set_alignment(&self, value: Option<Alignment>) -> &Self {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).alignment = value; self
    }
    /// Original nullable heuristic assignment.
    pub fn set_text_direction(&self, value: Option<TextDirection>) -> &Self {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).direction = value; self
    }
    /// Original addition then multiplier field writes.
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
    /// Original nullable ellipsis method assignment.
    pub fn set_ellipsize(&self, value: Option<TruncateAt>) -> &Self {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ellipsize = value; self
    }
    /// Original annotated-enum assignment without added validation.
    pub fn set_break_strategy(&self, value: i32) -> &Self {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).strategy = value; self
    }
    /// Original hyphenation frequency assignment.
    pub fn set_hyphenation_frequency(&self, value: i32) -> &Self {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).frequency = value; self
    }
    /// Original justification assignment.
    pub fn set_justification_mode(&self, value: i32) -> &Self {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).justification = value; self
    }
    /// Original constructor/generate -> normal-only pool return. Failure does
    /// not clear Builder state or return it to this pool in a finally.
    /// # Safety
    /// The original caller serializes text/Paint/layout callbacks and preserves
    /// same objects through the whole returned Layout or original failure.
    pub unsafe fn build(self: &Arc<Self>) -> Result<crate::native_text_layout::LayoutLease, CallbackFailure> {
        let layout = DynamicLayout::construct(self)?;
        let lease = crate::native_text_layout::LayoutLease::new(layout);
        self.recycle()?;
        Ok(lease)
    }
    pub(super) fn recycle(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let retired = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.base.take(), fields.display.take(), fields.paint.take())
        }; drop(retired);
        let duplicate = {
            let mut pool = POOL.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let duplicate = pool.values[..pool.size].iter().flatten().any(|value| Arc::ptr_eq(value, self));
            if !duplicate && pool.size < 3 {
                let at = pool.size; pool.values[at] = Some(self.clone()); pool.size += 1;
            }
            duplicate
        };
        if duplicate {
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &"Already in the pool!".to_utf16_vec())));
        }
        Ok(())
    }
}
