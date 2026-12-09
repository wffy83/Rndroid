// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Binder identities of ATMS's existing Window/TaskFragmentOrganizer controllers.
//! Their cached Binder objects have weak inward links; getter/local leases root the real owners.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::window_organizer::{ActivityTaskFragmentOrganizerController, WindowOrganizerController};
use super::task_organizer::TaskOrganizerController;
use binder::binder_impl::{Binder, BorrowedParcel, InterfaceClass, Remotable, TransactionCode,
    FIRST_CALL_TRANSACTION};
use binder::{Interface, SpIBinder, Status, StatusCode};
use native_framework::native_activity_task_manager_framework::window_organizer::LocalTaskFragmentOrganizerController;
use native_framework::native_activity_task_manager_framework::task_organizer::{
    LocalTaskOrganizerController, TaskAppearedInfo, TaskOrganizerReference};
use native_framework::native_binder_death::failure as failure_sdk;
use native_framework::native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_framework::native_framework_binder_dispatch_owner::{self as recovery, OriginalSyncReply};
use native_framework::native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::{Arc, Once, Weak}};

extern "C" { fn native_framework_binder_dispatch_mode(session: *const c_void) -> u8; }

struct DisplayAreaBinder { owner: Weak<super::display_area_organizer::ActivityTaskDisplayAreaOrganizerController> }
impl Interface for DisplayAreaBinder {}
use native_framework::native_activity_task_manager_framework::display_area_organizer::{
    DisplayAreaAppearedInfo, DisplayAreaOrganizerReference, LocalDisplayAreaOrganizerController};
impl Remotable for DisplayAreaBinder {
    fn get_descriptor() -> &'static str { "android.window.IDisplayAreaOrganizerController" }
    fn on_dump(&self, file: &std::fs::File, args: &[&std::ffi::CStr]) -> Result<(), StatusCode> {
        Interface::dump(self, file, args)
    }
    fn get_class() -> InterfaceClass {
        static INIT: Once = Once::new();
        static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe {
            let class = InterfaceClass::new::<Binder<Self>>();
            native_framework::native_framework_binder_dispatch_client::install_header_hooks_with_class_context(
                class, super::binder_service::before_header);
            CLASS = Some(class);
        });
        unsafe { CLASS.expect("original DisplayAreaOrganizerController Binder class initialized") }
    }
    fn on_transact(&self, code: TransactionCode, data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>)
        -> Result<(), StatusCode> {
        let Some(entry) = endpoint(Self::get_class().as_raw().cast_mut(), code) else {
            return Err(StatusCode::UNKNOWN_TRANSACTION);
        };
        let dispatch = Transaction::enter(entry)?;
        if unsafe { native_framework_binder_dispatch_mode(dispatch.platform_session()) } == 0 {
            return Err(StatusCode::INVALID_OPERATION);
        }
        let result = (|| {
            let organizer = native_framework::native_activity_task_manager_framework::activity_client::
                read_strong_binder_value(data).map(DisplayAreaOrganizerReference::from_binder);
            let feature = if code == FIRST_CALL_TRANSACTION { native_framework::native_binder_death::proxy::read_int(data) } else { 0 };
            native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
            let owner = self.owner.upgrade().ok_or_else(retired)?;
            if code == FIRST_CALL_TRANSACTION {
                let list = owner.register(organizer.as_ref(), feature)?;
                reply.write(&Status::ok()).map_err(Status::from).map_err(failure_sdk::status_to_callback_failure)?;
                DisplayAreaAppearedInfo::write_list(list, reply)
            } else {
                owner.unregister(organizer.as_ref())?;
                reply.write(&Status::ok()).map_err(Status::from).map_err(failure_sdk::status_to_callback_failure)
            }
        })();
        complete(dispatch, result, data, reply)
    }
}

