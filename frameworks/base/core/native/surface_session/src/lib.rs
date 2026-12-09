// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! `android.view.SurfaceSession`'s one SurfaceComposerClient connection.
//! Construction is distinct from SurfaceComposerClient::getDefault().

#[cfg(not(native_framework_libcore))]
extern crate self as native_surface_session_client;

use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::Mutex;

extern "C" {
    fn native_surface_session_create() -> *mut c_void;
    fn native_surface_session_destroy(client: *mut c_void);
    fn native_surface_session_retain(client: *mut c_void);
    fn native_surface_session_release_retained(client: *mut c_void);
}

struct Client(NonNull<c_void>);
// SurfaceComposerClient is a RefBase object; only its strong reference is moved
// between threads, and the Rust owner never dereferences the pointer.
unsafe impl Send for Client {}
impl Drop for Client {
    fn drop(&mut self) {
        unsafe { native_surface_session_destroy(self.0.as_ptr()) }
    }
}

/// The original per-DisplayContent SurfaceSession object, including its
/// idempotent kill/final-release boundary.
pub struct SurfaceSession {
    native_client: Mutex<Option<Client>>,
}

/// A temporary strong reference to this session's original libgui client. Surface creation may
/// call SurfaceFlinger without holding SurfaceSession's Rust state mutex; `kill` can run safely
/// after the lease is taken and the native client remains alive until the lease is dropped.
pub struct SurfaceSessionClient(NonNull<c_void>);
unsafe impl Send for SurfaceSessionClient {}
unsafe impl Sync for SurfaceSessionClient {}

impl SurfaceSessionClient {
    /// The retained original `SurfaceComposerClient*` for the SurfaceControl owner bridge.
    pub fn as_native(&self) -> *mut c_void { self.0.as_ptr() }
}

impl Drop for SurfaceSessionClient {
    fn drop(&mut self) {
        unsafe { native_surface_session_release_retained(self.0.as_ptr()) }
    }
}

impl SurfaceSession {
    /// Retains this same allocating Frame session for another original Frame owner.
    /// # Safety
    /// value is a live constructor-issued API reference throughout the retain.
    pub unsafe fn from_borrowed_reference(value: &native_application_abi::Reference)
        -> Result<std::sync::Arc<Self>, native_handler_runtime::CallbackFailure> {
        if !value.has_class(SDK_SESSION_REFERENCE_CLASS.identity()) {
            return Err(native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData, "SurfaceSession API reference has an unpaired allocating issuer")));
        }
        retain_sdk_session(value.as_ptr());
        Ok(std::sync::Arc::from_raw(value.as_ptr().cast()))
    }
    /// Borrows the same per-session native client before a SurfaceControl.Builder `build`.
    /// A killed session remains killed; it is never replaced by the default global client.
    pub fn client(&self) -> Option<SurfaceSessionClient> {
        let slot = self.native_client.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let client = slot.as_ref()?.0;
        unsafe { native_surface_session_retain(client.as_ptr()) };
        Some(SurfaceSessionClient(client))
    }

    /// Calls SurfaceSession.nativeCreate: one new libgui SurfaceComposerClient
    /// with a retained strong reference under the original native tag.
    pub fn new() -> Self {
        let client = NonNull::new(unsafe { native_surface_session_create() })
            .expect("SurfaceSession.nativeCreate returned null");
        Self {
            native_client: Mutex::new(Some(Client(client))),
        }
    }

    /// Removes this object's one strong native reference at most once. The
    /// decStrong call runs after releasing the Rust data mutex, since it may
    /// synchronously destroy the libgui client and call out to other owners.
    pub fn kill(&self) {
        let client = self
            .native_client
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        drop(client);
    }
}

impl Default for SurfaceSession {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for SurfaceSession {
    fn drop(&mut self) {
        self.kill();
    }
}

// API: C:android.view.SurfaceSession#<init>()
unsafe extern "C" fn retain_sdk_session(data:*const c_void){std::sync::Arc::increment_strong_count(data.cast::<SurfaceSession>());}
// API: C:android.view.SurfaceSession#<init>()
unsafe extern "C" fn release_sdk_session(data:*const c_void){drop(std::sync::Arc::from_raw(data.cast::<SurfaceSession>()));}
/// Original SurfaceSession constructor; final lease release runs this same owner's kill.
/// # Safety
/// output is a live SDK result slot.
// API: C:android.view.SurfaceSession#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_surface_session_sdk_new(output:*mut native_application_abi::SharedReference)->*mut c_void{
    let value=std::sync::Arc::new(SurfaceSession::new());
    // SurfaceSession serializes access to its client. The same Arc can retire on any thread.
    let reference = native_application_abi::Reference::from_class_parts(
        std::sync::Arc::into_raw(value).cast(), retain_sdk_session, release_sdk_session, SDK_SESSION_REFERENCE_CLASS.identity());
    output.write(native_application_abi::SharedReference::from_owned(reference));
    std::ptr::null_mut()
}

static SDK_SESSION_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
