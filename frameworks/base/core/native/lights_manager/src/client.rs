// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless access to Context's original SystemLightsManager and the same ILightsManager.
#![allow(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_lights_manager_client;

#[cfg(not(native_framework_libcore))]
mod abi;
#[cfg(native_framework_libcore)]
use crate::native_lights_manager::abi;
pub use abi::{copy_lights, Light, LightView, Lights, LightsResult, LocalLights, StatusRef, DESCRIPTOR};
use binder::{SpIBinder, unstable_api::AsNative};
use native_application_abi::{Reference, SharedReference};
use std::ffi::c_void;
type Created = unsafe extern "C" fn(*mut c_void, StatusRef, *const Reference);
extern "C" {
    fn native_lights_manager_new(service: *mut c_void, complete: Created, output: *mut c_void);
    fn native_lights_manager_get_lights(manager: *const c_void, complete: LightsResult, output: *mut c_void);
}
#[derive(Clone)]
pub struct SystemLightsManager(SharedReference);
impl SystemLightsManager {
    pub fn new(service: &SpIBinder) -> binder::Result<Self> {
        unsafe extern "C" fn receive(output: *mut c_void, status: StatusRef, manager: *const Reference) {
            *output.cast::<Option<binder::Result<Reference>>>() = Some(status.copy_result().map(|()| (*manager).clone()));
        }
        let mut result: Option<binder::Result<Reference>> = None;
        unsafe { native_lights_manager_new(service.as_native().cast_mut().cast(), receive,
            (&mut result as *mut Option<binder::Result<Reference>>).cast()); }
        result.expect("synchronous SystemLightsManager construction")
            .map(|manager| Self(unsafe { SharedReference::from_owned(manager) }))
    }
    pub fn get_lights(&self) -> binder::Result<Lights> {
        unsafe extern "C" fn receive(output: *mut c_void, status: StatusRef, present: bool,
            values: *const LightView, length: usize) {
            *output.cast::<Option<binder::Result<Lights>>>() = Some(status.copy_result()
                .map(|()| abi::copy_lights(present, values, length)));
        }
        let mut result: Option<binder::Result<Lights>> = None;
        unsafe { native_lights_manager_get_lights(self.0.as_ptr(), receive,
            (&mut result as *mut Option<binder::Result<Lights>>).cast()); }
        result.expect("synchronous SystemLightsManager.getLights")
    }
}
