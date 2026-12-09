// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Owner-specific Native Role Binder transport and real D01/D02 owner adapters.
//!
//! Transactions remain synchronous on Binder pool threads. Only listener Binder identity/death
//! bookkeeping lives here; Role state, security policy, callbacks, and thread placement remain in
//! `RoleServiceAuthority` and its AOSP owners.

#![allow(missing_docs)]

#[cfg(native_framework_libcore)]
use crate::native_binder_process_owner as native_binder_process;
#[cfg(native_services_image)]
use native_framework::native_binder_process;

#[cfg(not(native_services_image))]
extern crate self as native_role_service;
#[cfg(not(native_services_image))]
extern crate native_activity_manager_runtime;
#[cfg(not(native_services_image))]
extern crate native_appops_runtime;
#[cfg(not(native_services_image))]
extern crate native_package_service;
#[cfg(not(native_services_image))]
extern crate native_permission_foreground_thread;
#[cfg(not(native_services_image))]
extern crate native_role_runtime;
#[cfg(not(native_services_image))]
extern crate native_role_state;
#[cfg(not(native_services_image))]
extern crate native_user_client;

mod production;

pub use production::{
    NativeDefaultHomeRoleProjection,
    NativeDevicePolicyManagementRoleProjection,
    NativeRolePackageLifecycleAdapter,
    NativeRoleSystemServerComposition,
    NativeRoleSystemServerDependencies,
    NativeRoleUserLifecycleAdapter,
    RolePackageLifecycleEvent,
    RoleUserLifecycleEvent,
    ROLE_SERVICE_NAME,
};
#[cfg(not(native_services_image))]
pub use production::{NativeRoleConstructorHooks, NativeSystemActivityRecognizerRoleProjection};

use binder::{
    BinderFeatures, DeathRecipient, ExceptionCode, IBinder, Interface, SpIBinder, Status, Strong,
};
use crate::native_activity_manager_runtime::permission::ActivityManagerPermissionAuthority;
use crate::native_appops_runtime::RoleServiceAppOpsSource;
use native_binder_process::BinderTransactionContext;
use crate::native_package_service::PackageSnapshotAuthority;
use crate::native_role_runtime::service::{
    LegacyRoleQuery, RoleHolderMutationRequest, RoleHolderOperation, RoleHoldersChangedListener,
    RolePackageStateHashSource, RoleResultCallback, RoleServiceAuthority, RoleServiceCaller,
    RoleServiceEnvironment, RoleServiceError,
};
use native_role_service_aidl::aidl::com::android::role::nativerole::INativeRole::{
    BnNativeRole, INativeRole,
};
use native_role_service_aidl::aidl::com::android::role::nativerole::INativeRoleHoldersChangedListener::INativeRoleHoldersChangedListener;
use native_role_service_aidl::aidl::com::android::role::nativerole::INativeRoleResultCallback::INativeRoleResultCallback;
use native_role_service_aidl::aidl::com::android::role::nativerole::NativeRoleHolderMutation::NativeRoleHolderMutation;
use crate::native_user_client::UserSnapshotAuthority;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

const OPERATION_ADD: i32 = 0;
const OPERATION_REMOVE: i32 = 1;
const OPERATION_CLEAR: i32 = 2;
const LEGACY_BROWSER: i32 = 0;
const LEGACY_SMS: i32 = 1;

/// Required real owner composition for Role's caller-sensitive policy.
pub struct NativeRoleEnvironment {
    activity_manager_permissions: Arc<ActivityManagerPermissionAuthority>,
    appops: Arc<RoleServiceAppOpsSource>,
    packages: PackageSnapshotAuthority,
    users: UserSnapshotAuthority,
    service_pid: i32,
}

impl NativeRoleEnvironment {
    pub fn new(
        activity_manager_permissions: Arc<ActivityManagerPermissionAuthority>,
        appops: Arc<RoleServiceAppOpsSource>,
        packages: PackageSnapshotAuthority,
        users: UserSnapshotAuthority,
        service_pid: i32,
    ) -> Self {
        Self {
            activity_manager_permissions,
            appops,
            packages,
            users,
            service_pid,
        }
    }
}

