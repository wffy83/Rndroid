// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/text/Editable.java
// Copyright (C) 2006 The Android Open Source Project

//! Original android.text Editable.Factory, SpannableStringBuilder and Selection.
//! Same shared buffer owner; neither Editor nor IMM owns a second text engine.
pub mod filters;
pub use crate::native_spannable::{selection, SpannableStringBuilder};
pub use crate::native_spannable::NoCopySpan;
pub use selection::set_selection;
use native_handler_runtime::CallbackFailure;
use crate::native_spannable::{Text, TextLease};
use once_cell::sync::Lazy;
use std::sync::Arc;

/// Original overridable Editable.Factory method, on its actual factory object.
/// Nullable input/result are preserved until the concrete original consumer.
pub trait EditableFactoryObject: Send + Sync {
    /// Original newEditable; implementations return the actual rooted result.
    fn new_editable(&self, source: Option<&dyn Text>) -> Result<Option<TextLease>, CallbackFailure>;
}
/// Original default Editable.Factory, with one class-owned actual allocation.
pub struct EditableFactory { _allocation: u8 }
static FACTORY: Lazy<Arc<EditableFactory>> = Lazy::new(|| Arc::new(EditableFactory { _allocation: 0 }));
impl EditableFactory {
    /// Same original sInstance, not a freshly allocated factory or per-View cache.
    pub fn get_instance() -> Arc<Self> { FACTORY.clone() }
}
impl EditableFactoryObject for EditableFactory {
    fn new_editable(&self, source: Option<&dyn Text>) -> Result<Option<TextLease>, CallbackFailure> {
        // Original default newEditable simply invokes Builder(text); null first
        // fails at the original text.length(), not in an added virtual precheck.
        let source = source.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        SpannableStringBuilder::new_rooted(source).map(Some)
    }
}
