// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/SystemService.java
// Copyright (C) 2013 The Android Open Source Project

//! Native form of Android 14's `SystemService` and `SystemServiceManager` lifecycle.
//!
//! The manager owns only ordered lifecycle delivery. Android authority state remains in each
//! registered service, while user facts are resolved from the User owner through
//! [`TargetUserSource`]. User-start and completed-event parallelism is created and torn down at
//! the same event boundaries as AOSP; this module owns no permanent worker thread.

#[cfg(not(native_services_image))]
extern crate self as native_system_service;
#[cfg(not(native_services_image))]
extern crate native_system_server_init_thread_pool;
#[cfg(not(native_services_image))]
extern crate native_timings_trace_and_slog;

#[allow(unused_imports)] // Some consumers are feature/test gated.
#[cfg(target_os = "android")]
use native_framework::native_runtime_shutdown as runtime_shutdown;
#[cfg(not(target_os = "android"))]
use native_runtime_shutdown as runtime_shutdown;

use native_utf16::EncodeUtf16 as _;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicUsize, Ordering};
use std::sync::Arc;
#[cfg(test)]
use std::thread;
use std::time::Duration;
use crate::native_timings_trace_and_slog::TimingsTraceAndSlog;
#[cfg(not(target_os = "android"))]
use std::time::Instant;

/// Earliest boot phase delivered to system services.
pub const PHASE_WAIT_FOR_DEFAULT_DISPLAY: i32 = 100;
/// Phase that waits for SensorService availability.
pub const PHASE_WAIT_FOR_SENSOR_SERVICE: i32 = 200;
/// Lock-settings data is available.
pub const PHASE_LOCK_SETTINGS_READY: i32 = 480;
/// Core system services are ready for cross-service calls.
pub const PHASE_SYSTEM_SERVICES_READY: i32 = 500;
/// Device-specific services are ready.
pub const PHASE_DEVICE_SPECIFIC_SERVICES_READY: i32 = 520;
/// ActivityManager is ready and services may broadcast.
pub const PHASE_ACTIVITY_MANAGER_READY: i32 = 550;
/// Third-party processes may be started or bound.
pub const PHASE_THIRD_PARTY_APPS_CAN_START: i32 = 600;
/// Final system-service boot phase.
pub const PHASE_BOOT_COMPLETED: i32 = 1000;

/// `SystemService.UserCompletedEventType.EVENT_TYPE_USER_STARTING`.
pub const EVENT_TYPE_USER_STARTING: u32 = 1 << 0;
/// `SystemService.UserCompletedEventType.EVENT_TYPE_USER_UNLOCKED`.
pub const EVENT_TYPE_USER_UNLOCKED: u32 = 1 << 1;
/// `SystemService.UserCompletedEventType.EVENT_TYPE_USER_SWITCHING`.
pub const EVENT_TYPE_USER_SWITCHING: u32 = 1 << 2;

const SYSTEM_USER_ID: u32 = 0;
const DEFAULT_MAX_USER_POOL_THREADS: i32 = 3;
const SERVICE_CALL_WARN_TIME: Duration = Duration::from_millis(50);
const USER_POOL_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(30);

// AOSP keeps this process-global because bootstrap/core/other categorization belongs to the one
// SystemServer construction sequence rather than to an individual service instance.
static OTHER_SERVICES_START_INDEX: AtomicUsize = AtomicUsize::new(0);

pub use crate::native_system_server_init_thread_pool::{SystemServerInitFuture, SystemServerInitTaskError, SystemServerInitThreadPool, SystemServerInitThreadPoolError};

/// Immutable `SystemService.TargetUser` facts supplied by UserManagerInternal.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TargetUser {
    user_id: u32,
    full: bool,
    profile: bool,
    managed_profile: bool,
    pre_created: bool,
}

impl TargetUser {
    /// Constructs the exact immutable facts captured while a user is running.
    pub fn new(
        user_id: u32,
        full: bool,
        profile: bool,
        managed_profile: bool,
        pre_created: bool,
    ) -> Self {
        Self {
            user_id,
            full,
            profile,
            managed_profile,
            pre_created,
        }
    }

    /// Android user identifier.
    pub fn user_id(&self) -> u32 {
        self.user_id
    }

    /// Whether this is a full user.
    pub fn is_full(&self) -> bool {
        self.full
    }

    /// Whether this is any profile user.
    pub fn is_profile(&self) -> bool {
        self.profile
    }

    /// Whether this is specifically a managed profile.
    pub fn is_managed_profile(&self) -> bool {
        self.managed_profile
    }

    /// Whether this user was pre-created.
    pub fn is_pre_created(&self) -> bool {
        self.pre_created
    }
}

impl fmt::Display for TargetUser {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.user_id)
    }
}

/// User-owned source used where AOSP queries `UserManagerInternal.getUserInfo`.
pub trait TargetUserSource: Send + Sync + 'static {
    /// Returns immutable facts for an existing user, or `None` if the user does not exist.
    fn target_user(&self, user_id: u32) -> Result<Option<TargetUser>, String>;

    /// Queries the same User authority without erasing its original exceptional outcome.
    fn target_user_typed(&self, user_id: u32)
        -> Result<Option<TargetUser>, SystemServicePhaseFailure> {
        self.target_user(user_id).map_err(SystemServicePhaseFailure::Diagnostic)
    }
}

/// Bit set delivered to `SystemService.onUserCompletedEvent`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UserCompletedEventType(u32);

impl UserCompletedEventType {
    /// Creates a completed-event set. Unknown bits are retained like AOSP's `@IntDef` carrier.
    pub fn new(flags: u32) -> Self {
        Self(flags)
    }

    /// Raw event flags.
    pub fn flags(self) -> u32 {
        self.0
    }

    /// Includes completion of user starting.
    pub fn includes_user_starting(self) -> bool {
        self.0 & EVENT_TYPE_USER_STARTING != 0
    }

    /// Includes completion of user unlock.
    pub fn includes_user_unlocked(self) -> bool {
        self.0 & EVENT_TYPE_USER_UNLOCKED != 0
    }

    /// Includes completion of user switching.
    pub fn includes_user_switching(self) -> bool {
        self.0 & EVENT_TYPE_USER_SWITCHING != 0
    }

    fn trace_label(self) -> String {
        let mut label = "{".to_owned();
        if self.includes_user_switching() { label.push_str("|Switching"); }
        if self.includes_user_unlocked() { label.push_str("|Unlocked"); }
        if self.includes_user_starting() { label.push_str("|Starting"); }
        if label.len() > 1 { label.push('|'); }
        label.push('}');
        label
    }
}

/// Native system-service lifecycle implemented by each real owner.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SystemServicePhaseFailure {
    /// Legacy owner diagnostic, without an original exception capability.
    Diagnostic(String),
    /// The original owner failure and its shared Runtime lifetime/readout.
    Original(native_framework::native_handler_runtime::CallbackFailure),
}