impl RoleServiceEnvironment for NativeRoleEnvironment {
    fn has_permission(
        &self,
        caller: RoleServiceCaller,
        permission_name: &str,
    ) -> Result<bool, String> {
        let uid = i32::try_from(caller.uid)
            .map_err(|_| format!("Binder calling UID {} exceeds Android range", caller.uid))?;
        self.activity_manager_permissions
            .check_permission(Some(permission_name), caller.pid, uid)
    }

    fn check_package(
        &self,
        caller: RoleServiceCaller,
        package_uid: u32,
        package_name: &str,
    ) -> Result<bool, String> {
        self.appops.package_belongs_to_uid(
            caller.uid,
            caller.pid,
            self.service_pid,
            package_uid,
            package_name,
        )
    }

    fn user_exists(&self, user_id: u32) -> Result<bool, String> {
        self.users.is_user_existent(user_id)
    }

    fn has_user_restriction(&self, user_id: u32, restriction: &str) -> Result<bool, String> {
        self.users.has_user_restriction(user_id, restriction)
    }

    fn is_instant_app_uid(&self, uid: u32) -> Result<bool, String> {
        self.packages.role_uid_is_instant_app(uid)
    }

    fn can_query_package(
        &self,
        caller: RoleServiceCaller,
        package_name: &str,
        user_id: u32,
    ) -> Result<bool, String> {
        self.packages
            .role_can_query_package(caller.uid, package_name, user_id)
    }
}

/// Wires RoleService's package fingerprint to the real Package snapshot authority.
///
/// The same environment instance can be supplied to `RoleServiceRuntime` and
/// `RoleServiceAuthority`, preserving the original `RoleServicePlatformHelper` ownership split
/// without duplicating Package state inside Role.
impl RolePackageStateHashSource for NativeRoleEnvironment {
    fn compute_package_state_hash(&self, user_id: u32) -> Result<String, String> {
        self.packages.compute_role_package_state_hash(user_id)
    }
}

struct BinderResultCallback {
    callback: Strong<dyn INativeRoleResultCallback>,
}

impl RoleResultCallback for BinderResultCallback {
    fn complete(self: Box<Self>, successful: bool) {
        let _ = self.callback.r#onResult(successful);
    }
}

struct BinderHoldersChangedListener {
    callback: Strong<dyn INativeRoleHoldersChangedListener>,
}

impl RoleHoldersChangedListener for BinderHoldersChangedListener {
    fn on_role_holders_changed(&self, role_name: &str, user_id: u32) -> Result<(), String> {
        let user_id = i32::try_from(user_id)
            .map_err(|_| format!("Role callback user ID {user_id} exceeds Android range"))?;
        self.callback
            .r#onRoleHoldersChanged(role_name, user_id)
            .map_err(|error| format!("Role holder listener failed: {error:?}"))
    }
}

struct ListenerRegistration {
    id: u64,
    user_id: i32,
    binder: SpIBinder,
    death_recipient: Option<DeathRecipient>,
}

#[derive(Default)]
struct ListenerRegistry {
    next_id: u64,
    registrations: Vec<ListenerRegistration>,
    closed: bool,
}

struct NativeRoleServiceInner {
    authority: RoleServiceAuthority,
    listeners: Mutex<ListenerRegistry>,
    accepting_calls: AtomicBool,
}

impl NativeRoleServiceInner {
    fn is_accepting_calls(&self) -> bool {
        self.accepting_calls.load(Ordering::Acquire)
    }

    fn ensure_accepting_calls(&self) -> binder::Result<()> {
        if self.is_accepting_calls() {
            Ok(())
        } else {
            Err(illegal_state("Role service has shut down"))
        }
    }

