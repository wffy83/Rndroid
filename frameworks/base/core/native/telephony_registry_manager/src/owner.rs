// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/telephony/TelephonyRegistryManager.java
// Copyright (C) 2019 The Android Open Source Project

//! TelephonyRegistryManager's original sRegistry and listen/register/unregister flow.
//! ContextImpl retains each Manager instance; only this original static field is shared here.
#![allow(missing_docs)]
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_client;
#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[cfg(native_framework_libcore)]
use crate::native_framework_service_manager;
#[cfg(not(native_framework_libcore))]
use native_framework_service_manager_client as native_framework_service_manager;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
mod abi;
mod subscriptions;
mod carrier;
pub use abi::{DESCRIPTOR, ListenRequest, LocalRegistry, SubscriptionChange};
pub use carrier::{
    CarrierCallback, CarrierEventView, create_carrier_callback,
    notify_carrier_privileges, notify_carrier_service,
};
pub(crate) use carrier::{add_carrier, remove_carrier};
pub(crate) use subscriptions::SubscriptionRegistrations;
pub use subscriptions::notify_subscriptions_changed;
use abi::StatusRef;
use binder::{SpIBinder, Status};
use binder::unstable_api::{new_spibinder, AsNative};
use native_framework_binder_client::LocalInterface;
use crate::native_telephony_callback::{DisplayInfo, PhoneStateListener, TelephonyCallback};
use native_handler_runtime::Handler;
use std::{ffi::c_void, sync::{Arc, Mutex}};

enum Service { Local(LocalInterface), Remote(SpIBinder) }
static REGISTRY: Mutex<Option<Arc<Service>>> = Mutex::new(None);
fn selected() -> Option<Arc<Service>> { REGISTRY.lock().unwrap_or_else(|error| error.into_inner()).clone() }

pub(crate) fn initialize() -> binder::Result<()> {
    if selected().is_some() { return Ok(()); }
    // Original unsynchronized constructor: no lock across getService and no new death reset.
    // If concurrent constructors race, the original last assignment wins, including null.
    let binder = native_framework_service_manager::get_service("telephony.registry")
        .map_err(|error| Status::from_ndk_fields(error.exception_code, error.transaction_error,
            error.service_specific_error, Some(&error.message), None))?;
    let service = binder.map(|binder| Arc::new(match LocalInterface::query(&binder, DESCRIPTOR) {
            Some(local) => Service::Local(local),
            None => Service::Remote(binder),
        }));
    let previous = std::mem::replace(&mut *REGISTRY.lock().unwrap_or_else(|error| error.into_inner()), service);
    drop(previous);
    Ok(())
}
unsafe extern "C" fn receive(output: *mut c_void, status: StatusRef) {
    *output.cast::<Option<binder::Result<()>>>() = Some(status.copy_result());
}
impl Service {
    unsafe fn display_info(&self, phone: i32, sub_id: i32, info: &DisplayInfo)
        -> binder::Result<()> {
        match self {
            Self::Local(local) => {
                let mut result = None;
                (local.table::<LocalRegistry>().display_info)(local.context(), phone, sub_id,
                    info, receive, (&mut result as *mut Option<binder::Result<()>>).cast());
                result.expect("synchronous local TelephonyRegistry DisplayInfo notification")
            },
            Self::Remote(service) => {
                let descriptor: Vec<u16> = DESCRIPTOR.to_utf16_vec();
                let reply = native_binder_death::proxy::transact_with_descriptor(service,
                    &descriptor, 28, 0, true, |mut data| {
                        data.write(&phone)?; data.write(&sub_id)?; data.write(&1i32)?;
                        data.write(&info.network_type)?; data.write(&info.override_network_type)?;
                        data.write(&info.is_roaming)
                    })?.parcel.expect("synchronous notifyDisplayInfoChanged reply");
                native_binder_death::proxy::read_exception(reply.borrowed_ref())
            },
        }
    }
    unsafe fn listen(&self, request: &ListenRequest) -> binder::Result<()> {
        match self {
            Self::Local(local) => {
                let mut result = None;
                (local.table::<LocalRegistry>().listen)(local.context(), request, receive,
                    (&mut result as *mut Option<binder::Result<()>>).cast());
                result.expect("synchronous TelephonyRegistry local call")
            },
            Self::Remote(service) => {
                let package = std::str::from_utf8_unchecked(std::slice::from_raw_parts(request.package, request.package_len));
                let tag = (!request.tag.is_null()).then(|| std::str::from_utf8_unchecked(
                    std::slice::from_raw_parts(request.tag, request.tag_len)));
                extern "C" { fn AIBinder_incStrong(pointer: *mut binder::unstable_api::AIBinder); }
                if !request.callback.is_null() { AIBinder_incStrong(request.callback.cast()); }
                let callback: Option<SpIBinder> = new_spibinder(request.callback.cast());
                let events = std::slice::from_raw_parts(request.events, request.events_len);
                // Original unversioned proxy ignores transact=false, then readException.
                let descriptor: Vec<u16> = DESCRIPTOR.to_utf16_vec();
                let reply = native_binder_death::proxy::transact_with_descriptor(service, &descriptor, 4, 0, true, |mut data| {
                    data.write(&request.renounce_fine)?; data.write(&request.renounce_coarse)?;
                    data.write(&request.sub_id)?; data.write(package)?; data.write(&tag)?;
                    data.write(&callback)?; data.write(events)?; data.write(&request.notify_now)
                })?;
                native_binder_death::proxy::read_exception(&reply.parcel.expect("synchronous Registry reply").borrowed())
            },
        }
    }
}
/// Original TelephonyRegistryManager.notifyDisplayInfoChanged through its static sRegistry.
#[allow(dead_code)] // Original manager path retained for its future platform caller.
pub(crate) fn notify_display_info_changed(phone: i32, sub_id: i32, info: DisplayInfo)
    -> binder::Result<()> {
    let service = selected().ok_or_else(null_registry)?;
    unsafe { service.display_info(phone, sub_id, &info) }.map_err(rethrow)
}

