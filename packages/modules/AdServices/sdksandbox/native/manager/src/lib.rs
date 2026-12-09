// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native system_server authority for Android's SDK Sandbox owner.
//!
//! This is the Android 14 per-client SDK-sandbox process/load authority. Package, permission,
//! ActivityManager facts remain at their AOSP owners and are supplied through the narrow
//! [`SdkSandboxManagerEnvironment`] boundary. D04 Activity/Surface and D05 storage attach through
//! named write-once owner slots. No callback or process operation is made while the authority lock
//! is held.

#![allow(missing_docs)]
#![allow(non_snake_case)]

use binder::{
    BinderFeatures, DeathRecipient, ExceptionCode, IBinder, Interface, SpIBinder, Status,
    StatusCode, Strong,
};
use native_binder_process::{BinderCallingIdentity, BinderTransactionContext};
use native_handler_runtime::{
    HandlerThread, MessageOptions, TypedEventDispatcher, TypedHandler, THREAD_PRIORITY_BACKGROUND,
    THREAD_PRIORITY_DEFAULT,
};
use native_sdk_sandbox_aidl::aidl::android::app::sdksandbox::nativeservice::INativeLoadSdkCallback::INativeLoadSdkCallback;
use native_sdk_sandbox_aidl::aidl::android::app::sdksandbox::nativeservice::INativeLoadSdkInSandboxCallback::{
    BnNativeLoadSdkInSandboxCallback, INativeLoadSdkInSandboxCallback,
};
use native_sdk_sandbox_aidl::aidl::android::app::sdksandbox::nativeservice::INativeSdkSandboxManager::{
    BnNativeSdkSandboxManager, INativeSdkSandboxManager,
};
use native_sdk_sandbox_aidl::aidl::android::app::sdksandbox::nativeservice::INativeSdkSandboxProcess::INativeSdkSandboxProcess;
use native_sdk_sandbox_aidl::aidl::android::app::sdksandbox::nativeservice::INativeSdkSandboxProcessDeathCallback::INativeSdkSandboxProcessDeathCallback;
use native_sdk_sandbox_aidl::aidl::android::app::sdksandbox::nativeservice::INativeSdkSandboxProcessInitializationCallback::{
    BnNativeSdkSandboxProcessInitializationCallback,
    INativeSdkSandboxProcessInitializationCallback,
};
use native_sdk_sandbox_aidl::aidl::android::app::sdksandbox::nativeservice::INativeSdkToServiceCallback::{
    BnNativeSdkToServiceCallback, INativeSdkToServiceCallback,
};
use native_sdk_sandbox_aidl::aidl::android::app::sdksandbox::nativeservice::INativeUnloadSdkCallback::{
    BnNativeUnloadSdkCallback, INativeUnloadSdkCallback,
};
use native_sdk_sandbox_aidl::aidl::android::app::sdksandbox::nativeservice::NativeLoadSdkError::NativeLoadSdkError;
use native_sdk_sandbox_aidl::aidl::android::app::sdksandbox::nativeservice::NativeSandboxedSdk::NativeSandboxedSdk;
use native_sdk_sandbox_aidl::aidl::android::app::sdksandbox::nativeservice::NativeSdkLoadRequest::NativeSdkLoadRequest;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::time::{SystemTime, UNIX_EPOCH};

pub const SDK_SANDBOX_SERVICE: &str = "sdk_sandbox";
pub const ACTION_START_SANDBOXED_ACTIVITY: &str =
    "android.app.sdksandbox.action.START_SANDBOXED_ACTIVITY";
pub const ACTION_VIEW: &str = "android.intent.action.VIEW";
pub const INTERNET_PERMISSION: &str = "android.permission.INTERNET";
pub const ACCESS_NETWORK_STATE_PERMISSION: &str = "android.permission.ACCESS_NETWORK_STATE";
pub const STOP_SDK_SANDBOX_PERMISSION: &str =
    "com.android.app.sdksandbox.permission.STOP_SDK_SANDBOX";
pub const IMPORTANCE_FOREGROUND: i32 = 100;

pub const LOAD_SDK_NOT_FOUND: i32 = 100;
pub const LOAD_SDK_ALREADY_LOADED: i32 = 101;
pub const LOAD_SDK_SDK_DEFINED_ERROR: i32 = 102;
pub const LOAD_SDK_SDK_SANDBOX_DISABLED: i32 = 103;
pub const LOAD_SDK_INTERNAL_ERROR: i32 = 500;
pub const SDK_SANDBOX_PROCESS_NOT_AVAILABLE: i32 = 503;

pub const PROCESS_LOAD_ALREADY_LOADED: i32 = 1;
pub const PROCESS_LOAD_PROVIDER_INIT_ERROR: i32 = 2;
pub const PROCESS_LOAD_NOT_FOUND: i32 = 3;
pub const PROCESS_LOAD_INSTANTIATION_ERROR: i32 = 4;
pub const PROCESS_LOAD_SDK_DEFINED_ERROR: i32 = 5;
pub const PROCESS_LOAD_INTERNAL_ERROR: i32 = 6;

const SANDBOX_PROCESS_NAME_SUFFIX: &str = "_sdk_sandbox";
pub const INSTRUMENTED_SANDBOX_PROCESS_NAME_SUFFIX: &str = "_sdk_sandbox_instr";
pub const SDK_SANDBOX_MANAGER_HANDLER_THREAD: &str = "SdkSandboxManagerServiceHandler";
const USER_UNLOCK_STORAGE_DELAY_MILLIS: u64 = 20_000;

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct CallingKey {
    pub uid: u32,
    pub package_name: String,
}

