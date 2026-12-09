// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/ColorFilter.java
// Copyright (C) 2006 The Android Open Source Project

//! Stateless original ColorFilter reference. Native/class state stays in Frame.
use native_application_abi::{Reference, SharedReference};
/// The original shared ColorFilter object, including its original subtype.
#[derive(Clone)]
pub struct ColorFilter(SharedReference);
impl ColorFilter{
    /// Same original PorterDuffColorFilter; mode is the actual nonnull enum
    /// nativeInt, not a nullable Java object or a blend-filter substitute.
    pub fn new_porter_duff(color:u32,mode:i32)->Result<Self,native_handler_runtime::CallbackFailure>{
        extern "C"{fn native_porter_duff_color_filter_sdk_new(color:u32,mode:i32,output:*mut Reference)->*mut std::ffi::c_void;}
        let mut output=std::mem::MaybeUninit::uninit();
        unsafe {
            let error=native_porter_duff_color_filter_sdk_new(color,mode,output.as_mut_ptr());
            if error.is_null(){Ok(Self::from_owned_reference(output.assume_init()))}
            else{Err(native_handler_runtime::CallbackFailure::from_owned_handle(error))}
        }
    }
    /// Adopts one complete original owner-issued ColorFilter API reference.
    /// # Safety
    /// The reference was issued by that same-version allocating graphics owner.
    pub unsafe fn from_owned_reference(reference:Reference)->Self{
        // The allocating owner uses an Arc around the immutable parameters
        // and the synchronized lazy native filter.
        Self(unsafe { SharedReference::from_owned(reference) })
    }
    /// Same original object passed through Drawable/Paint API parameters.
    pub fn as_reference(&self)->&Reference{self.0.as_reference()}
    /// Borrows the same immutable original filter for a retaining owner.
    pub fn as_shared_reference(&self)->&SharedReference{&self.0}
}
