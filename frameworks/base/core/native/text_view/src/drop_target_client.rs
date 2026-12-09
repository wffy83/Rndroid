// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/TextView.java
// Copyright (C) 2006 The Android Open Source Project

//! Thin API readers for the SAME TextView/Editor/Colors/TextPaint objects.
use super::*;
impl TextView{
    /// Sets the original text from a retained CharSequence.
    pub fn set_text_sequence(view:&View,text:Option<&native_spannable_client::CharSequence>)->Result<(),CallbackFailure>{
        extern "C"{fn native_text_view_sdk_set_text_sequence(view:*const Reference,text:*const Reference)->*mut c_void;}
        unsafe { check(native_text_view_sdk_set_text_sequence(view.as_reference(),text.map_or(std::ptr::null(),|text|text.as_reference()))) }
    }
    /// Returns the original nullable text colors.
    pub fn text_colors(view:&View)->Result<Option<native_color_state_list_client::ColorStateList>,CallbackFailure>{
        extern "C"{fn native_text_view_sdk_text_colors(view:*const Reference,out:*mut *mut c_void)->*mut c_void;}
        let mut out=std::ptr::null_mut();
        unsafe {
            check(native_text_view_sdk_text_colors(view.as_reference(),&mut out))?;
            Ok(std::ptr::NonNull::new(out).map(|out|native_color_state_list_client::ColorStateList::from_native_handle(out)))
        }
    }
    /// Reads the same original text layout's current line count.
    pub fn line_count(view:&View)->Result<i32,CallbackFailure>{
        extern "C"{fn native_text_view_sdk_line_count(view:*const Reference,out:*mut i32)->*mut c_void;}
        let mut out=0;
        unsafe { check(native_text_view_sdk_line_count(view.as_reference(),&mut out))?; }
        Ok(out)
    }
    /// Reads this same original TextView/Editor's input-type value.
    /// # Safety
    /// Same complete TextView/source on the original serialized Editor owner.
    pub unsafe fn input_type(view:&View)->Result<i32,CallbackFailure>{
        extern "C"{fn native_text_view_sdk_input_type(view:*const Reference,out:*mut i32)->*mut c_void;}
        let mut out=0;check(native_text_view_sdk_input_type(view.as_reference(),&mut out))?;Ok(out)
    }
    /// Sets the original input type through the same TextView/Editor path.
    pub fn set_input_type(view:&View,value:i32)->Result<(),CallbackFailure>{
        extern "C"{fn native_text_view_sdk_set_input_type(view:*const Reference,value:i32)->*mut c_void;}
        unsafe { check(native_text_view_sdk_set_input_type(view.as_reference(),value)) }
    }
    /// Invokes the original TextView superclass size-change body.
    pub fn on_size_changed_super(view:&View,w:i32,h:i32,ow:i32,oh:i32)->Result<(),CallbackFailure>{
        extern "C"{fn native_text_view_sdk_super_size_changed(view:*const Reference,w:i32,h:i32,ow:i32,oh:i32)->*mut c_void;}
        unsafe { check(native_text_view_sdk_super_size_changed(view.as_reference(),w,h,ow,oh)) }
    }
    /// Retains the original TextPaint returned by TextView.getPaint.
    pub fn text_paint(view: &View) -> Result<native_text_paint_client::TextPaint, CallbackFailure> {
        extern "C"{fn native_text_view_sdk_get_paint(view:*const Reference,out:*mut native_graphics_paint_client::PaintApiReference)->*mut c_void;}
        let mut output = MaybeUninit::uninit();
        unsafe {
            check(native_text_view_sdk_get_paint(view.as_reference(), output.as_mut_ptr()))?;
            Ok(native_text_paint_client::TextPaint::from_text_view_result(output.assume_init()))
        }
    }
    /// Reads the text size from that same original TextPaint's inherited Paint API.
    pub fn text_size(view:&View)->Result<f32,CallbackFailure>{Ok(Self::paint(view)?.text_size())}
}
