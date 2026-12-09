// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Public View nested-scroll child operations, dispatched on the actual View owner.
use super::{object_owner::check_ui_owner, sdk::receiver, ViewReference};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, ptr};

unsafe fn with_view<T>(
    input: *const Reference,
    call: impl FnOnce(ViewReference) -> Result<T, CallbackFailure>,
) -> Result<T, CallbackFailure> {
    let view = unsafe { receiver(input)? };
    check_ui_owner(view.view())?;
    call(view)
}

fn finish(result: Result<(), CallbackFailure>) -> *mut c_void {
    result
        .err()
        .map_or(ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// # Safety
/// The View reference remains valid through callbacks on its actual Looper.
// API: M:android.view.View#setNestedScrollingEnabled(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_set_nested_scrolling_enabled(
    input: *const Reference,
    enabled: bool,
) -> *mut c_void {
    finish(unsafe {
        with_view(input, |view| {
            view.view().set_nested_scrolling_enabled(enabled)
        })
    })
}

/// # Safety
/// Same View with a writable output, queried on the owner Looper.
// API: M:android.view.View#isNestedScrollingEnabled(), M:android.view.View#hasNestedScrollingParent()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_nested_scroll_state(
    input: *const Reference,
    parent: bool,
    output: *mut bool,
) -> *mut c_void {
    finish(unsafe {
        with_view(input, |view| {
            let view = view.view();
            output.write(if parent {
                view.has_nested_scrolling_parent()
            } else {
                view.is_nested_scrolling_enabled()
            });
            Ok(())
        })
    })
}

/// # Safety
/// Original View and writable acceptance result through parent callbacks.
// API: M:android.view.View#startNestedScroll(int)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_start_nested_scroll(
    input: *const Reference,
    axes: i32,
    output: *mut bool,
) -> *mut c_void {
    finish(unsafe {
        with_view(input, |view| {
            output.write(view.view().start_nested_scroll(axes)?);
            Ok(())
        })
    })
}

/// # Safety
/// Same View source through the accepted parent's stop callback.
// API: M:android.view.View#stopNestedScroll()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_stop_nested_scroll(
    input: *const Reference,
) -> *mut c_void {
    finish(unsafe { with_view(input, |view| view.view().stop_nested_scroll()) })
}

/// # Safety
/// The View and distinct writable output buffers remain valid through return.
// API: M:android.view.View#dispatchNestedPreScroll(int,int,int[],int[])
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_dispatch_nested_pre_scroll(
    input: *const Reference,
    dx: i32,
    dy: i32,
    consumed: *mut [i32; 2],
    offset: *mut [i32; 2],
    output: *mut bool,
) -> *mut c_void {
    finish(unsafe {
        with_view(input, |view| {
            output.write(view.view().dispatch_nested_pre_scroll(
                [dx, dy],
                consumed.as_mut(),
                offset.as_mut(),
            )?);
            Ok(())
        })
    })
}

/// # Safety
/// The View and distinct writable output buffers remain valid through return.
// API: M:android.view.View#dispatchNestedScroll(int,int,int,int,int[])
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_dispatch_nested_scroll(
    input: *const Reference,
    dx_consumed: i32,
    dy_consumed: i32,
    dx_unconsumed: i32,
    dy_unconsumed: i32,
    offset: *mut [i32; 2],
    output: *mut bool,
) -> *mut c_void {
    finish(unsafe {
        with_view(input, |view| {
            output.write(view.view().dispatch_nested_scroll(
                [dx_consumed, dy_consumed],
                [dx_unconsumed, dy_unconsumed],
                offset.as_mut(),
            )?);
            Ok(())
        })
    })
}

/// # Safety
/// The View source and writable output remain valid through parent callbacks.
// API: M:android.view.View#dispatchNestedPreFling(float,float), M:android.view.View#dispatchNestedFling(float,float,boolean)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_dispatch_nested_fling(
    input: *const Reference,
    vx: f32,
    vy: f32,
    pre_fling: bool,
    consumed: bool,
    output: *mut bool,
) -> *mut c_void {
    finish(unsafe {
        with_view(input, |view| {
            let accepted = if pre_fling {
                view.view().dispatch_nested_pre_fling([vx, vy])?
            } else {
                view.view().dispatch_nested_fling([vx, vy], consumed)?
            };
            output.write(accepted);
            Ok(())
        })
    })
}

/// # Safety
/// The ViewGroup source and writable output remain live through return.
// API: M:android.view.ViewGroup#getNestedScrollAxes()
#[no_mangle]
pub unsafe extern "C" fn native_view_group_sdk_nested_scroll_axes(
    input: *const Reference,
    output: *mut i32,
) -> *mut c_void {
    finish(unsafe {
        with_view(input, |view| {
            let group = view
                .allocation()?
                .inherited_group()
                .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
            output.write(group.nested_scroll_axes());
            Ok(())
        })
    })
}
