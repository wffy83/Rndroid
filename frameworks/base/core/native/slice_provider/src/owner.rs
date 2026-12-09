// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/slice/SliceProvider.java
// Copyright (C) 2017 The Android Open Source Project

//! Original android.app.slice.SliceProvider state and reached attachInfo in Framework.
pub mod abi;
mod dispatch;
use abi::{PermissionsReference, SliceProviderReference};
use crate::native_content_provider::ContentProvider;
use native_handler_runtime::{CallbackFailure, CallbackToken, TypedHandler};
use std::{ffi::c_void, sync::{Arc, Mutex, OnceLock}};

/// Original platform derived object, not an APP-side duplicate of its private fields.
pub struct SliceProvider {
    superclass: Arc<ContentProvider>,
    auto_grant_permissions: Option<PermissionsReference>,
    callback: Mutex<Option<&'static str>>,
    manager: Mutex<Option<crate::native_slice_manager::ManagerLease>>,
    anr: OnceLock<(TypedHandler<()>, CallbackToken)>,
}
impl SliceProvider {
    /// Original varargs constructor; the selected Settings array is private/immutable.
    /// No permission query, Handler registration, timer or Slice request is performed.
    pub fn new(permissions: Option<PermissionsReference>) -> Arc<Self> {
        let superclass = ContentProvider::new();
        Arc::new(Self { superclass, auto_grant_permissions: permissions,
            callback: Mutex::new(None), manager: Mutex::new(None), anr: OnceLock::new() })
    }
    /// Original same-platform super.attachInfo (including its virtual onCreate), followed by
    /// THIS class's getter. A false base gate does not skip the getter or rollback old fields.
    pub fn attach_info(&self,
        superclass: impl FnOnce(&Arc<ContentProvider>) -> Result<bool, CallbackFailure>,
        on_create: impl FnOnce() -> Result<bool, CallbackFailure>,
        get_manager: impl FnOnce() -> Result<Option<crate::native_slice_manager::ManagerLease>, CallbackFailure>)
        -> Result<(), CallbackFailure> {
        if superclass(&self.superclass)? { let _created = on_create()?; }
        let selected = get_manager()?;
        let old = std::mem::replace(&mut *self.manager.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), selected);
        // Retiring the old outward Context/manager reference occurs outside this implementation
        // lock. No Binder lookup or APP callback ever runs with that extra data lock held.
        drop(old);
        Ok(())
    }
}
// API: C:android.app.slice.SliceProvider#<init>(java.lang.String...)
unsafe extern "C" fn retain(data: *const c_void) { Arc::<SliceProvider>::increment_strong_count(data.cast()); }
// API: C:android.app.slice.SliceProvider#<init>(java.lang.String...)
unsafe extern "C" fn release(data: *const c_void) { drop(Arc::from_raw(data.cast::<SliceProvider>())); }
/// Retains only an original issuer reference; no APP Rust layout or virtual table is read.
/// # Safety
/// Original reference and allocating code remain live through this synchronous call.
pub unsafe fn retain_reference(reference: &SliceProviderReference) -> Result<Arc<SliceProvider>, CallbackFailure> {
    if !reference.object.has_class(REFERENCE_CLASS.identity()) {
        return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
            "SliceProvider reference was not issued by its original Framework allocator")));
    }
    (reference.object.retain_operation())(reference.object.as_ptr());
    Ok(Arc::from_raw(reference.object.as_ptr().cast()))
}
/// Original public varargs constructor's SDK entry. Retains the SAME private caller array;
/// only the original Frame owner allocation is returned to the APP. Image destruction keeps
/// the array issuer's code live until this derived owner releases its last array lease.
/// # Safety
/// Present array reference/issuer code and writable uninitialized output stay live through
/// this call. Success initializes one owned reference; failure leaves output uninitialized.
// API: C:android.app.slice.SliceProvider#<init>(java.lang.String...)
#[no_mangle]
pub unsafe extern "C" fn native_slice_provider_sdk_new(permissions: *const PermissionsReference,
    output: *mut SliceProviderReference) -> *mut c_void {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let permissions = permissions.as_ref().cloned();
        let owner = SliceProvider::new(permissions);
        let superclass = owner.superclass.as_reference();
        // The SDK caller supplies MaybeUninit. Assignment would drop an uninitialized
        // Reference and invoke arbitrary old release bytes before publishing this owner.
        output.write(SliceProviderReference { object: unsafe { native_application_abi::Reference::from_class_parts(
            Arc::into_raw(owner).cast(), retain, release, REFERENCE_CLASS.identity()) }, superclass });
    }));
    match result { Ok(()) => std::ptr::null_mut(), Err(_) => CallbackFailure::new(
        std::io::Error::new(std::io::ErrorKind::Other,
            "NativeBoundary: platform SliceProvider constructor panic")).into_owned_handle() }
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
