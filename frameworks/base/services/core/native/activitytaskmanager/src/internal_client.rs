// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Narrow process-local client for ActivityTaskManagerInternal's sleep-token constructor.
//! The ATMS owner publishes the table through the one LocalServices registry.

#[cfg(not(native_services_image))]
extern crate self as native_activity_task_manager_internal_client;

use native_framework::native_local_services::LocalService;
use native_framework::native_handler_runtime::CallbackFailure;
pub use native_framework::native_local_services::DuplicateService;
use std::{any::Any, ffi::c_void, ptr::NonNull, sync::Arc};

const NAME: &str = "com.android.server.wm.ActivityTaskManagerInternal";

/// The one LocalServices key used by ATMS's owner-side Rust view as well as this existing
/// client table. Publishing or looking up this name never creates a second service instance.
pub const LOCAL_SERVICE_NAME: &str = NAME;

/// The original LocalService operations needed by PhoneWindowManager.init today.
pub struct ActivityTaskManagerInternalTable {
    /// Creates a distinct acquirer retaining the original ATMS and its tag.
    pub create_sleep_token_acquirer:
        unsafe fn(*mut c_void, *const u8, usize) -> *mut c_void,
    /// Releases only the client's acquirer reference; it does not remove Root sleep tokens.
    pub release_sleep_token_acquirer: unsafe fn(*mut c_void),
    /// Enters ATMS's original global monitor and acquires on the real Root, or returns the
    /// original owner failure as an opaque Runtime handle. Null means success.
    pub acquire_sleep_token: unsafe fn(*mut c_void, i32, bool) -> *mut c_void,
    /// Releases the exact token previously returned by Root; null means success.
    pub release_sleep_token: unsafe fn(*mut c_void, i32) -> *mut c_void,
    /// Original mInternal.onProcessAdded, synchronously called from ProcessList.MyProcessMap.put.
    pub on_process_added: unsafe fn(*mut c_void, *const WindowProcessHandle) -> *mut c_void,
    /// Original mInternal.onProcessRemoved, including remove of an absent old entry.
    pub on_process_removed: unsafe fn(*mut c_void, *const u8, usize, i32) -> *mut c_void,
    /// AMS.addPidLocked's callback after its PID and process-info projections.
    pub on_process_mapped: unsafe fn(*mut c_void, i32, *const WindowProcessHandle) -> *mut c_void,
    /// AMS.removePidLocked's callback only after the expected PID record was removed.
    pub on_process_unmapped: unsafe fn(*mut c_void, i32) -> *mut c_void,
    /// ActiveUids.put's synchronous callback while AMS owns mProcLock.
    pub on_uid_active: unsafe fn(*mut c_void, i32, i32),
    /// ActiveUids.remove's synchronous callback while AMS owns mProcLock.
    pub on_uid_inactive: unsafe fn(*mut c_void, i32),
    /// Original lock-free volatile field query, without entering mGlobalLock.
    pub is_sleeping: unsafe fn(*mut c_void) -> bool,
    /// USER_UNLOCK_MSG's synchronous LocalService.loadRecentTasksForUser, on FgThread.
    pub load_recent_tasks_for_user: unsafe fn(*mut c_void, i32) -> *mut c_void,
    /// Original LocalService.startHomeOnAllDisplays under ATMS mGlobalLock.
    pub start_home_on_all_displays: unsafe fn(*mut c_void, i32,
        *const u8, usize, *mut bool) -> *mut c_void,
    /// AMS bindApplication's same ProcessRecord WPC handoff after the client accepted bind.
    /// Output is the original boolean: at least one matching ActivityRecord was started.
    pub attach_application: unsafe fn(*mut c_void,
        *const WindowProcessHandle, *mut bool) -> *mut c_void,
    /// AMS QUERY_PACKAGE_RESTART's synchronous LocalService.onForceStopPackage;
    /// null package retains the original all-packages-for-user predicate.
    pub on_force_stop_package: unsafe fn(*mut c_void, *const u8, usize,
        bool, bool, i32, *mut bool) -> *mut c_void,
    /// AMS.systemReady's original LocalService condition checks under ATMS mGlobalLock.
    pub show_system_ready_error_dialogs_if_needed:
        unsafe fn(*mut c_void) -> *mut c_void,
    /// AMS.ensureBootCompleted's original LocalService edge; a source failure retains its lease.
    pub enable_screen_after_boot: unsafe fn(*mut c_void, bool) -> *mut c_void,
    /// NotificationManagerService's same-process mAtm LocalService query. The returned ID is
    /// Root's first qualifying live Task or INVALID_TASK_ID, never a Binder-proxy fallback.
    pub get_task_to_show_permission_dialog_on: unsafe fn(*mut c_void,
        *const u8, usize, i32, *mut i32) -> *mut c_void,
    /// Original same-platform getServiceConnectionsHolder, without a C operation or
    /// global-lock/root-membership precondition. The returned lease roots its same Record.
    pub get_service_connections_holder: unsafe fn(*mut c_void, &binder::SpIBinder)
        -> Result<Option<Arc<dyn native_framework::native_activity_manager_internal_client::ActivityServiceConnectionsHolder>>,
            CallbackFailure>,
    /// Original clearHeavyWeightProcessIfEquals on the same WPC under ATMS's
    /// global monitor. Same-platform Rust only, with no new C operation.
    pub clear_heavy_weight_process_if_equals: unsafe fn(*mut c_void, &WindowProcessHandle)
        -> Result<(), CallbackFailure>,
    /// Original normal cleanup tail clears Home/previous identity on the same ATMS.
    pub on_clean_up_application_record: unsafe fn(*mut c_void, &WindowProcessHandle)
        -> Result<(), CallbackFailure>,
    /// Original same-process app-death handoff, retaining the WPC and synchronous AMS callback.
    pub handle_app_died: unsafe fn(*mut c_void, &WindowProcessHandle, bool,
        &mut dyn FnMut() -> Result<(), CallbackFailure>) -> Result<(), CallbackFailure>,
    /// Original force-stop normal tail, on this same ATMS under its global monitor.
    pub resume_top_activities: unsafe fn(*mut c_void, bool) -> Result<(), CallbackFailure>,
    /// Original ProfileData.setProfileApp mirrors the same nullable String under WM's lock.
    pub set_profile_app: unsafe fn(*mut c_void, Option<&str>) -> Result<(), CallbackFailure>,
    /// Original ProfileData.setProfileProc mirrors that same nullable WPC, not a PID lookup.
    pub set_profile_proc: unsafe fn(*mut c_void, Option<&WindowProcessHandle>)
        -> Result<(), CallbackFailure>,
    /// Original ProfileData.setProfilerInfo retains the same nullable object.
    pub set_profiler_info: unsafe fn(*mut c_void, Option<&Arc<
        native_framework::native_application_thread_client::launch_activity_transport::NativeProfilerInfo>>)
        -> Result<(), CallbackFailure>,
}

