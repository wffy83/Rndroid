// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 RoleService default-grant lifecycle on existing system-server shared threads.

#[cfg(native_framework_libcore)]
use crate::native_binder_process_owner as native_binder_process;
#[cfg(native_services_image)]
use native_framework::native_binder_process;

#[cfg(target_os = "android")]
use native_framework::native_role_controller_manager;

use super::{RoleHoldersChangedCallback, RoleUserStateRuntime};
#[cfg(target_os = "android")]
use native_framework::native_background_thread::BackgroundThread;
#[cfg(not(target_os = "android"))]
use native_background_thread::BackgroundThread;
use native_binder_process::BinderCallingIdentity;
use native_handler_runtime::{
    uptime_millis, CallbackFailure, CallbackToken, Handler, MessageOptions, ObjectToken,
    TypedEventDispatcher, TypedHandler,
};
use native_role_controller_manager::{RoleControllerManager, RoleControllerManagerCallback};
#[cfg(not(test))]
use crate::native_permission_foreground_thread::PermissionForegroundThread;
#[cfg(test)]
use native_handler_runtime::HandlerExecutor;
use crate::native_role_state::{LegacyRoleStateSource, RoleRecord, RolesFiles};
use std::collections::BTreeMap;
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

/// `RoleService.GRANT_DEFAULT_ROLES_INTERVAL_MILLIS`.
pub const GRANT_DEFAULT_ROLES_INTERVAL_MILLIS: u64 = 1_000;
/// Blocking limit used by `RoleService.onUserStarting()`.
pub const USER_STARTING_TIMEOUT_MILLIS: u64 = 30_000;
/// Signed all-users handle used by listener registration.
pub const USER_ALL: i32 = -1;
/// The one Role name consumed by DevicePolicy's managed-profile manifest-broadcast path.
///
/// This stays beside Role's authoritative runtime rather than becoming a DevicePolicy-owned
/// copy of Role state.  DevicePolicy enters its own scoped cleared-identity region before using
/// the corresponding local projection.
pub const ROLE_DEVICE_POLICY_MANAGEMENT: &str = "android.app.role.DEVICE_POLICY_MANAGEMENT";

/// Android 14's HOME Role queried by PackageManager's `DefaultAppProvider`.
pub const ROLE_HOME: &str = "android.app.role.HOME";

/// Android 14's system-only Role consumed by AppOpsPolicy for activity-recognition tags.
pub const ROLE_SYSTEM_ACTIVITY_RECOGNIZER: &str = "android.app.role.SYSTEM_ACTIVITY_RECOGNIZER";

const PER_USER_RANGE: u32 = 100_000;
const SHELL_UID: u32 = 2_000;
const SYSTEM_USER_ID: u32 = 0;
const LEGACY_BROWSER_TIMEOUT_MILLIS: u64 = 5_000;
const DISALLOW_DEBUGGING_FEATURES: &str = "no_debugging_features";
const INTERACT_ACROSS_USERS_FULL: &str = "android.permission.INTERACT_ACROSS_USERS_FULL";
const MANAGE_ROLE_HOLDERS: &str = "android.permission.MANAGE_ROLE_HOLDERS";
const MANAGE_DEFAULT_APPLICATIONS: &str = "android.permission.MANAGE_DEFAULT_APPLICATIONS";
const OBSERVE_ROLE_HOLDERS: &str = "android.permission.OBSERVE_ROLE_HOLDERS";
const BYPASS_ROLE_QUALIFICATION: &str = "android.permission.BYPASS_ROLE_QUALIFICATION";
const MANAGE_ROLES_FROM_CONTROLLER: &str =
    "com.android.permissioncontroller.permission.MANAGE_ROLES_FROM_CONTROLLER";
const SET_PREFERRED_APPLICATIONS: &str = "android.permission.SET_PREFERRED_APPLICATIONS";

/// Android Binder caller captured before Role clears calling identity.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RoleServiceCaller {
    /// Full Binder calling UID.
    pub uid: u32,
    /// Binder calling PID (`0` for a one-way transaction).
    pub pid: i32,
}

/// Package, User, AppOps, and Permission facts consumed by Role's Binder policy.
pub trait RoleServiceEnvironment: Send + Sync + 'static {
    /// `Context.checkCallingOrSelfPermission` through the AMS/Permission authority.
    fn has_permission(
        &self,
        caller: RoleServiceCaller,
        permission_name: &str,
    ) -> Result<bool, String>;

    /// `AppOpsManager.checkPackage`, including visibility and special UID names.
    fn check_package(
        &self,
        caller: RoleServiceCaller,
        package_uid: u32,
        package_name: &str,
    ) -> Result<bool, String>;

    /// `UserUtils.isUserExistent`, which uses the alive-user projection.
    fn user_exists(&self, user_id: u32) -> Result<bool, String>;

    /// Effective UserManager restriction used by UserUtils' shell cross-user gate.
    fn has_user_restriction(&self, user_id: u32, restriction: &str) -> Result<bool, String>;

    /// PackageManager's installed instant-app classification for one full UID.
    fn is_instant_app_uid(&self, uid: u32) -> Result<bool, String>;

    /// Caller-sensitive installed PackageManager query used by legacy SMS visibility.
    fn can_query_package(
        &self,
        caller: RoleServiceCaller,
        package_name: &str,
        user_id: u32,
    ) -> Result<bool, String>;
}

/// Folded Native error classes for Role's observable Binder failures.
#[derive(Clone, Debug)]
pub enum RoleServiceError {
    /// Android argument precondition failure.
    InvalidArgument(String),
    /// Android permission, package ownership, or shell restriction denial.
    Security(String),
    /// A required owner could not provide an authoritative decision.
    Environment(String),
    /// Role state/controller lifecycle rejected the operation.
    Owner(String),
    /// The same owner CF, without reclassification or recapture; opaque failures stay unknown.
    Original(Arc<CallbackFailure>),
}

impl PartialEq for RoleServiceError {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::InvalidArgument(a), Self::InvalidArgument(b))
            | (Self::Security(a), Self::Security(b))
            | (Self::Environment(a), Self::Environment(b))
            | (Self::Owner(a), Self::Owner(b)) => a == b,
            (Self::Original(a), Self::Original(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}
impl Eq for RoleServiceError {}

impl RoleServiceError {
    /// Returns the same original CF; Native diagnostics remain opaque, not Android exceptions.
    pub fn into_callback_failure(self) -> CallbackFailure {
        match self { Self::Original(error) => (*error).clone(), error => CallbackFailure::new(error) }
    }
    fn original(error: CallbackFailure) -> Self { Self::Original(Arc::new(error)) }
}
impl From<String> for RoleServiceError {
    fn from(message: String) -> Self { Self::Owner(message) }
}
impl From<std::io::Error> for RoleServiceError {
    fn from(error: std::io::Error) -> Self {
        Self::original(native_handler_runtime::callback_failure_from_io(error))
    }
}

impl fmt::Display for RoleServiceError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidArgument(message)
            | Self::Security(message)
            | Self::Environment(message)
            | Self::Owner(message) => formatter.write_str(message),
            Self::Original(error) => fmt::Display::fmt(error, formatter),
        }
    }
}

impl std::error::Error for RoleServiceError {}

/// Folded add/remove/clear operation accepted by Role's owner-specific Native surface.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RoleHolderOperation {
    /// Add one package holder.
    Add,
    /// Remove one package holder.
    Remove,
    /// Clear all holders through RoleController.
    Clear,
}

/// One owner-specific holder mutation, folded from the three Java facade methods.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RoleHolderMutationRequest<'a> {
    /// Requested add/remove/clear operation.
    pub operation: RoleHolderOperation,
    /// Android role name.
    pub role_name: &'a str,
    /// Required for add/remove and absent for clear.
    pub package_name: Option<&'a str>,
    /// API-34 `ManageHoldersFlags` bit field.
    pub flags: i32,
    /// Signed Android user ID.
    pub user_id: i32,
}

/// Legacy framework query whose special security/visibility behavior remains observable.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LegacyRoleQuery {
    /// PackageManager's legacy default-browser bridge.
    Browser,
    /// Telephony's legacy default-SMS bridge.
    Sms,
}

/// Single-use completion corresponding to Android's `RemoteCallback` result presence.
pub trait RoleResultCallback: Send + 'static {
    /// Completes with the RoleController success bit; callback transport failures are isolated.
    fn complete(self: Box<Self>, successful: bool);
}

impl<F> RoleResultCallback for F
where
    F: FnOnce(bool) + Send + 'static,
{
    fn complete(self: Box<Self>, successful: bool) {
        self(successful)
    }
}

/// Package-owned fingerprint source corresponding to `RoleServicePlatformHelper`.
pub trait RolePackageStateHashSource: Send + Sync + 'static {
    fn compute_package_state_hash(&self, user_id: u32) -> Result<String, String>;
}

impl<F> RolePackageStateHashSource for F
where
    F: Fn(u32) -> Result<String, String> + Send + Sync + 'static,
{
    fn compute_package_state_hash(&self, user_id: u32) -> Result<String, String> {
        self(user_id)
    }
}

/// Construction boundary for Role's per-user persistent authority.
pub trait RoleUserStateRuntimeFactory: Send + Sync + 'static {
    fn create(
        &self,
        user_id: u32,
        bypassing_role_qualification: bool,
        callback: Arc<dyn RoleHoldersChangedCallback>,
    ) -> Result<Arc<RoleUserStateRuntime>, String>;
}

/// Production construction of Role's per-user persistent state on the existing `android.bg`
/// Handler.
///
/// `RoleService` owns the Permission APEX state path. Production composition first constructs the
/// Role-owned legacy-file adapter from narrow Settings, Package, and resource facts, then passes
/// it here. This factory neither substitutes nor caches those authoritative reads.
pub struct NativeRoleUserStateRuntimeFactory {
    legacy_source: Arc<dyn LegacyRoleStateSource>,
    background_handler: Handler,
}

impl NativeRoleUserStateRuntimeFactory {
    /// Binds the factory to the process-shared `android.bg` `BackgroundThread` without owning it.
    pub fn new(
        legacy_source: Arc<dyn LegacyRoleStateSource>,
        background_thread: &BackgroundThread,
    ) -> Self {
        Self::new_on_handler(legacy_source, background_thread.handler())
    }

    /// Binds RoleUserState to the Handler that AMS already obtained from the process-shared
    /// `android.bg` owner.  The Role owner must not force or replace BackgroundThread itself.
    pub fn new_on_handler(
        legacy_source: Arc<dyn LegacyRoleStateSource>,
        background_handler: Handler,
    ) -> Self {
        Self {
            legacy_source,
            background_handler,
        }
    }
}

impl RoleUserStateRuntimeFactory for NativeRoleUserStateRuntimeFactory {
    fn create(
        &self,
        user_id: u32,
        bypassing_role_qualification: bool,
        callback: Arc<dyn RoleHoldersChangedCallback>,
    ) -> Result<Arc<RoleUserStateRuntime>, String> {
        RoleUserStateRuntime::load_on_handler(
            user_id,
            RolesFiles::for_user("/data/misc_de", user_id),
            self.legacy_source.as_ref(),
            bypassing_role_qualification,
            &self.background_handler,
            callback,
            super::WRITE_DELAY_MILLIS,
        )
        .map(Arc::new)
        .map_err(|error| error.to_string())
    }
}

impl<F> RoleUserStateRuntimeFactory for F
where
    F: Fn(
            u32,
            bool,
            Arc<dyn RoleHoldersChangedCallback>,
        ) -> Result<Arc<RoleUserStateRuntime>, String>
        + Send
        + Sync
        + 'static,
{
    fn create(
        &self,
        user_id: u32,
        bypassing_role_qualification: bool,
        callback: Arc<dyn RoleHoldersChangedCallback>,
    ) -> Result<Arc<RoleUserStateRuntime>, String> {
        self(user_id, bypassing_role_qualification, callback)
    }
}

