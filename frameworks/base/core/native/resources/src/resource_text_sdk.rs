// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/res/Resources.java
// Copyright (C) 2006 The Android Open Source Project

//! Resources.getText returns its SAME cached StringBlock CharSequence.
//! No UTF16 reconstruction, additional pool or text cache lives at this seam.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
/// Same original TypedArray.getString after its existing selected row/text
/// lookup. Plain String.toString returns this SAME pooled allocation; styled
/// CharSequence.toString uses that concrete owner's original String result.
/// # Safety
/// Original array, Context/source and XML pool stay rooted through the call.
pub unsafe fn styled_string<Xml:native_system_resources_client::TypedArrayXmlPosition>(
    values:&native_system_resources_client::ThemedTypedArray<Xml>,index:usize)
    ->Result<Option<crate::native_spannable::SharedUtf16>,CallbackFailure>{
    let (_,row)=values.original_text_value(index)?;
    let text=super::super::resource_theme::styled_text(values,index)?;
    if row[0]==3&&text.is_none(){return Err(native_throwable_sdk::null_pointer_failure());}
    text.map(|text|text.text().string_value()).transpose()
}
/// # Safety
/// Actual retained Resources receiver, same synchronous API caller and writable
/// owned canonical CharSequence output. Its TextLease retains spans/code.
// API: M:android.content.res.Resources#getText(int)
#[no_mangle]
pub unsafe extern "C" fn native_resources_get_text_sequence_sdk(handle:*const c_void,id:u32,
    output:*mut Reference)->*mut c_void{
    let result=(||{
        let assets=super::source(handle)?;
        let text=super::super::rich_text::required_resource_text(&assets,id)?;
        output.write(crate::native_spannable::sdk::reference(text));Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
