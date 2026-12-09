// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless IWindowSessionCallback constructor and opaque same Session result.

#[cfg(not(native_framework_libcore))]
extern crate self as native_window_session_sdk;

use native_application_abi::{Reference, SharedReference, SourceBinding};
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
/// Actual declaring subclass, kept live by its separate source/code lease.
#[repr(C)]
#[derive(Clone)]
pub struct Callbacks {
    /// Resident subclass object; its enclosing component edge remains inward.
    pub object: Reference,
    /// Immutable UTF-8 original declaring class name.
    pub class_name: *const u8,
    /// Declaring name byte length.
    pub class_name_length: usize,
    /// Escape retains the same subclass/enclosing object, not a reconstructed listener.
    pub root: unsafe extern "C" fn(*const c_void, *mut Reference) -> *mut c_void,
    /// Actual original virtual; SystemWindows overrides it with an empty body.
    pub scale_changed: unsafe extern "C" fn(*const c_void, f32) -> *mut c_void,
}
// Same-version constructor contract: immutable declaration and thread-safe callbacks.
unsafe impl Send for Callbacks {}
unsafe impl Sync for Callbacks {}
/// Same original Stub object; a native carrier is still demanded only by asBinder.
#[derive(Clone)]
pub struct WindowSessionCallback(Reference);
impl WindowSessionCallback {
    /// Original Stub superclass construction.
    /// # Safety
    /// Callback declaration/source cover every foreign invocation and final release.
    pub unsafe fn new(callbacks: Callbacks, source: &SourceBinding) -> Result<Self, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        let failure = unsafe { native_window_session_sdk_callback_new(&callbacks, source, output.as_mut_ptr()) };
        if failure.is_null() { Ok(Self(unsafe { output.assume_init() })) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Constructor-issued object loan used by the real IWindowManager call.
    pub fn as_reference(&self) -> &Reference { &self.0 }
}
/// Opaque original Session interface, retaining its actual local object or remote Binder.
#[derive(Clone)]
pub struct WindowSession(SharedReference);
impl WindowSession {
    /// Adopt exactly the one interface reference returned by openSession.
    /// # Safety
    /// The object is the same-version allocating Framework owner's transferred reference.
    pub unsafe fn from_owned_reference(object: Reference) -> Self { Self(SharedReference::from_owned(object)) }
    /// Same object loan for subsequently reached original Session methods.
    pub fn as_reference(&self) -> &Reference { self.0.as_reference() }
}
extern "C" {
    fn native_window_session_sdk_callback_new(callbacks: *const Callbacks,
        source: *const SourceBinding, output: *mut Reference) -> *mut c_void;
}
