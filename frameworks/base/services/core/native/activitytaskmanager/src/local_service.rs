// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ATMS.mInternal construction and original Lifecycle.onStart LocalServices publication.

use crate::native_activity_task_manager::{ActivityTaskManagerAuthority, ActivityTaskSleepTokenAcquirer};
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_local_services::{self as local_services, DuplicateService};
use std::sync::Arc;

#[cfg(not(native_services_image))]
use crate::native_activity_task_manager_internal_client::{ActivityTaskManagerInternalTable,
    WindowProcessHandle};
#[cfg(not(native_services_image))]
use native_framework::native_local_services::LocalService;
#[cfg(native_services_image)]
use super::window_process_controller::ActivityTaskWindowProcessController;

use crate::native_activity_task_manager::window_process_controller::ActivityTaskBackgroundActivityStartCallback;

/// The single LocalService identity created by the ATMS constructor before its GL property read.
pub(in crate::native_activity_task_manager) struct ActivityTaskManagerLocalService;

impl ActivityTaskManagerLocalService {
    pub(in crate::native_activity_task_manager) fn new() -> Arc<Self> { Arc::new(Self) }
}

// The registry owns this publication reference. It keeps both the original mInternal identity
// and its enclosing ATMS alive, as Java's non-static LocalService did after onStart.
struct PublishedLocalService {
    _local: Arc<ActivityTaskManagerLocalService>,
    owner: Arc<ActivityTaskManagerAuthority>,
}

#[cfg(native_services_image)]
const LOCAL_SERVICE_NAME: &str = "com.android.server.wm.ActivityTaskManagerInternal";

/// A Rust view of the original published ATMS.mInternal. It acquires the *existing*
/// LocalServices entry and retains its publisher lease; it does not publish a second key,
/// append an internal C ABI operation, or construct another ATMS authority.
#[cfg(native_services_image)]
#[derive(Clone)]
pub struct ActivityTaskManagerLocalServiceLease(Arc<PublishedLocalService>);

#[cfg(not(native_services_image))]
pub struct ActivityTaskManagerLocalServiceLease(LocalService);

impl ActivityTaskManagerLocalServiceLease {
    /// NMS uses its retained mInternal lease; the existing ATMS owner supplies the task
    /// traversal and policy decisions under the same global monitor, without another lookup.
    #[cfg(target_os = "android")]
    pub fn get_task_to_show_permission_dialog_on(&self, package: &str, uid: i32)
        -> Result<i32, CallbackFailure> {
        self.publisher().owner.get_task_to_show_permission_dialog_on(package, uid)
    }

    /// Original nullable LocalServices.getService(ATMI), evaluated at the caller's own slot.
    #[cfg(native_services_image)]
    pub fn get() -> Option<Self> {
        local_services::get_typed_service(LOCAL_SERVICE_NAME).map(|service| {
            let publisher = service.downcast::<PublishedLocalService>()
                .expect("original ActivityTaskManagerInternal publisher");
            Self(publisher)
        })
    }

    /// Original nullable LocalServices.getService(ATMI), evaluated at the caller's own slot.
    #[cfg(not(native_services_image))]
    pub fn get() -> Option<Self> {
        let lease = LocalService::get(
            crate::native_activity_task_manager_internal_client::LOCAL_SERVICE_NAME,
        )?;
        // This downcast is performed only inside the publishing owner, after verifying the
        // original table at the same registry key. The lease keeps its context alive.
        assert!(std::ptr::eq(
            unsafe { lease.table::<ActivityTaskManagerInternalTable>() },
            &legacy::TABLE,
        ), "ActivityTaskManagerInternal LocalServices owner changed");
        Some(Self(lease))
    }

    #[cfg(native_services_image)]
    fn publisher(&self) -> &PublishedLocalService { &self.0 }

    #[cfg(not(native_services_image))]
    fn publisher(&self) -> &PublishedLocalService {
        unsafe { &*self.0.context().cast::<PublishedLocalService>() }
    }

