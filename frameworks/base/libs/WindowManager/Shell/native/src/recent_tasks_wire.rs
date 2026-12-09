// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The IRecentTasks AIDL wire and the two Shell Parcelable values on its reply.
//! Task contents use the Framework creator. No task list or connections live here.
use binder::binder_impl::{BorrowedParcel, FIRST_CALL_TRANSACTION, FLAG_ONEWAY};
use binder::unstable_api::{AsNative, new_spibinder};
use binder::SpIBinder;
use native_activity_task_manager_sdk::RecentTaskInfo;
use native_binder_failure_sdk::{BinderTransactionFailure, write_int};
use native_handler_runtime::CallbackFailure;
use native_task_organizer_sdk::TaskInfo;

/// Interface token declared by the original AIDL.
pub const DESCRIPTOR: &str = "com.android.wm.shell.recents.IRecentTasks";
/// Explicit AIDL index for listener registration.
pub const REGISTER_LISTENER: u32 = FIRST_CALL_TRANSACTION + 1;
/// Explicit AIDL index for listener removal.
pub const UNREGISTER_LISTENER: u32 = FIRST_CALL_TRANSACTION + 2;
/// Explicit AIDL transaction index for the synchronous query.
pub const GET_RECENT_TASKS: u32 = FIRST_CALL_TRANSACTION + 3;
/// Explicit AIDL transaction index for the live running-task array.
pub const GET_RUNNING_TASKS: u32 = FIRST_CALL_TRANSACTION + 4;
/// Original one-way entry to start an Overview transition.
pub const START_RECENTS_TRANSITION: u32 = FIRST_CALL_TRANSACTION + 5;

/// Interface token declared by the original one-way listener AIDL.
pub const LISTENER_DESCRIPTOR: &str = "com.android.wm.shell.recents.IRecentTasksListener";
/// Notify that the recent-task list changed.
pub const ON_RECENT_TASKS_CHANGED: u32 = FIRST_CALL_TRANSACTION;
/// Notify that a running task appeared.
pub const ON_RUNNING_TASK_APPEARED: u32 = FIRST_CALL_TRANSACTION + 1;
/// Notify that a running task vanished.
pub const ON_RUNNING_TASK_VANISHED: u32 = FIRST_CALL_TRANSACTION + 2;

const TYPE_SINGLE: i32 = 1;
const TYPE_SPLIT: i32 = 2;
const TYPE_FREEFORM: i32 = 3;

/// GroupedRecentTaskInfo's ordered task members, split geometry and type.
#[derive(Clone)]
pub struct GroupedRecentTaskInfo {
    /// Ordered typed array from the original Parcelable.
    pub tasks: Option<Vec<Option<RecentTaskInfo>>>,
    /// The Shell-owned geometry of the two members, when available.
    pub split_bounds: Option<std::sync::Arc<SplitBounds>>,
    /// Original single, split or freeform discriminator.
    pub group_type: i32,
}

impl GroupedRecentTaskInfo {
    /// Wrap one ordinary task.
    pub fn single(task: RecentTaskInfo) -> Self {
        Self { tasks: Some(vec![Some(task)]), split_bounds: None, group_type: TYPE_SINGLE }
    }

    /// Wrap a pair in recency order, sharing its original bounds.
    pub fn split(first: RecentTaskInfo, second: RecentTaskInfo,
        split_bounds: Option<std::sync::Arc<SplitBounds>>) -> Self {
        Self { tasks: Some(vec![Some(first), Some(second)]), split_bounds, group_type: TYPE_SPLIT }
    }

    /// Wrap the original DesktopModeTaskRepository's active task subset.
    pub fn freeform(tasks: Vec<RecentTaskInfo>) -> Self {
        Self { tasks: Some(tasks.into_iter().map(Some).collect()),
            split_bounds: None, group_type: TYPE_FREEFORM }
    }

    fn read(parcel: &BorrowedParcel<'_>) -> Result<Self, CallbackFailure> {
        let tasks = read_array(parcel, RecentTaskInfo::read)?;
        let split_bounds = (read_int(parcel) != 0)
            .then(|| std::sync::Arc::new(SplitBounds::read(parcel)));
        let group_type = read_int(parcel);
        Ok(Self { tasks, split_bounds, group_type })
    }