impl CallingKey {
    pub fn new(uid: u32, package_name: impl Into<String>) -> Self {
        Self {
            uid,
            package_name: package_name.into(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedSdk {
    pub sdk_name: String,
    pub provider_package_name: String,
    pub provider_entrypoint: String,
    pub native_library_path: String,
    pub version_code: i64,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SdkDataDirs {
    pub ce_data_dir: Option<String>,
    pub de_data_dir: Option<String>,
}

#[derive(Clone)]
pub struct SandboxProcessSpec {
    pub calling: CallingKey,
    /// Shared Process-owner mapping captured for this exact connection generation.
    pub sandbox_uid: u32,
    pub app_process_token: SpIBinder,
    pub process_name: String,
}

/// The AMS-owned facts needed to decide a sandbox receiver registration.
///
/// The caller performs the SDK-sandbox UID check before asking this owner; keeping IntentFilter
/// and framework flag parsing in AMS avoids duplicating their shared value semantics here.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SdkSandboxReceiverRegistration {
    pub action_count: usize,
    pub exported: bool,
}

pub trait SdkSandboxServiceConnection: Send + Sync + 'static {
    fn on_service_connected(&self, service: Strong<dyn INativeSdkSandboxProcess>);
    fn on_service_disconnected(&self);
    fn on_binding_died(&self);
    fn on_null_binding(&self);
}

/// D05 storage authority attached after the D01-D03 Native minimum is constructed.
///
/// The slot is write-once. SDK loads, package reconciliation, user-unlock reconciliation and
/// instrumentation transitions fail closed until the real D05 owner is attached.
pub trait SdkSandboxStorageOwner: Send + Sync + 'static {
    fn prepare_sdk_data_on_load(&self, calling: &CallingKey) -> Result<(), String>;
    fn sdk_data_dirs(&self, calling: &CallingKey, sdk_name: &str) -> Result<SdkDataDirs, String>;
    fn notify_instrumentation_started(&self, calling: &CallingKey) -> Result<(), String>;
    fn on_package_added_or_updated(&self, calling: &CallingKey) -> Result<(), String>;
    fn on_user_unlocking(&self, user_id: i32) -> Result<(), String>;
}

/// D04 registration boundary for the Activity interceptor and surface/session bridge.
///
/// D04 owns ATMS, Activity and Surface. It registers this D03 policy exactly once when its real
/// owner becomes ready; no Activity readiness or Surface result is fabricated before that point.
pub trait SdkSandboxActivitySurfaceOwner: Send + Sync + 'static {
    fn register_sdk_sandbox_policy(
        &self,
        policy: Arc<dyn SdkSandboxActivitySessionPolicy>,
    ) -> Result<(), String>;
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SandboxActivityInterceptRequest {
    pub action: String,
    pub target_package_name: String,
    pub component_package_name: Option<String>,
    pub calling_uid: u32,
    pub calling_package_name: String,
    pub has_activity_handler_token: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SandboxActivityProcess {
    pub uid: u32,
    pub process_name: String,
}

/// Read-only D03 policy consumed by D04 after its exactly-once attachment.
pub trait SdkSandboxActivitySessionPolicy: Send + Sync + 'static {
    fn intercept_activity(
        &self,
        request: &SandboxActivityInterceptRequest,
    ) -> Result<Option<SandboxActivityProcess>, SdkSandboxManagerError>;
    fn enforce_host_activity(
        &self,
        request: &SandboxActivityInterceptRequest,
    ) -> Result<(), SdkSandboxManagerError>;
    fn sandbox_can_start_activity(&self, action: Option<&str>) -> bool;
    fn is_sdk_loaded(&self, calling: &CallingKey, sdk_name: &str) -> bool;
}

/// Exact external AOSP owners consumed by SDK Sandbox manager service.
pub trait SdkSandboxManagerEnvironment: Send + Sync + 'static {
    /// D02 Package authority lookup used by `CallingInfo.fromBinder` validation.
    ///
    /// The implementation must resolve `package_name` in the user encoded by `calling_uid`, just
    /// like `Context.createContextAsUser(UserHandle.getUserHandleForUid(uid), 0)` in AOSP. A
    /// global/current-user lookup is not sufficient: the returned UID is an authorization fact.
    fn package_uid(&self, package_name: &str, calling_uid: u32) -> Result<Option<u32>, String>;
    /// D02 permission/AMS permission owner query using the captured Binder caller.
    fn has_permission(&self, permission: &str, pid: i32, uid: u32) -> Result<bool, String>;
    /// AMS UID importance query.
    fn uid_importance(&self, uid: u32) -> Result<i32, String>;
    /// Shared Process UID mapping owned by the D03 process runtime.
    fn sdk_sandbox_uid_for_client(&self, client_uid: u32) -> Result<u32, String>;
    /// Reverse shared Process UID mapping used by sandbox-to-system callbacks.
    fn client_uid_for_sdk_sandbox(&self, sandbox_uid: u32) -> Result<Option<u32>, String>;
    /// D02 Package resolution of a declared `<uses-sdk-library>` and provider metadata.
    fn resolve_sdk(
        &self,
        calling: &CallingKey,
        sdk_name: &str,
    ) -> Result<Option<ResolvedSdk>, String>;
    /// D02 Package-owned application process name.
    fn client_process_name(&self, calling: &CallingKey) -> Result<String, String>;
    /// D02/AdServices package facts for `SdkSandboxManagerLocal` service restrictions.
    ///
    /// Returns true only when the explicit target package is the current WebView provider or the
    /// resolved AdServices package. The SDK Sandbox owner decides the policy; this adapter merely
    /// resolves facts held by those external owners.
    fn is_sdk_sandbox_service_target_allowed(
        &self,
        component_package_name: &str,
    ) -> Result<bool, String>;
    /// AMS U start-before-bind call for the real SDK sandbox Service.
    fn start_sdk_sandbox_service(&self, spec: &SandboxProcessSpec) -> Result<bool, String>;
    /// AMS U bind with flags 0 and the exact client application-process token.
    fn bind_sdk_sandbox_service(
        &self,
        spec: &SandboxProcessSpec,
        connection: Arc<dyn SdkSandboxServiceConnection>,
    ) -> Result<bool, String>;
    fn unbind_sdk_sandbox_service(&self, spec: &SandboxProcessSpec) -> Result<(), String>;
    fn stop_sdk_sandbox_service(&self, spec: &SandboxProcessSpec) -> Result<(), String>;
    fn kill_sdk_sandbox_client_app_process(
        &self,
        app_process_token: &SpIBinder,
    ) -> Result<(), String>;
    fn kill_sdk_sandbox_uid(&self, sandbox_uid: u32, reason: &str) -> Result<(), String>;
    /// D02 Package fact used by the D04 Activity interceptor gate.
    fn sdk_sandbox_package_name(&self) -> Result<String, String>;
    fn is_emulator(&self) -> bool;
    fn log_latency_from_sandbox(
        &self,
        app_uid: u32,
        system_server_to_sandbox_millis: i32,
        sandbox_millis: i32,
        method: i32,
        success: bool,
    );
    fn log_latency_from_system_server_to_app(
        &self,
        app_uid: u32,
        method: &str,
        latency_millis: i32,
    );
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SdkSandboxManagerError {
    Security(String),
    IllegalArgument(String),
    IllegalState(String),
    NotReady(String),
    Environment(String),
}

impl fmt::Display for SdkSandboxManagerError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Security(message)
            | Self::IllegalArgument(message)
            | Self::IllegalState(message)
            | Self::NotReady(message)
            | Self::Environment(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for SdkSandboxManagerError {}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LoadSessionStatus {
    LoadPending = 1,
    Loaded = 2,
    LoadFailed = 3,
    Unloaded = 4,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SandboxConnectionStatus {
    NonExistent = 1,
    CreatePending = 2,
    Created = 3,
}

#[derive(Clone)]
struct SandboxedSdkRecord {
    sdk_interface: SpIBinder,
    sdk_name: String,
    provider_package_name: String,
    version_code: i64,
}

impl SandboxedSdkRecord {
    fn to_wire(&self) -> NativeSandboxedSdk {
        NativeSandboxedSdk {
            sdkInterface: Some(self.sdk_interface.clone()),
            sdkName: self.sdk_name.clone(),
            providerPackageName: self.provider_package_name.clone(),
            versionCode: self.version_code,
        }
    }
}

struct LoadSession {
    id: u64,
    resolved: ResolvedSdk,
    parameters: Vec<u8>,
    callback: Strong<dyn INativeLoadSdkCallback>,
    status: LoadSessionStatus,
    dispatched: bool,
    sdk: Option<SandboxedSdkRecord>,
}

struct AppDeathRegistration {
    _binder: SpIBinder,
    _death_recipient: Option<DeathRecipient>,
}

struct LifecycleCallbackRegistration {
    id: u64,
    binder: SpIBinder,
    callback: Strong<dyn INativeSdkSandboxProcessDeathCallback>,
    _death_recipient: Option<DeathRecipient>,
}

struct SandboxConnection {
    status: SandboxConnectionStatus,
    generation: u64,
    /// Identifies one concrete sandbox Binder endpoint within a retained ServiceConnection.
    /// `onServiceDisconnected` can be followed by a new endpoint without creating a new
    /// ServiceConnection, so the connection generation alone is not sufficient to reject stale
    /// initialization, load, and death callbacks.
    endpoint_generation: u64,
    /// The endpoint has linked but has not yet completed mandatory process initialization.
    initializing: bool,
    spec: SandboxProcessSpec,
    service: Option<Strong<dyn INativeSdkSandboxProcess>>,
    _death_recipient: Option<DeathRecipient>,
}

struct State {
    next_session_id: u64,
    next_connection_generation: u64,
    next_endpoint_generation: u64,
    next_lifecycle_callback_id: u64,
    sessions: BTreeMap<CallingKey, BTreeMap<String, LoadSession>>,
    connections: BTreeMap<CallingKey, SandboxConnection>,
    app_deaths: BTreeMap<CallingKey, AppDeathRegistration>,
    app_death_registrations_in_flight: BTreeSet<CallingKey>,
    app_deaths_before_publication: BTreeSet<CallingKey>,
    lifecycle_callbacks: BTreeMap<CallingKey, Vec<LifecycleCallbackRegistration>>,
    lifecycle_registrations_in_flight: BTreeSet<u64>,
    lifecycle_deaths_before_publication: BTreeSet<u64>,
    starting_instrumentations: BTreeSet<CallingKey>,
    running_instrumentations: BTreeSet<CallingKey>,
    kill_switch_enabled: bool,
    customized_sdk_context_enabled: bool,
    broadcast_receiver_restrictions_enabled: bool,
    content_provider_restrictions_enabled: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            next_session_id: 0,
            next_connection_generation: 0,
            next_endpoint_generation: 0,
            next_lifecycle_callback_id: 0,
            sessions: BTreeMap::new(),
            connections: BTreeMap::new(),
            app_deaths: BTreeMap::new(),
            app_death_registrations_in_flight: BTreeSet::new(),
            app_deaths_before_publication: BTreeSet::new(),
            lifecycle_callbacks: BTreeMap::new(),
            lifecycle_registrations_in_flight: BTreeSet::new(),
            lifecycle_deaths_before_publication: BTreeSet::new(),
            starting_instrumentations: BTreeSet::new(),
            running_instrumentations: BTreeSet::new(),
            // `disable_sdk_sandbox` defaults to true in Android 14. Keep the Native path
            // fail-closed until the DeviceConfig owner supplies the actual boot value.
            kill_switch_enabled: true,
            customized_sdk_context_enabled: false,
            broadcast_receiver_restrictions_enabled: false,
            content_provider_restrictions_enabled: false,
        }
    }
}

enum ManagerHandlerEvent {
    PackageAddedOrUpdated(CallingKey),
    UserUnlocking(i32),
}

enum ActivityAttachmentState {
    Empty,
    Attaching,
    Attached,
}

struct ManagerInner {
    environment: Arc<dyn SdkSandboxManagerEnvironment>,
    storage_owner: Mutex<Option<Arc<dyn SdkSandboxStorageOwner>>>,
    activity_surface_owner: Mutex<ActivityAttachmentState>,
    manager_handler: Mutex<Option<TypedHandler<ManagerHandlerEvent>>>,
    /// Serializes RemoteCallbackList-style link/unlink operations without holding `state`.
    lifecycle_registration_lock: Mutex<()>,
    state: Mutex<State>,
    app_death_registration_changed: Condvar,
}

struct ManagerHandlerDispatcher {
    manager: Weak<ManagerInner>,
}

impl TypedEventDispatcher<ManagerHandlerEvent> for ManagerHandlerDispatcher {
    fn dispatch(&self, event: ManagerHandlerEvent) {
        let Some(inner) = self.manager.upgrade() else {
            return;
        };
        let authority = SdkSandboxManagerAuthority { inner };
        let storage = match authority.storage_owner() {
            Ok(storage) => storage,
            Err(error) => {
                log::error!("SDK Sandbox dropped D05 Handler work: {error}");
                return;
            }
        };
        let result = match event {
            ManagerHandlerEvent::PackageAddedOrUpdated(calling) => {
                storage.on_package_added_or_updated(&calling)
            }
            ManagerHandlerEvent::UserUnlocking(user_id) => storage.on_user_unlocking(user_id),
        };
        if let Err(error) = result {
            log::error!("SDK Sandbox D05 Handler work failed: {error}");
        }
    }
}

struct ManagerThreads {
    primary: HandlerThread,
    background_population: HandlerThread,
}

/// Production system_server composition for the single SDK Sandbox authority.
///
/// Construction starts the two API-34 HandlerThreads in source order. Both have the original
/// `SdkSandboxManagerServiceHandler` name; the second background-priority thread is intentionally
/// retained without assigning it work because that is exactly how the U owner constructs it.
/// The returned Binder is unpublished. SystemServer publishes it as `sdk_sandbox`, then registers
/// the retained authority as the SDK Sandbox local manager. D04 and D05 attach their real owners
/// later through the write-once methods on this composition.
pub struct NativeSdkSandboxOwner {
    authority: SdkSandboxManagerAuthority,
    binder: Strong<dyn INativeSdkSandboxManager>,
    threads: Mutex<Option<ManagerThreads>>,
}

impl NativeSdkSandboxOwner {
    pub fn compose_for_system_server(
        environment: Arc<dyn SdkSandboxManagerEnvironment>,
        customized_sdk_context_enabled: bool,
    ) -> Result<Self, String> {
        let authority =
            SdkSandboxManagerAuthority::new_unattached(environment, customized_sdk_context_enabled);

        let primary =
            HandlerThread::start(SDK_SANDBOX_MANAGER_HANDLER_THREAD, THREAD_PRIORITY_DEFAULT)
                .map_err(|error| {
                    format!("could not start SDK Sandbox primary HandlerThread: {error}")
                })?;
        let manager_handler =
            primary
                .create_handler(false, false)
                .typed(Arc::new(ManagerHandlerDispatcher {
                    manager: Arc::downgrade(&authority.inner),
                }));
        *lock_unpoisoned(&authority.inner.manager_handler) = Some(manager_handler);

        let background_population = match HandlerThread::start(
            SDK_SANDBOX_MANAGER_HANDLER_THREAD,
            THREAD_PRIORITY_BACKGROUND,
        ) {
            Ok(thread) => thread,
            Err(error) => {
                let _ = primary.quit(true);
                let _ = primary.join();
                return Err(format!(
                    "could not start SDK Sandbox background HandlerThread: {error}"
                ));
            }
        };
        let binder = authority.clone().into_binder();
        Ok(Self {
            authority,
            binder,
            threads: Mutex::new(Some(ManagerThreads {
                primary,
                background_population,
            })),
        })
    }

    pub const fn service_name() -> &'static str {
        SDK_SANDBOX_SERVICE
    }

    pub fn unpublished_binder(&self) -> Strong<dyn INativeSdkSandboxManager> {
        self.binder.clone()
    }

    pub fn local_authority(&self) -> SdkSandboxManagerAuthority {
        self.authority.clone()
    }

    pub fn attach_storage_owner(
        &self,
        owner: Arc<dyn SdkSandboxStorageOwner>,
    ) -> Result<(), SdkSandboxManagerError> {
        self.authority.attach_storage_owner(owner)
    }

    pub fn attach_activity_surface_owner(
        &self,
        owner: Arc<dyn SdkSandboxActivitySurfaceOwner>,
    ) -> Result<(), SdkSandboxManagerError> {
        self.authority.attach_activity_surface_owner(owner)
    }

    pub fn handler_thread_ids(&self) -> Option<(i32, i32)> {
        lock_unpoisoned(&self.threads).as_ref().map(|threads| {
            (
                threads.primary.thread_id(),
                threads.background_population.thread_id(),
            )
        })
    }

    pub fn shutdown(&self) -> Result<(), String> {
        let Some(threads) = lock_unpoisoned(&self.threads).take() else {
            return Ok(());
        };
        let mut errors = Vec::new();
        if let Err(error) = threads.primary.quit(true) {
            errors.push(format!("primary quit failed: {error}"));
        }
        if let Err(error) = threads.background_population.quit(true) {
            errors.push(format!("background quit failed: {error}"));
        }
        match threads.primary.join() {
            Ok(Ok(())) => {}
            Ok(Err(error)) => errors.push(format!("primary Looper failed: {error}")),
            Err(_panic) => errors.push("primary join panicked".to_owned()),
        }
        match threads.background_population.join() {
            Ok(Ok(())) => {}
            Ok(Err(error)) => errors.push(format!("background Looper failed: {error}")),
            Err(_panic) => errors.push("background join panicked".to_owned()),
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors.join("; "))
        }
    }
}

impl Drop for NativeSdkSandboxOwner {
    fn drop(&mut self) {
        let _ = self.shutdown();
    }
}

/// Cloneable D03 SDK Sandbox system_server authority.
#[derive(Clone)]
pub struct SdkSandboxManagerAuthority {
    inner: Arc<ManagerInner>,
}

impl SdkSandboxManagerAuthority {
    fn new_unattached(
        environment: Arc<dyn SdkSandboxManagerEnvironment>,
        customized_sdk_context_enabled: bool,
    ) -> Self {
        Self {
            inner: Arc::new(ManagerInner {
                environment,
                storage_owner: Mutex::new(None),
                activity_surface_owner: Mutex::new(ActivityAttachmentState::Empty),
                manager_handler: Mutex::new(None),
                lifecycle_registration_lock: Mutex::new(()),
                state: Mutex::new(State {
                    customized_sdk_context_enabled,
                    ..State::default()
                }),
                app_death_registration_changed: Condvar::new(),
            }),
        }
    }

