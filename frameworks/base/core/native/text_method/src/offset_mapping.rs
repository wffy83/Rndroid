// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/text/method/OffsetMapping.java
// Copyright (C) 2022 The Android Open Source Project

//! Original android.text.method.OffsetMapping interface and its TextUpdate
//! value object. No transformation algorithm, second text store or offset cache.

#[cfg(not(native_framework_libcore))]
extern crate self as native_text_method_offset;

use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex};

/// Original character mapping strategy; negative offsets remain the method's
/// responsibility, not an adapter's new range validation.
pub const MAP_STRATEGY_CHARACTER: i32 = 0;
/// Original caret-position mapping strategy.
pub const MAP_STRATEGY_CURSOR: i32 = 1;
/// Actual original TextUpdate fields. This remains the SAME mutable object
/// when a custom mapping retains it or a reentrant callback reads/writes it.
#[derive(Clone, Copy)]
pub struct TextUpdate {
    /// Original inclusive update offset (`where` in Java).
    pub where_: i32,
    /// Original replaced length.
    pub before: i32,
    /// Original replacement length.
    pub after: i32,
}
/// Concrete shared reference to the original TextUpdate, not a snapshot passed
/// in place of the original callback argument.
#[derive(Clone)]
pub struct TextUpdateReference(Arc<Mutex<TextUpdate>>);
impl TextUpdateReference {
    /// Original assignment-only TextUpdate constructor.
    pub fn new(where_: i32, before: i32, after: i32) -> Self {
        Self(Arc::new(Mutex::new(TextUpdate { where_, before, after })))
    }
    /// Short original field access only. Never hold this guard over a virtual
    /// text/mapping/span/Context call or retain its borrowed fields.
    /// # Safety
    /// The caller keeps the actual receiver and serial original update lifetime;
    /// no virtual callback, reentry, or object replacement occurs in `body`.
    pub unsafe fn with_fields<R>(&self, body: impl FnOnce(&mut TextUpdate) -> R) -> R {
        body(&mut self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner))
    }
}
/// Same original OffsetMapping receiver projected from its actual Text object.
/// Class capability checks are pure; the actual three virtual calls may fail.
pub trait OffsetMapping: Send + Sync {
    /// Original character/caret mapping call, without pre-normalization.
    fn original_to_transformed(&self, offset: i32, strategy: i32) -> Result<i32, CallbackFailure>;
    /// Original reverse mapping call on this SAME receiver.
    fn transformed_to_original(&self, offset: i32, strategy: i32) -> Result<i32, CallbackFailure>;
    /// Original before-change mapping of the SAME mutable update object.
    fn original_to_transformed_update(&self, update: &TextUpdateReference) -> Result<(), CallbackFailure>;
}
