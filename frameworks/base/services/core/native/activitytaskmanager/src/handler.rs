// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! LockTask asynchronous effects on the injected ActivityTask/Supervisor Handler.

use crate::native_activity_task_manager::model::{ActivityTaskManagerError, LockTaskModeState};
use crate::native_activity_task_manager::ActivityTaskGlobal;
use native_framework::native_handler_runtime::{Handler, MessageOptions, TypedEventDispatcher, TypedHandler};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

/// WMS/keyguard effects invoked by API-34 LockTaskController.
pub trait WindowManagerLockTaskEndpoint: Send + Sync + 'static {
    /// Mirrors `WindowManagerService.onLockTaskStateChanged`.
    fn on_lock_task_state_changed(&self, mode: LockTaskModeState) -> Result<(), String>;
    /// Applies enable/disable/dismiss behavior for the current user.
    fn set_keyguard_state(&self, mode: LockTaskModeState, user_id: i32) -> Result<(), String>;
    /// Applies `lockKeyguardIfNeeded` when screen pinning ends.
    fn lock_keyguard_if_needed(&self, user_id: i32) -> Result<(), String>;
}

/// StatusBar/SystemUI effects invoked by API-34 LockTaskController.
///
/// The attached implementation is a live system-server connector: it must resolve service
/// replacement/death on each effect rather than retain a permanently dead Binder proxy.
pub trait SystemUiLockTaskEndpoint: Send + Sync + 'static {
    /// Shows the app-side screen-pinning confirmation.
    fn show_screen_pinning_request(&self, task_id: i32) -> Result<(), String>;
    /// Shows the pinned-mode enter/exit toast.
    fn show_pinning_enter_exit_toast(&self, entering: bool) -> Result<(), String>;
    /// Shows the escape toast for a pinned-mode violation.
    fn show_pinning_escape_toast(&self) -> Result<(), String>;
    /// Applies StatusBar disable flags for the mode and DPC features.
    fn set_status_bar_state(
        &self,
        mode: LockTaskModeState,
        user_id: i32,
        features: u32,
    ) -> Result<(), String>;
}

/// DevicePolicy notification edge for lock-task session changes.
/// Implementations retain the AOSP lazy-service/death-recovery behavior across DPM restarts.
pub trait DevicePolicyLockTaskEndpoint: Send + Sync + 'static {
    /// Mirrors `notifyLockTaskModeChanged`.
    fn notify_lock_task_mode_changed(
        &self,
        enabled: bool,
        package_name: Option<&str>,
        user_id: i32,
    ) -> Result<(), String>;
}

/// Task-stack listener notification edge retained by the ATMS owner.
pub trait LockTaskModeNotificationEndpoint: Send + Sync + 'static {
    /// Delivers the observable lock-task mode change.
    fn notify_lock_task_mode_changed(&self, mode: LockTaskModeState) -> Result<(), String>;
}

#[derive(Default)]
struct EffectBindings {
    window_manager: Option<Arc<dyn WindowManagerLockTaskEndpoint>>,
    system_ui: Option<Arc<dyn SystemUiLockTaskEndpoint>>,
    device_policy: Option<Arc<dyn DevicePolicyLockTaskEndpoint>>,
    notifications: Option<Arc<dyn LockTaskModeNotificationEndpoint>>,
}

struct AsyncShared {
    mode: AtomicI32,
    global_lock: Weak<ActivityTaskGlobal>,
    bindings: Mutex<EffectBindings>,
    fatal_failure: Mutex<Option<String>>,
}

impl AsyncShared {
    fn bindings(&self) -> MutexGuard<'_, EffectBindings> {
        self.bindings
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn fail(&self, error: String) {
        log::error!("Native LockTaskController async effect failed: {error}");
        let mut failure = self
            .fatal_failure
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if failure.is_none() {
            *failure = Some(error);
        }
    }
}

pub(in crate::native_activity_task_manager) enum LockTaskEvent {
    Start {
        package_name: String,
        user_id: i32,
        mode: LockTaskModeState,
    },
    Stop {
        user_id: i32,
    },
    RefreshFeatures {
        user_id: i32,
    },
}

struct LockTaskDispatcher {
    shared: Arc<AsyncShared>,
}

impl TypedEventDispatcher<LockTaskEvent> for LockTaskDispatcher {
    fn dispatch(&self, event: LockTaskEvent) {
        if let Err(error) = dispatch_event(&self.shared, event) {
            self.shared.fail(error);
        }
    }
}

