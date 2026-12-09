// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/text/TextPaint.java
// Copyright (C) 2006 The Android Open Source Project

//! Stateless canonical TextPaint and inherited Paint API view. No fields copy.
use native_application_abi::Reference;
use native_graphics_paint_client::{Paint,PaintApiReference};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,marker::PhantomData,mem::MaybeUninit,rc::Rc};
/// Same canonical MAIN TextPaint allocation with its inherited Paint view.
pub struct TextPaint{object:Reference,paint:*mut c_void,_main:PhantomData<Rc<()>>}
impl TextPaint{
    /// Original default TextPaint constructor, with flags zero.
    pub fn new()->Result<Self,CallbackFailure>{Self::with_flags(0)}
    /// Original TextPaint(flags), retaining the actual inherited Paint.
    pub fn with_flags(flags:i32)->Result<Self,CallbackFailure>{
        extern "C"{fn native_text_paint_sdk_new(flags:i32,output:*mut Reference,paint:*mut *mut c_void)->*mut c_void;}
        let mut object=MaybeUninit::uninit();let mut paint=std::ptr::null_mut();
        let failure=unsafe{native_text_paint_sdk_new(flags,object.as_mut_ptr(),&mut paint)};
        if !failure.is_null(){return Err(unsafe{CallbackFailure::from_owned_handle(failure)});}
        Ok(Self{object:unsafe{object.assume_init()},paint,_main:PhantomData})
    }
    /// Receives TextView.getPaint's retained TextPaint and its inherited Paint.
    ///
    /// # Safety
    /// Both parts must have been issued together by the TextView owner and be
    /// usable on this thread for the whole retained reference.
    pub unsafe fn from_text_view_result(result: PaintApiReference) -> Self {
        Self { object: result.source, paint: result.handle, _main: PhantomData }
    }
    /// Borrows this original TextPaint while its complete SDK lease stays live.
    pub fn as_reference(&self)->&Reference{&self.object}
    /// Same inherited mutable Paint. Cloning the source below retains the
    /// original TextPaint, never a separate Paint or copied layout state.
    pub fn paint(&self)->Paint{
        unsafe { Paint::from_api_reference(PaintApiReference{handle:self.paint,source:self.object.clone()}) }
    }
}