/// Native system-service lifecycle implemented by each real owner.
pub trait SystemService: Send + Sync + 'static {
    /// Stable AOSP service class/owner name used for duplicate suppression and diagnostics.
    fn name(&self) -> &'static str;

    /// Starts and publishes the service. A failure aborts the SystemServer construction chain.
    fn on_start(&self) -> Result<(), String>;

    /// Starts with the original owner failure retained; legacy owners remain diagnostic-only.
    fn on_start_typed(&self) -> Result<(), SystemServicePhaseFailure> {
        self.on_start().map_err(SystemServicePhaseFailure::Diagnostic)
    }

    /// Delivers one strictly increasing boot phase.
    fn on_boot_phase(&self, _phase: i32) -> Result<(), String> {
        Ok(())
    }

    /// Delivers a phase without erasing an owner's original failure. Legacy implementations
    /// explicitly remain diagnostic-only; migrated owners override this entry directly.
    fn on_boot_phase_typed(&self, phase: i32) -> Result<(), SystemServicePhaseFailure> {
        self.on_boot_phase(phase).map_err(SystemServicePhaseFailure::Diagnostic)
    }

    /// Whether this service participates in lifecycle events for the user.
    fn is_user_supported(&self, _user: &TargetUser) -> bool {
        true
    }

    /// User start callback.
    fn on_user_starting(&self, _user: &TargetUser) -> Result<(), String> {
        Ok(())
    }

    /// Original user-start callback failure, consumed by SSM's catch(Exception)/Slog.wtf.
    /// A legacy String is a diagnostic, not a Throwable or evidence of its catch category.
    fn on_user_starting_typed(&self, user: &TargetUser) -> Result<(), SystemServicePhaseFailure> {
        self.on_user_starting(user).map_err(SystemServicePhaseFailure::Diagnostic)
    }

    /// User storage-unlocking callback.
    fn on_user_unlocking(&self, _user: &TargetUser) -> Result<(), String> {
        Ok(())
    }

    /// Original unlocking callback with the producer's owned exception, not a String class guess.
    fn on_user_unlocking_typed(&self, user: &TargetUser) -> Result<(), SystemServicePhaseFailure> {
        self.on_user_unlocking(user).map_err(SystemServicePhaseFailure::Diagnostic)
    }

    /// User unlocked callback.
    fn on_user_unlocked(&self, _user: &TargetUser) -> Result<(), String> {
        Ok(())
    }

    /// Original unlocked callback consumed by the same catch(Exception)/WTF boundary.
    fn on_user_unlocked_typed(&self, user: &TargetUser) -> Result<(), SystemServicePhaseFailure> {
        self.on_user_unlocked(user).map_err(SystemServicePhaseFailure::Diagnostic)
    }

    /// Foreground-user switch callback.
    fn on_user_switching(
        &self,
        _from: Option<&TargetUser>,
        _to: &TargetUser,
    ) -> Result<(), String> {
        Ok(())
    }

    /// Original same switching callback with its allocating owner's Throwable.
    fn on_user_switching_typed(&self, from: Option<&TargetUser>, to: &TargetUser)
        -> Result<(), SystemServicePhaseFailure> {
        self.on_user_switching(from, to).map_err(SystemServicePhaseFailure::Diagnostic)
    }

    /// User stopping callback while CE storage remains available.
    fn on_user_stopping(&self, _user: &TargetUser) -> Result<(), String> {
        Ok(())
    }

    /// Original stopping callback with its producer-owned Throwable/cause.
    /// Legacy owners keep their explicit String diagnostic; selected owners
    /// override this entry without erasing an original failure capability.
    fn on_user_stopping_typed(&self, user: &TargetUser)
        -> Result<(), SystemServicePhaseFailure> {
        self.on_user_stopping(user).map_err(SystemServicePhaseFailure::Diagnostic)
    }

    /// User stopped callback after process teardown.
    fn on_user_stopped(&self, _user: &TargetUser) -> Result<(), String> {
        Ok(())
    }

    /// Same stopped callback with the original owner error retained.
    fn on_user_stopped_typed(&self, user: &TargetUser) -> Result<(), SystemServicePhaseFailure> {
        self.on_user_stopped(user).map_err(SystemServicePhaseFailure::Diagnostic)
    }

    /// Non-urgent completion callback, allowed to run in AOSP's temporary lifecycle pool.
    fn on_user_completed_event(
        &self,
        _user: &TargetUser,
        _event: UserCompletedEventType,
    ) -> Result<(), String> {
        Ok(())
    }

    /// Original Completed Runnable failure. FutureTask, not an uncaught worker or SSM caller,
    /// captures an exception rethrown after the original WTF catch.
    fn on_user_completed_event_typed(&self, user: &TargetUser, event: UserCompletedEventType)
        -> Result<(), SystemServicePhaseFailure> {
        self.on_user_completed_event(user, event).map_err(SystemServicePhaseFailure::Diagnostic)
    }
}

/// Fatal lifecycle construction or precondition failure.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SystemServiceManagerError {
    /// No more services may be registered after the construction list is sealed.
    ServicesSealed,
    /// The selected original Class constructor failed before service registration.
    CreateOriginal {
        /// Original declared service class name, supplied by its typed factory.
        service: String,
        /// Original RuntimeException/InvocationTargetException/target cause chain,
        /// or an explicitly unavailable Native Throwable boundary left unchanged.
        failure: native_framework::native_handler_runtime::CallbackFailure,
    },
    /// A service's `onStart` failed.
    StartFailed {
        /// AOSP owner name of the service whose start callback failed.
        service: String,
        /// Owner-provided failure diagnostic.
        message: String,
    },
    /// Original registration or `onStart` failure, retaining its actual producer.
    StartOriginal {
        /// AOSP owner name.
        service: String,
        /// Original owner failure and lifetime/readout.
        failure: native_framework::native_handler_runtime::CallbackFailure,
    },
    /// Boot phases were delivered out of order.
    NonIncreasingBootPhase {
        /// Most recently delivered boot phase.
        current: i32,
        /// Non-increasing phase requested by the caller.
        requested: i32,
    },
    /// A service's boot-phase callback failed.
    BootPhaseFailed {
        /// AOSP owner name of the service whose phase callback failed.
        service: String,
        /// Boot phase being delivered.
        phase: i32,
        /// Owner-provided failure diagnostic.
        message: String,
    },
    /// A boot-phase callback retained its actual producer's failure.
    BootPhaseOriginal {
        /// AOSP owner name.
        service: String,
        /// Boot phase being delivered.
        phase: i32,
        /// Original failure, not a diagnostic reconstructed as a Throwable.
        failure: native_framework::native_handler_runtime::CallbackFailure,
    },
    /// UserManagerInternal-equivalent lookup failed.
    UserSource(String),
    /// User lookup failed before the per-service catch boundary.
    UserSourceOriginal(native_framework::native_handler_runtime::CallbackFailure),
    /// A current user callback or pool operation escaped with its actual failure.
    UserLifecycleOriginal {
        /// Original event label, including the pool-operation boundary when applicable.
        event: &'static str,
        /// Callback service or SystemServiceManager for executor operations.
        service: String,
        /// Actual user.
        user_id: u32,
        /// Same producer-owned failure; no exception category is inferred from text.
        failure: native_framework::native_handler_runtime::CallbackFailure,
    },
    /// Original validation, timing or init-pool failure from boot-phase delivery.
    BootPhaseOperation(native_framework::native_handler_runtime::CallbackFailure),
}