    pub fn into_binder(self) -> Strong<dyn INativeSdkSandboxManager> {
        BnNativeSdkSandboxManager::new_binder(
            NativeSdkSandboxManagerService { authority: self },
            BinderFeatures::default(),
        )
    }

    pub fn attach_storage_owner(
        &self,
        owner: Arc<dyn SdkSandboxStorageOwner>,
    ) -> Result<(), SdkSandboxManagerError> {
        let mut slot = lock_unpoisoned(&self.inner.storage_owner);
        if slot.is_some() {
            return Err(SdkSandboxManagerError::IllegalState(
                "SDK Sandbox D05 storage owner is already attached".to_owned(),
            ));
        }
        *slot = Some(owner);
        Ok(())
    }

    pub fn attach_activity_surface_owner(
        &self,
        owner: Arc<dyn SdkSandboxActivitySurfaceOwner>,
    ) -> Result<(), SdkSandboxManagerError> {
        {
            let mut slot = lock_unpoisoned(&self.inner.activity_surface_owner);
            match &*slot {
                ActivityAttachmentState::Empty => *slot = ActivityAttachmentState::Attaching,
                ActivityAttachmentState::Attaching | ActivityAttachmentState::Attached => {
                    return Err(SdkSandboxManagerError::IllegalState(
                        "SDK Sandbox D04 Activity/Surface owner is already attaching or attached"
                            .to_owned(),
                    ));
                }
            }
        }

        let policy: Arc<dyn SdkSandboxActivitySessionPolicy> = Arc::new(self.clone());
        if let Err(error) = owner.register_sdk_sandbox_policy(policy) {
            *lock_unpoisoned(&self.inner.activity_surface_owner) = ActivityAttachmentState::Empty;
            return Err(SdkSandboxManagerError::Environment(format!(
                "D04 SDK Sandbox registration failed: {error}"
            )));
        }
        *lock_unpoisoned(&self.inner.activity_surface_owner) = ActivityAttachmentState::Attached;
        Ok(())
    }

    fn storage_owner(&self) -> Result<Arc<dyn SdkSandboxStorageOwner>, SdkSandboxManagerError> {
        lock_unpoisoned(&self.inner.storage_owner)
            .clone()
            .ok_or_else(|| {
                SdkSandboxManagerError::NotReady(
                    "SDK Sandbox D05 storage owner is not attached".to_owned(),
                )
            })
    }

    pub fn on_package_added_or_updated(
        &self,
        calling: CallingKey,
    ) -> Result<(), SdkSandboxManagerError> {
        self.storage_owner()?;
        lock_unpoisoned(&self.inner.manager_handler)
            .as_ref()
            .ok_or_else(|| {
                SdkSandboxManagerError::NotReady(
                    "SDK Sandbox primary Handler is not attached".to_owned(),
                )
            })?
            .send(
                ManagerHandlerEvent::PackageAddedOrUpdated(calling),
                MessageOptions::default(),
            )
            .map_err(|error| SdkSandboxManagerError::IllegalState(error.to_string()))
    }

    pub fn on_user_unlocking(&self, user_id: i32) -> Result<(), SdkSandboxManagerError> {
        self.storage_owner()?;
        lock_unpoisoned(&self.inner.manager_handler)
            .as_ref()
            .ok_or_else(|| {
                SdkSandboxManagerError::NotReady(
                    "SDK Sandbox primary Handler is not attached".to_owned(),
                )
            })?
            .send_delayed(
                ManagerHandlerEvent::UserUnlocking(user_id),
                USER_UNLOCK_STORAGE_DELAY_MILLIS,
                MessageOptions::default(),
            )
            .map_err(|error| SdkSandboxManagerError::IllegalState(error.to_string()))
    }

    pub fn connection_status(&self, calling: &CallingKey) -> SandboxConnectionStatus {
        lock_unpoisoned(&self.inner.state)
            .connections
            .get(calling)
            .map(|connection| connection.status)
            .unwrap_or(SandboxConnectionStatus::NonExistent)
    }

    pub fn session_status(
        &self,
        calling: &CallingKey,
        sdk_name: &str,
    ) -> Option<LoadSessionStatus> {
        lock_unpoisoned(&self.inner.state)
            .sessions
            .get(calling)
            .and_then(|sessions| sessions.get(sdk_name))
            .map(|session| session.status)
    }

    pub fn notify_instrumentation_started(
        &self,
        calling: CallingKey,
    ) -> Result<(), SdkSandboxManagerError> {
        let storage = self.storage_owner()?;
        let spec = {
            let mut state = lock_unpoisoned(&self.inner.state);
            let spec = state
                .connections
                .get_mut(&calling)
                .map(|connection| connection.spec.clone());
            state.starting_instrumentations.insert(calling.clone());
            spec
        };
        if let Some(spec) = spec {
            let _ = self.inner.environment.unbind_sdk_sandbox_service(&spec);
        }
        let sandbox_uid = match self
            .inner
            .environment
            .sdk_sandbox_uid_for_client(calling.uid)
            .map_err(SdkSandboxManagerError::Environment)
        {
            Ok(uid) => uid,
            Err(error) => {
                lock_unpoisoned(&self.inner.state)
                    .starting_instrumentations
                    .remove(&calling);
                return Err(error);
            }
        };
        if let Err(error) = self
            .inner
            .environment
            .kill_sdk_sandbox_uid(sandbox_uid, "instrumentation started")
        {
            lock_unpoisoned(&self.inner.state)
                .starting_instrumentations
                .remove(&calling);
            return Err(SdkSandboxManagerError::Environment(error));
        }
        {
            let mut state = lock_unpoisoned(&self.inner.state);
            state.starting_instrumentations.remove(&calling);
            state.running_instrumentations.insert(calling.clone());
        }
        storage
            .notify_instrumentation_started(&calling)
            .map_err(SdkSandboxManagerError::Environment)?;
        Ok(())
    }

    pub fn notify_instrumentation_finished(&self, calling: &CallingKey) {
        let mut state = lock_unpoisoned(&self.inner.state);
        state.starting_instrumentations.remove(calling);
        state.running_instrumentations.remove(calling);
    }

    pub fn is_instrumentation_running(&self, calling: &CallingKey) -> bool {
        let state = lock_unpoisoned(&self.inner.state);
        state.starting_instrumentations.contains(calling)
            || state.running_instrumentations.contains(calling)
    }

    /// Exact U local-manager process name for SDK sandbox instrumentation.
    pub fn instrumentation_process_name(client_process_name: &str) -> String {
        format!("{client_process_name}{INSTRUMENTED_SANDBOX_PROCESS_NAME_SUFFIX}")
    }

    /// A sandbox process may not send any broadcasts on Android 14.
    ///
    /// AMS must first establish that the Binder caller is an SDK sandbox UID, then use this
    /// owner decision rather than maintaining a second allow-list.
    pub const fn sandbox_can_send_broadcast() -> bool {
        false
    }

    /// Applies the SDK Sandbox DeviceConfig gate for receiver registration.
    ///
    /// This mirrors `SdkSandboxManagerLocal.canRegisterBroadcastReceiver`: an empty filter is
    /// always rejected; when the gate is enabled, only non-exported registrations are allowed.
    pub fn sandbox_can_register_broadcast_receiver(
        &self,
        registration: SdkSandboxReceiverRegistration,
    ) -> bool {
        if registration.action_count == 0 {
            return false;
        }
        !lock_unpoisoned(&self.inner.state).broadcast_receiver_restrictions_enabled
            || !registration.exported
    }

    /// DeviceConfig bridge for `enforce_broadcast_receiver_restrictions`.
    pub fn set_broadcast_receiver_restrictions_enabled(&self, enabled: bool) {
        lock_unpoisoned(&self.inner.state).broadcast_receiver_restrictions_enabled = enabled;
    }

    /// DeviceConfig bridge for `enforce_content_provider_restrictions` consumed by D05.
    pub fn set_content_provider_restrictions_enabled(&self, enabled: bool) {
        lock_unpoisoned(&self.inner.state).content_provider_restrictions_enabled = enabled;
    }

    pub fn sandbox_can_access_content_provider(
        &self,
        calling_uid: u32,
    ) -> Result<bool, SdkSandboxManagerError> {
        let is_sandbox = self
            .inner
            .environment
            .client_uid_for_sdk_sandbox(calling_uid)
            .map_err(SdkSandboxManagerError::Environment)?
            .is_some();
        Ok(
            !is_sandbox
                || !lock_unpoisoned(&self.inner.state).content_provider_restrictions_enabled,
        )
    }

    /// DeviceConfig bridge for `sdksandbox_customized_sdk_context_enabled`.
    ///
    /// The value is sampled when a sandbox connects, matching the Java settings listener; a
    /// running process retains the value it was initialized with.
    pub fn set_customized_sdk_context_enabled(&self, enabled: bool) {
        lock_unpoisoned(&self.inner.state).customized_sdk_context_enabled = enabled;
    }

    /// Enforces the exact SDK-sandbox service target policy after AMS identified a sandbox caller.
    pub fn enforce_sdk_sandbox_service_target(
        &self,
        component_package_name: Option<&str>,
    ) -> Result<(), SdkSandboxManagerError> {
        let Some(component_package_name) = component_package_name else {
            return Err(SdkSandboxManagerError::Security(
                "SDK sandbox uid may not bind to or start an implicit service".to_owned(),
            ));
        };
        let allowed = self
            .inner
            .environment
            .is_sdk_sandbox_service_target_allowed(component_package_name)
            .map_err(SdkSandboxManagerError::Environment)?;
        if allowed {
            Ok(())
        } else {
            Err(SdkSandboxManagerError::Security(format!(
                "SDK sandbox uid may not bind to or start a service in {component_package_name}"
            )))
        }
    }

    /// Applies DeviceConfig's kill switch.
    pub fn set_kill_switch_enabled(&self, enabled: bool) {
        let specs = {
            let mut state = lock_unpoisoned(&self.inner.state);
            // API 34 stops running sandboxes only when the DeviceConfig value transitions to
            // enabled. Repeated observations of an already-enabled value must not create extra
            // stop/unbind operations. This transition also stops an emulator sandbox: API 34
            // exempts emulators only from *load admission* in `isSdkSandboxDisabled`, not from
            // the settings observer's `stopAllSandboxesLocked` side effect.
            let stop_sandboxes = enabled && !state.kill_switch_enabled;
            state.kill_switch_enabled = enabled;
            if stop_sandboxes {
                state
                    .connections
                    .values_mut()
                    .filter(|connection| {
                        matches!(
                            connection.status,
                            SandboxConnectionStatus::CreatePending
                                | SandboxConnectionStatus::Created
                        )
                    })
                    .map(|connection| connection.spec.clone())
                    .collect::<Vec<_>>()
            } else {
                Vec::new()
            }
        };
        for spec in specs {
            let _ = self.inner.environment.unbind_sdk_sandbox_service(&spec);
            let _ = self.inner.environment.stop_sdk_sandbox_service(&spec);
        }
    }

    fn is_sandbox_disabled(&self) -> bool {
        // API 34 initializes `mCheckedVisibilityPatch` and `mHasVisibilityPatch` to true: every U
        // device contains the WebView visibility fix, so the T-only sandbox callback is never
        // queried. Emulator products ignore DeviceConfig's kill switch.
        lock_unpoisoned(&self.inner.state).kill_switch_enabled
            && !self.inner.environment.is_emulator()
    }

    fn calling_key(
        &self,
        uid: u32,
        package_name: &str,
    ) -> Result<CallingKey, SdkSandboxManagerError> {
        if package_name.is_empty() {
            return Err(SdkSandboxManagerError::Security(
                "calling package name must not be empty".to_owned(),
            ));
        }
        let package_uid = self
            .inner
            .environment
            .package_uid(package_name, uid)
            .map_err(SdkSandboxManagerError::Environment)?;
        if package_uid != Some(uid) {
            return Err(SdkSandboxManagerError::Security(format!(
                "package {package_name} does not belong to uid {uid}"
            )));
        }
        Ok(CallingKey::new(uid, package_name))
    }

    fn enforce_permission(
        &self,
        permission: &str,
        pid: i32,
        uid: u32,
        denial: String,
    ) -> Result<(), SdkSandboxManagerError> {
        if self
            .inner
            .environment
            .has_permission(permission, pid, uid)
            .map_err(SdkSandboxManagerError::Environment)?
        {
            Ok(())
        } else {
            Err(SdkSandboxManagerError::Security(denial))
        }
    }

