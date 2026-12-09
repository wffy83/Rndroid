// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IPinnedTaskListener subclass API transport. Binder/class state is Frame-owned.
#![deny(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_pinned_task_listener_sdk;

use native_application_abi::{Reference, SharedReference, SourceBinding};
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;

/// Same concrete subclass fields and the original three oneway overrides.
#[repr(C)]
#[derive(Clone)]
pub struct ListenerCallbacks {
    /// Same subclass fields, with an inward enclosing edge before publication.
    pub object: Reference,
    /// Original immutable concrete class declaration, live through object/source.
    pub class_name: *const u8,
    /// Original declaration's UTF-8 length.
    pub class_name_length: usize,
    /// Original movement-bounds callback.
    pub movement: unsafe extern "C" fn(*const c_void, bool) -> *mut c_void,
    /// Original IME callback, preceding movement after registration.
    pub ime: unsafe extern "C" fn(*const c_void, bool, i32) -> *mut c_void,
    /// Nullable same-object ComponentName loan; callers clone only for actual queue escape.
    pub hidden: unsafe extern "C" fn(*const c_void, *const Reference) -> *mut c_void,
}
// The original subclass/source protect immutable class bytes and operations.
unsafe impl Send for ListenerCallbacks {}
unsafe impl Sync for ListenerCallbacks {}

/// Same Frame listener object, with no fabricated or prematurely published Binder.
#[derive(Clone)]
pub struct Listener(SharedReference);
impl Listener {
    /// Original Binder superclass constructor, before register/asBinder first demand.
    /// # Safety
    /// Same-version concrete callbacks/class bytes belong to source and remain
    /// valid through every final foreign release return.
    pub unsafe fn new(callbacks: ListenerCallbacks, source: &SourceBinding)
        -> Result<Self, CallbackFailure> {
        let mut value = std::mem::MaybeUninit::uninit();
        let failure = native_pinned_task_listener_sdk_new(&callbacks, source, value.as_mut_ptr());
        if failure.is_null() { Ok(Self(SharedReference::from_owned(value.assume_init()))) }
        else { Err(CallbackFailure::from_owned_handle(failure)) }
    }
    /// Same object borrowed for IWindowManager.registerPinnedTaskListener.
    pub fn as_reference(&self) -> &Reference { self.0.as_reference() }
}
extern "C" {
    fn native_pinned_task_listener_sdk_new(callbacks: *const ListenerCallbacks,
        source: *const SourceBinding, output: *mut Reference) -> *mut c_void;
}
