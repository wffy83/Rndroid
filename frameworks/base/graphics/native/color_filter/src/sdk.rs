// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/ColorFilter.java
// Copyright (C) 2006 The Android Open Source Project

//! Same original allocating ColorFilter, not a copied Paint/filter object.
use crate::native_graphics_color_filter::{ColorFilter,BlendModeColorFilter,PorterDuffColorFilter,LazyFilter,Kind};
use native_application_abi::Reference;
use std::{ffi::c_void,sync::Arc};
/// Original nonnull PorterDuff.Mode constructor; the field remains lazy and
/// no native SkColorFilter is allocated until the real native_instance read.
/// # Safety
/// mode is an actual nonnull original enum's nativeInt (0..17); output is writable.
// API: C:android.graphics.PorterDuffColorFilter#<init>(int,android.graphics.PorterDuff.Mode)
#[no_mangle]
pub unsafe extern "C" fn native_porter_duff_color_filter_sdk_new(color:u32,mode:i32,output:*mut Reference)->*mut c_void{
    if !(0..=17).contains(&mode){return native_handler_runtime::CallbackFailure::new(
        std::io::Error::new(std::io::ErrorKind::InvalidData,"PorterDuff.Mode is not its original enum value")).into_owned_handle();}
    let filter=ColorFilter::PorterDuff(PorterDuffColorFilter::new(color,mode));
    output.write(reference(&filter));std::ptr::null_mut()
}
// API: M:android.graphics.Paint#getColorFilter(), M:android.graphics.Paint#setColorFilter(android.graphics.ColorFilter)
unsafe extern "C" fn retain(value:*const c_void){Arc::increment_strong_count(value.cast::<LazyFilter>());}
// API: M:android.graphics.Paint#getColorFilter(), M:android.graphics.Paint#setColorFilter(android.graphics.ColorFilter)
unsafe extern "C" fn release(value:*const c_void){drop(Arc::from_raw(value.cast::<LazyFilter>()));}
/// Issues the SAME original class allocation. Paint's clone and API roundtrip
/// retain this original Arc, including its immutable fields and lazy native peer.
pub fn reference(filter:&ColorFilter)->Reference{
    let native=match filter{ColorFilter::Blend(filter)=>&filter.native,
        ColorFilter::PorterDuff(filter)=>&filter.native};
    unsafe { Reference::from_class_parts(Arc::into_raw(native.clone()).cast(),retain,release, REFERENCE_CLASS.identity()) }
}
/// Validates this original owner and retains that same object, not its pixels.
/// # Safety
/// The borrowed reference and its resident operations remain live through return.
pub unsafe fn acquire(reference:&Reference)->Option<ColorFilter>{
    if !reference.has_class(REFERENCE_CLASS.identity()){return None;}
    Arc::increment_strong_count(reference.as_ptr().cast::<LazyFilter>());
    let native=Arc::from_raw(reference.as_ptr().cast::<LazyFilter>());
    Some(match native.kind{
        Kind::Blend{..}=>ColorFilter::Blend(BlendModeColorFilter{native}),
        Kind::PorterDuff{..}=>ColorFilter::PorterDuff(PorterDuffColorFilter{native}),
    })
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
