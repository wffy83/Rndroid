// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Existing selected-resource ABI. Complete platform calls use CoreLibart's typed owner.
#![allow(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_close_guard_abi;

use std::ffi::c_void;
#[repr(C)]
pub struct Failure {
    pub payload: *mut c_void,
    pub destroy: Option<unsafe extern "C" fn(*mut c_void)>,
    pub describe: Option<unsafe extern "C" fn(*const c_void, *mut u8, usize) -> usize>,
    /// Borrowed SAME shared Runtime error, when the actual reporter produces one.
    /// payload keeps it alive through destroy; legacy opaque producers leave this null.
    /// A consumer must retain through the existing Handler SDK before destroying payload.
    pub callback_failure: *const c_void,
}
impl Failure {
    pub const fn success() -> Self {
        Self {
            payload: std::ptr::null_mut(),
            destroy: None,
            describe: None,
            callback_failure: std::ptr::null(),
        }
    }
}
/// Selected original constant closer names. This is not a general Java String API.
#[repr(C)]
#[derive(Clone, Copy)]
pub enum Closer {
    Close = 0,
    End = 1,
    SurfaceRelease = 2,
    SurfaceControlRelease = 3,
    InputEventReceiverDispose = 4,
    AbstractCursorClose = 5,
    CursorWindowClose = 6,
    CursorWrapperInnerClose = 7,
    ContentProviderClientClose = 8,
    HardwareBufferClose = 9,
    AnimationFinish = 10,
}
impl Closer {
    pub fn name(self) -> &'static str {
        match self {
            Self::Close => "close",
            Self::End => "end",
            Self::SurfaceRelease => "Surface.release",
            Self::SurfaceControlRelease => "release",
            Self::InputEventReceiverDispose => "InputEventReceiver.dispose",
            Self::AbstractCursorClose => "AbstractCursor.close",
            Self::CursorWindowClose => "CursorWindow.close",
            Self::CursorWrapperInnerClose => "CursorWrapperInner.close",
            Self::ContentProviderClientClose => "ContentProviderClient.close",
            Self::HardwareBufferClose => "HardwareBuffer.close",
            Self::AnimationFinish => "cancel or detach or getTransformation",
        }
    }
}
#[repr(C)]
pub struct FrameView {
    pub relative_pc: u64,
    pub function_offset: u64,
    pub map_name: *const u8,
    pub map_name_length: usize,
    pub map_name_present: u8,
    pub function_name: *const u8,
    pub function_name_length: usize,
    pub function_name_present: u8,
}
extern "C" {
    pub fn native_stack_capture(result: *mut *mut c_void) -> i32;
    pub fn native_stack_frame_count(stack: *const c_void) -> usize;
    pub fn native_stack_frame(stack: *const c_void, index: usize, frame: *mut FrameView) -> i32;
    pub fn native_stack_destroy(stack: *mut c_void);
}
