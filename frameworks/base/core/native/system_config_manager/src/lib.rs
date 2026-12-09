// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/SystemConfigManager.java
//   Copyright (C) 2020 The Android Open Source Project

//! SystemConfigManager constructor and original getSystemPermissionUids consumer path.
//! The cached local interface and Binder refer to the same SystemConfigService authority.
#[cfg(native_framework_libcore)]
use crate::native_binder_death;
use crate::native_framework_binder_client::LocalInterface;
use crate::native_framework_service_manager;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::{ExceptionCode, SpIBinder, Status};
use native_binder_death::proxy;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::Arc};

/// Original AIDL descriptor; querying the local interface does not transact.
pub const DESCRIPTOR: &str = "android.os.ISystemConfig";
/// The locally attached ISystemConfig Stub query.
#[repr(C)]
pub struct SystemConfigLocal {
    /// The context must come from the Binder owner that installed this table.
    pub system_permission_uids: unsafe fn(*mut c_void, Option<&str>) -> binder::Result<Vec<i32>>,
}
struct Fields {
    service: Option<SpIBinder>,
    local: Option<LocalInterface>,
}
/// One immutable manager instance in its original Context cache, including a nullable interface.
#[derive(Clone)]
pub struct SystemConfigManager(Arc<Fields>);
impl SystemConfigManager {
    /// Original constructor uses getService, not getServiceOrThrow. A missing interface remains
    /// cached inside the manager; later calls do not retry lookup or substitute an empty array.
    pub(crate) fn new() -> Result<Self, CallbackFailure> {
        let service = native_framework_service_manager::get_service("system_config")
            .map_err(CallbackFailure::new)?;
        let local = service
            .as_ref()
            .and_then(|service| LocalInterface::query(service, DESCRIPTOR));
        Ok(Self(Arc::new(Fields { service, local })))
    }
    /// Original permission query and RemoteException.rethrowFromSystemServer boundary.
    /// Returned null is distinct from an empty int array even though the real service returns []
    /// when no UID has the requested permission.
    pub fn system_permission_uids(
        &self,
        permission: Option<&str>,
    ) -> Result<Option<Vec<i32>>, CallbackFailure> {
        self.query_uids(permission)
            .map_err(|error| match proxy::into_uncaught_exception(error) {
                Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
                Err(error) => CallbackFailure::new(error),
            })
    }
    fn query_uids(&self, permission: Option<&str>) -> binder::Result<Option<Vec<i32>>> {
        let service = self.0.service.as_ref().ok_or_else(|| {
            Status::new_exception_str(
                ExceptionCode::NULL_POINTER,
                Some("ISystemConfig.getSystemPermissionUids"),
            )
        })?;
        if let Some(local) = &self.0.local {
            // This Stub's descriptor selects its table, and the lease keeps the context alive.
            return unsafe {
                (local.table::<SystemConfigLocal>().system_permission_uids)(
                    local.context(), permission,
                )
            }.map(Some);
        }
        let descriptor: Vec<u16> = DESCRIPTOR.to_utf16_vec();
        let reply = proxy::transact_with_descriptor(service, &descriptor, 4, 0, true, |mut parcel| {
            parcel.write(&permission.map(str::to_owned))
        })?
        .parcel
        .expect("synchronous ISystemConfig reply");
        proxy::read_exception(reply.borrowed_ref())?;
        reply.read().map_err(Status::from)
    }
}