    /// LocalService.setBackgroundActivityStartCallback is a plain original field assignment:
    /// no ATMS global lock, Binder identity change, eager WPC update, or callback invocation.
    /// Each later WPC constructor snapshots this exact Arc into its own BAL controller.
    pub fn set_background_activity_start_callback(
        &self,
        callback: Option<Arc<dyn ActivityTaskBackgroundActivityStartCallback>>,
    ) {
        let previous = {
            let mut slot = self.publisher().owner.background_start_callback
                .lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            std::mem::replace(&mut *slot, callback)
        };
        // The Java field overwrite does not run an object finalizer while holding an ATMS
        // monitor. Release the replaced Rust Arc after our representation lock is gone.
        drop(previous);
    }
}

#[cfg(native_services_image)]
#[derive(Clone)]
pub(crate) struct WindowProcessHandle {
    controller: Arc<ActivityTaskWindowProcessController>,
    // The escaped ProcessRecord/WPC retains its original enclosing ATMS.
    _service: Arc<ActivityTaskManagerAuthority>,
}

#[cfg(native_services_image)]
impl WindowProcessHandle {
    pub(crate) fn from_owner(controller: Arc<ActivityTaskWindowProcessController>,
        service: Arc<ActivityTaskManagerAuthority>) -> Self {
        Self { controller, _service: service }
    }
}

#[cfg(native_services_image)]
impl ActivityTaskManagerLocalServiceLease {
    pub(crate) fn notify_active_dream_changed(&self, name: Option<native_framework::native_intent::ComponentName>)
        -> Result<(), CallbackFailure> {
        let owner = &self.0.owner;
        let _global = owner.global_lock.enter_monitor();
        owner.lock_state().map_err(CallbackFailure::new)?.active_dream_component = name;
        Ok(())
    }

    pub(crate) fn remove_dream_root_tasks(&self) -> Result<(), CallbackFailure> {
        self.0.owner.remove_dream_root_tasks()
    }