    fn enforce_foreground(&self, calling: &CallingKey) -> Result<(), SdkSandboxManagerError> {
        let sandbox_uid = self
            .inner
            .environment
            .sdk_sandbox_uid_for_client(calling.uid)
            .map_err(SdkSandboxManagerError::Environment)?;
        let client_importance = self
            .inner
            .environment
            .uid_importance(calling.uid)
            .map_err(SdkSandboxManagerError::Environment)?;
        let sandbox_importance = self
            .inner
            .environment
            .uid_importance(sandbox_uid)
            .map_err(SdkSandboxManagerError::Environment)?;
        if client_importance.min(sandbox_importance) <= IMPORTANCE_FOREGROUND {
            Ok(())
        } else {
            Err(SdkSandboxManagerError::Security(format!(
                "{} does not run in the foreground",
                calling.package_name
            )))
        }
    }

    fn load_sdk(
        &self,
        transaction: &BinderTransactionContext,
        package_name: &str,
        app_process_token: &SpIBinder,
        sdk_name: &str,
        parameters: &[u8],
        callback: Strong<dyn INativeLoadSdkCallback>,
    ) -> Result<(), SdkSandboxManagerError> {
        let calling = self.calling_key(transaction.calling_uid(), package_name)?;
        self.enforce_permission(
            INTERNET_PERMISSION,
            transaction.calling_pid(),
            calling.uid,
            format!("{} does not hold INTERNET permission", calling.package_name),
        )?;
        self.enforce_permission(
            ACCESS_NETWORK_STATE_PERMISSION,
            transaction.calling_pid(),
            calling.uid,
            format!(
                "{} does not hold ACCESS_NETWORK_STATE permission",
                calling.package_name
            ),
        )?;

        let _identity = BinderCallingIdentity::clear();
        self.enforce_foreground(&calling)?;
        if self.is_instrumentation_running(&calling) {
            return Err(SdkSandboxManagerError::Security(
                "currently running instrumentation of this SDK sandbox process".to_owned(),
            ));
        }

        let Some(resolved) = self
            .inner
            .environment
            .resolve_sdk(&calling, sdk_name)
            .map_err(SdkSandboxManagerError::Environment)?
        else {
            send_load_failure(
                &callback,
                load_error(
                    LOAD_SDK_NOT_FOUND,
                    format!("SDK {sdk_name} is not declared by {}", calling.package_name),
                ),
            );
            return Ok(());
        };
        if resolved.sdk_name != sdk_name
            || resolved.provider_package_name.is_empty()
            || resolved.provider_entrypoint.is_empty()
            || resolved.native_library_path.is_empty()
        {
            send_load_failure(
                &callback,
                load_error(
                    LOAD_SDK_NOT_FOUND,
                    format!("SDK {sdk_name} has invalid provider metadata"),
                ),
            );
            return Ok(());
        }

        let session_id = {
            let mut state = lock_unpoisoned(&self.inner.state);
            if let Some(previous) = state
                .sessions
                .get(&calling)
                .and_then(|sessions| sessions.get(sdk_name))
            {
                if matches!(
                    previous.status,
                    LoadSessionStatus::LoadPending | LoadSessionStatus::Loaded
                ) {
                    let message = if previous.status == LoadSessionStatus::Loaded {
                        format!("{sdk_name} has been loaded already")
                    } else {
                        format!("{sdk_name} is currently being loaded")
                    };
                    drop(state);
                    send_load_failure(&callback, load_error(LOAD_SDK_ALREADY_LOADED, message));
                    return Ok(());
                }
            }
            state.next_session_id = state.next_session_id.checked_add(1).ok_or_else(|| {
                SdkSandboxManagerError::IllegalState(
                    "SDK load session identity exhausted".to_owned(),
                )
            })?;
            let session_id = state.next_session_id;
            state.sessions.entry(calling.clone()).or_default().insert(
                sdk_name.to_owned(),
                LoadSession {
                    id: session_id,
                    resolved,
                    parameters: parameters.to_vec(),
                    callback: callback.clone(),
                    status: LoadSessionStatus::LoadPending,
                    dispatched: false,
                    sdk: None,
                },
            );
            session_id
        };

        if !self.register_for_app_death(&calling, callback.as_binder()) {
            self.on_app_death(&calling);
            return Ok(());
        }

        if let Err(error) = self.start_sdk_sandbox_if_needed(
            calling.clone(),
            app_process_token.clone(),
            sdk_name,
            session_id,
        ) {
            self.fail_one_session(
                &calling,
                sdk_name,
                session_id,
                load_error(LOAD_SDK_INTERNAL_ERROR, error.to_string()),
            );
        }
        Ok(())
    }

    fn register_for_app_death(&self, calling: &CallingKey, mut app_binder: SpIBinder) -> bool {
        loop {
            let mut state = lock_unpoisoned(&self.inner.state);
            if state.app_deaths.contains_key(calling) {
                return true;
            }
            if state.app_death_registrations_in_flight.contains(calling) {
                state = self
                    .inner
                    .app_death_registration_changed
                    .wait(state)
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                drop(state);
                continue;
            }
            state
                .app_death_registrations_in_flight
                .insert(calling.clone());
            break;
        }

        let death_recipient = if app_binder.is_remote() {
            let weak = Arc::downgrade(&self.inner);
            let key = calling.clone();
            let mut recipient = DeathRecipient::new(move || {
                if let Some(inner) = weak.upgrade() {
                    SdkSandboxManagerAuthority { inner }.on_app_death(&key);
                }
            });
            if app_binder.link_to_death(&mut recipient).is_err() {
                None
            } else {
                Some(recipient)
            }
        } else {
            None
        };
        let link_succeeded = !app_binder.is_remote() || death_recipient.is_some();
        let mut state = lock_unpoisoned(&self.inner.state);
        state.app_death_registrations_in_flight.remove(calling);
        let died_before_publication = state.app_deaths_before_publication.remove(calling);
        if link_succeeded && !died_before_publication {
            state.app_deaths.insert(
                calling.clone(),
                AppDeathRegistration {
                    _binder: app_binder,
                    _death_recipient: death_recipient,
                },
            );
        }
        self.inner.app_death_registration_changed.notify_all();
        link_succeeded && !died_before_publication
    }

    fn start_sdk_sandbox_if_needed(
        &self,
        calling: CallingKey,
        app_process_token: SpIBinder,
        sdk_name: &str,
        session_id: u64,
    ) -> Result<(), SdkSandboxManagerError> {
        enum InitialAction {
            Dispatch(Strong<dyn INativeSdkSandboxProcess>, u64, u64),
            Unavailable,
            Wait,
            NeedStart,
        }
        enum StartAction {
            Dispatch(Strong<dyn INativeSdkSandboxProcess>, u64, u64),
            Unavailable,
            Wait,
            Start(u64, SandboxProcessSpec),
        }
        // A callback Binder is the app-death anchor in AOSP. Do not start a sandbox after that
        // anchor has died, and keep the session ID in the check so a failed/dead load cannot
        // start a process for a later retry with the same SDK name.
        if !self.load_session_is_live(&calling, sdk_name, session_id) {
            return Ok(());
        }
        let initial_action = {
            let state = lock_unpoisoned(&self.inner.state);
            match state.connections.get(&calling) {
                Some(connection) if connection.status == SandboxConnectionStatus::Created => {
                    if connection.initializing {
                        InitialAction::Wait
                    } else if let Some(service) = connection.service.clone() {
                        InitialAction::Dispatch(
                            service,
                            connection.generation,
                            connection.endpoint_generation,
                        )
                    } else {
                        InitialAction::Unavailable
                    }
                }
                Some(connection) if connection.status == SandboxConnectionStatus::CreatePending => {
                    InitialAction::Wait
                }
                _ => InitialAction::NeedStart,
            }
        };
        let action = match initial_action {
            InitialAction::NeedStart => {
                // Package-owned process metadata is needed only when AOSP would really construct a
                // new sandbox connection. Existing/pending sandboxes must not be failed by an
                // unrelated repeat lookup.
                let client_process_name = self
                    .inner
                    .environment
                    .client_process_name(&calling)
                    .map_err(SdkSandboxManagerError::Environment)?;
                let sandbox_uid = self
                    .inner
                    .environment
                    .sdk_sandbox_uid_for_client(calling.uid)
                    .map_err(SdkSandboxManagerError::Environment)?;
                let spec = SandboxProcessSpec {
                    calling: calling.clone(),
                    sandbox_uid,
                    app_process_token,
                    process_name: format!("{client_process_name}{SANDBOX_PROCESS_NAME_SUFFIX}"),
                };
                let mut state = lock_unpoisoned(&self.inner.state);
                if !load_session_is_live_locked(&state, &calling, sdk_name, session_id) {
                    return Ok(());
                }
                match state.connections.get(&calling) {
                    Some(connection) if connection.status == SandboxConnectionStatus::Created => {
                        if connection.initializing {
                            StartAction::Wait
                        } else if let Some(service) = connection.service.clone() {
                            StartAction::Dispatch(
                                service,
                                connection.generation,
                                connection.endpoint_generation,
                            )
                        } else {
                            StartAction::Unavailable
                        }
                    }
                    Some(connection)
                        if connection.status == SandboxConnectionStatus::CreatePending =>
                    {
                        StartAction::Wait
                    }
                    _ => {
                        state.next_connection_generation = state
                            .next_connection_generation
                            .checked_add(1)
                            .ok_or_else(|| {
                                SdkSandboxManagerError::IllegalState(
                                    "SDK sandbox connection identity exhausted".to_owned(),
                                )
                            })?;
                        let generation = state.next_connection_generation;
                        state.connections.insert(
                            calling.clone(),
                            SandboxConnection {
                                status: SandboxConnectionStatus::CreatePending,
                                generation,
                                endpoint_generation: 0,
                                initializing: false,
                                spec: spec.clone(),
                                service: None,
                                _death_recipient: None,
                            },
                        );
                        StartAction::Start(generation, spec)
                    }
                }
            }
            InitialAction::Dispatch(service, generation, endpoint_generation) => {
                StartAction::Dispatch(service, generation, endpoint_generation)
            }
            InitialAction::Unavailable => StartAction::Unavailable,
            InitialAction::Wait => StartAction::Wait,
        };

        match action {
            StartAction::Dispatch(service, generation, endpoint_generation) => {
                self.dispatch_session(
                    &calling,
                    sdk_name,
                    session_id,
                    service,
                    generation,
                    endpoint_generation,
                );
                Ok(())
            }
            StartAction::Unavailable => {
                self.fail_one_session(
                    &calling,
                    sdk_name,
                    session_id,
                    load_error(
                        SDK_SANDBOX_PROCESS_NOT_AVAILABLE,
                        "SDK sandbox process is not available",
                    ),
                );
                Ok(())
            }
            StartAction::Wait => Ok(()),
            StartAction::Start(generation, spec) => {
                if !self.pending_connection_is_live(&calling, generation) {
                    return Ok(());
                }
                let storage = match self.storage_owner() {
                    Ok(storage) => storage,
                    Err(error) => {
                        self.binding_failed(&calling, generation, &error.to_string());
                        return Ok(());
                    }
                };
                if let Err(error) = storage.prepare_sdk_data_on_load(&calling) {
                    self.binding_failed(&calling, generation, &error);
                    return Ok(());
                }
                if !self.pending_connection_is_live(&calling, generation) {
                    return Ok(());
                }
                let started = match self.inner.environment.start_sdk_sandbox_service(&spec) {
                    Ok(started) => started,
                    Err(error) => {
                        self.binding_failed(&calling, generation, &error);
                        return Ok(());
                    }
                };
                if !started {
                    self.binding_failed(&calling, generation, "failed to start SDK sandbox");
                    return Ok(());
                }
                if !self.pending_connection_is_live(&calling, generation) {
                    // App death can race the AMS start. `on_app_death` normally performs this
                    // cleanup too; duplicate stop/unbind calls are intentionally harmless.
                    let _ = self.inner.environment.unbind_sdk_sandbox_service(&spec);
                    let _ = self.inner.environment.stop_sdk_sandbox_service(&spec);
                    return Ok(());
                }
                let connection: Arc<dyn SdkSandboxServiceConnection> =
                    Arc::new(ConnectionCallback {
                        manager: Arc::downgrade(&self.inner),
                        calling: calling.clone(),
                        generation,
                    });
                let bound = match self
                    .inner
                    .environment
                    .bind_sdk_sandbox_service(&spec, connection)
                {
                    Ok(bound) => bound,
                    Err(error) => {
                        // U starts before binding. A bind exception must not leave an unobserved
                        // START_NOT_STICKY sandbox process alive without a provider connection.
                        let _ = self.inner.environment.unbind_sdk_sandbox_service(&spec);
                        let _ = self.inner.environment.stop_sdk_sandbox_service(&spec);
                        self.binding_failed(&calling, generation, &error);
                        return Ok(());
                    }
                };
                if !bound {
                    let _ = self.inner.environment.unbind_sdk_sandbox_service(&spec);
                    let _ = self.inner.environment.stop_sdk_sandbox_service(&spec);
                    if self.pending_connection_is_live(&calling, generation) {
                        self.binding_failed(&calling, generation, "failed to bind SDK sandbox");
                    } else if let Some(endpoint_generation) =
                        self.current_endpoint_generation(&calling, generation)
                    {
                        // A synchronous callback followed by a false bind result is inconsistent;
                        // tear the generation down rather than retaining fake readiness.
                        self.on_sandbox_death(&calling, generation, endpoint_generation);
                    }
                } else if !self.connection_generation_is_live(&calling, generation) {
                    // App death can race the external AMS bind after the last pre-bind liveness
                    // check. AOSP serializes provider publication and app-death unbind under its
                    // provider lock; this Native owner deliberately consumes a narrow AMS
                    // adapter, so recheck after success and retire a bind that no longer has an
                    // app-death anchor.
                    let _ = self.inner.environment.unbind_sdk_sandbox_service(&spec);
                    let _ = self.inner.environment.stop_sdk_sandbox_service(&spec);
                }
                Ok(())
            }
        }
    }

