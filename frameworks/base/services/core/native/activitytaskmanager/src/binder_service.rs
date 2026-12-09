// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original `activity_task` Binder and ATMS Lifecycle publication boundary.
//!
//! Ordinary Launcher start uses the original caller, package resolution and WMS Task tree.
//! Declared transactions write their original replies or preserve their explicit failure.

#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_activity_task_manager::{start_activity_wire::StartActivityWireRequest, ActivityTaskManagerAuthority,
    ActivityTaskManagerError, CallerIdentity};
use binder::binder_impl::{Binder, BorrowedParcel, InterfaceClass, Remotable, TransactionCode,
    FIRST_CALL_TRANSACTION};
use binder::{ExceptionCode, Interface, SpIBinder, Status, StatusCode};
use native_framework::native_binder_process::BinderTransactionContext;
use native_framework::native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_framework::native_framework_service_manager::BinderFailure;
use native_framework::native_configuration::Configuration;
use native_framework::native_activity_task_manager_framework as framework_client;
use std::{ffi::c_void, sync::{Arc, Once}};

const SERVICE_NAME: &str = "activity_task";
const DESCRIPTOR: &str = "android.app.IActivityTaskManager";
const START_ACTIVITY: TransactionCode = FIRST_CALL_TRANSACTION;
const START_RECENTS_ACTIVITY: TransactionCode = FIRST_CALL_TRANSACTION + 12;
// Android 14's IActivityTaskManager.aidl declares 95 methods, in this exact order. A known
// unimplemented method must write an exception, not return UNKNOWN_TRANSACTION to its proxy.
const LAST_KNOWN_TRANSACTION: TransactionCode = FIRST_CALL_TRANSACTION + 94;
const RELEASE_SOME_ACTIVITIES: TransactionCode = FIRST_CALL_TRANSACTION + 43;
const UPDATE_CONFIGURATION: TransactionCode = FIRST_CALL_TRANSACTION + 72;
const UNHANDLED_BACK: TransactionCode = FIRST_CALL_TRANSACTION + 16;
const GET_ACTIVITY_CLIENT_CONTROLLER: TransactionCode = FIRST_CALL_TRANSACTION + 17;
const GET_WINDOW_ORGANIZER_CONTROLLER: TransactionCode = FIRST_CALL_TRANSACTION + 65;
const SET_LOCK_SCREEN_SHOWN: TransactionCode = FIRST_CALL_TRANSACTION + 57;
const KEYGUARD_GOING_AWAY: TransactionCode = FIRST_CALL_TRANSACTION + 63;
const REGISTER_TASK_STACK_LISTENER: TransactionCode = FIRST_CALL_TRANSACTION + 45;
const UNREGISTER_TASK_STACK_LISTENER: TransactionCode = FIRST_CALL_TRANSACTION + 46;
const GET_ROOT_TASK_INFO: TransactionCode = FIRST_CALL_TRANSACTION + 54;
const GET_TASKS: TransactionCode = framework_client::running_tasks::TRANSACTION_GET_TASKS;
const GET_RECENT_TASKS: TransactionCode = framework_client::recent_task_info::TRANSACTION_GET_RECENT_TASKS;
use framework_client::task_description_icon::{self,
    TRANSACTION_GET_TASK_DESCRIPTION_ICON as GET_TASK_DESCRIPTION_ICON};
use framework_client::{TRANSACTION_REMOVE_ALL_VISIBLE_RECENT_TASKS as REMOVE_ALL_VISIBLE_RECENT_TASKS,
    TRANSACTION_REMOVE_TASK as REMOVE_TASK,
    TRANSACTION_START_ACTIVITY_FROM_RECENTS as START_ACTIVITY_FROM_RECENTS};
#[path="root_task_info_binder.rs"] mod root_task_info;
use native_framework::native_activity_task_manager_framework::task_snapshot::{
    TaskSnapshot, TRANSACTION_GET_TASK_SNAPSHOT as GET_TASK_SNAPSHOT,
    TRANSACTION_TAKE_TASK_SNAPSHOT as TAKE_TASK_SNAPSHOT};
const FOCUS_TOP_TASK: TransactionCode = binder::binder_impl::FIRST_CALL_TRANSACTION + 32;
const SET_RUNNING_REMOTE_TRANSITION_DELEGATE: TransactionCode = FIRST_CALL_TRANSACTION + 91;

struct ActivityTaskManagerBinder {
    owner: Arc<ActivityTaskManagerAuthority>,
}
impl Interface for ActivityTaskManagerBinder {}