    pub(crate) fn set_profile_app(&self, app: Option<&str>) -> Result<(), CallbackFailure> {
        let owner = &self.0.owner;
        let _global = owner.global_lock.enter_monitor();
        let removed = std::mem::replace(&mut *owner.profile_app.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), app.map(str::to_owned));
        drop(removed);
        Ok(())
    }

    pub(crate) fn set_profile_proc(&self, process: Option<&WindowProcessHandle>)
        -> Result<(), CallbackFailure> {
        let owner = &self.0.owner;
        let _global = owner.global_lock.enter_monitor();
        let next = process.map(|process| Arc::downgrade(&process.controller));
        let removed = std::mem::replace(&mut *owner.profile_process.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), next);
        drop(removed);
        Ok(())
    }

    pub(crate) fn set_profiler_info(&self, info: Option<&Arc<
        native_framework::native_application_thread_client::launch_activity_transport::NativeProfilerInfo>>)
        -> Result<(), CallbackFailure> {
        let owner = &self.0.owner;
        let _global = owner.global_lock.enter_monitor();
        let removed = std::mem::replace(&mut *owner.profiler_info.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), info.cloned());
        drop(removed);
        Ok(())
    }

    pub(crate) fn resume_top_activities(&self, schedule_idle: bool) -> Result<(), CallbackFailure> {
        self.0.owner.resume_top_activities(schedule_idle)
    }

    pub(crate) fn on_clean_up_application_record(&self, process: &WindowProcessHandle)
        -> Result<(), CallbackFailure> {
        self.0.owner.on_clean_up_application_record(&process.controller)
    }

    pub(crate) fn handle_app_died(&self, process: &WindowProcessHandle, restarting: bool,
        finish_instrumentation: &mut dyn FnMut() -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure> {
        self.0.owner.handle_app_died(&process.controller, restarting, finish_instrumentation)
    }

    pub(crate) fn clear_heavy_weight_process_if_equals(&self, process: &WindowProcessHandle)
        -> Result<(), CallbackFailure> {
        let owner = &self.0.owner;
        let _global = owner.global_lock.enter_monitor();
        owner.clear_heavy_weight_process_if_equals(&process.controller)
    }

    pub(crate) fn get_service_connections_holder(&self, token: &binder::SpIBinder)
        -> Result<Option<Arc<dyn native_framework::native_activity_manager_internal_client::ActivityServiceConnectionsHolder>>,
            CallbackFailure> {
        // The original ATMI operation needs the token's Record and its history flag.
        let Some(record) = super::activity_client_controller::for_token(Some(token))? else {
            return Ok(None);
        };
        if !record.in_history_for_finish() { return Ok(None); }
        record.service_connections_holder().map(Some)
    }

    pub(crate) fn enable_screen_after_boot(&self, booted: bool) -> Result<(), CallbackFailure> {
        self.0.owner.enable_screen_after_boot(booted)
    }

    pub(crate) fn show_system_ready_error_dialogs_if_needed(&self) -> Result<(), CallbackFailure> {
        self.0.owner.show_system_ready_error_dialogs_if_needed()
    }

    pub(crate) fn attach_application(&self, process: &WindowProcessHandle) -> Result<bool, CallbackFailure> {
        self.0.owner.attach_application(Arc::clone(&process.controller))
    }

    pub(crate) fn start_home_on_all_displays(&self, user_id: i32, reason: &str)
        -> Result<bool, CallbackFailure> {
        self.0.owner.start_home_on_all_displays(user_id, reason)
    }

    pub(crate) fn on_force_stop_package(&self, package: Option<&str>, doit: bool,
        even_persistent: bool, user_id: i32) -> Result<bool, CallbackFailure> {
        self.0.owner.on_force_stop_package(package, doit, even_persistent, user_id)
    }

    pub(crate) fn load_recent_tasks_for_user(&self, user_id: i32) -> Result<(), CallbackFailure> {
        self.0.owner.load_recent_tasks_for_user(user_id)
    }

    pub(crate) fn is_sleeping(&self) -> bool { self.0.owner.is_sleeping() }

    pub(crate) fn create_sleep_token_acquirer(&self, tag: &str) -> SleepTokenAcquirer {
        SleepTokenAcquirer {
            owner: Arc::clone(&self.0.owner),
            acquirer: ActivityTaskSleepTokenAcquirer::new(tag.to_owned()),
        }
    }

    pub(crate) fn on_process_added(&self, process: &WindowProcessHandle) -> Result<(), CallbackFailure> {
        self.0.owner.on_process_added(Arc::clone(&process.controller)).map_err(CallbackFailure::new)
    }

    pub(crate) fn on_process_removed(&self, name: &str, uid: i32) -> Result<(), CallbackFailure> {
        self.0.owner.on_process_removed(name, uid)
    }

    pub(crate) fn on_process_mapped(&self, pid: i32, process: &WindowProcessHandle)
        -> Result<(), CallbackFailure> {
        self.0.owner.on_process_mapped(pid, Arc::clone(&process.controller)).map_err(CallbackFailure::new)
    }

    pub(crate) fn on_process_unmapped(&self, pid: i32) -> Result<(), CallbackFailure> {
        self.0.owner.on_process_unmapped(pid)
    }

    pub(crate) fn on_uid_active(&self, uid: i32, proc_state: i32) {
        self.0.owner.on_uid_active(uid, proc_state);
    }

    pub(crate) fn on_uid_inactive(&self, uid: i32) {
        self.0.owner.on_uid_inactive(uid);
    }
}

#[cfg(native_services_image)]
pub(crate) struct SleepTokenAcquirer {
    owner: Arc<ActivityTaskManagerAuthority>,
    acquirer: Arc<ActivityTaskSleepTokenAcquirer>,
}

