// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/wm/WindowProcessController.java
// Copyright (C) 2018 The Android Open Source Project

//! The WindowProcessController allocated inside ProcessRecord's constructor.
//! AMS owns the creation slot and record; ATMS owns this exact controller and its ProcessMap.

#[cfg(target_os = "android")]
use native_framework::native_core_oj;
#[cfg(target_os = "android")]
use native_framework::native_package_manager_internal_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_activity_task_manager::ActivityTaskManagerAuthority;
use native_framework::native_configuration::{Configuration, ConfigurationFieldAccess,
    ConfigurationReference, copy_value_from_fields_original, diagnostic_text_from_fields,
    equals_fields_original, set_to_fields_original};
use native_framework::native_handler_runtime::{CallbackFailure, CallbackToken, HandlerError, MessageOptions,
    TypedEventDispatcher};
use native_framework::native_intent::Utf16ComponentName;
use native_package_manager_internal_client::PackageManagerInternal;
use native_framework::native_resources_read_abi::ResourceReadError;
use std::collections::BTreeMap;
use std::fmt;
use std::sync::{
    atomic::{AtomicBool, AtomicI32, AtomicI64, Ordering},
    Arc, Mutex, Weak,
};

/// AMS's original ApplicationInfo/process fields at the ProcessRecord creation point.
#[derive(Clone, Debug)]
pub struct ActivityTaskWindowProcessInfo {
    /// ApplicationInfo.packageName, distinct from the process name.
    pub package_name: String,
    /// ProcessRecord.processName.
    pub process_name: String,
    /// ProcessRecord UID, which may differ from ApplicationInfo.uid for isolated processes.
    pub uid: i32,
    /// ProcessRecord user ID.
    pub user_id: i32,
    /// Original ApplicationInfo.uid.
    pub application_uid: i32,
    /// ApplicationInfo.flags.
    pub application_flags: u32,
    /// ApplicationInfo.privateFlags.
    pub application_private_flags: u32,
    /// ApplicationInfo.targetSdkVersion from the same ProcessRecord constructor snapshot.
    pub application_target_sdk: i32,
}

/// The same AMS ProcessRecord adapter supplies WPC.mOwner and WPC.mListener.
/// Later listener methods must be added only with their real AMS ProcessRecord consumer.
pub trait ActivityTaskWindowProcessOwner: Send + Sync + 'static {
    /// Original mOwner cast observes this same allocation, never a ProcessMap lookup.
    fn as_any(&self) -> &dyn std::any::Any;
    /// Original mOwner.toString, read from the SAME canonical ProcessRecord.
    fn original_description_utf16(&self) -> Vec<u16>;
    /// Roots the same original AMS/Record for an actual escaped listener use.
    fn retain_for_dispatch(&self) -> Result<Arc<dyn ActivityTaskWindowProcessOwner>, CallbackFailure>;
    /// Prefix of WindowProcessController.containsPackage through the attached package list.
    fn contains_package_for_removal(&self, package: &str) -> bool;
    /// Original ProcessRecord.getCpuTime delegates to its same AppProfiler tracker.
    fn get_cpu_time(&self) -> Result<i64, CallbackFailure>;
    /// Original ProcessRecord listener, taking that same AppProfiler's monitor.
    fn clear_profiler_if_needed(&self) -> Result<(), CallbackFailure>;
    /// Original WindowProcessListener call, executed on ATMS.mH rather than under WM's lock.
    fn set_pending_ui_clean(&self, pending: bool) -> Result<(), CallbackFailure>;
    /// Original listener operation, preserving the AMS owner locks and process-state comparison.
    fn set_pending_ui_clean_and_force_process_state_up_to(&self, state: i32)
        -> Result<(), CallbackFailure>;
    /// Original WindowProcessListener.updateProcessInfo, dispatched on the same ATMS mH.
    fn update_process_info(&self, update_service_connection_activities: bool,
        activity_change: bool, update_oom_adj: bool) -> Result<(), CallbackFailure>;
    /// Original listener updates the same AMS ProcessStateRecord and recomputes its adjustment.
    fn set_running_remote_animation(&self, running: bool) -> Result<(), CallbackFailure>;
    /// Original onStartActivity listener on the same AMS ProcessRecord.
    fn on_start_activity(&self, top_state: i32, set_profile_proc: bool,
        package_name: Option<&str>, version_code: i64) -> Result<(), CallbackFailure>;
    /// Original normal-queue service-connection activity update.
    fn update_service_connection_activities(&self) -> Result<(), CallbackFailure>;
    /// Original queued appDied on this listener's same ProcessRecord.
    fn app_died(&self, reason: &str) -> Result<(), CallbackFailure>;
    /// Original ProcessRecord.isRemoved, read on the same retained listener object.
    fn is_removed(&self) -> bool;
}

/// Original WindowProcessController.ComputeOomAdjCallback. The callback mutates
/// AMS's current calculation, not a WM-owned copy of ProcessStateRecord.
pub trait ActivityTaskComputeOomAdjCallback {
    /// Original visible-activity branch.
    fn on_visible_activity(&mut self);
    /// Original pausing-or-paused branch.
    fn on_paused_activity(&mut self);
    /// Original stopping branch, including its finishing flag.
    fn on_stopping_activity(&mut self, finishing: bool);
    /// Original remaining-activity branch.
    fn on_other_activity(&mut self);
}

enum PendingUiMessage {
    ClearProfiler,
    Set(bool),
    SetAndForceState(i32),
    UpdateProcessInfo { update_service_connection_activities: bool,
        activity_change: bool, update_oom_adj: bool },
    StartActivity { top_state: i32, set_profile_proc: bool,
        package_name: Option<String>, version_code: i64 },
    UpdateServiceConnectionActivities,
    SetRunningRemoteAnimation(bool),
    AppDied(String),
}
struct PendingUiDispatcher {
    listener: Arc<dyn ActivityTaskWindowProcessOwner>,
    // PooledLambda retains the original ProcessRecord, whose WPC is a strong member.
    // AMS's internal reverse binding is weak only to avoid a native member cycle;
    // the real queued consumer must root that same WPC until dispatch/discard.
    _process: Arc<ActivityTaskWindowProcessController>,
}
impl TypedEventDispatcher<PendingUiMessage> for PendingUiDispatcher {
    fn dispatch(&self, message: PendingUiMessage) {
        self.try_dispatch(message).expect("WPC listener callback failed");
    }
    fn try_dispatch(&self, message: PendingUiMessage) -> Result<(), CallbackFailure> {
        match message {
            PendingUiMessage::ClearProfiler => self.listener.clear_profiler_if_needed(),
            PendingUiMessage::Set(pending) => self.listener.set_pending_ui_clean(pending),
            PendingUiMessage::SetAndForceState(state) =>
                self.listener.set_pending_ui_clean_and_force_process_state_up_to(state),
            PendingUiMessage::UpdateProcessInfo { update_service_connection_activities,
                activity_change, update_oom_adj } => self.listener.update_process_info(
                    update_service_connection_activities, activity_change, update_oom_adj),
            PendingUiMessage::StartActivity { top_state, set_profile_proc,
                package_name, version_code } => self.listener.on_start_activity(
                    top_state, set_profile_proc, package_name.as_deref(), version_code),
            PendingUiMessage::UpdateServiceConnectionActivities =>
                self.listener.update_service_connection_activities(),
            PendingUiMessage::SetRunningRemoteAnimation(running) =>
                self.listener.set_running_remote_animation(running),
            PendingUiMessage::AppDied(reason) => self.listener.app_died(&reason),
        }
    }
}

struct DozeAnimationTimeout {
    process: Arc<ActivityTaskWindowProcessController>,
    service: Arc<ActivityTaskManagerAuthority>,
    _listener: Arc<dyn ActivityTaskWindowProcessOwner>,
}

impl TypedEventDispatcher<()> for DozeAnimationTimeout {
    fn dispatch(&self, event: ()) {
        self.try_dispatch(event).expect("WPC doze animation callback failed");
    }

    fn try_dispatch(&self, _: ()) -> Result<(), CallbackFailure> {
        let _global = self.service.global_lock.monitor.enter();
        self.process.update_running_remote_or_recents_animation()
    }
}

/// Error boundaries in the reached ProcessRecord → WPC constructor.
#[derive(Debug)]
pub enum ActivityTaskWindowProcessError {
    /// The original ATMS mPmInternal lookup has not found a registered LocalService.
    PackageManagerInternalNull,
    /// Original getSystemUiServiceComponent returned null before the package-name dereference.
    SystemUiServiceComponentNull,
    /// The original resource lookup failed after mPmInternal was retained.
    Resource(ResourceReadError),
    /// The same WMS Root rejected its global-configuration read.
    RootConfiguration(String),
    /// Same original Configuration failure through ProcessRecord construction.
    ConfigurationOriginal(CallbackFailure),
    /// PackageConfigPersister's real modified record requires an unimplemented override path.
    PackageConfig(String),
    /// AMS passed a token not produced by this ATMS WPC owner.
    WrongHandle,
    /// AMS passed malformed or absent process-name bytes across its local ABI.
    InvalidProcessName,
    /// A Native owner field was poisoned by a prior fatal transition.
    OwnerPoisoned,
    /// An inward ATMS binding was used without its original publication or escaped root.
    OwnerReleased,
    /// The original reverse ArrayMap iteration must select among duplicate thread Binders.
    AmbiguousThreadBinder,
}

impl fmt::Display for ActivityTaskWindowProcessError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PackageManagerInternalNull => {
                f.write_str("NullPointerException: ATMS.mPmInternal")
            }
            Self::SystemUiServiceComponentNull => {
                f.write_str("NullPointerException: ATMS.mSysUiServiceComponent")
            }
            Self::Resource(error) => write!(f, "System UI service component resource: {error}"),
            Self::RootConfiguration(error) => write!(f, "Root global configuration: {error}"),
            Self::ConfigurationOriginal(error) => error.fmt(f),
            Self::PackageConfig(error) => write!(f, "PackageConfigPersister: {error}"),
            Self::WrongHandle => {
                f.write_str("ATMS WindowProcessController handle has wrong owner type")
            }
            Self::InvalidProcessName => f.write_str("ATMS process name is not valid UTF-8"),
            Self::OwnerPoisoned => f.write_str("ATMS WindowProcessController field lock poisoned"),
            Self::OwnerReleased => f.write_str("WPC lost its original ATMS owner root"),
            Self::AmbiguousThreadBinder => f.write_str(
                "ATMS ProcessMap reverse-ArrayMap selection for duplicate IApplicationThread is unfinished",
            ),
        }
    }
}

impl std::error::Error for ActivityTaskWindowProcessError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self { Self::ConfigurationOriginal(original) => Some(original), _ => None }
    }
}
impl ActivityTaskWindowProcessError {
    /// Original Core failures escape unchanged; Native invariants retain their own category.
    pub fn into_callback_failure(self) -> CallbackFailure {
        match self { Self::ConfigurationOriginal(original) => original, other => CallbackFailure::new(other) }
    }
}

/// These are original ATMS fields, not a second Package registry or a host preload.
#[derive(Default)]
pub(in crate::native_activity_task_manager) struct ProcessPackageCache {
    pub(in crate::native_activity_task_manager) pm_internal: Option<PackageManagerInternal>,
    sys_ui_service_component: Option<Utf16ComponentName>,
}

#[allow(dead_code)]
struct BackgroundLaunchProcessController {
    // Java's atm::hasActiveVisibleWindow predicate captures the same ATMS instance.
    service: Weak<ActivityTaskManagerAuthority>,
    // The original nullable callback is captured at WPC construction, not dynamically read.
    // Its producer and BAL operation methods are not reached by the system-process ctor.
    callback: Option<Arc<dyn ActivityTaskBackgroundActivityStartCallback>>,
    bal_opt_in_bound_client_uids: Mutex<Option<Vec<i32>>>,
    // Original nullable mBackgroundStartPrivileges map. Each entry retains its
    // actual Binder entity and the same entity allocation, never a key lookup.
    background_start_privileges: Mutex<Option<Vec<BackgroundLaunchPrivilege>>>,
}

#[allow(dead_code)]
struct BackgroundLaunchPrivilege {
    entity: binder::SpIBinder,
    identity_hash: i32,
    allows_background_activity: bool,
    allows_foreground_service: bool,
    originating_token: Option<binder::SpIBinder>,
    // Retires after the original value/entity; Native ServiceRecord no longer
    // relies on Java Binder's implicit retention of its enclosing allocation.
    _source: Arc<dyn std::any::Any + Send + Sync>,
}

/// Original BackgroundActivityStartCallback retained by a process BAL controller. The callback
/// may throw from its CompatChanges query; a boolean-only Native trait would erase that failure
/// and incorrectly allow or deny an activity start.
pub trait ActivityTaskBackgroundActivityStartCallback: Send + Sync + 'static {
    /// Notification-originating token policy under WM and local callback locks.
    fn is_activity_start_allowed(
        &self,
        tokens: &[binder::SpIBinder],
        uid: i32,
        package_name: &str,
    ) -> Result<bool, CallbackFailure>;
    /// Notification-originating close-system-dialogs policy under AM and local locks.
    fn can_close_system_dialogs(
        &self,
        tokens: &[binder::SpIBinder],
        uid: i32,
    ) -> Result<bool, CallbackFailure>;
}