impl fmt::Display for SystemServiceManagerError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ServicesSealed => formatter.write_str("system-service construction is sealed"),
            Self::CreateOriginal { service, failure } => {
                write!(formatter, "failed to create service {service}: {failure}")
            }
            Self::StartFailed { service, message } => {
                write!(formatter, "failed to start service {service}: {message}")
            }
            Self::StartOriginal { service, failure } => {
                write!(formatter, "failed to start service {service}: {failure}")
            }
            Self::NonIncreasingBootPhase { current, requested } => write!(
                formatter,
                "next boot phase {requested} must be larger than current phase {current}"
            ),
            Self::BootPhaseFailed {
                service,
                phase,
                message,
            } => write!(
                formatter,
                "service {service} failed during boot phase {phase}: {message}"
            ),
            Self::BootPhaseOriginal { service, phase, failure } => write!(
                formatter, "service {service} failed during boot phase {phase}: {failure}"),
            Self::UserSource(message) => write!(formatter, "User owner lookup failed: {message}"),
            Self::UserSourceOriginal(failure) => write!(formatter, "User owner lookup failed: {failure}"),
            Self::UserLifecycleOriginal { event, service, user_id, failure } => write!(formatter,
                "on{event}User-{user_id} for {service}: {failure}"),
            Self::BootPhaseOperation(message) => {
                write!(
                    formatter,
                    "SystemServiceManager boot phase failed: {message}"
                )
            }
        }
    }
}

impl SystemServiceManagerError {
    /// Transfers this lifecycle error into SystemServer's goingCallback/init-task carrier.
    /// Typed callbacks retain their original producer's exception and readout, including
    /// the selected constructor/onStart RuntimeException wrappers already applied below.
    /// Boot-phase and other unconverted catch wrappers remain separate incomplete paths.
    /// Other Native manager errors remain owned opaque exceptional outcomes, never success.
    pub fn into_init_task_error(self) -> SystemServerInitTaskError {
        let message = self.to_string();
        let failure = match self {
            Self::CreateOriginal { failure, .. } | Self::BootPhaseOriginal { failure, .. } | Self::StartOriginal { failure, .. }
                | Self::UserSourceOriginal(failure)
                | Self::UserLifecycleOriginal { failure, .. } | Self::BootPhaseOperation(failure) => failure,
            error => native_framework::native_handler_runtime::CallbackFailure::new(error),
        };
        SystemServerInitTaskError::from_callback_failure(message, failure)
    }

    /// Borrows the actual phase failure for the outer SystemServer exception boundary.
    pub fn original_failure(&self) -> Option<&native_framework::native_handler_runtime::CallbackFailure> {
        match self {
            Self::CreateOriginal { failure, .. } | Self::BootPhaseOriginal { failure, .. } | Self::StartOriginal { failure, .. }
                | Self::UserSourceOriginal(failure)
                | Self::UserLifecycleOriginal { failure, .. } | Self::BootPhaseOperation(failure) => Some(failure),
            _ => None,
        }
    }
}

impl std::error::Error for SystemServiceManagerError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.original_failure().map(|failure| failure as _)
    }
}

#[derive(Clone, Copy)]
enum UserLifecycleEvent {
    Starting,
    Unlocking,
    Unlocked,
    Switching,
    Stopping,
    Stopped,
    Completed(UserCompletedEventType),
}

impl UserLifecycleEvent {
    fn label(self) -> &'static str {
        match self {
            Self::Starting => "Start",
            Self::Unlocking => "Unlocking",
            Self::Unlocked => "Unlocked",
            Self::Switching => "Switch",
            Self::Stopping => "Stop",
            Self::Stopped => "Cleanup",
            Self::Completed(_) => "CompletedEvent",
        }
    }
}

/// Ordered owner of Android's system-service lifecycle callbacks.
pub struct SystemServiceManager {
    user_source: Arc<dyn TargetUserSource>,
    user_source_ready: bool,
    services: Vec<Arc<dyn SystemService>>,
    service_names: HashSet<&'static str>,
    sealed: bool,
    current_phase: SystemServiceBootState,
    target_users: HashMap<u32, TargetUser>,
    current_user: Option<TargetUser>,
    safe_mode: SystemServiceSafeMode,
    runtime_restarted: bool,
    runtime_start_elapsed_time_millis: u64,
    runtime_start_uptime_millis: u64,
    user_pool_threads: i32,
    system_directory: Option<PathBuf>,
}

/// Read-only lease of this same SystemServiceManager's current boot phase. Consumers such as
/// QuotaTracker query it from their original Handler thread; no Host-owned boot flag is copied.
#[derive(Clone)]
pub struct SystemServiceBootState(Arc<AtomicI32>);

/// Read-only view of this SAME manager's mSafeMode. A SystemService reads it at
/// its original phase, after WMS detection; it is neither a global nor a copy.
#[derive(Clone)]
pub struct SystemServiceSafeMode(Arc<AtomicBool>);
impl SystemServiceSafeMode {
    /// Original SystemService.isSafeMode at the current callback time.
    pub fn is_safe_mode(&self) -> bool { self.0.load(Ordering::Acquire) }
}

impl SystemServiceBootState {
    /// Original LocalServices lookup retains this same manager's live phase allocation.
    #[cfg(target_os = "android")]
    pub fn original_local_is_boot_completed() -> Option<bool> {
        let service = native_framework::native_local_services::LocalService::get(
            "com.android.server.SystemServiceManager")?;
        Some(unsafe { (service.table::<SystemServiceBootTable>().is_boot_completed)(service.context()) })
    }
    /// Mirrors SystemServiceManager.isBootCompleted at the time of this call.
    pub fn is_boot_completed(&self) -> bool {
        self.0.load(Ordering::Acquire) >= PHASE_BOOT_COMPLETED
    }

    /// Current phase of the same lifecycle owner, initially -1.
    pub fn current_phase(&self) -> i32 { self.0.load(Ordering::Acquire) }
}

#[cfg(target_os = "android")]
#[repr(C)]
struct SystemServiceBootTable {
    is_boot_completed: unsafe fn(*mut std::ffi::c_void) -> bool,
}
#[cfg(target_os = "android")]
unsafe fn original_boot_completed(context: *mut std::ffi::c_void) -> bool {
    (*context.cast::<SystemServiceBootState>()).is_boot_completed()
}
#[cfg(target_os = "android")]
static SYSTEM_SERVICE_BOOT_TABLE: SystemServiceBootTable = SystemServiceBootTable {
    is_boot_completed: original_boot_completed,
};

impl SystemServiceManager {
    /// SystemServer's original addService, following setStartInfo; no separate phase state.
    #[cfg(target_os = "android")]
    pub fn publish_original_local_service(&self) -> Result<(), native_framework::native_local_services::DuplicateService> {
        let root = Arc::new(self.current_phase.clone());
        let result = unsafe { native_framework::native_local_services::add_service_owned(
            "com.android.server.SystemServiceManager", root,
            (&SYSTEM_SERVICE_BOOT_TABLE as *const SystemServiceBootTable).cast()) };
        if result == 0 { Ok(()) } else { Err(native_framework::native_local_services::DuplicateService) }
    }
    /// Constructs the lifecycle owner around the real User authority projection, using
    /// Runtime's configured processor count. A real sysconf errno is returned unchanged;
    /// non-positive counts are retained until the original fixed-pool construction.
    pub fn new(
        user_source: Arc<dyn TargetUserSource>,
    ) -> Result<Self, runtime_shutdown::ProcessorQueryError> {
        let available = runtime_shutdown::available_processors()?;
        Ok(Self {
            user_source,
            user_source_ready: false,
            services: Vec::new(),
            service_names: HashSet::new(),
            sealed: false,
            current_phase: SystemServiceBootState(Arc::new(AtomicI32::new(-1))),
            target_users: HashMap::new(),
            current_user: None,
            safe_mode: SystemServiceSafeMode(Arc::new(AtomicBool::new(false))),
            runtime_restarted: false,
            runtime_start_elapsed_time_millis: 0,
            runtime_start_uptime_millis: 0,
            user_pool_threads: available.min(DEFAULT_MAX_USER_POOL_THREADS),
            system_directory: None,
        })
    }