#[cfg(native_services_image)]
impl SleepTokenAcquirer {
    pub(crate) fn acquire(&self, display_id: i32, is_swapping_display: bool) -> Result<(), CallbackFailure> {
        self.owner.acquire_sleep_token(&self.acquirer, display_id, is_swapping_display)
            .map_err(CallbackFailure::new)
    }

    pub(crate) fn release(&self, display_id: i32) -> Result<(), CallbackFailure> {
        self.owner.release_sleep_token(&self.acquirer, display_id).map_err(CallbackFailure::new)
    }
}

#[cfg(not(native_services_image))]
mod legacy {
    use super::*;
    use std::ffi::c_void;

    // The acquirer likewise keeps its enclosing ATMS alive, independently of a client's LocalService
    // lease. Dropping the handle does not remove Root tokens: Java has no close/finalizer for it.
    struct PublishedSleepTokenAcquirer {
        owner: Arc<ActivityTaskManagerAuthority>,
        acquirer: Arc<ActivityTaskSleepTokenAcquirer>,
    }

    unsafe fn create_sleep_token_acquirer(
        context: *mut c_void,
        tag: *const u8,
        tag_length: usize,
    ) -> *mut c_void {
        if context.is_null() || tag.is_null() { return std::ptr::null_mut(); }
        let owner = &*context.cast::<PublishedLocalService>();
        let bytes = std::slice::from_raw_parts(tag, tag_length);
        let Ok(tag) = std::str::from_utf8(bytes) else { return std::ptr::null_mut(); };
        let acquirer = Arc::new(PublishedSleepTokenAcquirer {
            owner: Arc::clone(&owner.owner),
            acquirer: ActivityTaskSleepTokenAcquirer::new(tag.to_owned()),
        });
        Arc::into_raw(acquirer).cast_mut().cast()
    }

    unsafe fn release_sleep_token_acquirer(context: *mut c_void) {
        if !context.is_null() {
            drop(Arc::from_raw(context.cast::<PublishedSleepTokenAcquirer>()));
        }
    }

    unsafe fn acquire_sleep_token(
        context: *mut c_void,
        display_id: i32,
        is_swapping_display: bool,
    ) -> *mut c_void {
        let acquirer = &*context.cast::<PublishedSleepTokenAcquirer>();
        acquirer.owner.acquire_sleep_token(&acquirer.acquirer, display_id, is_swapping_display)
            .err().map_or(std::ptr::null_mut(), |error| CallbackFailure::new(error).into_owned_handle())
    }

    unsafe fn release_sleep_token(context: *mut c_void, display_id: i32) -> *mut c_void {
        let acquirer = &*context.cast::<PublishedSleepTokenAcquirer>();
        acquirer.owner.release_sleep_token(&acquirer.acquirer, display_id)
            .err().map_or(std::ptr::null_mut(), |error| CallbackFailure::new(error).into_owned_handle())
    }

    unsafe fn on_process_added(context: *mut c_void,
        handle: *const WindowProcessHandle) -> *mut c_void {
        let result = if handle.is_null() {
            Err(crate::native_activity_task_manager::ActivityTaskWindowProcessError::WrongHandle)
        } else {
            let service = &*context.cast::<PublishedLocalService>();
            (*handle).downcast::<crate::native_activity_task_manager::ActivityTaskWindowProcessController>()
                .ok_or(crate::native_activity_task_manager::ActivityTaskWindowProcessError::WrongHandle)
                .and_then(|controller| service.owner.on_process_added(controller))
        };
        result.err().map_or(std::ptr::null_mut(), |error|
            CallbackFailure::new(error).into_owned_handle())
    }