#[allow(dead_code)]
struct WindowProcessConfiguration {
    requested_override: Configuration,
    resolved_override: Configuration,
    resolved_temporary: Configuration,
    merged_override: Configuration,
    has_requested_override: bool,
    full: ConfigurationReference,
    last_reported: Configuration,
    // The original mLastReportedConfiguration object monitor, distinct from WM's monitor.
    last_reported_monitor: Arc<native_monitor_client::Monitor>,
    has_pending_change: bool,
    last_top_activity_device_id: i32,
    activity_override_allowed: bool,
    pause_dispatch_count: i32,
    // These are null until ActivityRecord or DisplayArea registers this WPC.
    #[cfg(target_os = "android")]
    activity_listener: Option<Weak<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>>,
    #[cfg(not(target_os = "android"))]
    activity_listener: Option<Arc<dyn WindowProcessConfigurationListener>>,
    #[cfg(target_os = "android")]
    display_area_listener: Option<Arc<dyn ActivityTaskDisplayAreaConfiguration>>,
    #[cfg(not(target_os = "android"))]
    display_area_listener: Option<Arc<dyn WindowProcessConfigurationListener>>,
}

// These are the actual inherited inline Configuration members of this WPC.
#[derive(Clone, Copy)]
enum ProcessConfigurationMember { Requested, Resolved, Previous, Merged, Full, LastReported }
struct ProcessConfigurationFields<'a> { owner: &'a ActivityTaskWindowProcessController, member: ProcessConfigurationMember }
impl ConfigurationFieldAccess for ProcessConfigurationFields<'_> {
    fn with_configuration_fields(&self, visit: &mut dyn FnMut(&mut Configuration)) -> Result<(), CallbackFailure> {
        if matches!(self.member,ProcessConfigurationMember::Full) {
            let full={self.owner.configuration.lock().unwrap_or_else(std::sync::PoisonError::into_inner).full.clone()};
            return full.with_configuration_fields(visit);
        }
        let mut state = self.owner.configuration.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let fields = match self.member {
            ProcessConfigurationMember::Requested => &mut state.requested_override,
            ProcessConfigurationMember::Resolved => &mut state.resolved_override,
            ProcessConfigurationMember::Previous => &mut state.resolved_temporary,
            ProcessConfigurationMember::Merged => &mut state.merged_override,
            ProcessConfigurationMember::Full => unreachable!("Full source visited after the outer loan ended"),
            ProcessConfigurationMember::LastReported => &mut state.last_reported,
        };
        visit(fields); Ok(())
    }
}
fn read_process_configuration<T>(fields: &dyn ConfigurationFieldAccess,
    mut read: impl FnMut(&mut Configuration) -> T) -> Result<T, CallbackFailure> {
    let mut result=None;
    fields.with_configuration_fields(&mut |fields| result=Some(read(fields)))?;
    result.ok_or_else(|| CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
        "Configuration field source omitted its synchronous visit")))
}

/// The exact future ActivityRecord/DisplayArea registration owns its unregister operation.
/// WPC.destroy invokes it in activity-then-display order without holding a Rust data mutex.
#[allow(dead_code)]
trait WindowProcessConfigurationListener: Send + Sync {
    fn unregister(&self) -> Result<(), CallbackFailure>;
}

/// The same original DisplayArea ConfigurationContainer, not a configuration snapshot.
/// Its owner retains the listener entry and synchronously dispatches merged overrides;
/// the WPC retains this exact container until its original unregister/destroy point.
pub trait ActivityTaskDisplayAreaConfiguration: Send + Sync {
    /// Original ConfigurationContainer.containsListener on this same WPC allocation.
    fn contains_process_listener(&self, process: &ActivityTaskWindowProcessController) -> bool;
    /// Adds the original WPC and dispatches this container's current merged override.
    fn register_process_listener(&self, process: Arc<ActivityTaskWindowProcessController>)
        -> Result<(), CallbackFailure>;
    /// Removes only this WPC's entry; no other listener, owner or state is replaced.
    fn unregister_process_listener(&self, process: &ActivityTaskWindowProcessController)
        -> Result<(), CallbackFailure>;
}

/// ATMS-owned WPC identity. AMS ProcessRecord and ATMS mProcessNames retain this same Arc.
#[allow(dead_code)]
pub struct ActivityTaskWindowProcessController {
    // Same original WPC Object.hashCode, distinct from its ProcessRecord owner.
    object_hash: AtomicI32,
    info: ActivityTaskWindowProcessInfo,
    owner: Arc<dyn ActivityTaskWindowProcessOwner>,
    listener: Arc<dyn ActivityTaskWindowProcessOwner>,
    // Inward mAtmService binding. ProcessMap/top_app keep this WPC; escaped AMS adapters,
    // handles and Handler work root the same ATMS separately for their actual lifetime.
    service: Weak<ActivityTaskManagerAuthority>,
    bg_launch_controller: BackgroundLaunchProcessController,
    configuration: Mutex<WindowProcessConfiguration>,
    pid: AtomicI32,
    persistent: AtomicBool,
    // ProcessRecord.setActiveInstrumentation writes these three volatile WPC fields
    // together. Home's canStartHomeOnDisplayArea reads the first one live.
    instrumenting: AtomicBool,
    debugging: AtomicBool,
    rapid_activity_launch_count: AtomicI32,
    instrumentation_source_uid: AtomicI32,
    instrumenting_with_background_activity_starts: AtomicBool,
    thread: Mutex<Option<binder::SpIBinder>>,
    reported_proc_state: AtomicI32,
    current_proc_state: AtomicI32,
    current_adj: AtomicI32,
    // Original volatile mPerceptible, written by ProcessStateRecord.setCurRawAdj.
    perceptible: AtomicBool,
    current_scheduling_group: AtomicI32,
    running_remote_animation: AtomicBool,
    running_recents_animation: AtomicBool,
    doze_animation_timeout: CallbackToken,
    // Original WPC mVrThreadTid, initialized to zero before any real VR setter.
    vr_thread_tid: Mutex<i32>,
    // Original volatile mActivityStateFlags and mLastActivityFinishTime, owned by this WPC.
    // Flags are written by computeProcessActivityState, not inferred inside finishActivity.
    activity_state_flags: AtomicI32,
    last_activity_finish_time: AtomicI64,
    last_activity_launch_time: AtomicI64,
    has_activities: AtomicBool,
    has_client_activities: AtomicBool,
    has_foreground_services: AtomicBool,
    has_ime_service: AtomicBool,
    // Original volatile mHasOverlayUi, mirrored by the same AMS ProcessStateRecord.
    has_overlay_ui: AtomicBool,
    has_top_ui: AtomicBool,
    has_recent_tasks: AtomicBool,
    using_wrapper: AtomicBool,
    // Same original volatile fields mirrored by ProcessErrorStateRecord's setters.
    crashing: AtomicBool,
    not_responding: AtomicBool,
    // Original mActivities. This is independent of Task children and inactive rows.
    #[cfg(target_os = "android")]
    // Inward bindings to the same published Records. Task/history or the original launch
    // local owns the Record root; synchronous readers retain it before calling out. Keeping
    // a second strong root here would form a permanent cycle through ActivityRecord.app.
    activities: Mutex<Vec<Weak<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>>>,
    #[cfg(target_os = "android")]
    inactive_activities: Mutex<Option<Vec<Weak<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>>>>,
    // Task holds mRootProcess; the recent-task list binds inward to its same Task root.
    #[cfg(target_os = "android")]
    recent_tasks: Mutex<Vec<Weak<dyn crate::native_activity_task_manager::ActivityTaskStarterTask>>>,
    #[cfg(target_os = "android")]
    remote_activities: Mutex<Option<Vec<(Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>, i32)>>>,
    has_cached_configuration: AtomicBool,
    // Original volatile mPendingUiClean, distinct from AMS ProcessProfileRecord's field.
    pending_ui_clean: AtomicBool,
}