    fn register_listener(
        inner: &Arc<Self>,
        caller: RoleServiceCaller,
        callback: &Strong<dyn INativeRoleHoldersChangedListener>,
        user_id: i32,
    ) -> binder::Result<()> {
        inner.ensure_accepting_calls()?;
        if !inner
            .authority
            .validate_listener_access(caller, user_id, true)
            .map_err(role_status)?
        {
            return Ok(());
        }
        let callback_binder = callback.as_binder();
        let mut listeners = lock_result(&inner.listeners, "Role listener registry lock poisoned")?;
        if listeners.closed {
            return Err(illegal_state("Role service has shut down"));
        }
        if let Some(index) = listeners.registrations.iter().position(|registration| {
            registration.user_id == user_id && registration.binder == callback_binder
        }) {
            // RemoteCallbackList.register calls unregister before linkToDeath/put, so duplicate
            // Binder registration replaces the callback and moves it to the new map position.
            let mut previous = listeners.registrations.remove(index);
            inner
                .authority
                .remove_listener_after_validation(user_id, previous.id)
                .map_err(role_status)?;
            if let Some(mut recipient) = previous.death_recipient.take() {
                let _ = previous.binder.unlink_to_death(&mut recipient);
            }
        }
        listeners.next_id = listeners
            .next_id
            .checked_add(1)
            .ok_or_else(|| illegal_state("Role listener identity exhausted"))?;
        let id = listeners.next_id;
        let mut binder = callback_binder;
        let death_recipient = if binder.is_remote() {
            let weak: Weak<Self> = Arc::downgrade(inner);
            let mut recipient = DeathRecipient::new(move || {
                let Some(inner) = weak.upgrade() else {
                    return;
                };
                let removed = inner
                    .listeners
                    .lock()
                    .ok()
                    .and_then(|mut listeners| {
                        let index = listeners
                            .registrations
                            .iter()
                            .position(|registration| registration.id == id)?;
                        Some(listeners.registrations.remove(index))
                    })
                    .is_some();
                if removed && inner.is_accepting_calls() {
                    inner.authority.listener_died(user_id, id);
                }
            });
            // RemoteCallbackList.register returns false on link failure; RoleService ignores it.
            if binder.link_to_death(&mut recipient).is_err() {
                return Ok(());
            }
            Some(recipient)
        } else {
            None
        };
        listeners.registrations.push(ListenerRegistration {
            id,
            user_id,
            binder,
            death_recipient,
        });
        let listener: Arc<dyn RoleHoldersChangedListener> =
            Arc::new(BinderHoldersChangedListener {
                callback: callback.clone(),
            });
        if !inner
            .authority
            .add_listener_after_validation(user_id, id, listener)
        {
            let mut registration = listeners
                .registrations
                .pop()
                .expect("new Role listener registration disappeared under registry lock");
            if let Some(mut recipient) = registration.death_recipient.take() {
                let _ = registration.binder.unlink_to_death(&mut recipient);
            }
        }
        Ok(())
    }

    fn unregister_listener(
        &self,
        caller: RoleServiceCaller,
        callback: &Strong<dyn INativeRoleHoldersChangedListener>,
        user_id: i32,
    ) -> binder::Result<()> {
        self.ensure_accepting_calls()?;
        if !self
            .authority
            .validate_listener_access(caller, user_id, false)
            .map_err(role_status)?
        {
            return Ok(());
        }
        let target = callback.as_binder();
        let registration = {
            let mut listeners =
                lock_result(&self.listeners, "Role listener registry lock poisoned")?;
            listeners
                .registrations
                .iter()
                .position(|registration| {
                    registration.user_id == user_id && registration.binder == target
                })
                .map(|index| listeners.registrations.remove(index))
        };
        let identity = registration.as_ref().map(|item| item.id).unwrap_or(0);
        self.authority
            .remove_listener_after_validation(user_id, identity)
            .map_err(role_status)?;
        if let Some(mut registration) = registration {
            if let Some(mut recipient) = registration.death_recipient.take() {
                let _ = registration.binder.unlink_to_death(&mut recipient);
            }
        }
        Ok(())
    }

