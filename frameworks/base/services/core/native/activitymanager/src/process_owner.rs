// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Production construction boundary for ActivityManager's process mainline.
//!
//! This stays inside the AMS owner rather than making SystemServer reproduce ProcessList's
//! construction order.  Service/Broadcast/PendingIntent are attached only after their D02 owner
//! facts exist; this early portion owns process start, lmkd/process-group effects and OOM state.

use super::BinderApplicationThreadTransport;
/// Preserve the newly reached original constructor Throwable without changing
/// old Native-only diagnostic failures into Android exceptions or formatting it.
#[derive(Debug)]
pub enum ProcessOwnerStartFailure {
    /// The original constructor failure, retaining its Throwable and complete sources.
    Original(CallbackFailure),
    /// A Native construction diagnostic without an inferred Android exception class.
    Native(String),
}
impl From<String> for ProcessOwnerStartFailure{fn from(value:String)->Self{Self::Native(value)}}
impl From<CallbackFailure> for ProcessOwnerStartFailure{fn from(value:CallbackFailure)->Self{Self::Original(value)}}
impl ProcessOwnerStartFailure{
    /// Transfers the original failure unchanged, wrapping only a Native diagnostic.
    pub fn into_callback_failure(self)->CallbackFailure{match self{
        Self::Original(failure)=>failure,
        Self::Native(message)=>CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,message)),
    }}
}
impl std::fmt::Display for ProcessOwnerStartFailure{
    fn fmt(&self,out:&mut std::fmt::Formatter<'_>)->std::fmt::Result{match self{
        Self::Original(failure)=>write!(out,"{failure}"),Self::Native(message)=>out.write_str(message),
    }}
}
impl std::error::Error for ProcessOwnerStartFailure{}
use super::attach_policy::{ActivityManagerConstantsAuthority, BinderHeavyHitterResourceDefaults,
    BinderHeavyHitterState};
use binder::binder_impl::IBinderInternal;
use binder::SpIBinder;
use crate::native_activity_task_manager::{ActivityTaskManagerAuthority,
    ActivityTaskWindowProcessController, ActivityTaskWindowProcessInfo,
    ActivityTaskWindowProcessOwner};
#[cfg(native_services_image)]
use crate::native_activity_task_manager::{ActivityTaskManagerLocalServiceLease as ActivityTaskManagerInternal, WindowProcessHandle};
#[cfg(not(native_services_image))]
use crate::native_activity_task_manager_internal_client::{ActivityTaskManagerInternal, WindowProcessHandle};
use native_framework::native_handler_runtime::CallbackFailure;
use crate::native_activity_manager_process_launcher::NativeAppProcessSpawner;
use crate::native_activity_manager_runtime::app_exit_info::{AppExitInfoAuthority, AppExitInfoFiles};
use crate::native_activity_manager_runtime::oom_adjuster::{
    OomAdjusterApplicationThreadSource, OomAdjusterAuthority, OomAdjusterProcessLimitSource,
};
use crate::native_activity_manager_runtime::process::{
    HostingRecord, HostingType, ProcessCompatSource, ProcessIsolatedUidSource, ProcessKernelSource,
    ProcessListAuthority, ProcessListBinding,
    ProcessPackageStartabilityReceipt as ProcessListPackageStartabilityReceipt,
    ProcessPackageStartabilitySource as ProcessListPackageStartabilitySource,
    ProcessPackageVisibilitySource, ProcessPermissionProjection, ProcessRecordReportReference,
    ProcessTopAppReference, ProcessComputeOomAdjCallback,
    ProcessUidAppOpsEffects, ProcessUidBatteryEffects, ProcessUidPermissionQuery,
    ProcessWindowController, ProcessWindowControllerBinding, ProcessWindowControllerFactory,
    ProcessRecordCreationInfo,
    ProcessSpawner, ProcessStorageSource,
};
use crate::native_activity_manager_runtime::process_kernel::ProcessKernelAuthority;
use crate::native_activity_manager_runtime::user_controller::UserControllerAuthority;
use crate::native_activity_manager_runtime::ActivityManagerRuntime;
pub(crate) use crate::native_activity_manager_runtime::process::ProcessStartFailureCleanup;
use native_framework::native_handler_runtime::Handler;
use native_framework::native_throwable_sdk;
use native_framework::native_intent::ComponentName;
use crate::native_package_service::activity_manager_consumer::{
    PackageProcessStartabilityReceipt as PackageStartabilityReceipt,
    PackageProcessStartabilitySource as PackageStartabilitySource, SystemProcessStartProjection,
};
use std::process;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

const SYSTEM_UID: u32 = 1_000;
const SYSTEM_USER_ID: u32 = 0;

