// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/TextView.java
// Copyright (C) 2006 The Android Open Source Project

//! Actual TextView fields/APIs selected by the original ButtonDropTarget.
use super::*;
/// # Safety
/// Same serialized TextView and canonical incoming text remain rooted to RETURN.
// API: M:android.widget.TextView#setText(CharSequence)
#[no_mangle]
pub unsafe extern "C" fn native_text_view_sdk_set_text_sequence(view:*const Reference,text:*const Reference)->*mut c_void{
    completion(with_text_read(view,|owner,read|{
        let text=text.as_ref().map(|text|crate::native_spannable::sdk::acquire(text)).transpose()?;
        owner.set_text_sequence_super(text,read)
    }))
}
/// # Safety
/// Same original TextView and independently owned nullable ColorStateList out.
// API: M:android.widget.TextView#getTextColors()
#[no_mangle]
pub unsafe extern "C" fn native_text_view_sdk_text_colors(view:*const Reference,output:*mut *mut c_void)->*mut c_void{
    completion(with(view,|owner|{output.write(owner.text_colors_super().map_or(std::ptr::null_mut(),|colors|colors.into_native_handle()));Ok(())}))
}
/// # Safety
/// Same live original layout and writable scalar through original getLineCount.
// API: M:android.widget.TextView#getLineCount()
#[no_mangle]
pub unsafe extern "C" fn native_text_view_sdk_line_count(view:*const Reference,output:*mut i32)->*mut c_void{
    completion((|| {
        let full = receiver(view)?;
        full.with_read(|read| {
            let allocation = full.allocation()?;
            let owner = allocation.text_view_superclass().ok_or_else(||
                super::super::unpaired("TextView API receiver is not its original TextView allocation"))?;
            output.write(owner.line_count_super(read)?); Ok(())
        })
    })())
}
/// # Safety
/// Same original Editor field, never a client input-type cache.
// API: M:android.widget.TextView#getInputType()
#[no_mangle]
pub unsafe extern "C" fn native_text_view_sdk_input_type(view:*const Reference,output:*mut i32)->*mut c_void{
    completion(with(view,|owner|{output.write(owner.input_type_super());Ok(())}))
}
/// # Safety
/// Same serialized receiver/text/Editor/Context and complete source to RETURN.
// API: M:android.widget.TextView#setInputType(int)
#[no_mangle]
pub unsafe extern "C" fn native_text_view_sdk_set_input_type(view:*const Reference,value:i32)->*mut c_void{
    completion(with_text_read(view,|owner,read|owner.set_input_type_super(value,read)))
}
/// TextView has no onSizeChanged override in this tree. Its actual superclass
/// is View.onSizeChanged's empty original body, not APP redispatch.
/// # Safety
/// Same original TextView capability and explicit superclass call.
// API: M:android.view.View#onSizeChanged(int,int,int,int)
#[no_mangle]
pub unsafe extern "C" fn native_text_view_sdk_super_size_changed(view:*const Reference,_w:i32,_h:i32,_ow:i32,_oh:i32)->*mut c_void{
    completion(with(view,|_owner|Ok(())))
}