    fn remove_user(&self, user_id: u32) {
        if !self.is_accepting_calls() {
            return;
        }
        let Ok(signed_user_id) = i32::try_from(user_id) else {
            return;
        };
        let registrations = self
            .listeners
            .lock()
            .map(|mut listeners| {
                let mut removed = Vec::new();
                let mut index = 0;
                while index < listeners.registrations.len() {
                    if listeners.registrations[index].user_id == signed_user_id {
                        removed.push(listeners.registrations.remove(index));
                    } else {
                        index += 1;
                    }
                }
                removed
            })
            .unwrap_or_default();
        for mut registration in registrations {
            if let Some(mut recipient) = registration.death_recipient.take() {
                let _ = registration.binder.unlink_to_death(&mut recipient);
            }
        }
        self.authority.remove_user(user_id);
    }

    fn shutdown(&self) {
        if !self.accepting_calls.swap(false, Ordering::AcqRel) {
            return;
        }
        let registrations = {
            let mut listeners = self
                .listeners
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            listeners.closed = true;
            std::mem::take(&mut listeners.registrations)
        };
        for mut registration in registrations {
            if let Some(mut recipient) = registration.death_recipient.take() {
                let _ = registration.binder.unlink_to_death(&mut recipient);
            }
        }
        self.authority.shutdown();
    }
}

/// Native Binder facade published under Android's Role service name by the D02 process host.
#[derive(Clone)]
pub struct NativeRoleService {
    inner: Arc<NativeRoleServiceInner>,
}

impl NativeRoleService {
    pub fn new(authority: RoleServiceAuthority) -> Self {
        Self {
            inner: Arc::new(NativeRoleServiceInner {
                authority,
                listeners: Mutex::new(ListenerRegistry::default()),
                accepting_calls: AtomicBool::new(true),
            }),
        }
    }

    pub fn into_binder(self) -> Strong<dyn INativeRole> {
        BnNativeRole::new_binder(self, BinderFeatures::default())
    }

    /// User lifecycle hook used by the shared host after the User owner publishes removal.
    pub fn remove_user(&self, user_id: u32) {
        self.inner.remove_user(user_id)
    }

    /// Closes the Binder facade and releases only Role-owned listener/runtime resources.
    pub(crate) fn shutdown(&self) {
        self.inner.shutdown();
    }

    fn caller(transaction: &BinderTransactionContext) -> RoleServiceCaller {
        RoleServiceCaller {
            uid: transaction.calling_uid(),
            pid: transaction.calling_pid(),
        }
    }
}

impl Interface for NativeRoleService {}