impl ActivityTaskWindowProcessController {
    pub(in crate::native_activity_task_manager) fn current_scheduling_group_for_oom(&self) -> i32 {
        self.current_scheduling_group.load(Ordering::SeqCst)
    }
    pub(in crate::native_activity_task_manager) fn vr_thread_tid_for_oom(&self) -> i32 {
        *self.vr_thread_tid.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Original onTopProcChanged: the volatile VR gate precedes the mH Runnable;
    /// only the Runnable takes the existing ATMS global lock.
    pub fn on_top_proc_changed(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let service = self.service_root().map_err(CallbackFailure::new)?;
        if !service.vr_controller.is_interesting_to_sched_group() { return Ok(()); }
        let process = Arc::clone(self);
        let queued_service = Arc::clone(&service);
        match native_framework::native_handler_runtime::HandlerExecutor::new(&service.task_handler)
            .execute_fallible(move || {
                let _global = queued_service.global_lock.monitor.enter();
                queued_service.vr_controller.on_top_proc_changed_locked(&process)
            }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(error)) => Err(error),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
    /// Same immutable ApplicationInfo.packageName captured by the real WPC producer.
    pub fn application_package_name(&self) -> &str { &self.info.package_name }

    /// Original WindowProcessController.isCrashing volatile reader.
    pub fn is_crashing(&self) -> bool { self.crashing.load(Ordering::SeqCst) }
    /// Original ProcessErrorStateRecord.setCrashing mirror to this same WPC.
    pub fn set_crashing(&self, value: bool) { self.crashing.store(value, Ordering::SeqCst); }
    /// Original WindowProcessController.isNotResponding volatile reader.
    pub fn is_not_responding(&self) -> bool { self.not_responding.load(Ordering::SeqCst) }
    /// Original ProcessErrorStateRecord.setNotResponding mirror to this same WPC.
    pub fn set_not_responding(&self, value: bool) { self.not_responding.store(value, Ordering::SeqCst); }
    /// Original reverse stopFreezingScreen(true) calls under this WPC's ATMS global monitor.
    #[cfg(target_os = "android")]
    pub fn stop_freezing_activities_for_error(&self) -> Result<(),CallbackFailure> {
        let service = self.service_root().map_err(CallbackFailure::new)?;
        let _global = service.global_lock.monitor.enter();
        let mut count = self.activities.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
        while count > 0 {
            count -= 1;
            let activity = self.activities.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(count).and_then(Weak::upgrade).ok_or_else(|| CallbackFailure::new(
                    std::io::Error::new(std::io::ErrorKind::Other,
                        "WPC stopFreezing activity lost its original root before detach")))?;
            activity.stop_freezing_screen_for_error()?;
        }
        Ok(())
    }
    /// Original per-process compatibility gate, before consulting the pre-Q top activity.
    #[cfg(target_os = "android")]
    pub fn update_top_resuming_activity_in_process_if_needed(&self,
        _activity: &dyn crate::native_activity_task_manager::ActivityTaskStarterRecord) -> Result<bool, CallbackFailure> {
        if self.info.application_target_sdk >= 29 { return Ok(true); }
        // The pre-Q slot and display/z-order arbitration must be implemented together.
        // A missing Native producer does not turn that original conditional into true.
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "WindowProcessController pre-Q top-resuming activity arbitration is not paired")))
    }

    #[cfg(target_os = "android")]
    fn retained_activities(&self) -> Result<Vec<Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>>, CallbackFailure> {
        let bindings = self.activities.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        bindings.into_iter().map(|binding| binding.upgrade().ok_or_else(||
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                "WPC activity association lost its Task/history/launch root before detach"))))
            .collect()
    }
    /// Original WPC.handleAppCrash: one strong snapshot, then reverse callbacks.
    /// The caller is LocalService.onHandleAppCrash under the original global monitor.
    #[cfg(target_os = "android")]
    pub fn handle_app_crash(&self) -> Result<(), CallbackFailure> {
        let (activities, allocation_failed, lost_binding) = {
            let bindings = self.activities.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut activities = Vec::new();
            let allocation_failed = activities.try_reserve_exact(bindings.len()).is_err();
            let mut lost_binding = false;
            if !allocation_failed {
                for binding in bindings.iter() {
                    if let Some(activity) = binding.upgrade() { activities.push(activity); }
                    else { lost_binding = true; break; }
                }
            }
            (activities, allocation_failed, lost_binding)
        };
        // Failure construction and any partial snapshot retirement occur outside storage.
        if allocation_failed { return Err(native_throwable_sdk::out_of_memory_failure()); }
        if lost_binding {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                "WPC activity association lost its Task/history/launch root before crash")));
        }
        let result = (|| {
            for activity in activities.iter().rev() {
                let component = activity.component_for_metrics()?;
                native_framework::native_log_output::warning_record(
                    native_framework::native_log_output::SYSTEM, "ActivityTaskManager",
                    &format!("  Force finishing activity {}", component.flatten_to_short_string()));
                activity.clone().detach_from_process_after_launch_failure()?;
                activity.request_close_transition_for_app_crash()?;
                activity.clone().destroy_if_possible_for_app_crash("handleAppCrashed")?;
            }
            Ok(())
        })();
        // These are the same server records. Their snapshot and destructor code are
        // resident in system_server, including an exceptional external release RETURN.
        result
    }

    /// Original reverse LIVE Home scan. The positive PM mutation remains unpaired;
    /// package-removal cleanup is a different policy and cannot stand in for it.
    #[cfg(target_os = "android")]
    pub fn clear_package_preferred_for_home_activities(&self) -> Result<(), CallbackFailure> {
        let service = self.service_root().map_err(CallbackFailure::new)?;
        let _global = service.global_lock.monitor.enter();
        let count = self.activities.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
        for at in (0..count).rev() {
            let binding = self.activities.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(at).cloned();
            let binding = binding.ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            let activity = binding.upgrade().ok_or_else(|| CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Other,
                    "WPC activity association lost its Task/history/launch root before Home cleanup")))?;
            if activity.activity_type() == 2 {
                native_framework::native_log_output::info_record(
                    native_framework::native_log_output::SYSTEM, "ActivityTaskManager",
                    &format!("Clearing package preferred activities from {}",
                        activity.activity_info().package_name));
                let failure = CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                    "IPackageManager.clearPackagePreferredActivities Home mutation is not paired"));
                // Same record loan, not a lookup or a new PM authority.
                return Err(failure);
            }
        }
        Ok(())
    }

    /// Original WPC.isInterestingToUser, under the same ATMS global monitor.
    #[cfg(target_os = "android")]
    pub fn is_interesting_to_user_for_anr(&self) -> Result<bool, CallbackFailure> {
        let service = self.service_root().map_err(CallbackFailure::new)?;
        let _global = service.global_lock.monitor.enter();
        for activity in self.retained_activities()? {
            if activity.is_interesting_to_user_for_anr() { return Ok(true); }
        }
        let remote = self.remote_activities.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(remote) = remote {
            for (activity, flags) in remote.iter().rev() {
                if flags & 1 != 0 && activity.is_interesting_to_user_for_anr() { return Ok(true); }
            }
        }
        Ok(false)
    }

    /// Original null mController branch of appEarlyNotResponding. A future non-null
    /// producer must pair its real IActivityController transaction and RemoteException catch.
    #[cfg(target_os = "android")]
    pub fn app_early_not_responding(&self, _annotation: &[u16]) -> Result<(), CallbackFailure> {
        let service = self.service_root().map_err(CallbackFailure::new)?;
        let _global = service.global_lock.monitor.enter();
        if service.activity_controller_for_finish().is_none() { return Ok(()); }
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "WPC.appEarlyNotResponding non-null IActivityController is not paired")))
    }

    /// Same original controller field at the post-dump decision point. No controller is
    /// inferred from the absence of a Native consumer or copied into this WPC.
    #[cfg(target_os = "android")]
    pub fn app_not_responding(&self, _report: &[u16]) -> Result<bool, CallbackFailure> {
        let service = self.service_root().map_err(CallbackFailure::new)?;
        let _global = service.global_lock.monitor.enter();
        if service.activity_controller_for_finish().is_none() { return Ok(false); }
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "WPC.appNotResponding non-null IActivityController is not paired")))
    }

    /// Original display collection under the SAME ATMS global monitor. Each activity
    /// and Context is read at its original reverse-list position, without a new display cache.
    #[cfg(target_os = "android")]
    pub fn display_contexts_with_error_dialogs(&self,
        contexts: &mut Vec<native_framework::native_context_impl::NativeApplicationContext>)
        -> Result<(), CallbackFailure> {
        let service = self.service_root().map_err(CallbackFailure::new)?;
        let _global = service.global_lock.monitor.enter();
        let root = service.lock_state().map_err(CallbackFailure::new)?
            .root_window_container.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        root.display_contexts_with_non_toast_visible_windows(self.pid(), contexts)?;
        let count = self.activities.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
        for index in (0..count).rev() {
            let activity = self.activities.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(index).and_then(Weak::upgrade).ok_or_else(|| CallbackFailure::new(
                    std::io::Error::new(std::io::ErrorKind::Other,
                        "WPC error-dialog activity lost its original root before detach")))?;
            let id = activity.display_id_for_process_configuration().map_err(|error|
                CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, error)))?;
            let context = root.display_ui_context(id)?;
            if let Some(context) = context {
                if activity.is_visible_requested_for_metrics()
                    && !contexts.iter().any(|other| other.same_context(&context)) {
                    contexts.push(context);
                }
            }
        }
        Ok(())
    }
    /// Original volatile mHasActivities, independent of visible-state flags.
    pub fn has_activities(&self) -> bool { self.has_activities.load(Ordering::SeqCst) }

    /// Original WindowProcessListener.isRemoved observes the same retained ProcessRecord's
    /// volatile field, including after removal of its name/PID map row.
    pub fn is_removed(&self) -> bool { self.listener.is_removed() }

    /// Original handleAppDied, under ATMS's global monitor. Snapshot only when the original
    /// active/inactive flags require it; every inward binding is promoted to its same Record.
    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn handle_app_died(self: &Arc<Self>) -> Result<bool, CallbackFailure> {
        let service = self.service_root().map_err(CallbackFailure::new)?;
        service.supervisor.remove_process_history_records(self)?;
        let inactive = self.inactive_activities.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let has_inactive = inactive.as_ref().map_or(false, |records| !records.is_empty());
        let mut activities = if self.has_activities() || !has_inactive {
            self.retained_activities()?
        } else { Vec::new() };
        if has_inactive {
            for binding in inactive.as_ref().expect("present inactive records") {
                activities.push(binding.upgrade().ok_or_else(|| CallbackFailure::new(
                    std::io::Error::new(std::io::ErrorKind::Other,
                        "WPC inactive activity lost its original root before app death")))?);
            }
        }
        if self.is_removed() {
            for activity in activities.iter().rev() {
                activity.clone().make_finishing_for_process_death()?;
            }
        }
        let mut visible = false;
        for activity in activities.iter().rev() {
            // |= deliberately evaluates every Record, including after a visible one.
            visible |= activity.clone().handle_process_death(self)?;
        }
        self.clear_recent_tasks()?;
        self.clear_activities()?;
        Ok(visible)
    }

    /// Original volatile activity-state visibility; this is not hasActivities.
    pub fn has_visible_activities(&self) -> bool {
        self.activity_state_flags.load(Ordering::SeqCst) & (1 << 16) != 0
    }

    /// Original one-branch callback followed by the low sixteen-bit task-layer read.
    /// No ActivityRecord traversal, WM monitor or Rust field borrow crosses the callback.
    pub fn compute_oom_adj_from_activities(
        &self, callback: &mut dyn ActivityTaskComputeOomAdjCallback) -> i32 {
        let flags = self.activity_state_flags.load(Ordering::SeqCst);
        if flags & (1 << 16) != 0 { callback.on_visible_activity(); }
        else if flags & (1 << 17) != 0 { callback.on_paused_activity(); }
        else if flags & (1 << 18) != 0 {
            callback.on_stopping_activity(flags & (1 << 19) != 0);
        } else { callback.on_other_activity(); }
        flags & 0xffff
    }

    /// Original ProcessServiceRecord field mirror; the AMS record remains the writer.
    pub fn set_has_client_activities(&self, value: bool) {
        self.has_client_activities.store(value, Ordering::Relaxed);
    }
    /// Original volatile ProcessServiceRecord mirror, on this same WPC allocation.
    /// Original onServiceStarted disables Activity overrides for the same IME,
    /// accessibility or voice-service process before its create transaction.
    #[cfg(target_os = "android")]
    pub fn on_service_started(&self, permission: Option<&str>) -> Result<(), CallbackFailure> {
        match permission {
            Some("android.permission.BIND_INPUT_METHOD") => {
                self.has_ime_service.store(true, Ordering::SeqCst);
            }
            Some("android.permission.BIND_ACCESSIBILITY_SERVICE")
                | Some("android.permission.BIND_VOICE_INTERACTION") => {},
            _ => return Ok(()),
        }
        self.configuration.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .activity_override_allowed = false;
        self.unregister_activity_configuration_listener()
    }

    /// Original ProcessServiceRecord mirror on this same WPC allocation.
    pub fn set_has_foreground_services(&self, value: bool) {
        self.has_foreground_services.store(value, Ordering::SeqCst);
    }
    /// Same original foreground-service fact used by WPC policy consumers.
    pub fn has_foreground_services(&self) -> bool {
        self.has_foreground_services.load(Ordering::SeqCst)
    }

    /// Original ProcessStateRecord.setHasOverlayUi writes this same volatile member.
    pub fn set_has_overlay_ui(&self, value: bool) {
        self.has_overlay_ui.store(value, Ordering::SeqCst);
    }

    /// Reads the original volatile mHasOverlayUi, not an activity visibility proxy.
    pub fn has_overlay_ui(&self) -> bool { self.has_overlay_ui.load(Ordering::SeqCst) }

    /// Original mirror of ProcessStateRecord.setHasTopUi.
    pub fn set_has_top_ui(&self, value: bool) {
        self.has_top_ui.store(value, Ordering::SeqCst);
    }

    /// Original WPC hasTopUi flags used by its state dump.
    pub fn has_top_ui(&self) -> bool {
        self.has_top_ui.load(Ordering::SeqCst)
    }

    /// Original volatile recent-task bit maintained by add/remove/clear on this WPC.
    pub fn has_recent_tasks(&self) -> bool { self.has_recent_tasks.load(Ordering::SeqCst) }

    /// Original LRU activity predicate uses both fields, not visible-state flags.
    pub fn has_activities_or_recent_tasks(&self) -> bool {
        self.has_activities() || self.has_recent_tasks()
    }

    /// Original addRecentTask appends without an extra contains check.
    #[cfg(target_os = "android")]
    pub fn add_recent_task(&self, task: Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask>) {
        self.recent_tasks.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(Arc::downgrade(&task));
        self.has_recent_tasks.store(true, Ordering::SeqCst);
    }

    /// Original ArrayList.remove removes only the first same-Task occurrence.
    #[cfg(target_os = "android")]
    pub fn remove_recent_task<T: crate::native_activity_task_manager::ActivityTaskStarterTask + ?Sized>(&self, task: &T) {
        let removed = {
            let mut tasks = self.recent_tasks.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let removed = tasks.iter().position(|item| std::ptr::eq(item.as_ptr().cast::<()>(),
                (task as *const T).cast::<()>())).map(|index| tasks.remove(index));
            self.has_recent_tasks.store(!tasks.is_empty(), Ordering::SeqCst);
            removed
        };
        drop(removed);
    }

    /// Original clearRecentTasks invokes each same Task's clearRootProcess in reverse order.
    #[cfg(target_os = "android")]
    pub fn clear_recent_tasks(&self) -> Result<(), CallbackFailure> {
        let bindings = self.recent_tasks.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        for binding in bindings.into_iter().rev() {
            let task = binding.upgrade().ok_or_else(||
                CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                    "WPC recent Task lost its original root before clearRootProcess")))?;
            task.clear_root_process()?;
        }
        let removed = {
            let mut tasks = self.recent_tasks.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::take(&mut *tasks)
        };
        drop(removed);
        self.has_recent_tasks.store(false, Ordering::SeqCst);
        Ok(())
    }

    #[cfg(target_os = "android")]
    fn set_last_activity_launch_time(&self, activity: &dyn crate::native_activity_task_manager::ActivityTaskStarterRecord)
        -> Result<(), CallbackFailure> {
        let launch = activity.last_launch_time_for_process();
        let previous = self.last_activity_launch_time.load(Ordering::SeqCst);
        if launch <= previous {
            if launch < previous {
                log::warn!("Tried to set launchTime ({launch}) < mLastActivityLaunchTime ({previous})");
            }
            return Ok(());
        }
        if !self.instrumenting.load(Ordering::SeqCst)
            && !self.debugging.load(Ordering::SeqCst) && previous > 0 {
            let diff = launch.wrapping_sub(previous);
            if diff < 300 {
                self.rapid_activity_launch_count.fetch_add(1, Ordering::Relaxed);
            } else if diff >= 1500 {
                self.rapid_activity_launch_count.store(0, Ordering::Relaxed);
            }
            if self.rapid_activity_launch_count.load(Ordering::Relaxed) > 500 {
                log::warn!("Killing {} because of rapid activity launch", self.pid());
                return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                    "WPC rapid-launch moveTaskToBack/killProcess receiver is not paired")));
            }
        }
        self.last_activity_launch_time.store(launch, Ordering::SeqCst);
        Ok(())
    }

    /// Original addActivityIfNeeded; callers already hold the ATMS global monitor.
    #[cfg(target_os = "android")]
    pub fn add_activity_if_needed(self: &Arc<Self>, activity: Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>)
        -> Result<(), CallbackFailure> {
        self.set_last_activity_launch_time(activity.as_ref())?;
        {
            let mut activities = self.activities.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if activities.iter().any(|item| std::ptr::eq(item.as_ptr().cast::<()>(),
                Arc::as_ptr(&activity).cast::<()>())) { return Ok(()); }
            activities.push(Arc::downgrade(&activity));
        }
        self.has_activities.store(true, Ordering::SeqCst);
        let removed = {
            let mut inactive = self.inactive_activities.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            inactive.as_mut().and_then(|items| items.iter().position(|item|
                std::ptr::eq(item.as_ptr().cast::<()>(), Arc::as_ptr(&activity).cast::<()>()))
                .map(|index| items.remove(index)))
        };
        drop(removed);
        self.update_activity_configuration_listener()
    }

    /// Original mActivities in insertion order, for getTopActivityDisplayArea.
    pub fn activities_snapshot(&self) -> Vec<Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>> {
        self.activities.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter().filter_map(Weak::upgrade).collect()
    }

    /// Original removeActivity preserves destroying records in mInactiveActivities until detach.
    #[cfg(target_os = "android")]
    pub fn remove_activity(self: &Arc<Self>, activity: &Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>,
        keep_association: bool) -> Result<(), CallbackFailure> {
        let inactive_removed = {
            let mut inactive = self.inactive_activities.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if keep_association {
                let items = inactive.get_or_insert_with(Vec::new);
                if !items.iter().any(|item| std::ptr::eq(item.as_ptr().cast::<()>(),
                    Arc::as_ptr(activity).cast::<()>())) { items.push(Arc::downgrade(activity)); }
                None
            } else {
                inactive.as_mut().and_then(|items| items.iter().position(|item|
                    std::ptr::eq(item.as_ptr().cast::<()>(), Arc::as_ptr(activity).cast::<()>()))
                    .map(|index| items.remove(index)))
            }
        };
        drop(inactive_removed);
        let removed = {
            let mut activities = self.activities.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let removed = activities.iter().position(|item| std::ptr::eq(item.as_ptr().cast::<()>(),
                Arc::as_ptr(activity).cast::<()>())).map(|index| activities.remove(index));
            self.has_activities.store(!activities.is_empty(), Ordering::SeqCst);
            removed
        };
        drop(removed);
        self.update_activity_configuration_listener()
    }

    /// Original process-death cleanup drops inactive associations before the active list.
    #[cfg(target_os = "android")]
    pub fn clear_activities(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let inactive = self.inactive_activities.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        drop(inactive);
        let activities = {
            let mut activities = self.activities.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::take(&mut *activities)
        };
        drop(activities);
        self.has_activities.store(false, Ordering::SeqCst);
        self.update_activity_configuration_listener()
    }

    #[cfg(target_os = "android")]
    fn update_activity_configuration_listener(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        if !self.configuration.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .activity_override_allowed { return Ok(()); }
        let activities = self.retained_activities()?;
        if let Some(activity) = activities.into_iter().rev().find(|item| !item.is_finishing_for_process()) {
            self.register_activity_configuration_listener(activity)
        } else {
            self.unregister_activity_configuration_listener()
        }
    }

    /// Selects the original Activity configuration listener, including a fixed-rotation launch.
    #[cfg(target_os = "android")]
    pub fn register_activity_configuration_listener(self: &Arc<Self>,
        activity: Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>) -> Result<(), CallbackFailure> {
        if activity.contains_process_configuration_listener(self)
            || !self.configuration.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .activity_override_allowed {
            return Ok(());
        }
        self.unregister_activity_configuration_listener()?;
        self.unregister_display_area_configuration_listener()?;
        self.configuration.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .activity_listener = Some(Arc::downgrade(&activity));
        activity.register_process_configuration_listener(Arc::clone(self))
    }

    #[cfg(target_os = "android")]
    fn unregister_activity_configuration_listener(&self) -> Result<(), CallbackFailure> {
        let activity = self.configuration.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .activity_listener.clone();
        if let Some(activity) = activity {
            let activity = activity.upgrade().ok_or_else(||
                CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                    "WPC configuration source lost its original Record root before unregister")))?;
            activity.unregister_process_configuration_listener(self);
            let removed = self.configuration.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .activity_listener.take();
            drop(removed);
            self.on_merged_override_configuration_changed(&ConfigurationReference::empty())?;
        }
        Ok(())
    }

    /// Original registerDisplayAreaConfigurationListener, called under WM's same global lock.
    /// Failure preserves the original unregister/field-publication/registration prefix.
    #[cfg(target_os = "android")]
    pub fn register_display_area_configuration_listener(self: &Arc<Self>,
        display: Option<Arc<dyn ActivityTaskDisplayAreaConfiguration>>) -> Result<(), CallbackFailure> {
        let Some(display) = display else { return Ok(()); };
        if display.contains_process_listener(self) { return Ok(()); }
        self.unregister_activity_configuration_listener()?;
        self.unregister_display_area_configuration_listener()?;
        let previous = self.configuration.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .display_area_listener.replace(display.clone());
        drop(previous);
        display.register_process_listener(Arc::clone(self))
    }

    #[cfg(target_os = "android")]
    fn unregister_display_area_configuration_listener(&self) -> Result<(), CallbackFailure> {
        let display = self.configuration.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .display_area_listener.clone();
        if let Some(display) = display {
            display.unregister_process_listener(self)?;
            let removed = self.configuration.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .display_area_listener.take();
            drop(removed);
            self.on_merged_override_configuration_changed(&ConfigurationReference::empty())?;
        }
        Ok(())
    }

    /// WPC inherits the empty requested-override listener method; only merged overrides enter
    /// ConfigurationContainer.onRequestedOverrideConfigurationChanged on this same process.
    #[cfg(target_os = "android")]
    pub fn on_merged_override_configuration_changed(&self, override_config: &dyn ConfigurationFieldAccess)
        -> Result<(), CallbackFailure> {
        crate::native_configuration_container::update_requested_override(
            &self.configuration_fields(ProcessConfigurationMember::Requested), override_config,
            &mut |value| { self.configuration.lock().unwrap_or_else(std::sync::PoisonError::into_inner).has_requested_override=value; Ok(()) },
            &mut || Ok(self.configuration.lock().unwrap_or_else(std::sync::PoisonError::into_inner).has_requested_override),
            &mut || Ok(false))?;
        let service=self.service_root().map_err(ActivityTaskWindowProcessError::into_callback_failure)?;
        // getParent is re-read after updateRequestedOverrideConfiguration.
        let root={service.lock_state().map_err(crate::native_activity_task_manager::ActivityTaskManagerError::into_callback_failure)?.root_window_container.clone()};
        match root {
            Some(root)=>self.on_configuration_changed(&root.global_configuration_reference_for_tree()?),
            None=>self.on_configuration_changed(&ConfigurationReference::empty()),
        }.map_err(crate::native_activity_task_manager::ActivityTaskManagerError::into_callback_failure)
    }

    fn configuration_fields(&self, member: ProcessConfigurationMember) -> ProcessConfigurationFields<'_> {
        ProcessConfigurationFields { owner:self, member }
    }
    fn full_configuration_reference(&self)->ConfigurationReference {
        self.configuration.lock().unwrap_or_else(std::sync::PoisonError::into_inner).full.clone()
    }

    fn last_reported_configuration_monitor(&self)->Arc<native_monitor_client::Monitor>{
        self.configuration.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_reported_monitor.clone()
    }
    fn set_last_reported_configuration_from_fields(&self,source:&dyn ConfigurationFieldAccess)->Result<(),CallbackFailure>{
        let monitor=self.last_reported_configuration_monitor();
        let _object_monitor=monitor.enter();
        set_to_fields_original(&self.configuration_fields(ProcessConfigurationMember::LastReported),source)
    }

    pub(in crate::native_activity_task_manager) fn info(&self) -> &ActivityTaskWindowProcessInfo { &self.info }

    /// Original mInstrumentationSourceUid, produced by the same setInstrumenting writer.
    pub fn instrumentation_source_uid(&self) -> i32 {
        self.instrumentation_source_uid.load(Ordering::SeqCst)
    }

    /// Original getPid field query, including before process attachment and after clear.
    pub fn pid(&self) -> i32 { self.pid.load(Ordering::SeqCst) }

    pub(in crate::native_activity_task_manager) fn has_resumed_activity(&self) -> bool {
        self.activity_state_flags.load(Ordering::SeqCst) & (1 << 21) != 0
    }

    #[allow(dead_code)] // Original WPC forwarding entry; the current CPU tracker retains the same listener directly.
    pub(in crate::native_activity_task_manager) fn get_cpu_time(&self) -> Result<i64, CallbackFailure> {
        self.listener.get_cpu_time()
    }

    /// Original scalar grace-period update uses the cached activity-state bit.
    pub(in crate::native_activity_task_manager) fn set_last_activity_finish_time_if_needed(&self, finish_time: i64) {
        if finish_time <= self.last_activity_finish_time.load(Ordering::SeqCst)
            || self.activity_state_flags.load(Ordering::SeqCst) & (1 << 22) == 0 {
            return;
        }
        self.last_activity_finish_time.store(finish_time, Ordering::SeqCst);
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn compute_process_activity_state(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        const VISIBLE: i32 = 1 << 16;
        const PAUSING: i32 = 1 << 17;
        const STOPPING: i32 = 1 << 18;
        const STOPPING_FINISHING: i32 = 1 << 19;
        const WINDOW_VISIBLE: i32 = 1 << 20;
        const RESUMED: i32 = 1 << 21;
        const VISIBLE_TASK: i32 = 1 << 22;
        let previous = self.activity_state_flags.load(Ordering::SeqCst);
        let mut flags = 0;
        let mut best_invisible = 0;
        let mut all_stopping_finishing = true;
        let mut visible = false;
        let mut min_task_layer = i32::MAX;
        let activities = self.retained_activities()?;
        for activity in activities.iter().rev() {
            let (window_visible, requested, resumed, pausing_or_paused, stopping, finishing, layer) =
                activity.process_activity_state()?;
            if window_visible { flags |= WINDOW_VISIBLE; }
            if layer.map_or(false, |layer| layer != -1) { flags |= VISIBLE_TASK; }
            if requested {
                if resumed { flags |= RESUMED; }
                if min_task_layer > 0 {
                    if let Some(layer) = layer {
                        if layer >= 0 && min_task_layer > layer { min_task_layer = layer; }
                    }
                }
                visible = true;
            } else if !visible && best_invisible != PAUSING {
                if pausing_or_paused { best_invisible = PAUSING; }
                else if stopping {
                    best_invisible = STOPPING;
                    all_stopping_finishing &= finishing;
                }
            }
        }
        let remote = self.remote_activities.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(remote) = remote.as_ref() {
            for (activity, remote_flags) in remote.iter().rev() {
                if remote_flags & 2 != 0 && activity.is_visible_requested_for_metrics() {
                    flags |= VISIBLE;
                }
            }
        }
        flags |= min_task_layer & 0xffff;
        if visible { flags |= VISIBLE; }
        else if best_invisible == PAUSING { flags |= PAUSING; }
        else if best_invisible == STOPPING {
            flags |= STOPPING;
            if all_stopping_finishing { flags |= STOPPING_FINISHING; }
        }
        self.activity_state_flags.store(flags, Ordering::SeqCst);
        let was_visible = previous & (VISIBLE | WINDOW_VISIBLE) != 0;
        let now_visible = flags & (VISIBLE | WINDOW_VISIBLE) != 0;
        let service = self.service_root().map_err(CallbackFailure::new)?;
        let tracker = &service.visible_activity_process_tracker;
        if !was_visible && now_visible {
            tracker.on_any_activity_visible(Arc::clone(self))?;
        } else if was_visible && !now_visible {
            tracker.on_all_activities_invisible(self)?;
        } else if was_visible && previous & RESUMED == 0 && flags & RESUMED != 0 {
            tracker.on_activity_resumed_while_visible(self)?;
        }
        Ok(())
    }
    /// Original removeRemoteActivityFlags(r, REMOTE_ACTIVITY_FLAG_HOST_ACTIVITY).
    /// The ArrayMap remains nullable until a real host/embedded writer creates it.
    #[cfg(target_os = "android")]
    pub fn remove_host_activity(&self, activity: &Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>) {
        let removed = {
            let mut entries = self.remote_activities.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let Some(entries) = entries.as_mut() else { return; };
            let Some(index) = entries.iter().position(|(record, _)| std::ptr::eq(Arc::as_ptr(record).cast::<()>(), Arc::as_ptr(activity).cast::<()>()))
                else { return; };
            entries[index].1 &= !1; // REMOTE_ACTIVITY_FLAG_HOST_ACTIVITY
            if entries[index].1 == 0 { Some(entries.remove(index)) } else { None }
        };
        drop(removed);
    }
    /// Confirms the ProcessRecord-retained handle came from this same ATMS authority.
    pub(in crate::native_activity_task_manager) fn belongs_to(&self, owner: &ActivityTaskManagerAuthority) -> bool {
        std::ptr::eq(self.service.as_ptr(), owner)
    }

    pub(in crate::native_activity_task_manager) fn service_root(&self)
        -> Result<Arc<ActivityTaskManagerAuthority>, ActivityTaskWindowProcessError> {
        self.service.upgrade().ok_or(ActivityTaskWindowProcessError::OwnerReleased)
    }

    /// The original mOwner object, retained by this WPC. The caller keeps the WPC root.
    pub fn owner(&self) -> &dyn ActivityTaskWindowProcessOwner { self.owner.as_ref() }

    /// Original WindowProcessController.shouldKillProcessForRemovedTask.
    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn should_kill_process_for_removed_task(&self, task_id: i32) -> Result<bool, CallbackFailure> {
        let bindings = self.activities.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        for binding in bindings {
            let activity = binding.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if !activity.is_app_stopped_for_metrics() { return Ok(false); }
            let task = activity.task()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if task.launch_task_id() != task_id && task.recent_task_properties()?.in_recents {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Original ProcessRecord constructor's WPC creation. The caller holds AMS's monitor; this
    /// method does not move the resource read, Root callback or persister read outside it.
    pub fn construct(
        service: &Arc<ActivityTaskManagerAuthority>,
        info: ActivityTaskWindowProcessInfo,
        owner: Arc<dyn ActivityTaskWindowProcessOwner>,
    ) -> Result<Arc<Self>, ActivityTaskWindowProcessError> {
        let bg_launch_controller = BackgroundLaunchProcessController {
            service: Arc::downgrade(service),
            callback: service
                .background_start_callback
                .lock()
                .map_err(|_| ActivityTaskWindowProcessError::OwnerPoisoned)?
                .clone(),
            bal_opt_in_bound_client_uids: Mutex::new(None),
            background_start_privileges: Mutex::new(None),
        };
        let controller = Arc::new(Self {
            object_hash: AtomicI32::new(0),
            info,
            owner: Arc::clone(&owner),
            listener: owner,
            service: Arc::downgrade(service),
            bg_launch_controller,
            configuration: Mutex::new(WindowProcessConfiguration {
                requested_override: Configuration::default(),
                resolved_override: Configuration::default(),
                resolved_temporary: Configuration::default(),
                merged_override: Configuration::default(),
                has_requested_override: false,
                // Original ConfigurationContainer.mFullConfiguration constructor allocation.
                full: ConfigurationReference::new(),
                last_reported: Configuration::default(),
                last_reported_monitor: Arc::new(native_monitor_client::Monitor::new()),
                has_pending_change: false,
                last_top_activity_device_id: 0,
                activity_override_allowed: true,
                pause_dispatch_count: 0,
                activity_listener: None,
                display_area_listener: None,
            }),
            pid: AtomicI32::new(0),
            persistent: AtomicBool::new(false),
            instrumenting: AtomicBool::new(false),
            debugging: AtomicBool::new(false),
            rapid_activity_launch_count: AtomicI32::new(0),
            instrumentation_source_uid: AtomicI32::new(-1),
            instrumenting_with_background_activity_starts: AtomicBool::new(false),
            thread: Mutex::new(None),
            reported_proc_state: AtomicI32::new(20),
            current_proc_state: AtomicI32::new(20),
            current_adj: AtomicI32::new(-10_000),
            perceptible: AtomicBool::new(false),
            vr_thread_tid: Mutex::new(0),
            current_scheduling_group: AtomicI32::new(0),
            running_remote_animation: AtomicBool::new(false),
            running_recents_animation: AtomicBool::new(false),
            doze_animation_timeout: CallbackToken::new(),
            activity_state_flags: AtomicI32::new(0xffff),
            last_activity_finish_time: AtomicI64::new(0),
            last_activity_launch_time: AtomicI64::new(0),
            has_activities: AtomicBool::new(false),
            has_client_activities: AtomicBool::new(false),
            has_foreground_services: AtomicBool::new(false),
            has_ime_service: AtomicBool::new(false),
            has_overlay_ui: AtomicBool::new(false),
            has_top_ui: AtomicBool::new(false),
            has_recent_tasks: AtomicBool::new(false),
            using_wrapper: AtomicBool::new(false),
            crashing: AtomicBool::new(false),
            not_responding: AtomicBool::new(false),
            #[cfg(target_os = "android")]
            activities: Mutex::new(Vec::new()),
            #[cfg(target_os = "android")]
            inactive_activities: Mutex::new(None),
            #[cfg(target_os = "android")]
            recent_tasks: Mutex::new(Vec::new()),
            #[cfg(target_os = "android")]
            remote_activities: Mutex::new(None),
            has_cached_configuration: AtomicBool::new(false),
            pending_ui_clean: AtomicBool::new(false),
        });
        // Java evaluates info.packageName before the ComponentName package-name dereference.
        let sys_ui = service
            .get_sys_ui_service_component_locked()?
            .ok_or(ActivityTaskWindowProcessError::SystemUiServiceComponentNull)?;
        let is_sys_ui = sys_ui
            .package_utf16()
            .iter()
            .copied()
            .eq(controller.info.package_name.encode_utf16());
        if is_sys_ui || controller.info.uid % 100_000 == 1000 {
            controller
                .configuration
                .lock()
                .map_err(|_| ActivityTaskWindowProcessError::OwnerPoisoned)?
                .activity_override_allowed = false;
        }
        // ATMS.getGlobalConfiguration explicitly returns `new Configuration()` before WMS
        // installs Root. The Java comment names AMS.setSystemProcess's ProcessRecord as this
        // caller; later APP records read the same Root's live full configuration instead.
        let global_config = service.global_configuration_reference_for_tree()
            .map_err(ActivityTaskWindowProcessError::ConfigurationOriginal)?;
        controller.on_configuration_changed(&global_config)
            .map_err(|error| ActivityTaskWindowProcessError::ConfigurationOriginal(error.into_callback_failure()))?;
        service
            .package_config_persister
            .update_config_if_needed(controller.info.user_id, &controller.info.package_name)
            .map_err(ActivityTaskWindowProcessError::PackageConfig)?;
        Ok(controller)
    }

    /// Original volatile WPC field write from ProcessProfileRecord's same-controller binding.
    pub fn set_pending_ui_clean(&self, pending: bool) {
        self.pending_ui_clean.store(pending, Ordering::SeqCst);
    }

    /// Original hasPendingUiClean; not an AMS snapshot or a fixed construction-time value.
    pub fn has_pending_ui_clean(&self) -> bool {
        self.pending_ui_clean.load(Ordering::SeqCst)
    }

    /// Original WM→AM handoff; no AMS callback executes while the WM caller holds its lock.
    pub fn post_pending_ui_clean_msg(self: &Arc<Self>, pending: bool) -> Result<(), CallbackFailure> {
        self.post_pending_ui_message(PendingUiMessage::Set(pending))
    }

    /// Original setPendingUiCleanAndForceProcessStateUpTo posts the compound listener call.
    pub fn set_pending_ui_clean_and_force_process_state_up_to(self: &Arc<Self>, state: i32)
        -> Result<(), CallbackFailure> {
        self.post_pending_ui_message(PendingUiMessage::SetAndForceState(state))
    }

    /// Original addToPendingTop reads this WPC's uid, pid and nullable current thread.
    #[cfg(target_os = "android")]
    pub fn add_to_pending_top(&self) -> Result<(), CallbackFailure> {
        let service = self.service_root().map_err(CallbackFailure::new)?;
        let am = service.activity_manager_internal.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let thread = self.application_thread().map_err(CallbackFailure::new)?;
        am.add_pending_top_uid(self.uid(), self.pid(), thread.as_ref())
    }

    /// Original updateProcessInfo's WM preparation precedes its WM-to-AM message.
    #[cfg(target_os = "android")]
    pub fn update_process_info(self: &Arc<Self>, update_service_connection_activities: bool,
        activity_change: bool, update_oom_adj: bool, add_pending_top_uid: bool)
        -> Result<(), CallbackFailure> {
        let service = self.service_root().map_err(CallbackFailure::new)?;
        if add_pending_top_uid { self.add_to_pending_top()?; }
        if update_oom_adj {
            let root = service.supervisor.root_window_container()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            root.rank_task_layers()?;
            service.supervisor.finish_process_activity_state_batch_for_rank()?;
        }
        self.post_pending_ui_message(PendingUiMessage::UpdateProcessInfo {
            update_service_connection_activities, activity_change, update_oom_adj })
    }

    /// Original scheduleUpdateOomAdj queues only the same listener's process-info update.
    /// Unlike updateProcessInfo, it does not prepare WM OOM state before posting.
    pub fn schedule_update_oom_adj(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        self.post_pending_ui_message(PendingUiMessage::UpdateProcessInfo {
            update_service_connection_activities: false,
            activity_change: false,
            update_oom_adj: true,
        })
    }

    /// Original clearProfilerIfNeeded queues on ATMS.mH, never calls AM under WM's lock.
    pub(in crate::native_activity_task_manager) fn clear_profiler_if_needed(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        self.post_pending_ui_message(PendingUiMessage::ClearProfiler)
    }

    /// Original launch handoff: prepare WM OOM state, then post this listener at mH's front.
    #[cfg(target_os = "android")]
    pub fn on_start_activity(self: &Arc<Self>, top_state: i32,
        info: &native_framework::native_package_manager_internal_client::ResolvedActivity)
        -> Result<(), CallbackFailure> {
        let package_name = if info.flags & 1 == 0 || info.package_name != "android" {
            Some(info.package_name.clone())
        } else { None };
        if top_state == 2 { self.add_to_pending_top()?; }
        let service = self.service_root().map_err(CallbackFailure::new)?;
        let root = service.supervisor.root_window_container()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        root.rank_task_layers()?;
        service.supervisor.finish_process_activity_state_batch_for_rank()?;
        let set_profile_proc = {
            let app = service.profile_app.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            if app.as_deref() != Some(self.info.process_name.as_str()) { false } else {
                let process = service.profile_process.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
                match process {
                    None => true,
                    Some(process) => {
                        let process = process.upgrade().ok_or_else(|| CallbackFailure::new(
                            std::io::Error::new(std::io::ErrorKind::Other,
                                "ATMS profile process lost its AMS ProcessRecord root")))?;
                        Arc::ptr_eq(&process, self)
                    }
                }
            }
        };
        self.post_pending_ui_message_at_front(PendingUiMessage::StartActivity {
            top_state, set_profile_proc, package_name,
            version_code: info.application_long_version_code }, true)
    }

    /// Original updateServiceConnectionActivities uses the normal mH queue.
    pub fn update_service_connection_activities(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        self.post_pending_ui_message(PendingUiMessage::UpdateServiceConnectionActivities)
    }

    /// Original second-launch-failure callback uses the normal mH queue.
    pub fn app_died_for_launch(self: &Arc<Self>, reason: &str) -> Result<(), CallbackFailure> {
        self.post_pending_ui_message(PendingUiMessage::AppDied(reason.to_owned()))
    }

    fn post_pending_ui_message(self: &Arc<Self>, message: PendingUiMessage) -> Result<(), CallbackFailure> {
        self.post_pending_ui_message_at_front(message, false)
    }

    fn post_pending_ui_message_at_front(self: &Arc<Self>, message: PendingUiMessage, front: bool)
        -> Result<(), CallbackFailure> {
        // Root the same listener's WPC for the lifetime of the escaped ProcessRecord use.
        // This is not an additional owner instance or a permanent member strong edge.
        // typed() preserves the SAME mH identity and Looper; it creates no Handler or queue.
        let service = self.service_root().map_err(CallbackFailure::new)?;
        let handler = service.task_handler.typed(Arc::new(PendingUiDispatcher {
            listener: self.retained_listener()?, _process: Arc::clone(self),
        }));
        let options = MessageOptions { what: 0, callback_token: Some(CallbackToken::new()),
            ..MessageOptions::default() };
        let result = if front { handler.send_at_front(message, options) }
            else { handler.send(message, options) };
        match result {
            // WPC ignores sendMessage's false; rejection still releases the retained listener.
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(error)) => Err(error),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    pub(in crate::native_activity_task_manager) fn retained_listener(&self)
        -> Result<Arc<dyn ActivityTaskWindowProcessOwner>, CallbackFailure> {
        self.listener.retain_for_dispatch()
    }

    /// Changes the original remote-animation flag under the WM lock and queues the AMS update.
    pub fn set_running_remote_animation(self: &Arc<Self>, running: bool)
        -> Result<(), CallbackFailure> {
        if self.running_remote_animation.swap(running, Ordering::SeqCst) != running {
            self.update_running_remote_or_recents_animation()?;
        }
        Ok(())
    }

    /// Changes the original recents-animation flag under the WM lock and queues the AMS update.
    pub fn set_running_recents_animation(self: &Arc<Self>, running: bool)
        -> Result<(), CallbackFailure> {
        if self.running_recents_animation.swap(running, Ordering::SeqCst) != running {
            self.update_running_remote_or_recents_animation()?;
        }
        Ok(())
    }

    fn update_running_remote_or_recents_animation(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        self.post_pending_ui_message(PendingUiMessage::SetRunningRemoteAnimation(
            self.is_running_remote_transition()))
    }

    pub(in crate::native_activity_task_manager) fn is_running_remote_transition(&self) -> bool {
        self.running_remote_animation.load(Ordering::SeqCst)
            || self.running_recents_animation.load(Ordering::SeqCst)
    }

    /// The original WPC.mName used as the ProcessMap outer key.
    pub fn process_name(&self) -> &str {
        &self.info.process_name
    }

    /// The original WPC.mUid used as the ProcessMap inner key.
    pub fn uid(&self) -> i32 {
        self.info.uid
    }

    /// ProcessRecord.setPersistent's same-instance WPC call after ProcessNames.add.
    pub fn set_persistent(&self, persistent: bool) {
        self.persistent.store(persistent, Ordering::SeqCst);
    }

    /// ActivityRecord force-stop traversal reads the same WPC's persistent bit after
    /// ProcessRecord.setPersistent. This is a live field read, not an AMS process lookup.
    pub fn is_persistent(&self) -> bool {
        self.persistent.load(Ordering::SeqCst)
    }

    /// ProcessRecord.setActiveInstrumentation's matching WPC write. Its AMS caller
    /// must retain the original AM and process locks when it is paired.
    pub fn set_instrumenting(&self, instrumenting: bool, source_uid: i32,
        has_background_activity_start_privileges: bool) -> Result<(), String> {
        if !instrumenting && source_uid != -1 {
            return Err("WPC.setInstrumenting requires sourceUid=-1 when false".to_owned());
        }
        self.instrumenting.store(instrumenting, Ordering::SeqCst);
        self.instrumentation_source_uid.store(source_uid, Ordering::SeqCst);
        self.instrumenting_with_background_activity_starts.store(
            has_background_activity_start_privileges, Ordering::SeqCst);
        Ok(())
    }

    /// Original volatile mInstrumenting read used by Root's Home launch guard.
    pub fn is_instrumenting(&self) -> bool {
        self.instrumenting.load(Ordering::SeqCst)
    }

    /// ProcessRecord.setPid's same-instance WPC call before ProcessRecord.makeActive.
    pub fn set_pid(&self, pid: i32) {
        self.pid.store(pid, Ordering::SeqCst);
    }

    /// Original volatile debugging field supplied by AMS, not ApplicationInfo inferred here.
    pub fn set_debugging(&self, debugging: bool) {
        self.debugging.store(debugging, Ordering::SeqCst);
    }

    /// Original ProcessList writes the wrapper result to the same WPC.
    pub fn set_using_wrapper(&self, using_wrapper: bool) {
        self.using_wrapper.store(using_wrapper, Ordering::SeqCst);
    }

    /// Original instrumentation/wrapper timeout; normal value uses the shared Build snapshot.
    pub fn input_dispatching_timeout_millis(&self) -> Result<i64, CallbackFailure> {
        let service = self.service_root().map_err(CallbackFailure::new)?;
        let _monitor = service.global_lock.monitor.enter();
        if self.instrumenting.load(Ordering::SeqCst) || self.using_wrapper.load(Ordering::SeqCst) {
            Ok(60_000)
        } else {
            crate::native_activity_task_manager::default_input_dispatching_timeout_millis()
        }
    }

    /// ProcessRecord.setThread's original ATMS global-monitor callback. On initial makeActive,
    /// the already-selected configuration becomes last-reported with the same Binder identity.
    /// A null thread is committed before VisibleActivityProcessTracker.removeProcess, as in Java.
    pub fn set_thread(
        &self,
        thread: Option<binder::SpIBinder>,
    ) -> Result<(), CallbackFailure> {
        let service = self.service_root().map_err(CallbackFailure::new)?;
        let _monitor = service.global_lock.monitor.enter();
        let non_null = thread.is_some();
        let previous = {
            let mut current = self.thread.lock()
                .map_err(|_| CallbackFailure::new(ActivityTaskWindowProcessError::OwnerPoisoned))?;
            std::mem::replace(&mut *current, thread)
        };
        // Binder release may reenter the owner. Keep the original ATMS monitor, but never
        // release the old mThread while its additional Native data mutex is held.
        drop(previous);
        if non_null {
            let full=self.full_configuration_reference();
            self.set_last_reported_configuration_from_fields(&full)?;
        } else {
            // Original removeProcess(this) discards its return value: detaching mThread
            // does not enqueue the visibility-transition CPU diff Runnable.
            drop(service.visible_activity_process_tracker.remove_process(self));
        }
        Ok(())
    }

    /// Copies this same WPC's full Configuration at the original bindApplication read point.
    pub fn configuration(&self) -> Configuration {
        // Caller owns the original AM/WM monitor. End the extra Native field
        // mutex before serialization or a direct ApplicationThread callback.
        self.full_configuration_reference().snapshot()
    }

    /// Original registeredForDisplayAreaConfigChanges reads this same nullable
    /// registration, not the independent ActivityRecord configuration listener.
    pub fn registered_for_display_area_config_changes(&self) -> bool {
        self.configuration.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .display_area_listener.is_some()
    }

    /// Same ATMS LocalService authority reached by AMS through this ProcessRecord adapter.
    pub fn compatibility_info_for_package(&self, package: &str, uid: i32,
        info: native_framework::native_default_compatibility_info_client::ApplicationScreenInfo,
    ) -> Result<native_framework::native_default_compatibility_info_client::CompatibilityInfo, CallbackFailure> {
        self.service_root().map_err(CallbackFailure::new)?
            .compatibility_info_for_package(package, uid, info)
    }

    /// Same IApplicationThread Binder retained by the original WPC for caller resolution.
    pub fn application_thread(
        &self,
    ) -> Result<Option<binder::SpIBinder>, ActivityTaskWindowProcessError> {
        Ok(self
            .thread
            .lock()
            .map_err(|_| ActivityTaskWindowProcessError::OwnerPoisoned)?
            .clone())
    }

    /// ProcessStateRecord's same-WPC write point. This deliberately does not take the WM
    /// monitor: OomAdjuster holds the AM monitor and Java writes two volatile fields here.
    pub fn set_reported_proc_state(&self, state: i32) -> Result<(), CallbackFailure> {
        let previous = self.reported_proc_state.swap(state, Ordering::SeqCst);
        if previous < 16 || state >= 16 { return Ok(()); }
        let thread = self.thread.lock().unwrap().clone();
        let cached = self.has_cached_configuration.load(Ordering::SeqCst);
        if let Some(thread) = thread.filter(|_| cached) {
            // Original new Configuration(mLastReportedConfiguration), not an alias of that member.
            let config={
                let monitor=self.last_reported_configuration_monitor();
                let _object_monitor=monitor.enter();
                ConfigurationReference::from_value(copy_value_from_fields_original(
                    &self.configuration_fields(ProcessConfigurationMember::LastReported))?)
            };
            self.schedule_configuration_change(Some(&thread), Arc::new(config))
                .map_err(crate::native_activity_task_manager::ActivityTaskManagerError::into_callback_failure)?;
        }
        Ok(())
    }

    /// Original volatile mCurProcState; not mRepProcState.
    pub fn current_proc_state_for_metrics(&self) -> i32 { self.current_proc_state.load(Ordering::SeqCst) }
    /// Original volatile mCurAdj, initialized to INVALID_ADJ.
    pub fn current_adj_for_metrics(&self) -> i32 { self.current_adj.load(Ordering::SeqCst) }
    /// ProcessStateRecord.setCurProcState writes this original WPC volatile field.
    pub fn set_current_proc_state(&self, value: i32) { self.current_proc_state.store(value, Ordering::SeqCst); }

    /// Original entity-keyed background-launch privilege update, retaining its source lease.
    pub fn add_or_update_background_start_privileges(&self, entity: binder::SpIBinder,
        source: Arc<dyn std::any::Any + Send + Sync>, allows_background_activity: bool,
        allows_foreground_service: bool, originating_token: Option<binder::SpIBinder>)
        -> Result<(), CallbackFailure> {
        if !allows_background_activity && !allows_foreground_service {
            return Err(native_framework::native_throwable_sdk::illegal_argument_message(
                Some(&"backgroundStartPrivileges does not allow anything".to_utf16_vec())));
        }
        let identity_hash = Arc::as_ptr(&source).cast::<()>() as usize as i32;
        let entry = BackgroundLaunchPrivilege { entity, identity_hash, _source: source,
            allows_background_activity, allows_foreground_service, originating_token };
        let retired = {
            let mut fields = self.bg_launch_controller.background_start_privileges.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let entries = fields.get_or_insert_with(Vec::new);
            if let Some(index) = entries.iter().position(|old| old.entity == entry.entity) {
                Some(std::mem::replace(&mut entries[index], entry))
            } else {
                let index = entries.iter().position(|old| old.identity_hash > identity_hash)
                    .unwrap_or(entries.len());
                entries.insert(index, entry);
                None
            }
        };
        drop(retired);
        Ok(())
    }

    /// Original same-entity privilege removal; releases the retired source outside storage.
    pub fn remove_background_start_privileges(&self, entity: &binder::SpIBinder) {
        let retired = {
            let mut fields = self.bg_launch_controller.background_start_privileges.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.as_mut().and_then(|entries| entries.iter().position(|old| old.entity == *entity)
                .map(|index| entries.remove(index)))
        };
        drop(retired);
    }
    /// ProcessStateRecord.setCurAdj writes this original WPC volatile field.
    pub fn set_current_adj(&self, value: i32) { self.current_adj.store(value, Ordering::SeqCst); }
    /// Original ProcessStateRecord raw-adj setter mirrors the same volatile field.
    pub fn set_perceptible(&self, value: bool) { self.perceptible.store(value, Ordering::SeqCst); }
    /// Original LocalService.closeSystemDialogs background-process gate.
    #[allow(dead_code)] // Preserve the original policy fact for the still-unpaired closeSystemDialogs reader.
    pub(in crate::native_activity_task_manager) fn is_perceptible(&self) -> bool { self.perceptible.load(Ordering::SeqCst) }
    /// Original ProcessStateRecord setter's same-WPC volatile mCurSchedGroup mirror.
    pub fn set_current_scheduling_group(&self, value: i32) {
        self.current_scheduling_group.store(value, Ordering::SeqCst);
    }
    /// Original reverse mActivities scan, excluding the exact launched Record.
    #[cfg(target_os = "android")]
    pub fn has_started_activity_for_metrics<T: crate::native_activity_task_manager::ActivityTaskStarterRecord + ?Sized>(&self, launched: &T)
        -> Result<bool, CallbackFailure> {
        let activities = self.retained_activities()?;
        Ok(activities.into_iter().rev().any(|activity|
            !std::ptr::eq(Arc::as_ptr(&activity) as *const (), launched as *const T as *const ())
                && !activity.is_app_stopped_for_metrics()))
    }

    /// ConfigurationContainer parent update followed by WPC's original dispatch decision.
    /// Resolves this process's actual requested override, then makes the dispatch decision.
    pub(in crate::native_activity_task_manager) fn on_configuration_changed(&self, parent: &dyn ConfigurationFieldAccess)
        -> Result<(), crate::native_activity_task_manager::ActivityTaskManagerError> {
        use crate::native_activity_task_manager::ActivityTaskManagerError::ConfigurationOriginal;
        let service=self.service_root().map_err(|error| ConfigurationOriginal(error.into_callback_failure()))?;
        let _monitor=service.global_lock.monitor.enter();
        let previous=self.configuration_fields(ProcessConfigurationMember::Previous);
        let requested=self.configuration_fields(ProcessConfigurationMember::Requested);
        let resolved=self.configuration_fields(ProcessConfigurationMember::Resolved);
        let full=self.configuration_fields(ProcessConfigurationMember::Full);
        crate::native_configuration_container::save_previous_resolution(&previous,&resolved).map_err(ConfigurationOriginal)?;
        if read_process_configuration(&requested,|fields| fields.assets_seq).map_err(ConfigurationOriginal)? != 0
            && read_process_configuration(parent,|fields| fields.assets_seq).map_err(ConfigurationOriginal)?
                > read_process_configuration(&requested,|fields| fields.assets_seq).map_err(ConfigurationOriginal)? {
            requested.with_configuration_fields(&mut |fields| fields.assets_seq=0).map_err(ConfigurationOriginal)?;
        }
        crate::native_configuration_container::resolve_requested_override(&resolved,&requested).map_err(ConfigurationOriginal)?;
        resolved.with_configuration_fields(&mut |fields| fields.window.activity_type=0).map_err(ConfigurationOriginal)?;
        let seq=read_process_configuration(parent,|fields| fields.seq).map_err(ConfigurationOriginal)?;
        resolved.with_configuration_fields(&mut |fields| fields.seq=seq).map_err(ConfigurationOriginal)?;
        crate::native_configuration_container::commit_resolved_parent(&full,parent,&resolved).map_err(ConfigurationOriginal)?;
        // onMergedOverrideConfigurationChanged freshly reads getParent().
        let root={service.lock_state()?.root_window_container.clone()};
        let parent_merged=root.map(|root|root.merged_configuration_fields_for_process()).transpose().map_err(ConfigurationOriginal)?;
        crate::native_configuration_container::apply_merged_parent(&self.configuration_fields(ProcessConfigurationMember::Merged),
            parent_merged.as_deref().map(|source| source as &dyn native_framework::native_configuration::ConfigurationFieldAccess),&resolved).map_err(ConfigurationOriginal)?;
        // WPC has no child or change-listener entries, but the inherited equals still evaluates.
        crate::native_configuration_container::resolved_override_changed(&previous,&resolved).map_err(ConfigurationOriginal)?;
        // The original superclass full-configuration update precedes this display query.
        #[cfg(target_os = "android")]
        let device_id = {
            let bindings = self.activities.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            let activities = bindings.into_iter().map(|binding| binding.upgrade().ok_or(
                crate::native_activity_task_manager::ActivityTaskManagerError::ConfigurationEdgeUnpaired(
                    "WPC activity association lost its Record root before configuration query")))
                .collect::<Result<Vec<_>, _>>()?;
            match activities.into_iter().rev().find(|item| !item.is_finishing_for_process()) {
                Some(activity) => match activity.display_id_for_process_configuration()
                    .map_err(crate::native_activity_task_manager::ActivityTaskManagerError::ExternalEffect)? {
                    -1 | 0 => 0,
                    _ => return Err(crate::native_activity_task_manager::ActivityTaskManagerError::ConfigurationEdgeUnpaired(
                        "WPC top activity VirtualDeviceManager display query")),
                },
                None => 0,
            }
        };
        #[cfg(not(target_os = "android"))]
        let device_id = 0;
        let device_changed={
            let mut state=self.configuration.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let changed=device_id!=state.last_top_activity_device_id;
            if changed {state.last_top_activity_device_id=device_id;} changed
        };
        if equals_fields_original(&self.configuration_fields(ProcessConfigurationMember::LastReported),&full)
            .map_err(ConfigurationOriginal)? & !device_changed {
            if native_framework::native_build_time_owner::is_debuggable().map_err(ConfigurationOriginal)?
                && self.has_ime_service.load(Ordering::SeqCst) {
                let mut message="Current config: ".to_utf16_vec();
                message.extend(diagnostic_text_from_fields(&full).map_err(ConfigurationOriginal)?);
                message.extend(" unchanged for IME proc ".encode_utf16());message.extend(self.info.process_name.encode_utf16());
                native_framework::native_log_output::warning_nullable(native_framework::native_log_output::SYSTEM,
                    Some(&"ActivityTaskManager".to_utf16_vec()),Some(&message)).map_err(ConfigurationOriginal)?;
            }
            return Ok(());
        }
        if self.configuration.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pause_dispatch_count>0 {
            self.configuration.lock().unwrap_or_else(std::sync::PoisonError::into_inner).has_pending_change=true; return Ok(());
        }
        self.configuration.lock().unwrap_or_else(std::sync::PoisonError::into_inner).has_pending_change=false;
        if self.thread.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_none() {
            if native_framework::native_build_time_owner::is_debuggable().map_err(ConfigurationOriginal)?
                && self.has_ime_service.load(Ordering::SeqCst) {
                let message=format!("Unable to send config for IME proc {}: no app thread",self.info.process_name).to_utf16_vec();
                native_framework::native_log_output::warning_nullable(native_framework::native_log_output::SYSTEM,
                    Some(&"ActivityTaskManager".to_utf16_vec()),Some(&message)).map_err(ConfigurationOriginal)?;
            }
            return Ok(());
        }
        let seq=service.increase_configuration_seq_locked()?;
        full.with_configuration_fields(&mut|fields| fields.seq=seq).map_err(ConfigurationOriginal)?;
        self.set_last_reported_configuration_from_fields(&full).map_err(ConfigurationOriginal)?;
        if self.reported_proc_state.load(Ordering::SeqCst)>=16 {
            self.has_cached_configuration.store(true,Ordering::SeqCst);
            if self.reported_proc_state.load(Ordering::SeqCst)>=16 {return Ok(());}
        }
        // scheduleConfigurationChange evaluates mThread again at its call site.
        let thread={self.thread.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()};
        self.schedule_configuration_change(thread.as_ref(),Arc::new(self.full_configuration_reference()))
    }

    fn schedule_configuration_change(&self,thread:Option<&binder::SpIBinder>,
        configuration:Arc<dyn ConfigurationFieldAccess+Send+Sync>)->Result<(),crate::native_activity_task_manager::ActivityTaskManagerError>{
        self.schedule_configuration_change_inner(thread,configuration).map_err(|error|
            crate::native_activity_task_manager::ActivityTaskManagerError::ConfigurationOriginal(error.into_callback_failure()))
    }
    fn schedule_configuration_change_inner(&self, thread:Option<&binder::SpIBinder>,
        configuration:Arc<dyn ConfigurationFieldAccess+Send+Sync>)->Result<(),crate::native_activity_task_manager::ActivityTaskManagerError>{
        // The local system ApplicationThread retains its synchronous preExecute
        // and typed H send. Only the actual remote Binder path serializes.
        let service = self.service_root().map_err(|error|
            crate::native_activity_task_manager::ActivityTaskManagerError::ConfigurationOriginal(CallbackFailure::new(error)))?;
        // These original calls precede cached=false and the schedule-only try.
        // Real Configuration.toString fixes its retained LocaleList; reuse its
        // existing owner implementation rather than Rust Debug or new formatting.
        if native_framework::native_protolog_owner::wm_debug_configuration_enabled() {
            let name = self.info.process_name.to_utf16_vec();
            let config = diagnostic_text_from_fields(configuration.as_ref())
                .map_err(crate::native_activity_task_manager::ActivityTaskManagerError::ConfigurationOriginal)?;
            native_framework::native_protolog_owner::verbose_wm_debug_configuration_send(&name, &config)
                .map_err(crate::native_activity_task_manager::ActivityTaskManagerError::ConfigurationOriginal)?;
        }
        let debuggable = native_framework::native_build_time_owner::is_debuggable()
            .map_err(crate::native_activity_task_manager::ActivityTaskManagerError::ConfigurationOriginal)?;
        if debuggable && self.has_ime_service.load(Ordering::SeqCst) {
            let mut message = "Sending to IME proc ".to_utf16_vec();
            message.extend(self.info.process_name.encode_utf16());
            message.extend(" new config ".encode_utf16());
            message.extend(diagnostic_text_from_fields(configuration.as_ref())
                .map_err(crate::native_activity_task_manager::ActivityTaskManagerError::ConfigurationOriginal)?);
            native_framework::native_log_output::verbose_nullable(native_framework::native_log_output::SYSTEM,
                Some(&"ActivityTaskManager".to_utf16_vec()), Some(&message))
                .map_err(crate::native_activity_task_manager::ActivityTaskManagerError::ConfigurationOriginal)?;
        }
        self.has_cached_configuration.store(false, Ordering::SeqCst);
        let device_id = self.configuration.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .last_top_activity_device_id;
        let thread=thread.ok_or_else(||crate::native_activity_task_manager::ActivityTaskManagerError::ConfigurationOriginal(
            native_framework::native_throwable_sdk::null_pointer_failure()))?;
        let result = if *thread == service.system_thread.application_thread().as_binder() {
            service.system_thread.schedule_local_configuration_change_from_fields(configuration, device_id)
        } else {
            service.system_thread.schedule_remote_configuration_change_from_fields(
                thread, configuration.as_ref(), device_id)
        };
        if let Err(original) = result {
            // Catch only real producer-declared Exception. Opaque Native errors
            // and Error retain the same failure instead of becoming an ACK.
            if !native_framework::native_throwable_sdk::is_exception(&original) {
                return Err(crate::native_activity_task_manager::ActivityTaskManagerError::ConfigurationOriginal(original));
            }
            let readout = native_framework::native_throwable_sdk::borrowed_readout(&original)
                .ok_or_else(|| crate::native_activity_task_manager::ActivityTaskManagerError::ConfigurationOriginal(original.clone()))?;
            let mut message = "Failed to schedule configuration change: ".to_utf16_vec();
            message.extend(self.owner.original_description_utf16());
            unsafe { native_framework::native_log_output::write_exception_utf16(
                native_framework::native_log_output::SYSTEM, 6,
                &"ActivityTaskManager".to_utf16_vec(), &message, readout)
            }.map_err(|result| crate::native_activity_task_manager::ActivityTaskManagerError::ConfigurationOriginal(
                native_framework::native_log_output::LogPrintFailure::into_callback_failure(result)))?;
        }
        Ok(())
    }

    /// Original nesting counter, independent of whether a change is pending.
    pub fn pause_configuration_dispatch(&self) {
        let mut state = self.configuration.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        state.pause_dispatch_count = state.pause_dispatch_count.wrapping_add(1);
    }

    /// Original background-launch controller's clear of this same process's bound client UIDs.
    pub fn clear_bound_client_uids(&self) {
        self.bg_launch_controller.bal_opt_in_bound_client_uids.lock()
            .unwrap_or_else(|error| error.into_inner()).get_or_insert_with(Vec::new).clear();
    }

    /// Original compat-gated bound-client UID insertion, without creating another client list.
    pub fn add_bound_client_uid(&self, uid: i32, package: &str, flags: u64)
        -> Result<(), CallbackFailure> {
        let enabled = crate::native_activity_task_manager::compat_mode_packages::compat_enabled(261_072_174,
            Some(&package.to_utf16_vec()), uid / 100_000)?;
        if !enabled || flags & 0x0000_0200 != 0 {
            let mut clients = self.bg_launch_controller.bal_opt_in_bound_client_uids.lock()
                .unwrap_or_else(|error| error.into_inner());
            let clients = clients.get_or_insert_with(Vec::new);
            if !clients.contains(&uid) { clients.push(uid); }
        }
        Ok(())
    }

    /// Original getReportedProcState at LaunchActivityItem parameter evaluation.
    pub fn reported_proc_state_for_launch(&self) -> i32 {
        self.reported_proc_state.load(Ordering::SeqCst)
    }

    /// Original hasEverLaunchedActivity reads the existing time; no shadow first-launch flag.
    pub fn has_ever_launched_activity(&self) -> bool {
        self.last_activity_launch_time.load(Ordering::SeqCst) > 0
    }

    /// Original prepareConfigurationForLaunchingActivity commits pending/seq/cache before
    /// MergedConfiguration copies it. A failed later send does not undo these same fields.
    pub fn prepare_configuration_for_launching_activity(&self)
        -> Result<Configuration, CallbackFailure> {
        let pending = {
            let mut state = self.configuration.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let pending = state.has_pending_change;
            if pending { state.has_pending_change = false; }
            pending
        };
        if pending {
            let sequence = self.service_root().map_err(CallbackFailure::new)?
                .increase_configuration_seq_locked().map_err(CallbackFailure::new)?;
            self.configuration_fields(ProcessConfigurationMember::Full)
                .with_configuration_fields(&mut|fields|fields.seq=sequence)?;
        }
        self.has_cached_configuration.store(false, Ordering::SeqCst);
        Ok(self.full_configuration_reference().snapshot())
    }

    /// Original success-only reported configuration update selected by Supervisor's seq gate.
    pub fn set_last_reported_configuration_after_launch(&self, configuration: &Configuration) {
        let monitor=self.last_reported_configuration_monitor();
        let _object_monitor=monitor.enter();
        // This existing value-only launch receipt remains its original interface.
        // The same original object monitor also serializes this writer with the cached copy.
        self.configuration.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .last_reported = configuration.clone();
    }

    /// Original WPC profiler gate reads the constructor-created ATMS fields at
    /// this parameter's evaluation point, after ActivityRecord.takeOptions.
    pub fn create_profiler_info_for_launch(&self) -> Result<Option<Arc<
        native_framework::native_application_thread_client::launch_activity_transport::
            NativeProfilerInfo>>, CallbackFailure> {
        let service = self.service_root().map_err(CallbackFailure::new)?;
        let info = service.profiler_info.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let Some(info) = info else { return Ok(None); };
        if info.profileFile.is_none() { return Ok(None); }
        let app = service.profile_app.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if app.as_deref() != Some(self.info.process_name.as_str()) { return Ok(None); }
        let process = service.profile_process.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(process) = process {
            let process = process.upgrade().ok_or_else(|| CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Other,
                    "ATMS profile process lost its AMS ProcessRecord root")))?;
            if !std::ptr::eq(Arc::as_ptr(&process), self) { return Ok(None); }
        }
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "WPC active ProfilerInfo dup/close/copy receiver is not paired")))
    }

    /// Original resume reports pending state without dispatching or clearing it.
    pub fn resume_configuration_dispatch(&self) -> bool {
        let mut state = self.configuration.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.pause_dispatch_count == 0 { return false; }
        state.pause_dispatch_count -= 1;
        state.has_pending_change
    }

    /// WindowProcessController.destroy is reached only from PID-map removal, never replacement.
    /// Registrations are released in AOSP's activity-then-display order.
    fn destroy(&self) -> Result<(), CallbackFailure> {
        #[cfg(target_os = "android")]
        self.unregister_activity_configuration_listener()?;
        #[cfg(not(target_os = "android"))]
        {
        let activity = self.configuration.lock()
            .map_err(|_| CallbackFailure::new(ActivityTaskWindowProcessError::OwnerPoisoned))?
            .activity_listener.clone();
        if let Some(listener) = activity {
            listener.unregister()?;
            let removed = self.configuration.lock()
                .map_err(|_| CallbackFailure::new(ActivityTaskWindowProcessError::OwnerPoisoned))?
                .activity_listener.take();
            drop(removed);
        }
        }
        #[cfg(target_os = "android")]
        self.unregister_display_area_configuration_listener()?;
        #[cfg(not(target_os = "android"))]
        {
        let display_area = self.configuration.lock()
            .map_err(|_| CallbackFailure::new(ActivityTaskWindowProcessError::OwnerPoisoned))?
            .display_area_listener.clone();
        if let Some(listener) = display_area {
            listener.unregister()?;
            let removed = self.configuration.lock()
                .map_err(|_| CallbackFailure::new(ActivityTaskWindowProcessError::OwnerPoisoned))?
                .display_area_listener.take();
            drop(removed);
        }
        }
        Ok(())
    }
}

