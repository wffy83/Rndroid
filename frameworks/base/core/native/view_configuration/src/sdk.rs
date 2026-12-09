// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/ViewConfiguration.java
// Copyright (C) 2006 The Android Open Source Project

//! ViewConfiguration API adapter folded into Frame. The original owner alone
//! owns its class cache, constructor, configuration reads and scaled fields.
//! This separate API fragment avoids a ViewConfiguration-owner↔View crate ring.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use crate::native_view_configuration::ViewConfiguration;
use std::{ffi::c_void,sync::Arc};
/// Original static field read, not a caller-local delay policy.
// API: M:android.view.ViewConfiguration#getScrollDefaultDelay()
#[no_mangle]
pub extern "C" fn native_view_configuration_sdk_scroll_default_delay()->i32{
    crate::native_view_configuration::scroll_default_delay()
}

// API: M:android.view.ViewConfiguration#get(android.content.Context)
unsafe extern "C" fn retain(data:*const c_void){Arc::increment_strong_count(data.cast::<ViewConfiguration>());}
// API: M:android.view.ViewConfiguration#get(android.content.Context)
unsafe extern "C" fn release(data:*const c_void){drop(Arc::from_raw(data.cast::<ViewConfiguration>()));}
/// Original density-keyed get through the actual constructor Context argument.
/// # Safety
/// Same main/Context callback owner and actual argument/source until return.
// API: M:android.view.ViewConfiguration#get(android.content.Context)
#[no_mangle]
pub unsafe extern "C" fn native_view_configuration_sdk_get(context:*const crate::native_view::object_abi::ConstructorContext,
    output:*mut Reference)->*mut c_void{
    let result=(||{
        let context=crate::native_view::constructor_context::arguments(&*context)?;
        let configuration=ViewConfiguration::get(context.context.as_ref(),
            &crate::native_view::ConstructorResources::framework().configuration)?;
        output.write(unsafe { Reference::from_class_parts(Arc::into_raw(configuration).cast(),retain,release, REFERENCE_CLASS.identity()) });
        Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original getter on this same cached object; no View field snapshot is used.
/// # Safety
/// reference is the paired original configuration API object until return.
// API: M:android.view.ViewConfiguration#getScaledTouchSlop()
#[no_mangle]
pub unsafe extern "C" fn native_view_configuration_sdk_scaled_touch_slop(reference:*const Reference,
    output:*mut i32)->*mut c_void{
    let result=(||{
        let reference=reference.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !reference.has_class(REFERENCE_CLASS.identity()){return Err(CallbackFailure::new(InvalidConfiguration));}
        output.write((*reference.as_ptr().cast::<ViewConfiguration>()).scaled_touch_slop());Ok(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
unsafe fn original<'a>(reference:*const Reference)->Result<&'a ViewConfiguration,CallbackFailure>{
    let reference=reference.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !reference.has_class(REFERENCE_CLASS.identity()){
        return Err(CallbackFailure::new(InvalidConfiguration));}
    Ok(&*reference.as_ptr().cast::<ViewConfiguration>())
}
/// Reads the original density-scaled edge slop from a live configuration.
/// # Safety
/// The canonical configuration and writable result remain live for the call.
// API: M:android.view.ViewConfiguration#getScaledEdgeSlop()
#[no_mangle]
pub unsafe extern "C" fn native_view_configuration_sdk_scaled_edge_slop(
    reference: *const Reference, output: *mut i32) -> *mut c_void {
    original(reference).map(|value| output.write(value.scaled_edge_slop()))
        .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// Same density-cached object's original paging slop.
/// # Safety
/// Canonical live reference and writable output.
// API: M:android.view.ViewConfiguration#getScaledPagingTouchSlop()
#[no_mangle]
pub unsafe extern "C" fn native_view_configuration_sdk_scaled_paging_touch_slop(reference:*const Reference,
    output:*mut i32)->*mut c_void{
    original(reference).map(|value|output.write(value.scaled_paging_touch_slop()))
        .err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Same cached object's maximum fling velocity, not a second resource read.
/// # Safety
/// Canonical live reference and writable output.
// API: M:android.view.ViewConfiguration#getScaledMaximumFlingVelocity()
#[no_mangle]
pub unsafe extern "C" fn native_view_configuration_sdk_scaled_maximum_fling_velocity(reference:*const Reference,
    output:*mut i32)->*mut c_void{
    original(reference).map(|value|output.write(value.scaled_maximum_fling_velocity()))
        .err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
#[derive(Debug)]
struct InvalidConfiguration;
/// # Safety
/// Same canonical cached object and writable output.
// API: M:android.view.ViewConfiguration#getScaledMinimumFlingVelocity()
#[no_mangle]
pub unsafe extern "C" fn native_view_configuration_sdk_scaled_minimum_fling_velocity(input:*const Reference,out:*mut i32)->*mut c_void{
    original(input).map(|value|out.write(value.scaled_minimum_fling_velocity())).err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same canonical cached object and writable output.
// API: M:android.view.ViewConfiguration#getScaledHorizontalScrollFactor()
#[no_mangle]
pub unsafe extern "C" fn native_view_configuration_sdk_scaled_horizontal_scroll_factor(input:*const Reference,out:*mut f32)->*mut c_void{
    original(input).map(|value|out.write(value.scaled_horizontal_scroll_factor())).err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same canonical cached object and writable output.
// API: M:android.view.ViewConfiguration#getScaledVerticalScrollFactor()
#[no_mangle]
pub unsafe extern "C" fn native_view_configuration_sdk_scaled_vertical_scroll_factor(input:*const Reference,out:*mut f32)->*mut c_void{
    original(input).map(|value|out.write(value.scaled_vertical_scroll_factor())).err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
impl std::fmt::Display for InvalidConfiguration{
    fn fmt(&self,out:&mut std::fmt::Formatter<'_>)->std::fmt::Result{
        out.write_str("ViewConfiguration argument is not its original API object")
    }
}
impl std::error::Error for InvalidConfiguration{}

/// Original live CoreSettings long-press timeout, with its existing error semantics.
/// # Safety
/// Exclusively writable output on the original caller.
// API: M:android.view.ViewConfiguration#getLongPressTimeout()
#[no_mangle]
pub unsafe extern "C" fn native_view_configuration_sdk_long_press_timeout(out:*mut i32)->*mut c_void{
    ViewConfiguration::long_press_timeout().map(|value|out.write(value)).err()
        .map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