struct WindowBinder { owner: Weak<WindowOrganizerController> }
struct MetricsBinder { owner: Arc<super::window_organizer::TransitionMetricsReporter> }
impl Interface for MetricsBinder {}
impl Remotable for MetricsBinder {
    fn get_descriptor() -> &'static str { "android.window.ITransitionMetricsReporter" }
    fn on_dump(&self, file: &std::fs::File, args: &[&std::ffi::CStr]) -> Result<(), StatusCode> {
        Interface::dump(self, file, args)
    }
    fn get_class() -> InterfaceClass {
        static INIT: Once = Once::new();
        static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe {
            let class = InterfaceClass::new::<Binder<Self>>();
            native_framework::native_framework_binder_dispatch_client::install_header_hooks_with_class_context(
                class, super::binder_service::before_header);
            CLASS = Some(class);
        });
        unsafe { CLASS.expect("original TransitionMetricsReporter Binder class") }
    }
    fn on_transact(&self, code: TransactionCode, data: &BorrowedParcel<'_>,
        reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        let Some(entry) = endpoint(Self::get_class().as_raw().cast_mut(), code) else {
            return Err(StatusCode::UNKNOWN_TRANSACTION);
        };
        let dispatch = Transaction::enter(entry)?;
        if unsafe { native_framework_binder_dispatch_mode(dispatch.platform_session()) } == 0 {
            return Err(StatusCode::INVALID_OPERATION);
        }
        let result = (|| {
            let token = native_framework::native_activity_task_manager_framework::activity_client::read_strong_binder_value(data);
            let start = data.read::<i64>().map_err(Status::from)
                .map_err(failure_sdk::status_to_callback_failure)?;
            native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
            self.owner.report(token.as_ref(), start)
        })();
        complete(dispatch, result, data, reply)
    }
}
pub(super) fn transition_metrics_binder(owner: Arc<super::window_organizer::TransitionMetricsReporter>)
    -> SpIBinder { Binder::new(MetricsBinder { owner }).as_binder() }
struct TaskFragmentBinder { owner: Weak<ActivityTaskFragmentOrganizerController> }
struct TaskBinder { owner: Weak<TaskOrganizerController> }
impl Interface for WindowBinder {}
impl Interface for TaskFragmentBinder {}
impl Interface for TaskBinder {}

impl Remotable for TaskBinder {
    fn get_descriptor() -> &'static str { "android.window.ITaskOrganizerController" }
    fn on_dump(&self, file: &std::fs::File, args: &[&std::ffi::CStr]) -> Result<(), StatusCode> {
        Interface::dump(self, file, args)
    }
    fn get_class() -> InterfaceClass {
        static INIT: Once = Once::new();
        static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe {
            let class = InterfaceClass::new::<Binder<Self>>();
            native_framework::native_framework_binder_dispatch_client::install_header_hooks_with_class_context(
                class, super::binder_service::before_header);
            CLASS = Some(class);
        });
        unsafe { CLASS.expect("original TaskOrganizerController Binder class initialized") }
    }
    fn on_transact(&self, code: TransactionCode, data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>)
        -> Result<(), StatusCode> {
        let Some(entry) = endpoint(Self::get_class().as_raw().cast_mut(), code) else {
            return Err(StatusCode::UNKNOWN_TRANSACTION);
        };
        let dispatch = Transaction::enter(entry)?;
        if unsafe { native_framework_binder_dispatch_mode(dispatch.platform_session()) } == 0 {
            return Err(StatusCode::INVALID_OPERATION);
        }
        let result = (|| {
            if code == FIRST_CALL_TRANSACTION + 2 {
                let display = data.read::<i32>().map_err(Status::from)
                    .map_err(failure_sdk::status_to_callback_failure)?;
                let mode = data.read::<i32>().map_err(Status::from)
                    .map_err(failure_sdk::status_to_callback_failure)?;
                let cookie = native_framework::native_activity_task_manager_framework::activity_client::
                    read_strong_binder_value(data);
                let remove = data.read::<bool>().map_err(Status::from)
                    .map_err(failure_sdk::status_to_callback_failure)?;
                native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                self.owner.upgrade().ok_or_else(retired)?
                    .create_root_task(display, mode, cookie.as_ref(), remove)?;
                return reply.write(&Status::ok()).map_err(Status::from)
                    .map_err(failure_sdk::status_to_callback_failure);
            }
            let organizer = native_framework::native_activity_task_manager_framework::activity_client::
                read_strong_binder_value(data).map(TaskOrganizerReference::from_binder);
            native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
            let owner = self.owner.upgrade().ok_or_else(retired)?;
            if code == FIRST_CALL_TRANSACTION {
                let list = owner.register(organizer.as_ref())?;
                reply.write(&Status::ok()).map_err(Status::from).map_err(failure_sdk::status_to_callback_failure)?;
                TaskAppearedInfo::write_list(list, reply)
            } else {
                owner.unregister(organizer.as_ref())?;
                reply.write(&Status::ok()).map_err(Status::from).map_err(failure_sdk::status_to_callback_failure)
            }
        })().map_err(task_runtime_on_transact);
        complete(dispatch, result, data, reply)
    }
}