    fn binding_failed(&self, calling: &CallingKey, generation: u64, message: &str) {
        let (callbacks, retired_death_recipient) = {
            let mut state = lock_unpoisoned(&self.inner.state);
            let retired_death_recipient;
            if let Some(connection) = state.connections.get_mut(calling) {
                if connection.generation != generation
                    || connection.status != SandboxConnectionStatus::CreatePending
                {
                    return;
                }
                connection.status = SandboxConnectionStatus::NonExistent;
                connection.initializing = false;
                connection.service = None;
                retired_death_recipient = connection._death_recipient.take();
            } else {
                return;
            }
            (
                fail_pending_locked(
                    &mut state,
                    calling,
                    load_error(LOAD_SDK_INTERNAL_ERROR, message),
                ),
                retired_death_recipient,
            )
        };
        drop(retired_death_recipient);
        deliver_failures(callbacks);
    }

    fn dispatch_session(
        &self,
        calling: &CallingKey,
        sdk_name: &str,
        session_id: u64,
        service: Strong<dyn INativeSdkSandboxProcess>,
        connection_generation: u64,
        endpoint_generation: u64,
    ) {
        let disabled = self.is_sandbox_disabled();
        if disabled {
            self.fail_one_session(
                calling,
                sdk_name,
                session_id,
                load_error(LOAD_SDK_SDK_SANDBOX_DISABLED, "SDK sandbox is disabled"),
            );
            return;
        }

        let (resolved, parameters) = {
            let mut state = lock_unpoisoned(&self.inner.state);
            let Some(session) = state
                .sessions
                .get_mut(calling)
                .and_then(|sessions| sessions.get_mut(sdk_name))
            else {
                return;
            };
            if session.id != session_id
                || session.status != LoadSessionStatus::LoadPending
                || session.dispatched
            {
                return;
            }
            session.dispatched = true;
            (session.resolved.clone(), session.parameters.clone())
        };
        let storage = match self.storage_owner() {
            Ok(storage) => storage,
            Err(error) => {
                self.fail_one_session(
                    calling,
                    sdk_name,
                    session_id,
                    load_error(LOAD_SDK_INTERNAL_ERROR, error.to_string()),
                );
                return;
            }
        };
        let data_dirs = match storage.sdk_data_dirs(calling, sdk_name) {
            Ok(data_dirs) => data_dirs,
            Err(error) => {
                self.fail_one_session(
                    calling,
                    sdk_name,
                    session_id,
                    load_error(LOAD_SDK_INTERNAL_ERROR, error),
                );
                return;
            }
        };
        let request = NativeSdkLoadRequest {
            clientPackageName: calling.package_name.clone(),
            sdkName: resolved.sdk_name,
            providerPackageName: resolved.provider_package_name,
            providerEntrypoint: resolved.provider_entrypoint,
            nativeLibraryPath: resolved.native_library_path,
            versionCode: resolved.version_code,
            ceDataDir: data_dirs.ce_data_dir,
            deDataDir: data_dirs.de_data_dir,
            parameters,
        };
        let sandbox_uid = {
            let state = lock_unpoisoned(&self.inner.state);
            state
                .connections
                .get(calling)
                .filter(|connection| {
                    connection.generation == connection_generation
                        && connection.endpoint_generation == endpoint_generation
                        && connection.status == SandboxConnectionStatus::Created
                        && !connection.initializing
                        && connection.service.is_some()
                })
                .map(|connection| connection.spec.sandbox_uid)
        };
        let Some(sandbox_uid) = sandbox_uid else {
            self.fail_one_session(
                calling,
                sdk_name,
                session_id,
                load_error(
                    SDK_SANDBOX_PROCESS_NOT_AVAILABLE,
                    "SDK sandbox connection changed before load dispatch",
                ),
            );
            return;
        };
        let callback = BnNativeLoadSdkInSandboxCallback::new_binder(
            ProcessLoadCallback {
                manager: Arc::downgrade(&self.inner),
                calling: calling.clone(),
                sdk_name: sdk_name.to_owned(),
                session_id,
                connection_generation,
                endpoint_generation,
                sandbox_uid,
            },
            BinderFeatures::default(),
        );
        if let Err(status) = service.r#loadSdk(&request, &callback) {
            let code = if status.transaction_error() == StatusCode::DEAD_OBJECT {
                SDK_SANDBOX_PROCESS_NOT_AVAILABLE
            } else {
                LOAD_SDK_INTERNAL_ERROR
            };
            self.fail_one_session(
                calling,
                sdk_name,
                session_id,
                load_error(code, format!("failed to load SDK in sandbox: {status:?}")),
            );
        }
    }

    fn fail_one_session(
        &self,
        calling: &CallingKey,
        sdk_name: &str,
        session_id: u64,
        error: NativeLoadSdkError,
    ) {
        let callback = {
            let mut state = lock_unpoisoned(&self.inner.state);
            let Some(session) = state
                .sessions
                .get_mut(calling)
                .and_then(|sessions| sessions.get_mut(sdk_name))
            else {
                return;
            };
            if session.id != session_id || session.status != LoadSessionStatus::LoadPending {
                return;
            }
            session.status = LoadSessionStatus::LoadFailed;
            Some(session.callback.clone())
        };
        if let Some(callback) = callback {
            send_load_failure(&callback, error);
        }
    }

    fn process_load_success(
        &self,
        calling: &CallingKey,
        sdk_name: &str,
        session_id: u64,
        wire: &NativeSandboxedSdk,
    ) {
        let Some(sdk_interface) = wire.sdkInterface.clone() else {
            self.fail_one_session(
                calling,
                sdk_name,
                session_id,
                load_error(LOAD_SDK_INTERNAL_ERROR, "SDK provider returned a null Binder"),
            );
            return;
        };
        let callback_and_wire = {
            let mut state = lock_unpoisoned(&self.inner.state);
            let Some(session) = state
                .sessions
                .get_mut(calling)
                .and_then(|sessions| sessions.get_mut(sdk_name))
            else {
                return;
            };
            if session.id != session_id || session.status != LoadSessionStatus::LoadPending {
                return;
            }
            let record = SandboxedSdkRecord {
                sdk_interface,
                sdk_name: session.resolved.sdk_name.clone(),
                provider_package_name: session.resolved.provider_package_name.clone(),
                version_code: session.resolved.version_code,
            };
            session.status = LoadSessionStatus::Loaded;
            session.sdk = Some(record.clone());
            Some((session.callback.clone(), record.to_wire()))
        };
        if let Some((callback, sdk)) = callback_and_wire {
            let _ = callback.r#onLoadSdkSuccess(&sdk, wall_time_millis());
        }
    }

    fn process_load_error(
        &self,
        calling: &CallingKey,
        sdk_name: &str,
        session_id: u64,
        process_error: &NativeLoadSdkError,
    ) {
        let stop_sandbox = process_error.errorCode == PROCESS_LOAD_INSTANTIATION_ERROR;
        let manager_code = match process_error.errorCode {
            PROCESS_LOAD_ALREADY_LOADED => LOAD_SDK_ALREADY_LOADED,
            PROCESS_LOAD_NOT_FOUND => LOAD_SDK_NOT_FOUND,
            PROCESS_LOAD_SDK_DEFINED_ERROR | LOAD_SDK_SDK_DEFINED_ERROR => {
                LOAD_SDK_SDK_DEFINED_ERROR
            }
            PROCESS_LOAD_PROVIDER_INIT_ERROR
            | PROCESS_LOAD_INSTANTIATION_ERROR
            | PROCESS_LOAD_INTERNAL_ERROR => LOAD_SDK_INTERNAL_ERROR,
            _ => LOAD_SDK_INTERNAL_ERROR,
        };
        if stop_sandbox {
            // `handleFailedSandboxInitialization` stops the unusable process before the app
            // receives its folded load failure.
            self.stop_connection(calling);
        }
        self.fail_one_session(
            calling,
            sdk_name,
            session_id,
            NativeLoadSdkError {
                errorCode: manager_code,
                message: process_error.message.clone(),
                extraInformation: process_error.extraInformation.clone(),
            },
        );
    }

    fn unload_sdk(
        &self,
        transaction: &BinderTransactionContext,
        package_name: &str,
        sdk_name: &str,
    ) -> Result<(), SdkSandboxManagerError> {
        let calling = self.calling_key(transaction.calling_uid(), package_name)?;
        let _identity = BinderCallingIdentity::clear();
        self.enforce_foreground(&calling)?;
        let (service, stop_after) = {
            let mut state = lock_unpoisoned(&self.inner.state);
            let Some(session) = state
                .sessions
                .get_mut(&calling)
                .and_then(|sessions| sessions.get_mut(sdk_name))
            else {
                return Ok(());
            };
            match session.status {
                LoadSessionStatus::LoadPending => {
                    return Err(SdkSandboxManagerError::IllegalArgument(format!(
                        "SDK {sdk_name} is currently being loaded - wait for the load callback"
                    )));
                }
                LoadSessionStatus::Loaded => session.status = LoadSessionStatus::Unloaded,
                LoadSessionStatus::LoadFailed | LoadSessionStatus::Unloaded => return Ok(()),
            }
            let service = state
                .connections
                .get(&calling)
                .filter(|connection| !connection.initializing)
                .and_then(|connection| connection.service.clone());
            let any_loaded = state
                .sessions
                .get(&calling)
                .map(|sessions| {
                    sessions
                        .values()
                        .any(|session| session.status == LoadSessionStatus::Loaded)
                })
                .unwrap_or(false);
            (service, !any_loaded)
        };
        if let Some(service) = service {
            let callback =
                BnNativeUnloadSdkCallback::new_binder(UnloadCallback, BinderFeatures::default());
            let _ = service.r#unloadSdk(sdk_name, &callback);
        }
        if stop_after {
            self.stop_connection(&calling);
        }
        Ok(())
    }

    fn loaded_sdks(&self, calling: &CallingKey) -> Vec<NativeSandboxedSdk> {
        lock_unpoisoned(&self.inner.state)
            .sessions
            .get(calling)
            .into_iter()
            .flat_map(|sessions| sessions.values())
            .filter(|session| session.status == LoadSessionStatus::Loaded)
            .filter_map(|session| session.sdk.as_ref().map(SandboxedSdkRecord::to_wire))
            .collect()
    }

    fn stop_connection(&self, calling: &CallingKey) {
        let spec = {
            let mut state = lock_unpoisoned(&self.inner.state);
            state.connections.get_mut(calling).and_then(|connection| {
                if matches!(
                    connection.status,
                    SandboxConnectionStatus::CreatePending | SandboxConnectionStatus::Created
                ) {
                    Some(connection.spec.clone())
                } else {
                    None
                }
            })
        };
        if let Some(spec) = spec {
            let _ = self.inner.environment.unbind_sdk_sandbox_service(&spec);
            let _ = self.inner.environment.stop_sdk_sandbox_service(&spec);
        }
    }

    fn on_service_connected(
        &self,
        calling: &CallingKey,
        generation: u64,
        service: Strong<dyn INativeSdkSandboxProcess>,
    ) {
        let (sandbox_uid, endpoint_generation) = {
            let mut state = lock_unpoisoned(&self.inner.state);
            // `SandboxServiceConnection` is retained across a disconnect. API 34 invokes
            // `onServiceConnected` again for that same connection after a sandbox restart, while
            // its provider keeps the connection status CREATED and clears only the endpoint.
            // Accept precisely that reconnect shape in addition to the initial pending bind.
            let reconnecting = state
                .connections
                .get(calling)
                .map(|connection| connection.status == SandboxConnectionStatus::Created)
                .unwrap_or(false);
            let valid_connection = state
                .connections
                .get(calling)
                .map(|connection| {
                    connection.generation == generation
                        && !connection.initializing
                        && matches!(
                            (connection.status, connection.service.is_some()),
                            (SandboxConnectionStatus::CreatePending, _)
                                | (SandboxConnectionStatus::Created, false)
                        )
                })
                .unwrap_or(false);
            if !valid_connection {
                return;
            }
            let Some(endpoint_generation) = state
                .next_endpoint_generation
                .checked_add(1)
            else {
                // The counter is only a stale-callback discriminator. Refusing this connection
                // is safer than reusing an identity after wraparound.
                return;
            };
            state.next_endpoint_generation = endpoint_generation;
            let sandbox_uid = {
                let Some(connection) = state.connections.get_mut(calling) else {
                    return;
                };
                connection.endpoint_generation = endpoint_generation;
                connection.initializing = true;
                connection.spec.sandbox_uid
            };
            if reconnecting {
                // Calls sent to the disconnected endpoint cannot complete the session for this
                // new endpoint. Make only unfinished loads eligible for dispatch once its
                // mandatory initialization succeeds; loaded sessions retain the Java provider's
                // state until a real Binder death performs the usual cleanup.
                if let Some(sessions) = state.sessions.get_mut(calling) {
                    for session in sessions.values_mut() {
                        if session.status == LoadSessionStatus::LoadPending {
                            session.dispatched = false;
                        }
                    }
                }
            }
            (sandbox_uid, endpoint_generation)
        };

        let mut binder = service.as_binder();
        let death_recipient = if binder.is_remote() {
            let weak = Arc::downgrade(&self.inner);
            let key = calling.clone();
            let mut recipient = DeathRecipient::new(move || {
                if let Some(inner) = weak.upgrade() {
                    SdkSandboxManagerAuthority { inner }.on_sandbox_death(
                        &key,
                        generation,
                        endpoint_generation,
                    );
                }
            });
            if binder.link_to_death(&mut recipient).is_err() {
                self.on_sandbox_death(calling, generation, endpoint_generation);
                return;
            }
            Some(recipient)
        } else {
            None
        };

        // A death recipient can run immediately after link_to_death succeeds. Retain the endpoint
        // and recipient while initialization is pending, but do not publish CREATED readiness
        // until the process explicitly confirms its mandatory D05 initialization.
        let retired_death_recipient = {
            let mut state = lock_unpoisoned(&self.inner.state);
            let Some(connection) = state.connections.get_mut(calling) else {
                return;
            };
            if connection.generation != generation
                || connection.endpoint_generation != endpoint_generation
                || !connection.initializing
                || connection.service.is_some()
            {
                return;
            }
            // Replacing this option drops/unlinks the old endpoint's death recipient only after
            // the new remote endpoint has linked successfully. Until then a disconnect still has
            // the original Binder death anchor.
            connection.service = Some(service.clone());
            std::mem::replace(&mut connection._death_recipient, death_recipient)
        };
        drop(retired_death_recipient);

        let sdk_to_service = BnNativeSdkToServiceCallback::new_binder(
            SdkToServiceCallback {
                manager: Arc::downgrade(&self.inner),
                calling: calling.clone(),
                connection_generation: generation,
                endpoint_generation,
                sandbox_uid,
            },
            BinderFeatures::default(),
        );
        let initialization_callback = BnNativeSdkSandboxProcessInitializationCallback::new_binder(
            ProcessInitializationCallback {
                manager: Arc::downgrade(&self.inner),
                calling: calling.clone(),
                connection_generation: generation,
                endpoint_generation,
                sandbox_uid,
            },
            BinderFeatures::default(),
        );
        let customized_sdk_context_enabled =
            lock_unpoisoned(&self.inner.state).customized_sdk_context_enabled;
        if service
            .r#initialize(
                &sdk_to_service,
                customized_sdk_context_enabled,
                &initialization_callback,
            )
            .is_err()
        {
            self.on_process_initialization_failed(
                calling,
                generation,
                endpoint_generation,
                "failed to initialize SDK sandbox",
            );
        }
    }

    fn on_process_initialized(
        &self,
        calling: &CallingKey,
        generation: u64,
        endpoint_generation: u64,
    ) {
        let (service, pending) = {
            let mut state = lock_unpoisoned(&self.inner.state);
            let Some(connection) = state.connections.get_mut(calling) else {
                return;
            };
            if connection.generation != generation
                || connection.endpoint_generation != endpoint_generation
                || !connection.initializing
                || !matches!(
                    connection.status,
                    SandboxConnectionStatus::CreatePending | SandboxConnectionStatus::Created
                )
            {
                return;
            }
            let Some(service) = connection.service.clone() else {
                return;
            };
            connection.initializing = false;
            connection.status = SandboxConnectionStatus::Created;
            let sessions = state
                .sessions
                .get(calling)
                .into_iter()
                .flat_map(|sessions| sessions.iter())
                .filter(|(_, session)| {
                    session.status == LoadSessionStatus::LoadPending && !session.dispatched
                })
                .map(|(name, session)| (name.clone(), session.id))
                .collect::<Vec<_>>();
            (service, sessions)
        };
        for (sdk_name, session_id) in pending {
            self.dispatch_session(
                calling,
                &sdk_name,
                session_id,
                service.clone(),
                generation,
                endpoint_generation,
            );
        }
    }

    fn on_process_initialization_failed(
        &self,
        calling: &CallingKey,
        generation: u64,
        endpoint_generation: u64,
        message: &str,
    ) {
        let status = {
            let state = lock_unpoisoned(&self.inner.state);
            state.connections.get(calling).and_then(|connection| {
                (connection.generation == generation
                    && connection.endpoint_generation == endpoint_generation
                    && connection.initializing)
                    .then_some(connection.status)
            })
        };
        let Some(status) = status else {
            return;
        };
        self.stop_connection(calling);
        match status {
            SandboxConnectionStatus::CreatePending => self.binding_failed(
                calling,
                generation,
                &format!("failed to initialize SDK sandbox: {message}"),
            ),
            // A reconnect retains the provider's CREATED status while the new process has not
            // completed initialization. Its failure must retire that endpoint rather than leave
            // an apparently ready connection with a failed process Binder.
            SandboxConnectionStatus::Created => {
                self.on_sandbox_death(calling, generation, endpoint_generation)
            }
            SandboxConnectionStatus::NonExistent => {}
        }
    }

    fn on_service_disconnected(&self, calling: &CallingKey, generation: u64) {
        let mut state = lock_unpoisoned(&self.inner.state);
        if let Some(connection) = state.connections.get_mut(calling) {
            if connection.generation == generation {
                connection.service = None;
                // Do not accept a late initialization callback from the endpoint that just
                // disconnected. A subsequent `onServiceConnected` reserves a new endpoint
                // generation and starts its own initialization.
                connection.initializing = false;
            }
        }
    }

    fn on_binding_died(&self, calling: &CallingKey, generation: u64) {
        let Some((spec, pending, endpoint_generation)) = ({
            let mut state = lock_unpoisoned(&self.inner.state);
            state.connections.get_mut(calling).and_then(|connection| {
                if connection.generation == generation {
                    Some((
                        connection.spec.clone(),
                        connection.status == SandboxConnectionStatus::CreatePending,
                        connection.endpoint_generation,
                    ))
                } else {
                    None
                }
            })
        }) else {
            return;
        };
        let _ = self.inner.environment.unbind_sdk_sandbox_service(&spec);
        let _ = self.inner.environment.stop_sdk_sandbox_service(&spec);
        if pending {
            self.binding_failed(calling, generation, "SDK sandbox binding died");
        } else {
            self.on_sandbox_death(calling, generation, endpoint_generation);
        }
    }

    fn on_sandbox_death(&self, calling: &CallingKey, generation: u64, endpoint_generation: u64) {
        let (kill_token, lifecycle_callbacks, load_failures, retired_death_recipient) = {
            let mut state = lock_unpoisoned(&self.inner.state);
            let (app_process_token, retired_death_recipient) = {
                let Some(connection) = state.connections.get_mut(calling) else {
                    return;
                };
                if connection.generation != generation
                    || connection.endpoint_generation != endpoint_generation
                    || connection.status == SandboxConnectionStatus::NonExistent
                {
                    return;
                }
                connection.status = SandboxConnectionStatus::NonExistent;
                connection.initializing = false;
                connection.service = None;
                (
                    connection.spec.app_process_token.clone(),
                    connection._death_recipient.take(),
                )
            };

            let had_loaded_sdk = state
                .sessions
                .get(calling)
                .map(|sessions| {
                    sessions
                        .values()
                        .any(|session| session.status == LoadSessionStatus::Loaded)
                })
                .unwrap_or(false);
            let app_alive = state.app_deaths.contains_key(calling);
            let has_lifecycle_callback_registry = state.lifecycle_callbacks.contains_key(calling);
            let kill_token = (app_alive && had_loaded_sdk && !has_lifecycle_callback_registry)
                .then_some(app_process_token);
            let lifecycle_callbacks = state
                .lifecycle_callbacks
                .get(calling)
                .map(|callbacks| {
                    callbacks
                        .iter()
                        .map(|registration| registration.callback.clone())
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let load_failures = state
                .sessions
                .remove(calling)
                .into_iter()
                .flat_map(|sessions| sessions.into_values())
                .filter(|session| session.status == LoadSessionStatus::LoadPending)
                .map(|session| {
                    (
                        session.callback,
                        load_error(
                            SDK_SANDBOX_PROCESS_NOT_AVAILABLE,
                            "could not load SDK because sandbox died",
                        ),
                    )
                })
                .collect::<Vec<_>>();
            (
                kill_token,
                lifecycle_callbacks,
                load_failures,
                retired_death_recipient,
            )
        };

        drop(retired_death_recipient);
        if let Some(token) = kill_token {
            let _ = self
                .inner
                .environment
                .kill_sdk_sandbox_client_app_process(&token);
        }
        for callback in lifecycle_callbacks {
            let _ = callback.r#onSdkSandboxDied();
        }
        deliver_failures(load_failures);
    }

    fn on_app_death(&self, calling: &CallingKey) {
        let (connection, lifecycle_callbacks, app_death) = {
            let mut state = lock_unpoisoned(&self.inner.state);
            if state.app_death_registrations_in_flight.contains(calling) {
                state.app_deaths_before_publication.insert(calling.clone());
            }
            let lifecycle_callbacks = state.lifecycle_callbacks.remove(calling);
            let app_death = state.app_deaths.remove(calling);
            state.sessions.remove(calling);
            (
                state.connections.remove(calling),
                lifecycle_callbacks,
                app_death,
            )
        };
        let spec = connection.as_ref().map(|connection| connection.spec.clone());
        // All three records can own DeathRecipients. Unlink only after releasing `state`.
        drop(connection);
        drop(lifecycle_callbacks);
        drop(app_death);
        if let Some(spec) = spec {
            let _ = self.inner.environment.unbind_sdk_sandbox_service(&spec);
            let _ = self.inner.environment.stop_sdk_sandbox_service(&spec);
        }
    }

    fn add_lifecycle_callback(
        &self,
        calling: CallingKey,
        callback: Strong<dyn INativeSdkSandboxProcessDeathCallback>,
    ) {
        // RemoteCallbackList serializes unregister/link/register for one list. Do the same without
        // holding the main authority state lock across Binder death-link operations.
        let _registration_guard = lock_unpoisoned(&self.inner.lifecycle_registration_lock);
        let callback_binder = callback.as_binder();
        let mut binder = callback_binder.clone();
        let (id, replaced_registration) = {
            let mut state = lock_unpoisoned(&self.inner.state);
            state.next_lifecycle_callback_id = match state.next_lifecycle_callback_id.checked_add(1)
            {
                Some(id) => id,
                None => return,
            };
            let id = state.next_lifecycle_callback_id;
            // API 34 publishes the per-caller RemoteCallbackList before attempting this
            // callback's death link. Keep the registry identity even when this particular
            // callback is already dead: an existing app-death anchor still proves that the app
            // is alive and must not be torn down by a failed additional registration.
            state
                .lifecycle_callbacks
                .entry(calling.clone())
                .or_default();
            // RemoteCallbackList registrations are keyed by Binder identity. Registering the
            // same Binder again first unregisters the old death recipient and replaces the
            // record; registrations are not reference-counted.
            let replaced_registration = state
                .lifecycle_callbacks
                .get_mut(&calling)
                .and_then(|callbacks| {
                    callbacks
                        .iter()
                        .position(|registration| registration.binder == callback_binder)
                        .map(|index| callbacks.remove(index))
                });
            state.lifecycle_registrations_in_flight.insert(id);
            (id, replaced_registration)
        };
        // Dropping a retained DeathRecipient can unlink it. Keep that Binder operation outside
        // the SDK Sandbox authority lock.
        drop(replaced_registration);
        let death_recipient = if binder.is_remote() {
            let weak = Arc::downgrade(&self.inner);
            let key = calling.clone();
            let mut recipient = DeathRecipient::new(move || {
                if let Some(inner) = weak.upgrade() {
                    let mut state = lock_unpoisoned(&inner.state);
                    let removed = state
                        .lifecycle_callbacks
                        .get_mut(&key)
                        .and_then(|callbacks| {
                            callbacks
                                .iter()
                                .position(|registration| registration.id == id)
                                .map(|index| callbacks.remove(index))
                        });
                    if removed.is_none() && state.lifecycle_registrations_in_flight.contains(&id) {
                        state.lifecycle_deaths_before_publication.insert(id);
                    }
                    drop(state);
                    drop(removed);
                }
            });
            if binder.link_to_death(&mut recipient).is_err() {
                None
            } else {
                Some(recipient)
            }
        } else {
            None
        };
        let link_succeeded = !binder.is_remote() || death_recipient.is_some();
        if link_succeeded {
            let mut state = lock_unpoisoned(&self.inner.state);
            state.lifecycle_registrations_in_flight.remove(&id);
            let died_before_publication = state.lifecycle_deaths_before_publication.remove(&id);
            if !died_before_publication {
                state
                    .lifecycle_callbacks
                    .entry(calling.clone())
                    .or_default()
                    .push(LifecycleCallbackRegistration {
                        id,
                        binder,
                        callback,
                        _death_recipient: death_recipient,
                    });
            }
        } else {
            let mut state = lock_unpoisoned(&self.inner.state);
            state.lifecycle_registrations_in_flight.remove(&id);
            state.lifecycle_deaths_before_publication.remove(&id);
        }
        // A failed callback registration is not by itself proof that the whole app died. AOSP
        // next uses that Binder only if it still needs an app-death anchor. If an earlier anchor
        // exists, the dead additional callback is simply absent and live sessions remain intact.
        if !self.register_for_app_death(&calling, callback_binder) {
            self.on_app_death(&calling);
        }
    }

    fn remove_lifecycle_callback(
        &self,
        calling: &CallingKey,
        callback: &Strong<dyn INativeSdkSandboxProcessDeathCallback>,
    ) {
        let _registration_guard = lock_unpoisoned(&self.inner.lifecycle_registration_lock);
        let binder = callback.as_binder();
        let removed = {
            let mut state = lock_unpoisoned(&self.inner.state);
            state
                .lifecycle_callbacks
                .get_mut(calling)
                .and_then(|callbacks| {
                    callbacks
                        .iter()
                        .position(|registration| registration.binder == binder)
                        .map(|index| callbacks.remove(index))
                })
        };
        drop(removed);
    }

    fn load_session_is_live(&self, calling: &CallingKey, sdk_name: &str, session_id: u64) -> bool {
        let state = lock_unpoisoned(&self.inner.state);
        load_session_is_live_locked(&state, calling, sdk_name, session_id)
    }

    fn pending_connection_is_live(&self, calling: &CallingKey, generation: u64) -> bool {
        let state = lock_unpoisoned(&self.inner.state);
        state.app_deaths.contains_key(calling)
            && state
                .connections
                .get(calling)
                .map(|connection| {
                    connection.generation == generation
                        && connection.status == SandboxConnectionStatus::CreatePending
                        && !connection.initializing
                })
                .unwrap_or(false)
    }

    fn connection_generation_is_live(&self, calling: &CallingKey, generation: u64) -> bool {
        let state = lock_unpoisoned(&self.inner.state);
        state.app_deaths.contains_key(calling)
            && state
                .connections
                .get(calling)
                .map(|connection| {
                    connection.generation == generation
                        && matches!(
                            connection.status,
                            SandboxConnectionStatus::CreatePending
                                | SandboxConnectionStatus::Created
                        )
                })
                .unwrap_or(false)
    }

    fn current_endpoint_generation(&self, calling: &CallingKey, generation: u64) -> Option<u64> {
        let state = lock_unpoisoned(&self.inner.state);
        if !state.app_deaths.contains_key(calling) {
            return None;
        }
        state.connections.get(calling).and_then(|connection| {
            (connection.generation == generation
                && connection.endpoint_generation != 0
                && matches!(
                    connection.status,
                    SandboxConnectionStatus::CreatePending | SandboxConnectionStatus::Created
                ))
            .then_some(connection.endpoint_generation)
        })
    }

    fn created_connection_is_live(
        &self,
        calling: &CallingKey,
        connection_generation: u64,
        endpoint_generation: u64,
    ) -> bool {
        let state = lock_unpoisoned(&self.inner.state);
        state.app_deaths.contains_key(calling)
            && state
                .connections
                .get(calling)
                .map(|connection| {
                    connection.generation == connection_generation
                        && connection.endpoint_generation == endpoint_generation
                        && connection.status == SandboxConnectionStatus::Created
                        && !connection.initializing
                        && connection.service.is_some()
                })
                .unwrap_or(false)
    }

    fn enforce_sandbox_process_caller(
        &self,
        transaction: &BinderTransactionContext,
        calling: &CallingKey,
        expected_uid: u32,
    ) -> binder::Result<()> {
        if transaction.calling_uid() == expected_uid {
            Ok(())
        } else {
            Err(Status::new_exception_str(
                ExceptionCode::SECURITY,
                Some(format!(
                    "uid {} is not the SDK sandbox uid for {}",
                    transaction.calling_uid(),
                    calling.package_name
                )),
            ))
        }
    }
}

impl SdkSandboxActivitySessionPolicy for SdkSandboxManagerAuthority {
    fn intercept_activity(
        &self,
        request: &SandboxActivityInterceptRequest,
    ) -> Result<Option<SandboxActivityProcess>, SdkSandboxManagerError> {
        let sandbox_package = self
            .inner
            .environment
            .sdk_sandbox_package_name()
            .map_err(SdkSandboxManagerError::Environment)?;
        if request.action != ACTION_START_SANDBOXED_ACTIVITY
            || request.target_package_name != sandbox_package
            || request
                .component_package_name
                .as_deref()
                .map_or(false, |package| package != sandbox_package)
        {
            return Ok(None);
        }
        let calling = self.calling_key(request.calling_uid, &request.calling_package_name)?;
        let client_process_name = self
            .inner
            .environment
            .client_process_name(&calling)
            .map_err(SdkSandboxManagerError::Environment)?;
        let uid = self
            .inner
            .environment
            .sdk_sandbox_uid_for_client(calling.uid)
            .map_err(SdkSandboxManagerError::Environment)?;
        Ok(Some(SandboxActivityProcess {
            uid,
            process_name: format!("{client_process_name}{SANDBOX_PROCESS_NAME_SUFFIX}"),
        }))
    }

    fn enforce_host_activity(
        &self,
        request: &SandboxActivityInterceptRequest,
    ) -> Result<(), SdkSandboxManagerError> {
        if self
            .inner
            .environment
            .client_uid_for_sdk_sandbox(request.calling_uid)
            .map_err(SdkSandboxManagerError::Environment)?
            .is_some()
        {
            return Err(SdkSandboxManagerError::Security(
                "SDK sandbox process may not host another sandbox Activity".to_owned(),
            ));
        }
        let sandbox_package = self
            .inner
            .environment
            .sdk_sandbox_package_name()
            .map_err(SdkSandboxManagerError::Environment)?;
        if request.action != ACTION_START_SANDBOXED_ACTIVITY {
            return Err(SdkSandboxManagerError::Security(format!(
                "SDK sandbox Activity intent must use {ACTION_START_SANDBOXED_ACTIVITY}"
            )));
        }
        if request.target_package_name != sandbox_package {
            return Err(SdkSandboxManagerError::Security(
                "SDK sandbox Activity intent must target the sandbox package".to_owned(),
            ));
        }
        if request
            .component_package_name
            .as_deref()
            .map_or(false, |package| package != sandbox_package)
        {
            return Err(SdkSandboxManagerError::Security(
                "SDK sandbox Activity component must belong to the sandbox package".to_owned(),
            ));
        }
        let calling = self.calling_key(request.calling_uid, &request.calling_package_name)?;
        let running = lock_unpoisoned(&self.inner.state)
            .connections
            .get(&calling)
            .map(|connection| {
                connection.status == SandboxConnectionStatus::Created
                    && !connection.initializing
                    && connection.service.is_some()
            })
            .unwrap_or(false);
        if !running {
            return Err(SdkSandboxManagerError::Security(format!(
                "no SDK sandbox process is running for uid {}",
                request.calling_uid
            )));
        }
        if !request.has_activity_handler_token {
            return Err(SdkSandboxManagerError::IllegalArgument(
                "SDK sandbox Activity intent has no registered Activity handler token".to_owned(),
            ));
        }
        Ok(())
    }

    fn sandbox_can_start_activity(&self, action: Option<&str>) -> bool {
        action.map_or(true, |action| action == ACTION_VIEW)
    }

    fn is_sdk_loaded(&self, calling: &CallingKey, sdk_name: &str) -> bool {
        self.session_status(calling, sdk_name) == Some(LoadSessionStatus::Loaded)
    }
}

struct ConnectionCallback {
    manager: Weak<ManagerInner>,
    calling: CallingKey,
    generation: u64,
}

impl ConnectionCallback {
    fn authority(&self) -> Option<SdkSandboxManagerAuthority> {
        self.manager
            .upgrade()
            .map(|inner| SdkSandboxManagerAuthority { inner })
    }
}

impl SdkSandboxServiceConnection for ConnectionCallback {
    fn on_service_connected(&self, service: Strong<dyn INativeSdkSandboxProcess>) {
        if let Some(manager) = self.authority() {
            manager.on_service_connected(&self.calling, self.generation, service);
        }
    }

    fn on_service_disconnected(&self) {
        if let Some(manager) = self.authority() {
            manager.on_service_disconnected(&self.calling, self.generation);
        }
    }

    fn on_binding_died(&self) {
        if let Some(manager) = self.authority() {
            manager.on_binding_died(&self.calling, self.generation);
        }
    }

    fn on_null_binding(&self) {
        if let Some(manager) = self.authority() {
            manager.stop_connection(&self.calling);
            manager.binding_failed(
                &self.calling,
                self.generation,
                "SDK sandbox returned null binding",
            );
        }
    }
}

struct ProcessInitializationCallback {
    manager: Weak<ManagerInner>,
    calling: CallingKey,
    connection_generation: u64,
    endpoint_generation: u64,
    sandbox_uid: u32,
}

impl Interface for ProcessInitializationCallback {}

impl INativeSdkSandboxProcessInitializationCallback for ProcessInitializationCallback {
    fn r#onInitializationComplete(&self) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        let Some(inner) = self.manager.upgrade() else {
            return Err(illegal_state("SDK Sandbox manager is no longer available"));
        };
        let authority = SdkSandboxManagerAuthority { inner };
        authority.enforce_sandbox_process_caller(&transaction, &self.calling, self.sandbox_uid)?;
        let _identity = BinderCallingIdentity::clear();
        authority.on_process_initialized(
            &self.calling,
            self.connection_generation,
            self.endpoint_generation,
        );
        Ok(())
    }

    fn r#onInitializationFailure(&self, message: &str) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        let Some(inner) = self.manager.upgrade() else {
            return Err(illegal_state("SDK Sandbox manager is no longer available"));
        };
        let authority = SdkSandboxManagerAuthority { inner };
        authority.enforce_sandbox_process_caller(&transaction, &self.calling, self.sandbox_uid)?;
        let _identity = BinderCallingIdentity::clear();
        authority.on_process_initialization_failed(
            &self.calling,
            self.connection_generation,
            self.endpoint_generation,
            message,
        );
        Ok(())
    }
}