struct ActivityManagerWindowProcessOwner {
    record: ProcessRecordReportReference,
    processes: ProcessListBinding,
    // Populated only for the actual escaped listener use, never in the WPC member.
    dispatch_root: Option<ProcessListAuthority>,
    // Original AMS.mOomAdjuster member: inward binding in WPC, strong only for
    // an actually escaping listener message. It is never a second OOM instance.
    oom: Weak<OomAdjusterAuthority>,
    dispatch_oom_root: Option<Arc<OomAdjusterAuthority>>,
}
impl ActivityManagerWindowProcessOwner {
    fn processes(&self) -> Result<ProcessListAuthority, CallbackFailure> {
        self.dispatch_root.clone().or_else(|| self.processes.retain()).ok_or_else(||
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                "WPC listener lost its original AMS owner root")))
    }
    fn oom_root(&self) -> Result<Arc<OomAdjusterAuthority>, CallbackFailure> {
        self.dispatch_oom_root.clone().or_else(|| self.oom.upgrade()).ok_or_else(||
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                "WPC listener lost its original AMS OomAdjuster member root")))
    }
}
impl ActivityTaskWindowProcessOwner for ActivityManagerWindowProcessOwner {
    fn as_any(&self) -> &dyn std::any::Any { self }
    fn original_description_utf16(&self) -> Vec<u16> { self.record.original_description_utf16() }
    fn contains_package_for_removal(&self, package: &str) -> bool { self.record.has_package(package) }
    fn retain_for_dispatch(&self) -> Result<Arc<dyn ActivityTaskWindowProcessOwner>, CallbackFailure> {
        Ok(Arc::new(Self { record: self.record.clone(), processes: self.processes.clone(),
            dispatch_root: Some(self.processes()?), oom: self.oom.clone(),
            dispatch_oom_root: Some(self.oom_root()?) }))
    }
    fn get_cpu_time(&self) -> Result<i64, CallbackFailure> {
        self.processes()?.cpu_time_for_process(&self.record)
    }
    fn clear_profiler_if_needed(&self) -> Result<(), CallbackFailure> {
        self.processes()?.clear_profiler_for_window()
    }

    fn set_pending_ui_clean(&self, pending: bool) -> Result<(), CallbackFailure> {
        self.record.set_pending_ui_clean(pending)
    }

    fn set_pending_ui_clean_and_force_process_state_up_to(&self, state: i32)
        -> Result<(), CallbackFailure> {
        self.processes()?.set_pending_ui_clean_and_force_process_state_up_to(
            &self.record, state)
    }
    fn update_process_info(&self, update_service_connection_activities: bool,
        activity_change: bool, update_oom_adj: bool) -> Result<(), CallbackFailure> {
        let oom = self.oom_root()?;
        self.processes()?.update_process_info_for_window(&self.record,
            update_service_connection_activities, activity_change, update_oom_adj,
            oom.as_ref())
    }
    fn set_running_remote_animation(&self, running: bool) -> Result<(), CallbackFailure> {
        let oom = self.oom_root()?;
        self.processes()?.set_running_remote_animation_for_window(&self.record, running, &oom)
    }
    fn on_start_activity(&self, top_state: i32, set_profile_proc: bool,
        package_name: Option<&str>, version_code: i64) -> Result<(), CallbackFailure> {
        let oom = self.oom_root()?;
        self.processes()?.on_start_activity_for_window(&self.record, top_state,
            set_profile_proc, package_name, version_code, oom.as_ref())
    }
    fn update_service_connection_activities(&self) -> Result<(), CallbackFailure> {
        self.processes()?.update_service_connection_activities_for_window(&self.record)
    }
    fn app_died(&self, reason: &str) -> Result<(), CallbackFailure> {
        self.processes()?.app_died_for_window(&self.record, reason)
    }
    fn is_removed(&self) -> bool { self.record.is_removed() }
}

pub(crate) fn record_for_removed_task(owner: &dyn std::any::Any)
    -> Result<ProcessRecordReportReference, CallbackFailure> {
    owner.downcast_ref::<ActivityManagerWindowProcessOwner>().map(|owner| owner.record.clone())
        .ok_or_else(|| CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
            "Removed task selected a WindowProcessController without its original ProcessRecord")))
}

struct ActivityManagerWindowProcessController(
    Arc<ActivityTaskWindowProcessController>, Arc<ActivityTaskManagerAuthority>);
struct ActivityManagerWindowProcessBinding {
    controller: Weak<ActivityTaskWindowProcessController>,
    service: Weak<ActivityTaskManagerAuthority>,
}
impl ProcessWindowControllerBinding for ActivityManagerWindowProcessBinding {
    fn retain(&self) -> Option<Arc<dyn ProcessWindowController>> {
        let controller = self.controller.upgrade()?;
        let service = self.service.upgrade()?;
        Some(Arc::new(ActivityManagerWindowProcessController(controller, service)))
    }
}
impl ProcessWindowController for ActivityManagerWindowProcessController {
    fn on_handle_app_crash(&self)->Result<(),CallbackFailure>{self.1.on_handle_app_crash(&self.0)}
    fn finish_top_crashed_activities(&self,reason:&str)->Result<i32,CallbackFailure>{
        self.1.finish_top_crashed_activities(&self.0,reason)
    }
    fn clear_package_preferred_for_home_activities(&self)->Result<(),CallbackFailure>{
        self.0.clear_package_preferred_for_home_activities()
    }