/// One strongly retained, type-erased ATMS WPC Arc. AMS keeps the exact handle in ProcessRecord;
/// the ATMS LocalService downcasts it to its concrete owner type at each original map callback.
/// Wrong types fail explicitly and never register a substitute controller.
#[derive(Clone)]
pub struct WindowProcessHandle {
    owner: Arc<dyn Any + Send + Sync>,
    // The original escaped ProcessRecord/WPC use must retain its same ATMS. This is only
    // a lifetime root; downcast below continues to observe the original WPC allocation.
    _service_root: Arc<dyn Any + Send + Sync>,
}

impl WindowProcessHandle {
    /// Transfers the same Arc allocation from ATMS's WPC constructor into AMS's record.
    pub fn from_owner<T: Any + Send + Sync, S: Any + Send + Sync>(
        controller: Arc<T>, service: Arc<S>) -> Self {
        Self { owner: controller, _service_root: service }
    }

    /// Retains the same concrete Arc when called inside ATMS's own LocalService.
    pub fn downcast<T: Any + Send + Sync>(&self) -> Option<Arc<T>> {
        Arc::clone(&self.owner).downcast::<T>().ok()
    }
}

/// A live lease of the single ATMS LocalService, not a second task authority.
#[derive(Clone)]
pub struct ActivityTaskManagerInternal(Arc<LocalService>);

