// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless original IDisplayWindowListener constructor and actual callbacks.
#![deny(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_display_window_listener_sdk;

use native_application_abi::{SharedReference, Reference, SourceBinding};
use native_configuration_client::Configuration;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
/// Same-version actual subclass object and six generated override slots.
#[repr(C)]
#[derive(Clone)]
pub struct ListenerCallbacks {
    /// Original APP subclass allocation with weak enclosing-controller backedge.
    pub object: Reference,
    /// Same immutable original concrete class's UTF-8 declaration.
    pub class_name: *const u8,
    /// Length of that declaration, live through object/source.
    pub class_name_length: usize,
    /// Original onDisplayAdded.
    pub added: unsafe extern "C" fn(*const c_void, i32) -> *mut c_void,
    /// Original onDisplayConfigurationChanged, with a nullable same-object loan.
    pub changed: unsafe extern "C" fn(*const c_void, i32, *const Configuration) -> *mut c_void,
    /// Original onDisplayRemoved.
    pub removed: unsafe extern "C" fn(*const c_void, i32) -> *mut c_void,
    /// Original onFixedRotationStarted.
    pub fixed_started: unsafe extern "C" fn(*const c_void, i32, i32) -> *mut c_void,
    /// Original onFixedRotationFinished.
    pub fixed_finished: unsafe extern "C" fn(*const c_void, i32) -> *mut c_void,
    /// Original nullable lists, not prematurely converted on the Binder thread.
    pub keep_clear: unsafe extern "C" fn(*const c_void, i32, *const Reference, *const Reference) -> *mut c_void,
}
// Constructor contract protects immutable class bytes/operations through source.
unsafe impl Send for ListenerCallbacks {}
unsafe impl Sync for ListenerCallbacks {}
/// Original subclass's Frame object, not another native Binder identity.
#[derive(Clone)]
pub struct Listener(SharedReference);
impl Listener {
    /// Original Binder superclass construction before the init callback append.
    /// # Safety
    /// Immutable class bytes and all operations belong to this actual subclass
    /// and remain valid through object/source, including every release return.
    pub unsafe fn new(callbacks: ListenerCallbacks, source: &SourceBinding) -> Result<Self, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        let failure = unsafe { native_display_window_listener_sdk_new(&callbacks, source, output.as_mut_ptr()) };
        if failure.is_null() { Ok(Self(unsafe { SharedReference::from_owned(output.assume_init()) })) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Same object borrowed for the actual IWindowManager registration.
    pub fn as_reference(&self) -> &Reference { self.0.as_reference() }
}
extern "C" {
    fn native_display_window_listener_sdk_new(callbacks: *const ListenerCallbacks,
        source: *const SourceBinding, output: *mut Reference) -> *mut c_void;
}