    fn binding(&self) -> Arc<dyn ProcessWindowControllerBinding> {
        Arc::new(ActivityManagerWindowProcessBinding {
            controller: Arc::downgrade(&self.0), service: Arc::downgrade(&self.1) })
    }
    fn configuration(&self) -> native_framework::native_configuration::Configuration {
        self.0.configuration()
    }
    fn compatibility_info(&self, package: &str, uid: i32,
        info: native_framework::native_default_compatibility_info_client::ApplicationScreenInfo,
    ) -> Result<native_framework::native_default_compatibility_info_client::CompatibilityInfo, CallbackFailure> {
        self.0.compatibility_info_for_package(package, uid, info)
    }
    fn handle(&self) -> WindowProcessHandle {
        WindowProcessHandle::from_owner(Arc::clone(&self.0), Arc::clone(&self.1))
    }
    fn set_persistent(&self, persistent: bool) { self.0.set_persistent(persistent); }
    fn set_pid(&self, pid: i32) { self.0.set_pid(pid); }
    fn pid(&self) -> i32 { self.0.pid() }
    fn input_dispatching_timeout_millis(&self) -> Result<i64, CallbackFailure> {
        self.0.input_dispatching_timeout_millis()
    }
    fn set_crashing(&self, value: bool) { self.0.set_crashing(value); }
    fn set_not_responding(&self, value: bool) { self.0.set_not_responding(value); }
    fn app_early_not_responding(&self, annotation: &[u16]) -> Result<(), CallbackFailure> {
        self.0.app_early_not_responding(annotation)
    }
    fn app_not_responding(&self, report: &[u16]) -> Result<bool, CallbackFailure> {
        self.0.app_not_responding(report)
    }
    fn is_interesting_to_user_for_anr(&self) -> Result<bool, CallbackFailure> {
        self.0.is_interesting_to_user_for_anr()
    }
    fn stop_freezing_activities_for_error(&self) -> Result<(),CallbackFailure> {
        self.0.stop_freezing_activities_for_error()
    }
    fn display_contexts_with_error_dialogs(&self,
        contexts: &mut Vec<native_framework::native_context_impl::NativeApplicationContext>)
        -> Result<(), CallbackFailure> {
        self.0.display_contexts_with_error_dialogs(contexts)
    }
    fn set_debugging(&self, debugging: bool) { self.0.set_debugging(debugging); }
    fn set_using_wrapper(&self, using_wrapper: bool) { self.0.set_using_wrapper(using_wrapper); }
    fn is_persistent(&self) -> bool { self.0.is_persistent() }
    fn has_activities(&self) -> bool { self.0.has_activities() }
    fn has_visible_activities(&self) -> bool { self.0.has_visible_activities() }
    fn has_recent_tasks(&self) -> bool { self.0.has_recent_tasks() }
    fn is_home_process(&self) -> bool { self.1.is_home_process(&self.0) }
    fn is_previous_process(&self) -> Result<bool, CallbackFailure> {
        self.1.is_previous_process(&self.0).map_err(CallbackFailure::new)
    }
    fn is_heavy_weight_process(&self) -> bool { self.1.is_heavy_weight_process(&self.0) }
    fn compute_oom_adj_from_activities(&self, callback: &mut dyn ProcessComputeOomAdjCallback) -> i32 {
        struct Callback<'a>(&'a mut dyn ProcessComputeOomAdjCallback);
        impl crate::native_activity_task_manager::ActivityTaskComputeOomAdjCallback for Callback<'_> {
            fn on_visible_activity(&mut self) { self.0.on_visible_activity(); }
            fn on_paused_activity(&mut self) { self.0.on_paused_activity(); }
            fn on_stopping_activity(&mut self, finishing: bool) {
                self.0.on_stopping_activity(finishing);
            }
            fn on_other_activity(&mut self) { self.0.on_other_activity(); }
        }
        self.0.compute_oom_adj_from_activities(&mut Callback(callback))
    }
    fn has_activities_or_recent_tasks(&self) -> bool { self.0.has_activities_or_recent_tasks() }
    fn set_has_client_activities(&self, value: bool) { self.0.set_has_client_activities(value); }
    fn set_has_foreground_services(&self, value: bool) { self.0.set_has_foreground_services(value); }
    fn on_service_started(&self, permission: Option<&str>) -> Result<(), CallbackFailure> {
        self.0.on_service_started(permission)
    }
    fn add_or_update_background_start_privileges(&self, entity: SpIBinder,
        source: Arc<dyn std::any::Any + Send + Sync>, allows_background_activity: bool,
        allows_foreground_service: bool, originating_token: Option<SpIBinder>)
        -> Result<(), CallbackFailure> {
        self.0.add_or_update_background_start_privileges(entity, source,
            allows_background_activity, allows_foreground_service, originating_token)
    }
    fn remove_background_start_privileges(&self, entity: &SpIBinder) {
        self.0.remove_background_start_privileges(entity)
    }
    fn clear_bound_client_uids(&self) { self.0.clear_bound_client_uids(); }
    fn add_bound_client_uid(&self, uid: i32, package: &str, flags: u64) -> Result<(), CallbackFailure> {
        self.0.add_bound_client_uid(uid, package, flags)
    }
    fn set_has_overlay_ui(&self, value: bool) { self.0.set_has_overlay_ui(value); }
    fn set_has_top_ui(&self, value: bool) { self.0.set_has_top_ui(value); }
    fn set_reported_proc_state(&self, state: i32) -> Result<(), CallbackFailure> {
        self.0.set_reported_proc_state(state)
    }
    fn set_current_proc_state(&self, state: i32) { self.0.set_current_proc_state(state); }
    fn set_current_adj(&self, adjustment: i32) { self.0.set_current_adj(adjustment); }
    fn set_perceptible(&self, perceptible: bool) { self.0.set_perceptible(perceptible); }
    fn set_current_scheduling_group(&self, group: i32) {
        self.0.set_current_scheduling_group(group);
    }
    fn on_top_proc_changed(&self) -> Result<(), CallbackFailure> { self.0.on_top_proc_changed() }
    fn set_pending_ui_clean(&self, pending: bool) { self.0.set_pending_ui_clean(pending); }
    fn set_thread(&self, thread: Option<SpIBinder>) -> Result<(), CallbackFailure> {
        self.0.set_thread(thread)
    }
}

