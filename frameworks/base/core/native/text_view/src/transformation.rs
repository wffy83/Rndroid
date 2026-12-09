// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/TextView.java
// Copyright (C) 2006 The Android Open Source Project

//! Original TextView transformation fields and setter. The transformed text is
//! supplied by android.text.method on the SAME source/View, never a TV copy of
//! the case-map/replacement algorithms.
use super::TextView;
use native_handler_runtime::CallbackFailure;
use crate::native_text_method::{AllCapsTransformationMethod, Transformation};

impl TextView {
    fn transformation_resident(&self) -> Option<Transformation> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).transformation.clone()
    }
    /// Same original getTransformationMethod outward object, including null.
    /// Its lease retains actual method/source through the caller's later use.
    pub fn transformation_method(&self)
        -> Result<Option<crate::native_text_method::TransformationLease>, CallbackFailure> {
        self.transformation_resident().as_ref().map(Transformation::rooted).transpose()
    }
    pub(super) fn has_password_transformation_method(&self) -> bool {
        self.transformation_resident().as_ref().map_or(false,
            |method| method.method().is_password_transformation())
    }
    /// Original concrete AllCapsTransformationMethod class test. It does not
    /// equate another transformation that happens to produce uppercase text.
    pub fn is_all_caps(&self) -> bool {
        self.transformation_resident().as_ref().map_or(false,
            |method| method.span().object().as_any().is::<AllCapsTransformationMethod>())
    }
    /// Original setAllCaps constructs the actual method with THIS View Context
    /// before setTransformationMethod; false passes null, not another method.
    /// # Safety
    /// Original hierarchy/text owner serializes callbacks and holds the whole
    /// View/source through any returned failure.
    pub unsafe fn set_all_caps(&self, enabled: bool, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        let method = if enabled {
            Some(Transformation::new(AllCapsTransformationMethod::new(
                self.view.context().map(|context| context.as_ref()))?))
        } else { None };
        self.set_transformation_method(method, read)
    }
    /// Original Editor delegation must precede even the identity early return.
    /// # Safety
    /// Same actual View/text/source lifetime and serialized editor hierarchy.
    pub unsafe fn set_transformation_method(&self, method: Option<Transformation>, read: &crate::native_view::ViewReadLoan<'_>)
        -> Result<(), CallbackFailure> {
        if let Some(editor) = self.editor() { editor.transformation_is_direct()?; }
        self.set_transformation_method_internal(method, read)
    }
    pub(super) unsafe fn set_transformation_method_internal(&self, method: Option<Transformation>, read: &crate::native_view::ViewReadLoan<'_>)
        -> Result<(), CallbackFailure> {
        let previous = self.transformation_resident();
        let same = match (&method, &previous) { (None, None) => true,
            (Some(left), Some(right)) => left.same_object(right), _ => false };
        if same { return Ok(()); }
        // Same ordinary strong argument and old field through virtual method,
        // buffer notifications and CF readout. None does not acquire a root.
        let _method_root = method.as_ref().map(|method| method.span().rooted()).transpose()?;
        let _previous_root = previous.as_ref().map(|method| method.span().rooted()).transpose()?;
        if let Some(previous) = &previous {
            let text = self.read_fields(|fields| fields.text.clone());
            if let Some(spannable) = text.text().spannable() {
                spannable.remove_span(previous.span(), 0)?;
            }
        }
        let retired = std::mem::replace(&mut self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).transformation, method.clone());
        drop(retired);
        if let Some(method) = method.as_ref().filter(|method| method.method().method2().is_some()) {
            let editable = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .text.text().editable().is_some();
            let allowed = !self.is_text_selectable() && !editable;
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .allow_transformation_length_change = allowed;
            method.set_length_changes_allowed(allowed)?;
        } else {
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .allow_transformation_length_change = false;
        }
        self.set_current_text_value(read)?;
        if self.has_password_transformation_method() {
            self.view.notify_accessibility_state_changed(0)?;
        }
        let direction = self.get_text_direction_heuristic()?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).text_direction = Some(direction);
        Ok(())
    }
}
