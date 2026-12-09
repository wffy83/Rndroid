// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original TaskOrganizer / ITaskOrganizerController client identities and task callbacks.
//! Authority lives in ATMS's TaskOrganizerController; snapshots and SurfaceControl stay
//! allocated by their original shared Framework owners.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::SpIBinder;
use binder::binder_impl::{BorrowedParcel, FIRST_CALL_TRANSACTION, FLAG_ONEWAY};
use native_binder_failure_sdk::{self as failure_sdk, BinderTransactionFailure};
use native_handler_runtime::CallbackFailure;
use crate::native_surface_control_client::SurfaceControl;
pub use crate::native_activity_task_manager_framework::starting_window_info::StartingWindowInfo;
pub use crate::native_starting_window_removal_info::StartingWindowRemovalInfo;
use std::sync::{Arc, Mutex};

/// Same represented ActivityInfo owner as the WMS Task.getTaskInfo snapshot. The mutex
/// retains the original ActivityRecord.info, not a second Package query/local projection.
pub type RunningTaskInfo = crate::native_activity_manager_task_values::task_info::TaskInfo<
    Mutex<crate::native_package_manager_internal_client::ResolvedActivity>>;

/// Original TaskAppearedInfo carries the actual snapshot and its distinct copied leash.
pub struct TaskAppearedInfo {
    /// Original getTaskInfo reference.
    pub info: Option<Arc<RunningTaskInfo>>,
    /// Original getLeash reference, not a copied layer per reader/getter.
    pub leash: Option<Arc<SurfaceControl>>,
}

/// Real local ITaskOrganizer methods; its Framework Stub applies the original Executor.
pub trait LocalTaskOrganizer: Send + Sync {
    /// Original Object.hashCode of the final same Stub/holder, independent
    /// of weak native BBinder carrier retirement and regeneration.
    fn identity_hash_code(&self) -> i32;
    /// Original onTaskAppeared callback.
    fn on_appeared(&self, info: Option<Arc<RunningTaskInfo>>, leash: Option<Arc<SurfaceControl>>) -> Result<(), CallbackFailure>;
    /// Original onTaskVanished callback.
    fn on_vanished(&self, info: Option<Arc<RunningTaskInfo>>) -> Result<(), CallbackFailure>;
    /// Original onTaskInfoChanged callback.
    fn on_info_changed(&self, info: Option<Arc<RunningTaskInfo>>) -> Result<(), CallbackFailure>;
    /// Original onBackPressedOnTaskRoot callback.
    fn on_root_back_pressed(&self, info: Option<Arc<RunningTaskInfo>>) -> Result<(), CallbackFailure>;
    /// Original addStartingWindow callback.
    fn add_starting_window(&self, info: StartingWindowInfo) -> Result<(), CallbackFailure>;
    /// Original removeStartingWindow callback.
    fn remove_starting_window(&self, info: StartingWindowRemovalInfo) -> Result<(), CallbackFailure>;
}

