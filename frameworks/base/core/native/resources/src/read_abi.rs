// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/res/Resources.java
// Copyright (C) 2006 The Android Open Source Project

//! Stateless C ABI over the original Resources and TypedArray owners, supplied by their caller.
//! No APK, resource policy, manager, owner state or cache is linked into this boundary.
#![allow(missing_docs)]
use std::ffi::c_void;
use native_application_abi::{Reference, ReferenceClass, SharedReference};

pub type Strings = unsafe extern "C" fn(*mut c_void, *const u8, usize);
/// The public getResources result and its existing C read handle. A null handle
/// denotes Resources.mSystem, not a null Resources object. This is the original
/// same Resources carrier, factored here only to keep stateless SDKs acyclic.
#[repr(C)]
#[derive(Clone)]
pub struct ResourcesSdkView {
    object: SharedReference,
    system: bool,
}

impl ResourcesSdkView {
    /// Admits a lease from either of the original synchronized Resources owners.
    pub fn from_reference(object: Reference) -> Result<Self, Reference> {
        let system = object.has_class(ReferenceClass::SYSTEM_RESOURCES);
        if !system && !object.has_class(ReferenceClass::PACKAGE_RESOURCES) {
            return Err(object);
        }
        // The two admitted classes use thread-safe retain and release on the owner Arc.
        let object = unsafe { SharedReference::from_owned(object) };
        Ok(Self { object, system })
    }

    pub fn as_handle(&self) -> *const c_void {
        if self.system { std::ptr::null() } else { self.object.as_ptr() }
    }

    /// Transfers the original Resources lease to the image return boundary.
    pub fn into_reference(self) -> Reference {
        self.object.into_reference()
    }
}
/// The same Resources.openRawResourceFd result; its PFD and FileDescriptor
/// stay in the Framework allocating owner until the original close/release.
/// Dropping this reference does not substitute for an explicit close.
#[repr(C)]
#[derive(Clone)]
pub struct AssetFileDescriptorReference {
    object: native_application_abi::Reference,
    start_offset: unsafe extern "C" fn(*const c_void) -> i64,
    length: unsafe extern "C" fn(*const c_void) -> i64,
    close: unsafe extern "C" fn(*const c_void) -> *mut c_void,
}

impl AssetFileDescriptorReference {
    /// Issues a retained view of the original descriptor and its operations.
    ///
    /// # Safety
    /// All operations must accept this same retained descriptor and keep the
    /// original descriptor and its code live through each call and release.
    pub unsafe fn from_owner_parts(
        object: native_application_abi::Reference,
        start_offset: unsafe extern "C" fn(*const c_void) -> i64,
        length: unsafe extern "C" fn(*const c_void) -> i64,
        close: unsafe extern "C" fn(*const c_void) -> *mut c_void,
    ) -> Self {
        Self { object, start_offset, length, close }
    }

    /// Original getStartOffset on the retained descriptor.
    pub fn start_offset(&self) -> i64 {
        unsafe { (self.start_offset)(self.object.as_ptr()) }
    }

    /// Original getLength on the actual raw asset's declared length.
    pub fn length(&self) -> i64 {
        unsafe { (self.length)(self.object.as_ptr()) }
    }

    /// Closes the original PFD, transferring its failure on error.
    pub fn close(&self) -> Result<(), native_handler_failure_client::CallbackFailure> {
        let failure = unsafe { (self.close)(self.object.as_ptr()) };
        if failure.is_null() {
            Ok(())
        } else {
            Err(unsafe { native_handler_failure_client::CallbackFailure::from_owned_handle(failure) })
        }
    }
}

/// Synchronous original AssetManager.getLocales UTF-16 element transfer.
pub type AssetLocaleReceiver = unsafe extern "C" fn(*mut c_void, *const u16, usize);
type AssetLocales = unsafe extern "C" fn(*const c_void, *mut c_void, AssetLocaleReceiver) -> *mut c_void;
/// A retained capability for the exact AssetManager returned by ResourcesImpl.
/// Its manager and Java/native monitors stay in the Framework allocating owner.
#[repr(C)]
pub struct AssetManagerReference {
    data: *const c_void,
    retain: unsafe extern "C" fn(*const c_void),
    release: unsafe extern "C" fn(*const c_void),
    locales: AssetLocales,
}

impl AssetManagerReference {
    /// Issues one owned reference to the original synchronized AssetManager.
    ///
    /// # Safety
    /// All operations must take this same retained object. They must be safe
    /// to call concurrently and keep its object and code live through return.
    pub unsafe fn from_owner_parts(
        data: *const c_void,
        retain: unsafe extern "C" fn(*const c_void),
        release: unsafe extern "C" fn(*const c_void),
        locales: AssetLocales,
    ) -> Self {
        Self { data, retain, release, locales }
    }

