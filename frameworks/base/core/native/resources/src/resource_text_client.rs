// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/res/Resources.java
// Copyright (C) 2006 The Android Open Source Project

//! Pure Resources SDK: canonical getText result and original themed drawable.
use native_handler_runtime::CallbackFailure;
use native_application_abi::Reference;
use std::{ffi::c_void,mem::MaybeUninit};
impl super::Resources{
    /// SAME Resources/StringBlock cached CharSequence, including its real spans.
    /// The existing `text` convenience projection is intentionally unchanged.
    pub fn text_sequence(&self,id:u32)->Result<native_spannable_client::CharSequence,CallbackFailure>{
        extern "C"{fn native_resources_get_text_sequence_sdk(handle:*const c_void,id:u32,
            output:*mut Reference)->*mut c_void;}
        let mut output=MaybeUninit::uninit();
        unsafe{let error=native_resources_get_text_sequence_sdk(self.borrowed_handle(),id,output.as_mut_ptr());
            if !error.is_null(){return Err(CallbackFailure::from_owned_handle(error));}
            Ok(native_spannable_client::CharSequence::from_reference(output.assume_init()))}
    }
    /// Original getDrawable(id,theme) delegates to density zero on this SAME
    /// loader/cache and canonical Drawable issuer. No temporary Drawable copy.
    pub fn drawable_with_theme(&self,id:u32,theme:Option<&super::super::Theme>)
        ->Result<Option<native_drawable_client::Drawable>,CallbackFailure>{
        self.drawable_for_density(id, 0, theme)
    }
}