impl ActivityTaskManagerAuthority {
    /// The caller releases the WM lock before invoking the original AMS listener.
    pub fn set_process_animating_while_dozing(self: &Arc<Self>,
        process: Option<&Arc<ActivityTaskWindowProcessController>>) -> Result<(), CallbackFailure> {
        const DOZE_ANIMATING_STATE_RETAIN_TIME_MS: u64 = 2_000;
        let Some(process) = process else { return Ok(()); };
        let listener = process.retained_listener()?;
        listener.set_running_remote_animation(true)?;
        let token = process.doze_animation_timeout;
        self.task_handler.remove_callbacks(token, None);
        let timeout = self.task_handler.typed(Arc::new(DozeAnimationTimeout {
            process: Arc::clone(process),
            service: Arc::clone(self),
            _listener: listener,
        }));
        match timeout.send_delayed((), DOZE_ANIMATING_STATE_RETAIN_TIME_MS, MessageOptions {
            callback_token: Some(token),
            ..MessageOptions::default()
        }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(error)) => Err(error),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
}


/// The original ATMS WindowProcessControllerMap, separate from mProcessNames and AMS's PID map.
/// ArraySet membership is by WPC object identity; no ordering contract is exposed here.
#[derive(Default)]
pub(in crate::native_activity_task_manager) struct WindowProcessControllerMap {
    by_pid: BTreeMap<i32, Arc<ActivityTaskWindowProcessController>>,
    by_uid: BTreeMap<i32, Vec<Arc<ActivityTaskWindowProcessController>>>,
}

impl WindowProcessControllerMap {
    pub(in crate::native_activity_task_manager) fn process_for_pid(&self, pid: i32)
        -> Option<Arc<ActivityTaskWindowProcessController>> {
        self.by_pid.get(&pid).cloned()
    }
    fn get_process(&self, pid: i32) -> Option<Arc<ActivityTaskWindowProcessController>> {
        self.by_pid.get(&pid).cloned()
    }

