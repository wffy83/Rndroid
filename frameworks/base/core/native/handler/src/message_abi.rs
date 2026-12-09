// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/Handler.java
// Copyright (C) 2006 The Android Open Source Project

//! Original Message lifecycle at Handler/MessageQueue/Looper boundaries.
//! Operations return to the Message owner; the queue never interprets its object layout.
#![allow(missing_docs)]
use std::ffi::c_void;

/// The original Handler subclass's immutable dispatch binding, owned by that class's image.
/// Clone/release retain the SAME class instance; dispatch borrows a shared Message handle.
/// class_name is immutable UTF-8, valid through release. No class-loader lookup is introduced.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct HandlerDispatchReference {
    pub context: *const c_void,
    pub retain: unsafe extern "C" fn(*const c_void),
    pub release: unsafe extern "C" fn(*const c_void),
    pub dispatch: unsafe extern "C" fn(*const c_void, *const c_void) -> *mut c_void,
    pub class_name: *const u8,
    pub class_name_length: usize,
}

/// Original Handler.Callback instance, distinct from a Handler subclass.
/// The Boolean result controls the original dispatchMessage fallback; it is
/// never inferred from callback success. Retention preserves the SAME instance.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct HandlerCallbackReference {
    pub context: *const c_void,
    pub retain: unsafe extern "C" fn(*const c_void),
    pub release: unsafe extern "C" fn(*const c_void),
    pub handle_message: unsafe extern "C" fn(*const c_void, *const c_void, *mut bool) -> *mut c_void,
}

/// Fields cleared during recycle may have Native finalizers. Clearing is performed at the
/// original queue point; their last releases happen after leaving the extra Rust field lock.
#[repr(C)]
pub struct RetiredReferences {
    pub context: *mut c_void,
    pub release: Option<unsafe extern "C" fn(*mut c_void)>,
}
unsafe impl Send for RetiredReferences {}
impl Drop for RetiredReferences {
    fn drop(&mut self) {
        if let Some(release) = self.release {
            unsafe {
                release(self.context);
            }
        }
    }
}

/// All operations borrow the same context as dispatch. Only check_in_use may reenter this
/// queue (original Message.toString on error), under its recursive monitor with no Rust field
/// borrow held. Other operations must not dispatch user callbacks; only prepare adopts its
/// owned Handler reference. check_in_use returns
/// a retained original CallbackFailure or null. recycle clears fields/returns to the shared
/// Message pool, but transfers final releases out of the queue's Rust state guard.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Lifecycle {
    pub prepare: unsafe extern "C" fn(*mut c_void, *const c_void, i32, bool),
    pub check_in_use: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    pub mark_enqueued: unsafe extern "C" fn(*mut c_void, u64),
    pub recycle: unsafe extern "C" fn(*mut c_void) -> RetiredReferences,
}