struct ActivityManagerWindowProcessFactory {
    atms: Arc<ActivityTaskManagerAuthority>,
    oom: Weak<OomAdjusterAuthority>,
}

/// The one original nullable AMS mAtmInternal assignment, shared with its LocalService.
/// The owner-specific inward binding is never used as a substitute top-process authority.
#[derive(Clone)]
pub(crate) struct ActivityManagerTaskManagerBinding(
    Arc<Mutex<Option<Weak<ActivityTaskManagerAuthority>>>>);

impl ActivityManagerTaskManagerBinding {
    pub(crate) fn on_screen_awake_changed(&self, awake: bool) -> Result<(), CallbackFailure> {
        self.required_service()?.on_screen_awake_changed(awake)
    }

    pub(crate) fn anr_controller(&self, info: Option<&native_framework::native_application_info_client::ApplicationInfoReference>)
        -> Result<Option<Arc<dyn native_framework::native_activity_manager_internal_client::AnrController>>, CallbackFailure> {
        self.required_service()?.anr_controller(info)
    }

    pub(crate) fn resume_top_activities_after_crash(&self)->Result<(),CallbackFailure>{
        self.required_service()?.resume_top_activities(false)
    }

    fn required_service(&self) -> Result<Arc<ActivityTaskManagerAuthority>, CallbackFailure> {
        let binding = lock_unpoisoned(&self.0).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        binding.upgrade().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Other, "AMS mAtmInternal lost its original publication root")))
    }
    pub(crate) fn top_process_state(&self) -> Result<i32, CallbackFailure> {
        self.required_service()?.top_process_state().map_err(CallbackFailure::new)
    }
    pub(crate) fn is_shutting_down(&self) -> Result<bool, CallbackFailure> {
        self.required_service()?.is_shutting_down_for_resume()
    }
    pub(crate) fn can_show_error_dialogs(&self) -> Result<bool,CallbackFailure> {
        self.required_service()?.can_show_error_dialogs()
    }
    pub(crate) fn enable_screen_after_boot(&self, booted: bool) -> Result<(),CallbackFailure> {
        self.required_service()?.enable_screen_after_boot(booted)
    }
    pub(crate) fn use_top_sched_group_for_top_process(&self) -> Result<bool, CallbackFailure> {
        self.required_service()?.use_top_sched_group_for_top_process()
            .map_err(CallbackFailure::new)
    }
    pub(crate) fn on_uid_process_state_changed(&self, uid: i32, state: i32)
        -> Result<(), CallbackFailure> {
        self.required_service()?.on_uid_proc_state_changed(uid, state);
        Ok(())
    }
    pub(crate) fn top_app(&self) -> Result<Option<ProcessTopAppReference>, CallbackFailure> {
        let binding = lock_unpoisoned(&self.0).clone();
        let Some(binding) = binding else { return Ok(None); }; // Original mAtmInternal null.
        let service = binding.upgrade().ok_or_else(|| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other,
                "AMS mAtmInternal lost its original publication root")))?;
        let Some(window) = service.top_app().map_err(CallbackFailure::new)? else {
            return Ok(None);
        };
        let owner = window.owner().as_any().downcast_ref::<ActivityManagerWindowProcessOwner>()
            .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        let record = owner.record.clone();
        let window: Arc<dyn ProcessWindowController> =
            Arc::new(ActivityManagerWindowProcessController(window, service));
        Ok(Some(ProcessTopAppReference::new(record, window)))
    }
}

