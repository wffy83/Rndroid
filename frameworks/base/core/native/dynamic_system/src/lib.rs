// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Context-cached DynamicSystemManager. The service owns property queries; clients do not
//! substitute direct property reads, query a descriptor during asInterface, or clear identity.
#![allow(missing_docs)]
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_client;
#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::{SpIBinder, Status};
use crate::native_dynamic_system_abi::{DESCRIPTOR, Table, StatusRef};
use native_framework_binder_client::LocalInterface;
use std::ffi::c_void;
mod exception;
pub type Error = Box<dyn std::error::Error + Send + Sync>;

pub struct DynamicSystemManager { binder: SpIBinder, local: Option<LocalInterface> }
impl DynamicSystemManager {
    /// Original constructor only assigns the supplied Stub.asInterface result. Context's
    /// getServiceOrThrow is responsible for lookup/missing-service handling before this call.
    pub fn new(binder: SpIBinder) -> Self {
        let local = LocalInterface::query(&binder, DESCRIPTOR);
        Self { binder, local }
    }
    pub fn is_in_use(&self) -> binder::Result<bool> { self.query(false) }
    pub fn is_installed(&self) -> binder::Result<bool> { self.query(true) }
    fn query(&self, installed: bool) -> binder::Result<bool> {
        let result = self.query_service(installed);
        result.map_err(|error| {
            if native_binder_death::is_remote_aidl_exception_status(&error) {
                // Original catch constructs RuntimeException(e.toString()), NOT a caused
                // exception or rethrowFromSystemServer's DeadSystemRuntimeException.
                exception::remote_message(error)
            } else { error }
        })
    }
    fn query_service(&self, installed: bool) -> binder::Result<bool> {
        if let Some(local) = &self.local {
            unsafe extern "C" fn receive(output: *mut c_void, value: bool, status: StatusRef) {
                *output.cast::<Option<binder::Result<bool>>>() = Some(status.copy_result().map(|()| value));
            }
            let mut result: Option<Result<bool, Status>> = None;
            unsafe {
                let table = local.table::<Table>();
                let call = if installed { table.is_installed } else { table.is_in_use };
                call(local.context(), receive, (&mut result as *mut Option<binder::Result<bool>>).cast());
            }
            return result.expect("synchronous local DynamicSystem query");
        }
        let reply = native_binder_death::proxy::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), if installed { 8 } else { 7 },
            0, true, |_| Ok(()))?.parcel.expect("synchronous DynamicSystem query");
        native_binder_death::proxy::read_exception(reply.borrowed_ref())?;
        Ok(native_binder_death::proxy::read_int(reply.borrowed_ref()) != 0)
    }
}