    /// `SystemServiceManager.ensureSystemDir` on the one SystemServer lifecycle owner.
    ///
    /// The path is retained before the first mkdirs attempt. AOSP ignores mkdirs' boolean result;
    /// the actual storage consumer reports subsequent open/write failures. Later calls do not
    /// retry directory creation or replace the captured Environment root.
    pub fn ensure_system_directory(&mut self) -> Result<PathBuf, String> {
        if let Some(directory) = &self.system_directory {
            return Ok(directory.clone());
        }
        let directory = native_framework::AndroidUserStorageEnvironment::
            from_process_environment()?.data_system_directory();
        self.system_directory = Some(directory.clone());
        let _ = std::fs::create_dir_all(&directory);
        Ok(directory)
    }

    /// Original startService(Class) with only its VM constructor lookup lowered
    /// to the actual statically declared public Context constructor. Log/Trace
    /// precede construction; duplicate checks still happen AFTER each constructor.
    /// The callback is synchronous and gains no Send, thread or static requirement.
    pub fn start_service_factory<T: SystemService>(
        &mut self,
        name: &'static str,
        make: impl FnOnce() -> Result<Arc<T>, native_framework::native_handler_runtime::CallbackFailure>,
    ) -> Result<Arc<T>, SystemServiceManagerError> {
        let result = (|| {
            native_framework::native_log_output::info_record(native_framework::native_log_output::SYSTEM,
                "SystemServiceManager", &format!("Starting {name}"));
            if native_framework::native_trace_client::is_tag_enabled(1 << 19) {
                native_framework::native_trace_client::trace_begin(1 << 19, Some(&format!("StartService {name}")));
            }
            let service = make().map_err(|failure| SystemServiceManagerError::CreateOriginal {
                service: name.to_owned(), failure: wrap_constructor_failure(name, failure),
            })?;
            let instance: Arc<dyn SystemService> = service.clone();
            self.start_service(instance)?;
            // The original Class overload returns THIS new object even when
            // startService(instance) found an already-started class name.
            Ok(service)
        })();
        // Original Class overload has an unconditional finally, including
        // constructor/onStart failure and duplicate-service return.
        native_framework::native_trace_client::trace_end(1 << 19);
        result
    }

