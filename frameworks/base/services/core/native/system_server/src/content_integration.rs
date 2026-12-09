// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Live owner projections for API-34 ContentService registration and notification.
//!
//! No provider/process/cache registry is mirrored here. Package queries use ContentService's
//! actual Context-cached ApplicationPackageManager; observer dispatch uses the live AMI and
//! original shared BackgroundThread Handler. SyncManager is not substituted by empty accounts.

#[cfg(native_services_image)]
use crate::native_activity_manager_service::ActivityManagerLocalServiceLease as ActivityManagerInternal;
#[cfg(not(native_services_image))]
use native_framework::native_activity_manager_internal_client::ActivityManagerInternal;
use crate::native_activity_manager_runtime::content_provider::ActivityManagerContentServiceProjection;
use crate::native_activity_manager_runtime::permission::ActivityManagerPermissionAuthority;
use crate::native_activity_manager_runtime::user_controller::UserControllerAuthority;
use native_framework::native_binder_process::BinderTransactionContext;
use native_framework::native_content_runtime::{ContentError, ContentUri};
use crate::native_content_service::ContentObserverDispatchAuthority;
use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerError, MessageOptions,
    TypedEventDispatcher, TypedHandler};
use crate::native_content_service::production_adapter::{
    ContentActivityManagerSource, ContentBinderCaller, ContentBinderIdentitySource,
    ContentCrossUserPermissionSource, ContentPackageSource,
    ContentUriGrantsSource, ContentUserSource,
};
use std::sync::Arc;

const INTERACT_ACROSS_USERS: &str = "android.permission.INTERACT_ACROSS_USERS";
const INTERACT_ACROSS_USERS_FULL: &str = "android.permission.INTERACT_ACROSS_USERS_FULL";

pub struct SystemServerContentBinderIdentity;

impl ContentBinderIdentitySource for SystemServerContentBinderIdentity {
    fn calling_identity(&self) -> Result<ContentBinderCaller, String> {
        let transaction = BinderTransactionContext::capture();
        Ok(ContentBinderCaller {
            pid: transaction.calling_pid(),
            uid: transaction.calling_uid(),
        })
    }
}

pub struct SystemServerContentUsers {
    users: Arc<UserControllerAuthority>,
}

impl SystemServerContentUsers {
    pub fn new(users: Arc<UserControllerAuthority>) -> Self {
        Self { users }
    }
}

impl ContentUserSource for SystemServerContentUsers {
    fn current_user_id(&self) -> Result<i32, String> {
        i32::try_from(self.users.current_user_id())
            .map_err(|_| "ActivityManager current user exceeds signed range".to_owned())
    }
}

pub struct SystemServerContentCrossUserPermissions {
    permissions: Arc<ActivityManagerPermissionAuthority>,
}

impl SystemServerContentCrossUserPermissions {
    pub fn new(permissions: Arc<ActivityManagerPermissionAuthority>) -> Self {
        Self { permissions }
    }

    fn check(&self, permission: &str, pid: i32, uid: u32) -> Result<bool, String> {
        self.permissions.check_permission(
            Some(permission),
            pid,
            i32::try_from(uid).map_err(|_| format!("Android UID {uid} exceeds signed range"))?,
        )
    }
}

impl ContentCrossUserPermissionSource for SystemServerContentCrossUserPermissions {
    fn has_interact_across_users_full(&self, pid: i32, uid: u32) -> Result<bool, String> {
        self.check(INTERACT_ACROSS_USERS_FULL, pid, uid)
    }

    fn has_interact_across_users(&self, pid: i32, uid: u32) -> Result<bool, String> {
        self.check(INTERACT_ACROSS_USERS, pid, uid)
    }
}

/// Queries the original UGM LocalService, retaining no grant state in ContentService.
pub struct SystemServerContentUriGrants {
    internal: Option<crate::native_uri_grants_internal_client::UriGrantsManagerInternal>,
}
impl SystemServerContentUriGrants {
    pub fn new() -> Self {
        Self { internal: crate::native_uri_grants_internal_client::UriGrantsManagerInternal::get() }
    }
}