struct ProcessLoadCallback {
    manager: Weak<ManagerInner>,
    calling: CallingKey,
    sdk_name: String,
    session_id: u64,
    connection_generation: u64,
    endpoint_generation: u64,
    sandbox_uid: u32,
}

impl Interface for ProcessLoadCallback {}

impl INativeLoadSdkInSandboxCallback for ProcessLoadCallback {
    fn r#onLoadSdkSuccess(&self, sdk: &NativeSandboxedSdk) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        let Some(inner) = self.manager.upgrade() else {
            return Err(illegal_state("SDK Sandbox manager is no longer available"));
        };
        let authority = SdkSandboxManagerAuthority { inner };
        authority.enforce_sandbox_process_caller(&transaction, &self.calling, self.sandbox_uid)?;
        if !authority.created_connection_is_live(
            &self.calling,
            self.connection_generation,
            self.endpoint_generation,
        ) {
            return Ok(());
        }
        let _identity = BinderCallingIdentity::clear();
        authority.process_load_success(&self.calling, &self.sdk_name, self.session_id, sdk);
        Ok(())
    }

    fn r#onLoadSdkError(&self, error: &NativeLoadSdkError) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        let Some(inner) = self.manager.upgrade() else {
            return Err(illegal_state("SDK Sandbox manager is no longer available"));
        };
        let authority = SdkSandboxManagerAuthority { inner };
        authority.enforce_sandbox_process_caller(&transaction, &self.calling, self.sandbox_uid)?;
        if !authority.created_connection_is_live(
            &self.calling,
            self.connection_generation,
            self.endpoint_generation,
        ) {
            return Ok(());
        }
        let _identity = BinderCallingIdentity::clear();
        authority.process_load_error(&self.calling, &self.sdk_name, self.session_id, error);
        Ok(())
    }
}