    /// Registers the service before invoking `onStart`, exactly as AOSP does.
    ///
    /// Returns `false` for an already-started service name.
    pub fn start_service(
        &mut self,
        service: Arc<dyn SystemService>,
    ) -> Result<bool, SystemServiceManagerError> {
        if self.sealed {
            #[cfg(target_os = "android")]
            return Err(SystemServiceManagerError::StartOriginal {
                service: service.name().to_owned(),
                failure: native_framework::native_throwable_sdk::unsupported_operation_message(None),
            });
            #[cfg(not(target_os = "android"))]
            return Err(SystemServiceManagerError::ServicesSealed);
        }
        let name = service.name();
        if self.service_names.contains(name) {
            native_framework::native_log_output::info_record(native_framework::native_log_output::SYSTEM,
                "SystemServiceManager", &format!("Not starting an already started service {name}"));
            return Ok(false);
        }
        self.service_names.insert(name);
        self.services.push(Arc::clone(&service));
        let started = native_framework::native_handler_runtime::elapsed_realtime_millis();
        service
            .on_start_typed()
            .map_err(|failure| match failure {
                SystemServicePhaseFailure::Diagnostic(message) => SystemServiceManagerError::StartFailed {
                    service: name.to_owned(), message,
                },
                SystemServicePhaseFailure::Original(failure) => SystemServiceManagerError::StartOriginal {
                    service: name.to_owned(), failure: wrap_on_start_failure(name, failure),
                },
            })?;
        let elapsed = native_framework::native_handler_runtime::elapsed_realtime_millis().wrapping_sub(started);
        if elapsed > SERVICE_CALL_WARN_TIME.as_millis() as u64 {
            native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM,
                "SystemServiceManager", &format!("Service {name} took {elapsed} ms in onStart"));
        }
        Ok(true)
    }

    /// Disallows later service registration after SystemServer construction is complete.
    pub fn seal_started_services(&mut self) {
        // AOSP replaces mServiceClassnames with Collections.emptySet(). Keep the
        // service list, but retire its now-unused duplicate-suppression allocation.
        self.service_names = HashSet::new();
        self.sealed = true;
    }

    /// Delivers the original phase prefix using the caller's SAME timing stack.
    /// The host fixture lacks Android timing effects and is not Native verification.
    pub fn start_boot_phase(&self,
        #[cfg(target_os = "android")] t: &mut crate::native_timings_trace_and_slog::TimingsTraceAndSlog,
        phase: i32) -> Result<(), SystemServiceManagerError> {
        let current = self.current_phase.current_phase();
        if phase <= current {
            #[cfg(target_os = "android")]
            return Err(SystemServiceManagerError::BootPhaseOperation(
                native_framework::native_throwable_sdk::illegal_argument_message(Some(
                    &"Next phase must be larger than previous".to_utf16_vec()))));
            #[cfg(not(target_os = "android"))]
            return Err(SystemServiceManagerError::NonIncreasingBootPhase { current, requested: phase });
        }
        self.current_phase.0.store(phase, Ordering::Release);
        #[cfg(target_os = "android")]
        native_framework::native_log_output::info_record(native_framework::native_log_output::SYSTEM,
            "SystemServiceManager", &format!("Starting phase {}", self.current_phase.current_phase()));
        let result: Result<(), SystemServiceManagerError> = (|| {
            #[cfg(target_os = "android")]
            t.trace_begin(&format!("OnBootPhase_{phase}"))
                .map_err(SystemServiceManagerError::BootPhaseOperation)?;
            let service_len = self.services.len();
            for service in &self.services[..service_len] {
                #[cfg(target_os = "android")]
                let started = native_framework::native_handler_runtime::elapsed_realtime_millis();
                #[cfg(not(target_os = "android"))]
                let started = Instant::now();
                #[cfg(target_os = "android")]
                t.trace_begin(&format!("OnBootPhase_{phase}_{}", service.name()))
                    .map_err(SystemServiceManagerError::BootPhaseOperation)?;
                // A nested phase can advance mCurrentPhase. The original callback and catch
                // reread that field; the trace name and final phase-1000 test use this argument.
                service.on_boot_phase_typed(self.current_phase.current_phase()).map_err(|failure| {
                    let current = self.current_phase.current_phase();
                    match failure {
                        SystemServicePhaseFailure::Diagnostic(message) =>
                            SystemServiceManagerError::BootPhaseFailed {
                                service: service.name().to_owned(), phase: current, message,
                            },
                        SystemServicePhaseFailure::Original(failure) =>
                            SystemServiceManagerError::BootPhaseOriginal {
                                service: service.name().to_owned(), phase: current,
                                failure: wrap_boot_phase_failure(service.name(), current, failure),
                            },
                    }
                })?;
                #[cfg(target_os = "android")]
                {
                    let elapsed = native_framework::native_handler_runtime::elapsed_realtime_millis()
                        .wrapping_sub(started);
                    warn_if_too_long(Duration::from_millis(elapsed), service.name(), "onBootPhase");
                    t.trace_end().map_err(SystemServiceManagerError::BootPhaseOperation)?;
                }
                #[cfg(not(target_os = "android"))]
                warn_if_too_long(started.elapsed(), service.name(), "onBootPhase");
            }
            Ok(())
        })();
        // The Java finally executes ONE end, including a failing begin/callback/end.
        // It does not synthesize another per-service finally or roll back mCurrentPhase.
        #[cfg(target_os = "android")]
        t.trace_end().map_err(SystemServiceManagerError::BootPhaseOperation)?;
        result?;
        if phase == PHASE_BOOT_COMPLETED {
            #[cfg(target_os = "android")]
            t.log_duration("TotalBootTime", native_framework::native_handler_runtime::uptime_millis()
                .wrapping_sub(self.runtime_start_uptime_millis) as i64)
                .map_err(SystemServiceManagerError::BootPhaseOperation)?;
            SystemServerInitThreadPool::shutdown().map_err(|error| {
                SystemServiceManagerError::BootPhaseOperation(error.into_callback_failure())
            })?;
        }
        Ok(())
    }

    /// Whether `PHASE_BOOT_COMPLETED` has been reached.
    pub fn is_boot_completed(&self) -> bool {
        self.current_phase.is_boot_completed()
    }

    /// Current delivered boot phase, initially `-1`.
    pub fn current_phase(&self) -> i32 {
        self.current_phase.current_phase()
    }

    /// A read-only view of this manager's same phase scalar for original LocalServices consumers.
    pub fn boot_state(&self) -> SystemServiceBootState { self.current_phase.clone() }

    /// Marks the boundary after bootstrap/core services for user-start parallelization.
    pub fn update_other_services_start_index(&self) {
        if !self.is_boot_completed() {
            OTHER_SERVICES_START_INDEX.store(self.services.len(), Ordering::Release);
        }
    }

    /// Mirrors API-34 `SystemServiceManager.preSystemReady()`.
    ///
    /// Native construction already receives the one User-owned projection instead of looking it
    /// up through Java `LocalServices`, but it becomes usable at the same AMS-owned lifecycle
    /// boundary. Repeated calls simply refresh the same cached authority in AOSP and are therefore
    /// idempotent here.
    pub fn pre_system_ready(&mut self) {
        self.user_source_ready = true;
    }

    /// Whether AMS has activated the cached User authority through `preSystemReady`.
    pub fn is_pre_system_ready(&self) -> bool {
        self.user_source_ready
    }

    /// Sets SystemServer's runtime start facts.
    pub fn set_start_info(
        &mut self,
        runtime_restarted: bool,
        elapsed_time_millis: u64,
        uptime_millis: u64,
    ) {
        self.runtime_restarted = runtime_restarted;
        self.runtime_start_elapsed_time_millis = elapsed_time_millis;
        self.runtime_start_uptime_millis = uptime_millis;
    }

    /// Whether this SystemServer is a runtime restart.
    pub fn is_runtime_restarted(&self) -> bool {
        self.runtime_restarted
    }

    /// Elapsed-realtime timestamp captured at SystemServer construction.
    pub fn runtime_start_elapsed_time_millis(&self) -> u64 {
        self.runtime_start_elapsed_time_millis
    }

    /// Uptime timestamp captured at SystemServer construction.
    pub fn runtime_start_uptime_millis(&self) -> u64 {
        self.runtime_start_uptime_millis
    }

    /// Sets the safe-mode result after WindowManager detection.
    pub fn set_safe_mode(&mut self, safe_mode: bool) {
        self.safe_mode.0.store(safe_mode, Ordering::Release);
    }

    /// Returns the current safe-mode result.
    pub fn is_safe_mode(&self) -> bool {
        self.safe_mode.is_safe_mode()
    }

    /// Share only the original manager field with an actual SystemService.
    pub fn safe_mode_state(&self) -> SystemServiceSafeMode { self.safe_mode.clone() }

    /// Original onUserStarting: newTargetUser precedes duplicate-system-user filtering.
    pub fn on_user_starting(&mut self, timing: &mut TimingsTraceAndSlog, user_id: u32)
        -> Result<(), SystemServiceManagerError> {
        let target = self.resolve_user(user_id)?;
        if user_id == SYSTEM_USER_ID && self.target_users.contains_key(&user_id) {
            native_framework::native_log_output::error_record(native_framework::native_log_output::SYSTEM,
                "SystemServiceManager", "Skipping starting system user twice");
            return Ok(());
        }
        self.target_users.insert(user_id, target.clone());
        let _ = native_framework::native_event_log_client::write_event_int32(30082, user_id as i32);
        self.dispatch_user(timing, UserLifecycleEvent::Starting, None, target)
    }

    /// EventLog precedes target lookup, including the original missing-user failure.
    pub fn on_user_unlocking(&self, user_id: u32) -> Result<(), SystemServiceManagerError> {
        let _ = native_framework::native_event_log_client::write_event_int32(30084, user_id as i32);
        self.dispatch_existing(UserLifecycleEvent::Unlocking, user_id)
    }
    /// Original completed unlock boundary.
    pub fn on_user_unlocked(&self, user_id: u32) -> Result<(), SystemServiceManagerError> {
        let _ = native_framework::native_event_log_client::write_event_int32(30085, user_id as i32);
        self.dispatch_existing(UserLifecycleEvent::Unlocked, user_id)
    }
    /// Original previous-user selection and current-user assignment, before dispatch.
    pub fn on_user_switching(&mut self, from_user_id: u32, to_user_id: u32)
        -> Result<(), SystemServiceManagerError> {
        use native_framework::native_event_log_client::{write_event_array, EventItem};
        let _ = write_event_array(30083, Some(&[EventItem::Int32(from_user_id as i32),
            EventItem::Int32(to_user_id as i32)]));
        if let Some(current) = &self.current_user {
            if current.user_id() != from_user_id {
                native_framework::native_log_wtf::wtf_message(native_framework::native_log_wtf::SYSTEM,
                    "SystemServiceManager", &format!("switchUser({},{}): mCurrentUser is {}, it should be {}",
                        from_user_id as i32, to_user_id as i32, current, from_user_id as i32))
                    .map_err(|error| SystemServiceManagerError::UserSourceOriginal(error.into_callback_failure()))?;
            }
        }
        let previous = match &self.current_user {
            Some(current) => current.clone(),
            None => self.resolve_user(from_user_id)?,
        };
        // AOSP assigns null before checking it. A failed switch must not retain the old user.
        self.current_user = self.target_users.get(&to_user_id).cloned();
        let current = self.current_user.clone().ok_or_else(|| missing_target_user(to_user_id))?;
        let mut timing = TimingsTraceAndSlog::new_async()
            .map_err(|failure| lifecycle_failure(UserLifecycleEvent::Switching, &current, "SystemServiceManager", failure))?;
        self.dispatch_user(&mut timing, UserLifecycleEvent::Switching, Some(previous), current)
    }
    /// Original stopping event, before its target lookup and serial callbacks.
    pub fn on_user_stopping(&self, user_id: u32) -> Result<(), SystemServiceManagerError> {
        let _ = native_framework::native_event_log_client::write_event_int32(30086, user_id as i32);
        self.dispatch_existing(UserLifecycleEvent::Stopping, user_id)
    }
    /// Remove the cached target only after the original cleanup callbacks return normally.
    pub fn on_user_stopped(&mut self, user_id: u32) -> Result<(), SystemServiceManagerError> {
        let _ = native_framework::native_event_log_client::write_event_int32(30087, user_id as i32);
        self.dispatch_existing(UserLifecycleEvent::Stopped, user_id)?;
        self.target_users.remove(&user_id);
        Ok(())
    }
    /// Delayed completion logs even when zero flags or a stopped/unknown user cause a return.
    pub fn on_user_completed_event(&self, user_id: u32, flags: u32)
        -> Result<(), SystemServiceManagerError> {
        use native_framework::native_event_log_client::{write_event_array, EventItem};
        let _ = write_event_array(30088, Some(&[EventItem::Int32(user_id as i32), EventItem::Int32(flags as i32)]));
        if flags == 0 { return Ok(()); }
        let Some(target) = self.target_users.get(&user_id).cloned() else { return Ok(()); };
        let event = UserLifecycleEvent::Completed(UserCompletedEventType::new(flags));
        let mut timing = TimingsTraceAndSlog::new_async()
            .map_err(|failure| lifecycle_failure(event, &target, "SystemServiceManager", failure))?;
        self.dispatch_user(&mut timing, event, None, target)
    }
    fn resolve_user(&self, user_id: u32) -> Result<TargetUser, SystemServiceManagerError> {
        if !self.user_source_ready {
            return Err(SystemServiceManagerError::UserSourceOriginal(
                native_framework::native_throwable_sdk::null_pointer_failure()));
        }
        self.user_source.target_user_typed(user_id).map_err(|failure| match failure {
            SystemServicePhaseFailure::Diagnostic(message) => SystemServiceManagerError::UserSource(message),
            SystemServicePhaseFailure::Original(failure) => SystemServiceManagerError::UserSourceOriginal(failure),
        })?.ok_or_else(|| SystemServiceManagerError::UserSourceOriginal(
            native_framework::native_throwable_sdk::illegal_state_message(Some(
                &format!("No UserInfo for {}", user_id as i32).to_utf16_vec()))))
    }
    fn dispatch_existing(&self, event: UserLifecycleEvent, user_id: u32)
        -> Result<(), SystemServiceManagerError> {
        let target = self.target_users.get(&user_id).cloned().ok_or_else(|| missing_target_user(user_id))?;
        let mut timing = TimingsTraceAndSlog::new_async()
            .map_err(|failure| lifecycle_failure(event, &target, "SystemServiceManager", failure))?;
        self.dispatch_user(&mut timing, event, None, target)
    }

    fn dispatch_user(
        &self,
        trace: &mut TimingsTraceAndSlog,
        event: UserLifecycleEvent,
        previous: Option<TargetUser>,
        current: TargetUser,
    ) -> Result<(), SystemServiceManagerError> {
        trace.trace_begin(&format!("ssm.{}User-{}", event.label(), current.user_id() as i32))
            .map_err(|failure| lifecycle_failure(event, &current, "SystemServiceManager", failure))?;
        native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM, "SystemServiceManager",
            &format!("Calling on{}User {}{}", event.label(), current.user_id(),
                previous.as_ref().map_or(String::new(), |user| format!(" (from {user})"))));
        let use_pool = match event {
            UserLifecycleEvent::Starting => {
                !native_framework::native_activity_manager_framework::is_low_ram_device_static()
                    .map_err(|error| lifecycle_failure(event, &current, "SystemServiceManager",
                        error))?
                    && current.user_id() != SYSTEM_USER_ID
            }
            UserLifecycleEvent::Completed(_) => true,
            _ => false,
        };
        // Original pool creation is before service support filtering, even when no service
        // submits a task. The sole DefaultThreadFactory owns its process-wide name counter.
        let pool = if use_pool {
            let size = self.user_pool_threads;
            Some(native_framework::native_thread_pool_executor::RustThreadPool::lbq_with_default_factory(
                size, size, 0).map_err(|error| lifecycle_failure(event, &current,
                    "SystemServiceManager", error))?)
        } else { None };
        let other_start = OTHER_SERVICES_START_INDEX.load(Ordering::Acquire);
        for (index, service) in self.services.iter().enumerate() {
            let supported = service.is_user_supported(&current)
                || previous
                    .as_ref()
                    .map_or(false, |user| service.is_user_supported(user));
            if !supported {
                native_framework::native_log_output::info_record(native_framework::native_log_output::SYSTEM,
                    "SystemServiceManager", &format!("Skipping {}User-{} on {}", event.label(),
                        current.user_id() as i32, service.name()));
                continue;
            }
            let submit = use_pool
                && match event {
                    UserLifecycleEvent::Starting => index >= other_start,
                    UserLifecycleEvent::Completed(_) => true,
                    _ => false,
                };
            if submit {
                let service_task = Arc::clone(service);
                let previous = previous.clone();
                let current_task = current.clone();
                // Retain the same old trace, not a submission-time depth snapshot.
                let old_trace = trace.clone();
                let runnable = crate::native_system_server_init_thread_pool::owned_user_callable(Box::new(move || {
                    let result = (|| {
                        let mut timing = old_trace.copy_for_current_thread().map_err(|failure|
                            lifecycle_failure(event, &current_task, service_task.name(), failure))?;
                        call_user_event(&mut timing, service_task.as_ref(), event, previous.as_ref(), &current_task, true)
                    })();
                    match result {
                        Ok(()) => native_framework::native_future_task::Completion::normal(
                            native_framework::native_future_task::Value::null()),
                        Err(error) => error.into_init_task_error().exception().clone(),
                    }
                }));
                let pool = pool.as_ref().expect("selected original pool");
                if let Err(error) = pool.submit_callable(runnable) {
                    report_user_lifecycle_failure(service.name(), &current, event,
                        SystemServicePhaseFailure::Original(error))?;
                }
            } else {
                call_user_event(trace, service.as_ref(), event, previous.as_ref(), &current, false)?;
            }
        }
        if let Some(pool) = pool {
            pool.shutdown().map_err(|error| lifecycle_failure(event, &current,
                "SystemServiceManager", error))?;
            let terminated = match pool.await_termination(USER_POOL_SHUTDOWN_TIMEOUT.as_nanos() as i64) {
                Ok(terminated) => terminated,
                Err(error) => {
                    let interrupted = native_framework::native_throwable_sdk::borrowed_readout(&error)
                        .is_some_and(|readout| unsafe { readout.root().map_or(false, |view|
                            (*view.description).class_name() == Some("java.lang.InterruptedException")) });
                    if !interrupted {
                        return Err(lifecycle_failure(event, &current, "SystemServiceManager", error));
                    }
                    report_user_lifecycle_failure("(user lifecycle threadpool was interrupted)",
                        &current, event, SystemServicePhaseFailure::Original(error))?;
                    false
                }
            };
            if !terminated {
                let message = format!("SystemService failure: Failure reporting {} of user {} to service (user lifecycle threadpool was not terminated)",
                    event.label(), current);
                native_framework::native_log_wtf::wtf_message(native_framework::native_log_wtf::SYSTEM, "SystemServiceManager", &message)
                    .map_err(|error| lifecycle_failure(event, &current, "SystemServiceManager",
                        error.into_callback_failure()))?;
            }
        }
        trace.trace_end().map_err(|failure| lifecycle_failure(event, &current, "SystemServiceManager", failure))?;
        Ok(())
    }
}