    unsafe fn on_process_removed(context: *mut c_void, name: *const u8,
        name_length: usize, uid: i32) -> *mut c_void {
        let result = if name.is_null() {
            Err(CallbackFailure::new(crate::native_activity_task_manager::ActivityTaskWindowProcessError::InvalidProcessName))
        } else {
            let service = &*context.cast::<PublishedLocalService>();
            std::str::from_utf8(std::slice::from_raw_parts(name, name_length))
                .map_err(|_| CallbackFailure::new(crate::native_activity_task_manager::ActivityTaskWindowProcessError::InvalidProcessName))
                .and_then(|name| service.owner.on_process_removed(name, uid))
        };
        result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
    }

    unsafe fn on_process_mapped(context: *mut c_void, pid: i32,
        handle: *const WindowProcessHandle) -> *mut c_void {
        let result = if handle.is_null() {
            Err(crate::native_activity_task_manager::ActivityTaskWindowProcessError::WrongHandle)
        } else {
            let service = &*context.cast::<PublishedLocalService>();
            (*handle).downcast::<crate::native_activity_task_manager::ActivityTaskWindowProcessController>()
                .ok_or(crate::native_activity_task_manager::ActivityTaskWindowProcessError::WrongHandle)
                .and_then(|controller| service.owner.on_process_mapped(pid, controller))
        };
        result.err().map_or(std::ptr::null_mut(), |error|
            CallbackFailure::new(error).into_owned_handle())
    }

    unsafe fn on_process_unmapped(context: *mut c_void, pid: i32) -> *mut c_void {
        let service = &*context.cast::<PublishedLocalService>();
        service.owner.on_process_unmapped(pid)
            .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
    }

    unsafe fn on_uid_active(context: *mut c_void, uid: i32, proc_state: i32) {
        let service = &*context.cast::<PublishedLocalService>();
        service.owner.on_uid_active(uid, proc_state);
    }

    unsafe fn on_uid_inactive(context: *mut c_void, uid: i32) {
        let service = &*context.cast::<PublishedLocalService>();
        service.owner.on_uid_inactive(uid);
    }

    unsafe fn is_sleeping(context: *mut c_void) -> bool {
        (*context.cast::<PublishedLocalService>()).owner.is_sleeping()
    }

    unsafe fn load_recent_tasks_for_user(context: *mut c_void,
        user_id: i32) -> *mut c_void {
        let service = &*context.cast::<PublishedLocalService>();
        service.owner.load_recent_tasks_for_user(user_id)
            .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
    }

