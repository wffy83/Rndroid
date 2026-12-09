// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Stateless Native calls to the shared Framework Binder local-interface owner.
//! Each Stub uses its own table. The Binder backend holds that table opaquely.
mod local_interface_abi;
mod calling_identity;
pub use calling_identity::{BinderCallingIdentity, calling_uid, clear_calling_identity, restore_calling_identity};
use local_interface_abi::{LocalView, Release};
use binder::{SpIBinder, unstable_api::AsNative};
use std::ffi::c_void;

extern "C" {
    #[cfg(target_os="android")]
    fn native_framework_binder_new_token(declaration:*const c_void,
        logical_out:*mut native_application_abi::Reference)->native_binder_constructor_abi::Result;
    #[cfg(not(target_os="android"))]
    fn native_framework_binder_new_token()->*mut c_void;
    fn native_framework_binder_allow_blocking(binder: *mut c_void);
    fn native_framework_binder_attach_local(binder: *mut c_void, descriptor: *const u8,
        length: usize, context: *mut c_void, table: *const c_void, release: Release) -> bool;
    fn native_framework_binder_query_local(binder: *mut c_void, descriptor: *const u8,
        length: usize) -> LocalView;
    fn native_framework_binder_local_record_release(record: *const c_void);
}

/// Original `new Binder()` for an untagged lifetime token: same shared Binder identity and
/// nullable interface descriptor, with no attached interface, IPC or private client registry.
/// Default dump/shell transactions are not implemented by this reached lifetime-token slice.
pub fn new_binder_token() -> Result<SpIBinder, binder::StatusCode> {
    #[cfg(target_os="android")]
    {
    let result=unsafe{native_framework_binder_new_token(std::ptr::null(),std::ptr::null_mut())};
    if !result.failure.is_null(){
        // This older token-only view has always returned its native allocation
        // status. Drop the original allocation failure, not an uninitialized peer.
        drop(unsafe{native_handler_failure_client::CallbackFailure::from_owned_handle(result.failure)});
        return Err(binder::StatusCode::NO_MEMORY);
    }
    unsafe{binder::unstable_api::new_spibinder(result.binder.cast())}.ok_or(binder::StatusCode::NO_MEMORY)
    }
    #[cfg(not(target_os="android"))]
    {
        unsafe{binder::unstable_api::new_spibinder(native_framework_binder_new_token().cast())}
            .ok_or(binder::StatusCode::NO_MEMORY)
    }
}

/// Original remote BinderProxy allowBlocking, shared by every view of this same Binder.
/// The current local consumers are generated Stubs and are returned unchanged.
pub fn allow_blocking(binder: &SpIBinder) {
    unsafe { native_framework_binder_allow_blocking(binder.as_native().cast_mut().cast()); }
}

#[cfg(target_os = "android")]
mod object_reference;
#[cfg(target_os = "android")]
pub use object_reference::{binder_from_object_reference, object_reference};

/// Attaches a generated Stub's local interface without changing its AIDL descriptor or wire.
/// Returns false for a remote Binder. Both success and rejection consume the supplied context.
/// # Safety
/// The descriptor must identify the supplied Stub's table type. Context, table and callbacks
/// must be safe to use across threads, with the originating image retained until release.
/// The release callback runs exactly once and must not unwind across C. The context must
/// not retain this Binder strongly.
pub unsafe fn attach_interface(binder: &SpIBinder, descriptor: &str, context: *mut c_void,
    table: *const c_void, release: Release) -> bool {
    native_framework_binder_attach_local(binder.as_native().cast_mut().cast(),
        descriptor.as_ptr(), descriptor.len(), context, table, release)
}

/// A snapshot of queryLocalInterface, retaining both the local owner and its original Binder.
/// Replacement affects future queries only; cached interfaces keep their original owner.
pub struct LocalInterface {
    view: LocalView,
    _binder: SpIBinder,
}
// The attaching owner guarantees Send+Sync; SpIBinder supplies its usual strong lifetime.
unsafe impl Send for LocalInterface {}
unsafe impl Sync for LocalInterface {}
impl LocalInterface {
    /// Descriptor-only local lookup: no driver transaction, identity clear or work-source entry.
    pub fn query(binder: &SpIBinder, descriptor: &str) -> Option<Self> {
        let view = unsafe { native_framework_binder_query_local(
            binder.as_native().cast_mut().cast(), descriptor.as_ptr(), descriptor.len()) };
        (!view.lease.is_null()).then(|| Self { view, _binder: binder.clone() })
    }
    /// Borrowed provider context, valid for this interface's lifetime.
    pub fn context(&self) -> *mut c_void { self.view.context }
    /// # Safety
    /// T must be the exact Stub table type attached under the queried descriptor.
    pub unsafe fn table<T>(&self) -> &T { &*self.view.table.cast::<T>() }
}
impl Drop for LocalInterface {
    fn drop(&mut self) {
        // Release before dropping our Binder: weak provider contexts can still be upgraded by
        // a reentrant destructor. Never hold a runtime lock while invoking the provider.
        unsafe { native_framework_binder_local_record_release(self.view.lease) };
    }
}