impl ActivityTaskManagerInternal {
    /// Synchronously mirrors the nullable profile application in the same ATMS.
    pub fn set_profile_app(&self, app: Option<&str>) -> Result<(), CallbackFailure> {
        unsafe { (self.0.table::<ActivityTaskManagerInternalTable>().set_profile_app)(
            self.0.context(), app) }
    }
    /// Mirrors the original nullable ProcessRecord's actual WPC allocation.
    pub fn set_profile_proc(&self, process: Option<&WindowProcessHandle>)
        -> Result<(), CallbackFailure> {
        unsafe { (self.0.table::<ActivityTaskManagerInternalTable>().set_profile_proc)(
            self.0.context(), process) }
    }
    /// Mirrors the same nullable ProfilerInfo, without duplication/descriptor replacement.
    pub fn set_profiler_info(&self, info: Option<&Arc<
        native_framework::native_application_thread_client::launch_activity_transport::NativeProfilerInfo>>)
        -> Result<(), CallbackFailure> {
        unsafe { (self.0.table::<ActivityTaskManagerInternalTable>().set_profiler_info)(
            self.0.context(), info) }
    }
    /// Resumes the original Root before the optional same-Supervisor idle message.
    pub fn resume_top_activities(&self, schedule_idle: bool) -> Result<(), CallbackFailure> {
        unsafe { (self.0.table::<ActivityTaskManagerInternalTable>().resume_top_activities)(
            self.0.context(), schedule_idle) }
    }
    /// AMS calls this only after killServices and original name/on-hold cleanup return.
    pub fn on_clean_up_application_record(&self, process: &WindowProcessHandle)
        -> Result<(), CallbackFailure> {
        unsafe { (self.0.table::<ActivityTaskManagerInternalTable>().on_clean_up_application_record)(
            self.0.context(), process) }
    }
    /// Runs original synchronous app-death cleanup on the same retained WPC after AMS/profiler.
    /// Preserves restarting and the borrowed Instrumentation callback, without queued ownership.
    pub fn handle_app_died(&self, process: &WindowProcessHandle, restarting: bool,
        finish_instrumentation: &mut dyn FnMut() -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure> {
        unsafe { (self.0.table::<ActivityTaskManagerInternalTable>().handle_app_died)(
            self.0.context(), process, restarting, finish_instrumentation) }
    }
    /// Original ProcessList.removeProcessLocked's WPC callback after name removal.
    pub fn clear_heavy_weight_process_if_equals(&self, process: &WindowProcessHandle)
        -> Result<(), CallbackFailure> {
        unsafe { (self.0.table::<ActivityTaskManagerInternalTable>().clear_heavy_weight_process_if_equals)(
            self.0.context(), process) }
    }
    /// ActiveServices asks the original token's weak Record and its inHistory field.
    pub fn get_service_connections_holder(&self, token: &binder::SpIBinder)
        -> Result<Option<Arc<dyn native_framework::native_activity_manager_internal_client::ActivityServiceConnectionsHolder>>,
            CallbackFailure> {
        unsafe { (self.0.table::<ActivityTaskManagerInternalTable>().get_service_connections_holder)(
            self.0.context(), token) }
    }
    /// Queries the original ATMS LocalService under mGlobalLock at NMS's channel-creation slot.
    /// The supplied UID is PackageManager.getPackageUid, distinct from the caller UID later
    /// passed to createNotificationChannelsImpl by the NMS owner.
    pub fn get_task_to_show_permission_dialog_on(&self, package: &str, uid: i32)
        -> Result<i32, CallbackFailure> {
        let table = unsafe { self.0.table::<ActivityTaskManagerInternalTable>() };
        let mut task_id = -1;
        let failure = unsafe { (table.get_task_to_show_permission_dialog_on)(
            self.0.context(), package.as_ptr(), package.len(), uid, &mut task_id) };
        if failure.is_null() { Ok(task_id) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }

    /// Enables the screen via the original ATMS→WMS call order, not a Home/idle completion.
    pub fn enable_screen_after_boot(&self, booted: bool) -> Result<(), CallbackFailure> {
        let table = unsafe { self.0.table::<ActivityTaskManagerInternalTable>() };
        let failure = unsafe { (table.enable_screen_after_boot)(self.0.context(), booted) };
        if failure.is_null() { Ok(()) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }

    /// Checks the original Package and Build conditions at the system-ready call site.
    /// A required error dialog must be posted by the ATMS owner before this can succeed.
    pub fn show_system_ready_error_dialogs_if_needed(&self)
        -> Result<(), CallbackFailure> {
        let table = unsafe { self.0.table::<ActivityTaskManagerInternalTable>() };
        let failure = unsafe { (table.show_system_ready_error_dialogs_if_needed)(
            self.0.context()) };
        if failure.is_null() { Ok(()) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }

    /// Original LocalService.attachApplication with AMS's retained ProcessRecord WPC. A false
    /// result means no ActivityRecord was started; it is never a launch or idle acknowledgement.
    pub fn attach_application(&self, controller: &WindowProcessHandle)
        -> Result<bool, CallbackFailure> {
        let table = unsafe { self.0.table::<ActivityTaskManagerInternalTable>() };
        let mut started = false;
        let failure = unsafe { (table.attach_application)(self.0.context(), controller,
            &mut started) };
        if failure.is_null() { Ok(started) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }

    /// Requests Home on every live display; false is the original no-start result, not an idle
    /// or boot-complete signal. A retained owner failure remains distinct from false.
    pub fn start_home_on_all_displays(&self, user_id: i32, reason: &str)
        -> Result<bool, CallbackFailure> {
        let table = unsafe { self.0.table::<ActivityTaskManagerInternalTable>() };
        let mut started = false;
        let failure = unsafe { (table.start_home_on_all_displays)(self.0.context(), user_id,
            reason.as_ptr(), reason.len(), &mut started) };
        if failure.is_null() { Ok(started) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }

    /// Runs under the caller's AMS and mProcLock monitors, then enters ATMS.mGlobalLock.
    /// The returned bool is the real Root activity predicate, not a process-list substitute.
    pub fn on_force_stop_package(&self, package_name: Option<&str>, doit: bool,
        even_persistent: bool, user_id: i32) -> Result<bool, CallbackFailure> {
        let table = unsafe { self.0.table::<ActivityTaskManagerInternalTable>() };
        let mut matched = false;
        let name = package_name.map(str::as_bytes);
        let failure = unsafe { (table.on_force_stop_package)(self.0.context(),
            name.map_or(std::ptr::null(), |name| name.as_ptr()),
            name.map_or(0, <[u8]>::len), doit, even_persistent, user_id, &mut matched) };
        if failure.is_null() { Ok(matched) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }

    /// Runs both original ATMS CE loads under mGlobalLock, retaining the source failure.
    pub fn load_recent_tasks_for_user(&self, user_id: i32) -> Result<(), CallbackFailure> {
        let table = unsafe { self.0.table::<ActivityTaskManagerInternalTable>() };
        let failure = unsafe { (table.load_recent_tasks_for_user)(self.0.context(), user_id) };
        if failure.is_null() { Ok(()) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }

    /// Original nullable LocalServices lookup, evaluated by the consumer at its own call site.
    pub fn get() -> Option<Self> {
        LocalService::get(NAME).map(|service| Self(Arc::new(service)))
    }

    /// Reads the same ATMS owner's original volatile mSleeping value.
    pub fn is_sleeping(&self) -> bool {
        let table = unsafe { self.0.table::<ActivityTaskManagerInternalTable>() };
        unsafe { (table.is_sleeping)(self.0.context()) }
    }

    /// Original LocalService.createSleepTokenAcquirer: checks a non-null tag and creates an
    /// acquirer only. Root and the global monitor are not touched by this constructor.
    pub fn create_sleep_token_acquirer(
        &self,
        tag: &str,
    ) -> Result<SleepTokenAcquirer, AcquirerUnavailable> {
        let table = unsafe { self.0.table::<ActivityTaskManagerInternalTable>() };
        let context = unsafe {
            (table.create_sleep_token_acquirer)(self.0.context(), tag.as_ptr(), tag.len())
        };
        let context = NonNull::new(context).ok_or(AcquirerUnavailable)?;
        Ok(SleepTokenAcquirer { context, service: Arc::clone(&self.0) })
    }

    /// ProcessList.MyProcessMap.put's synchronous callback, under the original AMS/mProcLock.
    pub fn on_process_added(&self, controller: &WindowProcessHandle)
        -> Result<(), CallbackFailure> {
        let table = unsafe { self.0.table::<ActivityTaskManagerInternalTable>() };
        let failure = unsafe { (table.on_process_added)(self.0.context(), controller) };
        if failure.is_null() { Ok(()) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }

    /// ProcessList.MyProcessMap.remove's synchronous callback, even when no old record existed.
    pub fn on_process_removed(&self, name: &str, uid: i32) -> Result<(), CallbackFailure> {
        let table = unsafe { self.0.table::<ActivityTaskManagerInternalTable>() };
        let failure = unsafe { (table.on_process_removed)(
            self.0.context(), name.as_ptr(), name.len(), uid,
        ) };
        if failure.is_null() { Ok(()) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }

    /// Publishes the exact ProcessRecord WPC to ATMS's independent PID/UID map.
    pub fn on_process_mapped(&self, pid: i32, controller: &WindowProcessHandle)
        -> Result<(), CallbackFailure> {
        let table = unsafe { self.0.table::<ActivityTaskManagerInternalTable>() };
        let failure = unsafe { (table.on_process_mapped)(self.0.context(), pid, controller) };
        if failure.is_null() { Ok(()) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }

    /// Removes only a PID mapping already removed by AMS's expected-record check.
    pub fn on_process_unmapped(&self, pid: i32) -> Result<(), CallbackFailure> {
        let table = unsafe { self.0.table::<ActivityTaskManagerInternalTable>() };
        let failure = unsafe { (table.on_process_unmapped)(self.0.context(), pid) };
        if failure.is_null() { Ok(()) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }

    /// Original ActiveUids.put forwarding; this mutates ATMS's separately synchronized mirror.
    pub fn on_uid_active(&self, uid: i32, proc_state: i32) {
        let table = unsafe { self.0.table::<ActivityTaskManagerInternalTable>() };
        unsafe { (table.on_uid_active)(self.0.context(), uid, proc_state) };
    }

    /// Original ActiveUids.remove forwarding, including remove of an absent mirror entry.
    pub fn on_uid_inactive(&self, uid: i32) {
        let table = unsafe { self.0.table::<ActivityTaskManagerInternalTable>() };
        unsafe { (table.on_uid_inactive)(self.0.context(), uid) };
    }
}

/// Native publication/binding failure, never a successful empty acquirer.
#[derive(Debug)]
pub struct AcquirerUnavailable;
impl std::fmt::Display for AcquirerUnavailable {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("ActivityTaskManagerInternal sleep-token acquirer unavailable")
    }
}
impl std::error::Error for AcquirerUnavailable {}

/// The same ATMS-owned acquirer instance retained by PhoneWindowManager after init.
/// Acquire/release are intentionally not exposed until Root's real token map and ATMS's
/// updateSleepIfNeededLocked path are connected; construction itself performs neither action.
pub struct SleepTokenAcquirer {
    context: NonNull<c_void>,
    service: Arc<LocalService>,
}

impl SleepTokenAcquirer {
    /// Acquires once per display. A duplicate call is a no-op, as in the original SparseArray.
    pub fn acquire(&self, display_id: i32, is_swapping_display: bool)
        -> Result<(), CallbackFailure> {
        let table = unsafe { self.service.table::<ActivityTaskManagerInternalTable>() };
        let failure = unsafe { (table.acquire_sleep_token)(
            self.context.as_ptr(), display_id, is_swapping_display,
        ) };
        if failure.is_null() { Ok(()) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }

    /// Releases only a token held by this acquirer; an absent display is a no-op.
    pub fn release(&self, display_id: i32) -> Result<(), CallbackFailure> {
        let table = unsafe { self.service.table::<ActivityTaskManagerInternalTable>() };
        let failure = unsafe { (table.release_sleep_token)(self.context.as_ptr(), display_id) };
        if failure.is_null() { Ok(()) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
}

// The ATMS-owned acquirer has its own mutex and global monitor; the LocalServices lease and
// function table remain valid until Drop, including on the DisplayPowerController thread.
unsafe impl Send for SleepTokenAcquirer {}
unsafe impl Sync for SleepTokenAcquirer {}

impl Drop for SleepTokenAcquirer {
    fn drop(&mut self) {
        let table = unsafe { self.service.table::<ActivityTaskManagerInternalTable>() };
        unsafe { (table.release_sleep_token_acquirer)(self.context.as_ptr()) };
    }
}