impl INativeRole for NativeRoleService {
    fn r#isRoleAvailable(&self, role_name: &str) -> binder::Result<bool> {
        self.inner.ensure_accepting_calls()?;
        let transaction = BinderTransactionContext::capture();
        self.inner
            .authority
            .is_role_available(Self::caller(&transaction), role_name)
            .map_err(role_status)
    }

    fn r#isRoleHeld(&self, role_name: &str, package_name: &str) -> binder::Result<bool> {
        self.inner.ensure_accepting_calls()?;
        let transaction = BinderTransactionContext::capture();
        self.inner
            .authority
            .is_role_held(Self::caller(&transaction), role_name, package_name)
            .map_err(role_status)
    }

    fn r#getRoleHolders(&self, role_name: &str, user_id: i32) -> binder::Result<Vec<String>> {
        self.inner.ensure_accepting_calls()?;
        let transaction = BinderTransactionContext::capture();
        self.inner
            .authority
            .role_holders(Self::caller(&transaction), role_name, user_id)
            .map_err(role_status)
    }

    fn r#mutateRoleHolders(
        &self,
        mutation: &NativeRoleHolderMutation,
        callback: &Strong<dyn INativeRoleResultCallback>,
    ) -> binder::Result<()> {
        self.inner.ensure_accepting_calls()?;
        let transaction = BinderTransactionContext::capture();
        self.inner
            .authority
            .mutate_role_holders(
                Self::caller(&transaction),
                RoleHolderMutationRequest {
                    operation: holder_operation(mutation.r#operation, true)?,
                    role_name: &mutation.r#roleName,
                    package_name: mutation.r#packageName.as_deref(),
                    flags: mutation.r#flags,
                    user_id: mutation.r#userId,
                },
                Box::new(BinderResultCallback {
                    callback: callback.clone(),
                }),
            )
            .map_err(role_status)
    }

    fn r#getDefaultApplication(
        &self,
        role_name: &str,
        user_id: i32,
    ) -> binder::Result<Option<String>> {
        self.inner.ensure_accepting_calls()?;
        let transaction = BinderTransactionContext::capture();
        self.inner
            .authority
            .default_application(Self::caller(&transaction), role_name, user_id)
            .map_err(role_status)
    }

    fn r#setDefaultApplication(
        &self,
        role_name: &str,
        package_name: Option<&str>,
        flags: i32,
        user_id: i32,
        callback: &Strong<dyn INativeRoleResultCallback>,
    ) -> binder::Result<()> {
        self.inner.ensure_accepting_calls()?;
        let transaction = BinderTransactionContext::capture();
        self.inner
            .authority
            .set_default_application(
                Self::caller(&transaction),
                role_name,
                package_name,
                flags,
                user_id,
                Box::new(BinderResultCallback {
                    callback: callback.clone(),
                }),
            )
            .map_err(role_status)
    }

    fn r#addRoleHoldersChangedListener(
        &self,
        listener: &Strong<dyn INativeRoleHoldersChangedListener>,
        user_id: i32,
    ) -> binder::Result<()> {
        self.inner.ensure_accepting_calls()?;
        let transaction = BinderTransactionContext::capture();
        NativeRoleServiceInner::register_listener(
            &self.inner,
            Self::caller(&transaction),
            listener,
            user_id,
        )
    }

    fn r#removeRoleHoldersChangedListener(
        &self,
        listener: &Strong<dyn INativeRoleHoldersChangedListener>,
        user_id: i32,
    ) -> binder::Result<()> {
        self.inner.ensure_accepting_calls()?;
        let transaction = BinderTransactionContext::capture();
        self.inner
            .unregister_listener(Self::caller(&transaction), listener, user_id)
    }

    fn r#isBypassingRoleQualification(&self) -> binder::Result<bool> {
        self.inner.ensure_accepting_calls()?;
        let transaction = BinderTransactionContext::capture();
        self.inner
            .authority
            .is_bypassing_role_qualification(Self::caller(&transaction))
            .map_err(role_status)
    }

    fn r#setBypassingRoleQualification(&self, bypassing: bool) -> binder::Result<()> {
        self.inner.ensure_accepting_calls()?;
        let transaction = BinderTransactionContext::capture();
        self.inner
            .authority
            .set_bypassing_role_qualification(Self::caller(&transaction), bypassing)
            .map_err(role_status)
    }

    fn r#setRoleNamesFromController(&self, role_names: &[String]) -> binder::Result<()> {
        self.inner.ensure_accepting_calls()?;
        let transaction = BinderTransactionContext::capture();
        self.inner
            .authority
            .set_role_names_from_controller(Self::caller(&transaction), role_names)
            .map_err(role_status)
    }

    fn r#mutateRoleHolderFromController(
        &self,
        operation: i32,
        role_name: &str,
        package_name: &str,
    ) -> binder::Result<bool> {
        self.inner.ensure_accepting_calls()?;
        let transaction = BinderTransactionContext::capture();
        self.inner
            .authority
            .mutate_role_holder_from_controller(
                Self::caller(&transaction),
                holder_operation(operation, false)?,
                role_name,
                package_name,
            )
            .map_err(role_status)
    }

    fn r#getHeldRolesFromController(&self, package_name: &str) -> binder::Result<Vec<String>> {
        self.inner.ensure_accepting_calls()?;
        let transaction = BinderTransactionContext::capture();
        self.inner
            .authority
            .held_roles_from_controller(Self::caller(&transaction), package_name)
            .map_err(role_status)
    }

    fn r#getLegacyRoleHolder(&self, query: i32, user_id: i32) -> binder::Result<Option<String>> {
        self.inner.ensure_accepting_calls()?;
        let transaction = BinderTransactionContext::capture();
        self.inner
            .authority
            .legacy_role_holder(Self::caller(&transaction), legacy_query(query)?, user_id)
            .map_err(role_status)
    }

    fn r#setLegacyBrowserHolder(
        &self,
        package_name: Option<&str>,
        user_id: i32,
    ) -> binder::Result<bool> {
        self.inner.ensure_accepting_calls()?;
        let transaction = BinderTransactionContext::capture();
        self.inner
            .authority
            .set_legacy_browser_holder(Self::caller(&transaction), package_name, user_id)
            .map_err(role_status)
    }
}