    pub(in crate::native_activity_task_manager) fn processes_reverse(&self) -> Vec<Arc<ActivityTaskWindowProcessController>> {
        self.by_pid.values().rev().cloned().collect()
    }
    fn remove_from_uid(&mut self, process: &Arc<ActivityTaskWindowProcessController>) {
        let uid = process.uid();
        if let Some(processes) = self.by_uid.get_mut(&uid) {
            processes.retain(|candidate| !Arc::ptr_eq(candidate, process));
            if processes.is_empty() {
                self.by_uid.remove(&uid);
            }
        }
    }

    fn put(&mut self, pid: i32, process: Arc<ActivityTaskWindowProcessController>) {
        // WindowProcessControllerMap.put removes the replaced WPC from its UID set before
        // publishing the new PID entry. A replaced WPC is not destroyed by this operation.
        if let Some(previous) = self.by_pid.insert(pid, Arc::clone(&process)) {
            self.remove_from_uid(&previous);
        }
        let processes = self.by_uid.entry(process.uid()).or_default();
        if !processes.iter().any(|candidate| Arc::ptr_eq(candidate, &process)) {
            processes.push(process);
        }
    }

    fn remove(&mut self, pid: i32) -> Option<Arc<ActivityTaskWindowProcessController>> {
        if let Some(process) = self.by_pid.remove(&pid) {
            self.remove_from_uid(&process);
            Some(process)
        } else {
            None
        }
    }
}

impl ActivityTaskManagerAuthority {
    /// WindowState's original process-global query: system/negative PID short-circuits
    /// before the monitor, otherwise the raw PID-map lookup stays under the same lock.
    #[cfg(target_os = "android")]
    pub fn global_configuration_for_window_pid(&self, pid: i32)
        -> Result<Configuration, CallbackFailure> {
        extern "C" { fn getpid() -> i32; }
        if pid == unsafe { getpid() } || pid < 0 {
            return self.global_configuration_for_record();
        }
        let _monitor = self.global_lock.monitor.enter();
        let process = self.process_map.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .get_process(pid);
        match process {
            Some(process) => Ok(process.configuration()),
            None => self.global_configuration_for_record(),
        }
    }

