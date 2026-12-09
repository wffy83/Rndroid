// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/slice/SliceProvider.java
// Copyright (C) 2017 The Android Open Source Project

//! Pure public SliceProvider SDK; its platform fields/base/manager remain in Frame.

#[cfg(not(native_framework_libcore))]
extern crate self as native_slice_provider_client;

#[cfg(not(native_framework_libcore))]
mod abi;
#[cfg(native_framework_libcore)]
use crate::native_slice_provider::abi;
use abi::{PermissionsReference, SliceProviderReference};
pub use abi::{SliceCallbackRequest};
#[cfg(not(native_framework_libcore))]
pub use abi::{ON_BIND, ON_DESCENDANTS, ON_PERMISSION, ON_PINNED, ON_UNPINNED};
use native_content_provider_image_abi::Attachment;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, mem::MaybeUninit, panic::{catch_unwind, AssertUnwindSafe}, sync::Arc};

struct PermissionArray {
    _strings: Vec<Option<Vec<u16>>>,
    views: Vec<native_uri_abi::Text>,
}
// These pointers refer only to its own immutable backing; Arc leases outlive every view.
unsafe impl Send for PermissionArray {}
unsafe impl Sync for PermissionArray {}
/// Original caller-owned private varargs array, shared by inner/wrapper/platform fields.
/// The SDK representation removes Java's array form, not its shared allocation/identity.
#[derive(Clone)]
pub struct Permissions(Arc<PermissionArray>);
impl Permissions {
    /// Adopts the original newly constructed immutable array, without owner-side duplication.
    pub fn new(strings: Vec<Option<Vec<u16>>>) -> Self {
        let views = strings.iter().map(|value| native_uri_abi::Text::new(value.as_deref())).collect();
        Self(Arc::new(PermissionArray { _strings: strings, views }))
    }
    /// Original array length check used by the wrapper constructor, not a permission query.
    pub fn is_empty(&self) -> bool { self.0.views.is_empty() }
    fn reference(&self) -> PermissionsReference {
        PermissionsReference { object: unsafe { native_application_abi::Reference::from_raw_parts(
            Arc::into_raw(Arc::clone(&self.0)).cast(), retain_array, release_array ) },
            values: self.0.views.as_ptr(), length: self.0.views.len() }
    }
}
// API: C:android.app.slice.SliceProvider#<init>(java.lang.String...)
unsafe extern "C" fn retain_array(data: *const c_void) {
    Arc::<PermissionArray>::increment_strong_count(data.cast());
}
// API: C:android.app.slice.SliceProvider#<init>(java.lang.String...)
unsafe extern "C" fn release_array(data: *const c_void) { drop(Arc::from_raw(data.cast::<PermissionArray>())); }

/// Original derived owner lease. It holds no platform private state in the APK.
pub struct SliceProvider(SliceProviderReference);
impl SliceProvider {
    /// Original varargs constructor on the original shared Framework allocator.
    pub fn new(permissions: Option<&Permissions>) -> Result<Self, CallbackFailure> {
        let permissions = permissions.map(Permissions::reference);
        let mut reference = MaybeUninit::uninit();
        complete(unsafe { native_slice_provider_sdk_new(permissions.as_ref().map_or(
            std::ptr::null(), |permissions| permissions as *const PermissionsReference),
            reference.as_mut_ptr()) })?;
        Ok(Self(unsafe { reference.assume_init() }))
    }
    /// Borrows this derived allocation's original superclass for its image receipt.
    pub fn superclass_reference(&self) -> native_content_provider_abi::Reference { self.0.superclass }
    /// Original public attachInfo; onCreate is synchronous/borrowed, never registered or stored.
    /// # Safety
    /// Original Attachment/super invocation stays live through the complete public call.
    pub unsafe fn attach_info<F: FnMut() -> Result<bool, CallbackFailure>>(&self,
        attachment: &Attachment, simple_name: &[u16], mut create: F) -> Result<(), CallbackFailure> {
        attachment.validate()?;
        // API: M:android.content.ContentProvider#onCreate()
        unsafe extern "C" fn on_create<F: FnMut() -> Result<bool, CallbackFailure>>(
            state: *mut c_void, created: *mut bool) -> *mut c_void {
            match catch_unwind(AssertUnwindSafe(|| (*state.cast::<F>())())) {
                Ok(Ok(value)) => { *created = value; std::ptr::null_mut() },
                Ok(Err(original)) => original.into_owned_handle(),
                Err(_) => CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                    "NativeBoundary: SliceProvider onCreate callback panic")).into_owned_handle(),
            }
        }
        complete(native_slice_provider_sdk_attach_info(&self.0, attachment,
            native_uri_abi::Text::new(Some(simple_name)), (&mut create as *mut F).cast(), on_create::<F>))
    }

    /// Original super.call on this wrapper, with its synchronous virtual subclass hooks.
    /// # Safety
    /// The input and output are the paired Provider image loans. Dispatch may borrow
    /// Uri and Bundle objects only until it returns.
    pub unsafe fn call<F>(&self, call: &native_content_provider_image_abi::Call,
        output: *mut c_void, receive: native_content_provider_image_abi::CallReceiver,
        mut dispatch: F) -> Result<(), CallbackFailure>
    where F: FnMut(&SliceCallbackRequest, *mut c_void, native_content_provider_image_abi::CallReceiver)
        -> Result<(), CallbackFailure> {
        // API: M:android.content.ContentProvider#call(String,String,android.os.Bundle)
        unsafe extern "C" fn run<F>(state: *mut c_void, request: *const SliceCallbackRequest,
            output: *mut c_void, receive: native_content_provider_image_abi::CallReceiver) -> *mut c_void
        where F: FnMut(&SliceCallbackRequest, *mut c_void, native_content_provider_image_abi::CallReceiver)
            -> Result<(), CallbackFailure> {
            let result = catch_unwind(AssertUnwindSafe(|| (*state.cast::<F>())(&*request, output, receive)))
                .unwrap_or_else(|_| Err(CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Other, "NativeBoundary: SliceProvider subclass callback panic"))));
            result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
        }
        complete(native_slice_provider_sdk_call(&self.0, call, (&mut dispatch as *mut F).cast(),
            run::<F>, output, receive))
    }
}
fn complete(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}
extern "C" {
    fn native_slice_provider_sdk_new(permissions: *const PermissionsReference,
        output: *mut SliceProviderReference) -> *mut c_void;
    fn native_slice_provider_sdk_attach_info(reference: *const SliceProviderReference,
        attachment: *const Attachment, simple: native_uri_abi::Text, create_context: *mut c_void,
        create: unsafe extern "C" fn(*mut c_void, *mut bool) -> *mut c_void) -> *mut c_void;
    fn native_slice_provider_sdk_call(reference: *const SliceProviderReference,
        call: *const native_content_provider_image_abi::Call, state: *mut c_void,
        dispatch: abi::SliceCallback, output: *mut c_void,
        receive: native_content_provider_image_abi::CallReceiver) -> *mut c_void;
}