fn endpoint(code: TransactionCode) -> Option<Endpoint> {
    let (method_name, trace_name) = match code {
        FOCUS_TOP_TASK => ("focusTopTask", "AIDL::java::IActivityTaskManager::focusTopTask::server"),
        SET_RUNNING_REMOTE_TRANSITION_DELEGATE => ("setRunningRemoteTransitionDelegate",
            "AIDL::java::IActivityTaskManager::setRunningRemoteTransitionDelegate::server"),
        START_ACTIVITY => ("startActivity", "AIDL::java::IActivityTaskManager::startActivity::server"),
        START_RECENTS_ACTIVITY => ("startRecentsActivity",
            "AIDL::java::IActivityTaskManager::startRecentsActivity::server"),
        START_ACTIVITY_FROM_RECENTS => ("startActivityFromRecents",
            "AIDL::java::IActivityTaskManager::startActivityFromRecents::server"),
        UNHANDLED_BACK => ("unhandledBack", "AIDL::java::IActivityTaskManager::unhandledBack::server"),
        UPDATE_CONFIGURATION => ("updateConfiguration",
            "AIDL::java::IActivityTaskManager::updateConfiguration::server"),
        GET_ACTIVITY_CLIENT_CONTROLLER => ("getActivityClientController",
            "AIDL::java::IActivityTaskManager::getActivityClientController::server"),
        GET_WINDOW_ORGANIZER_CONTROLLER => ("getWindowOrganizerController",
            "AIDL::java::IActivityTaskManager::getWindowOrganizerController::server"),
        SET_LOCK_SCREEN_SHOWN => ("setLockScreenShown",
            "AIDL::java::IActivityTaskManager::setLockScreenShown::server"),
        KEYGUARD_GOING_AWAY => ("keyguardGoingAway",
            "AIDL::java::IActivityTaskManager::keyguardGoingAway::server"),
        REGISTER_TASK_STACK_LISTENER => ("registerTaskStackListener",
            "AIDL::java::IActivityTaskManager::registerTaskStackListener::server"),
        UNREGISTER_TASK_STACK_LISTENER => ("unregisterTaskStackListener",
            "AIDL::java::IActivityTaskManager::unregisterTaskStackListener::server"),
        GET_ROOT_TASK_INFO => ("getRootTaskInfo","AIDL::java::IActivityTaskManager::getRootTaskInfo::server"),
        GET_TASKS => ("getTasks", "AIDL::java::IActivityTaskManager::getTasks::server"),
        GET_RECENT_TASKS => ("getRecentTasks", "AIDL::java::IActivityTaskManager::getRecentTasks::server"),
        GET_TASK_DESCRIPTION_ICON => ("getTaskDescriptionIcon",
            "AIDL::java::IActivityTaskManager::getTaskDescriptionIcon::server"),
        GET_TASK_SNAPSHOT => ("getTaskSnapshot", "AIDL::java::IActivityTaskManager::getTaskSnapshot::server"),
        TAKE_TASK_SNAPSHOT => ("takeTaskSnapshot", "AIDL::java::IActivityTaskManager::takeTaskSnapshot::server"),
        REMOVE_TASK => ("removeTask", "AIDL::java::IActivityTaskManager::removeTask::server"),
        REMOVE_ALL_VISIBLE_RECENT_TASKS => ("removeAllVisibleRecentTasks",
            "AIDL::java::IActivityTaskManager::removeAllVisibleRecentTasks::server"),
        _ => return None,
    };
    Some(Endpoint { binder_class: "com.android.server.wm.ActivityTaskManagerService",
        method_name, transaction_code: code as i32, trace_name: Some(trace_name) })
}

fn recover_configuration_original(dispatch: &mut Transaction,
    failure: native_framework::native_handler_runtime::CallbackFailure,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    // A caller may set FLAG_ONEWAY even for this declared synchronous
    // transaction. Preserve Binder's actual mode and original Throwable
    // report/finally path before considering the synchronous encoder.
    let original = native_framework::native_binder_death::failure::
        callback_failure_local_exception(failure.clone());
    match dispatch.report_original_oneway_exception(&original, false) {
        Some(true) => { dispatch.finish(data, reply); return Ok(()); },
        Some(false) => return Err(StatusCode::UNKNOWN_TRANSACTION),
        None => {}
    }
    // The original Binder synchronous catch must encode this same
    // Throwable, not NDK's service-specific Status carrying a local lease.
    use native_framework::native_framework_binder_dispatch_owner::{self as recovery,
        OriginalSyncReply};
    let completed = unsafe { recovery::recover_original_sync_failure(
        dispatch.platform_session(), failure, reply) };
    let completed = match completed {
        Ok(completed) => Ok(completed),
        Err(failure) => unsafe { recovery::escape_original_sync_failure(
            dispatch.platform_session(), failure) },
    };
    match completed {
        Ok(OriginalSyncReply::Written) => { dispatch.finish(data, reply); Ok(()) },
        Ok(OriginalSyncReply::Escaped(status)) => Err(status),
        Err(_failure) => Err(StatusCode::INVALID_OPERATION),
    }
}