/// Same actual organizer Binder and its true local interface when Stub.asInterface finds it.
#[derive(Clone)]
pub struct TaskOrganizerReference {
    binder: SpIBinder,
    local: Option<Arc<dyn LocalTaskOrganizer>>,
}
impl TaskOrganizerReference {
    /// Original Stub.asInterface for this retained Binder. Framework local attachment
    /// preserves same-process parameter identity and failures without a Parcel round trip.
    pub fn from_binder(binder: SpIBinder) -> Self {
        let local = crate::native_activity_task_manager_framework::task_organizer_owner::query_local(&binder);
        Self { binder, local }
    }
    /// Original asBinder identity.
    pub fn binder(&self) -> &SpIBinder { &self.binder }
    /// Original local Stub hash or remote BinderProxy hash, from its actual
    /// allocating owner; neither a new capability nor an address guess.
    pub fn identity_hash_code(&self) -> i32 {
        self.local.as_ref().map_or_else(
            || native_binder_death::object_identity_hash_code(&self.binder),
            |local| local.identity_hash_code())
    }
    /// Original generated String.valueOf(asBinder()) diagnostic. A true local
    /// attachment here is issued only by the same resident TaskOrganizer$1 Stub.
    pub fn object_to_string(&self) -> Result<Vec<u16>, CallbackFailure> {
        if let Some(text) = native_binder_death::binder_proxy_object_to_string_utf16(&self.binder) { return Ok(text); }
        if let Some(local) = &self.local {
            return Ok(format!("android.window.TaskOrganizer$1@{:x}",
                local.identity_hash_code() as u32).to_utf16_vec());
        }
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "TaskOrganizer local foreign subclass Object.toString receiver is not paired")))
    }
    /// Original oneway addStartingWindow, ordinal zero.
    pub fn add_starting_window(&self, info: StartingWindowInfo) -> Result<(), CallbackFailure> {
        if let Some(local) = &self.local { return local.add_starting_window(info); }
        send(&self.binder, 0, |parcel| {
            write_int(parcel, 1)?;
            info.write_to_parcel(parcel, 0)
        })
    }
    /// Original oneway removeStartingWindow, ordinal one.
    pub fn remove_starting_window(&self, info: StartingWindowRemovalInfo) -> Result<(), CallbackFailure> {
        if let Some(local) = &self.local { return local.remove_starting_window(info); }
        send(&self.binder, 1, |parcel| {
            write_int(parcel, 1)?;
            info.write_to_parcel(parcel).map_err(failure_sdk::status_to_callback_failure)
        })
    }
    /// Original oneway onTaskAppeared, or immediate local invocation of its same Stub.
    pub fn on_appeared(&self, info: Arc<RunningTaskInfo>, leash: Arc<SurfaceControl>) -> Result<(), CallbackFailure> {
        if let Some(local) = &self.local { return local.on_appeared(Some(info), Some(leash)); }
        send(&self.binder, 4, |parcel| {
            write_info(parcel, &info)?;
            write_int(parcel, 1)?;
            leash.write_to_parcel(parcel, 0)
        })
    }
    /// Original oneway onTaskVanished.
    pub fn on_vanished(&self, info: Arc<RunningTaskInfo>) -> Result<(), CallbackFailure> {
        if let Some(local) = &self.local { return local.on_vanished(Some(info)); }
        send(&self.binder, 5, |parcel| write_info(parcel, &info))
    }
    /// Original oneway onTaskInfoChanged.
    pub fn on_info_changed(&self, info: Arc<RunningTaskInfo>) -> Result<(), CallbackFailure> {
        if let Some(local) = &self.local { return local.on_info_changed(Some(info)); }
        send(&self.binder, 6, |parcel| write_info(parcel, &info))
    }
    /// Original oneway onBackPressedOnTaskRoot.
    pub fn on_root_back_pressed(&self, info: Arc<RunningTaskInfo>) -> Result<(), CallbackFailure> {
        if let Some(local) = &self.local { return local.on_root_back_pressed(Some(info)); }
        send(&self.binder, 7, |parcel| write_info(parcel, &info))
    }
}

/// Original same-process TaskOrganizerController calls, preserving caller identity/permission.
pub trait LocalTaskOrganizerController: Send + Sync {
    /// Actual registered tasks from the live Root/Task hierarchy, not a constructor empty list.
    fn register(&self, organizer: Option<&TaskOrganizerReference>) -> Result<Vec<Arc<TaskAppearedInfo>>, CallbackFailure>;
    /// Original unlink/death-state disposal with this same organizer identity.
    fn unregister(&self, organizer: Option<&TaskOrganizerReference>) -> Result<(), CallbackFailure>;
    /// Original persistent root creation; permission/identity/global lock stay on ATMS.
    fn create_root_task(&self, display_id: i32, windowing_mode: i32, cookie: Option<&SpIBinder>,
        remove_with_organizer: bool) -> Result<(), CallbackFailure>;
}

