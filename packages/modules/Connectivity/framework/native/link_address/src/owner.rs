// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! android.net.LinkAddress's original numeric constructor and Parcelable value owner.
use binder::binder_impl::BorrowedParcel;
use binder::StatusCode;
use crate::native_connectivity_network_utils::legacy_parse_ip_and_mask;
use std::ffi::c_void;
use std::sync::Arc;
mod parcel_value;

/// Original immutable LinkAddress; its address remains the actual Core InetAddress object.
pub struct LinkAddress {
    address: Arc<crate::InetAddress>,
    prefix: i32,
    flags: i32,
    scope: i32,
    deprecation: i64,
    expiration: i64,
}
type Emit = unsafe extern "C" fn(*mut c_void, *const u8, usize);

/// # Safety
/// Input is a live UTF-8 String view and error outputs are valid for this call. A nonnull
/// return owns one reference. failure is a nonnull owned-completion output, set
/// null before evaluation; an error transfers exactly one original CF handle.
/// This is LinkAddress(String, flags, scope), not a DNS lookup.
#[no_mangle]
pub unsafe extern "C" fn native_connectivity_link_address_new_string(
    input: *const u8,
    length: usize,
    flags: i32,
    scope: i32,
    error: *mut c_void,
    emit: Emit,
    failure: *mut *mut c_void,
) -> *const c_void {
    *failure=std::ptr::null_mut();
    let text = match std::str::from_utf8(std::slice::from_raw_parts(input, length)) {
        Ok(value) => value,
        Err(_) => {
            let message = "Invalid IP address and mask";
            emit(error, message.as_ptr(), message.len());
            return std::ptr::null();
        }
    };
    let parsed = match legacy_parse_ip_and_mask(text) {
        Ok(value) => value,
        Err(failure) => {
            let message = failure.to_string();
            emit(error, message.as_ptr(), message.len());
            return std::ptr::null();
        }
    };
    let address = parsed.bytes();
    let prefix = parsed.prefix_length;
    let multicast = if address.len() == 4 {
        (224..=239).contains(&address[0])
    } else {
        address[0] == 0xff
    };
    if multicast || prefix < 0 || prefix > if address.len() == 4 { 32 } else { 128 } {
        let message = format!("Bad LinkAddress params {text}");
        emit(error, message.as_ptr(), message.len());
        return std::ptr::null();
    }
    let address = if address.len() == 16 {
        crate::InetAddress::ipv6_by_address(Some(address),parsed.scope_id)
    } else {
        crate::InetAddress::get_by_address(Some(address))
    };
    let address=match address {
        Ok(address)=>address,
        Err(crate::AddressFailure::UnknownHost(original))=>{
            *failure=original.into_callback_failure().into_owned_handle();return std::ptr::null();
        },
        Err(crate::AddressFailure::Original(original))=>{
            *failure=original.into_owned_handle();return std::ptr::null();
        },
    };
    Arc::into_raw(Arc::new(LinkAddress {
        address,
        prefix,
        flags,
        scope,
        deprecation: -1,
        expiration: -1,
    }))
    .cast()
}

/// # Safety
/// `value` is a live retained LinkAddress from this owner.
#[no_mangle]
pub unsafe extern "C" fn native_connectivity_link_address_retain(value: *const c_void) {
    Arc::increment_strong_count(value.cast::<LinkAddress>());
}

/// # Safety
/// `value` owns one retained LinkAddress reference from this owner.
#[no_mangle]
pub unsafe extern "C" fn native_connectivity_link_address_release(value: *const c_void) {
    Arc::decrement_strong_count(value.cast::<LinkAddress>());
}

/// # Safety
/// `value` is live and `parcel` is an exclusively writable borrowed AParcel. Writes the
/// original LinkAddress.writeToParcel body; the enclosing Parcelable marker belongs to caller.
#[no_mangle]
pub unsafe extern "C" fn native_connectivity_link_address_write(
    value: *const c_void,
    parcel: *mut c_void,
) -> i32 {
    let Some(mut parcel) = BorrowedParcel::from_raw(parcel.cast()) else {
        return StatusCode::UNEXPECTED_NULL as i32;
    };
    let value = &*value.cast::<LinkAddress>();
    let result = parcel
        .write(value.address.address())
        .and_then(|()| parcel.write(&value.prefix))
        .and_then(|()| parcel.write(&value.flags))
        .and_then(|()| parcel.write(&value.scope))
        .and_then(|()| parcel.write(&value.deprecation))
        .and_then(|()| parcel.write(&value.expiration));
    result.map_or_else(|failure| failure as i32, |()| StatusCode::OK as i32)
}
