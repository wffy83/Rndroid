// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Retained client of the process-shared android.net.RouteInfo value owner.
use binder::binder_impl::BorrowedParcel;
use binder::unstable_api::AsNative;
use binder::StatusCode;
use native_connectivity_ip_prefix_client::IpPrefix;
use std::ffi::c_void;
use native_handler_runtime::CallbackFailure;
use std::ptr::NonNull;

type Emit = unsafe extern "C" fn(*mut c_void, *const u8, usize);
extern "C" {
    #[allow(clippy::too_many_arguments)] // Matches the owner constructor C ABI.
    fn native_connectivity_route_info_new(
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
    ) -> *const c_void;
    fn native_connectivity_route_info_retain(value: *const c_void);
    fn native_connectivity_route_info_release(value: *const c_void);
    fn native_connectivity_route_info_flags(
        value: *const c_void,
        has_gateway: *mut bool,
        is_host: *mut bool,
    );
    fn native_connectivity_route_info_write(value: *const c_void, parcel: *mut c_void) -> i32;
}

/// Existing RouteInfo constructor message or unchanged original owner completion.
#[derive(Debug)]
pub enum RouteInfoError {
    /// Existing UTF-8 validation/message branch.
    Message(String),
    /// Same original Throwable/native CF transferred by the declaring owner.
    Original(CallbackFailure),
}
impl std::fmt::Display for RouteInfoError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self { Self::Message(message)=>out.write_str(message),
            Self::Original(original)=>std::fmt::Display::fmt(original,out) }
    }
}
impl std::error::Error for RouteInfoError {}
impl RouteInfoError {
    /// Preserves an original owner completion; legacy messages keep their
    /// existing opaque error carrier rather than forging a Throwable category.
    pub fn into_callback_failure(self)->CallbackFailure {
        match self { Self::Original(original)=>original, other=>CallbackFailure::new(other) }
    }
}

/// One retained immutable original RouteInfo object; clone preserves owner identity.
pub struct RouteInfo(NonNull<c_void>);
unsafe impl Send for RouteInfo {}
unsafe impl Sync for RouteInfo {}
impl RouteInfo {
    /// Original RouteInfo(IpPrefix, InetAddress|null, iface, type, mtu). A missing gateway is
    /// converted to same-family ANY by the original constructor.
    pub fn new(
        destination: &IpPrefix,
        gateway: Option<&str>,
        interface: Option<&str>,
        route_type: i32,
        mtu: i32,
    ) -> Result<Self, RouteInfoError> {
        unsafe extern "C" fn emit(context: *mut c_void, bytes: *const u8, length: usize) {
            *context.cast::<String>() =
                std::str::from_utf8_unchecked(std::slice::from_raw_parts(bytes, length)).to_owned();
        }
        let mut error = String::new();
        let mut failure=std::ptr::null_mut();
        let pointer = unsafe {
            native_connectivity_route_info_new(
                destination.as_owner_reference(),
                gateway.map_or(std::ptr::null(), str::as_ptr),
                gateway.map_or(0, str::len),
                interface.map_or(std::ptr::null(), str::as_ptr),
                interface.map_or(0, str::len),
                route_type,
                mtu,
                (&mut error as *mut String).cast(),
                emit,
                &mut failure,
            )
        };
        if !failure.is_null() {
            return Err(RouteInfoError::Original(unsafe { CallbackFailure::from_owned_handle(failure) }));
        }
        NonNull::new(pointer.cast_mut())
            .map(Self)
            .ok_or(RouteInfoError::Message(error))
    }
    /// Original derived hasGateway and isHost values, computed by the owner constructor.
    pub fn flags(&self) -> (bool, bool) {
        let mut has_gateway = false;
        let mut is_host = false;
        unsafe {
            native_connectivity_route_info_flags(self.0.as_ptr(), &mut has_gateway, &mut is_host);
        }
        (has_gateway, is_host)
    }
    /// Borrow only; no local reinterpretation of the owner object is permitted.
    pub fn as_owner_reference(&self) -> *const c_void {
        self.0.as_ptr()
    }
    /// Writes the original RouteInfo Parcelable body to a borrowed AParcel.
    pub fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        binder::binder_impl::status_result(unsafe {
            native_connectivity_route_info_write(self.0.as_ptr(), parcel.as_native_mut().cast())
        })
    }
}
impl Clone for RouteInfo {
    fn clone(&self) -> Self {
        unsafe {
            native_connectivity_route_info_retain(self.0.as_ptr());
        }
        Self(self.0)
    }
}
impl Drop for RouteInfo {
    fn drop(&mut self) {
        unsafe {
            native_connectivity_route_info_release(self.0.as_ptr());
        }
    }
}