    fn write(&self, parcel: &mut BorrowedParcel<'_>, flags: i32) -> Result<(), CallbackFailure> {
        write_array(parcel, self.tasks.as_deref(), |task, parcel| task.write(parcel, flags))?;
        write_int(parcel, i32::from(self.split_bounds.is_some()))?;
        if let Some(bounds) = &self.split_bounds {
            bounds.write(parcel)?;
        }
        write_int(parcel, self.group_type)
    }
}

/// Original SplitBounds Parcelable. Rects have typed-object markers, including null.
#[derive(Clone)]
pub struct SplitBounds {
    /// Left or top task rectangle.
    pub left_top: Option<[i32; 4]>,
    /// Right or bottom task rectangle.
    pub right_bottom: Option<[i32; 4]>,
    /// Actual gap between the two task windows.
    pub divider: Option<[i32; 4]>,
    /// Height of the top task relative to the combined height.
    pub top_task_percent: f32,
    /// Width of the left task relative to the combined width.
    pub left_task_percent: f32,
    /// Orientation recorded when the two tasks were grouped.
    pub apps_stacked_vertically: bool,
    /// Task ID occupying the left or top rectangle.
    pub left_top_task_id: i32,
    /// Task ID occupying the right or bottom rectangle.
    pub right_bottom_task_id: i32,
    /// Divider width relative to the combined width.
    pub divider_width_percent: f32,
    /// Divider height relative to the combined height.
    pub divider_height_percent: f32,
}

impl SplitBounds {
    /// Geometry of the actual top-left and bottom-right split windows.
    pub fn from_stages(left_top: [i32; 4], right_bottom: [i32; 4], left_top_task_id: i32,
        right_bottom_task_id: i32) -> Self {
        let [left, top, right, bottom] = left_top;
        let [second_left, second_top, second_right, second_bottom] = right_bottom;
        let vertical = second_top > top;
        let divider = if vertical {
            [left, bottom, right, second_top]
        } else {
            [right, top, second_left, bottom]
        };
        let total_width = second_right.wrapping_sub(left) as f32;
        let total_height = second_bottom.wrapping_sub(top) as f32;
        Self {
            left_top: Some(left_top),
            right_bottom: Some(right_bottom),
            divider: Some(divider),
            top_task_percent: bottom.wrapping_sub(top) as f32 / total_height,
            left_task_percent: right.wrapping_sub(left) as f32 / total_width,
            apps_stacked_vertically: vertical,
            left_top_task_id,
            right_bottom_task_id,
            divider_width_percent: divider[2].wrapping_sub(divider[0]) as f32 / total_width,
            divider_height_percent: divider[3].wrapping_sub(divider[1]) as f32 / total_height,
        }
    }
    fn read(parcel: &BorrowedParcel<'_>) -> Self {
        Self {
            left_top: read_rect(parcel),
            right_bottom: read_rect(parcel),
            divider: read_rect(parcel),
            top_task_percent: f32::from_bits(read_int(parcel) as u32),
            left_task_percent: f32::from_bits(read_int(parcel) as u32),
            apps_stacked_vertically: read_int(parcel) != 0,
            left_top_task_id: read_int(parcel),
            right_bottom_task_id: read_int(parcel),
            // Android 14 SplitBounds CREATOR reads these two slots as ints.
            divider_width_percent: read_int(parcel) as f32,
            divider_height_percent: read_int(parcel) as f32,
        }
    }

    fn write(&self, parcel: &mut BorrowedParcel<'_>) -> Result<(), CallbackFailure> {
        for rect in [self.left_top, self.right_bottom, self.divider] {
            write_int(parcel, i32::from(rect.is_some()))?;
            if let Some(rect) = rect {
                for coordinate in rect {
                    write_int(parcel, coordinate)?;
                }
            }
        }
        write_int(parcel, self.top_task_percent.to_bits() as i32)?;
        write_int(parcel, self.left_task_percent.to_bits() as i32)?;
        write_int(parcel, i32::from(self.apps_stacked_vertically))?;
        write_int(parcel, self.left_top_task_id)?;
        write_int(parcel, self.right_bottom_task_id)?;
        write_int(parcel, self.divider_width_percent.to_bits() as i32)?;
        write_int(parcel, self.divider_height_percent.to_bits() as i32)
    }
}

impl PartialEq for SplitBounds {
    fn eq(&self, other: &Self) -> bool {
        self.left_top == other.left_top && self.right_bottom == other.right_bottom
            && self.left_top_task_id == other.left_top_task_id
            && self.right_bottom_task_id == other.right_bottom_task_id
    }
}

