// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original android.net.RouteInfo value, retaining the shared IpPrefix owner object.
#[cfg(target_os = "android")]
use crate::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::BorrowedParcel;
use binder::StatusCode;
use crate::native_connectivity_ip_prefix::IpPrefix;
use crate::InetAddress;
use native_core_oj::native_java_lang_string::value::SharedUtf16;
use native_inet_address_utils_client::parse_numeric_address_no_throw;
use std::ffi::c_void;
use std::sync::Arc;

mod parcel_value;

/// The original immutable RouteInfo and its shared destination/gateway/name fields.
pub struct RouteInfo {
    destination: Arc<IpPrefix>,
    gateway: Arc<InetAddress>,
    interface: Option<SharedUtf16>,
    route_type: i32,
    mtu: i32,
    has_gateway: bool,
    is_host: bool,
}
type Emit = unsafe extern "C" fn(*mut c_void, *const u8, usize);
fn invalid(error: *mut c_void, emit: Emit, message: &str) -> *const c_void {
    unsafe {
        emit(error, message.as_ptr(), message.len());
    }
    std::ptr::null()
}

/// # Safety
/// `destination` is a live borrowed IpPrefix owner reference; `gateway` and `interface` are
/// nullable live UTF-8 views. On success the return owns one RouteInfo reference. The NMS
/// callback supplies a destination and RTN_UNICAST, preserving its original argument order.
/// failure is nonnull and receives null on entry, or one transferred original CF
/// on failure. Success transfers only the returned original RouteInfo reference.
#[no_mangle]
#[allow(clippy::too_many_arguments)] // Narrow C ABI mirrors the original constructor fields.
pub unsafe extern "C" fn native_connectivity_route_info_new(
    destination: *const c_void,
    gateway: *const u8,
    gateway_length: usize,
    interface: *const u8,
    interface_length: usize,
    route_type: i32,
    mtu: i32,
    error: *mut c_void,
    emit: Emit,
    failure: *mut *mut c_void,
) -> *const c_void {
    *failure=std::ptr::null_mut();
    if route_type != 1 && route_type != 7 && route_type != 9 {
        return invalid(error, emit, &format!("Unknown route type {route_type}"));
    }
    let Some(destination) = IpPrefix::retain_from_borrowed_native(destination) else {
        return invalid(error, emit, "Invalid arguments passed in: null,null");
    };
    let gateway = if gateway.is_null() {
        None
    } else {
        let text = match std::str::from_utf8(std::slice::from_raw_parts(gateway, gateway_length)) {
            Ok(value) => value,
            Err(_) => return invalid(error, emit, "Invalid IP address"),
        };
        let units = text.to_utf16_vec();
        let Some(parsed) = parse_numeric_address_no_throw(&units) else {
            return invalid(error, emit, &format!("Invalid IP address {text}"));
        };
        let address=if parsed.address().len()==16 {
            InetAddress::ipv6_by_address(Some(parsed.address()),parsed.scope_id())
        } else { InetAddress::get_by_address(Some(parsed.address())) };
        Some(match address {
            Ok(address)=>address,
            Err(crate::AddressFailure::UnknownHost(original))=>{
                *failure=original.into_callback_failure().into_owned_handle();return std::ptr::null();
            },
            Err(crate::AddressFailure::Original(original))=>{
                *failure=original.into_owned_handle();return std::ptr::null();
            },
        })
    };
    let interface = if interface.is_null() {
        None
    } else {
        match std::str::from_utf8(std::slice::from_raw_parts(interface, interface_length)) {
            Ok(value) => Some(Arc::new(value.to_utf16_vec())),
            Err(_) => return invalid(error, emit, "Invalid interface name"),
        }
    };
    // Reuse the original constructor so every fresh IpPrefix.getAddress
    // and Java short-circuit remains in place; never cache one query for all.
    match RouteInfo::from_fields(Some(destination),gateway,interface,route_type,mtu) {
        Ok(route)=>Arc::into_raw(route).cast(),
        Err(original)=>{*failure=original.into_owned_handle();std::ptr::null()},
    }
}

/// # Safety
/// `value` is a live retained RouteInfo from this owner.
#[no_mangle]
pub unsafe extern "C" fn native_connectivity_route_info_retain(value: *const c_void) {
    Arc::increment_strong_count(value.cast::<RouteInfo>());
}

/// # Safety
/// `value` owns one retained RouteInfo reference from this owner.
#[no_mangle]
pub unsafe extern "C" fn native_connectivity_route_info_release(value: *const c_void) {
    Arc::decrement_strong_count(value.cast::<RouteInfo>());
}

/// # Safety
/// `value` is live and outputs are writable for this call.
#[no_mangle]
pub unsafe extern "C" fn native_connectivity_route_info_flags(
    value: *const c_void,
    has_gateway: *mut bool,
    is_host: *mut bool,
) {
    let value = &*value.cast::<RouteInfo>();
    has_gateway.write(value.has_gateway);
    is_host.write(value.is_host);
}

/// # Safety
/// `value` is live and `parcel` is an exclusively writable borrowed AParcel. Writes the
/// original RouteInfo.writeToParcel body, including Parcel.writeParcelable's class marker.
#[no_mangle]
pub unsafe extern "C" fn native_connectivity_route_info_write(
    value: *const c_void,
    parcel: *mut c_void,
) -> i32 {
    let Some(mut parcel) = BorrowedParcel::from_raw(parcel.cast()) else {
        return StatusCode::UNEXPECTED_NULL as i32;
    };
    let value = &*value.cast::<RouteInfo>();
    let result = parcel
        .write("android.net.IpPrefix")
        .and_then(|()| value.destination.write_to_parcel(&mut parcel))
        .and_then(|()| parcel.write(value.gateway.address()))
        .and_then(|()| parcel_value::write_string_status(&mut parcel,value.interface.as_ref().map(|value| value.as_slice())))
        .and_then(|()| parcel.write(&value.route_type))
        .and_then(|()| parcel.write(&value.mtu));
    result.map_or_else(|failure| failure as i32, |()| StatusCode::OK as i32)
}