fn release_cause(cause: native_throwable_print_abi::Cause) {
    if let Some(release) = cause.release { unsafe { release(cause.context); } }
}

fn wrap_constructor_failure(name: &str,
    failure: native_framework::native_handler_runtime::CallbackFailure)
    -> native_framework::native_handler_runtime::CallbackFailure {
    // No Rust diagnostic can manufacture a Throwable or its cause. The raw
    // constructor failure independently owns this borrowed original readout.
    let Some(readout) = native_framework::native_throwable_sdk::borrowed_readout(&failure) else { return failure; };
    if readout.context.is_null()
        || (readout.operations.root_view.is_none() && readout.operations.leaf_view.is_none()) { return failure; }
    let target = native_framework::native_throwable_sdk::invocation_target_exception_cause(Some(&failure));
    let Some(cause) = native_framework::native_throwable_sdk::retained_cause(&target) else { return target; };
    // An Error/RuntimeException thrown while constructing the wrapper is not
    // the selected checked InvocationTargetException and must escape unchanged.
    if cause.readout.context.is_null() || cause.readout.operations.java_error
        || cause.readout.operations.thread_death || cause.readout.operations.runtime_exception {
        release_cause(cause); return target;
    }
    let message: Vec<_> = format!("Failed to create service {name}: service constructor threw an exception")
        .to_utf16_vec();
    native_framework::native_throwable_sdk::runtime_exception_message_cause(Some(&message), cause)
}