impl std::fmt::Display for SplitBounds {
    fn fmt(&self, writer: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        fn rect(bounds: Option<[i32; 4]>) -> String {
            bounds.map_or_else(|| "null".into(), |[left, top, right, bottom]|
                format!("Rect({left}, {top} - {right}, {bottom})"))
        }
        write!(writer, "LeftTop: {}, taskId: {}\nRightBottom: {}, taskId: {} \nDivider: {}\nAppsVertical? {}",
            rect(self.left_top), self.left_top_task_id, rect(self.right_bottom), self.right_bottom_task_id,
            rect(self.divider), self.apps_stacked_vertically)
    }
}

fn read_rect(parcel: &BorrowedParcel<'_>) -> Option<[i32; 4]> {
    (read_int(parcel) != 0).then(|| std::array::from_fn(|_| read_int(parcel)))
}

/// Parcel.readInt, including the original value-returning short-read behavior.
pub fn read_int(parcel: &BorrowedParcel<'_>) -> i32 {
    parcel.read::<i32>().unwrap_or_default()
}

fn read_array<T>(parcel: &BorrowedParcel<'_>,
    read: impl Fn(&BorrowedParcel<'_>) -> Result<T, CallbackFailure>)
    -> Result<Option<Vec<Option<T>>>, CallbackFailure> {
    read_typed_array(parcel, |parcel| {
        let present = parcel.read::<i32>().map_err(|status| native_binder_failure_sdk::status_to_callback_failure(status.into()))?;
        (present != 0).then(|| read(parcel)).transpose()
    })
}

fn read_typed_array<T>(parcel: &BorrowedParcel<'_>,
    read: impl Fn(&BorrowedParcel<'_>) -> Result<Option<T>, CallbackFailure>)
    -> Result<Option<Vec<Option<T>>>, CallbackFailure> {
    let count = parcel.read::<i32>().map_err(|status| native_binder_failure_sdk::status_to_callback_failure(status.into()))?;
    if count < 0 {
        return Ok(None);
    }
    let mut entries = Vec::new();
    for _ in 0..count {
        let entry = read(parcel)?;
        entries.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        entries.push(entry);
    }
    Ok(Some(entries))
}

fn write_array<T>(parcel: &mut BorrowedParcel<'_>, values: Option<&[Option<T>]>,
    write: impl Fn(&T, &mut BorrowedParcel<'_>) -> Result<(), CallbackFailure>)
    -> Result<(), CallbackFailure> {
    let Some(values) = values else {
        return write_int(parcel, -1);
    };
    let count = i32::try_from(values.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    write_int(parcel, count)?;
    for value in values {
        write_int(parcel, i32::from(value.is_some()))?;
        if let Some(value) = value {
            write(value, parcel)?;
        }
    }
    Ok(())
}

/// AIDL return-value flags apply to all contained Framework task snapshots.
pub fn write_recent_task_reply(parcel: &mut BorrowedParcel<'_>,
    groups: Option<&[Option<GroupedRecentTaskInfo>]>) -> Result<(), CallbackFailure> {
    native_binder_failure_sdk::write_no_exception_status(parcel)
        .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
    write_array(parcel, groups, |group, parcel| group.write(parcel, 1))
}

/// Synchronous query on the actual IRecentTasks Binder from Overview initialization.
pub fn get_recent_tasks(remote: &SpIBinder, maximum: i32, flags: i32, user: i32)
    -> Result<Option<Vec<Option<GroupedRecentTaskInfo>>>, BinderTransactionFailure> {
    let descriptor: Vec<_> = DESCRIPTOR.encode_utf16().collect();
    let reply = native_binder_failure_sdk::transact_with_descriptor(
        remote, &descriptor, GET_RECENT_TASKS, 0, true, |mut parcel| {
            write_int(&mut parcel, maximum)?;
            write_int(&mut parcel, flags)?;
            write_int(&mut parcel, user)
        })?;
    let parcel = reply.parcel.as_ref().ok_or_else(|| BinderTransactionFailure {
        failure: native_throwable_sdk::null_pointer_failure(), remote_exception: false,
    })?.borrowed_ref();
    native_binder_failure_sdk::read_exception(parcel)?;
    read_array(parcel, GroupedRecentTaskInfo::read)
        .map_err(|failure| BinderTransactionFailure { failure, remote_exception: false })
}

/// Original RunningTaskInfo[] result, with the IN/OUT Parcelable flags.
pub fn write_running_task_reply(parcel: &mut BorrowedParcel<'_>,
    tasks: Option<&[Option<TaskInfo>]>) -> Result<(), CallbackFailure> {
    native_binder_failure_sdk::write_no_exception_status(parcel)
        .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
    write_array(parcel, tasks, |task, parcel| task.write_running_task(parcel, 1))
}

/// Synchronous getRunningTasks on the same IRecentTasks external interface.
pub fn get_running_tasks(remote: &SpIBinder, maximum: i32)
    -> Result<Option<Vec<Option<TaskInfo>>>, BinderTransactionFailure> {
    let descriptor: Vec<_> = DESCRIPTOR.encode_utf16().collect();
    let reply = native_binder_failure_sdk::transact_with_descriptor(
        remote, &descriptor, GET_RUNNING_TASKS, 0, true, |mut parcel| {
            write_int(&mut parcel, maximum)
        })?;
    let parcel = reply.parcel.as_ref().ok_or_else(|| BinderTransactionFailure {
        failure: native_throwable_sdk::null_pointer_failure(), remote_exception: false,
    })?.borrowed_ref();
    native_binder_failure_sdk::read_exception(parcel)?;
    read_typed_array(parcel, TaskInfo::read_typed_running_task)
        .map_err(|failure| BinderTransactionFailure { failure, remote_exception: false })
}

/// Read the same nullable strong Binder passed to the two listener transactions.
pub fn read_listener_binder(parcel: &BorrowedParcel<'_>) -> Option<SpIBinder> {
    extern "C" {
        fn native_framework_parcel_read_strong_binder(parcel: *const std::ffi::c_void)
            -> *mut std::ffi::c_void;
    }
    unsafe { new_spibinder(native_framework_parcel_read_strong_binder(parcel.as_native().cast()).cast()) }
}

/// Starts the original Recents transition using the caller's typed input objects.
pub fn start_recents_transition(remote: &SpIBinder,
    pending: Option<&native_pending_intent_sdk::PendingIntent>,
    fill: Option<&native_intent_sdk::Intent>, options: &native_bundle_object_client::Bundle,
    app_thread: &SpIBinder, runner: &SpIBinder) -> Result<(), BinderTransactionFailure> {
    let descriptor: Vec<_> = DESCRIPTOR.encode_utf16().collect();
    native_binder_failure_sdk::transact_with_descriptor(remote, &descriptor, START_RECENTS_TRANSITION,
        FLAG_ONEWAY, false, |mut parcel| {
            write_int(&mut parcel, i32::from(pending.is_some()))?;
            if let Some(pending) = pending { pending.write_to_parcel(&mut parcel)?; }
            write_int(&mut parcel, i32::from(fill.is_some()))?;
            if let Some(fill) = fill { fill.write_to_parcel(&mut parcel)?; }
            write_int(&mut parcel, 1)?;
            native_bundle_object_client::Bundle::write_nullable_typed(&mut parcel, Some(options))?;
            native_binder_failure_sdk::write_strong_binder(&mut parcel, Some(app_thread))?;
            native_binder_failure_sdk::write_strong_binder(&mut parcel, Some(runner))
        }).map(|_| ())
}

/// Send the original one-way listener update to IRecentTasks.
pub fn update_listener(remote: &SpIBinder, listener: Option<&SpIBinder>, register: bool)
    -> Result<(), BinderTransactionFailure> {
    let descriptor: Vec<_> = DESCRIPTOR.encode_utf16().collect();
    let code = if register { REGISTER_LISTENER } else { UNREGISTER_LISTENER };
    native_binder_failure_sdk::transact_with_descriptor(
        remote, &descriptor, code, FLAG_ONEWAY, false, |mut parcel| {
            native_binder_failure_sdk::write_strong_binder(&mut parcel, listener)
        }).map(|_| ())
}

/// Deliver a one-way callback on the registered IRecentTasksListener Binder.
pub fn notify_listener(listener: &SpIBinder, code: u32, info: Option<&TaskInfo>)
    -> Result<(), BinderTransactionFailure> {
    let descriptor: Vec<_> = LISTENER_DESCRIPTOR.encode_utf16().collect();
    native_binder_failure_sdk::transact_with_descriptor(
        listener, &descriptor, code, FLAG_ONEWAY, false, |mut parcel| {
            if code != ON_RECENT_TASKS_CHANGED {
                write_int(&mut parcel, i32::from(info.is_some()))?;
                if let Some(info) = info {
                    info.write_running_task(&mut parcel, 0)?;
                }
            }
            Ok(())
        }).map(|_| ())
}
