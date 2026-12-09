// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless SDK for the existing BinderInternal delegate and libbinder counters.

use native_application_abi::SourceBinding;
pub use native_binder_constructor_abi::ProxyLimitListener;
use native_handler_runtime::{CallbackFailure, Handler};
use std::{ffi::c_void, ptr};

extern "C" {
    fn native_binder_internal_sdk_set_proxy_count_enabled(enabled: bool) -> *mut c_void;
    fn native_binder_internal_sdk_set_proxy_count_watermarks(high: i32, low: i32) -> *mut c_void;
    fn native_binder_internal_sdk_set_proxy_count_callback(listener: *const ProxyLimitListener,
        source: *const SourceBinding, handler: *const c_void) -> *mut c_void;
}

fn result(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() { Ok(()) }
    else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}

/// Original BinderInternal.nSetBinderProxyCountEnabled.
pub fn set_proxy_count_enabled(enabled: bool) -> Result<(), CallbackFailure> {
    result(unsafe { native_binder_internal_sdk_set_proxy_count_enabled(enabled) })
}

/// Original BinderInternal.nSetBinderProxyCountWatermarks.
pub fn set_proxy_count_watermarks(high: i32, low: i32) -> Result<(), CallbackFailure> {
    result(unsafe { native_binder_internal_sdk_set_proxy_count_watermarks(high, low) })
}

/// Original BinderInternal.setBinderProxyCountCallback on the supplied Handler.
/// # Safety
/// The listener is thread-safe and `source` is the original Application/code
/// binding that covers this listener's retain, invocation and release functions.
pub unsafe fn set_proxy_count_callback(listener: Option<(&ProxyLimitListener, &SourceBinding)>,
    handler: &Handler) -> Result<(), CallbackFailure> {
    let (listener, source) = listener.map_or((ptr::null(), ptr::null()), |(listener, source)|
        (listener as *const _, source as *const _));
    result(native_binder_internal_sdk_set_proxy_count_callback(listener, source,
        handler.clone().into_owned_native_handle()))
}
