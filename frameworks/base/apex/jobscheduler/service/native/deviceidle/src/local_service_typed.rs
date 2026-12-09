// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DeviceIdleInternal and PowerAllowlistInternal in the Services image.
use super::{
    published_array::PublishedAppIdArray,
    system_server::NativeDeviceIdlePowerAllowlistLocalService,
    verification_allowlist::NativeDeviceIdleVerificationPowerAllowlistLocalService,
    DeviceIdleError, NativeDeviceIdleLocalService, NativeDeviceIdleVerificationAllowlistLocalService,
    TempAllowlistListener, TemporaryAllowlistRequest,
};
use native_framework::{
    native_binder_death::failure::callback_failure_to_status,
    native_local_services::{add_typed_service, get_typed_service, DuplicateService},
};
use std::sync::Arc;

const DEVICE_IDLE: &str = "com.android.server.DeviceIdleInternal";
const POWER_ALLOWLIST: &str = "com.android.server.PowerAllowlistInternal";

pub(crate) enum DeviceIdleInternal {
    Staged(NativeDeviceIdleVerificationAllowlistLocalService),
    Full(NativeDeviceIdleLocalService),
}

impl DeviceIdleInternal {
    pub(crate) fn get() -> Option<Arc<Self>> {
        get_typed_service(DEVICE_IDLE).map(|owner| owner.downcast().expect("DeviceIdleInternal provider type"))
    }

    pub(crate) fn add_power_save_temp_allowlist_app(
        &self, request: TemporaryAllowlistRequest,
    ) -> binder::Result<()> {
        match self {
            Self::Staged(owner) => owner.add_power_save_temp_allowlist_app(request),
            Self::Full(owner) => owner.add_power_save_temp_allowlist_app(request),
        }.map(|_| ()).map_err(temporary_allowlist_status)
    }

    pub(crate) fn is_app_on_whitelist(&self, app_id: i32) -> binder::Result<bool> {
        match self {
            Self::Staged(owner) => owner.is_app_on_whitelist(app_id),
            Self::Full(owner) => owner.is_app_on_whitelist(app_id),
        }.map_err(illegal_state)
    }

    pub(crate) fn get_power_save_whitelist_user_app_ids(
        &self,
    ) -> binder::Result<Arc<PublishedAppIdArray>> {
        match self {
            Self::Staged(owner) => owner.user_app_id_array(),
            Self::Full(owner) => owner.user_app_id_array(),
        }.map_err(illegal_state)
    }

    pub(crate) fn get_power_save_temp_whitelist_app_ids(
        &self,
    ) -> binder::Result<Arc<PublishedAppIdArray>> {
        match self {
            Self::Staged(owner) => owner.temporary_app_id_array(),
            Self::Full(owner) => owner.temporary_app_id_array(),
        }.map_err(illegal_state)
    }

    pub(crate) fn set_alarms_active(&self, active: bool) -> binder::Result<()> {
        match self {
            Self::Staged(owner) => owner.set_alarms_active(active).map_err(callback_failure_to_status),
            Self::Full(owner) => owner.set_alarms_active(active).map_err(illegal_state),
        }
    }

    pub(crate) fn set_jobs_active(&self, active: bool) -> binder::Result<()> {
        match self {
            Self::Staged(owner) => owner.set_jobs_active(active).map_err(callback_failure_to_status),
            Self::Full(owner) => owner.set_jobs_active(active).map_err(illegal_state),
        }
    }
}

pub(crate) struct PowerAllowlistInternal(PowerOwner);

enum PowerOwner {
    Staged(NativeDeviceIdleVerificationPowerAllowlistLocalService),
    Full(NativeDeviceIdlePowerAllowlistLocalService),
}

impl PowerAllowlistInternal {
    pub(crate) fn get() -> Option<Arc<Self>> {
        get_typed_service(POWER_ALLOWLIST)
            .map(|owner| owner.downcast().expect("PowerAllowlistInternal provider type"))
    }

    pub(crate) fn register_temp_allowlist_change_listener(
        &self, listener: &TempAllowlistListener,
    ) -> binder::Result<()> {
        match &self.0 {
            PowerOwner::Staged(owner) => owner.register(listener),
            PowerOwner::Full(owner) => owner.register(listener),
        }.map_err(illegal_state)
    }

    pub(crate) fn unregister_temp_allowlist_change_listener(
        &self, listener: &TempAllowlistListener,
    ) -> binder::Result<()> {
        match &self.0 {
            PowerOwner::Staged(owner) => owner.unregister(listener),
            PowerOwner::Full(owner) => owner.unregister(listener),
        }.map_err(illegal_state)
    }
}

fn illegal_state(message: String) -> binder::Status {
    binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE, Some(&message))
}

fn temporary_allowlist_status(error: DeviceIdleError) -> binder::Status {
    match error.downcast::<binder::Status>() {
        Ok(status) => *status,
        Err(error) => illegal_state(error.to_string()),
    }
}

pub(super) fn publish(
    service: NativeDeviceIdleVerificationAllowlistLocalService,
) -> Result<(), DuplicateService> {
    publish_device_idle(DeviceIdleInternal::Staged(service))
}

pub(super) fn publish_full(service: NativeDeviceIdleLocalService) -> Result<(), DuplicateService> {
    publish_device_idle(DeviceIdleInternal::Full(service))
}

fn publish_device_idle(owner: DeviceIdleInternal) -> Result<(), DuplicateService> {
    match add_typed_service(DEVICE_IDLE, Arc::new(owner)) {
        0 => Ok(()),
        _ => Err(DuplicateService),
    }
}

pub(super) fn publish_power(
    service: NativeDeviceIdlePowerAllowlistLocalService,
) -> Result<(), DuplicateService> {
    publish_power_owner(PowerOwner::Full(service))
}

pub(super) fn publish_power_staged(
    service: NativeDeviceIdleVerificationPowerAllowlistLocalService,
) -> Result<(), DuplicateService> {
    publish_power_owner(PowerOwner::Staged(service))
}

fn publish_power_owner(owner: PowerOwner) -> Result<(), DuplicateService> {
    match add_typed_service(POWER_ALLOWLIST, Arc::new(PowerAllowlistInternal(owner))) {
        0 => Ok(()),
        _ => Err(DuplicateService),
    }
}