    /// Original getLocales(false), retaining Android's ordering and UTF-16 units.
    pub fn locales(&self) -> Result<Vec<Vec<u16>>, native_handler_failure_client::CallbackFailure> {
        // API: M:android.content.res.AssetManager#getLocales()
        unsafe extern "C" fn receive(output: *mut c_void, text: *const u16, length: usize) {
            let units = if length == 0 {
                Vec::new()
            } else {
                unsafe { std::slice::from_raw_parts(text, length) }.to_vec()
            };
            unsafe { &mut *output.cast::<Vec<Vec<u16>>>() }.push(units);
        }

        let mut output = Vec::<Vec<u16>>::new();
        let failure = unsafe { (self.locales)(self.data, std::ptr::from_mut(&mut output).cast(), receive) };
        if failure.is_null() {
            Ok(output)
        } else {
            Err(unsafe { native_handler_failure_client::CallbackFailure::from_owned_handle(failure) })
        }
    }
}
impl Clone for AssetManagerReference {
    fn clone(&self) -> Self {
        unsafe { (self.retain)(self.data) };
        Self { data: self.data, retain: self.retain, release: self.release, locales: self.locales }
    }
}
impl Drop for AssetManagerReference {
    fn drop(&mut self) { unsafe { (self.release)(self.data) }; }
}
// The issued owner capability retains the same existing synchronized manager,
// not a raw independent AssetManager2 pointer or an APP-owned resource graph.
unsafe impl Send for AssetManagerReference {}
unsafe impl Sync for AssetManagerReference {}
pub struct ResourceReadError {
    pub not_found: bool,
    pub message: String,
    /// Retained producer Throwable, not reconstructed from a truncated diagnostic by callers.
    pub original: Option<binder::LocalException>,
}
impl ResourceReadError {
    /// Transfers the Resources producer's existing Throwable lease, if supplied.
    /// An opaque Native failure remains that same error; its text is not an exception class.
    #[cold]
    #[inline(never)]
    pub fn into_callback_failure(mut self) -> native_handler_failure_client::CallbackFailure {
        match self.original.take() {
            Some(original) => native_binder_failure_sdk::status_to_callback_failure(
                binder::Status::from(binder::StatusCode::UNKNOWN_ERROR)
                    .with_local_exception(original)),
            None => native_handler_failure_client::CallbackFailure::new(self),
        }
    }
}
impl std::fmt::Debug for ResourceReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ResourceReadError").field("not_found", &self.not_found)
            .field("message", &self.message).field("has_original", &self.original.is_some()).finish()
    }
}
impl std::fmt::Display for ResourceReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.message.is_empty() {
            if let Some(original) = &self.original {
                // Only an explicit diagnostic reader formats the original producer.
                // Typed delivery itself neither evaluates toString nor loses this lease.
                let failure = native_binder_failure_sdk::status_to_callback_failure(
                    binder::Status::from(binder::StatusCode::UNKNOWN_ERROR)
                        .with_local_exception(original.clone()));
                return std::fmt::Display::fmt(&failure, f);
            }
        }
        f.write_str(&self.message)
    }
}
impl std::error::Error for ResourceReadError {}

/// Synchronous C-only error delivery from the actual Resources owner. Message and original
/// reference are borrowed for the call; the receiver retains before the producer releases.
#[repr(C)]
pub struct ReadFailure {
    pub context: *mut c_void,
    pub report: unsafe extern "C" fn(*mut c_void, i32, *const u8, usize, *const binder::LocalException),
}
impl ReadFailure {
    /// # Safety
    /// The returned sink may only be used synchronously while output remains alive, with no
    /// simultaneous Rust access to output; it must never be retained by the producer.
    pub unsafe fn receiver(output: &mut Option<ResourceReadError>) -> Self {
        unsafe extern "C" fn receive(context: *mut c_void, code: i32, message: *const u8,
            length: usize, original: *const binder::LocalException) {
            *context.cast::<Option<ResourceReadError>>() = Some(ResourceReadError { not_found: code == 1,
                message: text(message, length), original: original.as_ref().cloned() });
        }
        Self { context: (output as *mut Option<ResourceReadError>).cast(), report: receive }
    }
}
unsafe fn text(bytes: *const u8, length: usize) -> String {
    if length == 0 { String::new() } else { std::str::from_utf8(std::slice::from_raw_parts(bytes, length)).expect("owner UTF-8").to_owned() }
}
