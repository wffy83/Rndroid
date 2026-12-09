//! ActivityManager.RecentTaskInfo parcel body. TaskInfo fields retain their
//! existing Framework representation and parcel codec.

#[cfg(native_framework_libcore)]
use crate::native_binder_failure_sdk;
use crate::native_activity_task_manager_framework::{task_info_parcel, task_organizer::RunningTaskInfo, task_organizer_owner};
use binder::binder_impl::BorrowedParcel;
use crate::native_activity_manager_task_values::PersistedTaskSnapshotData;
use native_binder_death::proxy;
use native_binder_failure_sdk::status_to_callback_failure;
use crate::native_graphics_point_client::Point;
use native_handler_runtime::CallbackFailure;
use crate::native_parcel_owner::value::{
    read_typed_parcelable_value, write_typed_parcelable_value, ParcelableCreatorMatch,
    TypedParcelableCreator,
};
use crate::native_parceled_list_slice::ParcelableElement;
use crate::native_rect::Rect;
use std::sync::{Arc, Mutex, PoisonError};

const CLASS: &str = "android.app.ActivityManager$RecentTaskInfo";
/// Original API-34 IActivityTaskManager.getRecentTasks transaction.
pub const TRANSACTION_GET_RECENT_TASKS: u32 = binder::binder_impl::FIRST_CALL_TRANSACTION + 25;

/// A result copied from the real Task owner. Its TaskInfo snapshot, organized
/// children and nullable snapshot geometry all belong to the same result.
pub struct RecentTaskInfo {
    /// Deprecated running task ID. A detached task uses INVALID_TASK_ID.
    pub id: i32,
    /// Deprecated ID that remains valid when the task is detached.
    pub persistent_id: i32,
    /// Common TaskInfo payload.
    pub task: Arc<RunningTaskInfo>,
    /// Original nullable array list with nullable Parcelable members.
    pub children: Option<Vec<Option<Arc<RecentTaskInfo>>>>,
    /// Snapshot metadata copied from the task, retaining its Point/Rect members.
    pub snapshot: PersistedTaskSnapshotData,
}