struct FrameworkUidPermissionQuery;
impl ProcessUidPermissionQuery for FrameworkUidPermissionQuery {
    fn check_uid_permission(&self, permission: &str, uid: i32)
        -> Result<bool, CallbackFailure> {
        native_framework::native_package_uid_permission_client::check_uid_permission(permission, uid)
            .map_err(CallbackFailure::new)
    }
}
impl ProcessWindowControllerFactory for ActivityManagerWindowProcessFactory {
    fn construct(&self, spec: &ProcessRecordCreationInfo,
        owner: ProcessRecordReportReference, processes: ProcessListAuthority)
        -> Result<Arc<dyn ProcessWindowController>, CallbackFailure> {
        let uid = i32::try_from(spec.key.uid).map_err(CallbackFailure::new)?;
        let user_id = i32::try_from(spec.user_id).map_err(CallbackFailure::new)?;
        let application_uid = i32::try_from(spec.package_uid).map_err(CallbackFailure::new)?;
        let info = ActivityTaskWindowProcessInfo {
            package_name: spec.package_name.clone(), process_name: spec.key.process_name.clone(),
            uid, user_id, application_uid,
            application_flags: spec.application_info_flags.public,
            application_private_flags: spec.application_info_flags.private,
            application_target_sdk: spec.target_sdk_version,
        };
        let owner: Arc<dyn ActivityTaskWindowProcessOwner> =
            Arc::new(ActivityManagerWindowProcessOwner {
                record: owner,
                processes: processes.binding(), dispatch_root: None,
                oom: self.oom.clone(), dispatch_oom_root: None,
            });
        let controller = ActivityTaskWindowProcessController::construct(&self.atms, info, owner)
            .map_err(|error| error.into_callback_failure())?;
        Ok(Arc::new(ActivityManagerWindowProcessController(controller, Arc::clone(&self.atms))))
    }
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}


/// Service-layer view of D02's one original `checkPackageStartable` source.
///
/// `native_activity_manager_runtime` intentionally cannot depend on Package's service crate:
/// Package already consumes ProcessList's runtime traits.  This adapter is the one narrow
/// dependency inversion at the real AMS composition point.  It retains neither a Package
/// snapshot nor a process lookup; every returned capability embeds D02's own receipt and source.
struct ProcessListPackageStartabilityAdapter {
    source: Arc<dyn PackageStartabilitySource>,
}

/// Opaque ProcessList carrier around D02's actual generation-bound receipt.
///
/// This has no copied Package fields.  ProcessList can ask only for the receipt generation and
/// the final revalidation which delegates directly to the same attached Package source.
struct ProcessListPackageStartabilityReceiptAdapter {
    source: Arc<dyn PackageStartabilitySource>,
    receipt: PackageStartabilityReceipt,
}

impl ProcessListPackageStartabilityReceipt for ProcessListPackageStartabilityReceiptAdapter {
    fn package_generation(&self) -> u64 {
        self.receipt.package_generation()
    }

    fn revalidate(&self) -> Result<(), CallbackFailure> {
        self.source
            .revalidate_process_package_startable(&self.receipt)
    }
}

impl ProcessListPackageStartabilitySource for ProcessListPackageStartabilityAdapter {
    fn check_process_package_startable(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<Arc<dyn ProcessListPackageStartabilityReceipt>, CallbackFailure> {
        let receipt = self.source.check_process_package_startable(
            package_name,
            user_id,
        )?;
        Ok(Arc::new(ProcessListPackageStartabilityReceiptAdapter {
            source: Arc::clone(&self.source),
            receipt,
        }))
    }
}

/// Live AMS configuration required to construct its one AppExitInfoTracker authority.
pub struct ActivityManagerAppExitInfoConfig {
    /// Owner-selected persistent AppExitInfo history files used on the Android I/O Handler.
    pub files: AppExitInfoFiles,
    /// Final framework-resource history capacity shared by load, pruning, and new records.
    pub history_capacity: usize,
}

/// The early ProcessList/OomAdjuster portion of ActivityManagerService.
pub struct ActivityManagerProcessOwner {
    constants: Arc<ActivityManagerConstantsAuthority>,
    processes: ProcessListAuthority,
    app_exit_info: AppExitInfoAuthority,
    kernel: Arc<ProcessKernelAuthority>,
    oom_adjuster: Arc<OomAdjusterAuthority>,
    users: Arc<UserControllerAuthority>,
    core_identity: Arc<()>,
    early_services_claimed: AtomicBool,
    construction_completed: AtomicBool,
    system_process_installed: AtomicBool,
    task_manager: ActivityManagerTaskManagerBinding,
}

impl ActivityManagerProcessOwner {
    /// AMS constructor2537, after restrictions and before IntentFirewall/ATMS.initialize.
    pub fn initialize_render_scheduling(&self) -> Result<(), String> {
        let enabled = native_framework::native_system_properties::get_int("sys.use_fifo_ui", 0)
            .map_err(|error| error.to_string())? != 0;
        self.processes.shared_state().set_constructor_fifo_ui_scheduling(enabled);
        Ok(())
    }
    /// Retains the already-constructed BatteryStats and AppOps instances used by AMS's original
    /// synchronous noteUidProcessState call. Installation precedes the first ProcessRecord.
    pub fn attach_uid_process_effects(&self, battery: Arc<dyn ProcessUidBatteryEffects>,
        app_ops: Arc<dyn ProcessUidAppOpsEffects>) -> Result<(), String> {
        self.processes.attach_uid_process_effects(battery, app_ops)
    }
    /// Original AMS constructor's one LocalServices lookup after ATMS.initialize. A missing
    /// mAtmInternal remains nullable until its first original ProcessMap callback, rather than
    /// becoming a new constructor-readiness failure. The factory retains this same ATMS Arc.
    pub fn attach_activity_task_manager_processes(
        &self, atms: Arc<ActivityTaskManagerAuthority>,
    ) -> Result<(), String> {
        let internal = ActivityTaskManagerInternal::get();
        *lock_unpoisoned(&self.task_manager.0) = internal.as_ref().map(|_| Arc::downgrade(&atms));
        let factory: Arc<dyn ProcessWindowControllerFactory> =
            Arc::new(ActivityManagerWindowProcessFactory {
                atms,
                oom: Arc::downgrade(&self.oom_adjuster),
            });
        self.processes.attach_activity_task_processes(
            internal, factory, Arc::new(FrameworkUidPermissionQuery))
    }