fn holder_operation(operation: i32, allow_clear: bool) -> binder::Result<RoleHolderOperation> {
    match operation {
        OPERATION_ADD => Ok(RoleHolderOperation::Add),
        OPERATION_REMOVE => Ok(RoleHolderOperation::Remove),
        OPERATION_CLEAR if allow_clear => Ok(RoleHolderOperation::Clear),
        _ => Err(illegal_argument(&format!(
            "invalid Role holder operation {operation}"
        ))),
    }
}

fn legacy_query(query: i32) -> binder::Result<LegacyRoleQuery> {
    match query {
        LEGACY_BROWSER => Ok(LegacyRoleQuery::Browser),
        LEGACY_SMS => Ok(LegacyRoleQuery::Sms),
        _ => Err(illegal_argument(&format!(
            "invalid legacy Role query {query}"
        ))),
    }
}

fn role_status(error: RoleServiceError) -> Status {
    match error {
        RoleServiceError::Original(error) =>
            native_binder_failure_sdk::callback_failure_to_status((*error).clone()),
        RoleServiceError::InvalidArgument(message) => {
            Status::new_exception_str(ExceptionCode::ILLEGAL_ARGUMENT, Some(message))
        }
        RoleServiceError::Security(message) => {
            Status::new_exception_str(ExceptionCode::SECURITY, Some(message))
        }
        RoleServiceError::Environment(message) | RoleServiceError::Owner(message) => {
            Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(message))
        }
    }
}

fn illegal_argument(message: &str) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_ARGUMENT, Some(message.to_owned()))
}

fn illegal_state(message: &str) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(message.to_owned()))
}

fn lock_result<'a, T>(mutex: &'a Mutex<T>, message: &str) -> binder::Result<MutexGuard<'a, T>> {
    mutex.lock().map_err(|_| illegal_state(message))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folded_wire_discriminants_reject_unknown_and_controller_clear() {
        assert_eq!(
            holder_operation(OPERATION_ADD, true).unwrap(),
            RoleHolderOperation::Add
        );
        assert_eq!(
            holder_operation(OPERATION_CLEAR, true).unwrap(),
            RoleHolderOperation::Clear
        );
        assert!(holder_operation(OPERATION_CLEAR, false).is_err());
        assert!(holder_operation(99, true).is_err());
        assert_eq!(legacy_query(LEGACY_SMS).unwrap(), LegacyRoleQuery::Sms);
        assert!(legacy_query(2).is_err());
    }

    #[test]
    fn folded_error_classes_map_to_binder_observable_categories() {
        assert_eq!(
            role_status(RoleServiceError::Security("denied".to_owned())).exception_code(),
            ExceptionCode::SECURITY
        );
        assert_eq!(
            role_status(RoleServiceError::InvalidArgument("bad".to_owned())).exception_code(),
            ExceptionCode::ILLEGAL_ARGUMENT
        );
        assert_eq!(
            role_status(RoleServiceError::Environment("down".to_owned())).exception_code(),
            ExceptionCode::ILLEGAL_STATE
        );
    }
}