/// Same actual ITaskOrganizerController Binder returned by WindowOrganizerController.
#[derive(Clone)]
pub struct TaskOrganizerControllerReference {
    binder: SpIBinder,
    local: Option<Arc<dyn LocalTaskOrganizerController>>,
}
impl TaskOrganizerControllerReference {
    /// Constructed by the actual allocating ATMS TaskOrganizerController.
    pub fn local(binder: SpIBinder, owner: Arc<dyn LocalTaskOrganizerController>) -> Self {
        Self { binder, local: Some(owner) }
    }
    pub(in crate::native_activity_task_manager_framework) fn remote(binder: SpIBinder) -> Self { Self { binder, local: None } }
    /// Original ITaskOrganizerController.createRootTask, ordinal two, and Remote-only rethrow.
    pub fn create_root_task(&self, display_id: i32, windowing_mode: i32, cookie: Option<&SpIBinder>,
        remove_with_organizer: bool) -> Result<(), CallbackFailure> {
        let result = if let Some(local) = &self.local {
            local.create_root_task(display_id, windowing_mode, cookie, remove_with_organizer).map_err(local_failure)
        } else {
            crate::native_activity_task_manager_framework::window_organizer::transact(&self.binder, "android.window.ITaskOrganizerController", 2, |parcel| {
                write_int(parcel, display_id)?;
                write_int(parcel, windowing_mode)?;
                native_binder_death::failure::write_strong_binder(parcel, cookie)?;
                write_int(parcel, i32::from(remove_with_organizer))
            }).map(|_| ())
        };
        result.map_err(rethrow_remote)
    }
    /// Original registerTaskOrganizer followed by its actual ParceledListSlice.getList.
    pub fn register(&self, organizer: &TaskOrganizerReference) -> Result<Vec<Arc<TaskAppearedInfo>>, CallbackFailure> {
        let result = if let Some(local) = &self.local {
            local.register(Some(organizer)).map_err(local_failure)
        } else {
            crate::native_activity_task_manager_framework::window_organizer::transact(&self.binder, "android.window.ITaskOrganizerController", 0, |parcel| {
                native_binder_death::failure::write_strong_binder(parcel, Some(organizer.binder()))
            }).and_then(|reply| TaskAppearedInfo::read_list(reply.borrowed_ref()).map_err(local_failure))
        };
        result.map_err(rethrow_remote)
    }
    /// Original unregisterTaskOrganizer and checked RemoteException system-server rethrow.
    pub fn unregister(&self, organizer: &TaskOrganizerReference) -> Result<(), CallbackFailure> {
        let result = if let Some(local) = &self.local {
            local.unregister(Some(organizer)).map_err(local_failure)
        } else {
            crate::native_activity_task_manager_framework::window_organizer::transact(&self.binder, "android.window.ITaskOrganizerController", 1, |parcel| {
                native_binder_death::failure::write_strong_binder(parcel, Some(organizer.binder()))
            }).map(|_| ())
        };
        result.map_err(rethrow_remote)
    }
}
fn write_int(parcel: &mut BorrowedParcel<'_>, value: i32) -> Result<(), CallbackFailure> {
    native_binder_death::proxy::write_int(parcel, value).map_err(failure_sdk::status_to_callback_failure)
}
fn write_info(parcel: &mut BorrowedParcel<'_>, info: &RunningTaskInfo) -> Result<(), CallbackFailure> {
    write_int(parcel, 1)?;
    crate::native_activity_task_manager_framework::task_info_parcel::write(info, parcel, 0)
}
fn send(binder: &SpIBinder, ordinal: u32,
    write: impl FnOnce(&mut BorrowedParcel<'_>) -> Result<(), CallbackFailure>) -> Result<(), CallbackFailure> {
    let descriptor: Vec<u16> = "android.window.ITaskOrganizer".to_utf16_vec();
    failure_sdk::transact_with_descriptor(binder, &descriptor, FIRST_CALL_TRANSACTION + ordinal,
        FLAG_ONEWAY, true, |mut parcel| write(&mut parcel)).map(|_| ()).map_err(|error| error.failure)
}
fn local_failure(failure: CallbackFailure) -> BinderTransactionFailure {
    BinderTransactionFailure { remote_exception: native_binder_death::is_remote_callback_failure(&failure), failure }
}
fn rethrow_remote(error: BinderTransactionFailure) -> CallbackFailure {
    if error.remote_exception { failure_sdk::rethrow_callback_failure_from_system_server(error.failure) }
    else { error.failure }
}
impl crate::native_parceled_list_slice::ParcelableElement for TaskAppearedInfo {
    fn class_name() -> &'static str { "android.window.TaskAppearedInfo" }
    fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>, flags: i32) -> Result<(), CallbackFailure> {
        write_int(parcel, i32::from(self.info.is_some()))?;
        if let Some(info) = &self.info { crate::native_activity_task_manager_framework::task_info_parcel::write(info, parcel, flags)?; }
        write_int(parcel, i32::from(self.leash.is_some()))?;
        if let Some(leash) = &self.leash { leash.write_to_parcel(parcel, flags)?; }
        Ok(())
    }
    fn read_from_parcel(parcel: &BorrowedParcel<'_>) -> Result<Option<Self>, CallbackFailure> {
        let info = crate::native_activity_task_manager_framework::task_info_parcel::read_typed(parcel)?;
        let leash = if native_binder_death::proxy::read_int(parcel) != 0 {
            let leash = SurfaceControl::new_uninitialized(); leash.read_from_parcel(Some(parcel))?; Some(leash)
        } else { None };
        // Constructor/read keeps nullable fields; the actual consumer dereferences them
        // at its original call site, not in Binder decoding or list construction.
        Ok(Some(Self { info, leash }))
    }
}
impl TaskAppearedInfo {
    /// Original typed ParceledListSlice result, including the one-shot/chunk/retriever owner.
    pub fn write_list(list: Vec<Arc<Self>>, parcel: &mut BorrowedParcel<'_>) -> Result<(), CallbackFailure> {
        write_int(parcel, 1)?;
        crate::native_parceled_list_slice::ParceledListSlice::new(list).write_to_parcel(parcel, 1)
    }
    fn read_list(parcel: &BorrowedParcel<'_>) -> Result<Vec<Arc<Self>>, CallbackFailure> {
        if native_binder_death::proxy::read_int(parcel) == 0 { return Err(native_throwable_sdk::null_pointer_failure()); }
        crate::native_parceled_list_slice::read_list_from_parcel(parcel)
    }
}