impl RecentTaskInfo {
    /// Binder's non-null typed ParceledListSlice result. The Framework
    /// retriever owns any tail rows until the receiver reads or drops it.
    pub fn write_list(result: Vec<Arc<Self>>, parcel: &mut BorrowedParcel<'_>)
        -> Result<(), CallbackFailure> {
        write_int(parcel, 1)?;
        crate::native_parceled_list_slice::ParceledListSlice::new(result).write_to_parcel(parcel, 1)
    }

    pub(in crate::native_activity_task_manager_framework) fn read_list(parcel: &BorrowedParcel<'_>) -> Result<Vec<Arc<Self>>, CallbackFailure> {
        if proxy::read_int(parcel) == 0 {
            return Err(native_throwable_sdk::null_pointer_failure());
        }
        crate::native_parceled_list_slice::read_list_from_parcel(parcel)
    }

    /// Original Task.trimIneffectiveInfo on an unpublished snapshot. Copies
    /// ActivityInfo and its ApplicationInfo before redacting either object.
    pub fn trim_ineffective_info(task: &mut RunningTaskInfo, effective_uid: i32, base_uid: i32)
        -> Result<(), CallbackFailure> {
        if let Some(top) = &task.top_activity_info {
            let copy = {
                let info = top.lock().unwrap_or_else(PoisonError::into_inner);
                (info.uid != effective_uid).then(|| info.clone())
            };
            if let Some(mut info) = copy {
                info.application_info = crate::native_application_info_parcel::redact_task_activity_member(
                    &info.application_info)?;
                info.package_name.clear();
                info.class_name.clear();
                info.process_name.clear();
                info.activity_task_affinity = Some(String::new());
                info.activity_parent_activity_name = Some(String::new());
                info.activity_target_activity = Some(String::new());
                info.activity_split_name = Some(String::new());
                info.application_code_path = Some(String::new());
                // These same application-path fields are also present in the
                // native ActivityInfo projection used by local clients.
                info.application_resources.packageName.clear();
                info.application_resources.dataDir = Some(String::new());
                info.application_resources.credentialProtectedDataDir = Some(String::new());
                info.application_resources.deviceProtectedDataDir = Some(String::new());
                info.application_resources.baseResourcePath.clear();
                task.top_activity_info = Some(Arc::new(Mutex::new(info)));
                task.top_activity = Some(crate::native_intent::ComponentName::new("", ""));
            }
        }
        if effective_uid != base_uid {
            task.base_activity = Some(crate::native_intent::ComponentName::new("", ""));
        }
        Ok(())
    }

    /// Original top-level RecentTasks.createRecentTaskInfo result.
    pub fn for_task(
        task: Arc<RunningTaskInfo>,
        children: Vec<Option<Arc<RecentTaskInfo>>>,
        snapshot: &PersistedTaskSnapshotData,
    ) -> Self {
        Self {
            id: if task.is_running { task.task_id } else { -1 },
            persistent_id: task.task_id,
            task,
            children: Some(children),
            snapshot: snapshot.clone(),
        }
    }

    /// The child branch calls fillTaskInfo only. The RecentTaskInfo-specific
    /// fields retain their original constructor values.
    pub fn for_organized_child(task: Arc<RunningTaskInfo>) -> Self {
        Self {
            id: 0,
            persistent_id: 0,
            task,
            children: Some(Vec::new()),
            snapshot: PersistedTaskSnapshotData::default(),
        }
    }

    pub(in crate::native_activity_task_manager_framework) fn read(parcel: &BorrowedParcel<'_>) -> Result<Self, CallbackFailure> {
        let id = proxy::read_int(parcel);
        let persistent_id = proxy::read_int(parcel);
        let child_count = proxy::read_int(parcel);
        let children = if child_count < 0 {
            None
        } else {
            let mut children = Vec::new();
            children.try_reserve_exact(child_count as usize)
                .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            for _ in 0..child_count {
                children.push(read_typed_parcelable_value(parcel, &CHILD_CREATOR)?.map(Arc::new));
            }
            Some(children)
        };
        let task_size = read_geometry(parcel, read_point);
        let content_insets = read_geometry(parcel, |data| Rect {
            left: proxy::read_int(data),
            top: proxy::read_int(data),
            right: proxy::read_int(data),
            bottom: proxy::read_int(data),
        });
        let buffer_size = read_geometry(parcel, read_point);
        let task = task_info_parcel::read_base(parcel, 0)?;
        Ok(Self {
            id,
            persistent_id,
            task,
            children,
            snapshot: PersistedTaskSnapshotData { task_size, content_insets, buffer_size },
        })
    }
}

impl ParcelableElement for RecentTaskInfo {
    fn class_name() -> &'static str { CLASS }

    fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>, flags: i32)
        -> Result<(), CallbackFailure> {
        write_int(parcel, self.id)?;
        write_int(parcel, self.persistent_id)?;
        if let Some(children) = &self.children {
            let size = i32::try_from(children.len())
                .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            write_int(parcel, size)?;
            for child in children {
                // Parcel.writeList writes each value with the ordinary
                // Parcelable flags, independently of the parent flags.
                write_typed_parcelable_value(parcel, child.as_deref(), CLASS, |child, dest| {
                    child.write_to_parcel(dest, 0)
                })?;
            }
        } else {
            write_int(parcel, -1)?;
        }
        write_geometry(parcel, self.snapshot.task_size.as_ref(), write_point)?;
        write_geometry(parcel, self.snapshot.content_insets.as_ref(), |dest, rect| {
            for coordinate in [rect.left, rect.top, rect.right, rect.bottom] {
                write_int(dest, coordinate)?;
            }
            Ok(())
        })?;
        write_geometry(parcel, self.snapshot.buffer_size.as_ref(), write_point)?;
        task_info_parcel::write_base(&self.task, parcel, flags)
    }

