// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Opaque references to framework-connectivity's shared Network value owner.
//! No availability, routing, registration or per-UID blocked-state is inferred by this client.
#![allow(missing_docs)]

use binder::{binder_impl::BorrowedParcel, unstable_api::AsNative, StatusCode};
use native_bundle_object_abi::ParcelableReference;
use native_bundle_object_client::Parcelable;
use std::{ffi::c_void, ptr::NonNull};

extern "C" {
    fn native_network_from_network_handle(value:i64,out:*mut *const c_void)->*mut c_void;
    fn native_network_new(net_id: i32, private_dns_bypass: bool) -> *const c_void;
    fn native_network_retain(network: *const c_void);
    fn native_network_release(network: *const c_void);
    fn native_network_copy(network: *const c_void) -> *const c_void;
    fn native_network_net_id(network: *const c_void) -> i32;
    fn native_network_private_dns_bypass(network: *const c_void) -> bool;
    fn native_network_equals(left: *const c_void, right: *const c_void) -> bool;
    fn native_network_hash_code(network: *const c_void) -> i32;
    fn native_network_read(parcel: *mut c_void, output: *mut *const c_void) -> i32;
    fn native_network_write(network: *const c_void, parcel: *mut c_void) -> i32;
    fn native_network_parcelable_reference(network: *const c_void) -> ParcelableReference;
    fn native_network_from_parcelable(value: *const ParcelableReference) -> *const c_void;
}

pub struct Network(NonNull<c_void>);
// The allocating owner holds an immutable Network behind an atomically retained reference.
unsafe impl Send for Network {}
unsafe impl Sync for Network {}
impl Clone for Network {
    fn clone(&self) -> Self {
        unsafe {
            native_network_retain(self.0.as_ptr());
        }
        Self(self.0)
    }
}
impl Drop for Network {
    fn drop(&mut self) {
        unsafe {
            native_network_release(self.0.as_ptr());
        }
    }
}
impl PartialEq for Network {
    fn eq(&self, other: &Self) -> bool {
        unsafe { native_network_equals(self.0.as_ptr(), other.0.as_ptr()) }
    }
}
impl Eq for Network {}
impl Network {
    /// Original Network.fromNetworkHandle with the same owner validation and transient flag.
    pub fn from_network_handle(value:i64)->Result<Self,native_handler_runtime::CallbackFailure>{
        let mut output=std::mem::MaybeUninit::uninit();
        let failure=unsafe{native_network_from_network_handle(value,output.as_mut_ptr())};
        if failure.is_null(){Ok(Self::owned(unsafe{output.assume_init()}))}
        else{Err(unsafe{native_handler_runtime::CallbackFailure::from_owned_handle(failure)})}
    }
    fn owned(reference: *const c_void) -> Self {
        Self(NonNull::new(reference.cast_mut()).expect("Network owner returns an owned value"))
    }
    pub fn new(net_id: i32, private_dns_bypass: bool) -> Self {
        Self::owned(unsafe { native_network_new(net_id, private_dns_bypass) })
    }
    /// Original Network(Network) allocates a distinct value and preserves transient flags.
    pub fn copy(&self) -> Self {
        Self::owned(unsafe { native_network_copy(self.0.as_ptr()) })
    }
    pub fn net_id(&self) -> i32 {
        unsafe { native_network_net_id(self.0.as_ptr()) }
    }
    pub fn private_dns_bypass(&self) -> bool {
        unsafe { native_network_private_dns_bypass(self.0.as_ptr()) }
    }
    pub fn hash_code(&self) -> i32 {
        unsafe { native_network_hash_code(self.0.as_ptr()) }
    }
    /// Borrow only; the owner object is distinct from this client's Rust wrapper address.
    pub fn as_owner_reference(&self) -> *const c_void {
        self.0.as_ptr()
    }
    /// A retained Parcelable lease to this exact Network, suitable for Bundle's shallow map.
    pub fn as_parcelable(&self) -> Parcelable {
        unsafe { Parcelable::from_owned(native_network_parcelable_reference(self.0.as_ptr())) }
    }
    /// Owner-validated cast after Bundle's untyped getter; None means the CM consumer must
    /// throw at its ClassCastException point, not reinterpret this opaque pointer.
    pub fn from_parcelable(value: &Parcelable) -> Option<Self> {
        let borrowed = value.as_borrowed();
        NonNull::new(unsafe { native_network_from_parcelable(&borrowed) }.cast_mut()).map(Self)
    }
    /// # Safety
    /// A nonnull reference must be a live borrowed handle from this Network owner. Null
    /// represents the original nullable JobParameters.network, not an unavailable network.
    pub unsafe fn retain_from_borrowed(reference: *const c_void) -> Option<Self> {
        let reference = NonNull::new(reference.cast_mut())?;
        native_network_retain(reference.as_ptr());
        Some(Self(reference))
    }
    pub fn read_from_parcel(parcel: &BorrowedParcel<'_>) -> Result<Self, StatusCode> {
        let mut network = std::ptr::null();
        binder::binder_impl::status_result(unsafe {
            native_network_read(parcel.as_native().cast_mut().cast(), &mut network)
        })?;
        Ok(Self::owned(network))
    }
    pub fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        binder::binder_impl::status_result(unsafe {
            native_network_write(self.0.as_ptr(), parcel.as_native_mut().cast())
        })
    }
}
