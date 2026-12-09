// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/KeyEvent.java
// Copyright (C) 2006 The Android Open Source Project

//! Stateless client of Framework's KeyEvent object and constructor.

#[cfg(not(native_framework_libcore))]
extern crate self as native_key_event_client;

use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, mem::MaybeUninit};

extern "C" {
    fn native_key_event_sdk_new(down_time: i64, event_time: i64, action: i32, code: i32,
        repeat: i32, meta_state: i32, device_id: i32, scan_code: i32, flags: i32, source: i32,
        output: *mut Reference);
    fn native_key_event_sdk_set_display_id(event: *const Reference, display: i32) -> *mut c_void;
    fn native_key_event_sdk_normalize_meta_state(state: i32) -> i32;
}

/// Original KeyEvent.normalizeMetaState, using the same Framework implementation as dispatch.
pub fn normalize_meta_state(state: i32) -> i32 {
    unsafe { native_key_event_sdk_normalize_meta_state(state) }
}

/// Holds the original Framework KeyEvent.
#[derive(Clone)]
pub struct KeyEvent(Reference);

impl KeyEvent {
    /// Original ten-argument constructor, with timestamps in milliseconds.
    #[allow(clippy::too_many_arguments)]
    pub fn new(down_time: i64, event_time: i64, action: i32, code: i32, repeat: i32,
        meta_state: i32, device_id: i32, scan_code: i32, flags: i32, source: i32) -> Self {
        let mut output = MaybeUninit::uninit();
        unsafe {
            native_key_event_sdk_new(down_time, event_time, action, code, repeat,
                meta_state, device_id, scan_code, flags, source, output.as_mut_ptr());
            Self(output.assume_init())
        }
    }

    /// Original setDisplayId on this event before dispatch.
    pub fn set_display_id(&self, display: i32) -> Result<(), CallbackFailure> {
        let failure = unsafe { native_key_event_sdk_set_display_id(self.as_reference(), display) };
        if failure.is_null() { Ok(()) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }

    /// Same capability for another Framework API with an InputEvent parameter.
    pub fn as_reference(&self) -> &Reference { &self.0 }

    /// Borrows this same event for a synchronous View key dispatch.
    pub fn borrowed(&self) -> BorrowedKeyEvent<'_> {
        // The reference was issued by the Framework KeyEvent constructor and remains owned here.
        unsafe { BorrowedKeyEvent::from_raw(self.0.as_ptr()) }
    }
}

/// Borrow of the original input during one View key callback.
#[repr(transparent)]
#[derive(Clone, Copy)]
pub struct BorrowedKeyEvent<'a> {
    event: *const c_void,
    _lifetime: std::marker::PhantomData<&'a c_void>,
}

impl BorrowedKeyEvent<'_> {
    /// # Safety
    /// The caller holds the real Framework KeyEvent for this entire borrow.
    pub unsafe fn from_raw(event: *const c_void) -> Self {
        Self { event, _lifetime: std::marker::PhantomData }
    }

    /// Same opaque event for the original inherited View dispatch.
    pub fn as_raw(self) -> *const c_void { self.event }

    /// The action and keycode of this same KeyEvent.
    pub fn action_and_code(self) -> Result<(i32, i32), CallbackFailure> {
        extern "C" { fn native_key_event_sdk_get_action_and_code(event: *const c_void,
            action: *mut i32, code: *mut i32) -> *mut c_void; }
        let mut action = 0;
        let mut code = 0;
        let failure = unsafe { native_key_event_sdk_get_action_and_code(self.event, &mut action, &mut code) };
        if failure.is_null() { Ok((action, code)) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }

    /// The original raw modifier state, as used by isAltPressed and isShiftPressed.
    pub fn meta_state(self) -> Result<i32, CallbackFailure> {
        extern "C" { fn native_key_event_sdk_get_meta_state(event: *const c_void,
            output: *mut i32) -> *mut c_void; }
        let mut output = 0;
        let failure = unsafe { native_key_event_sdk_get_meta_state(self.event, &mut output) };
        if failure.is_null() { Ok(output) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
}
