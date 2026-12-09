// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original immutable android.net.IpPrefix: numeric parse, mask, and Parcelable body.
use binder::binder_impl::BorrowedParcel;
use binder::StatusCode;
use crate::native_connectivity_network_utils::legacy_parse_ip_and_mask;
use crate::native_net_utils::mask_raw_address;
use std::ffi::c_void;
use std::sync::Arc;
mod parcel_value;

/// Original immutable IpPrefix, retaining its masked byte-array value and prefix.
pub struct IpPrefix {
    address: Vec<u8>,
    prefix_length: i32,
}

type Emit = unsafe extern "C" fn(*mut c_void, *const u8, usize);
fn report(kind: *mut i32, context: *mut c_void, emit: Emit, category: i32, message: &str) {
    unsafe {
        kind.write(category);
        emit(context, message.as_ptr(), message.len());
    }
}

/// # Safety
/// `input` is a live UTF-8 String view, and the error outputs remain valid for this call.
/// A nonnull return owns one strong IpPrefix reference; 1=IllegalArgument, 2=RuntimeException.
#[no_mangle]
pub unsafe extern "C" fn native_connectivity_ip_prefix_new_string(
    input: *const u8,
    length: usize,
    kind: *mut i32,
    context: *mut c_void,
    emit: Emit,
) -> *const c_void {
    let text = match std::str::from_utf8(std::slice::from_raw_parts(input, length)) {
        Ok(text) => text,
        Err(_) => {
            report(kind, context, emit, 1, "Invalid IP address and mask");
            return std::ptr::null();
        }
    };
    let parsed = match legacy_parse_ip_and_mask(text) {
        Ok(parsed) => parsed,
        Err(error) => {
            report(kind, context, emit, 1, &error.to_string());
            return std::ptr::null();
        }
    };
    let mut address = parsed.bytes().to_vec();
    if let Err(error) = mask_raw_address(&mut address, parsed.prefix_length) {
        report(kind, context, emit, 2, &error.to_string());
        return std::ptr::null();
    }
    Arc::into_raw(Arc::new(IpPrefix {
        address,
        prefix_length: parsed.prefix_length,
    }))
    .cast()
}

/// # Safety
/// The input is a live byte array; error outputs are valid; returned pointer owns one reference.
#[no_mangle]
pub unsafe extern "C" fn native_connectivity_ip_prefix_new_bytes(
    bytes: *const u8,
    length: usize,
    prefix_length: i32,
    kind: *mut i32,
    context: *mut c_void,
    emit: Emit,
) -> *const c_void {
    if length != 4 && length != 16 {
        report(
            kind,
            context,
            emit,
            1,
            &format!("IpPrefix has {length} bytes which is neither 4 nor 16"),
        );
        return std::ptr::null();
    }
    let mut address = std::slice::from_raw_parts(bytes, length).to_vec();
    if let Err(error) = mask_raw_address(&mut address, prefix_length) {
        report(kind, context, emit, 2, &error.to_string());
        return std::ptr::null();
    }
    Arc::into_raw(Arc::new(IpPrefix {
        address,
        prefix_length,
    }))
    .cast()
}

/// # Safety
/// `value` is a live IpPrefix reference from this owner.
#[no_mangle]
pub unsafe extern "C" fn native_connectivity_ip_prefix_retain(value: *const c_void) {
    Arc::increment_strong_count(value.cast::<IpPrefix>());
}

/// # Safety
/// `value` owns one IpPrefix reference from this owner.
#[no_mangle]
pub unsafe extern "C" fn native_connectivity_ip_prefix_release(value: *const c_void) {
    Arc::decrement_strong_count(value.cast::<IpPrefix>());
}

/// # Safety
/// `value` is live; output accepts the original 4/16-byte masked address and signed prefix.
#[no_mangle]
pub unsafe extern "C" fn native_connectivity_ip_prefix_fields(
    value: *const c_void,
    bytes: *mut u8,
    length: *mut i32,
    prefix_length: *mut i32,
) {
    let value = &*value.cast::<IpPrefix>();
    std::ptr::copy_nonoverlapping(value.address.as_ptr(), bytes, value.address.len());
    length.write(value.address.len() as i32);
    prefix_length.write(value.prefix_length);
}

/// # Safety
/// `value` is live and `parcel` is an exclusively writable borrowed AParcel. This writes
/// IpPrefix.writeToParcel's body only; the caller writes any enclosing Parcelable marker.
#[no_mangle]
pub unsafe extern "C" fn native_connectivity_ip_prefix_write(
    value: *const c_void,
    parcel: *mut c_void,
) -> i32 {
    let Some(mut parcel) = BorrowedParcel::from_raw(parcel.cast()) else {
        return StatusCode::UNEXPECTED_NULL as i32;
    };
    let value = &*value.cast::<IpPrefix>();
    let result = parcel
        .write(&value.address)
        .and_then(|()| parcel.write(&value.prefix_length));
    result.map_or_else(|error| error as i32, |()| StatusCode::OK as i32)
}