/// One registered Role holder-change Binder-equivalent listener.
pub trait RoleHoldersChangedListener: Send + Sync + 'static {
    fn on_role_holders_changed(&self, role_name: &str, user_id: u32) -> Result<(), String>;
}

impl<F> RoleHoldersChangedListener for F
where
    F: Fn(&str, u32) -> Result<(), String> + Send + Sync + 'static,
{
    fn on_role_holders_changed(&self, role_name: &str, user_id: u32) -> Result<(), String> {
        self(role_name, user_id)
    }
}

/// Per-user connector construction boundary corresponding to `createContextAsUser()`.
pub trait RoleControllerManagerFactory: Send + Sync + 'static {
    fn create(&self, user_id: u32) -> Result<RoleControllerManager, CallbackFailure>;
}

impl<F> RoleControllerManagerFactory for F
where
    F: Fn(u32) -> Result<RoleControllerManager, CallbackFailure> + Send + Sync + 'static,
{
    fn create(&self, user_id: u32) -> Result<RoleControllerManager, CallbackFailure> {
        self(user_id)
    }
}

/// Completion failure corresponding to an exceptional `AndroidFuture<Void>` result.
#[derive(Clone, Debug)]
pub enum DefaultRoleGrantError {
    UserState(String),
    PackageStateHash(String),
    Controller(String),
    ControllerRejected,
    TimedOut,
    /// An exception before a valid future exists, retaining that producer's original object.
    Original(Arc<CallbackFailure>),
}

impl PartialEq for DefaultRoleGrantError {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::UserState(a), Self::UserState(b))
            | (Self::PackageStateHash(a), Self::PackageStateHash(b))
            | (Self::Controller(a), Self::Controller(b)) => a == b,
            (Self::ControllerRejected, Self::ControllerRejected) | (Self::TimedOut, Self::TimedOut) => true,
            (Self::Original(a), Self::Original(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}
impl Eq for DefaultRoleGrantError {}

impl fmt::Display for DefaultRoleGrantError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UserState(error) => write!(formatter, "Role user state is unavailable: {error}"),
            Self::PackageStateHash(error) => {
                write!(formatter, "Role package-state hash failed: {error}")
            }
            Self::Controller(error) => write!(formatter, "Role controller is unavailable: {error}"),
            Self::ControllerRejected => {
                formatter.write_str("Role controller rejected default grants")
            }
            Self::TimedOut => formatter.write_str("default Role grant wait timed out"),
            Self::Original(error) => fmt::Display::fmt(error, formatter),
        }
    }
}

impl std::error::Error for DefaultRoleGrantError {}

struct GrantCompletion {
    result: Mutex<Option<Result<(), DefaultRoleGrantError>>>,
    changed: Condvar,
}

impl GrantCompletion {
    fn pending() -> Arc<Self> {
        Arc::new(Self {
            result: Mutex::new(None),
            changed: Condvar::new(),
        })
    }

    fn completed(result: Result<(), DefaultRoleGrantError>) -> Arc<Self> {
        Arc::new(Self {
            result: Mutex::new(Some(result)),
            changed: Condvar::new(),
        })
    }

    fn complete(&self, result: Result<(), DefaultRoleGrantError>) {
        let mut current = lock_unpoisoned(&self.result);
        if current.is_none() {
            *current = Some(result);
            self.changed.notify_all();
        }
    }
}

/// Native `AndroidFuture<Void>` returned by RoleService's default-grant path.
#[derive(Clone)]
pub struct DefaultRoleGrantFuture {
    completion: Arc<GrantCompletion>,
}

impl DefaultRoleGrantFuture {
    fn completed(result: Result<(), DefaultRoleGrantError>) -> Self {
        Self {
            completion: GrantCompletion::completed(result),
        }
    }

    fn pending() -> Self {
        Self {
            completion: GrantCompletion::pending(),
        }
    }

    /// Waits without cancelling the underlying request when the caller times out.
    pub fn wait_timeout(&self, timeout: Duration) -> Result<(), DefaultRoleGrantError> {
        let deadline = Instant::now() + timeout;
        let mut result = lock_unpoisoned(&self.completion.result);
        loop {
            if let Some(result) = result.as_ref() {
                return result.clone();
            }
            let now = Instant::now();
            if now >= deadline {
                return Err(DefaultRoleGrantError::TimedOut);
            }
            let remaining = deadline.saturating_duration_since(now);
            let (next, wait) = self
                .completion
                .changed
                .wait_timeout(result, remaining)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            result = next;
            if wait.timed_out() && result.is_none() {
                return Err(DefaultRoleGrantError::TimedOut);
            }
        }
    }

    /// Whether the future already contains either a successful or exceptional result.
    pub fn is_complete(&self) -> bool {
        lock_unpoisoned(&self.completion.result).is_some()
    }
}

struct ThrottledGrant {
    callback_token: CallbackToken,
    scheduled_uptime_millis: u64,
    handler: Option<TypedHandler<u32>>,
}

#[derive(Clone)]
struct HolderChange {
    role_name: String,
    user_id: u32,
}

#[derive(Clone)]
struct ListenerRegistration {
    identity: u64,
    listener: Arc<dyn RoleHoldersChangedListener>,
}

#[derive(Default)]
struct RoleServiceState {
    user_states: BTreeMap<u32, Arc<RoleUserStateRuntime>>,
    controllers: BTreeMap<u32, RoleControllerManager>,
    throttled_grants: BTreeMap<u32, Arc<Mutex<ThrottledGrant>>>,
    listeners: BTreeMap<i32, Vec<ListenerRegistration>>,
    bypassing_role_qualification: bool,
}

struct RoleServiceShared {
    state: Mutex<RoleServiceState>,
    shutdown: AtomicBool,
    package_hash_source: Arc<dyn RolePackageStateHashSource>,
    user_state_factory: Arc<dyn RoleUserStateRuntimeFactory>,
    controller_factory: Arc<dyn RoleControllerManagerFactory>,
    holders_changed_callback: Arc<dyn RoleHoldersChangedCallback>,
    listener_handler: Option<TypedHandler<HolderChange>>,
    listener_owner_token: ObjectToken,
}

impl RoleServiceShared {
    fn user_state(&self, user_id: u32) -> Result<Arc<RoleUserStateRuntime>, DefaultRoleGrantError> {
        self.ensure_running()?;
        let mut state = lock_unpoisoned(&self.state);
        self.ensure_running()?;
        if let Some(user_state) = state.user_states.get(&user_id) {
            return Ok(Arc::clone(user_state));
        }
        let user_state = self
            .user_state_factory
            .create(
                user_id,
                state.bypassing_role_qualification,
                Arc::clone(&self.holders_changed_callback),
            )
            .map_err(DefaultRoleGrantError::UserState)?;
        state.user_states.insert(user_id, Arc::clone(&user_state));
        Ok(user_state)
    }

    fn controller(&self, user_id: u32) -> Result<RoleControllerManager, DefaultRoleGrantError> {
        self.ensure_running()?;
        let mut state = lock_unpoisoned(&self.state);
        self.ensure_running()?;
        if let Some(controller) = state.controllers.get(&user_id) {
            return Ok(controller.clone());
        }
        let controller = self
            .controller_factory
            .create(user_id)
            .map_err(|error| DefaultRoleGrantError::Original(Arc::new(error)))?;
        state.controllers.insert(user_id, controller.clone());
        Ok(controller)
    }

    fn maybe_grant_default_roles(&self, user_id: u32) -> Result<DefaultRoleGrantFuture, CallbackFailure> {
        if let Err(error) = self.ensure_running() {
            return Ok(DefaultRoleGrantFuture::completed(Err(error)));
        }
        // AOSP creates/loads RoleUserState before computing the Package-owned fingerprint.
        let user_state = match self.user_state(user_id) {
            Ok(user_state) => user_state,
            Err(error) => return Ok(DefaultRoleGrantFuture::completed(Err(error))),
        };
        let old_packages_hash = user_state.packages_hash();
        let new_packages_hash = match self.package_hash_source.compute_package_state_hash(user_id) {
            Ok(hash) => hash,
            Err(error) => {
                return Ok(DefaultRoleGrantFuture::completed(Err(
                    DefaultRoleGrantError::PackageStateHash(error),
                )))
            }
        };
        if old_packages_hash.as_deref() == Some(new_packages_hash.as_str()) {
            return Ok(DefaultRoleGrantFuture::completed(Ok(())));
        }
        // The future exists before the original getOrCreateController expression. A
        // constructor exception still leaves this method, rather than becoming that future.
        let future = DefaultRoleGrantFuture::pending();
        let controller = match self.controller(user_id) {
            Ok(controller) => controller,
            Err(DefaultRoleGrantError::Original(error)) => return Err((*error).clone()),
            Err(error) => return Ok(DefaultRoleGrantFuture::completed(Err(error))),
        };
        let completion = Arc::clone(&future.completion);
        // Preserve argument evaluation after the manager getter. Null remains a nullable
        // callback executor; it does not become a direct executor or an early exception.
        #[cfg(not(test))]
        let executor = PermissionForegroundThread::get_executor()
            .map_err(native_handler_runtime::callback_failure_from_io)?;
        #[cfg(test)]
        let executor = self.listener_handler.as_ref()
            .map(|handler| HandlerExecutor::new(handler.handler()));
        controller.grant_default_roles(
            executor,
            Box::new(move |successful| {
                if successful {
                    user_state.set_packages_hash(Some(new_packages_hash));
                    completion.complete(Ok(()));
                } else {
                    completion.complete(Err(DefaultRoleGrantError::ControllerRejected));
                }
            }) as Box<dyn RoleControllerManagerCallback>,
        );
        Ok(future)
    }

    fn notify_role_holders_changed(&self, change: HolderChange) {
        if self.shutdown.load(Ordering::Acquire) {
            return;
        }
        // Keep the two RemoteCallbackList broadcasts separate.  RoleService first obtains and
        // broadcasts the concrete-user list, then obtains and broadcasts USER_ALL.  In
        // particular, a concrete-user callback may register or remove a USER_ALL listener
        // before that second lookup; taking both snapshots up front would silently change that
        // observable ordering.
        self.notify_role_holders_changed_for_list(
            change.user_id as i32,
            &change.role_name,
            change.user_id,
        );
        self.notify_role_holders_changed_for_list(USER_ALL, &change.role_name, change.user_id);
    }

    fn notify_role_holders_changed_for_list(
        &self,
        listener_user_id: i32,
        role_name: &str,
        changed_user_id: u32,
    ) {
        let listeners = {
            let state = lock_unpoisoned(&self.state);
            state
                .listeners
                .get(&listener_user_id)
                .cloned()
                .unwrap_or_default()
        };
        for registration in listeners {
            let _ = registration
                .listener
                .on_role_holders_changed(role_name, changed_user_id);
        }
    }

    fn ensure_running(&self) -> Result<(), DefaultRoleGrantError> {
        if self.shutdown.load(Ordering::Acquire) {
            Err(DefaultRoleGrantError::UserState(
                "Role service has shut down".to_owned(),
            ))
        } else {
            Ok(())
        }
    }
}

struct ServiceHoldersChangedCallback {
    shared: Weak<RoleServiceShared>,
}

