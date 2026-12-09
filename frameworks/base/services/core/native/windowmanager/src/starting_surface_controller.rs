// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! StartingSurfaceController: constructor, splash-screen surface creation through the
//! ATMS TaskOrganizerController, and StartingSurface removal. Snapshot surfaces and
//! deferred startActivities records are not paired.

use crate::window_manager::splash_screen_exception_list::SplashScreenExceptionList;
use crate::window_manager::wms_instance::WindowManagerService;
use crate::window_manager::activity_record::ActivityRecord;
use native_device_config_system_server::SystemServerDeviceConfig;
use native_framework::native_handler_runtime::{CallbackFailure, HandlerExecutor};
use std::error::Error;
use std::sync::{Arc, Mutex, Weak};

/// The original distinct WMS-owned controller and its DeviceConfig list.
#[allow(dead_code)]
pub(in crate::window_manager) struct StartingSurfaceController {
    service: Weak<WindowManagerService>,
    splash_screen_exceptions: Arc<SplashScreenExceptionList>,
    init_process_running: bool,
    init_new_task: bool,
    init_task_switch: bool,
    deferring_add_start_activities: Mutex<Vec<()>>,
    deferring_add_starting_window: bool,
}

/// Original ALLOW_COPY_SOLID_COLOR_VIEW ChangeId.
const ALLOW_COPY_SOLID_COLOR_VIEW: i64 = 205_907_456;

/// Original makeStartingWindowTypeParameter. The flags tuple is newTask, taskSwitch,
/// processRunning, allowTaskSnapshot, activityCreated, isSolidColor, useLegacy, activityDrawn.
pub(in crate::window_manager) fn make_starting_window_type_parameter(
    (new_task, task_switch, process_running, allow_snapshot, activity_created, solid, legacy, drawn):
        (bool, bool, bool, bool, bool, bool, bool, bool),
    window_type: i32, package: &str, user_id: i32) -> Result<i32, CallbackFailure> {
    use native_framework::native_activity_task_manager_framework::starting_window_info::*;
    let mut parameter = 0;
    if new_task { parameter |= TYPE_PARAMETER_NEW_TASK; }
    if task_switch { parameter |= TYPE_PARAMETER_TASK_SWITCH; }
    if process_running { parameter |= TYPE_PARAMETER_PROCESS_RUNNING; }
    if allow_snapshot { parameter |= TYPE_PARAMETER_ALLOW_TASK_SNAPSHOT; }
    if activity_created || window_type == STARTING_WINDOW_TYPE_SNAPSHOT {
        parameter |= TYPE_PARAMETER_ACTIVITY_CREATED;
    }
    if solid { parameter |= TYPE_PARAMETER_USE_SOLID_COLOR_SPLASH_SCREEN; }
    if legacy { parameter |= TYPE_PARAMETER_LEGACY_SPLASH_SCREEN; }
    if drawn { parameter |= TYPE_PARAMETER_ACTIVITY_DRAWN; }
    if window_type == STARTING_WINDOW_TYPE_SPLASH_SCREEN
        && native_framework::native_compat_changes_client::is_change_enabled_by_package(
            ALLOW_COPY_SOLID_COLOR_VIEW, package, user_id)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)? {
        parameter |= TYPE_PARAMETER_ALLOW_HANDLE_SOLID_COLOR_SCREEN;
    }
    Ok(parameter)
}

/// Original final inner StartingSurface. The Task edge is non-owning: a released
/// Task has no root, which is the original removeStartingWindow early return.
pub(in crate::window_manager) struct StartingSurface {
    service: Weak<WindowManagerService>,
    task: Weak<crate::window_manager::task::Task>,
}

impl StartingSurface {
    /// Original remove(animate): TaskOrganizerController.removeStartingWindow under the
    /// global lock. Callers do not hold the window manager lock.
    pub(in crate::window_manager) fn remove(&self, animate: bool) -> Result<(), CallbackFailure> {
        let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let global = service.global_lock_for_animator()?;
        global.with_lock(|| {
            let Some(task) = self.task.upgrade() else { return Ok(()); };
            task.remove_starting_window_for_organizer(animate)
        })
    }
}

impl StartingSurfaceController {
    /// Original isExceptionApp.
    pub(in crate::window_manager) fn is_exception_app(&self, package: &str, target_sdk: i32) -> Result<bool, CallbackFailure> {
        self.splash_screen_exceptions.is_exception(package, target_sdk)
    }

    /// Original createSplashScreenStartingSurface.
    pub(in crate::window_manager) fn create_splash_screen_starting_surface(&self, activity: &Arc<ActivityRecord>,
        theme: i32) -> Result<Option<Arc<StartingSurface>>, CallbackFailure> {
        let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let global = service.global_lock_for_animator()?;
        global.with_lock(|| {
            let task = activity.task_for_info().map_err(|error| CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Other, error)))?;
            let Some(task) = task else { return Ok(None); };
            if task.add_starting_window_for_organizer(activity, theme)? {
                return Ok(Some(Arc::new(StartingSurface { service: self.service.clone(),
                    task: Arc::downgrade(&task) })));
            }
            Ok(None)
        })
    }

    /// Original non-deferred Home start. Batch startActivities' deferral producer
    /// is separate; read its actual field instead of replacing it by a constant.
    pub(in crate::window_manager) fn show_starting_window(&self, target: &Arc<ActivityRecord>,
        previous: Option<&Arc<ActivityRecord>>, new_task: bool, task_switch: bool,
        source: Option<&Arc<ActivityRecord>>) -> Result<(), CallbackFailure> {
        if self.deferring_add_starting_window {
            return Err(crate::window_manager::display_area::ordering_failure(
                "StartingSurfaceController deferred startActivities record receiver is not paired"));
        }
        target.show_starting_window_for_home_start(previous, new_task, task_switch, source)
    }

    /// Creates the original empty ArrayList before assigning the WMS and then
    /// constructing the exception list with ContextImpl's main Executor.
    pub(in crate::window_manager) fn new(
        service: &Arc<WindowManagerService>,
        config: SystemServerDeviceConfig,
        main_executor: HandlerExecutor,
    ) -> Result<Arc<Self>, Box<dyn Error + Send + Sync>> {
        let deferring_add_start_activities = Mutex::new(Vec::new());
        let service = Arc::downgrade(service);
        let splash_screen_exceptions = SplashScreenExceptionList::new(config, main_executor)?;
        Ok(Arc::new(Self {
            service,
            splash_screen_exceptions,
            init_process_running: false,
            init_new_task: false,
            init_task_switch: false,
            deferring_add_start_activities,
            deferring_add_starting_window: false,
        }))
    }
}