fn dispatch_event(shared: &AsyncShared, event: LockTaskEvent) -> Result<(), String> {
    let (window_manager, system_ui, device_policy, notifications) = {
        let bindings = shared.bindings();
        (
            bindings
                .window_manager
                .clone()
                .ok_or_else(|| "WindowManager LockTask endpoint is not attached".to_owned())?,
            bindings
                .system_ui
                .clone()
                .ok_or_else(|| "SystemUI LockTask endpoint is not attached".to_owned())?,
            bindings
                .device_policy
                .clone()
                .ok_or_else(|| "DevicePolicy LockTask endpoint is not attached".to_owned())?,
            bindings
                .notifications
                .clone()
                .ok_or_else(|| "TaskChange notification endpoint is not attached".to_owned())?,
        )
    };

    match event {
        LockTaskEvent::Start {
            package_name,
            user_id,
            mode,
        } => {
            if mode == LockTaskModeState::Pinned {
                system_ui.show_pinning_enter_exit_toast(true)?;
            }
            window_manager.on_lock_task_state_changed(mode)?;
            shared.mode.store(mode as i32, Ordering::Release);
            notifications.notify_lock_task_mode_changed(mode)?;
            let global_lock = shared
                .global_lock
                .upgrade()
                .ok_or_else(|| "ActivityTaskManager authority was released".to_owned())?;
            let features = global_lock
                .lock()
                .map_err(|_| "ActivityTaskManager global lock is poisoned".to_owned())?
                .lock_task
                .features_for_user(user_id);
            system_ui.set_status_bar_state(mode, user_id, features)?;
            window_manager.set_keyguard_state(mode, user_id)?;
            device_policy.notify_lock_task_mode_changed(true, Some(&package_name), user_id)?;
        }
        LockTaskEvent::Stop { user_id } => {
            let old_mode = LockTaskModeState::from_i32(
                shared
                    .mode
                    .swap(LockTaskModeState::None as i32, Ordering::AcqRel),
            );
            notifications.notify_lock_task_mode_changed(LockTaskModeState::None)?;
            system_ui.set_status_bar_state(LockTaskModeState::None, user_id, 0)?;
            window_manager.set_keyguard_state(LockTaskModeState::None, user_id)?;
            if old_mode == LockTaskModeState::Pinned {
                window_manager.lock_keyguard_if_needed(user_id)?;
            }
            device_policy.notify_lock_task_mode_changed(false, None, user_id)?;
            if old_mode == LockTaskModeState::Pinned {
                system_ui.show_pinning_enter_exit_toast(false)?;
            }
            window_manager.on_lock_task_state_changed(LockTaskModeState::None)?;
        }
        LockTaskEvent::RefreshFeatures { user_id } => {
            if LockTaskModeState::from_i32(shared.mode.load(Ordering::Acquire))
                == LockTaskModeState::Locked
            {
                let global_lock = shared
                    .global_lock
                    .upgrade()
                    .ok_or_else(|| "ActivityTaskManager authority was released".to_owned())?;
                let features = global_lock
                    .lock()
                    .map_err(|_| "ActivityTaskManager global lock is poisoned".to_owned())?
                    .lock_task
                    .features_for_user(user_id);
                system_ui.set_status_bar_state(LockTaskModeState::Locked, user_id, features)?;
                window_manager.set_keyguard_state(LockTaskModeState::Locked, user_id)?;
            }
        }
    }
    Ok(())
}

/// Existing-Looper adapter for LockTask's asynchronous work; it never creates a thread.
pub(in crate::native_activity_task_manager) struct LockTaskAsyncRuntime {
    shared: Arc<AsyncShared>,
    handler: TypedHandler<LockTaskEvent>,
}

impl LockTaskAsyncRuntime {
    pub(in crate::native_activity_task_manager) fn new(
        shared_activity_task_handler: &Handler,
        global_lock: Weak<ActivityTaskGlobal>,
        notifications: Arc<dyn LockTaskModeNotificationEndpoint>,
    ) -> Self {
        let shared = Arc::new(AsyncShared {
            mode: AtomicI32::new(LockTaskModeState::None as i32),
            global_lock,
            bindings: Mutex::new(EffectBindings {
                notifications: Some(notifications),
                ..EffectBindings::default()
            }),
            fatal_failure: Mutex::new(None),
        });
        let handler = shared_activity_task_handler.typed(Arc::new(LockTaskDispatcher {
            shared: Arc::clone(&shared),
        }));
        Self { shared, handler }
    }

    pub(in crate::native_activity_task_manager) fn mode(&self) -> LockTaskModeState {
        LockTaskModeState::from_i32(self.shared.mode.load(Ordering::Acquire))
    }

    pub(in crate::native_activity_task_manager) fn send(
        &self,
        event: LockTaskEvent,
        transition: &'static str,
        committed: bool,
    ) -> Result<(), ActivityTaskManagerError> {
        self.handler
            .send(event, MessageOptions::default())
            .map_err(|_| ActivityTaskManagerError::HandlerUnavailable {
                committed,
                transition,
            })
    }

    fn ensure_healthy(&self) -> Result<(), ActivityTaskManagerError> {
        if let Some(error) = self
            .shared
            .fatal_failure
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
        {
            return Err(ActivityTaskManagerError::ExternalEffect(error));
        }
        Ok(())
    }