fn configuration_failure_parts(error: &ActivityTaskManagerError,
    caller: CallerIdentity) -> (ExceptionCode, String) {
    match error {
        ActivityTaskManagerError::ConfigurationPermission(status) =>
            (status.exception_code(), status.get_description()),
        ActivityTaskManagerError::PermissionDenied("CHANGE_CONFIGURATION") => {
            let message = format!("Permission Denial: updateConfiguration() from pid={}, uid={} requires android.permission.CHANGE_CONFIGURATION",
                caller.pid, caller.uid);
            (ExceptionCode::SECURITY, message)
        }
        ActivityTaskManagerError::DependencyUnavailable(_)
        | ActivityTaskManagerError::ConfigurationEdgeUnpaired(_) =>
            (ExceptionCode::UNSUPPORTED_OPERATION, error.to_string()),
        _ => (ExceptionCode::ILLEGAL_STATE, error.to_string()),
    }
}

fn configuration_failure(error: &ActivityTaskManagerError, caller: CallerIdentity) -> Status {
    let (code, message) = configuration_failure_parts(error, caller);
    Status::new_exception_str(code, Some(&message))
}

unsafe extern "C" fn local_configuration_update(context: *mut c_void, values: *mut c_void,
    changed: *mut bool,
    report: extern "C" fn(*mut c_void, i32, *const u8, usize),
    report_context: *mut c_void) {
    if context.is_null() || values.is_null() || changed.is_null() {
        let message = b"ATMS local updateConfiguration received a null owner, value or result";
        report(report_context, ExceptionCode::NULL_POINTER as i32,
            message.as_ptr(), message.len());
        return;
    }
    let owner = &*context.cast::<ActivityTaskManagerAuthority>();
    let configuration = &mut *values.cast::<Configuration>();
    let binder = BinderTransactionContext::capture();
    let caller = CallerIdentity { uid: binder.calling_uid(), pid: binder.calling_pid() };
    match owner.update_configuration(caller, Some(configuration)) {
        Ok(value) => {
            *changed = value;
            report(report_context, 0, std::ptr::null(), 0);
        }
        Err(error) => {
            let (code, message) = configuration_failure_parts(&error, caller);
            report(report_context, code as i32, message.as_ptr(), message.len());
        }
    }
}

unsafe extern "C" fn release_local_configuration_owner(context: *mut c_void) {
    if !context.is_null() {
        drop(Arc::from_raw(context.cast::<ActivityTaskManagerAuthority>()));
    }
}

pub(super) extern "C" fn before_header(code: u32, _input: *const c_void, _output: *mut c_void,
    flags: u32, context: *mut c_void) -> *mut c_void {
    // ACC's existing class-context hook retains its own generated endpoint and
    // trace, even when a transaction number overlaps the ATMS service interface.
    let entry = if !context.is_null() && super::activity_client_binder::matches_class(context) {
        super::activity_client_binder::endpoint(code)
    } else if !context.is_null() && super::organizer_binder::matches_class(context) {
        super::organizer_binder::endpoint(context, code)
    } else { endpoint(code) };
    entry.map_or(std::ptr::null_mut(), |entry|
        native_framework::native_framework_binder_dispatch_client::preopen(entry, flags))
}

unsafe fn local_set_lock_screen_shown(context: *mut c_void, showing_keyguard: bool,
    showing_aod: bool) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
    // LocalEndpoint retains this original Arc throughout the call. This borrowed Arc-shaped
    // view lets the owner queue its own source without consuming the registration reference.
    let owner = std::mem::ManuallyDrop::new(Arc::from_raw(context.cast::<ActivityTaskManagerAuthority>()));
    owner.set_lock_screen_shown(showing_keyguard, showing_aod)
}

unsafe fn local_keyguard_going_away(context: *mut c_void, flags: i32)
    -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
    (*context.cast::<ActivityTaskManagerAuthority>()).keyguard_going_away(flags)
}

unsafe fn local_remove_task(context: *mut c_void, task_id: i32)
    -> Result<bool, native_framework::native_handler_runtime::CallbackFailure> {
    (*context.cast::<ActivityTaskManagerAuthority>()).remove_recent_task(task_id)
}

unsafe fn local_remove_all_visible_recent_tasks(context: *mut c_void)
    -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
    (*context.cast::<ActivityTaskManagerAuthority>()).remove_all_visible_recent_tasks()
}