    /// Original getGlobalConfigurationForPid, retaining the selected actual fields.
    pub fn global_configuration_fields_for_window_pid(&self,pid:i32)
        ->Result<Arc<dyn ConfigurationFieldAccess+Send+Sync>,CallbackFailure>{
        extern "C" {fn getpid()->i32;}
        if pid==unsafe{getpid()}||pid<0 {return Ok(Arc::new(self.global_configuration_reference_for_tree()?));}
        let _monitor=self.global_lock.monitor.enter();
        let process={self.process_map.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get_process(pid)};
        match process {
            Some(process)=>Ok(Arc::new(process.full_configuration_reference())),
            None=>Ok(Arc::new(self.global_configuration_reference_for_tree()?)),
        }
    }

    /// Session.windowAddedLocked reads the actual raw PID map under the caller's
    /// same WM global monitor, without getProcessController's UID-range filter.
    pub fn process_controller_for_session_pid(&self, pid: i32)
        -> Option<Arc<ActivityTaskWindowProcessController>> {
        self.process_map.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .get_process(pid)
    }

    /// Original ATMS.onImeWindowSetOnDisplayArea. The caller holds the same WM
    /// global monitor; no UID-range filter, process creation or extra lock is added.
    #[cfg(target_os = "android")]
    pub fn on_ime_window_set_on_display_area(&self, pid: i32,
        display: Arc<dyn ActivityTaskDisplayAreaConfiguration>) -> Result<(), CallbackFailure> {
        extern "C" { fn getpid() -> i32; }
        if pid == unsafe { getpid() } || pid < 0 {
            if native_framework::native_protolog_owner::wm_debug_configuration_enabled() {
                native_framework::native_protolog_owner::warn_wm_debug_configuration(-1_810_446_914, None)?;
            }
            return Ok(());
        }
        let process = self.process_map.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .get_process(pid);
        let Some(process) = process else {
            if native_framework::native_protolog_owner::wm_debug_configuration_enabled() {
                native_framework::native_protolog_owner::warn_wm_debug_configuration(-449_118_559, Some(pid))?;
            }
            return Ok(());
        };
        process.register_display_area_configuration_listener(Some(display))
    }