    /// Dependencies touched by the first session transition, including its asynchronous effects.
    pub(in crate::native_activity_task_manager) fn ensure_start_ready(&self) -> Result<(), ActivityTaskManagerError> {
        self.ensure_healthy()?;
        let bindings = self.shared.bindings();
        if bindings.window_manager.is_none() {
            return Err(ActivityTaskManagerError::DependencyUnavailable(
                "WindowManager",
            ));
        }
        if bindings.system_ui.is_none() {
            return Err(ActivityTaskManagerError::DependencyUnavailable(
                "SystemUI/StatusBar",
            ));
        }
        if bindings.device_policy.is_none() {
            return Err(ActivityTaskManagerError::DependencyUnavailable(
                "DevicePolicy",
            ));
        }
        if bindings.notifications.is_none() {
            return Err(ActivityTaskManagerError::DependencyUnavailable(
                "TaskChangeNotification",
            ));
        }
        Ok(())
    }

    /// Dependencies touched when the last locked Task ends the current session.
    pub(in crate::native_activity_task_manager) fn ensure_stop_ready(&self) -> Result<(), ActivityTaskManagerError> {
        self.ensure_healthy()?;
        let bindings = self.shared.bindings();
        if bindings.window_manager.is_none() {
            return Err(ActivityTaskManagerError::DependencyUnavailable(
                "WindowManager",
            ));
        }
        if bindings.system_ui.is_none() {
            return Err(ActivityTaskManagerError::DependencyUnavailable(
                "SystemUI/StatusBar",
            ));
        }
        if bindings.device_policy.is_none() {
            return Err(ActivityTaskManagerError::DependencyUnavailable(
                "DevicePolicy",
            ));
        }
        if bindings.notifications.is_none() {
            return Err(ActivityTaskManagerError::DependencyUnavailable(
                "TaskChangeNotification",
            ));
        }
        Ok(())
    }

    /// Dependencies touched by an active-session feature refresh.
    pub(in crate::native_activity_task_manager) fn ensure_feature_refresh_ready(&self) -> Result<(), ActivityTaskManagerError> {
        self.ensure_healthy()?;
        let bindings = self.shared.bindings();
        if bindings.window_manager.is_none() {
            return Err(ActivityTaskManagerError::DependencyUnavailable(
                "WindowManager",
            ));
        }
        if bindings.system_ui.is_none() {
            return Err(ActivityTaskManagerError::DependencyUnavailable(
                "SystemUI/StatusBar",
            ));
        }
        Ok(())
    }

    pub(in crate::native_activity_task_manager) fn show_screen_pinning_request(
        &self,
        task_id: i32,
    ) -> Result<(), ActivityTaskManagerError> {
        let endpoint = self.shared.bindings().system_ui.clone().ok_or(
            ActivityTaskManagerError::DependencyUnavailable("SystemUI/StatusBar"),
        )?;
        endpoint
            .show_screen_pinning_request(task_id)
            .map_err(ActivityTaskManagerError::ExternalEffect)
    }

    pub(in crate::native_activity_task_manager) fn show_pinning_escape_toast(&self) -> Result<(), ActivityTaskManagerError> {
        let endpoint = self.shared.bindings().system_ui.clone().ok_or(
            ActivityTaskManagerError::DependencyUnavailable("SystemUI/StatusBar"),
        )?;
        endpoint
            .show_pinning_escape_toast()
            .map_err(ActivityTaskManagerError::ExternalEffect)
    }

    /// LockTaskController.setWindowManager is an assignment, including on a repeated AMS bind.
    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn set_window_manager(&self, endpoint: Arc<dyn WindowManagerLockTaskEndpoint>) {
        let old = {
            let mut bindings = self.shared.bindings();
            bindings.window_manager.replace(endpoint)
        };
        // Releasing a replaced owner can re-enter; no Rust bindings mutex remains held.
        drop(old);
    }

    pub(in crate::native_activity_task_manager) fn attach_system_ui(
        &self,
        endpoint: Arc<dyn SystemUiLockTaskEndpoint>,
    ) -> Result<(), ActivityTaskManagerError> {
        let mut bindings = self.shared.bindings();
        if bindings.system_ui.is_some() {
            return Err(ActivityTaskManagerError::ExternalEffect(
                "SystemUI LockTask endpoint attached twice".to_owned(),
            ));
        }
        bindings.system_ui = Some(endpoint);
        Ok(())
    }

    pub(in crate::native_activity_task_manager) fn attach_device_policy(
        &self,
        endpoint: Arc<dyn DevicePolicyLockTaskEndpoint>,
    ) -> Result<(), ActivityTaskManagerError> {
        let mut bindings = self.shared.bindings();
        if bindings.device_policy.is_some() {
            return Err(ActivityTaskManagerError::ExternalEffect(
                "DevicePolicy LockTask endpoint attached twice".to_owned(),
            ));
        }
        bindings.device_policy = Some(endpoint);
        Ok(())
    }
}