unsafe fn local_task_stack_registration(context: *mut c_void,
    listener: Option<&framework_client::task_stack_listener::TaskStackListenerReference>, register: bool)
    -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
    (*context.cast::<ActivityTaskManagerAuthority>()).task_stack_listener_registration(listener, register)
}
unsafe fn local_root_task_info(context:*mut c_void,mode:i32,kind:i32)
    ->Result<Option<Arc<framework_client::root_task_info::RootTaskInfo>>,native_framework::native_handler_runtime::CallbackFailure>{
    (*context.cast::<ActivityTaskManagerAuthority>()).get_root_task_info(mode,kind)
}

unsafe fn local_start_activity_from_recents(context: *mut c_void, id: i32,
    options: Option<&native_framework::native_bundle::Bundle>)
    -> Result<i32, native_framework::native_handler_runtime::CallbackFailure> {
    (*context.cast::<ActivityTaskManagerAuthority>()).start_activity_from_recents(id, options)
}

unsafe fn local_recent_tasks(context: *mut c_void, maximum: i32, flags: i32, user: i32)
    -> Result<Vec<Arc<framework_client::recent_task_info::RecentTaskInfo>>,
        native_framework::native_handler_runtime::CallbackFailure> {
    (*context.cast::<ActivityTaskManagerAuthority>()).get_recent_tasks(maximum, flags, user)
}

unsafe fn local_running_tasks(context: *mut c_void,
    query: framework_client::running_tasks::RunningTasksQuery)
    -> Result<Vec<Arc<crate::native_activity_task_manager::TaskDescriptionInfo>>, native_framework::native_handler_runtime::CallbackFailure> {
    (*context.cast::<ActivityTaskManagerAuthority>()).get_tasks(query)
}

impl Remotable for ActivityTaskManagerBinder {
    fn get_descriptor() -> &'static str { DESCRIPTOR }

