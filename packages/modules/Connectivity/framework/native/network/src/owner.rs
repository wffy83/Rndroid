// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! android.net.Network's value/Parcelable path used by JobParameters.
//! ConnectivityService still owns live network availability and UID access. Constructing or
//! unparcelling a Network neither checks availability nor implies registration with that owner.
#![allow(missing_docs)]

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::{binder_impl::BorrowedParcel, StatusCode};
use native_bundle_object_abi::{ParcelResult, ParcelableOps, ParcelableReference, Text};
use std::{ffi::c_void, sync::Arc};

struct Network {
    net_id: i32,
    private_dns_bypass: bool,
}

/// Original Network.fromNetworkHandle validation and constructor, not an availability query.
/// # Safety
/// Output is writable uninitialized same-owner Network handle storage. Only success
/// initializes it; failure transfers one original Runtime CF without a partial object.
// API: M:android.net.Network#fromNetworkHandle(long)
#[no_mangle]
pub unsafe extern "C" fn native_network_from_network_handle(value:i64,out:*mut *const c_void)->*mut c_void{
    let message=if value==0{
        Some("Network.fromNetworkHandle refusing to instantiate NETID_UNSET Network.")
    }else if value as u64&0xffff_ffff!=0xcafe_d00d{
        Some("Value passed to fromNetworkHandle() is not a network handle.")
    }else{None};
    if let Some(message)=message{
        return native_throwable_sdk::illegal_argument_message(Some(
            &message.to_utf16_vec())).into_owned_handle();
    }
    let resolved=(value as u64>>32)as u32;
    out.write(native_network_new((resolved&0x7fff_ffff)as i32,resolved&0x8000_0000!=0));
    std::ptr::null_mut()
}

const NETWORK_CLASS: &[u8] = b"android.net.Network";

unsafe extern "C" fn clone_parcelable(network: *const c_void) -> *const c_void {
    native_network_retain(network);
    network
}
unsafe extern "C" fn release_parcelable(network: *const c_void) {
    native_network_release(network);
}
unsafe extern "C" fn parcelable_class(_: *const c_void) -> Text {
    Text {
        data: NETWORK_CLASS.as_ptr(),
        length: NETWORK_CLASS.len(),
    }
}
unsafe extern "C" fn write_parcelable(
    network: *const c_void,
    parcel: *mut c_void,
    _flags: i32,
) -> ParcelResult {
    ParcelResult {
        status: native_network_write(network, parcel),
        failure: std::ptr::null_mut(),
    }
}
unsafe extern "C" fn describe_parcelable(_: *const c_void) -> i32 {
    0
}
static PARCELABLE_OPS: ParcelableOps = ParcelableOps {
    clone_reference: clone_parcelable,
    release: release_parcelable,
    class_name: parcelable_class,
    write: write_parcelable,
    describe_contents: describe_parcelable,
};

/// # Safety
/// Borrows a live Network; the result owns one reference to the same object, not a value copy.
#[no_mangle]
pub unsafe extern "C" fn native_network_parcelable_reference(
    network: *const c_void,
) -> ParcelableReference {
    native_network_retain(network);
    ParcelableReference {
        object: network,
        operations: &PARCELABLE_OPS,
    }
}

/// # Safety
/// `value` is a live borrowed ParcelableReference. Only the owner's operation-table identity
/// authorizes treating its opaque object as Network; class-name text is not an authorization.
#[no_mangle]
pub unsafe extern "C" fn native_network_from_parcelable(
    value: *const ParcelableReference,
) -> *const c_void {
    let Some(value) = value.as_ref() else { return std::ptr::null(); };
    if value.object.is_null() || !std::ptr::eq(value.operations, &PARCELABLE_OPS) {
        return std::ptr::null();
    }
    native_network_retain(value.object);
    value.object
}

#[no_mangle]
pub extern "C" fn native_network_new(net_id: i32, private_dns_bypass: bool) -> *const c_void {
    // Network(int, boolean) has no range/availability validation, including zero and negatives.
    Arc::into_raw(Arc::new(Network {
        net_id,
        private_dns_bypass,
    }))
    .cast()
}

/// # Safety
/// network is a live borrowed Network reference from this owner.
#[no_mangle]
pub unsafe extern "C" fn native_network_retain(network: *const c_void) {
    Arc::increment_strong_count(network.cast::<Network>());
}

/// # Safety
/// Consumes one independently retained Network reference from this owner.
#[no_mangle]
pub unsafe extern "C" fn native_network_release(network: *const c_void) {
    Arc::decrement_strong_count(network.cast::<Network>());
}

/// # Safety
/// network is a live borrowed reference. Unlike a Parcel round trip, the copy constructor
/// preserves the transient private-DNS flag.
#[no_mangle]
pub unsafe extern "C" fn native_network_copy(network: *const c_void) -> *const c_void {
    let network = &*network.cast::<Network>();
    native_network_new(network.net_id, network.private_dns_bypass)
}

/// # Safety
/// network is a live borrowed reference.
#[no_mangle]
pub unsafe extern "C" fn native_network_net_id(network: *const c_void) -> i32 {
    (*network.cast::<Network>()).net_id
}

/// # Safety
/// network is a live borrowed reference.
#[no_mangle]
pub unsafe extern "C" fn native_network_private_dns_bypass(network: *const c_void) -> bool {
    (*network.cast::<Network>()).private_dns_bypass
}

/// # Safety
/// Both arguments are live borrowed references. Network.equals deliberately ignores the
/// transient DNS flag; wrappers and underlying Arc allocation addresses do not define equality.
#[no_mangle]
pub unsafe extern "C" fn native_network_equals(left: *const c_void, right: *const c_void) -> bool {
    (*left.cast::<Network>()).net_id == (*right.cast::<Network>()).net_id
}

/// # Safety
/// network is a live borrowed reference.
#[no_mangle]
pub unsafe extern "C" fn native_network_hash_code(network: *const c_void) -> i32 {
    (*network.cast::<Network>()).net_id.wrapping_mul(11)
}

/// # Safety
/// parcel is a live borrowed AParcel, output accepts one owned reference on success. No
/// enclosing typed-object presence marker is consumed here, matching Network.CREATOR.
#[no_mangle]
pub unsafe extern "C" fn native_network_read(
    parcel: *mut c_void,
    output: *mut *const c_void,
) -> i32 {
    let Some(parcel) = BorrowedParcel::from_raw(parcel.cast()) else {
        return StatusCode::UNEXPECTED_NULL as i32;
    };
    // Original Parcel.nativeReadInt is libbinder's value-returning reader. Preserve its
    // short-read/cursor behavior; do not replace it with NDK's checked read status.
    let net_id = native_binder_death::proxy::read_int(&parcel);
    output.write(native_network_new(net_id, false));
    StatusCode::OK as i32
}

/// # Safety
/// network and parcel are live borrowed handles; parcel is exclusively writable.
#[no_mangle]
pub unsafe extern "C" fn native_network_write(network: *const c_void, parcel: *mut c_void) -> i32 {
    let Some(mut parcel) = BorrowedParcel::from_raw(parcel.cast()) else {
        return StatusCode::UNEXPECTED_NULL as i32;
    };
    // mPrivateDnsBypass is transient in the original class and is never sent to receivers.
    match parcel.write(&(*network.cast::<Network>()).net_id) {
        Ok(()) => StatusCode::OK as i32,
        Err(error) => error as i32,
    }
}