    fn read_from_parcel(parcel: &BorrowedParcel<'_>) -> Result<Option<Self>, CallbackFailure> {
        Self::read(parcel).map(Some)
    }
}

const CHILD_CREATOR: TypedParcelableCreator<RecentTaskInfo> = TypedParcelableCreator {
    required_class: CLASS,
    lookup: |name| {
        if name.iter().copied().eq(CLASS.encode_utf16()) {
            ParcelableCreatorMatch::Creator(RecentTaskInfo::read)
        } else {
            ParcelableCreatorMatch::Unimplemented
        }
    },
    object_to_string: |info| task_organizer_owner::format_task_info(&info.task),
};

impl crate::native_activity_task_manager_framework::ActivityTaskManager {
    /// Original ActivityTaskManager.getRecentTasks followed by
    /// ParceledListSlice.getList. Local Binder bypasses parceling.
    pub fn get_recent_tasks(&self, maximum: i32, flags: i32, user: i32)
        -> Result<Vec<Arc<RecentTaskInfo>>, CallbackFailure> {
        let result = if let Some(local) = &self.local {
            unsafe { (local.recent_tasks)(local.context, maximum, flags, user) }
        } else {
            self.get_remote_recent_tasks(maximum, flags, user)
        };
        result.map_err(|original| {
            if native_binder_death::is_remote_callback_failure(&original) {
                native_binder_failure_sdk::rethrow_callback_failure_from_system_server(original)
            } else {
                original
            }
        })
    }

    fn get_remote_recent_tasks(&self, maximum: i32, flags: i32, user: i32)
        -> Result<Vec<Arc<RecentTaskInfo>>, CallbackFailure> {
        let descriptor: Vec<_> = "android.app.IActivityTaskManager".encode_utf16().collect();
        let reply = native_binder_failure_sdk::transact_with_descriptor(
            &self._binder, &descriptor, TRANSACTION_GET_RECENT_TASKS, 0, true, |mut parcel| {
                write_int(&mut parcel, maximum)?;
                write_int(&mut parcel, flags)?;
                write_int(&mut parcel, user)
            }).map_err(|original| original.failure)?;
        let parcel = reply.parcel.as_ref().ok_or_else(|| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::InvalidData,
                "getRecentTasks missing synchronous reply")))?;
        let parcel = parcel.borrowed_ref();
        native_binder_failure_sdk::read_exception(parcel).map_err(|original| original.failure)?;
        RecentTaskInfo::read_list(parcel)
    }
}

fn write_int(parcel: &mut BorrowedParcel<'_>, value: i32) -> Result<(), CallbackFailure> {
    proxy::write_int(parcel, value).map_err(status_to_callback_failure)
}

fn read_geometry<T>(parcel: &BorrowedParcel<'_>, read: impl FnOnce(&BorrowedParcel<'_>) -> T)
    -> Option<Arc<Mutex<T>>> {
    (proxy::read_int(parcel) != 0).then(|| Arc::new(Mutex::new(read(parcel))))
}

fn write_geometry<T: Copy>(
    parcel: &mut BorrowedParcel<'_>, value: Option<&Arc<Mutex<T>>>,
    write: impl FnOnce(&mut BorrowedParcel<'_>, T) -> Result<(), CallbackFailure>,
) -> Result<(), CallbackFailure> {
    write_int(parcel, i32::from(value.is_some()))?;
    if let Some(value) = value {
        let geometry = *value.lock().unwrap_or_else(PoisonError::into_inner);
        write(parcel, geometry)?;
    }
    Ok(())
}

fn read_point(parcel: &BorrowedParcel<'_>) -> Point {
    Point::new(proxy::read_int(parcel), proxy::read_int(parcel))
}

fn write_point(parcel: &mut BorrowedParcel<'_>, point: Point) -> Result<(), CallbackFailure> {
    write_int(parcel, point.x)?;
    write_int(parcel, point.y)
}