fn wrap_boot_phase_failure(name: &str, phase: i32,
    failure: native_framework::native_handler_runtime::CallbackFailure)
    -> native_framework::native_handler_runtime::CallbackFailure {
    if !native_framework::native_throwable_sdk::is_exception(&failure) { return failure; }
    let Some(cause) = native_framework::native_throwable_sdk::retained_cause(&failure)
        else { return failure; };
    let message = format!("Failed to boot service {name}: onBootPhase threw an exception during phase {phase}")
        .to_utf16_vec();
    native_framework::native_throwable_sdk::runtime_exception_message_cause(Some(&message), cause)
}

fn wrap_on_start_failure(name: &str,
    failure: native_framework::native_handler_runtime::CallbackFailure)
    -> native_framework::native_handler_runtime::CallbackFailure {
    let Some(cause) = native_framework::native_throwable_sdk::retained_cause(&failure) else { return failure; };
    if cause.readout.context.is_null() || !cause.readout.operations.runtime_exception
        || cause.readout.operations.java_error || cause.readout.operations.thread_death {
        release_cause(cause); return failure;
    }
    let message: Vec<_> = format!("Failed to start service {name}: onStart threw an exception").to_utf16_vec();
    native_framework::native_throwable_sdk::runtime_exception_message_cause(Some(&message), cause)
}

fn call_user_event(
    trace: &mut TimingsTraceAndSlog,
    service: &dyn SystemService,
    event: UserLifecycleEvent,
    previous: Option<&TargetUser>,
    current: &TargetUser,
    pooled: bool,
) -> Result<(), SystemServiceManagerError> {
    let completed = match event {
        UserLifecycleEvent::Completed(flags) => format!("_{}", flags.trace_label()),
        _ => String::new(),
    };
    trace.trace_begin(&format!("ssm.on{}User-{}{}_{}", event.label(),
        current.user_id(), completed, service.name())).map_err(|failure|
            lifecycle_failure(event, current, service.name(), failure))?;
    // Only the original Runnable has a finally. The synchronous onUser branch must not
    // traceEnd after an Error or a secondary failure in its catch body.
    let result = call_user_event_body(service, event, previous, current, pooled);
    if pooled || result.is_ok() {
        trace.trace_end().map_err(|failure| lifecycle_failure(event, current, service.name(), failure))?;
    }
    result
}

fn call_user_event_body(
    service: &dyn SystemService,
    event: UserLifecycleEvent,
    previous: Option<&TargetUser>,
    current: &TargetUser,
    pooled: bool,
) -> Result<(), SystemServiceManagerError> {
    let started = native_framework::native_handler_runtime::elapsed_realtime_millis();
    let result = match event {
        UserLifecycleEvent::Starting => service.on_user_starting_typed(current),
        UserLifecycleEvent::Unlocking => service.on_user_unlocking_typed(current),
        UserLifecycleEvent::Unlocked => service.on_user_unlocked_typed(current),
        UserLifecycleEvent::Switching => service.on_user_switching_typed(previous, current),
        UserLifecycleEvent::Stopping => service.on_user_stopping_typed(current),
        UserLifecycleEvent::Stopped => service.on_user_stopped_typed(current),
        UserLifecycleEvent::Completed(completed) => {
            service.on_user_completed_event_typed(current, completed)
        }
    };
    if let Err(failure) = result {
        report_user_lifecycle_failure(service.name(), current, event, failure.clone())?;
        if matches!(event, UserLifecycleEvent::Completed(_)) {
            let SystemServicePhaseFailure::Original(failure) = failure else {
                unreachable!("unclassified failure cannot pass catch(Exception)");
            };
            return Err(lifecycle_failure(event, current, service.name(), failure));
        }
        if pooled { return Ok(()); } // warnIfTooLong was inside Starting Runnable's try.
    }
    let elapsed = native_framework::native_handler_runtime::elapsed_realtime_millis().wrapping_sub(started);
    if elapsed > SERVICE_CALL_WARN_TIME.as_millis() as u64 {
        native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "SystemServiceManager", &format!(
            "Service {} took {} ms in on{}User-{}", service.name(), elapsed, event.label(), current.user_id()));
    }
    Ok(())
}

fn lifecycle_failure(event: UserLifecycleEvent, user: &TargetUser, service: &str,
    failure: native_framework::native_handler_runtime::CallbackFailure) -> SystemServiceManagerError {
    SystemServiceManagerError::UserLifecycleOriginal { event: event.label(),
        service: service.to_owned(), user_id: user.user_id(), failure }
}

fn report_user_lifecycle_failure(service: &str, user: &TargetUser, event: UserLifecycleEvent,
    failure: SystemServicePhaseFailure) -> Result<(), SystemServiceManagerError> {
    let failure = match failure {
        SystemServicePhaseFailure::Original(failure) => failure,
        SystemServicePhaseFailure::Diagnostic(message) => return Err(lifecycle_failure(event, user,
            service, native_framework::native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Other, message)))),
    };
    if !native_framework::native_throwable_sdk::is_exception(&failure) {
        return Err(lifecycle_failure(event, user, service, failure));
    }
    let Some(cause) = native_framework::native_throwable_sdk::retained_cause(&failure)
        else { return Err(lifecycle_failure(event, user, service, failure)); };
    let message = format!("SystemService failure: Failure reporting {} of user {} to service {}",
        event.label(), user, service);
    unsafe { native_framework::native_log_wtf::wtf_exception(native_framework::native_log_wtf::SYSTEM,
        "SystemServiceManager", &message, cause) }.map(|_| ()).map_err(|error|
            lifecycle_failure(event, user, service, error.into_callback_failure()))
}