impl ContentUriGrantsSource for SystemServerContentUriGrants {
    fn check_uri_permission(
        &self,
        uri: &ContentUri,
        user_id: i32,
        uid: u32,
        mode: u32,
    ) -> Result<bool, String> {
        self.internal.as_ref().ok_or_else(|| "UriGrantsManagerInternal is null".to_owned())?
            .check_uri_permission(uri, user_id, uid, mode).map_err(|error| error.to_string())
    }
}

pub struct SystemServerContentActivityManager {
    projection: ActivityManagerContentServiceProjection,
}

impl SystemServerContentActivityManager {
    pub fn new(projection: ActivityManagerContentServiceProjection) -> Self {
        Self { projection }
    }
}

impl ContentActivityManagerSource for SystemServerContentActivityManager {
    fn check_content_provider_access(
        &self,
        authority: &str,
        user_id: i32,
        caller: ContentBinderCaller,
    ) -> Result<Option<String>, CallbackFailure> {
        self.projection.check_content_provider_access(
            authority, user_id, caller.pid, caller.uid)
    }

    fn sync_exemption_for_caller(&self, calling_uid: u32) -> Result<i32, String> {
        // ContentService owns the exemption policy; this adapter only enters the existing
        // ActivityManagerInternal UID projection.  Keep the original i32 UID domain and let
        // the owner perform both proc-state/active queries under their own mProcLock scopes.
        Ok(crate::native_content_service::sync_exemption::for_caller(calling_uid as i32))
    }
}

pub struct SystemServerContentPackages {
    context: native_framework::native_activity_thread_runtime::NativeApplicationContext,
}

impl SystemServerContentPackages {
    pub fn new(context: native_framework::native_activity_thread_runtime::NativeApplicationContext) -> Self {
        Self { context }
    }
}

impl ContentPackageSource for SystemServerContentPackages {
    fn provider_package_name(
        &self,
        authority: &str,
        user_id: i32,
    ) -> Result<Option<String>, ContentError> {
        // getPackageManager is evaluated here, before clearCallingIdentity, not during Host
        // construction. The original APM applies component flags and RemoteException mapping.
        let package_manager = self.context.package_manager()
            .map_err(|error| ContentError::NotificationStatus(Arc::new(error)))?
            .ok_or_else(|| ContentError::NullPointer("Context PackageManager is null".to_owned()))?;
        package_manager.resolve_content_provider_as_user(Some(authority), 0, user_id)
            .map(|provider| provider.map(|provider| provider.packageName))
            .map_err(|error| ContentError::NotificationStatus(Arc::new(error)))
    }
}

type ObserverTask = Box<dyn FnOnce() -> Result<(), CallbackFailure> + Send>;

struct BackgroundObserverDispatcher;
impl TypedEventDispatcher<ObserverTask> for BackgroundObserverDispatcher {
    fn dispatch(&self, task: ObserverTask) {
        self.try_dispatch(task).expect("Content observer Runnable failed");
    }
    fn try_dispatch(&self, task: ObserverTask) -> Result<(), CallbackFailure> {
        task()
    }
}

/// ObserverCollector's original LocalServices query and BackgroundThread.postDelayed.
pub struct SystemServerContentObserverDispatch {
    handler: TypedHandler<ObserverTask>,
}
impl SystemServerContentObserverDispatch {
    pub fn new(background_handler: Handler) -> Self {
        Self { handler: background_handler.typed(Arc::new(BackgroundObserverDispatcher)) }
    }
}
impl ContentObserverDispatchAuthority for SystemServerContentObserverDispatch {
    fn uid_process_state(&self, uid: u32) -> Result<i32, ContentError> {
        let internal = ActivityManagerInternal::get()
            .ok_or_else(|| ContentError::NullPointer("ActivityManagerInternal is null".to_owned()))?;
        Ok(internal.uid_process_state(uid as i32))
    }
    fn post_delayed(&self, task: ObserverTask, delay_millis: u64) -> Result<(), ContentError> {
        match self.handler.send_delayed(task, delay_millis, MessageOptions::default()) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(error)) => Err(ContentError::Original(error)),
            Err(error) => Err(ContentError::Original(CallbackFailure::new(error))),
        }
    }
}