    unsafe fn start_home_on_all_displays(context: *mut c_void, user_id: i32,
        reason: *const u8, length: usize, started: *mut bool) -> *mut c_void {
        let service = &*context.cast::<PublishedLocalService>();
        let reason = if reason.is_null() {
            Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidInput,
                "Home start reason is null")))
        } else {
            std::str::from_utf8(std::slice::from_raw_parts(reason, length)).map_err(
                CallbackFailure::new)
        };
        reason.and_then(|reason| service.owner.start_home_on_all_displays(user_id, reason))
            .map(|value| { if !started.is_null() { *started = value; } })
            .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
    }

    unsafe fn attach_application(context: *mut c_void,
        handle: *const WindowProcessHandle, started: *mut bool) -> *mut c_void {
        let result = if handle.is_null() {
            Err(CallbackFailure::new(crate::native_activity_task_manager::ActivityTaskWindowProcessError::WrongHandle))
        } else {
            let service = &*context.cast::<PublishedLocalService>();
            (*handle).downcast::<crate::native_activity_task_manager::ActivityTaskWindowProcessController>()
                .ok_or_else(|| CallbackFailure::new(
                    crate::native_activity_task_manager::ActivityTaskWindowProcessError::WrongHandle))
                .and_then(|controller| service.owner.attach_application(controller))
        };
        result.map(|value| { if !started.is_null() { *started = value; } })
            .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
    }

    unsafe fn on_force_stop_package(context: *mut c_void,
        package_name: *const u8, package_length: usize, doit: bool,
        even_persistent: bool, user_id: i32, matched: *mut bool) -> *mut c_void {
        let service = &*context.cast::<PublishedLocalService>();
        let package_name = if package_name.is_null() {
            Ok(None)
        } else {
            std::str::from_utf8(std::slice::from_raw_parts(package_name, package_length))
                .map(Some).map_err(CallbackFailure::new)
        };
        package_name.and_then(|package_name| service.owner.on_force_stop_package(
            package_name, doit, even_persistent, user_id))
            .map(|value| { if !matched.is_null() { *matched = value; } })
            .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
    }

    unsafe fn show_system_ready_error_dialogs_if_needed(
        context: *mut c_void) -> *mut c_void {
        let service = &*context.cast::<PublishedLocalService>();
        service.owner.show_system_ready_error_dialogs_if_needed()
            .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
    }

    unsafe fn enable_screen_after_boot(context: *mut c_void, booted: bool)
        -> *mut c_void {
        let service = &*context.cast::<PublishedLocalService>();
        service.owner.enable_screen_after_boot(booted)
            .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
    }

    unsafe fn get_task_to_show_permission_dialog_on(context: *mut c_void,
        package: *const u8, package_len: usize, uid: i32, task_id: *mut i32) -> *mut c_void {
        let result = (|| -> Result<i32, CallbackFailure> {
            if context.is_null() || package.is_null() || task_id.is_null() {
                return Err(CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput, "null ATMI notification task query input")));
            }
            let package = std::str::from_utf8(std::slice::from_raw_parts(package, package_len))
                .map_err(CallbackFailure::new)?;
            let service = &*context.cast::<PublishedLocalService>();
            service.owner.get_task_to_show_permission_dialog_on(package, uid)
        })();
        match result {
            Ok(value) => { *task_id = value; std::ptr::null_mut() },
            Err(error) => error.into_owned_handle(),
        }
    }

    unsafe fn get_service_connections_holder(_context: *mut c_void, token: &binder::SpIBinder)
        -> Result<Option<Arc<dyn native_framework::native_activity_manager_internal_client::ActivityServiceConnectionsHolder>>,
            CallbackFailure> {
        // LocalService Java6245 does not acquire mGlobalLock or require a root Task.
        let Some(record) = crate::native_activity_task_manager::activity_client_controller::for_token(Some(token))? else { return Ok(None); };
        if !record.in_history_for_finish() { return Ok(None); }
        record.service_connections_holder().map(Some)
    }

    unsafe fn clear_heavy_weight_process_if_equals(context: *mut c_void,
        handle: &WindowProcessHandle) -> Result<(), CallbackFailure> {
        let service = &*context.cast::<PublishedLocalService>();
        let controller = handle.downcast::<crate::native_activity_task_manager::ActivityTaskWindowProcessController>()
            .ok_or_else(|| CallbackFailure::new(crate::native_activity_task_manager::ActivityTaskWindowProcessError::WrongHandle))?;
        let _global = service.owner.global_lock.enter_monitor();
        service.owner.clear_heavy_weight_process_if_equals(&controller)
    }

    unsafe fn on_clean_up_application_record(context: *mut c_void,
        handle: &WindowProcessHandle) -> Result<(), CallbackFailure> {
        let service = &*context.cast::<PublishedLocalService>();
        let controller = handle.downcast::<crate::native_activity_task_manager::ActivityTaskWindowProcessController>()
            .ok_or_else(|| CallbackFailure::new(crate::native_activity_task_manager::ActivityTaskWindowProcessError::WrongHandle))?;
        service.owner.on_clean_up_application_record(&controller)
    }

    unsafe fn resume_top_activities(context: *mut c_void, schedule_idle: bool)
        -> Result<(), CallbackFailure> {
        let service = &*context.cast::<PublishedLocalService>();
        service.owner.resume_top_activities(schedule_idle)
    }

    unsafe fn handle_app_died(context: *mut c_void, handle: &WindowProcessHandle, restarting: bool,
        finish_instrumentation: &mut dyn FnMut() -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure> {
        let service = &*context.cast::<PublishedLocalService>();
        let controller = handle.downcast::<crate::native_activity_task_manager::ActivityTaskWindowProcessController>()
            .ok_or_else(|| CallbackFailure::new(crate::native_activity_task_manager::ActivityTaskWindowProcessError::WrongHandle))?;
        service.owner.handle_app_died(&controller, restarting, finish_instrumentation)
    }

    pub(super) static TABLE: ActivityTaskManagerInternalTable = ActivityTaskManagerInternalTable {
        create_sleep_token_acquirer,
        release_sleep_token_acquirer,
        acquire_sleep_token,
        release_sleep_token,
        on_process_added,
        on_process_removed,
        on_process_mapped,
        on_process_unmapped,
        on_uid_active,
        on_uid_inactive,
        is_sleeping,
        load_recent_tasks_for_user,
        start_home_on_all_displays,
        attach_application,
        on_force_stop_package,
        show_system_ready_error_dialogs_if_needed,
        enable_screen_after_boot,
        get_task_to_show_permission_dialog_on,
        get_service_connections_holder,
        clear_heavy_weight_process_if_equals,
        on_clean_up_application_record,
        handle_app_died,
        resume_top_activities,
        set_profile_app,
        set_profile_proc,
        set_profiler_info,
    };

    unsafe fn set_profile_app(context: *mut c_void, app: Option<&str>)
        -> Result<(), CallbackFailure> {
        let service = &*context.cast::<PublishedLocalService>();
        let _global = service.owner.global_lock.enter_monitor();
        let removed = std::mem::replace(&mut *service.owner.profile_app.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), app.map(str::to_owned));
        drop(removed);
        Ok(())
    }

    unsafe fn set_profile_proc(context: *mut c_void, process: Option<&WindowProcessHandle>)
        -> Result<(), CallbackFailure> {
        let service = &*context.cast::<PublishedLocalService>();
        let _global = service.owner.global_lock.enter_monitor();
        let process = process.map(|handle| handle.downcast::<crate::native_activity_task_manager::ActivityTaskWindowProcessController>()
            .ok_or_else(|| CallbackFailure::new(crate::native_activity_task_manager::ActivityTaskWindowProcessError::WrongHandle)))
            .transpose()?;
        let removed = std::mem::replace(&mut *service.owner.profile_process.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), process.as_ref().map(Arc::downgrade));
        drop(removed);
        Ok(())
    }

    unsafe fn set_profiler_info(context: *mut c_void, info: Option<&Arc<
        native_framework::native_application_thread_client::launch_activity_transport::NativeProfilerInfo>>)
        -> Result<(), CallbackFailure> {
        let service = &*context.cast::<PublishedLocalService>();
        let _global = service.owner.global_lock.enter_monitor();
        let removed = std::mem::replace(&mut *service.owner.profiler_info.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), info.cloned());
        drop(removed);
        Ok(())
    }
}

pub(in crate::native_activity_task_manager) fn publish(
    owner: &Arc<ActivityTaskManagerAuthority>,
    local: &Arc<ActivityTaskManagerLocalService>,
) -> Result<(), DuplicateService> {
    let publisher = Arc::new(PublishedLocalService {
        _local: Arc::clone(local),
        owner: Arc::clone(owner),
    });
    #[cfg(native_services_image)]
    let status = local_services::add_typed_service(LOCAL_SERVICE_NAME, publisher);
    #[cfg(not(native_services_image))]
    let status = unsafe {
        local_services::add_service_owned(
            crate::native_activity_task_manager_internal_client::LOCAL_SERVICE_NAME,
            publisher,
            (&legacy::TABLE as *const ActivityTaskManagerInternalTable).cast(),
        )
    };
    if status == 0 { Ok(()) } else { Err(DuplicateService) }
}