fn missing_target_user(user_id: u32) -> SystemServiceManagerError {
    SystemServiceManagerError::UserSourceOriginal(native_framework::native_throwable_sdk::illegal_state_message(
        Some(&format!("No TargetUser for {}", user_id as i32).to_utf16_vec())))
}

fn warn_if_too_long(duration: Duration, service: &str, operation: &str) {
    if duration > SERVICE_CALL_WARN_TIME {
        #[cfg(target_os = "android")]
        native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM,
            "SystemServiceManager", &format!("Service {service} took {} ms in {operation}", duration.as_millis()));
        #[cfg(not(target_os = "android"))]
        log::warn!("Service {service} took {} ms in {operation}", duration.as_millis());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, AtomicUsize};
    fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
        mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    struct Users;

    impl TargetUserSource for Users {
        fn target_user(&self, user_id: u32) -> Result<Option<TargetUser>, String> {
            Ok((user_id <= 10).then(|| {
                TargetUser::new(user_id, user_id != 10, user_id == 10, user_id == 10, false)
            }))
        }
    }

    struct RecordingService {
        name: &'static str,
        events: Arc<Mutex<Vec<String>>>,
        support_profiles: bool,
        active: Arc<AtomicUsize>,
        overlapped: Arc<AtomicBool>,
    }

    impl RecordingService {
        fn new(name: &'static str, events: Arc<Mutex<Vec<String>>>) -> Self {
            Self {
                name,
                events,
                support_profiles: true,
                active: Arc::new(AtomicUsize::new(0)),
                overlapped: Arc::new(AtomicBool::new(false)),
            }
        }
    }

    impl SystemService for RecordingService {
        fn name(&self) -> &'static str {
            self.name
        }

        fn on_start(&self) -> Result<(), String> {
            lock_unpoisoned(&self.events).push(format!("{}:start", self.name));
            Ok(())
        }

        fn on_boot_phase(&self, phase: i32) -> Result<(), String> {
            lock_unpoisoned(&self.events).push(format!("{}:phase:{phase}", self.name));
            Ok(())
        }

        fn is_user_supported(&self, user: &TargetUser) -> bool {
            self.support_profiles || !user.is_profile()
        }

        fn on_user_starting(&self, user: &TargetUser) -> Result<(), String> {
            let active = self.active.fetch_add(1, Ordering::SeqCst);
            if active != 0 {
                self.overlapped.store(true, Ordering::SeqCst);
            }
            thread::yield_now();
            lock_unpoisoned(&self.events).push(format!(
                "{}:user-start:{}",
                self.name,
                user.user_id()
            ));
            self.active.fetch_sub(1, Ordering::SeqCst);
            Ok(())
        }

        fn on_user_switching(
            &self,
            from: Option<&TargetUser>,
            to: &TargetUser,
        ) -> Result<(), String> {
            lock_unpoisoned(&self.events).push(format!(
                "{}:switch:{}:{}",
                self.name,
                from.map(TargetUser::user_id).unwrap_or(u32::MAX),
                to.user_id()
            ));
            Ok(())
        }

        fn on_user_stopped(&self, user: &TargetUser) -> Result<(), String> {
            lock_unpoisoned(&self.events).push(format!("{}:stopped:{}", self.name, user.user_id()));
            Ok(())
        }

        fn on_user_completed_event(
            &self,
            user: &TargetUser,
            event: UserCompletedEventType,
        ) -> Result<(), String> {
            lock_unpoisoned(&self.events).push(format!(
                "{}:complete:{}:{}",
                self.name,
                user.user_id(),
                event.flags()
            ));
            Ok(())
        }
    }

    #[test]
    #[cfg(not(target_os = "android"))]
    fn start_duplicate_and_boot_phase_order_match_aosp() {
        OTHER_SERVICES_START_INDEX.store(0, Ordering::Release);
        let events = Arc::new(Mutex::new(Vec::new()));
        let service: Arc<dyn SystemService> =
            Arc::new(RecordingService::new("one", Arc::clone(&events)));
        let mut manager = SystemServiceManager::new(Arc::new(Users)).unwrap();
        assert!(manager.start_service(Arc::clone(&service)).unwrap());
        assert!(!manager.start_service(service).unwrap());
        manager
            .start_boot_phase(PHASE_SYSTEM_SERVICES_READY)
            .unwrap();
        assert_eq!(
            manager.start_boot_phase(PHASE_SYSTEM_SERVICES_READY),
            Err(SystemServiceManagerError::NonIncreasingBootPhase {
                current: PHASE_SYSTEM_SERVICES_READY,
                requested: PHASE_SYSTEM_SERVICES_READY,
            })
        );
        assert_eq!(
            lock_unpoisoned(&events).as_slice(),
            ["one:start", "one:phase:500"]
        );
        manager.seal_started_services();
        assert_eq!(
            manager.start_service(Arc::new(RecordingService::new("two", events))),
            Err(SystemServiceManagerError::ServicesSealed)
        );
    }

    #[test]
    fn user_lifecycle_keeps_system_user_sequential_and_drops_late_completion() {
        OTHER_SERVICES_START_INDEX.store(0, Ordering::Release);
        let events = Arc::new(Mutex::new(Vec::new()));
        let mut manager = SystemServiceManager::new(Arc::new(Users)).unwrap();
        manager.pre_system_ready();
        manager
            .start_service(Arc::new(RecordingService::new("one", Arc::clone(&events))))
            .unwrap();
        manager
            .start_service(Arc::new(RecordingService::new("two", Arc::clone(&events))))
            .unwrap();
        manager.on_user_starting(&mut TimingsTraceAndSlog::new_async().unwrap(), 0).unwrap();
        manager.on_user_starting(&mut TimingsTraceAndSlog::new_async().unwrap(), 10).unwrap();
        manager.on_user_switching(0, 10).unwrap();
        manager
            .on_user_completed_event(10, EVENT_TYPE_USER_STARTING | EVENT_TYPE_USER_SWITCHING)
            .unwrap();
        manager.on_user_stopped(10).unwrap();
        let count_before = lock_unpoisoned(&events).len();
        manager
            .on_user_completed_event(10, EVENT_TYPE_USER_UNLOCKED)
            .unwrap();
        assert_eq!(lock_unpoisoned(&events).len(), count_before);
        let events = lock_unpoisoned(&events);
        assert!(events.contains(&"one:switch:0:10".to_owned()));
        assert!(events.contains(&"two:complete:10:5".to_owned()));
        assert!(events.contains(&"one:stopped:10".to_owned()));
    }

    #[test]
    fn switch_notifies_service_supported_by_either_side() {
        OTHER_SERVICES_START_INDEX.store(0, Ordering::Release);
        let events = Arc::new(Mutex::new(Vec::new()));
        let mut service = RecordingService::new("full-only", Arc::clone(&events));
        service.support_profiles = false;
        let mut manager = SystemServiceManager::new(Arc::new(Users)).unwrap();
        manager.pre_system_ready();
        manager.start_service(Arc::new(service)).unwrap();
        manager.on_user_starting(&mut TimingsTraceAndSlog::new_async().unwrap(), 0).unwrap();
        manager.on_user_starting(&mut TimingsTraceAndSlog::new_async().unwrap(), 10).unwrap();
        manager.on_user_switching(0, 10).unwrap();
        assert!(lock_unpoisoned(&events).contains(&"full-only:switch:0:10".to_owned()));
    }
}