struct SdkToServiceCallback {
    manager: Weak<ManagerInner>,
    calling: CallingKey,
    connection_generation: u64,
    endpoint_generation: u64,
    sandbox_uid: u32,
}

impl Interface for SdkToServiceCallback {}

impl INativeSdkToServiceCallback for SdkToServiceCallback {
    fn r#getSandboxedSdks(
        &self,
        client_package_name: &str,
    ) -> binder::Result<Vec<NativeSandboxedSdk>> {
        let transaction = BinderTransactionContext::capture();
        let Some(inner) = self.manager.upgrade() else {
            return Err(illegal_state("SDK Sandbox manager is no longer available"));
        };
        let authority = SdkSandboxManagerAuthority { inner };
        authority.enforce_sandbox_process_caller(&transaction, &self.calling, self.sandbox_uid)?;
        if client_package_name != self.calling.package_name {
            return Err(Status::new_exception_str(
                ExceptionCode::SECURITY,
                Some(format!(
                    "sandbox for {} may not query SDKs loaded for {client_package_name}",
                    self.calling.package_name
                )),
            ));
        }
        if !authority.created_connection_is_live(
            &self.calling,
            self.connection_generation,
            self.endpoint_generation,
        ) {
            return Err(illegal_state("SDK Sandbox connection is no longer current"));
        }
        let _identity = BinderCallingIdentity::clear();
        Ok(authority.loaded_sdks(&self.calling))
    }

    fn r#logLatenciesFromSandbox(
        &self,
        system_server_to_sandbox_millis: i32,
        sandbox_millis: i32,
        method: i32,
        success: bool,
    ) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        let Some(inner) = self.manager.upgrade() else {
            return Err(illegal_state("SDK Sandbox manager is no longer available"));
        };
        let authority = SdkSandboxManagerAuthority { inner };
        authority.enforce_sandbox_process_caller(&transaction, &self.calling, self.sandbox_uid)?;
        if !authority.created_connection_is_live(
            &self.calling,
            self.connection_generation,
            self.endpoint_generation,
        ) {
            return Err(illegal_state("SDK Sandbox connection is no longer current"));
        }
        let _identity = BinderCallingIdentity::clear();
        authority.inner.environment.log_latency_from_sandbox(
            self.calling.uid,
            system_server_to_sandbox_millis,
            sandbox_millis,
            method,
            success,
        );
        Ok(())
    }
}