impl RoleHoldersChangedCallback for ServiceHoldersChangedCallback {
    fn on_role_holders_changed(&self, role_name: &str, user_id: u32) -> Result<(), CallbackFailure> {
        let Some(shared) = self.shared.upgrade() else {
            return Ok(());
        };
        // AOSP RoleService.onRoleHoldersChanged always posts to ForegroundThread.
        let handler = shared.listener_handler.as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let result = handler.send(
            HolderChange {
                role_name: role_name.to_owned(),
                user_id,
            },
            MessageOptions {
                object_token: Some(shared.listener_owner_token),
                ..MessageOptions::default()
            },
        );
        ignore_post_false(result)
    }
}

struct ListenerDispatcher {
    shared: Weak<RoleServiceShared>,
}

impl TypedEventDispatcher<HolderChange> for ListenerDispatcher {
    fn dispatch(&self, change: HolderChange) {
        if let Some(shared) = self.shared.upgrade() {
            shared.notify_role_holders_changed(change);
        }
    }
}

struct GrantDispatcher {
    shared: Weak<RoleServiceShared>,
}

impl TypedEventDispatcher<u32> for GrantDispatcher {
    fn dispatch(&self, user_id: u32) {
        self.try_dispatch(user_id).expect("Role grant callback failed");
    }
    fn try_dispatch(&self, user_id: u32) -> Result<(), CallbackFailure> {
        if let Some(shared) = self.shared.upgrade() {
            // `ThrottledRunnable` intentionally ignores the returned AndroidFuture.
            let _future = shared.maybe_grant_default_roles(user_id)?;
        }
        Ok(())
    }
}

