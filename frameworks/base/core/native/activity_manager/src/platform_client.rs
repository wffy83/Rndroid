// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original hidden IActivityManager calls by other Framework/platform components.
//! Separate internal crate prevents APP SDK clients from pulling Parcel/AMS owners.

#[cfg(not(native_framework_libcore))]
extern crate self as native_activity_manager_platform_client;
#[cfg(not(native_framework_libcore))]
extern crate native_activity_manager_framework_client;
#[cfg(not(native_framework_libcore))]
extern crate native_parcel_owner;

#[cfg(native_framework_libcore)]
use crate::native_framework_binder_client;
#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_activity_manager_framework_client::{get_service, local_abi};
use native_binder_death::proxy;
use native_binder_failure_sdk::status_to_callback_failure;
use native_handler_runtime::CallbackFailure;

/// Original ActivityManager.getService().setRenderThread on the same Singleton Binder.
/// No identity clearing or new service/caller readiness is introduced here.
pub fn set_render_thread(tid: i32) -> Result<(), CallbackFailure> {
    let service = get_service().map_err(status_to_callback_failure)?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if let Some(local) = native_framework_binder_client::LocalInterface::query(&service,
        local_abi::DESCRIPTOR) {
        return unsafe { (local.table::<local_abi::ActivityManagerLocal>().set_render_thread)(
            local.context(), tid) };
    }
    let descriptor: Vec<u16> = local_abi::DESCRIPTOR.to_utf16_vec();
    let reply = proxy::transact_with_descriptor_typed(&service, &descriptor,
        local_abi::SET_RENDER_THREAD, 0, true,
        |mut data| proxy::write_int(&mut data, tid))
        .map_err(status_to_callback_failure)?.parcel.expect("original sync RenderThread reply");
    crate::native_parcel_owner::read_original_sync_exception(reply.borrowed_ref())
        .map_err(status_to_callback_failure)
}

/// Original IActivityManager.setHasTopUi carried over the already-cached AMS Binder.
pub fn set_has_top_ui(enabled: bool) -> Result<(), CallbackFailure> {
    let service = get_service().map_err(status_to_callback_failure)?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if let Some(local) = native_framework_binder_client::LocalInterface::query(&service,
        local_abi::DESCRIPTOR) {
        return unsafe { (local.table::<local_abi::ActivityManagerLocal>().set_has_top_ui)(
            local.context(), enabled) };
    }
    let descriptor = local_abi::DESCRIPTOR.to_utf16_vec();
    let reply = proxy::transact_with_descriptor_typed(&service, &descriptor,
        local_abi::SET_HAS_TOP_UI, 0, true, |mut data| {
            proxy::write_int(&mut data, i32::from(enabled))
        }).map_err(status_to_callback_failure)?.parcel.expect("original sync setHasTopUi reply");
    crate::native_parcel_owner::read_original_sync_exception(reply.borrowed_ref()).map_err(status_to_callback_failure)
}