struct UnloadCallback;

impl Interface for UnloadCallback {}

impl INativeUnloadSdkCallback for UnloadCallback {
    fn r#onUnloadSdk(&self) -> binder::Result<()> {
        Ok(())
    }
}

struct NativeSdkSandboxManagerService {
    authority: SdkSandboxManagerAuthority,
}

impl Interface for NativeSdkSandboxManagerService {}

impl INativeSdkSandboxManager for NativeSdkSandboxManagerService {
    fn r#addSdkSandboxProcessDeathCallback(
        &self,
        calling_package_name: &str,
        _time_app_called_system_server: i64,
        callback: &Strong<dyn INativeSdkSandboxProcessDeathCallback>,
    ) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        let calling = self
            .authority
            .calling_key(transaction.calling_uid(), calling_package_name)
            .map_err(manager_status)?;
        self.authority
            .add_lifecycle_callback(calling, callback.clone());
        Ok(())
    }

    fn r#removeSdkSandboxProcessDeathCallback(
        &self,
        calling_package_name: &str,
        _time_app_called_system_server: i64,
        callback: &Strong<dyn INativeSdkSandboxProcessDeathCallback>,
    ) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        let calling = self
            .authority
            .calling_key(transaction.calling_uid(), calling_package_name)
            .map_err(manager_status)?;
        self.authority.remove_lifecycle_callback(&calling, callback);
        Ok(())
    }

    fn r#loadSdk(
        &self,
        calling_package_name: &str,
        app_process_token: &SpIBinder,
        sdk_name: &str,
        _time_app_called_system_server: i64,
        parameters: &[u8],
        callback: &Strong<dyn INativeLoadSdkCallback>,
    ) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        let callback_for_error = callback.clone();
        let result = catch_unwind(AssertUnwindSafe(|| {
            self.authority.load_sdk(
                &transaction,
                calling_package_name,
                app_process_token,
                sdk_name,
                parameters,
                callback.clone(),
            )
        }));
        match result {
            Ok(Ok(())) => {}
            Ok(Err(error)) => send_load_failure(
                &callback_for_error,
                load_error(LOAD_SDK_INTERNAL_ERROR, error.to_string()),
            ),
            Err(_) => send_load_failure(
                &callback_for_error,
                load_error(LOAD_SDK_INTERNAL_ERROR, "panic while loading SDK"),
            ),
        }
        Ok(())
    }

    fn r#unloadSdk(
        &self,
        calling_package_name: &str,
        sdk_name: &str,
        _time_app_called_system_server: i64,
    ) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        self.authority
            .unload_sdk(&transaction, calling_package_name, sdk_name)
            .map_err(manager_status)
    }

    fn r#getSandboxedSdks(
        &self,
        calling_package_name: &str,
        _time_app_called_system_server: i64,
    ) -> binder::Result<Vec<NativeSandboxedSdk>> {
        let transaction = BinderTransactionContext::capture();
        let calling = self
            .authority
            .calling_key(transaction.calling_uid(), calling_package_name)
            .map_err(manager_status)?;
        Ok(self.authority.loaded_sdks(&calling))
    }

    fn r#stopSdkSandbox(&self, calling_package_name: &str) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        let calling = self
            .authority
            .calling_key(transaction.calling_uid(), calling_package_name)
            .map_err(manager_status)?;
        self.authority
            .enforce_permission(
                STOP_SDK_SANDBOX_PERMISSION,
                transaction.calling_pid(),
                transaction.calling_uid(),
                format!("{calling_package_name} does not have permission to stop its SDK sandbox"),
            )
            .map_err(manager_status)?;
        let _identity = BinderCallingIdentity::clear();
        self.authority.stop_connection(&calling);
        Ok(())
    }

    fn r#logLatencyFromSystemServerToApp(
        &self,
        method: &str,
        latency_millis: i32,
    ) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        self.authority
            .inner
            .environment
            .log_latency_from_system_server_to_app(
                transaction.calling_uid(),
                method,
                latency_millis,
            );
        Ok(())
    }
}

fn fail_pending_locked(
    state: &mut State,
    calling: &CallingKey,
    error: NativeLoadSdkError,
) -> Vec<(Strong<dyn INativeLoadSdkCallback>, NativeLoadSdkError)> {
    let mut failures = Vec::new();
    if let Some(sessions) = state.sessions.get_mut(calling) {
        for session in sessions.values_mut() {
            if session.status == LoadSessionStatus::LoadPending {
                session.status = LoadSessionStatus::LoadFailed;
                failures.push((
                    session.callback.clone(),
                    NativeLoadSdkError {
                        errorCode: error.errorCode,
                        message: error.message.clone(),
                        extraInformation: error.extraInformation.clone(),
                    },
                ));
            }
        }
    }
    failures
}

fn load_session_is_live_locked(
    state: &State,
    calling: &CallingKey,
    sdk_name: &str,
    session_id: u64,
) -> bool {
    state.app_deaths.contains_key(calling)
        && state
            .sessions
            .get(calling)
            .and_then(|sessions| sessions.get(sdk_name))
            .map(|session| {
                session.id == session_id && session.status == LoadSessionStatus::LoadPending
            })
            .unwrap_or(false)
}

fn deliver_failures(failures: Vec<(Strong<dyn INativeLoadSdkCallback>, NativeLoadSdkError)>) {
    for (callback, error) in failures {
        send_load_failure(&callback, error);
    }
}

fn send_load_failure(callback: &Strong<dyn INativeLoadSdkCallback>, error: NativeLoadSdkError) {
    let _ = callback.r#onLoadSdkFailure(&error, wall_time_millis());
}

fn load_error(code: i32, message: impl Into<String>) -> NativeLoadSdkError {
    NativeLoadSdkError {
        errorCode: code,
        message: message.into(),
        extraInformation: Vec::new(),
    }
}

fn wall_time_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

fn manager_status(error: SdkSandboxManagerError) -> Status {
    match error {
        SdkSandboxManagerError::Security(message) => {
            Status::new_exception_str(ExceptionCode::SECURITY, Some(message))
        }
        SdkSandboxManagerError::IllegalArgument(message) => {
            Status::new_exception_str(ExceptionCode::ILLEGAL_ARGUMENT, Some(message))
        }
        SdkSandboxManagerError::IllegalState(message)
        | SdkSandboxManagerError::NotReady(message)
        | SdkSandboxManagerError::Environment(message) => {
            Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(message))
        }
    }
}

fn illegal_state(message: &str) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(message.to_owned()))
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}