fn ignore_post_false(result: Result<(), native_handler_runtime::HandlerError>)
    -> Result<(), CallbackFailure> {
    match result {
        Ok(()) | Err(native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
        Err(native_handler_runtime::HandlerError::CallbackFailed(error)) => Err(error),
        Err(error) => Err(CallbackFailure::new(error)),
    }
}

/// RoleService owner state for default grants and per-user lifecycle.
#[derive(Clone)]
pub struct RoleServiceRuntime {
    shared: Arc<RoleServiceShared>,
    grant_interval_millis: u64,
}

/// Role's local, in-process snapshot surface corresponding to `RoleManagerLocal`.
///
/// The ordered records are the Native representation of Android's copied
/// `Map<String, Set<String>>`; callers receive no mutable Role state or owner lock.
#[derive(Clone)]
pub struct RoleManagerLocal {
    runtime: RoleServiceRuntime,
}

impl RoleManagerLocal {
    /// Returns a fresh, user-scoped snapshot, creating that user's Role state when required.
    pub fn get_roles_and_holders(
        &self,
        user_id: u32,
    ) -> Result<Vec<RoleRecord>, DefaultRoleGrantError> {
        self.runtime.shared.ensure_running()?;
        self.runtime
            .shared
            .user_state(user_id)
            .map(|state| state.roles_and_holders())
    }
}

/// Role's narrow in-process view used by DevicePolicy for its management-role holder.
///
/// Android's `RoleManagerLocal` is installed by `RoleService` during construction, before the
/// `role` Binder is published.  This projection keeps that same in-process ownership boundary:
/// it reaches the one live `RoleServiceAuthority`, never ServiceManager or Role's Binder, and
/// retains no snapshot or cache of role membership.
///
/// This trusted local edge does not clear or restore Binder identity. The profile-broadcast caller
/// owns its scoped clear/restore sequence; the package-removal preflight is already an internal
/// system-server decision and performs no synthetic Binder permission check here.
#[derive(Clone)]
pub struct DevicePolicyManagementRoleLocalProjection {
    authority: RoleServiceAuthority,
}

impl DevicePolicyManagementRoleLocalProjection {
    /// Returns the first holder of one Role for one concrete Android user.
    ///
    /// This is the narrow live equivalent of `getRoleHoldersAsUser(...).get(0)`: it preserves
    /// `ArraySet` order, lazily restores the same per-user `RoleUserState`, and propagates owner
    /// failures.  It intentionally has no user-unlock gate because API-34 Role state lives in the
    /// Permission APEX device-protected directory and is available during user start.
    pub fn first_holder(&self, role_name: &str, user_id: i32) -> Result<Option<String>, String> {
        self.authority.first_holder(role_name, user_id)
    }

    /// Returns the first `ArraySet` holder for one concrete Android user in Role's stored order.
    ///
    /// As with `RoleManagerLocal.getRolesAndHolders`, querying a user lazily restores that user's
    /// `RoleUserState`; an unavailable state is a real owner failure rather than an invented
    /// empty holder list.  Negative/sentinel user handles are not valid for this exact DPM path.
    pub fn device_policy_management_role_holder_after_identity_clear(
        &self,
        user_id: i32,
    ) -> Result<Option<String>, String> {
        self.first_holder(ROLE_DEVICE_POLICY_MANAGEMENT, user_id)
    }
}

/// Role's narrow in-process HOME-holder view for PackageManager's `DefaultAppProvider`.
///
/// This object retains the one live [`RoleServiceAuthority`] and no holder cache or copied Role
/// state. Package owns the profile-parent mapping and the scoped Binder identity clear around its
/// `DefaultAppProvider` call; this trusted Role-local edge performs neither operation again.
#[derive(Clone)]
pub struct DefaultHomeRoleLocalProjection {
    authority: RoleServiceAuthority,
}

impl DefaultHomeRoleLocalProjection {
    /// Returns the first HOME holder for one concrete user after Package cleared Binder identity.
    ///
    /// Each call validates the user through Role's real User authority, lazily restores the same
    /// `RoleUserState`, and preserves its `ArraySet` order. Missing users or holders return
    /// `None`; invalid handles and owner failures are propagated rather than cached as absence.
    pub fn default_home_package_after_identity_clear(
        &self,
        user_id: i32,
    ) -> Result<Option<String>, String> {
        self.authority.first_holder(ROLE_HOME, user_id)
    }
}

/// Role's narrow, live in-process view of the system activity-recognizer Role.
///
/// API-34 `AppOpsPolicy` reads this exact system-user Role through
/// `RoleManager.getRoleHolders()`. This projection retains that ownership boundary without
/// depending on AppOps: every call reaches the one live `RoleUserState`, lazily restores it as
/// `RoleService.getOrCreateUserState()` does, and returns a fresh ordered `ArraySet` copy.
#[derive(Clone)]
pub struct SystemActivityRecognizerRoleLocalProjection {
    runtime: RoleServiceRuntime,
}

impl SystemActivityRecognizerRoleLocalProjection {
    /// Returns all current system-user activity-recognizer holders in stored `ArraySet` order.
    ///
    /// An unavailable Role and a Role with no holders both have AOSP's empty-list result. A
    /// `roles.xml` recovery or legacy-state failure remains an owner error rather than becoming
    /// an invented empty list. The returned vector is a one-call copy; this projection retains no
    /// holder cache or secondary Role state.
    pub fn system_activity_recognizer_holders(&self) -> Result<Vec<String>, String> {
        self.runtime
            .shared
            .ensure_running()
            .map_err(|error| error.to_string())?;
        self.runtime
            .shared
            .user_state(SYSTEM_USER_ID)
            .map_err(|error| error.to_string())
            .map(|state| {
                state
                    .role_holders(ROLE_SYSTEM_ACTIVITY_RECOGNIZER)
                    .unwrap_or_default()
            })
    }
}

impl RoleServiceRuntime {
    /// Attaches RoleService to Permission's ForegroundThread and SystemServer's main Handler.
    /// The controller factory must create each connector with those same handler identities.
    pub fn new(
        package_hash_source: Arc<dyn RolePackageStateHashSource>,
        user_state_factory: Arc<dyn RoleUserStateRuntimeFactory>,
        controller_factory: Arc<dyn RoleControllerManagerFactory>,
        foreground_handler: Option<&Handler>,
    ) -> Self {
        Self::new_with_interval(
            package_hash_source,
            user_state_factory,
            controller_factory,
            foreground_handler,
            GRANT_DEFAULT_ROLES_INTERVAL_MILLIS,
        )
    }

    fn new_with_interval(
        package_hash_source: Arc<dyn RolePackageStateHashSource>,
        user_state_factory: Arc<dyn RoleUserStateRuntimeFactory>,
        controller_factory: Arc<dyn RoleControllerManagerFactory>,
        foreground_handler: Option<&Handler>,
        grant_interval_millis: u64,
    ) -> Self {
        let shared = Arc::new_cyclic(|weak| RoleServiceShared {
            state: Mutex::new(RoleServiceState::default()),
            shutdown: AtomicBool::new(false),
            package_hash_source,
            user_state_factory,
            controller_factory,
            holders_changed_callback: Arc::new(ServiceHoldersChangedCallback {
                shared: weak.clone(),
            }),
            listener_handler: foreground_handler.map(|handler| handler.typed(Arc::new(ListenerDispatcher {
                shared: weak.clone(),
            }))),
            listener_owner_token: ObjectToken::new(),
        });
        Self {
            shared,
            grant_interval_millis,
        }
    }

    /// Runs the internal grant decision on the calling thread and returns its future.
    pub fn maybe_grant_default_roles(&self, user_id: u32) -> Result<DefaultRoleGrantFuture, CallbackFailure> {
        self.shared.maybe_grant_default_roles(user_id)
    }

    /// Rejects new Role work once the system-server host has begun its owner-local teardown.
    pub fn ensure_running(&self) -> Result<(), String> {
        self.shared
            .ensure_running()
            .map_err(|error| error.to_string())
    }

    /// Releases only Role-owned in-memory registrations and queued callbacks.
    ///
    /// `RoleService` has no independent Java service thread and no shutdown-time `roles.xml`
    /// deletion. Keep the backing files intact for the next process lifetime, retain the static
    /// RoleController connector semantics until process exit, and never quit the shared
    /// ForegroundThread or `android.bg` loopers.
    pub fn shutdown(&self) {
        if self.shared.shutdown.swap(true, Ordering::AcqRel) {
            return;
        }
        let grant_callbacks = {
            let mut state = lock_unpoisoned(&self.shared.state);
            let tokens = state
                .throttled_grants
                .values()
                .map(|grant| { let grant = lock_unpoisoned(grant);
                    (grant.handler.clone(), grant.callback_token) })
                .collect::<Vec<_>>();
            state.throttled_grants.clear();
            state.listeners.clear();
            state.controllers.clear();
            state.user_states.clear();
            tokens
        };
        for (handler, callback_token) in grant_callbacks {
            if let Some(handler) = handler {
                let _ = handler.handler().remove_callbacks(callback_token, None);
            }
        }
        if let Some(handler) = &self.shared.listener_handler {
            let _ = handler.handler()
                .remove_callbacks_and_messages(Some(self.shared.listener_owner_token));
        }
    }

    /// Returns the Role-owned local surface for registration by the eventual system-server host.
    pub fn local_manager(&self) -> RoleManagerLocal {
        RoleManagerLocal {
            runtime: self.clone(),
        }
    }

    /// Returns Role's system-user-only source for AppOpsPolicy integration.
    ///
    /// The production composition supplies the publication gate. This factory only retains the
    /// existing live Role runtime; it neither reads nor snapshots holder state.
    pub fn system_activity_recognizer_local_projection(
        &self,
    ) -> SystemActivityRecognizerRoleLocalProjection {
        SystemActivityRecognizerRoleLocalProjection {
            runtime: self.clone(),
        }
    }

    /// Registers one stable listener identity for an exact user or `USER_ALL`.
    /// Binder transports allocate a fresh identity when RemoteCallbackList-style replacement is
    /// required; an accidental duplicate internal identity is rejected here.
    pub fn add_role_holders_changed_listener(
        &self,
        user_id: i32,
        identity: u64,
        listener: Arc<dyn RoleHoldersChangedListener>,
    ) -> bool {
        if self.shared.ensure_running().is_err() {
            return false;
        }
        let mut state = lock_unpoisoned(&self.shared.state);
        if self.shared.ensure_running().is_err() {
            return false;
        }
        let listeners = state.listeners.entry(user_id).or_default();
        if listeners
            .iter()
            .any(|registration| registration.identity == identity)
        {
            return false;
        }
        listeners.push(ListenerRegistration { identity, listener });
        true
    }

    /// Unregisters one listener identity from an exact user or `USER_ALL` list.
    pub fn remove_role_holders_changed_listener(&self, user_id: i32, identity: u64) -> bool {
        if self.shared.ensure_running().is_err() {
            return false;
        }
        let mut state = lock_unpoisoned(&self.shared.state);
        if self.shared.ensure_running().is_err() {
            return false;
        }
        let Some(listeners) = state.listeners.get_mut(&user_id) else {
            return false;
        };
        let previous_len = listeners.len();
        listeners.retain(|registration| registration.identity != identity);
        listeners.len() != previous_len
    }

    /// Main-thread user-start hook. Timeout only ends the wait; it does not cancel the grant.
    pub fn on_user_starting(&self, user_id: u32) -> Result<(), DefaultRoleGrantError> {
        self.maybe_grant_default_roles(user_id)
            .map_err(|error| DefaultRoleGrantError::Original(Arc::new(error)))?
            .wait_timeout(Duration::from_millis(USER_STARTING_TIMEOUT_MILLIS))
    }

    /// Schedules the package-change path with AOSP `ThrottledRunnable` semantics.
    pub fn maybe_grant_default_roles_async(&self, user_id: u32) -> Result<(), CallbackFailure> {
        if self.shared.ensure_running().is_err() {
            return Ok(());
        }
        let runnable = {
            let mut state = lock_unpoisoned(&self.shared.state);
            if self.shared.ensure_running().is_err() {
                return Ok(());
            }
            if let Some(runnable) = state.throttled_grants.get(&user_id) {
                runnable.clone()
            } else {
                // Like new ThrottledRunnable, merely store the nullable Handler. The
                // map entry is committed before run/hasCallbacks outside Role's mLock.
                #[cfg(not(test))]
                let handler = PermissionForegroundThread::get_handler()
                    .map_err(native_handler_runtime::callback_failure_from_io)?;
                #[cfg(test)]
                let handler = self.shared.listener_handler.as_ref().map(|handler| handler.handler().clone());
                let handler = handler.map(|handler| handler.typed(Arc::new(GrantDispatcher {
                    shared: Arc::downgrade(&self.shared),
                })));
                let runnable = Arc::new(Mutex::new(ThrottledGrant {
                    callback_token: CallbackToken::new(),
                    scheduled_uptime_millis: 0,
                    handler,
                }));
                state.throttled_grants.insert(user_id, runnable.clone());
                runnable
            }
        };
        // This is ThrottledRunnable.mLock, not RoleService.mLock. Null fails only at
        // mHandler.hasCallbacks, after the original runnable publication prefix.
        let mut throttled = lock_unpoisoned(&runnable);
        let handler = throttled.handler.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let callback_token = throttled.callback_token;
        if handler.handler().has_callback(callback_token, None) { return Ok(()); }
        let current_uptime_millis = uptime_millis();
        if throttled.scheduled_uptime_millis == 0
            || current_uptime_millis
                > throttled
                    .scheduled_uptime_millis
                    .saturating_add(self.grant_interval_millis)
        {
            throttled.scheduled_uptime_millis = current_uptime_millis;
        } else {
            throttled.scheduled_uptime_millis = throttled
                .scheduled_uptime_millis
                .saturating_add(self.grant_interval_millis);
        }
        let scheduled_uptime_millis = throttled.scheduled_uptime_millis;
        // Like Handler.postAtTime in ThrottledRunnable, queue rejection is deliberately ignored.
        let result = handler.send_at_time(
            user_id,
            scheduled_uptime_millis,
            MessageOptions {
                callback_token: Some(callback_token),
                ..MessageOptions::default()
            },
        );
        ignore_post_false(result)
    }

    /// Removes the same per-user maps and persistent Role state as ACTION_USER_REMOVED.
    pub fn remove_user(&self, user_id: u32) {
        if self.shared.ensure_running().is_err() {
            return;
        }
        let user_state = {
            let mut state = lock_unpoisoned(&self.shared.state);
            if self.shared.ensure_running().is_err() {
                return;
            }
            state.throttled_grants.remove(&user_id);
            state.listeners.remove(&(user_id as i32));
            state.controllers.remove(&user_id);
            state.user_states.remove(&user_id)
        };
        if let Some(user_state) = user_state {
            let _ = user_state.destroy();
        }
    }
}

/// Complete RoleService Binder policy over the Role-owned runtime and injected real owners.
#[derive(Clone)]
pub struct RoleServiceAuthority {
    runtime: RoleServiceRuntime,
    environment: Arc<dyn RoleServiceEnvironment>,
}

impl RoleServiceAuthority {
    /// Creates the unpublished authority. Construction adds no thread or executor.
    pub fn new(runtime: RoleServiceRuntime, environment: Arc<dyn RoleServiceEnvironment>) -> Self {
        Self {
            runtime,
            environment,
        }
    }

    /// Returns Role's narrow local DevicePolicy projection for system-server composition.
    ///
    /// The production composition supplies its publication readiness gate separately, because
    /// LocalManager installation is a host action that occurs after this authority is
    /// constructed.
    pub fn device_policy_management_local_projection(
        &self,
    ) -> DevicePolicyManagementRoleLocalProjection {
        DevicePolicyManagementRoleLocalProjection {
            authority: self.clone(),
        }
    }

    /// Returns Role's narrow live HOME-holder projection for PackageManager composition.
    pub fn default_home_local_projection(&self) -> DefaultHomeRoleLocalProjection {
        DefaultHomeRoleLocalProjection {
            authority: self.clone(),
        }
    }

    /// Trusted local counterpart of DPM's `getRoleHoldersAsUser` reads.
    ///
    /// The local edge is attached only to DevicePolicy by the final system-server composition and
    /// therefore does not repeat public Binder cross-user or `MANAGE_ROLE_HOLDERS` checks. It must
    /// still retain Role's real user-exists decision: an absent user returns no holder and must not
    /// cause a synthetic `RoleUserState` to be restored. The first returned package retains
    /// `RoleUserState`'s `ArraySet` order.
    fn first_holder(&self, role_name: &str, user_id: i32) -> Result<Option<String>, String> {
        require_non_empty(role_name, "roleName").map_err(|error| error.to_string())?;
        let user_id = signed_user_id(user_id).map_err(|error| error.to_string())?;
        if !self
            .user_exists(user_id)
            .map_err(|error| error.to_string())?
        {
            return Ok(None);
        }
        Ok(self
            .user_state(user_id)
            .map_err(|error| error.to_string())?
            .first_role_holder(role_name))
    }

    /// API-34 `IRoleManager.isRoleAvailable`.
    pub fn is_role_available(
        &self,
        caller: RoleServiceCaller,
        role_name: &str,
    ) -> Result<bool, RoleServiceError> {
        require_non_empty(role_name, "roleName")?;
        Ok(self
            .user_state(caller_user_id(caller))?
            .is_role_available(role_name))
    }

    /// API-34 `IRoleManager.isRoleHeld`, including AppOps checkPackage-first ordering.
    pub fn is_role_held(
        &self,
        caller: RoleServiceCaller,
        role_name: &str,
        package_name: &str,
    ) -> Result<bool, RoleServiceError> {
        if !self
            .environment
            .check_package(caller, caller.uid, package_name)
            .map_err(RoleServiceError::Environment)?
        {
            return Err(RoleServiceError::Security(format!(
                "UID {} does not own visible package {package_name:?}",
                caller.uid
            )));
        }
        require_non_empty(role_name, "roleName")?;
        require_non_empty(package_name, "packageName")?;
        Ok(self
            .user_state(caller_user_id(caller))?
            .role_holders(role_name)
            .map_or(false, |holders| {
                holders.iter().any(|holder| holder == package_name)
            }))
    }

    /// API-34 holder query after cross-user, existence, and MANAGE_ROLE_HOLDERS gates.
    pub fn role_holders(
        &self,
        caller: RoleServiceCaller,
        role_name: &str,
        user_id: i32,
    ) -> Result<Vec<String>, RoleServiceError> {
        let user_id = self.enforce_cross_user(caller, user_id, false, "getRoleHoldersAsUser")?;
        if !self.user_exists(user_id)? {
            return Ok(Vec::new());
        }
        self.enforce_permission(caller, MANAGE_ROLE_HOLDERS, "getRoleHoldersAsUser")?;
        require_non_empty(role_name, "roleName")?;
        Ok(self
            .user_state(user_id)?
            .role_holders(role_name)
            .unwrap_or_default())
    }

    /// Folded add/remove/clear holder mutation with Android's asynchronous result contract.
    pub fn mutate_role_holders(
        &self,
        caller: RoleServiceCaller,
        request: RoleHolderMutationRequest<'_>,
        callback: Box<dyn RoleResultCallback>,
    ) -> Result<(), RoleServiceError> {
        let operation_name = match request.operation {
            RoleHolderOperation::Add => "addRoleHolderAsUser",
            RoleHolderOperation::Remove => "removeRoleHolderAsUser",
            RoleHolderOperation::Clear => "clearRoleHoldersAsUser",
        };
        let user_id = self.enforce_cross_user(caller, request.user_id, false, operation_name)?;
        if !self.user_exists(user_id)? {
            // AOSP returns from the Binder method without completing RemoteCallback.
            return Ok(());
        }
        self.enforce_permission(caller, MANAGE_ROLE_HOLDERS, operation_name)?;
        require_non_empty(request.role_name, "roleName")?;
        if !matches!(request.operation, RoleHolderOperation::Clear) {
            require_non_empty(
                request.package_name.ok_or_else(|| {
                    RoleServiceError::InvalidArgument("packageName cannot be null".to_owned())
                })?,
                "packageName",
            )?;
        }
        let controller = self.controller(user_id)?;
        let completion = Box::new(move |successful| callback.complete(successful))
            as Box<dyn RoleControllerManagerCallback>;
        match request.operation {
            RoleHolderOperation::Add => controller.add_role_holder(
                request.role_name,
                request.package_name.expect("validated add package"),
                request.flags,
                completion,
            ),
            RoleHolderOperation::Remove => controller.remove_role_holder(
                request.role_name,
                request.package_name.expect("validated remove package"),
                request.flags,
                completion,
            ),
            RoleHolderOperation::Clear => {
                controller.clear_role_holders(request.role_name, request.flags, completion)
            }
        }
        Ok(())
    }

    /// API-34 default-application query, preserving the first ArraySet holder.
    pub fn default_application(
        &self,
        caller: RoleServiceCaller,
        role_name: &str,
        user_id: i32,
    ) -> Result<Option<String>, RoleServiceError> {
        let user_id =
            self.enforce_cross_user(caller, user_id, false, "getDefaultApplicationAsUser")?;
        if !self.user_exists(user_id)? {
            return Ok(None);
        }
        self.enforce_permission(
            caller,
            MANAGE_DEFAULT_APPLICATIONS,
            "getDefaultApplicationAsUser",
        )?;
        require_default_application_role(role_name)?;
        Ok(self
            .user_state(user_id)?
            .role_holders(role_name)
            .and_then(|holders| holders.into_iter().next()))
    }

    /// API-34 default-application mutation through the per-user RoleController connector.
    pub fn set_default_application(
        &self,
        caller: RoleServiceCaller,
        role_name: &str,
        package_name: Option<&str>,
        flags: i32,
        user_id: i32,
        callback: Box<dyn RoleResultCallback>,
    ) -> Result<(), RoleServiceError> {
        let user_id =
            self.enforce_cross_user(caller, user_id, false, "setDefaultApplicationAsUser")?;
        if !self.user_exists(user_id)? {
            return Ok(());
        }
        self.enforce_permission(
            caller,
            MANAGE_DEFAULT_APPLICATIONS,
            "setDefaultApplicationAsUser",
        )?;
        require_default_application_role(role_name)?;
        let controller = self.controller(user_id)?;
        let completion = Box::new(move |successful| callback.complete(successful))
            as Box<dyn RoleControllerManagerCallback>;
        if let Some(package_name) = package_name {
            // AOSP deliberately leaves empty-package validation to RoleController on this path.
            controller.add_role_holder(role_name, package_name, flags, completion);
        } else {
            controller.clear_role_holders(role_name, flags, completion);
        }
        Ok(())
    }

    /// Registers one listener after UserUtils and OBSERVE_ROLE_HOLDERS checks.
    pub fn add_listener(
        &self,
        caller: RoleServiceCaller,
        user_id: i32,
        identity: u64,
        listener: Arc<dyn RoleHoldersChangedListener>,
    ) -> Result<bool, RoleServiceError> {
        if !self.validate_listener_access(caller, user_id, true)? {
            return Ok(false);
        }
        Ok(self.add_listener_after_validation(user_id, identity, listener))
    }

    /// Unregisters one listener. An absent per-user callback list remains an owner failure,
    /// matching Android 14 RoleService's observable null-list dereference after validation.
    pub fn remove_listener(
        &self,
        caller: RoleServiceCaller,
        user_id: i32,
        identity: u64,
    ) -> Result<bool, RoleServiceError> {
        if !self.validate_listener_access(caller, user_id, false)? {
            return Ok(false);
        }
        self.remove_listener_after_validation(user_id, identity)
    }

    /// Runs RoleService's listener security/existence prelude before Binder death registration.
    /// `Ok(false)` is the Android early return for a nonexistent concrete user.
    pub fn validate_listener_access(
        &self,
        caller: RoleServiceCaller,
        user_id: i32,
        adding: bool,
    ) -> Result<bool, RoleServiceError> {
        let operation = if adding {
            "addOnRoleHoldersChangedListenerAsUser"
        } else {
            "removeOnRoleHoldersChangedListenerAsUser"
        };
        let checked_user = self.enforce_cross_user(caller, user_id, true, operation)?;
        if user_id != USER_ALL && !self.user_exists(checked_user)? {
            return Ok(false);
        }
        self.enforce_permission(caller, OBSERVE_ROLE_HOLDERS, operation)?;
        Ok(true)
    }

    /// Installs a listener after [`Self::validate_listener_access`] and before publication returns.
    pub fn add_listener_after_validation(
        &self,
        user_id: i32,
        identity: u64,
        listener: Arc<dyn RoleHoldersChangedListener>,
    ) -> bool {
        self.runtime
            .add_role_holders_changed_listener(user_id, identity, listener)
    }

    /// Removes a listener after validation, retaining Android 14's absent-list failure.
    pub fn remove_listener_after_validation(
        &self,
        user_id: i32,
        identity: u64,
    ) -> Result<bool, RoleServiceError> {
        let mut state = lock_unpoisoned(&self.runtime.shared.state);
        let listeners = state.listeners.get_mut(&user_id).ok_or_else(|| {
            RoleServiceError::Owner(format!(
                "Role listener list for user {user_id} does not exist"
            ))
        })?;
        let previous_len = listeners.len();
        listeners.retain(|registration| registration.identity != identity);
        let removed = listeners.len() != previous_len;
        Ok(removed)
    }

    /// RemoteCallbackList-style binder-death cleanup without re-running caller authorization.
    pub fn listener_died(&self, user_id: i32, identity: u64) {
        let _ = self
            .runtime
            .remove_role_holders_changed_listener(user_id, identity);
    }

    /// MANAGE_ROLE_HOLDERS-protected process-wide qualification bypass state.
    pub fn is_bypassing_role_qualification(
        &self,
        caller: RoleServiceCaller,
    ) -> Result<bool, RoleServiceError> {
        self.enforce_permission(caller, MANAGE_ROLE_HOLDERS, "isBypassingRoleQualification")?;
        Ok(lock_unpoisoned(&self.runtime.shared.state).bypassing_role_qualification)
    }

    /// Updates the global bypass bit and every already-created per-user Role state under mLock.
    pub fn set_bypassing_role_qualification(
        &self,
        caller: RoleServiceCaller,
        bypassing: bool,
    ) -> Result<(), RoleServiceError> {
        self.enforce_permission(
            caller,
            BYPASS_ROLE_QUALIFICATION,
            "setBypassingRoleQualification",
        )?;
        let mut state = lock_unpoisoned(&self.runtime.shared.state);
        if state.bypassing_role_qualification == bypassing {
            return Ok(());
        }
        state.bypassing_role_qualification = bypassing;
        for user_state in state.user_states.values() {
            user_state.set_bypassing_role_qualification(bypassing);
        }
        Ok(())
    }

    /// Controller-only replacement of the available role-name set for the caller's user.
    pub fn set_role_names_from_controller(
        &self,
        caller: RoleServiceCaller,
        role_names: &[String],
    ) -> Result<(), RoleServiceError> {
        self.enforce_permission(
            caller,
            MANAGE_ROLES_FROM_CONTROLLER,
            "setRoleNamesFromController",
        )?;
        self.user_state(caller_user_id(caller))?
            .set_role_names(role_names);
        Ok(())
    }

    /// Folded controller-only add/remove mutation; true means the role exists, as in AOSP.
    pub fn mutate_role_holder_from_controller(
        &self,
        caller: RoleServiceCaller,
        operation: RoleHolderOperation,
        role_name: &str,
        package_name: &str,
    ) -> Result<bool, RoleServiceError> {
        if matches!(operation, RoleHolderOperation::Clear) {
            return Err(RoleServiceError::InvalidArgument(
                "controller mutation supports only add or remove".to_owned(),
            ));
        }
        self.enforce_permission(
            caller,
            MANAGE_ROLES_FROM_CONTROLLER,
            match operation {
                RoleHolderOperation::Add => "addRoleHolderFromController",
                RoleHolderOperation::Remove => "removeRoleHolderFromController",
                RoleHolderOperation::Clear => unreachable!(),
            },
        )?;
        require_non_empty(role_name, "roleName")?;
        require_non_empty(package_name, "packageName")?;
        let user_state = self.user_state(caller_user_id(caller))?;
        let mutation = match operation {
            RoleHolderOperation::Add => user_state.add_role_holder(role_name, package_name),
            RoleHolderOperation::Remove => user_state.remove_role_holder(role_name, package_name),
            RoleHolderOperation::Clear => unreachable!(),
        }.map_err(RoleServiceError::original)?;
        Ok(mutation.role_known)
    }

    /// Controller-only role names held by one package in exact RoleUserState order.
    pub fn held_roles_from_controller(
        &self,
        caller: RoleServiceCaller,
        package_name: &str,
    ) -> Result<Vec<String>, RoleServiceError> {
        self.enforce_permission(
            caller,
            MANAGE_ROLES_FROM_CONTROLLER,
            "getRolesHeldFromController",
        )?;
        require_non_empty(package_name, "packageName")?;
        Ok(self
            .user_state(caller_user_id(caller))?
            .held_roles(package_name))
    }

    /// Legacy browser/SMS query with their distinct cross-user, instant, and visibility rules.
    pub fn legacy_role_holder(
        &self,
        caller: RoleServiceCaller,
        query: LegacyRoleQuery,
        user_id: i32,
    ) -> Result<Option<String>, RoleServiceError> {
        match query {
            LegacyRoleQuery::Browser => {
                if caller_user_id(caller) as i32 != user_id {
                    self.enforce_permission(
                        caller,
                        INTERACT_ACROSS_USERS_FULL,
                        "getBrowserRoleHolder",
                    )?;
                }
                // `RoleService.isInstantApp()` clears identity around its PackageManager query.
                // Keep that boundary even though the Native Package owner supplies a snapshot.
                let is_instant_app = {
                    let _identity = BinderCallingIdentity::clear();
                    self.environment
                        .is_instant_app_uid(caller.uid)
                        .map_err(RoleServiceError::Environment)?
                };
                if is_instant_app {
                    return Ok(None);
                }
                let _identity = BinderCallingIdentity::clear();
                let user_id = signed_user_id(user_id)?;
                if !self.user_exists(user_id)? {
                    return Ok(None);
                }
                Ok(self
                    .user_state(user_id)?
                    .role_holders("android.app.role.BROWSER")
                    .and_then(|holders| holders.into_iter().next()))
            }
            LegacyRoleQuery::Sms => {
                let user_id =
                    self.enforce_cross_user(caller, user_id, false, "getSmsRoleHolder")?;
                if !self.user_exists(user_id)? {
                    return Ok(None);
                }
                let package_name = {
                    let _identity = BinderCallingIdentity::clear();
                    self.user_state(user_id)?
                        .role_holders("android.app.role.SMS")
                        .and_then(|holders| holders.into_iter().next())
                };
                let Some(package_name) = package_name else {
                    return Ok(None);
                };
                if self
                    .environment
                    .can_query_package(caller, &package_name, user_id)
                    .map_err(RoleServiceError::Environment)?
                {
                    Ok(Some(package_name))
                } else {
                    Ok(None)
                }
            }
        }
    }

    /// Legacy PackageManager default-browser setter with its synchronous five-second wait.
    pub fn set_legacy_browser_holder(
        &self,
        caller: RoleServiceCaller,
        package_name: Option<&str>,
        user_id: i32,
    ) -> Result<bool, RoleServiceError> {
        self.enforce_permission(caller, SET_PREFERRED_APPLICATIONS, "setBrowserRoleHolder")?;
        if caller_user_id(caller) as i32 != user_id {
            self.enforce_permission(caller, INTERACT_ACROSS_USERS_FULL, "setBrowserRoleHolder")?;
        }
        let Ok(user_id) = u32::try_from(user_id) else {
            return Ok(false);
        };
        if !self.user_exists(user_id)? {
            return Ok(false);
        }

        let _identity = BinderCallingIdentity::clear();
        if let Some(package_name) = package_name {
            require_non_empty(package_name, "packageName")?;
        }
        let completion = BooleanCompletion::pending();
        let callback_completion = Arc::clone(&completion);
        let callback = Box::new(move |successful| callback_completion.complete(successful))
            as Box<dyn RoleControllerManagerCallback>;
        let controller = self.controller(user_id)?;
        if let Some(package_name) = package_name {
            controller.add_role_holder("android.app.role.BROWSER", package_name, 0, callback);
        } else {
            controller.clear_role_holders("android.app.role.BROWSER", 0, callback);
        }
        Ok(completion
            .wait_timeout(Duration::from_millis(LEGACY_BROWSER_TIMEOUT_MILLIS))
            .unwrap_or(false))
    }

    /// Removes one user from Role's listener/controller/state maps.
    pub fn remove_user(&self, user_id: u32) {
        self.runtime.remove_user(user_id)
    }

    /// Releases Role's own runtime resources after its Binder facade has stopped accepting work.
    pub fn shutdown(&self) {
        self.runtime.shutdown();
    }

    fn user_state(&self, user_id: u32) -> Result<Arc<RoleUserStateRuntime>, RoleServiceError> {
        self.runtime
            .shared
            .user_state(user_id)
            .map_err(|error| match error { DefaultRoleGrantError::Original(error) => RoleServiceError::Original(error),
                error => RoleServiceError::Owner(error.to_string()) })
    }

    fn controller(&self, user_id: u32) -> Result<RoleControllerManager, RoleServiceError> {
        self.runtime
            .shared
            .controller(user_id)
            .map_err(|error| match error { DefaultRoleGrantError::Original(error) => RoleServiceError::Original(error),
                error => RoleServiceError::Owner(error.to_string()) })
    }

    fn user_exists(&self, user_id: u32) -> Result<bool, RoleServiceError> {
        self.environment
            .user_exists(user_id)
            .map_err(RoleServiceError::Environment)
    }

    fn enforce_permission(
        &self,
        caller: RoleServiceCaller,
        permission_name: &str,
        operation: &str,
    ) -> Result<(), RoleServiceError> {
        if self
            .environment
            .has_permission(caller, permission_name)
            .map_err(RoleServiceError::Environment)?
        {
            Ok(())
        } else {
            Err(RoleServiceError::Security(format!(
                "{operation} requires {permission_name}"
            )))
        }
    }

    fn enforce_cross_user(
        &self,
        caller: RoleServiceCaller,
        user_id: i32,
        allow_all: bool,
        operation: &str,
    ) -> Result<u32, RoleServiceError> {
        let calling_user_id = caller_user_id(caller);
        if u32::try_from(user_id).ok() == Some(calling_user_id) {
            return Ok(calling_user_id);
        }
        if user_id < 0 && !(allow_all && user_id == USER_ALL) {
            return Err(RoleServiceError::InvalidArgument(format!(
                "Invalid user {user_id}"
            )));
        }
        self.enforce_permission(caller, INTERACT_ACROSS_USERS_FULL, operation)?;
        if caller.uid == SHELL_UID && user_id >= 0 {
            let target = user_id as u32;
            if self
                .environment
                .has_user_restriction(target, DISALLOW_DEBUGGING_FEATURES)
                .map_err(RoleServiceError::Environment)?
            {
                return Err(RoleServiceError::Security(format!(
                    "Shell does not have permission to access user {user_id}"
                )));
            }
        }
        if user_id == USER_ALL {
            // Listener maps retain Android's signed sentinel rather than a fabricated u32 user.
            Ok(u32::MAX)
        } else {
            Ok(user_id as u32)
        }
    }
}

struct BooleanCompletion {
    value: Mutex<Option<bool>>,
    changed: Condvar,
}

impl BooleanCompletion {
    fn pending() -> Arc<Self> {
        Arc::new(Self {
            value: Mutex::new(None),
            changed: Condvar::new(),
        })
    }

    fn complete(&self, successful: bool) {
        let mut value = lock_unpoisoned(&self.value);
        if value.is_none() {
            *value = Some(successful);
            self.changed.notify_all();
        }
    }

    fn wait_timeout(&self, timeout: Duration) -> Option<bool> {
        let value = lock_unpoisoned(&self.value);
        if value.is_some() {
            return *value;
        }
        let (value, _) = self
            .changed
            .wait_timeout_while(value, timeout, |value| value.is_none())
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *value
    }
}

fn caller_user_id(caller: RoleServiceCaller) -> u32 {
    caller.uid / PER_USER_RANGE
}

fn signed_user_id(user_id: i32) -> Result<u32, RoleServiceError> {
    u32::try_from(user_id)
        .map_err(|_| RoleServiceError::InvalidArgument(format!("Invalid user {user_id}")))
}

fn require_non_empty(value: &str, name: &str) -> Result<(), RoleServiceError> {
    if value.is_empty() {
        Err(RoleServiceError::InvalidArgument(format!(
            "{name} cannot be null or empty"
        )))
    } else {
        Ok(())
    }
}

fn require_default_application_role(role_name: &str) -> Result<(), RoleServiceError> {
    require_non_empty(role_name, "roleName")?;
    if matches!(
        role_name,
        "android.app.role.ASSISTANT"
            | "android.app.role.BROWSER"
            | "android.app.role.CALL_REDIRECTION"
            | "android.app.role.CALL_SCREENING"
            | "android.app.role.DIALER"
            | "android.app.role.HOME"
            | "android.app.role.SMS"
    ) {
        Ok(())
    } else {
        Err(RoleServiceError::InvalidArgument(format!(
            "Unsupported role: {role_name}"
        )))
    }
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use native_handler_runtime::Executor;
    use native_handler_runtime::{HandlerThread, THREAD_PRIORITY_DEFAULT};
    use native_role_controller_manager::{RemoteRoleController, RemoteRoleControllerCallback};
    use crate::native_role_state::{LegacyRoleStateSource, RoleRecord, RolesFiles, RolesState};
    #[cfg(target_os = "android")]
    use native_framework::native_service_connector;
    #[cfg(not(target_os = "android"))]
    use native_service_connector_host::native_service_connector;
    use native_service_connector::{
        BinderDeathRecipient, BinderDeathRegistration, ConnectedService, ServiceBinder,
        ServiceBinding, ServiceConnection,
    };
    use std::collections::BTreeSet;
    use std::fs;
    use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
    use std::sync::mpsc;
    use std::thread;

    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);
    const TEST_CONTROLLER_CACHE_USER_BASE: u32 = 10_000;

    struct EmptyLegacy;

    impl LegacyRoleStateSource for EmptyLegacy {
        fn legacy_roles(&self, _user_id: u32) -> Result<Vec<RoleRecord>, String> {
            Ok(Vec::new())
        }
    }

    struct TestRemote {
        calls: AtomicUsize,
        result: Option<bool>,
    }

    impl RemoteRoleController for TestRemote {
        fn grant_default_roles(
            &self,
            callback: Arc<dyn RemoteRoleControllerCallback>,
        ) -> Result<(), String> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            if let Some(result) = self.result {
                callback.complete(result);
            }
            Ok(())
        }

        fn add_role_holder(
            &self,
            _role_name: &str,
            _package_name: &str,
            _flags: i32,
            callback: Arc<dyn RemoteRoleControllerCallback>,
        ) -> Result<(), String> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            if let Some(result) = self.result {
                callback.complete(result);
            }
            Ok(())
        }

        fn remove_role_holder(
            &self,
            _role_name: &str,
            _package_name: &str,
            _flags: i32,
            callback: Arc<dyn RemoteRoleControllerCallback>,
        ) -> Result<(), String> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            if let Some(result) = self.result {
                callback.complete(result);
            }
            Ok(())
        }

        fn clear_role_holders(
            &self,
            _role_name: &str,
            _flags: i32,
            callback: Arc<dyn RemoteRoleControllerCallback>,
        ) -> Result<(), String> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            if let Some(result) = self.result {
                callback.complete(result);
            }
            Ok(())
        }

        fn is_application_visible_for_role(
            &self,
            _role_name: &str,
            _package_name: &str,
            callback: Arc<dyn RemoteRoleControllerCallback>,
        ) -> Result<(), String> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            if let Some(result) = self.result {
                callback.complete(result);
            }
            Ok(())
        }

        fn is_role_visible(
            &self,
            _role_name: &str,
            callback: Arc<dyn RemoteRoleControllerCallback>,
        ) -> Result<(), String> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            if let Some(result) = self.result {
                callback.complete(result);
            }
            Ok(())
        }
    }

    struct TestRoleBinder;

    impl ServiceBinder for TestRoleBinder {
        fn link_to_death(
            &self,
            _recipient: Arc<dyn BinderDeathRecipient>,
        ) -> Result<Option<Box<dyn BinderDeathRegistration>>, String> {
            Ok(None)
        }
    }

    struct TestRoleBinding {
        remote: Arc<TestRemote>,
    }

    impl ServiceBinding<dyn RemoteRoleController> for TestRoleBinding {
        fn bind(
            &self,
            _binding_flags: u32,
            callback_executor: Arc<dyn Executor>,
            connection: Arc<dyn ServiceConnection<dyn RemoteRoleController>>,
        ) -> Result<bool, native_handler_runtime::CallbackFailure> {
            let interface: Arc<dyn RemoteRoleController> = self.remote.clone();
            callback_executor
                .execute(Box::new(move || {
                    connection.on_service_connected(ConnectedService {
                        interface,
                        binder: Arc::new(TestRoleBinder),
                    });
                }))
                .map_err(native_handler_runtime::CallbackFailure::new)?;
            Ok(true)
        }

        fn unbind(&self) -> Result<(), native_service_connector::ServiceUnbindError> {
            Ok(())
        }
    }

    struct TestEnvironment {
        permissions: Mutex<BTreeSet<(u32, String)>>,
        permission_checks: Mutex<Vec<String>>,
        package_checks: Mutex<Vec<String>>,
        package_allowed: AtomicBool,
        users: Mutex<BTreeSet<u32>>,
        restrictions: Mutex<BTreeSet<(u32, String)>>,
        instant_uids: Mutex<BTreeSet<u32>>,
        package_query_allowed: AtomicBool,
    }

    impl TestEnvironment {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                permissions: Mutex::new(BTreeSet::new()),
                permission_checks: Mutex::new(Vec::new()),
                package_checks: Mutex::new(Vec::new()),
                package_allowed: AtomicBool::new(true),
                users: Mutex::new(BTreeSet::from([0])),
                restrictions: Mutex::new(BTreeSet::new()),
                instant_uids: Mutex::new(BTreeSet::new()),
                package_query_allowed: AtomicBool::new(true),
            })
        }

        fn grant(&self, uid: u32, permission: &str) {
            lock_unpoisoned(&self.permissions).insert((uid, permission.to_owned()));
        }
    }

    impl RoleServiceEnvironment for TestEnvironment {
        fn has_permission(
            &self,
            caller: RoleServiceCaller,
            permission_name: &str,
        ) -> Result<bool, String> {
            lock_unpoisoned(&self.permission_checks).push(permission_name.to_owned());
            Ok(lock_unpoisoned(&self.permissions)
                .contains(&(caller.uid, permission_name.to_owned())))
        }

        fn check_package(
            &self,
            _caller: RoleServiceCaller,
            _package_uid: u32,
            package_name: &str,
        ) -> Result<bool, String> {
            lock_unpoisoned(&self.package_checks).push(package_name.to_owned());
            Ok(self.package_allowed.load(Ordering::SeqCst))
        }

        fn user_exists(&self, user_id: u32) -> Result<bool, String> {
            Ok(lock_unpoisoned(&self.users).contains(&user_id))
        }

        fn has_user_restriction(&self, user_id: u32, restriction: &str) -> Result<bool, String> {
            Ok(lock_unpoisoned(&self.restrictions).contains(&(user_id, restriction.to_owned())))
        }

        fn is_instant_app_uid(&self, uid: u32) -> Result<bool, String> {
            Ok(lock_unpoisoned(&self.instant_uids).contains(&uid))
        }

        fn can_query_package(
            &self,
            _caller: RoleServiceCaller,
            _package_name: &str,
            _user_id: u32,
        ) -> Result<bool, String> {
            Ok(self.package_query_allowed.load(Ordering::SeqCst))
        }
    }

    struct Harness {
        root: std::path::PathBuf,
        files: RolesFiles,
        background: HandlerThread,
        foreground: HandlerThread,
        main: HandlerThread,
        user_state: Arc<Mutex<Option<Arc<RoleUserStateRuntime>>>>,
        controller_cache_user_id: u32,
    }

    impl Harness {
        fn new(packages_hash: Option<&str>) -> Self {
            let serial = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
            let controller_cache_user_id = TEST_CONTROLLER_CACHE_USER_BASE
                .checked_add(u32::try_from(serial).expect("Role test serial exceeds u32"))
                .expect("Role test controller cache user ID overflow");
            let root = std::env::temp_dir().join(format!(
                "native-role-service-{}-{serial}",
                std::process::id()
            ));
            fs::create_dir_all(&root).unwrap();
            let files = RolesFiles::for_user(&root, 0);
            files
                .write(&RolesState::new(
                    1,
                    packages_hash.map(str::to_owned),
                    Vec::<RoleRecord>::new(),
                ))
                .unwrap();
            let background = HandlerThread::start("android.bg", THREAD_PRIORITY_DEFAULT).unwrap();
            let foreground = HandlerThread::start(
                "com.android.permission.util.ForegroundThread",
                THREAD_PRIORITY_DEFAULT,
            )
            .unwrap();
            let main = HandlerThread::start("system_server_main", THREAD_PRIORITY_DEFAULT).unwrap();
            Self {
                root,
                files,
                background,
                foreground,
                main,
                user_state: Arc::new(Mutex::new(None)),
                controller_cache_user_id,
            }
        }

        fn user_state(&self) -> Arc<RoleUserStateRuntime> {
            Arc::clone(
                lock_unpoisoned(&self.user_state)
                    .as_ref()
                    .expect("RoleService created the user state"),
            )
        }

        fn service(
            &self,
            hash: Arc<dyn RolePackageStateHashSource>,
            remote: Arc<TestRemote>,
            controller_creations: Arc<AtomicUsize>,
            interval_millis: u64,
        ) -> RoleServiceRuntime {
            let user_state = Arc::clone(&self.user_state);
            let files = self.files.clone();
            let background = self.background.thread_handler().unwrap();
            let user_factory: Arc<dyn RoleUserStateRuntimeFactory> = Arc::new(
                move |user_id, bypassing, callback: Arc<dyn RoleHoldersChangedCallback>| {
                    let mut current = lock_unpoisoned(&user_state);
                    if let Some(user_state) = current.as_ref() {
                        return Ok(Arc::clone(user_state));
                    }
                    let runtime = Arc::new(
                        RoleUserStateRuntime::load_on_handler(
                            user_id,
                            files.clone(),
                            &EmptyLegacy,
                            bypassing,
                            &background,
                            callback,
                            1,
                        )
                        .map_err(|error| error.to_string())?,
                    );
                    *current = Some(Arc::clone(&runtime));
                    Ok(runtime)
                },
            );
            let foreground = self.foreground.thread_handler().unwrap();
            let main = self.main.thread_handler().unwrap();
            // RoleControllerManager deliberately keeps one process-static connector per Android
            // user, matching AOSP's sRemoteServices. Each Harness models a separate system_server
            // lifetime with its own Handler queues and injected Binder endpoint, so it needs a
            // distinct cache key; clearing the production-static map would hide lifetime bugs.
            let controller_cache_user_id = self.controller_cache_user_id;
            let controller_factory: Arc<dyn RoleControllerManagerFactory> =
                Arc::new(move |_requested_user_id| {
                    controller_creations.fetch_add(1, Ordering::SeqCst);
                    let binding: Arc<dyn ServiceBinding<dyn RemoteRoleController>> =
                        Arc::new(TestRoleBinding {
                            remote: remote.clone(),
                        });
                    RoleControllerManager::new(
                        controller_cache_user_id,
                        binding,
                        Some(&foreground),
                        &main,
                    )
                });
            RoleServiceRuntime::new_with_interval(
                hash,
                user_factory,
                controller_factory,
                Some(&self.foreground.thread_handler().unwrap()),
                interval_millis,
            )
        }
    }

    impl Drop for Harness {
        fn drop(&mut self) {
            if let Some(user_state) = lock_unpoisoned(&self.user_state).take() {
                let _ = user_state.destroy();
            }
            let _ = self.background.quit(true);
            let _ = self.foreground.quit(true);
            let _ = self.main.quit(true);
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn equal_hash_completes_without_constructing_or_calling_controller() {
        let harness = Harness::new(Some("same"));
        let hash_calls = Arc::new(AtomicUsize::new(0));
        let hash_calls_for_source = Arc::clone(&hash_calls);
        let hash: Arc<dyn RolePackageStateHashSource> = Arc::new(move |_user_id| {
            hash_calls_for_source.fetch_add(1, Ordering::SeqCst);
            Ok("same".to_owned())
        });
        let remote = Arc::new(TestRemote {
            calls: AtomicUsize::new(0),
            result: Some(true),
        });
        let controller_creations = Arc::new(AtomicUsize::new(0));
        let service = harness.service(
            hash,
            Arc::clone(&remote),
            Arc::clone(&controller_creations),
            1_000,
        );

        service
            .maybe_grant_default_roles(0)
            .unwrap()
            .wait_timeout(Duration::from_secs(1))
            .unwrap();
        assert_eq!(hash_calls.load(Ordering::SeqCst), 1);
        assert_eq!(controller_creations.load(Ordering::SeqCst), 0);
        assert_eq!(remote.calls.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn success_commits_new_hash_and_failure_keeps_old_hash() {
        for (result, expected_hash) in [(true, "new"), (false, "old")] {
            let harness = Harness::new(Some("old"));
            let hash: Arc<dyn RolePackageStateHashSource> =
                Arc::new(|_user_id| Ok("new".to_owned()));
            let remote = Arc::new(TestRemote {
                calls: AtomicUsize::new(0),
                result: Some(result),
            });
            let service = harness.service(
                hash,
                Arc::clone(&remote),
                Arc::new(AtomicUsize::new(0)),
                1_000,
            );
            let completion = service
                .maybe_grant_default_roles(0)
                .unwrap()
                .wait_timeout(Duration::from_secs(1));
            if result {
                completion.unwrap();
            } else {
                assert_eq!(completion, Err(DefaultRoleGrantError::ControllerRejected));
            }
            assert_eq!(
                harness.user_state().packages_hash().as_deref(),
                Some(expected_hash)
            );
            assert_eq!(remote.calls.load(Ordering::SeqCst), 1);
        }
    }

    #[test]
    fn throttled_package_events_share_foreground_handler_and_coalesce_pending_callback() {
        let harness = Harness::new(Some("old"));
        let hash_calls = Arc::new(AtomicUsize::new(0));
        let hash_calls_for_source = Arc::clone(&hash_calls);
        let hash: Arc<dyn RolePackageStateHashSource> = Arc::new(move |_user_id| {
            hash_calls_for_source.fetch_add(1, Ordering::SeqCst);
            Ok("new".to_owned())
        });
        let remote = Arc::new(TestRemote {
            calls: AtomicUsize::new(0),
            result: Some(true),
        });
        let service = harness.service(
            hash,
            Arc::clone(&remote),
            Arc::new(AtomicUsize::new(0)),
            200,
        );

        let (blocked_sender, blocked_receiver) = mpsc::channel();
        let (release_sender, release_receiver) = mpsc::channel();
        HandlerExecutor::new(&harness.foreground.thread_handler().unwrap())
            .execute(move || {
                blocked_sender
                    .send(thread::current().name().unwrap_or("").to_owned())
                    .unwrap();
                release_receiver.recv().unwrap();
            })
            .unwrap();
        assert_eq!(
            blocked_receiver
                .recv_timeout(Duration::from_secs(1))
                .unwrap(),
            "com.android.permission.util.ForegroundThread"
        );
        service.maybe_grant_default_roles_async(0).unwrap();
        service.maybe_grant_default_roles_async(0).unwrap();
        release_sender.send(()).unwrap();

        let deadline = Instant::now() + Duration::from_secs(1);
        while hash_calls.load(Ordering::SeqCst) != 1 && Instant::now() < deadline {
            thread::yield_now();
        }
        assert_eq!(hash_calls.load(Ordering::SeqCst), 1);
        service.maybe_grant_default_roles_async(0).unwrap();
        service.maybe_grant_default_roles_async(0).unwrap();
        let deadline = Instant::now() + Duration::from_secs(1);
        while hash_calls.load(Ordering::SeqCst) != 2 && Instant::now() < deadline {
            thread::yield_now();
        }
        assert_eq!(hash_calls.load(Ordering::SeqCst), 2);
        assert_eq!(remote.calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn user_start_wait_does_not_cancel_incomplete_controller_request() {
        let harness = Harness::new(Some("old"));
        let hash: Arc<dyn RolePackageStateHashSource> = Arc::new(|_user_id| Ok("new".to_owned()));
        let remote = Arc::new(TestRemote {
            calls: AtomicUsize::new(0),
            result: None,
        });
        let service = harness.service(hash, remote, Arc::new(AtomicUsize::new(0)), 1_000);
        let future = service.maybe_grant_default_roles(0).unwrap();
        assert_eq!(
            future.wait_timeout(Duration::from_millis(10)),
            Err(DefaultRoleGrantError::TimedOut)
        );
        assert!(!future.is_complete());
        assert_eq!(harness.user_state().packages_hash().as_deref(), Some("old"));
    }

    #[test]
    fn holder_changes_run_on_foreground_and_notify_user_then_all_users_once() {
        let harness = Harness::new(Some("same"));
        let hash: Arc<dyn RolePackageStateHashSource> = Arc::new(|_user_id| Ok("same".to_owned()));
        let service = harness.service(
            hash,
            Arc::new(TestRemote {
                calls: AtomicUsize::new(0),
                result: Some(true),
            }),
            Arc::new(AtomicUsize::new(0)),
            1_000,
        );
        service
            .maybe_grant_default_roles(0)
            .unwrap()
            .wait_timeout(Duration::from_secs(1))
            .unwrap();

        let (event_sender, event_receiver) = mpsc::channel();
        // Rust 1.68's std mpsc Sender is Send but not Sync, while a Binder listener is both.
        let event_sender = Arc::new(Mutex::new(event_sender));
        let exact_sender = Arc::clone(&event_sender);
        let exact_listener: Arc<dyn RoleHoldersChangedListener> =
            Arc::new(move |role_name: &str, user_id: u32| {
                lock_unpoisoned(&exact_sender)
                    .send((
                        "user",
                        role_name.to_owned(),
                        user_id,
                        thread::current().name().unwrap_or("").to_owned(),
                    ))
                    .unwrap();
                Ok(())
            });
        let all_sender = Arc::clone(&event_sender);
        let all_listener: Arc<dyn RoleHoldersChangedListener> =
            Arc::new(move |role_name: &str, user_id: u32| {
                lock_unpoisoned(&all_sender)
                    .send((
                        "all",
                        role_name.to_owned(),
                        user_id,
                        thread::current().name().unwrap_or("").to_owned(),
                    ))
                    .unwrap();
                Ok(())
            });
        assert!(service.add_role_holders_changed_listener(0, 10, exact_listener));
        assert!(service.add_role_holders_changed_listener(USER_ALL, 20, all_listener));
        let duplicate: Arc<dyn RoleHoldersChangedListener> =
            Arc::new(|_role_name: &str, _user_id: u32| -> Result<(), String> {
                panic!("duplicate stable identity replaced the original listener")
            });
        assert!(!service.add_role_holders_changed_listener(0, 10, duplicate));

        let user_state = harness.user_state();
        assert!(user_state.add_role_name("android.app.role.BROWSER").changed);
        assert!(
            user_state
                .add_role_holder("android.app.role.BROWSER", "com.android.browser")
                .unwrap()
                .notify_holders_changed
        );
        for expected_scope in ["user", "all"] {
            let (scope, role_name, user_id, thread_name) =
                event_receiver.recv_timeout(Duration::from_secs(1)).unwrap();
            assert_eq!(scope, expected_scope);
            assert_eq!(role_name, "android.app.role.BROWSER");
            assert_eq!(user_id, 0);
            assert_eq!(thread_name, "com.android.permission.util.ForegroundThread");
        }

        let unchanged =
            user_state.add_role_holder("android.app.role.BROWSER", "com.android.browser").unwrap();
        assert!(unchanged.role_known);
        assert!(!unchanged.changed);
        assert!(!unchanged.notify_holders_changed);
        assert!(event_receiver
            .recv_timeout(Duration::from_millis(50))
            .is_err());
        assert!(service.remove_role_holders_changed_listener(0, 10));
        assert!(!service.remove_role_holders_changed_listener(0, 10));
        assert!(lock_unpoisoned(&service.shared.state)
            .listeners
            .contains_key(&0));
    }

    #[test]
    fn binder_policy_keeps_check_package_cross_user_and_existence_order() {
        let harness = Harness::new(Some("same"));
        let environment = TestEnvironment::new();
        environment.package_allowed.store(false, Ordering::SeqCst);
        let runtime = harness.service(
            Arc::new(|_user_id| Ok("same".to_owned())),
            Arc::new(TestRemote {
                calls: AtomicUsize::new(0),
                result: Some(true),
            }),
            Arc::new(AtomicUsize::new(0)),
            1_000,
        );
        let authority = RoleServiceAuthority::new(runtime, environment.clone());
        let caller = RoleServiceCaller {
            uid: 10_043,
            pid: 77,
        };

        assert!(matches!(
            authority.is_role_held(caller, "", ""),
            Err(RoleServiceError::Security(_))
        ));
        assert_eq!(
            lock_unpoisoned(&environment.package_checks).as_slice(),
            [""]
        );
        environment.package_allowed.store(true, Ordering::SeqCst);
        assert!(matches!(
            authority.is_role_held(caller, "", "com.example"),
            Err(RoleServiceError::InvalidArgument(_))
        ));

        assert!(matches!(
            authority.role_holders(caller, "role", 10),
            Err(RoleServiceError::Security(_))
        ));
        assert_eq!(
            lock_unpoisoned(&environment.permission_checks).as_slice(),
            [INTERACT_ACROSS_USERS_FULL]
        );
        environment.grant(caller.uid, INTERACT_ACROSS_USERS_FULL);
        assert!(authority
            .role_holders(caller, "role", 10)
            .unwrap()
            .is_empty());
        assert_eq!(
            lock_unpoisoned(&environment.permission_checks)
                .iter()
                .filter(|permission| permission.as_str() == MANAGE_ROLE_HOLDERS)
                .count(),
            0
        );

        let shell = RoleServiceCaller {
            uid: SHELL_UID,
            pid: 88,
        };
        environment.grant(shell.uid, INTERACT_ACROSS_USERS_FULL);
        lock_unpoisoned(&environment.users).insert(10);
        lock_unpoisoned(&environment.restrictions)
            .insert((10, DISALLOW_DEBUGGING_FEATURES.to_owned()));
        assert!(matches!(
            authority.role_holders(shell, "role", 10),
            Err(RoleServiceError::Security(message))
                if message.contains("Shell does not have permission")
        ));
    }

    #[test]
    fn local_first_holder_is_live_ordered_and_does_not_restore_missing_users() {
        let harness = Harness::new(Some("same"));
        let environment = TestEnvironment::new();
        let authority = RoleServiceAuthority::new(
            harness.service(
                Arc::new(|_user_id| Ok("same".to_owned())),
                Arc::new(TestRemote {
                    calls: AtomicUsize::new(0),
                    result: Some(true),
                }),
                Arc::new(AtomicUsize::new(0)),
                1_000,
            ),
            environment,
        );
        let projection = authority.device_policy_management_local_projection();

        assert_eq!(
            projection
                .first_holder(ROLE_DEVICE_POLICY_MANAGEMENT, 10)
                .unwrap(),
            None
        );
        assert!(lock_unpoisoned(&harness.user_state).is_none());
        assert!(projection.first_holder("", 0).is_err());
        assert!(projection
            .first_holder(ROLE_DEVICE_POLICY_MANAGEMENT, USER_ALL)
            .is_err());

        assert_eq!(
            projection
                .first_holder(ROLE_DEVICE_POLICY_MANAGEMENT, 0)
                .unwrap(),
            None
        );
        let user_state = harness.user_state();
        assert!(
            user_state
                .add_role_name(ROLE_DEVICE_POLICY_MANAGEMENT)
                .changed
        );
        assert!(
            user_state
                .add_role_holder(ROLE_DEVICE_POLICY_MANAGEMENT, "com.example.first")
                .unwrap()
                .changed
        );
        assert!(
            user_state
                .add_role_holder(ROLE_DEVICE_POLICY_MANAGEMENT, "com.example.second")
                .unwrap()
                .changed
        );
        assert_eq!(
            projection
                .first_holder(ROLE_DEVICE_POLICY_MANAGEMENT, 0)
                .unwrap()
                .as_deref(),
            Some("com.example.first")
        );

        assert!(
            user_state
                .remove_role_holder(ROLE_DEVICE_POLICY_MANAGEMENT, "com.example.first")
                .unwrap()
                .changed
        );
        assert_eq!(
            projection
                .device_policy_management_role_holder_after_identity_clear(0)
                .unwrap()
                .as_deref(),
            Some("com.example.second")
        );
    }

    #[test]
    fn controller_only_state_and_bypass_keep_role_owner_semantics() {
        let harness = Harness::new(Some("same"));
        let environment = TestEnvironment::new();
        let caller = RoleServiceCaller {
            uid: 10_055,
            pid: 90,
        };
        environment.grant(caller.uid, MANAGE_ROLES_FROM_CONTROLLER);
        environment.grant(caller.uid, BYPASS_ROLE_QUALIFICATION);
        environment.grant(caller.uid, MANAGE_ROLE_HOLDERS);
        let authority = RoleServiceAuthority::new(
            harness.service(
                Arc::new(|_user_id| Ok("same".to_owned())),
                Arc::new(TestRemote {
                    calls: AtomicUsize::new(0),
                    result: Some(true),
                }),
                Arc::new(AtomicUsize::new(0)),
                1_000,
            ),
            environment,
        );

        authority
            .set_role_names_from_controller(
                caller,
                &[
                    "android.app.role.BROWSER".to_owned(),
                    "android.app.role.SMS".to_owned(),
                ],
            )
            .unwrap();
        assert!(authority
            .mutate_role_holder_from_controller(
                caller,
                RoleHolderOperation::Add,
                "android.app.role.BROWSER",
                "com.example.browser",
            )
            .unwrap());
        assert!(authority
            .mutate_role_holder_from_controller(
                caller,
                RoleHolderOperation::Add,
                "android.app.role.BROWSER",
                "com.example.browser",
            )
            .unwrap());
        assert!(!authority
            .mutate_role_holder_from_controller(
                caller,
                RoleHolderOperation::Remove,
                "android.app.role.UNKNOWN",
                "com.example.browser",
            )
            .unwrap());
        assert_eq!(
            authority
                .held_roles_from_controller(caller, "com.example.browser")
                .unwrap(),
            ["android.app.role.BROWSER"]
        );

        authority
            .set_bypassing_role_qualification(caller, true)
            .unwrap();
        assert!(authority.is_bypassing_role_qualification(caller).unwrap());
        assert!(harness.user_state().is_bypassing_role_qualification());
    }

    #[test]
    fn holder_mutation_skips_nonexistent_user_and_completes_existing_request() {
        let harness = Harness::new(Some("same"));
        let environment = TestEnvironment::new();
        let caller = RoleServiceCaller {
            uid: 10_043,
            pid: 91,
        };
        environment.grant(caller.uid, INTERACT_ACROSS_USERS_FULL);
        environment.grant(caller.uid, MANAGE_ROLE_HOLDERS);
        let remote = Arc::new(TestRemote {
            calls: AtomicUsize::new(0),
            result: Some(true),
        });
        let authority = RoleServiceAuthority::new(
            harness.service(
                Arc::new(|_user_id| Ok("same".to_owned())),
                Arc::clone(&remote),
                Arc::new(AtomicUsize::new(0)),
                1_000,
            ),
            environment,
        );

        let (missing_sender, missing_receiver) = mpsc::channel();
        authority
            .mutate_role_holders(
                caller,
                RoleHolderMutationRequest {
                    operation: RoleHolderOperation::Add,
                    role_name: "android.app.role.BROWSER",
                    package_name: Some("com.example.browser"),
                    flags: 0,
                    user_id: 10,
                },
                Box::new(move |successful| missing_sender.send(successful).unwrap()),
            )
            .unwrap();
        assert!(missing_receiver
            .recv_timeout(Duration::from_millis(50))
            .is_err());
        assert_eq!(remote.calls.load(Ordering::SeqCst), 0);

        let (sender, receiver) = mpsc::channel();
        authority
            .mutate_role_holders(
                caller,
                RoleHolderMutationRequest {
                    operation: RoleHolderOperation::Clear,
                    role_name: "android.app.role.BROWSER",
                    package_name: None,
                    flags: 1,
                    user_id: 0,
                },
                Box::new(move |successful| sender.send(successful).unwrap()),
            )
            .unwrap();
        assert!(receiver.recv_timeout(Duration::from_secs(1)).unwrap());
        assert_eq!(remote.calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn legacy_browser_and_sms_keep_instant_visibility_and_sync_set_behavior() {
        let harness = Harness::new(Some("same"));
        let environment = TestEnvironment::new();
        let caller = RoleServiceCaller {
            uid: 10_066,
            pid: 92,
        };
        environment.grant(caller.uid, MANAGE_ROLES_FROM_CONTROLLER);
        environment.grant(caller.uid, SET_PREFERRED_APPLICATIONS);
        let remote = Arc::new(TestRemote {
            calls: AtomicUsize::new(0),
            result: Some(true),
        });
        let authority = RoleServiceAuthority::new(
            harness.service(
                Arc::new(|_user_id| Ok("same".to_owned())),
                Arc::clone(&remote),
                Arc::new(AtomicUsize::new(0)),
                1_000,
            ),
            environment.clone(),
        );
        authority
            .set_role_names_from_controller(
                caller,
                &[
                    "android.app.role.BROWSER".to_owned(),
                    "android.app.role.SMS".to_owned(),
                ],
            )
            .unwrap();
        authority
            .mutate_role_holder_from_controller(
                caller,
                RoleHolderOperation::Add,
                "android.app.role.BROWSER",
                "com.example.browser",
            )
            .unwrap();
        authority
            .mutate_role_holder_from_controller(
                caller,
                RoleHolderOperation::Add,
                "android.app.role.SMS",
                "com.example.sms",
            )
            .unwrap();

        assert_eq!(
            authority
                .legacy_role_holder(caller, LegacyRoleQuery::Browser, 0)
                .unwrap()
                .as_deref(),
            Some("com.example.browser")
        );
        lock_unpoisoned(&environment.instant_uids).insert(caller.uid);
        assert_eq!(
            authority
                .legacy_role_holder(caller, LegacyRoleQuery::Browser, 0)
                .unwrap(),
            None
        );
        lock_unpoisoned(&environment.instant_uids).clear();

        environment
            .package_query_allowed
            .store(false, Ordering::SeqCst);
        assert_eq!(
            authority
                .legacy_role_holder(caller, LegacyRoleQuery::Sms, 0)
                .unwrap(),
            None
        );
        environment
            .package_query_allowed
            .store(true, Ordering::SeqCst);
        assert_eq!(
            authority
                .legacy_role_holder(caller, LegacyRoleQuery::Sms, 0)
                .unwrap()
                .as_deref(),
            Some("com.example.sms")
        );

        assert!(authority
            .set_legacy_browser_holder(caller, Some("com.example.other"), 0)
            .unwrap());
        assert_eq!(remote.calls.load(Ordering::SeqCst), 1);
    }
}