    fn get_class() -> InterfaceClass {
        static INIT: Once = Once::new();
        static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe {
            let class = InterfaceClass::new::<Binder<Self>>();
            native_framework::native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
            CLASS = Some(class);
        });
        unsafe { CLASS.expect("IActivityTaskManager Binder class initialized") }
    }

    fn on_transact(&self, code: TransactionCode, data: &BorrowedParcel<'_>,
        reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        if code == SET_RUNNING_REMOTE_TRANSITION_DELEGATE {
            use native_framework::native_binder_death::{failure::status_to_callback_failure, proxy};
            let mut dispatch = Transaction::enter(endpoint(code).expect("setRunningRemoteTransitionDelegate endpoint"))?;
            let result = (|| {
                let app = proxy::read_strong_binder(data);
                native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                self.owner.set_running_remote_transition_delegate(app.as_ref())?;
                proxy::write_no_exception(reply).map_err(status_to_callback_failure)
            })();
            if let Err(failure) = result {
                return recover_configuration_original(&mut dispatch, failure, data, reply);
            }
            dispatch.finish(data, reply);
            return Ok(());
        }
        if code == FOCUS_TOP_TASK {
            use native_framework::native_binder_death::{failure::status_to_callback_failure, proxy};
            let mut dispatch = Transaction::enter(endpoint(code).expect("focusTopTask endpoint"))?;
            let result = (|| {
                let display = proxy::read_int(data);
                native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                self.owner.focus_top_task(display)?;
                proxy::write_no_exception(reply).map_err(status_to_callback_failure)
            })();
            if let Err(failure) = result {
                return recover_configuration_original(&mut dispatch,
                    log_controller_getter_failure(failure), data, reply);
            }
            dispatch.finish(data, reply);
            return Ok(());
        }
        if code == START_RECENTS_ACTIVITY {
            use native_framework::native_binder_death::{failure::status_to_callback_failure, proxy};
            let mut dispatch = Transaction::enter(endpoint(code).expect("startRecentsActivity endpoint"))?;
            let result = (|| {
                let intent = data.read::<Option<native_framework::native_intent::ParcelledIntent>>()
                    .map_err(|status| status_to_callback_failure(status.into()))?;
                let _event_time = proxy::read_long(data);
                let runner = proxy::read_strong_binder(data);
                native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                self.owner.enforce_task_permission("startRecentsActivity()")?;
                if runner.is_some() {
                    return Err(crate::native_activity_task_manager::recents_activation::unfinished("Legacy RecentsAnimation runner is not attached"));
                }
                let intent = intent.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                self.owner.preload_recents_activity(intent)?;
                proxy::write_no_exception(reply).map_err(status_to_callback_failure)
            })();
            if let Err(failure) = result {
                return recover_configuration_original(&mut dispatch, failure, data, reply);
            }
            dispatch.finish(data, reply);
            return Ok(());
        }
        if code == START_ACTIVITY_FROM_RECENTS {
            use native_framework::{native_binder_death::proxy, native_binder_failure_sdk as wire};
            let mut dispatch = Transaction::enter(endpoint(code).expect("startActivityFromRecents endpoint"))?;
            let result = (|| {
                let task_id = proxy::read_int(data);
                let options = native_framework::native_bundle::Bundle::read_typed_nullable(data)
                    .map_err(|error| wire::status_to_callback_failure(error.into()))?;
                native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                let result = self.owner.start_activity_from_recents(task_id, options.as_ref())?;
                proxy::write_no_exception(reply).map_err(wire::status_to_callback_failure)?;
                wire::write_int(reply, result)
            })();
            if let Err(failure) = result {
                return recover_configuration_original(&mut dispatch,
                    log_controller_getter_failure(failure), data, reply);
            }
            dispatch.finish(data, reply);
            return Ok(());
        }
        if code == REMOVE_TASK || code == REMOVE_ALL_VISIBLE_RECENT_TASKS {
            use native_framework::native_binder_death::{failure::status_to_callback_failure, proxy};
            let mut dispatch = Transaction::enter(endpoint(code).expect("task removal endpoint"))?;
            let result = (|| {
                if code == REMOVE_TASK {
                    let id = proxy::read_int(data);
                    native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                    let removed = self.owner.remove_recent_task(id)?;
                    proxy::write_no_exception(reply).map_err(status_to_callback_failure)?;
                    return native_framework::native_binder_failure_sdk::write_int(reply, i32::from(removed));
                }
                self.owner.remove_all_visible_recent_tasks()?;
                proxy::write_no_exception(reply).map_err(status_to_callback_failure)
            })();
            if let Err(failure) = result {
                return recover_configuration_original(&mut dispatch,
                    log_controller_getter_failure(failure), data, reply);
            }
            dispatch.finish(data, reply);
            return Ok(());
        }
        if code==GET_ROOT_TASK_INFO{return root_task_info::transact(&self.owner,data,reply);}
        if code == GET_TASK_DESCRIPTION_ICON {
            use native_framework::native_binder_death::{failure::status_to_callback_failure, proxy};
            let mut dispatch = Transaction::enter(endpoint(code).expect("getTaskDescriptionIcon endpoint"))?;
            let result = (|| {
                let path = proxy::read_string16_original(data)?;
                let user = proxy::read_int(data);
                native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                let bitmap = self.owner.get_task_description_icon(path.as_deref(), user)?;
                proxy::write_no_exception(reply).map_err(status_to_callback_failure)?;
                task_description_icon::write_reply(bitmap.as_deref(), reply)
            })();
            if let Err(failure) = result {
                return recover_configuration_original(&mut dispatch,
                    log_controller_getter_failure(failure), data, reply);
            }
            dispatch.finish(data, reply);
            return Ok(());
        }
        if code == GET_TASK_SNAPSHOT || code == TAKE_TASK_SNAPSHOT {
            use native_framework::native_binder_death::{failure::status_to_callback_failure, proxy};
            let mut dispatch = Transaction::enter(endpoint(code).expect("TaskSnapshot endpoint"))?;
            let result = (|| {
                let id = proxy::read_int(data);
                let first = proxy::read_int(data) != 0;
                let snapshot = if code == GET_TASK_SNAPSHOT {
                    let take_if_needed = proxy::read_int(data) != 0;
                    native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                    self.owner.get_task_snapshot(id, first, take_if_needed)?
                } else {
                    native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                    self.owner.take_task_snapshot(id, first)?
                };
                proxy::write_no_exception(reply).map_err(status_to_callback_failure)?;
                TaskSnapshot::write_nullable(snapshot.as_deref(), reply)
            })();
            if let Err(failure) = result {
                return recover_configuration_original(&mut dispatch,
                    log_controller_getter_failure(failure), data, reply);
            }
            dispatch.finish(data, reply);
            return Ok(());
        }
        if code == GET_TASKS {
            use framework_client::running_tasks::{RunningTasksQuery, write_reply};
            let mut dispatch = Transaction::enter(endpoint(code).expect("getTasks endpoint"))?;
            let result = (|| {
                let query = RunningTasksQuery::read(data)?;
                native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                let tasks = self.owner.get_tasks(query)?;
                write_reply(reply, &tasks)
            })();
            if let Err(failure) = result {
                return recover_configuration_original(&mut dispatch, failure, data, reply);
            }
            dispatch.finish(data, reply);
            return Ok(());
        }
        if code == GET_RECENT_TASKS {
            use native_framework::native_binder_death::{failure::status_to_callback_failure, proxy};
            let mut dispatch = Transaction::enter(endpoint(code).expect("getRecentTasks endpoint"))?;
            let result = (|| {
                let maximum = proxy::read_int(data);
                let flags = proxy::read_int(data);
                let user = proxy::read_int(data);
                native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                let tasks = self.owner.get_recent_tasks(maximum, flags, user)?;
                proxy::write_no_exception(reply).map_err(status_to_callback_failure)?;
                framework_client::recent_task_info::RecentTaskInfo::write_list(tasks, reply)
            })();
            if let Err(failure) = result {
                return recover_configuration_original(&mut dispatch, failure, data, reply);
            }
            dispatch.finish(data, reply);
            return Ok(());
        }
        if code == UNHANDLED_BACK {
            let mut dispatch = Transaction::enter(endpoint(code).expect("unhandledBack endpoint"))?;
            let result = (|| {
                native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                self.owner.unhandled_back()?;
                native_framework::native_binder_death::proxy::write_no_exception(reply)
                    .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)
            })();
            if let Err(failure) = result {
                return recover_configuration_original(&mut dispatch, failure, data, reply);
            }
            dispatch.finish(data, reply);
            return Ok(());
        }
        if code == REGISTER_TASK_STACK_LISTENER || code == UNREGISTER_TASK_STACK_LISTENER {
            let mut dispatch = Transaction::enter(endpoint(code).expect("task-stack registration endpoint"))?;
            let result = (|| {
                // Same original value-returning Parcel.readStrongBinder: nullable
                // and ignored read status, not a new NDK out-parameter failure.
                let binder = native_framework::native_binder_death::proxy::read_strong_binder(data);
                let listener = binder.map(framework_client::task_stack_listener::TaskStackListenerReference::from_binder);
                native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                self.owner.task_stack_listener_registration(listener.as_ref(), code == REGISTER_TASK_STACK_LISTENER)?;
                native_framework::native_binder_death::proxy::write_no_exception(reply)
                    .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)
            })();
            if let Err(failure) = result {
                let failure = log_controller_getter_failure(failure);
                use native_framework::native_framework_binder_dispatch_owner::{self as recovery, OriginalSyncReply};
                let result = unsafe { recovery::recover_original_sync_failure(dispatch.platform_session(), failure, reply) };
                let result = match result {
                    Ok(value) => Ok(value),
                    Err(original) => unsafe { recovery::escape_original_sync_failure(dispatch.platform_session(), original) },
                };
                return match result {
                    Ok(OriginalSyncReply::Written) => { dispatch.finish(data, reply); Ok(()) },
                    Ok(OriginalSyncReply::Escaped(status)) => Err(status),
                    Err(_) => Err(StatusCode::INVALID_OPERATION),
                };
            }
            dispatch.finish(data, reply); return Ok(());
        }
        if code == SET_LOCK_SCREEN_SHOWN || code == KEYGUARD_GOING_AWAY {
            let mut dispatch = Transaction::enter(endpoint(code).expect("keyguard state endpoint"))?;
            let result = (|| {
                let first = native_framework::native_binder_death::proxy::read_int(data);
                if code == SET_LOCK_SCREEN_SHOWN {
                    let aod = native_framework::native_binder_death::proxy::read_int(data) != 0;
                    native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                    self.owner.set_lock_screen_shown(first != 0, aod)?;
                } else {
                    native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                    self.owner.keyguard_going_away(first)?;
                }
                native_framework::native_binder_death::proxy::write_no_exception(reply)
                    .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)
            })();
            if let Err(failure) = result {
                let failure = log_controller_getter_failure(failure);
                let original = native_framework::native_binder_death::failure::callback_failure_local_exception(failure.clone());
                match dispatch.report_original_oneway_exception(&original, false) {
                    Some(true) => { dispatch.finish(data, reply); return Ok(()); },
                    Some(false) => return Err(StatusCode::UNKNOWN_TRANSACTION),
                    None => {}
                }
                use native_framework::native_framework_binder_dispatch_owner::{self as recovery, OriginalSyncReply};
                let recovered = unsafe { recovery::recover_original_sync_failure(
                    dispatch.platform_session(), failure, reply) };
                let recovered = match recovered {
                    Ok(value) => Ok(value),
                    Err(original) => unsafe { recovery::escape_original_sync_failure(
                        dispatch.platform_session(), original) },
                };
                return match recovered {
                    Ok(OriginalSyncReply::Written) => { dispatch.finish(data, reply); Ok(()) },
                    Ok(OriginalSyncReply::Escaped(status)) => Err(status),
                    Err(_) => Err(StatusCode::INVALID_OPERATION),
                };
            }
            dispatch.finish(data, reply);
            return Ok(());
        }
        if code == GET_ACTIVITY_CLIENT_CONTROLLER || code == GET_WINDOW_ORGANIZER_CONTROLLER {
            let mut dispatch = Transaction::enter(endpoint(code).expect("controller getter endpoint"))?;
            let result = (|| {
                native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                reply.write(&Status::ok()).map_err(Status::from)
                    .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
                let controller = if code == GET_ACTIVITY_CLIENT_CONTROLLER {
                    self.owner.activity_client_controller_binder.clone()
                } else { self.owner.window_organizer_controller.binder() };
                native_framework::native_binder_death::failure::write_strong_binder(reply, Some(&controller))
            })();
            if let Err(failure) = result {
                let failure = log_controller_getter_failure(failure);
                use native_framework::native_framework_binder_dispatch_owner::{self as recovery,
                    OriginalSyncReply};
                let result = unsafe { recovery::recover_original_sync_failure(
                    dispatch.platform_session(), failure, reply) };
                let result = match result {
                    Ok(result) => Ok(result),
                    Err(failure) => unsafe { recovery::escape_original_sync_failure(
                        dispatch.platform_session(), failure) },
                };
                return match result {
                    Ok(OriginalSyncReply::Written) => { dispatch.finish(data, reply); Ok(()) },
                    Ok(OriginalSyncReply::Escaped(status)) => Err(status),
                    Err(_) => Err(StatusCode::INVALID_OPERATION),
                };
            }
            dispatch.finish(data, reply);
            return Ok(());
        }
        if code == START_ACTIVITY {
            let entry = endpoint(code).expect("startActivity endpoint");
            let mut dispatch = Transaction::enter(entry)?;
            let result = match StartActivityWireRequest::read(data) {
                Err(error) => dispatch.recover_parcel_decode_failure(error, reply),
                Ok(request) => {
                    let binder = BinderTransactionContext::capture();
                    let caller = CallerIdentity { uid: binder.calling_uid(),
                        pid: binder.calling_pid() };
                    let result = self.owner.prepare_start_activity_tx1(caller, request);
                    match result {
                        Err(error) => dispatch.recover_service_failure(&error, reply),
                        Ok(prepared) => match self.owner.start_app_activity(caller, prepared) {
                            Ok(result) => reply.write(&Status::ok()).and_then(|()| reply.write(&result)),
                            Err(failure) => return recover_configuration_original(&mut dispatch, failure, data, reply),
                        },
                    }
                }
            };
            dispatch.finish(data, reply);
            return result;
        }
        if code == UPDATE_CONFIGURATION {
            let entry = endpoint(code).expect("updateConfiguration endpoint");
            let mut dispatch = Transaction::enter(entry)?;
            let decoded = (|| -> binder::Result<Option<Configuration>> {
                let present: i32 = data.read()?;
                let values = if present == 0 { None } else {
                    Some(Configuration::read_from_parcel(data)
                        .map_err(native_framework::native_binder_failure_sdk::callback_failure_to_status)?)
                };
                if data.get_data_position() != data.get_data_size() {
                    return Err(StatusCode::BAD_VALUE.into());
                }
                Ok(values)
            })();
            let result = match decoded {
                Err(error) if error.local_exception().is_some() => return recover_configuration_original(
                    &mut dispatch, native_framework::native_binder_failure_sdk::status_to_callback_failure(error),
                    data, reply),
                Err(error) => dispatch.recover_parcel_decode_failure(
                    match error.transaction_error() {
                        StatusCode::OK => StatusCode::UNKNOWN_ERROR,
                        code => code,
                    }, reply),
                Ok(mut values) => {
                    let binder = BinderTransactionContext::capture();
                    let caller = CallerIdentity { uid: binder.calling_uid(),
                        pid: binder.calling_pid() };
                    match self.owner.update_configuration(caller, values.as_mut()) {
                        Ok(changed) => reply.write(&Status::ok())
                            .and_then(|()| reply.write(&changed)),
                        Err(ActivityTaskManagerError::ConfigurationOriginal(failure)) => {
                            return recover_configuration_original(&mut dispatch, failure, data, reply);
                        }
                        Err(error) => match &error {
                            ActivityTaskManagerError::ConfigurationPermission(status) =>
                                dispatch.recover_service_failure(status.as_ref(), reply),
                            _ => dispatch.recover_service_failure(
                                &configuration_failure(&error, caller), reply),
                        },
                    }
                }
            };
            dispatch.finish(data, reply);
            return result;
        }
        if (FIRST_CALL_TRANSACTION..=LAST_KNOWN_TRANSACTION).contains(&code) {
            if code == RELEASE_SOME_ACTIVITIES {
                // An unimplemented one-way method has no exception reply channel. A transport
                // error is the only honest outcome; accepting it would silently drop the work.
                return Err(StatusCode::INVALID_OPERATION);
            }
            let message = format!("IActivityTaskManager transaction {code} is not implemented");
            return reply.write(&Status::new_exception_str(
                ExceptionCode::UNSUPPORTED_OPERATION, Some(&message)));
        }
        Err(StatusCode::UNKNOWN_TRANSACTION)
    }

    fn on_dump(&self, _file: &std::fs::File, _args: &[&std::ffi::CStr])
        -> Result<(), StatusCode> {
        // ATMS's permission-gated dump body has not been migrated.
        Err(StatusCode::INVALID_OPERATION)
    }
}