    /// Original getProcessController(pid,uid), distinct from Starter's raw PID-map fallback.
    pub fn process_controller_for_launch_pid_uid(&self, pid: i32, uid: i32)
        -> Result<Option<Arc<ActivityTaskWindowProcessController>>, CallbackFailure> {
        let _monitor = self.global_lock.monitor.enter();
        let app_id = uid.rem_euclid(100_000);
        if !(10_000..=19_999).contains(&app_id) { return Ok(None); }
        Ok(self.process_map.lock().map_err(|_|
            CallbackFailure::new(ActivityTaskWindowProcessError::OwnerPoisoned))?
            .get_process(pid).filter(|process| process.uid() == uid))
    }

    /// Original ActivityRecord.isProcessRunning mProcessNames.get(name,uid),
    /// including SYSTEM_UID's exact entry rather than Starter's special UID scan.
    pub fn process_controller_for_starting_window(&self, name: &str, uid: i32)
        -> Result<Option<Arc<ActivityTaskWindowProcessController>>, CallbackFailure> {
        self.get_process_controller_for_name(name, uid).map_err(CallbackFailure::new)
    }

    /// Original SYSTEM_UID name lookup scans non-application UIDs in sorted order;
    /// other callers use the exact original ProcessNames entry.
    pub fn process_controller_for_launch_name(&self, name: &str, uid: i32)
        -> Result<Option<Arc<ActivityTaskWindowProcessController>>, CallbackFailure> {
        let _monitor = self.global_lock.monitor.enter();
        let names = self.process_names.lock().map_err(|_|
            CallbackFailure::new(ActivityTaskWindowProcessError::OwnerPoisoned))?;
        let Some(processes) = names.get(name) else { return Ok(None); };
        if uid == 1000 {
            Ok(processes.values().find(|process| {
                let app_id = process.uid().rem_euclid(100_000);
                !(10_000..=19_999).contains(&app_id)
                    && process.uid().div_euclid(100_000) == uid.div_euclid(100_000)
            }).cloned())
        } else { Ok(processes.get(&uid).cloned()) }
    }

