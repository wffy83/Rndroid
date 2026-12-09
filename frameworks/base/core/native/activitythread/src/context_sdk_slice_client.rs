// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless client for the actual Context-cached platform SliceManager.
use super::SliceManager;
use native_bundle_object_client::{Parcelable, ParcelableList, ParcelableReference};
use native_handler_runtime::CallbackFailure;
use native_uri_client::Uri;
use native_uri_abi::UriReference;
use std::{ffi::c_void, mem::MaybeUninit};

impl SliceManager {
    /// Original pinSlice, preserving this instance's original pin token.
    pub fn pin_slice(&self, uri: &Uri, specs: &ParcelableList) -> Result<(), CallbackFailure> {
        checked(unsafe { native_slice_manager_sdk_pin(self.0.as_ptr(), uri.as_reference(), specs.as_raw()) })
    }

    /// Original unpinSlice with the same token.
    pub fn unpin_slice(&self, uri: &Uri) -> Result<(), CallbackFailure> {
        checked(unsafe { native_slice_manager_sdk_unpin(self.0.as_ptr(), uri.as_reference()) })
    }

    /// Original negotiated specs for a pinned Slice.
    pub fn pinned_specs(&self, uri: &Uri) -> Result<ParcelableList, CallbackFailure> {
        let mut output = MaybeUninit::<ParcelableList>::uninit();
        // API: M:android.app.slice.SliceManager#getPinnedSpecs(android.net.Uri)
        unsafe extern "C" fn receive(output: *mut c_void, list: *const c_void) {
            output.cast::<ParcelableList>().write(ParcelableList::from_borrowed(list));
        }
        checked(unsafe { native_slice_manager_sdk_pinned_specs(self.0.as_ptr(), uri.as_reference(),
            output.as_mut_ptr().cast(), receive) })?;
        Ok(unsafe { output.assume_init() })
    }

    /// Original provider's pinned Uri list for this Context and Binder user.
    pub fn pinned_slices(&self) -> Result<Vec<Option<Uri>>, CallbackFailure> {
        // API: M:android.app.slice.SliceManager#getPinnedSlices()
        unsafe extern "C" fn receive(output: *mut c_void, values: *const *const UriReference, len: usize) {
            let values = std::slice::from_raw_parts(values, len);
            output.cast::<Vec<Option<Uri>>>().write(values.iter()
                .map(|uri| uri.as_ref().map(Uri::from_reference)).collect());
        }
        let mut output = MaybeUninit::<Vec<Option<Uri>>>::uninit();
        checked(unsafe { native_slice_manager_sdk_pinned_slices(self.0.as_ptr(), output.as_mut_ptr().cast(), receive) })?;
        Ok(unsafe { output.assume_init() })
    }

    /// Original bindSlice on the selected URI with supported platform specs.
    pub fn bind_slice(&self, uri: &Uri, specs: &ParcelableList)
        -> Result<Option<Parcelable>, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        checked(unsafe { native_slice_manager_sdk_bind(self.0.as_ptr(), uri.as_reference(), specs.as_raw(),
            output.as_mut_ptr()) })?;
        let output = unsafe { output.assume_init() };
        Ok((!output.object.is_null()).then(|| unsafe { Parcelable::from_owned(output) }))
    }

    /// Original checkSlicePermission for a supplied caller identity.
    pub fn check_slice_permission(&self, uri: &Uri, pid: i32, uid: i32) -> Result<i32, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        checked(unsafe { native_slice_manager_sdk_check_permission(self.0.as_ptr(), uri.as_reference(),
            pid, uid, output.as_mut_ptr()) })?;
        Ok(unsafe { output.assume_init() })
    }
}

fn checked(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}

extern "C" {
    fn native_slice_manager_sdk_pin(value: *const c_void, uri: *const UriReference,
        specs: *const c_void) -> *mut c_void;
    fn native_slice_manager_sdk_unpin(value: *const c_void, uri: *const UriReference) -> *mut c_void;
    fn native_slice_manager_sdk_pinned_specs(value: *const c_void, uri: *const UriReference,
        output: *mut c_void, receive: unsafe extern "C" fn(*mut c_void, *const c_void)) -> *mut c_void;
    fn native_slice_manager_sdk_pinned_slices(value: *const c_void, output: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const *const UriReference, usize)) -> *mut c_void;
    fn native_slice_manager_sdk_bind(value: *const c_void, uri: *const UriReference,
        specs: *const c_void, output: *mut ParcelableReference) -> *mut c_void;
    fn native_slice_manager_sdk_check_permission(value: *const c_void, uri: *const UriReference,
        pid: i32, uid: i32, output: *mut i32) -> *mut c_void;
}
