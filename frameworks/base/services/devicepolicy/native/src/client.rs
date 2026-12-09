// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Framework-side client for the owner-specific native DevicePolicy Binder.
//!
//! There is no Java fallback or local shadow state.  Binder death clears a cached remote endpoint
//! but never retries the operation that observed `DEAD_OBJECT`, matching framework behavior.

#![allow(missing_docs)]

mod wire;

use binder::{DeathRecipient, IBinder, StatusCode, Strong};
use native_device_policy_service_aidl::aidl::com::android::server::devicepolicy::nativedevicepolicy::INativeDevicePolicy::INativeDevicePolicy;
use native_device_policy_service_aidl::aidl::com::android::server::devicepolicy::nativedevicepolicy::INativeDevicePolicyCallback::INativeDevicePolicyCallback;
use native_device_policy_state::{
    DevicePolicyAdminPropertyRequest, DevicePolicyBundle, DevicePolicyEngineRequest,
    DevicePolicyLifecycle, DevicePolicyOwner, DevicePolicyProperty, DevicePolicyPropertyValue,
    DevicePolicyOwnerPropertyRequest, DevicePolicyPersistableBundle,
    DevicePolicyUserPropertyRequest, DEVICE_POLICY_SERVICE,
};
use native_intent::ComponentName;
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

struct ClientConnection {
    id: u64,
    service: Strong<dyn INativeDevicePolicy>,
    // Dropping this recipient unlinks a still-live remote binder.  Local binders do not receive
    // death links, exactly like Android's in-process service path.
    _death: Option<DeathRecipient>,
}

/// One client cache has exactly one published Binder connection.  The two ID sets cover the
/// narrow `linkToDeath`-before-publication race without retaining death recipients for a service
/// that was already observed dead.
struct ClientConnectionState {
    connection: Option<ClientConnection>,
    pending_connection_ids: BTreeSet<u64>,
    deaths_before_connection: BTreeSet<u64>,
}

struct ClientInner {
    service_name: Option<&'static str>,
    state: Mutex<ClientConnectionState>,
    next_connection_id: AtomicU64,
}

fn connection(inner: &ClientInner) -> MutexGuard<'_, ClientConnectionState> {
    inner
        .state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Native Framework projection of the Android 14 DevicePolicyManager owner/profile/restriction
/// surface.  Public Java overloads fold into explicit values here; observable authority remains
/// in the native system service.
#[derive(Clone)]
pub struct NativeDevicePolicyClient {
    inner: Arc<ClientInner>,
}

impl NativeDevicePolicyClient {
    pub fn new(service: Strong<dyn INativeDevicePolicy>) -> Self {
        Self {
            inner: Arc::new(ClientInner {
                service_name: None,
                state: Mutex::new(ClientConnectionState {
                    connection: Some(ClientConnection {
                        id: 0,
                        service,
                        _death: None,
                    }),
                    pending_connection_ids: BTreeSet::new(),
                    deaths_before_connection: BTreeSet::new(),
                }),
                next_connection_id: AtomicU64::new(1),
            }),
        }
    }

    pub fn connect() -> Self {
        Self {
            inner: Arc::new(ClientInner {
                service_name: Some(DEVICE_POLICY_SERVICE),
                state: Mutex::new(ClientConnectionState {
                    connection: None,
                    pending_connection_ids: BTreeSet::new(),
                    deaths_before_connection: BTreeSet::new(),
                }),
                next_connection_id: AtomicU64::new(1),
            }),
        }
    }