    /// ActivityStarter's realCallingPid fallback reads the original PID map after the
    /// interceptor/review branches. A null IApplicationThread caller does not imply that
    /// this lookup is null: an in-process SystemServer call can identify its same WPC.
    #[allow(dead_code)] // Same map lookup retained for the unpaired generic Starter branch.
    pub(in crate::native_activity_task_manager) fn get_process_controller_for_pid(&self, pid: i32)
        -> Result<Option<Arc<ActivityTaskWindowProcessController>>, ActivityTaskWindowProcessError> {
        let _monitor = self.global_lock.monitor.enter();
        Ok(self.process_map.lock()
            .map_err(|_| ActivityTaskWindowProcessError::OwnerPoisoned)?
            .get_process(pid))
    }

    /// Supervisor.startSpecificActivity reads mProcessNames using the already-selected
    /// ActivityRecord process name and application UID, under the same global monitor.
    #[allow(dead_code)] // Same lookup retained; cold launch uses its paired projection.
    pub(in crate::native_activity_task_manager) fn get_process_controller_for_name(&self, process_name: &str, uid: i32)
        -> Result<Option<Arc<ActivityTaskWindowProcessController>>, ActivityTaskWindowProcessError> {
        let _monitor = self.global_lock.monitor.enter();
        Ok(self.process_names.lock()
            .map_err(|_| ActivityTaskWindowProcessError::OwnerPoisoned)?
            .get(process_name).and_then(|processes| processes.get(&uid)).cloned())
    }

    /// AMS.addPidLocked's synchronous callback under the original ATMS global monitor.
    pub fn on_process_mapped(&self, pid: i32,
        process: Arc<ActivityTaskWindowProcessController>)
        -> Result<(), ActivityTaskWindowProcessError> {
        if !process.belongs_to(self) {
            return Err(ActivityTaskWindowProcessError::WrongHandle);
        }
        let _monitor = self.global_lock.monitor.enter();
        self.process_map.lock()
            .map_err(|_| ActivityTaskWindowProcessError::OwnerPoisoned)?
            .put(pid, process);
        Ok(())
    }

    /// AMS.removePidLocked calls this only after its expected-record removal succeeded.
    pub fn on_process_unmapped(&self, pid: i32)
        -> Result<(), CallbackFailure> {
        let _monitor = self.global_lock.monitor.enter();
        let removed = self.process_map.lock()
            .map_err(|_| CallbackFailure::new(ActivityTaskWindowProcessError::OwnerPoisoned))?
            .remove(pid);
        if let Some(process) = removed {
            process.destroy()?;
        }
        Ok(())
    }

    /// `getProcessController(IApplicationThread)` scans the same ProcessMap under ATMS's global
    /// monitor. The normal live Binder maps to one WPC; a duplicate remains explicit WIP until
    /// Java ArrayMap hash/collision iteration order is preserved by the Native map as well.
    #[allow(dead_code)] // The original ActivityStarter tx1 call site is not publishable yet.
    pub(in crate::native_activity_task_manager) fn get_process_controller_for_thread(
        &self,
        thread: &binder::SpIBinder,
    ) -> Result<Option<Arc<ActivityTaskWindowProcessController>>, ActivityTaskWindowProcessError> {
        let _monitor = self.global_lock.monitor.enter();
        let names = self.process_names.lock()
            .map_err(|_| ActivityTaskWindowProcessError::OwnerPoisoned)?;
        let mut found = None;
        for processes in names.values() {
            for process in processes.values() {
                if process.application_thread()?.as_ref() == Some(thread) {
                    if found.is_some() {
                        return Err(ActivityTaskWindowProcessError::AmbiguousThreadBinder);
                    }
                    found = Some(Arc::clone(process));
                }
            }
        }
        Ok(found)
    }

    fn get_package_manager_internal_locked(
        &self,
    ) -> Result<PackageManagerInternal, ActivityTaskWindowProcessError> {
        if let Some(pm) = self
            .process_package_cache
            .lock()
            .map_err(|_| ActivityTaskWindowProcessError::OwnerPoisoned)?
            .pm_internal
            .clone()
        {
            return Ok(pm);
        }
        let pm = PackageManagerInternal::get()
            .ok_or(ActivityTaskWindowProcessError::PackageManagerInternalNull)?;
        self.process_package_cache
            .lock()
            .map_err(|_| ActivityTaskWindowProcessError::OwnerPoisoned)?
            .pm_internal = Some(pm.clone());
        Ok(pm)
    }

    /// The ActivityRecord constructor uses the original ATMS PackageManager cache.
    pub fn get_sys_ui_service_component_locked(
        &self,
    ) -> Result<Option<Utf16ComponentName>, ActivityTaskWindowProcessError> {
        if let Some(component) = self
            .process_package_cache
            .lock()
            .map_err(|_| ActivityTaskWindowProcessError::OwnerPoisoned)?
            .sys_ui_service_component
            .clone()
        {
            return Ok(Some(component));
        }
        // Preserve the original partial assignment: a later resource failure retains mPmInternal,
        // while a null ComponentName is not cached and a later call can query again.
        let pm = self.get_package_manager_internal_locked()?;
        let component = pm
            .system_ui_service_component()
            .map_err(ActivityTaskWindowProcessError::Resource)?;
        if let Some(component) = &component {
            self.process_package_cache
                .lock()
                .map_err(|_| ActivityTaskWindowProcessError::OwnerPoisoned)?
                .sys_ui_service_component = Some(component.clone());
        }
        Ok(component)
    }

    /// Original mInternal.onProcessAdded under ATMS.mGlobalLockWithoutBoost. Same Arc as the
    /// AMS ProcessRecord field; replacement returns/drops the old reference after state borrow.
    pub fn on_process_added(
        &self,
        process: Arc<ActivityTaskWindowProcessController>,
    ) -> Result<(), ActivityTaskWindowProcessError> {
        if !process.belongs_to(self) {
            return Err(ActivityTaskWindowProcessError::WrongHandle);
        }
        let _monitor = self.global_lock.monitor.enter();
        let old = self
            .process_names
            .lock()
            .map_err(|_| ActivityTaskWindowProcessError::OwnerPoisoned)?
            .entry(process.process_name().to_owned())
            .or_default()
            .insert(process.uid(), process);
        drop(old);
        Ok(())
    }

    /// Original mInternal.onProcessRemoved is called even when ProcessMap.remove found no old
    /// ProcessRecord. AMS preserves remove-before-put and invokes this synchronously in mProcLock.
    pub fn on_process_removed(
        &self,
        name: &str,
        uid: i32,
    ) -> Result<(), CallbackFailure> {
        let _monitor = self.global_lock.monitor.enter();
        let removed = {
            let mut names = self
                .process_names
                .lock()
                .map_err(|_| CallbackFailure::new(ActivityTaskWindowProcessError::OwnerPoisoned))?;
            let removed = names.get_mut(name).and_then(|uids| uids.remove(&uid));
            if names.get(name).map_or(false, BTreeMap::is_empty) {
                names.remove(name);
            }
            removed
        };
        drop(removed);
        Ok(())
    }
}

impl ActivityTaskWindowProcessController {
    /// Original WindowProcessController.toString for the same ProcessRecord owner.
    pub fn object_to_string_for_anr(&self)->Vec<u16> {
        self.owner.original_description_utf16()
    }
    pub(in crate::native_activity_task_manager) fn object_identity_hash_code(&self)->i32 {
        native_core_oj::native_java_lang_object::identity_hash_code(&self.object_hash)
    }
}
impl PartialEq for ActivityTaskWindowProcessController {
    fn eq(&self,other:&Self)->bool{std::ptr::eq(self,other)}
}
impl Eq for ActivityTaskWindowProcessController {}