fn task_runtime_on_transact(failure: CallbackFailure) -> CallbackFailure {
    let Some(readout) = native_throwable_sdk::borrowed_readout(&failure) else { return failure; };
    if !readout.operations.runtime_exception || readout.operations.java_error { return failure; }
    if native_throwable_sdk::catch_membership(&failure) == Some(native_throwable_sdk::CatchMembership::Security) {
        return failure;
    }
    let caller = native_framework::native_binder_process::BinderTransactionContext::capture();
    let message = format!("TaskOrganizerController onTransact aborts UID:{} PID:{}",
        caller.calling_uid(), caller.calling_pid()).to_utf16_vec();
    let tag = "ActivityTaskManager".to_utf16_vec();
    match unsafe { native_framework::native_log_output::write_exception_utf16(
        native_framework::native_log_output::SYSTEM, 5, &tag, &message, readout) } {
        Ok(_) => failure,
        Err(error) => native_framework::native_log_output::LogPrintFailure::into_callback_failure(error),
    }
}

pub(super) fn window_binder(owner: Weak<WindowOrganizerController>) -> SpIBinder {
    Binder::new(WindowBinder { owner }).as_binder()
}
pub(super) fn display_area_binder(owner: Weak<super::display_area_organizer::ActivityTaskDisplayAreaOrganizerController>) -> SpIBinder {
    Binder::new(DisplayAreaBinder { owner }).as_binder()
}
pub(super) fn task_fragment_binder(owner: Weak<ActivityTaskFragmentOrganizerController>) -> SpIBinder {
    Binder::new(TaskFragmentBinder { owner }).as_binder()
}
pub(super) fn task_binder(owner: Weak<TaskOrganizerController>) -> SpIBinder {
    Binder::new(TaskBinder { owner }).as_binder()
}
pub(super) fn matches_class(context: *mut c_void) -> bool {
    context == WindowBinder::get_class().as_raw().cast_mut()
        || context == TaskFragmentBinder::get_class().as_raw().cast_mut()
        || context == TaskBinder::get_class().as_raw().cast_mut()
        || context == DisplayAreaBinder::get_class().as_raw().cast_mut()
        || context == MetricsBinder::get_class().as_raw().cast_mut()
}
pub(super) fn endpoint(context: *mut c_void, code: TransactionCode) -> Option<Endpoint> {
    let ordinal = code.wrapping_sub(FIRST_CALL_TRANSACTION);
    let (binder_class, method_name, trace_name) = if context == WindowBinder::get_class().as_raw().cast_mut() {
        match ordinal {
            0 => ("com.android.server.wm.WindowOrganizerController", "applyTransaction",
                "AIDL::java::IWindowOrganizerController::applyTransaction::server"),
            1 => ("com.android.server.wm.WindowOrganizerController", "applySyncTransaction",
                "AIDL::java::IWindowOrganizerController::applySyncTransaction::server"),
            2 => ("com.android.server.wm.WindowOrganizerController", "startNewTransition",
                "AIDL::java::IWindowOrganizerController::startNewTransition::server"),
            3 => ("com.android.server.wm.WindowOrganizerController", "startTransition",
                "AIDL::java::IWindowOrganizerController::startTransition::server"),
            5 => ("com.android.server.wm.WindowOrganizerController", "finishTransition",
                "AIDL::java::IWindowOrganizerController::finishTransition::server"),
            9 => ("com.android.server.wm.WindowOrganizerController", "registerTransitionPlayer",
                "AIDL::java::IWindowOrganizerController::registerTransitionPlayer::server"),
            10 => ("com.android.server.wm.WindowOrganizerController", "getTransitionMetricsReporter",
                "AIDL::java::IWindowOrganizerController::getTransitionMetricsReporter::server"),
            11 => ("com.android.server.wm.WindowOrganizerController", "getApplyToken",
                "AIDL::java::IWindowOrganizerController::getApplyToken::server"),
            7 => ("com.android.server.wm.WindowOrganizerController", "getDisplayAreaOrganizerController",
                "AIDL::java::IWindowOrganizerController::getDisplayAreaOrganizerController::server"),
            6 => ("com.android.server.wm.WindowOrganizerController", "getTaskOrganizerController",
                "AIDL::java::IWindowOrganizerController::getTaskOrganizerController::server"),
            8 => ("com.android.server.wm.WindowOrganizerController", "getTaskFragmentOrganizerController",
                "AIDL::java::IWindowOrganizerController::getTaskFragmentOrganizerController::server"),
            _ => return None,
        }
    } else if context == MetricsBinder::get_class().as_raw().cast_mut() {
        if ordinal != 0 { return None; }
        ("com.android.server.wm.TransitionController$TransitionMetricsReporter", "reportAnimationStart",
            "AIDL::java::ITransitionMetricsReporter::reportAnimationStart::server")
    } else if context == DisplayAreaBinder::get_class().as_raw().cast_mut() {
        match ordinal {
            0 => ("com.android.server.wm.DisplayAreaOrganizerController", "registerOrganizer",
                "AIDL::java::IDisplayAreaOrganizerController::registerOrganizer::server"),
            1 => ("com.android.server.wm.DisplayAreaOrganizerController", "unregisterOrganizer",
                "AIDL::java::IDisplayAreaOrganizerController::unregisterOrganizer::server"),
            _ => return None,
        }
    } else if context == TaskFragmentBinder::get_class().as_raw().cast_mut() {
        match ordinal {
            0 => ("com.android.server.wm.TaskFragmentOrganizerController", "registerOrganizer",
                "AIDL::java::ITaskFragmentOrganizerController::registerOrganizer::server"),
            1 => ("com.android.server.wm.TaskFragmentOrganizerController", "unregisterOrganizer",
                "AIDL::java::ITaskFragmentOrganizerController::unregisterOrganizer::server"),
            _ => return None,
        }
    } else if context == TaskBinder::get_class().as_raw().cast_mut() {
        match ordinal {
            0 => ("com.android.server.wm.TaskOrganizerController", "registerTaskOrganizer",
                "AIDL::java::ITaskOrganizerController::registerTaskOrganizer::server"),
            1 => ("com.android.server.wm.TaskOrganizerController", "unregisterTaskOrganizer",
                "AIDL::java::ITaskOrganizerController::unregisterTaskOrganizer::server"),
            2 => ("com.android.server.wm.TaskOrganizerController", "createRootTask",
                "AIDL::java::ITaskOrganizerController::createRootTask::server"),
            _ => return None,
        }
    } else { return None; };
    Some(Endpoint { binder_class, method_name, transaction_code: code as i32, trace_name: Some(trace_name) })
}
fn retired() -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::NotConnected,
        "ATMS organizer Binder's original controller retired"))
}
fn complete(mut dispatch: Transaction, result: Result<(), CallbackFailure>, data: &BorrowedParcel<'_>,
    reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    if let Err(failure) = result {
        let original = failure_sdk::callback_failure_local_exception(failure.clone());
        match dispatch.report_original_oneway_exception(&original, false) {
            Some(true) => { dispatch.finish(data, reply); return Ok(()); },
            Some(false) => return Err(StatusCode::UNKNOWN_TRANSACTION),
            None => {}
        }
        let completed = unsafe { recovery::recover_original_sync_failure(
            dispatch.platform_session(), failure, reply) };
        let completed = match completed {
            Ok(value) => Ok(value),
            Err(failure) => unsafe { recovery::escape_original_sync_failure(dispatch.platform_session(), failure) },
        };
        match completed {
            Ok(OriginalSyncReply::Written) => {},
            Ok(OriginalSyncReply::Escaped(status)) => return Err(status),
            Err(_) => return Err(StatusCode::INVALID_OPERATION),
        }
    }
    dispatch.finish(data, reply);
    Ok(())
}

