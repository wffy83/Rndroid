// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SystemLightsManager: Context-owned service reference; no global manager or HAL cache.
#![allow(missing_docs)]
pub(crate) mod abi;
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_client;
#[cfg(native_framework_libcore)]
use crate::native_binder_death;
use abi::{Light, Lights, LightView, LightsResult, LocalLights, StatusRef, DESCRIPTOR};
use binder::{declare_binder_interface, Interface, SpIBinder, FromIBinder};
use binder::binder_impl::{Binder, BorrowedParcel, TransactionCode};
use native_application_abi::Reference;
use native_framework_binder_client::LocalInterface;
use native_binder_death::proxy;
use std::{ffi::c_void, sync::Arc};

// One proxy class in this shared owner; no cross-image duplicate AIBinder_Class association.
pub trait LightsInterface: Interface {}
declare_binder_interface! {
    LightsInterface["android.hardware.lights.ILightsManager"] {
        native: BnLightsInterface(unused_transaction), proxy: BpLightsInterface,
    }
}
impl LightsInterface for Binder<BnLightsInterface> {}
impl LightsInterface for BpLightsInterface {}
fn unused_transaction(_: &dyn LightsInterface, _: TransactionCode, _: &BorrowedParcel<'_>,
    _: &mut BorrowedParcel<'_>) -> Result<(), binder::StatusCode> { Err(binder::StatusCode::UNKNOWN_TRANSACTION) }
enum Service { Local(LocalInterface), Remote(binder::Strong<dyn LightsInterface>) }
struct Manager(Service);
unsafe extern "C" fn retain(pointer: *const c_void) { Arc::increment_strong_count(pointer.cast::<Manager>()); }
unsafe extern "C" fn release(pointer: *const c_void) { drop(Arc::from_raw(pointer.cast::<Manager>())); }
type Created = unsafe extern "C" fn(*mut c_void, StatusRef, *const Reference);
/// # Safety
/// service is borrowed live Binder; callbacks synchronously borrow the result.
#[no_mangle]
pub unsafe extern "C" fn native_lights_manager_new(service: *mut c_void, complete: Created, output: *mut c_void) {
    extern "C" { fn AIBinder_incStrong(service: *mut binder::unstable_api::AIBinder); }
    AIBinder_incStrong(service.cast());
    let service: SpIBinder = binder::unstable_api::new_spibinder(service.cast()).expect("non-null lights service");
    let selected = match LocalInterface::query(&service, DESCRIPTOR) {
        Some(local) => Ok(Service::Local(local)),
        None => FromIBinder::try_from(service).map(Service::Remote),
    };
    match selected {
        Ok(service) => {
            let manager = unsafe { Reference::from_raw_parts(Arc::into_raw(Arc::new(Manager(service))).cast(), retain, release) };
            complete(output, StatusRef::OK, &manager);
        },
        Err(error) => complete(output, StatusRef::borrow(&error.into()), std::ptr::null()),
    }
}
impl Manager {
    fn get_lights(&self) -> binder::Result<Lights> {
        (|| match &self.0 {
            Service::Local(local) => {
                unsafe extern "C" fn receive(output: *mut c_void, status: StatusRef, present: bool,
                    values: *const LightView, length: usize) {
                    *output.cast::<Option<binder::Result<Lights>>>() = Some(status.copy_result()
                        .map(|()| abi::copy_lights(present, values, length)));
                }
                let mut result: Option<binder::Result<Lights>> = None;
                unsafe { (local.table::<LocalLights>().get_lights)(local.context(), receive,
                    (&mut result as *mut Option<binder::Result<Lights>>).cast()); }
                result.expect("synchronous local LightsService.getLights")
            },
            Service::Remote(service) => {
                let reply = proxy::transact(&service.as_binder(), 1, 0, true, |_| Ok(()))?;
                let mut parcel = reply.parcel.expect("synchronous Lights reply");
                let parcel = parcel.borrowed();
                proxy::read_exception(&parcel)?;
                let count = proxy::read_int(&parcel);
                Ok((count >= 0).then(|| (0..count).map(|_| {
                    (proxy::read_int(&parcel) != 0).then(|| Light {
                        id: proxy::read_int(&parcel), name: proxy::read_string16(&parcel),
                        ordinal: proxy::read_int(&parcel), kind: proxy::read_int(&parcel),
                        capabilities: proxy::read_int(&parcel),
                    })
                }).collect()))
            },
        })().map_err(|error| if native_binder_death::is_remote_aidl_exception_status(&error) {
            native_binder_death::remote_exception::rethrow_from_system_server(error)
        } else { error })
    }
}
/// # Safety
/// manager is a retained reference from this owner, result spans are borrowed synchronously.
#[no_mangle]
pub unsafe extern "C" fn native_lights_manager_get_lights(manager: *const c_void,
    complete: LightsResult, output: *mut c_void) {
    match (*manager.cast::<Manager>()).get_lights() {
        Ok(lights) => {
            let views: Vec<_> = lights.as_ref().map_or_else(Vec::new,
                |lights| lights.iter().map(|light| Light::view(light.as_ref())).collect());
            complete(output, StatusRef::OK, lights.is_some(), views.as_ptr(), views.len());
        },
        Err(error) => complete(output, StatusRef::borrow(&error), false, std::ptr::null(), 0),
    }
}