    pub(crate) fn task_manager_binding(&self) -> ActivityManagerTaskManagerBinding {
        self.task_manager.clone()
    }

    /// Constructs ProcessList on AMS's exact owner queues and attaches the already-published
    /// PlatformCompat projection. No Binder service is published by this operation.
    pub fn start(
        runtime: &ActivityManagerRuntime,
        compat: Arc<dyn ProcessCompatSource>,
        (android_io_handler, app_exit_info_config): (&Handler, ActivityManagerAppExitInfoConfig),
        read_constants_prefix: impl FnOnce() -> Result<super::attach_policy::AutomaticHeapDumpFields,CallbackFailure>,
        read_binder_heavy_hitter_defaults: impl FnOnce()
            -> Result<BinderHeavyHitterResourceDefaults, String>,
        read_keep_warming_services: impl FnOnce() -> Result<Vec<Option<String>>, String>,
        read_customized_max_cached: impl FnOnce() -> Result<i32, String>,
    ) -> Result<Self, ProcessOwnerStartFailure> {
        if app_exit_info_config.history_capacity == 0 {
            return Err("AMS AppExitInfo history capacity must be nonzero".to_owned().into());
        }
        runtime.app_profiler().attach_cached_watermark_main_handler(&runtime.main_handler())?;
        let native_spawner = Arc::new(NativeAppProcessSpawner::platform_default()?);
        let spawner: Arc<dyn ProcessSpawner> = native_spawner.clone();
        let automatic_heap_dump=read_constants_prefix()?;
        // Constants reads the six Binder watcher resource defaults and posts its first
        // configuration Runnable before it reads customizedMaxCachedProcesses. The Runnable
        // keeps the same live Constants state for later DeviceConfig changes, enters the
        // original mProcLock and calls the shared Binder owner after releasing that lock.
        let binder_heavy_hitter = BinderHeavyHitterState::new(
            read_binder_heavy_hitter_defaults()?, runtime.main_handler(), runtime.process_lock());
        binder_heavy_hitter.schedule_update();
        // Arrays.stream(...).map(ComponentName::unflattenFromString).collect(toSet), then
        // ArraySet.addAll. A null resource element throws during unflatten; a malformed
        // non-null flattened name instead contributes ArraySet's one nullable member.
        let mut keep_warming_services = Vec::new();
        for flattened in read_keep_warming_services()? {
            let flattened = flattened.ok_or_else(||
                "config_keep_warming_services contains a null element".to_owned())?;
            let component = ComponentName::unflatten(&flattened);
            if !keep_warming_services.contains(&component) {
                keep_warming_services.push(component);
            }
        }
        // AMS2461 constructs Constants before ProcessList/OomAdjuster. Later component
        // consumers retain this same owner; OOM never needs a private pre-PMS default.
        let constants = Arc::new(ActivityManagerConstantsAuthority::new(
            read_customized_max_cached()?, binder_heavy_hitter, keep_warming_services,
            &runtime.main_handler(),automatic_heap_dump));
        let processes = ProcessListAuthority::new(
            &runtime.proc_start_handler(),
            &runtime.main_handler(),
            spawner,
            runtime.process_lock(),
        );
        processes.attach_process_kill_timeout_source(constants.clone())?;
        processes.shared_state().attach_ui_handler(&runtime.ui_handler());
        processes.attach_process_change_ui_handler(&runtime.ui_handler())?;
        processes.initialize_oom_levels()?;
        processes.attach_uid_state(runtime.uid_state_authority())?;
        processes.attach_compat_source(compat)?;
        let permission_projection: Arc<dyn ProcessPermissionProjection> =
            runtime.permission_authority();
        processes.attach_permission_projection(permission_projection)?;

        let app_exit_info = AppExitInfoAuthority::new(
            &runtime.kill_handler(),
            android_io_handler,
            app_exit_info_config.files,
            app_exit_info_config.history_capacity,
        )?;
        processes.attach_app_exit_info_authority(app_exit_info.clone())?;
        native_spawner.attach_exit_source(&runtime.main_queue(), processes.zygote_exit_sink())?;

        let system_server_pid = i32::try_from(process::id())
            .map_err(|_| "system_server PID exceeds Android's signed PID range".to_owned())?;
        let kernel = Arc::new(ProcessKernelAuthority::new(
            &runtime.kill_handler(),
            runtime.kill_queue(),
            &runtime.oom_adjuster_handler(),
            system_server_pid,
        ));
        processes.attach_oom_kernel(kernel.as_ref());
        let process_kernel: Arc<dyn ProcessKernelSource> = kernel.clone();
        processes.attach_kernel_source(process_kernel)?;

        let application_threads: Arc<dyn OomAdjusterApplicationThreadSource> =
            Arc::new(BinderApplicationThreadTransport::default());
        let oom_kernel = kernel.clone();
        let oom_adjuster = Arc::new(OomAdjusterAuthority::new(
            processes.clone(),
            runtime.app_profiler(),
            runtime.oom_adj_profiler(),
            runtime.uid_state_authority(),
            oom_kernel,
            application_threads,
            constants.clone(),
            &runtime.main_handler(),
        ));
        let users = Arc::new(UserControllerAuthority::new_before_user_owner(
            runtime.permission_authority(),
            &runtime.main_handler(),
        )?);
        let process_limits: Arc<dyn OomAdjusterProcessLimitSource> = users.clone();
        oom_adjuster.attach_process_limit_source(process_limits)?;

        Ok(Self {
            constants,
            processes,
            app_exit_info,
            kernel,
            oom_adjuster,
            users,
            core_identity: Arc::new(()),
            early_services_claimed: AtomicBool::new(false),
            construction_completed: AtomicBool::new(false),
            system_process_installed: AtomicBool::new(false),
            task_manager: ActivityManagerTaskManagerBinding(Arc::new(Mutex::new(None))),
        })
    }

