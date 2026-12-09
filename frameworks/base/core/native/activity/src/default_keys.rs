// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/Activity.java
// Copyright (C) 2006 The Android Open Source Project

//! Activity.setDefaultKeyMode and its original private Spannable field.
//! The Builder/Selection algorithms stay in the shared text Framework owner.
use crate::native_activity::ActivityBaseReference;
use crate::native_spannable::{selection, Editable};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,sync::atomic::Ordering};
impl ActivityBaseReference {
    // Repeat and system-key paths clear the same private editable before
    // returning the event to the Window's original fallback.
    pub(super) fn clear_default_key_text(&self) -> Result<(), CallbackFailure> {
        let text = self.0.default_key_ssb.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        text.clear()?;
        text.clear_spans()?;
        selection::set_selection(text.as_ref(), 0)
    }

    /// Original mode store precedes validation and the nullable Builder store.
    /// A failed allocation or Selection write retains its committed prefix.
    pub fn set_default_key_mode(&self, mode:i32)->Result<(),CallbackFailure>{
        self.0.default_key_mode.store(mode,Ordering::Relaxed);
        match mode {
            0|2=>{
                let old=self.0.default_key_ssb.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
                drop(old);Ok(())
            },
            1|3|4=>{
                let value=crate::native_spannable::SpannableStringBuilder::new_empty()?;
                let old=self.0.default_key_ssb.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .replace(value);
                drop(old);
                let value=self.0.default_key_ssb.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone();
                let value=value.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                crate::native_spannable::selection::set_selection(value.as_ref(),0)
            },
            _=>Err(native_throwable_sdk::illegal_argument_message(None)),
        }
    }
}
/// # Safety
/// Same constructor-issued Frame Activity on its original owner.
// API: M:android.app.Activity#setDefaultKeyMode(int)
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_set_default_key_mode(reference:*const Reference,mode:i32)->*mut c_void{
    let result=(||{
        let reference=reference.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let base=ActivityBaseReference::from_borrowed_activity_reference(reference)
            .ok_or_else(||CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidInput,"invalid Activity receiver")))?;
        base.set_default_key_mode(mode)
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