    pub fn set_active_admin(
        &self,
        admin: &ComponentName,
        user_id: i32,
        refreshing: bool,
    ) -> binder::Result<()> {
        let admin = wire::component_to_aidl(admin);
        self.call(|service| service.r#setActiveAdmin(&admin, user_id, refreshing))
    }

    pub fn remove_active_admin(&self, admin: &ComponentName, user_id: i32) -> binder::Result<()> {
        let admin = wire::component_to_aidl(admin);
        self.call(|service| service.r#removeActiveAdmin(&admin, user_id))
    }

    pub fn is_admin_active(&self, admin: &ComponentName, user_id: i32) -> binder::Result<bool> {
        let admin = wire::component_to_aidl(admin);
        self.call(|service| service.r#isAdminActive(&admin, user_id))
    }

    pub fn get_device_owner(&self) -> binder::Result<Option<DevicePolicyOwner>> {
        self.call(|service| service.r#getDeviceOwner())?
            .as_ref()
            .map(wire::owner_from_aidl)
            .transpose()
            .map_err(illegal_state)
    }

    pub fn get_profile_owner(&self, user_id: i32) -> binder::Result<Option<DevicePolicyOwner>> {
        self.call(|service| service.r#getProfileOwner(user_id))?
            .as_ref()
            .map(wire::owner_from_aidl)
            .transpose()
            .map_err(illegal_state)
    }

    /// Original query for the user's administrator-required secondary lockscreen.
    pub fn is_secondary_lockscreen_enabled(&self, user_id: i32) -> binder::Result<bool> {
        self.call(|service| service.r#isSecondaryLockscreenEnabled(user_id))
    }

    pub fn is_device_owner_app(&self, package_name: &str) -> binder::Result<bool> {
        self.call(|service| service.r#isDeviceOwnerApp(package_name))
    }

    pub fn is_profile_owner_app(&self, package_name: &str) -> binder::Result<bool> {
        self.call(|service| service.r#isProfileOwnerApp(package_name))
    }

    /// DevicePolicy owner decision used by the native LegacyPermissionManager path after its
    /// privileged-permission and READ_DEVICE_IDENTIFIERS AppOp checks.
    pub fn check_device_identifier_access(
        &self,
        package_name: &str,
        pid: i32,
        uid: u32,
    ) -> binder::Result<bool> {
        let uid = i32::try_from(uid).map_err(|_| {
            illegal_argument(format!(
                "device-identifier uid {uid} exceeds Binder int range"
            ))
        })?;
        self.call(|service| service.r#checkDeviceIdentifierAccess(package_name, pid, uid))
    }

    pub fn set_device_owner(&self, owner: &DevicePolicyOwner) -> binder::Result<bool> {
        let owner = wire::owner_to_aidl(owner);
        self.call(|service| service.r#setDeviceOwner(&owner))
    }

    pub fn clear_device_owner(&self, package_name: &str, user_id: i32) -> binder::Result<()> {
        self.call(|service| service.r#clearDeviceOwner(package_name, user_id))
    }

    pub fn set_profile_owner(&self, owner: &DevicePolicyOwner) -> binder::Result<bool> {
        let owner = wire::owner_to_aidl(owner);
        self.call(|service| service.r#setProfileOwner(&owner))
    }

    pub fn set_profile_owner_organization_owned(
        &self,
        admin: &ComponentName,
        user_id: i32,
        organization_owned: bool,
    ) -> binder::Result<()> {
        let admin = wire::component_to_aidl(admin);
        self.call(|service| {
            service.r#setProfileOwnerOrganizationOwned(&admin, user_id, organization_owned)
        })
    }

    pub fn clear_profile_owner(&self, admin: &ComponentName) -> binder::Result<()> {
        let admin = wire::component_to_aidl(admin);
        self.call(|service| service.r#clearProfileOwner(&admin))
    }

    pub fn transfer_ownership(
        &self,
        source: &ComponentName,
        target: &ComponentName,
        user_id: i32,
    ) -> binder::Result<()> {
        self.transfer_ownership_with_bundle(source, target, user_id, None)
    }

    pub fn transfer_ownership_with_bundle(
        &self,
        source: &ComponentName,
        target: &ComponentName,
        user_id: i32,
        transfer_extras: Option<&DevicePolicyPersistableBundle>,
    ) -> binder::Result<()> {
        let source = wire::component_to_aidl(source);
        let target = wire::component_to_aidl(target);
        let transfer_extras = transfer_extras
            .map(wire::persistable_bundle_to_aidl)
            .transpose()
            .map_err(illegal_argument)?;
        self.call(|service| {
            service.r#transferOwnership(&source, &target, user_id, transfer_extras.as_ref())
        })
    }

    pub fn get_transfer_ownership_bundle(
        &self,
    ) -> binder::Result<Option<DevicePolicyPersistableBundle>> {
        self.call(|service| service.r#getTransferOwnershipBundle())?
            .as_ref()
            .map(wire::persistable_bundle_from_aidl)
            .transpose()
            .map_err(illegal_state)
    }

    pub fn set_application_restrictions(
        &self,
        admin: &ComponentName,
        package_name: &str,
        user_id: i32,
        restrictions: &DevicePolicyBundle,
    ) -> binder::Result<()> {
        let admin = wire::component_to_aidl(admin);
        let restrictions = wire::bundle_to_aidl(restrictions).map_err(illegal_argument)?;
        self.call(|service| {
            service.r#setApplicationRestrictions(&admin, package_name, user_id, &restrictions)
        })
    }

    pub fn get_application_restrictions_for_user(
        &self,
        package_name: &str,
        user_id: i32,
    ) -> binder::Result<DevicePolicyBundle> {
        let bundle = self
            .call(|service| service.r#getApplicationRestrictionsForUser(package_name, user_id))?;
        wire::bundle_from_aidl(&bundle).map_err(illegal_state)
    }

    pub fn get_application_restrictions_per_admin_for_user(
        &self,
        package_name: &str,
        user_id: i32,
    ) -> binder::Result<Vec<DevicePolicyBundle>> {
        self.call(|service| {
            service.r#getApplicationRestrictionsPerAdminForUser(package_name, user_id)
        })?
        .iter()
        .map(|bundle| wire::bundle_from_aidl(bundle).map_err(illegal_state))
        .collect()
    }

    pub fn set_user_restriction(
        &self,
        admin: &ComponentName,
        admin_user_id: i32,
        target_user_id: i32,
        restriction: &str,
        enabled: bool,
        global: bool,
    ) -> binder::Result<()> {
        let admin = wire::component_to_aidl(admin);
        self.call(|service| {
            service.r#setUserRestriction(
                &admin,
                admin_user_id,
                target_user_id,
                restriction,
                enabled,
                global,
            )
        })
    }

    pub fn get_user_restriction(&self, user_id: i32, restriction: &str) -> binder::Result<bool> {
        self.call(|service| service.r#getUserRestriction(user_id, restriction))
    }

    pub fn set_restrictions_provider(
        &self,
        admin: &ComponentName,
        provider: Option<&ComponentName>,
        user_id: i32,
    ) -> binder::Result<()> {
        let admin = wire::component_to_aidl(admin);
        let provider = provider.map(wire::component_to_aidl);
        self.call(|service| service.r#setRestrictionsProvider(&admin, provider.as_ref(), user_id))
    }

    pub fn get_restrictions_provider(&self, user_id: i32) -> binder::Result<Option<ComponentName>> {
        self.call(|service| service.r#getRestrictionsProvider(user_id))?
            .as_ref()
            .map(wire::component_from_aidl)
            .transpose()
            .map_err(illegal_state)
    }

    /// Android 14 ActiveAdmin mutation families (password/keyguard, certificates, logging,
    /// networking, package/user policy, and provisioning) share one typed owner-local request.
    pub fn set_admin_properties(
        &self,
        request: &DevicePolicyAdminPropertyRequest,
    ) -> binder::Result<()> {
        let request = wire::admin_properties_to_aidl(request).map_err(illegal_argument)?;
        self.call(|service| service.r#setAdminProperties(&request))
    }

    pub fn get_admin_properties(
        &self,
        admin: &ComponentName,
        admin_user_id: i32,
        parent: bool,
    ) -> binder::Result<Vec<DevicePolicyProperty>> {
        let admin = wire::component_to_aidl(admin);
        let properties =
            self.call(|service| service.r#getAdminProperties(&admin, admin_user_id, parent))?;
        wire::properties_from_aidl(&properties).map_err(illegal_state)
    }

    pub fn set_user_properties(
        &self,
        request: &DevicePolicyUserPropertyRequest,
    ) -> binder::Result<()> {
        let request = wire::user_properties_to_aidl(request).map_err(illegal_argument)?;
        self.call(|service| service.r#setUserProperties(&request))
    }

    pub fn get_user_properties(
        &self,
        admin: &ComponentName,
        admin_user_id: i32,
        target_user_id: i32,
    ) -> binder::Result<Vec<DevicePolicyProperty>> {
        let admin = wire::component_to_aidl(admin);
        let properties = self
            .call(|service| service.r#getUserProperties(&admin, admin_user_id, target_user_id))?;
        wire::properties_from_aidl(&properties).map_err(illegal_state)
    }

    pub fn set_owner_properties(
        &self,
        request: &DevicePolicyOwnerPropertyRequest,
    ) -> binder::Result<()> {
        let request = wire::owner_properties_to_aidl(request).map_err(illegal_argument)?;
        self.call(|service| service.r#setOwnerProperties(&request))
    }

    pub fn get_owner_properties(
        &self,
        admin: &ComponentName,
        owner_user_id: i32,
    ) -> binder::Result<Vec<DevicePolicyProperty>> {
        let admin = wire::component_to_aidl(admin);
        let properties =
            self.call(|service| service.r#getOwnerProperties(&admin, owner_user_id))?;
        wire::properties_from_aidl(&properties).map_err(illegal_state)
    }

    pub fn set_engine_policy(&self, request: &DevicePolicyEngineRequest) -> binder::Result<()> {
        let request = wire::engine_request_to_aidl(request).map_err(illegal_argument)?;
        self.call(|service| service.r#setEnginePolicy(&request))
    }

    pub fn get_engine_policy(
        &self,
        request: &DevicePolicyEngineRequest,
    ) -> binder::Result<Option<DevicePolicyPropertyValue>> {
        let request = wire::engine_request_to_aidl(request).map_err(illegal_argument)?;
        self.call(|service| service.r#getEnginePolicy(&request))?
            .as_ref()
            .map(wire::property_value_from_aidl)
            .transpose()
            .map_err(illegal_state)
    }

    pub fn reset_device_policy_management_role_qualification(&self) -> binder::Result<()> {
        self.call(|service| service.r#resetDevicePolicyManagementRoleQualification())
    }

    pub fn should_allow_bypassing_device_policy_management_role_qualification(
        &self,
    ) -> binder::Result<bool> {
        self.call(|service| service.r#shouldAllowBypassingDevicePolicyManagementRoleQualification())
    }

    /// Internal lifecycle completion hooks have their own system-server permission enforcement in
    /// the service; Framework clients merely preserve Binder's remote-error behavior.
    pub fn complete_admin_removal(
        &self,
        admin: &ComponentName,
        user_id: i32,
    ) -> binder::Result<()> {
        let admin = wire::component_to_aidl(admin);
        self.call(|service| service.r#completeAdminRemoval(&admin, user_id))
    }

    pub fn on_lifecycle(&self, lifecycle: &DevicePolicyLifecycle) -> binder::Result<()> {
        let lifecycle = native_device_policy_service_aidl::aidl::com::android::server::devicepolicy::nativedevicepolicy::NativeDevicePolicyLifecycle::NativeDevicePolicyLifecycle {
            r#kind: lifecycle.kind,
            r#userId: lifecycle.user_id,
            r#packageName: lifecycle.package_name.clone(),
            r#admin: lifecycle.admin.as_ref().map(wire::component_to_aidl),
            r#roleName: lifecycle.role_name.clone(),
        };
        self.call(|service| service.r#onLifecycle(&lifecycle))
    }

    pub fn register_policy_update_callback(
        &self,
        callback: &Strong<dyn INativeDevicePolicyCallback>,
    ) -> binder::Result<()> {
        self.call(|service| service.r#registerPolicyUpdateCallback(callback))
    }

    pub fn unregister_policy_update_callback(
        &self,
        callback: &Strong<dyn INativeDevicePolicyCallback>,
    ) -> binder::Result<()> {
        self.call(|service| service.r#unregisterPolicyUpdateCallback(callback))
    }

    fn service(&self) -> binder::Result<Strong<dyn INativeDevicePolicy>> {
        if let Some(connection) = connection(&self.inner).connection.as_ref() {
            return Ok(connection.service.clone());
        }
        let Some(service_name) = self.inner.service_name else {
            return Err(StatusCode::DEAD_OBJECT.into());
        };
        let service = binder::get_interface::<dyn INativeDevicePolicy>(service_name)?;
        self.install_connection(service)
    }

    fn install_connection(
        &self,
        service: Strong<dyn INativeDevicePolicy>,
    ) -> binder::Result<Strong<dyn INativeDevicePolicy>> {
        let id = self
            .inner
            .next_connection_id
            .fetch_add(1, Ordering::Relaxed);
        let mut binder = service.as_binder();
        let mut death = if binder.is_remote() {
            // The death recipient can run immediately after linkToDeath.  Record the pending
            // publication first so it can invalidate this specific attempted connection.
            connection(&self.inner).pending_connection_ids.insert(id);
            let weak = Arc::downgrade(&self.inner);
            let mut recipient = DeathRecipient::new(move || {
                let Some(inner) = weak.upgrade() else {
                    return;
                };
                let mut state = connection(&inner);
                if state.connection.as_ref().map(|connection| connection.id) == Some(id) {
                    state.connection.take();
                } else if state.pending_connection_ids.contains(&id) {
                    state.deaths_before_connection.insert(id);
                }
            });
            if let Err(error) = binder.link_to_death(&mut recipient) {
                let mut state = connection(&self.inner);
                state.pending_connection_ids.remove(&id);
                state.deaths_before_connection.remove(&id);
                return Err(error.into());
            }
            Some(recipient)
        } else {
            None
        };
        let mut state = connection(&self.inner);
        if let Some(existing) = state
            .connection
            .as_ref()
            .map(|connection| connection.service.clone())
        {
            state.pending_connection_ids.remove(&id);
            state.deaths_before_connection.remove(&id);
            drop(state);
            if let Some(mut recipient) = death.take() {
                let _ = binder.unlink_to_death(&mut recipient);
            }
            return Ok(existing);
        }
        if state.deaths_before_connection.remove(&id) {
            state.pending_connection_ids.remove(&id);
            drop(state);
            if let Some(mut recipient) = death.take() {
                let _ = binder.unlink_to_death(&mut recipient);
            }
            return Err(StatusCode::DEAD_OBJECT.into());
        }
        state.pending_connection_ids.remove(&id);
        state.connection = Some(ClientConnection {
            id,
            service: service.clone(),
            _death: death,
        });
        Ok(service)
    }

    fn call<T>(
        &self,
        operation: impl FnOnce(&Strong<dyn INativeDevicePolicy>) -> binder::Result<T>,
    ) -> binder::Result<T> {
        let service = self.service()?;
        let result = operation(&service);
        if result.as_ref().err().map_or(false, |status| {
            status.transaction_error() == StatusCode::DEAD_OBJECT
        }) {
            let mut cached = connection(&self.inner);
            if cached
                .connection
                .as_ref()
                .map_or(false, |cached| cached.service == service)
            {
                cached.connection.take();
            }
        }
        result
    }
}

fn illegal_argument(message: impl Into<String>) -> binder::Status {
    binder::Status::new_exception_str(
        binder::ExceptionCode::ILLEGAL_ARGUMENT,
        Some(message.into()),
    )
}

fn illegal_state(message: impl Into<String>) -> binder::Status {
    binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE, Some(message.into()))
}