fn rethrow(error: Status) -> Status {
    if native_binder_death::is_remote_aidl_exception_status(&error) {
        native_binder_death::remote_exception::rethrow_from_system_server(error)
    } else {
        error
    }
}
fn null_registry() -> Status {
    use native_throwable_print_abi::{leaf, LocalExceptionReadout};
    static READOUT: LocalExceptionReadout = LocalExceptionReadout { print_no_args: None,
        describe: Some(leaf::native_throwable_leaf_describe_utf8), print_stack: Some(leaf::native_throwable_leaf_print),
        leaf_view: Some(leaf::native_throwable_leaf_view), root_view: None, get_cause: None,
        java_error: false, thread_death: false, runtime_exception: true, unknown_host: false, dead_system: false,
    };
    static INCOMPLETE: LocalExceptionReadout = LocalExceptionReadout { describe: None, ..READOUT };
    extern "C" { fn native_stack_trace_capture() -> *mut c_void; }
    let trace = unsafe { native_stack_trace_capture() };
    let description = native_throwable_text_abi::Description::utf8("java.lang.NullPointerException", None);
    let readout = if description.code() == 0 { &READOUT } else { &INCOMPLETE };
    let original = unsafe { binder::LocalException::from_owned(
        leaf::native_throwable_leaf_create(description, trace), (readout as *const LocalExceptionReadout).cast(),
        leaf::native_throwable_leaf_retain, leaf::native_throwable_leaf_release) };
    Status::new_exception_str(binder::ExceptionCode::NULL_POINTER, None::<&str>).with_local_exception(original)
}
pub(crate) fn register(callback: &TelephonyCallback, handler: Handler, sub_id: i32, package: &str,
    tag: Option<&str>, notify_now: bool) -> binder::Result<()> {
    callback.init_on_handler(handler, false);
    listen(callback, callback.events(), sub_id, (false, false), package, tag, notify_now)
}

pub(crate) fn register_with_handler_post(callback: &TelephonyCallback, handler: Handler, sub_id: i32,
    package: &str, tag: Option<&str>, notify_now: bool) -> binder::Result<()> {
    callback.init_on_handler(handler, true);
    listen(callback, callback.events(), sub_id, (false, false), package, tag, notify_now)
}

pub(crate) fn unregister(callback: &TelephonyCallback, sub_id: i32, package: &str,
    tag: Option<&str>, notify_now: bool) -> binder::Result<()> {
    listen(callback, &[], sub_id, (false, false), package, tag, notify_now)
}

/// Legacy LISTEN_CALL_STATE uses its existing Stub and original subscription compatibility.
pub(crate) fn listen_call_state(listener: &PhoneStateListener, sub_id: i32, renounce_fine: bool,
    renounce_coarse: bool, package: &str, tag: Option<&str>, notify_now: bool) -> binder::Result<()> {
    let sub_id = listener.resolve_subscription(sub_id, true);
    let callback = listener.callback();
    listen(callback, callback.events(), sub_id, (renounce_fine, renounce_coarse), package, tag, notify_now)
}

fn listen(callback: &TelephonyCallback, events: &[i32], sub_id: i32, renounce: (bool, bool),
    package: &str, tag: Option<&str>, notify_now: bool) -> binder::Result<()> {
    // Original sRegistry is selected before reading the listener's current Stub.
    let service = selected();
    let binder = callback.binder();
    let request = ListenRequest {
        renounce_fine: renounce.0, renounce_coarse: renounce.1, sub_id,
        package: package.as_ptr(), package_len: package.len(),
        tag: tag.map_or(std::ptr::null(), str::as_ptr), tag_len: tag.map_or(0, str::len),
        callback: binder.as_ref().map_or(std::ptr::null_mut(),
            |binder| binder.as_native().cast_mut().cast()),
        events: events.as_ptr(), events_len: events.len(), notify_now,
    };
    let service = service.ok_or_else(null_registry)?;
    unsafe { service.listen(&request) }.map_err(rethrow)
}
