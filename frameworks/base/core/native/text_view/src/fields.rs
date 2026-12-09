// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/TextView.java
// Copyright (C) 2006 The Android Open Source Project

//! Ordinary access to TextView's actual fields. No shadow declarations,
//! support publisher or field-selection token is created here.
use super::{Fields, TextView};
use native_handler_runtime::CallbackFailure;
impl TextView {
    pub(super) fn read_fields<R>(&self, read: impl FnOnce(&Fields) -> R) -> R {
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        read(&fields)
    }
    pub(super) fn replace_field<R>(&self, store: impl FnOnce(&mut Fields) -> R) {
        let old = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            store(&mut fields)
        };
        drop(old);
    }
    pub(super) fn text_in_read(&self, _read: &crate::native_view::ViewReadLoan<'_>) -> Result<crate::native_spannable::TextLease, CallbackFailure> {
        Ok(self.read_fields(|fields| fields.text.clone()).rooted())
    }
    pub(super) fn current_text_length(&self, _read: &crate::native_view::ViewReadLoan<'_>) -> Result<i32, CallbackFailure> {
        let text = self.read_fields(|fields| fields.text.clone());
        text.text().len()
    }
    pub(super) fn hint_in_read(&self, _read: &crate::native_view::ViewReadLoan<'_>) -> Result<Option<crate::native_spannable::TextLease>, CallbackFailure> {
        Ok(self.read_fields(|fields| fields.hint.clone()).map(|text| text.rooted()))
    }
}