/// AOSP Lifecycle.onStart's two publication steps have distinct failure and partial state.
#[derive(Debug)]
pub enum ActivityTaskManagerStartError {
    /// The original Binder-local interface could not retain this ATMS instance.
    LocalPublication(i32),
    /// ServiceManager registration escaped its original RemoteException catch boundary.
    BinderPublication(BinderFailure),
    /// Binder is already published; the constructor-created Internal service could not publish.
    InternalPublication(native_framework::native_local_services::DuplicateService),
}

impl std::fmt::Display for ActivityTaskManagerStartError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::LocalPublication(status) => write!(f,
                "activity_task local interface publication returned {status}"),
            Self::BinderPublication(error) => write!(f, "activity_task Binder publication: {error}"),
            Self::InternalPublication(error) => write!(f, "ATMS Internal publication: {error}"),
        }
    }
}
impl std::error::Error for ActivityTaskManagerStartError {}

impl ActivityTaskManagerAuthority {
    /// Original ATMS Lifecycle.onStart: publish the same service Binder under `activity_task`,
    /// then publish the constructor-created mInternal. A caught ServiceManager RemoteException
    /// still proceeds to Internal publication; any escaping error leaves prior side effects.
    pub fn on_start(self: &Arc<Self>) -> Result<(), ActivityTaskManagerStartError> {
        let local_context = Arc::into_raw(Arc::clone(self)).cast_mut().cast::<c_void>();
        let local_status = unsafe { framework_client::register_local_endpoint(local_context,
            framework_client::LocalEndpointCallbacks {
                update: local_configuration_update,
                release: release_local_configuration_owner,
                set_lock_screen_shown: local_set_lock_screen_shown,
                keyguard_going_away: local_keyguard_going_away,
                task_stack_registration: local_task_stack_registration,
                root_task_info: local_root_task_info,
                recent_tasks: local_recent_tasks,
                running_tasks: local_running_tasks,
                remove_task: local_remove_task,
                start_activity_from_recents: local_start_activity_from_recents,
                remove_all_visible_recent_tasks: local_remove_all_visible_recent_tasks,
            },
            framework_client::activity_client::ActivityClientControllerReference::local(
                self.activity_client_controller_binder.clone(), self.activity_client_controller.clone()),
            self.window_organizer_controller.reference()) };
        if local_status != 0 {
            unsafe { release_local_configuration_owner(local_context) };
            return Err(ActivityTaskManagerStartError::LocalPublication(local_status));
        }
        let binder: SpIBinder = Binder::new(ActivityTaskManagerBinder {
            owner: Arc::clone(self),
        }).as_binder();
        if let Err(error) = native_framework::native_framework_service_manager::add_service(SERVICE_NAME, binder) {
            framework_client::unregister_local_endpoint(local_context);
            return Err(ActivityTaskManagerStartError::BinderPublication(error));
        }
        self.publish_internal_service()
            .map_err(ActivityTaskManagerStartError::InternalPublication)
    }
}

fn log_controller_getter_failure(failure: native_framework::native_handler_runtime::CallbackFailure)
    -> native_framework::native_handler_runtime::CallbackFailure {
    // Original ATMS.onTransact catches RuntimeException, excluding SecurityException's log.
    // The positive readout is required; unknown Native errors are not RuntimeException.
    let Some(readout) = native_throwable_sdk::borrowed_readout(&failure) else { return failure; };
    if !readout.operations.runtime_exception || readout.operations.java_error { return failure; }
    if native_throwable_sdk::catch_membership(&failure)
        == Some(native_throwable_sdk::CatchMembership::Security) { return failure; }
    let caller = BinderTransactionContext::capture();
    let message: Vec<u16> = format!("ActivityTaskManager onTransact aborts UID:{} PID:{}",
        caller.calling_uid(), caller.calling_pid()).to_utf16_vec();
    let tag: Vec<u16> = "ActivityTaskManager".to_utf16_vec();
    match unsafe { native_framework::native_log_output::write_exception_utf16(3, 5,
        &tag, &message, readout) } {
        Ok(_) => failure,
        Err(error) => native_framework::native_log_output::LogPrintFailure::into_callback_failure(error),
    }
}