impl Remotable for WindowBinder {
    fn get_descriptor() -> &'static str { "android.window.IWindowOrganizerController" }
    fn on_dump(&self, file: &std::fs::File, args: &[&std::ffi::CStr]) -> Result<(), StatusCode> {
        // Original WindowOrganizerController has no Binder.dump override.
        Interface::dump(self, file, args)
    }
    fn get_class() -> InterfaceClass {
        static INIT: Once = Once::new();
        static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe {
            let class = InterfaceClass::new::<Binder<Self>>();
            native_framework::native_framework_binder_dispatch_client::install_header_hooks_with_class_context(
                class, super::binder_service::before_header);
            CLASS = Some(class);
        });
        unsafe { CLASS.expect("original WindowOrganizerController Binder class initialized") }
    }
    fn on_transact(&self, code: TransactionCode, data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>)
        -> Result<(), StatusCode> {
        let Some(entry) = endpoint(Self::get_class().as_raw().cast_mut(), code) else {
            return Err(StatusCode::UNKNOWN_TRANSACTION);
        };
        let dispatch = Transaction::enter(entry)?;
        if unsafe { native_framework_binder_dispatch_mode(dispatch.platform_session()) } == 0 {
            return Err(StatusCode::INVALID_OPERATION);
        }
        let result = (|| {
            let owner = self.owner.upgrade().ok_or_else(retired)?;
            if code == FIRST_CALL_TRANSACTION {
                let transaction = if native_framework::native_binder_death::proxy::read_int(data) != 0 {
                    Some(native_framework::native_window_container_transaction::WindowContainerTransaction::read_from_parcel(data)?)
                } else {
                    None
                };
                native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                native_framework::native_activity_task_manager_framework::window_organizer::LocalWindowOrganizerController::
                    apply_transaction(&*owner, transaction)?;
                return reply.write(&Status::ok()).map_err(Status::from).map_err(failure_sdk::status_to_callback_failure);
            }
            if code == FIRST_CALL_TRANSACTION + 1 {
                let transaction = if native_framework::native_binder_death::proxy::read_int(data) != 0 {
                    Some(native_framework::native_window_container_transaction::WindowContainerTransaction::read_from_parcel(data)?)
                } else { None };
                let callback = native_framework::native_activity_task_manager_framework::activity_client::read_strong_binder_value(data);
                native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                let id = native_framework::native_activity_task_manager_framework::window_organizer::LocalWindowOrganizerController::
                    apply_sync_transaction(&*owner, transaction, callback.as_ref())?;
                reply.write(&Status::ok()).map_err(Status::from).map_err(failure_sdk::status_to_callback_failure)?;
                return reply.write(&id).map_err(Status::from).map_err(failure_sdk::status_to_callback_failure);
            }
            if code == FIRST_CALL_TRANSACTION + 9 {
                let player = native_framework::native_activity_task_manager_framework::activity_client::read_strong_binder_value(data);
                native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                native_framework::native_activity_task_manager_framework::window_organizer::LocalWindowOrganizerController::
                    register_transition_player(&*owner, player.as_ref())?;
                return reply.write(&Status::ok()).map_err(Status::from).map_err(failure_sdk::status_to_callback_failure);
            }
            if code == FIRST_CALL_TRANSACTION + 2 {
                let transition_type = native_framework::native_binder_death::proxy::read_int(data);
                let transaction = if native_framework::native_binder_death::proxy::read_int(data) != 0 {
                    Some(native_framework::native_window_container_transaction::WindowContainerTransaction::read_from_parcel(data)?)
                } else {
                    None
                };
                native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                let token = owner.start_new_transition_original(transition_type, transaction)?;
                reply.write(&Status::ok()).map_err(Status::from).map_err(failure_sdk::status_to_callback_failure)?;
                return failure_sdk::write_strong_binder(reply, token.as_ref());
            }
            if code == FIRST_CALL_TRANSACTION + 3 || code == FIRST_CALL_TRANSACTION + 5 {
                use native_framework::native_activity_task_manager_framework::activity_client::read_strong_binder_value;
                let token = read_strong_binder_value(data);
                let transaction = if native_framework::native_binder_death::proxy::read_int(data) != 0 {
                    Some(native_framework::native_window_container_transaction::WindowContainerTransaction::read_from_parcel(data)?)
                } else {
                    None
                };
                if code == FIRST_CALL_TRANSACTION + 3 {
                    native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                    owner.start_transition_original(token.as_ref(), transaction)?;
                    return reply.write(&Status::ok()).map_err(Status::from).map_err(failure_sdk::status_to_callback_failure);
                }
                let callback = read_strong_binder_value(data);
                native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                let id = owner.finish_transition_original(token.as_ref(), transaction, callback.as_ref())?;
                reply.write(&Status::ok()).map_err(Status::from).map_err(failure_sdk::status_to_callback_failure)?;
                return reply.write(&id).map_err(Status::from).map_err(failure_sdk::status_to_callback_failure);
            }
            if code == FIRST_CALL_TRANSACTION + 10 || code == FIRST_CALL_TRANSACTION + 11 {
                // No-argument generated transactions have no enforceNoDataAvail.
                use native_framework::native_activity_task_manager_framework::window_organizer::LocalWindowOrganizerController;
                let binder = if code == FIRST_CALL_TRANSACTION + 10 {
                    owner.transition_metrics_reporter()?
                } else { owner.apply_token()? };
                reply.write(&Status::ok()).map_err(Status::from).map_err(failure_sdk::status_to_callback_failure)?;
                return failure_sdk::write_strong_binder(reply, binder.as_ref());
            }
            // The three original organizer getters also have no arguments/no EOF check.
            let binder = if code == FIRST_CALL_TRANSACTION + 6 {
                owner.task_organizer_controller().binder()
            } else if code == FIRST_CALL_TRANSACTION + 7 {
                owner.display_area_organizer_controller().binder()
            } else { owner.task_fragment_organizer_controller().binder() };
            reply.write(&Status::ok()).map_err(Status::from).map_err(failure_sdk::status_to_callback_failure)?;
            failure_sdk::write_strong_binder(reply, Some(&binder))
        })();
        complete(dispatch, result, data, reply)
    }
}
impl Remotable for TaskFragmentBinder {
    fn get_descriptor() -> &'static str { "android.window.ITaskFragmentOrganizerController" }
    fn on_dump(&self, file: &std::fs::File, args: &[&std::ffi::CStr]) -> Result<(), StatusCode> {
        // Original TaskFragmentOrganizerController inherits the same Binder default.
        Interface::dump(self, file, args)
    }
    fn get_class() -> InterfaceClass {
        static INIT: Once = Once::new();
        static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe {
            let class = InterfaceClass::new::<Binder<Self>>();
            native_framework::native_framework_binder_dispatch_client::install_header_hooks_with_class_context(
                class, super::binder_service::before_header);
            CLASS = Some(class);
        });
        unsafe { CLASS.expect("original TaskFragmentOrganizerController Binder class initialized") }
    }
    fn on_transact(&self, code: TransactionCode, data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>)
        -> Result<(), StatusCode> {
        let Some(entry) = endpoint(Self::get_class().as_raw().cast_mut(), code) else {
            return Err(StatusCode::UNKNOWN_TRANSACTION);
        };
        let dispatch = Transaction::enter(entry)?;
        if unsafe { native_framework_binder_dispatch_mode(dispatch.platform_session()) } == 0 {
            return Err(StatusCode::INVALID_OPERATION);
        }
        let result = (|| {
            let organizer = native_framework::native_activity_task_manager_framework::activity_client::
                read_strong_binder_value(data);
            native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
            let owner = self.owner.upgrade().ok_or_else(retired)?;
            if code == FIRST_CALL_TRANSACTION { owner.register_organizer(organizer.as_ref())?; }
            else { owner.unregister_organizer(organizer.as_ref())?; }
            reply.write(&Status::ok()).map_err(Status::from).map_err(failure_sdk::status_to_callback_failure)
        })();
        complete(dispatch, result, data, reply)
    }
}
