// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Safe access to the real View's nested-scrolling session on its Looper.
#![deny(unsafe_op_in_unsafe_fn)]

use crate::View;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, ptr};

impl View<'_> {
    /// Enables child nested scrolling or ends the accepted parent session on disable.
    pub fn set_nested_scrolling_enabled(&self, enabled: bool) -> Result<(), CallbackFailure> {
        check(unsafe { native_view_sdk_set_nested_scrolling_enabled(self.as_reference(), enabled) })
    }

    /// Returns this View's nested scrolling flag.
    pub fn is_nested_scrolling_enabled(&self) -> Result<bool, CallbackFailure> {
        let mut output = false;
        check(unsafe {
            native_view_sdk_nested_scroll_state(self.as_reference(), false, &mut output)
        })?;
        Ok(output)
    }

    /// Reports whether an ancestor has accepted this View's scroll.
    pub fn has_nested_scrolling_parent(&self) -> Result<bool, CallbackFailure> {
        let mut output = false;
        check(unsafe {
            native_view_sdk_nested_scroll_state(self.as_reference(), true, &mut output)
        })?;
        Ok(output)
    }

    /// Starts a scroll with the nearest ancestor accepting the supplied Android axis flags.
    pub fn start_nested_scroll(&self, axes: i32) -> Result<bool, CallbackFailure> {
        let mut output = false;
        check(unsafe {
            native_view_sdk_start_nested_scroll(self.as_reference(), axes, &mut output)
        })?;
        Ok(output)
    }

    /// Stops the accepted parent session.
    pub fn stop_nested_scroll(&self) -> Result<(), CallbackFailure> {
        check(unsafe { native_view_sdk_stop_nested_scroll(self.as_reference()) })
    }

    /// Lets the accepted parent consume motion before this View moves.
    pub fn dispatch_nested_pre_scroll(
        &self,
        [dx, dy]: [i32; 2],
        consumed: Option<&mut [i32; 2]>,
        offset: Option<&mut [i32; 2]>,
    ) -> Result<bool, CallbackFailure> {
        let mut output = false;
        check(unsafe {
            native_view_sdk_dispatch_nested_pre_scroll(
                self.as_reference(),
                dx,
                dy,
                consumed.map_or(ptr::null_mut(), ptr::from_mut),
                offset.map_or(ptr::null_mut(), ptr::from_mut),
                &mut output,
            )
        })?;
        Ok(output)
    }

    /// Reports the consumed and remaining motion with the optional window-coordinate offset.
    pub fn dispatch_nested_scroll(
        &self,
        consumed: [i32; 2],
        unconsumed: [i32; 2],
        offset: Option<&mut [i32; 2]>,
    ) -> Result<bool, CallbackFailure> {
        let mut output = false;
        check(unsafe {
            native_view_sdk_dispatch_nested_scroll(
                self.as_reference(),
                consumed[0],
                consumed[1],
                unconsumed[0],
                unconsumed[1],
                offset.map_or(ptr::null_mut(), ptr::from_mut),
                &mut output,
            )
        })?;
        Ok(output)
    }

    /// Lets the accepted parent take the fling before local processing.
    pub fn dispatch_nested_pre_fling(&self, velocity: [f32; 2]) -> Result<bool, CallbackFailure> {
        self.dispatch_fling_to_parent(velocity, true, false)
    }

    /// Reports whether this View consumed a fling to its accepted parent.
    pub fn dispatch_nested_fling(
        &self,
        velocity: [f32; 2],
        consumed: bool,
    ) -> Result<bool, CallbackFailure> {
        self.dispatch_fling_to_parent(velocity, false, consumed)
    }

    fn dispatch_fling_to_parent(
        &self,
        [vx, vy]: [f32; 2],
        pre: bool,
        consumed: bool,
    ) -> Result<bool, CallbackFailure> {
        let mut output = false;
        check(unsafe {
            native_view_sdk_dispatch_nested_fling(
                self.as_reference(),
                vx,
                vy,
                pre,
                consumed,
                &mut output,
            )
        })?;
        Ok(output)
    }

    /// Returns the axes accepted by this ViewGroup for its current nested scroll.
    pub fn nested_scroll_axes(&self) -> Result<i32, CallbackFailure> {
        let mut output = 0;
        check(unsafe {
            native_view_group_sdk_nested_scroll_axes(self.as_reference(), &mut output)
        })?;
        Ok(output)
    }
}

fn check(error: *mut c_void) -> Result<(), CallbackFailure> {
    if error.is_null() {
        Ok(())
    } else {
        Err(unsafe { CallbackFailure::from_owned_handle(error) })
    }
}

extern "C" {
    fn native_view_sdk_set_nested_scrolling_enabled(
        input: *const Reference,
        enabled: bool,
    ) -> *mut c_void;
    fn native_view_sdk_nested_scroll_state(
        input: *const Reference,
        parent: bool,
        out: *mut bool,
    ) -> *mut c_void;
    fn native_view_sdk_start_nested_scroll(
        input: *const Reference,
        axes: i32,
        out: *mut bool,
    ) -> *mut c_void;
    fn native_view_sdk_stop_nested_scroll(input: *const Reference) -> *mut c_void;
    fn native_view_sdk_dispatch_nested_pre_scroll(
        input: *const Reference,
        dx: i32,
        dy: i32,
        consumed: *mut [i32; 2],
        offset: *mut [i32; 2],
        out: *mut bool,
    ) -> *mut c_void;
    fn native_view_sdk_dispatch_nested_scroll(
        input: *const Reference,
        dx_consumed: i32,
        dy_consumed: i32,
        dx_unconsumed: i32,
        dy_unconsumed: i32,
        offset: *mut [i32; 2],
        out: *mut bool,
    ) -> *mut c_void;
    fn native_view_sdk_dispatch_nested_fling(
        input: *const Reference,
        vx: f32,
        vy: f32,
        pre_fling: bool,
        consumed: bool,
        out: *mut bool,
    ) -> *mut c_void;
    fn native_view_group_sdk_nested_scroll_axes(
        input: *const Reference,
        out: *mut i32,
    ) -> *mut c_void;
}