    /// Completes API-34 AMS construction before its Binder is eligible for publication.
    ///
    /// ActivityManagerService performs one initial OOM pass at the end of its constructor and
    /// only then moves the already-realized process-shared `android.bg` thread to the system
    /// cpuset. `setSystemProcess` is a later phase with its own post-record OOM pass.
    pub(crate) fn complete_construction(
        &self,
        runtime: &ActivityManagerRuntime,
    ) -> Result<(), CallbackFailure> {
        self.construction_completed
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| native_process_owner_failure(
                "ActivityManager construction was already completed"))?;
        self.oom_adjuster.update_all_with_reason(Some(14 /* OOM_ADJ_REASON_SYSTEM_INIT */))?;
        if let Err(error) = runtime.place_background_thread_in_system_cpuset() {
            // ActivityManagerService catches this platform operation and continues boot.
            log::warn!("Setting android.bg system cpuset failed: {error}");
        }
        Ok(())
    }

    pub(crate) fn claim_early_services(&self) -> Result<Arc<()>, String> {
        self.early_services_claimed
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| {
                "ActivityManager early ActiveServices owner is already constructed".to_owned()
            })?;
        Ok(Arc::clone(&self.core_identity))
    }

    pub(crate) fn owns_core(&self, identity: &Arc<()>) -> bool {
        Arc::ptr_eq(&self.core_identity, identity)
    }

    /// Returns AMS's one pre-PMS UserController, created with ProcessList and OomAdjuster.
    pub fn user_controller_before_user_owner(&self) -> Arc<UserControllerAuthority> {
        Arc::clone(&self.users)
    }

    /// Attaches PackageManager's isolated-UID owner mapping before isolated components may start.
    pub fn attach_isolated_uid_source(
        &self,
        source: Arc<dyn ProcessIsolatedUidSource>,
    ) -> Result<(), String> {
        self.processes.attach_isolated_uid_source(source)
    }

    /// Attaches PackageManager's visibility/freezer snapshot before installing system_server.
    pub fn attach_package_source(
        &self,
        source: Arc<dyn ProcessPackageVisibilitySource>,
    ) -> Result<(), String> {
        self.processes.attach_package_source(source)
    }

    /// Attaches D02's exact `checkPackageStartable` source before application start sequences.
    ///
    /// The adapter transfers only D02's opaque generation-bound receipt into ProcessList. D05's
    /// current user-key fact remains independently queried from the existing Storage source at
    /// the two AOSP startability boundaries; this method creates no Package/Storage cache.
    pub fn attach_package_startability_source(
        &self,
        source: Arc<dyn PackageStartabilitySource>,
    ) -> Result<(), String> {
        let adapter: Arc<dyn ProcessListPackageStartabilitySource> =
            Arc::new(ProcessListPackageStartabilityAdapter { source });
        self.processes.attach_package_startability_source(adapter)
    }

    /// Attaches D05's lock-free mount/access projection before the first application start.
    pub fn attach_storage_source(
        &self,
        source: Arc<dyn ProcessStorageSource>,
    ) -> Result<(), String> {
        self.processes.attach_storage_source(source)
    }

    /// Attaches the one post-Package AMS lifecycle callback used only when final OS spawning
    /// fails.  The ComponentOwner retains the callback; ProcessList keeps only a weak edge so
    /// normal system-server teardown cannot retain an authority cycle.
    pub(crate) fn attach_start_failure_cleanup(
        &self,
        cleanup: &Arc<dyn ProcessStartFailureCleanup>,
    ) -> Result<(), String> {
        self.processes.attach_start_failure_cleanup(cleanup)
    }

    /// Installs the already-running system process after Package/User restoration and performs
    /// `setSystemProcess`'s OOM update. The constructor's earlier OOM/cpuset step must be complete.
    pub(crate) fn install_system_process(
        &self,
        projection: SystemProcessStartProjection,
        application_thread: SpIBinder,
    ) -> Result<(), CallbackFailure> {
        if !self.construction_completed.load(Ordering::Acquire) {
            return Err(native_process_owner_failure(
                "ActivityManager system process cannot be installed before construction completes"
            ));
        }
        let SystemProcessStartProjection {
            package_generation,
            process: spec,
            allows_native_heap_pointer_tagging,
            target_instruction_set,
        } = projection;
        if spec.key.process_name != "system"
            || spec.key.uid != SYSTEM_UID
            || spec.start_uid != SYSTEM_UID
            || spec.package_uid != SYSTEM_UID
            || spec.package_name != "android"
            || spec.memory_safety_uid != SYSTEM_UID
            || spec.memory_safety_package_name != "android"
            || spec.user_id != SYSTEM_USER_ID
            || !spec.persistent
            || spec.isolated
            || spec.sdk_sandbox
            || !spec.system_app
            || spec.runtime_path != "/system/lib64/libnative_system_server_image.so"
            || spec.mount_external != 0
            || !spec.disabled_compat_changes.is_empty()
            || package_generation == 0
            || spec.allows_native_heap_pointer_tagging != allows_native_heap_pointer_tagging
            || spec.target_instruction_set != target_instruction_set
        {
            return Err(native_process_owner_failure(
                "Package returned an invalid generation-bound Android system-process projection"
            ));
        }
        if !application_thread.is_binder_alive() {
            return Err(native_process_owner_failure("system ApplicationThread Binder is not alive"));
        }
        if application_thread.is_remote() {
            return Err(native_process_owner_failure(
                "system ApplicationThread Binder does not belong to this system_server process"
            ));
        }
        self.system_process_installed
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| native_process_owner_failure(
                "ActivityManager system process was already installed"))?;
        let pid = i32::try_from(process::id())
            .map_err(|_| native_process_owner_failure(
                "system_server PID exceeds Android's signed PID range"))?;
        self.oom_adjuster
            .install_system_process(
                spec,
                package_generation,
                HostingRecord::new(HostingType::System, Some("android".to_owned())),
                pid,
                application_thread,
            )?;
        Ok(())
    }

    /// Process-local implementation consumed by PermissionManager after a grant/GID mutation.
    /// The Permission adapter owns Binder identity clearing; AMS owns process selection, death
    /// cleanup, persistent restart and the resulting OOM adjustment hooks.
    pub fn kill_uid_for_permission_change(
        &self,
        app_id: u32,
        user_id: i32,
        reason: &str,
    ) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.processes
            .kill_uid_for_permission_change(app_id, user_id, reason)
            .map(|_| ())
    }

    /// API-34 ProcessList.onSystemReady: restore exit history on process-shared android.io.
    pub fn on_system_ready(&self) -> Result<(), String> {
        self.app_exit_info
            .on_system_ready()
            .map_err(|error| error.to_string())
    }

    /// Returns ProcessList's shared AMS process authority for component owners.
    pub fn processes(&self) -> ProcessListAuthority {
        self.processes.clone()
    }

    /// The early AMS Constants reference, shared with PendingIntent and later consumers.
    pub fn constants(&self) -> Arc<ActivityManagerConstantsAuthority> {
        Arc::clone(&self.constants)
    }

    /// Returns ProcessList's one AppExitInfoTracker authority for AMS lifecycle ordering.
    pub(crate) fn app_exit_info(&self) -> AppExitInfoAuthority {
        self.app_exit_info.clone()
    }

    /// Returns ProcessList's one lmkd/process-group authority.
    pub fn kernel(&self) -> Arc<ProcessKernelAuthority> {
        Arc::clone(&self.kernel)
    }

    /// Returns the OomAdjuster authority attached to ProcessList lifecycle changes.
    pub fn oom_adjuster(&self) -> Arc<OomAdjusterAuthority> {
        Arc::clone(&self.oom_adjuster)
    }
}

fn native_process_owner_failure(message: &str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message.to_owned()))
}

/// Borrowed WPC.mOwner is interpreted only by its actual allocating AMS owner.
/// TypeId selects the declared facet; it does not issue an identity or a new Record.
pub(crate) fn input_anr_process_from_owner(owner: &dyn std::any::Any)
    -> Result<crate::native_activity_manager_runtime::process::ProcessAnrReference, CallbackFailure> {
    let owner=owner.downcast_ref::<ActivityManagerWindowProcessOwner>()
        .ok_or_else(||native_throwable_sdk::class_cast_message(None))?;
    owner.record.anr_reference()
}
/// Parent WPC is the same field passed by ActivityRecord at the original call point.
pub(crate) fn input_anr_parent_from_window(window: Arc<dyn std::any::Any+Send+Sync>)
    -> Result<crate::native_activity_manager_runtime::process::ProcessAnrReference, CallbackFailure> {
    let window=window.downcast::<ActivityTaskWindowProcessController>()
        .map_err(|_window|native_throwable_sdk::class_cast_message(None))?;
    input_anr_process_from_owner(window.owner().as_any())
}
