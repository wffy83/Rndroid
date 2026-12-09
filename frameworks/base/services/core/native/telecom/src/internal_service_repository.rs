// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/telecom/InternalServiceRepository.java
// Copyright (C) 2020 The Android Open Source Project

//! Original Telecom InternalServiceRepository Binder capability. No allowlist state lives here.

use binder::{BinderFeatures, Interface, Strong, ThreadState};
use crate::native_device_idle::{
    DeviceIdleInternal, TemporaryAllowlistRequest, REASON_UNKNOWN,
    TEMPORARY_ALLOW_LIST_TYPE_FOREGROUND_SERVICE_ALLOWED,
};
use std::sync::Arc;
use native_telecom_internal_service_aidl::aidl::com::android::internal::telecom::{
    IDeviceIdleControllerAdapter::{BnDeviceIdleControllerAdapter, IDeviceIdleControllerAdapter},
    IInternalServiceRetriever::{BnInternalServiceRetriever, IInternalServiceRetriever},
};

struct DeviceIdleControllerAdapter {
    service: Option<Arc<DeviceIdleInternal>>,
}
impl Interface for DeviceIdleControllerAdapter {}

impl IDeviceIdleControllerAdapter for DeviceIdleControllerAdapter {
    fn r#exemptAppTemporarilyForEvent(&self, package: &str, duration: i64, user: i32,
        reason: &str) -> binder::Result<()> {
        // The original capability getter is SYSTEM-only. The returned capability does not
        // repeat that check, clear calling identity, or replace the caller's user/duration.
        extern "C" { fn getuid() -> u32; }
        let service = self.service.as_ref().ok_or_else(|| binder::Status::new_exception_str(
            binder::ExceptionCode::NULL_POINTER, Some("DeviceIdleInternal is null")))?;
        service.add_power_save_temp_allowlist_app(TemporaryAllowlistRequest {
            calling_uid: unsafe { getuid() } as i32,
            package_name: package.to_owned(),
            duration_millis: duration,
            user_id: user,
            sync: true,
            reason_code: REASON_UNKNOWN,
            reason: Some(reason.to_owned()),
            temp_allowlist_type: TEMPORARY_ALLOW_LIST_TYPE_FOREGROUND_SERVICE_ALLOWED,
        })
    }
}

struct InternalServiceRepository {
    adapter: Strong<dyn IDeviceIdleControllerAdapter>,
}
impl Interface for InternalServiceRepository {}

impl IInternalServiceRetriever for InternalServiceRepository {
    fn r#getDeviceIdleController(&self) -> binder::Result<Strong<dyn IDeviceIdleControllerAdapter>> {
        if ThreadState::get_calling_uid() != 1000 {
            return Err(binder::Status::new_exception_str(binder::ExceptionCode::SECURITY,
                Some("SYSTEM ONLY API.")));
        }
        Ok(self.adapter.clone())
    }
}

/// Constructs the original repository and one stable adapter at setupServiceRepository.
/// A missing LocalService is retained as null and fails only when the adapter is invoked.
pub fn create(service: Option<Arc<DeviceIdleInternal>>)
    -> Strong<dyn IInternalServiceRetriever> {
    let adapter = BnDeviceIdleControllerAdapter::new_binder(DeviceIdleControllerAdapter { service },
        BinderFeatures::default());
    BnInternalServiceRetriever::new_binder(InternalServiceRepository { adapter }, BinderFeatures::default())
}
