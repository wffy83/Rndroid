// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SleepTokenAcquirerImpl's locked per-display state and the same WMS Root token identity.

use crate::native_activity_task_manager::{ActivityTaskManagerAuthority, ActivityTaskRootWindowContainer,
    ActivityTaskSleepToken, ActivityTaskSleepTokenAcquirer};
use std::sync::Arc;

/// Root operations required by the original ATMS SleepTokenAcquirerImpl. The WMS owner must
/// implement this on its already-attached Root allocation, never on a proxy or empty token.
pub trait ActivityTaskSleepTokenRoot: Send + Sync + 'static {
    /// Root.createSleepToken checks the live DisplayContent and its Java-hash-keyed token map.
    fn create_sleep_token(&self, tag: &str, display_id: i32, is_swapping_display: bool)
        -> Result<Arc<dyn ActivityTaskSleepToken>, ActivityTaskSleepTokenError>;
    /// Root.removeSleepToken updates the live display's tokens and may re-enter ATMS's sleep
    /// update before setting skip-transition-animation when the last display token is removed.
    fn remove_sleep_token(&self, token: Arc<dyn ActivityTaskSleepToken>)
        -> Result<(), ActivityTaskSleepTokenError>;
}

/// Distinguishes original Root exceptions from unfinished owner wiring; no missing dependency
/// is represented by an empty token or a successful no-op.
#[derive(Debug)]
pub enum ActivityTaskSleepTokenError {
    /// Root.getDisplayContent returned null before any token map mutation.
    InvalidDisplay(i32),
    /// Root found an existing token at `(tag + displayId).hashCode()`.
    DuplicateToken(String),
    /// The original Root owner rejected an effect after any preceding mutations.
    RootFailure(String),
    /// Same typed Android failure from the original sleep/wake effects.
    #[cfg(target_os = "android")]
    Original(native_framework::native_handler_runtime::CallbackFailure),
    /// The WMS Root has not supplied its real DisplayContent-backed endpoint.
    RootEndpointUnfinished,
    /// The endpoint was not the same Root already assigned to TaskSupervisor.
    RootIdentityMismatch,
    /// A second endpoint registration is not an original Root replacement.
    RootEndpointAlreadyAttached,
    /// ATMS's original sleep-state/TaskSupervisor/AMS update chain is not implemented yet.
    SleepStateUnfinished,
    /// A Rust ATMS state borrow was poisoned before the operation could continue.
    OwnerPoisoned,
}

impl std::fmt::Display for ActivityTaskSleepTokenError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidDisplay(display) => write!(formatter, "Invalid display: {display}"),
            Self::DuplicateToken(token) => {
                write!(formatter, "Create the same sleep token twice: {token}")
            }
            Self::RootFailure(error) => formatter.write_str(error),
            #[cfg(target_os = "android")]
            Self::Original(error) => std::fmt::Display::fmt(error, formatter),
            Self::RootEndpointUnfinished => formatter.write_str(
                "ATMS SleepToken Root DisplayContent endpoint is unfinished"),
            Self::RootIdentityMismatch => formatter.write_str(
                "ATMS SleepToken endpoint does not belong to TaskSupervisor's Root"),
            Self::RootEndpointAlreadyAttached => formatter.write_str(
                "ATMS SleepToken Root endpoint already attached"),
            Self::SleepStateUnfinished => formatter.write_str(
                "ATMS updateSleepIfNeededLocked is unfinished"),
            Self::OwnerPoisoned => formatter.write_str("ATMS state lock poisoned"),
        }
    }
}
impl std::error::Error for ActivityTaskSleepTokenError {}

#[cfg(target_os = "android")]
impl ActivityTaskSleepTokenError {
    /// Consumes the original payload rather than capturing it inside another error.
    pub fn into_callback_failure(self) -> native_framework::native_handler_runtime::CallbackFailure {
        match self {
            Self::Original(error) => error,
            error @ Self::InvalidDisplay(_) => native_throwable_sdk::illegal_argument_message(
                Some(&error.to_string().encode_utf16().collect::<Vec<_>>())),
            error @ Self::DuplicateToken(_) => native_throwable_sdk::runtime_exception_message(
                Some(&error.to_string().encode_utf16().collect::<Vec<_>>())),
            error => native_framework::native_handler_runtime::CallbackFailure::new(error),
        }
    }
}

#[cfg(target_os = "android")]
struct UpdateOomAdjRunnable;

#[cfg(target_os = "android")]
impl native_framework::native_handler_runtime::TypedEventDispatcher<Arc<crate::native_activity_task_manager::ActivityTaskSupervisor>>
    for UpdateOomAdjRunnable {
    fn dispatch(&self, supervisor: Arc<crate::native_activity_task_manager::ActivityTaskSupervisor>) {
        self.try_dispatch(supervisor).expect("ATMS update-OOM Handler callback failed");
    }
    fn try_dispatch(&self, supervisor: Arc<crate::native_activity_task_manager::ActivityTaskSupervisor>)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let service = supervisor.service_for_sleep()?;
        let manager = service.activity_manager_internal.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        manager.update_oom_adj(1)
    }
}

fn identity<T: ?Sized>(owner: &Arc<T>) -> *const () {
    Arc::as_ptr(owner).cast::<()>()
}

impl ActivityTaskManagerAuthority {
    /// WMS calls this only with the same Root Arc already assigned by its constructor to the
    /// original TaskSupervisor.
    pub fn attach_sleep_token_root(
        &self,
        root: Arc<dyn ActivityTaskRootWindowContainer>,
        endpoint: Arc<dyn ActivityTaskSleepTokenRoot>,
    ) -> Result<(), ActivityTaskSleepTokenError> {
        let attached = self.supervisor.root_window_container()
            .ok_or(ActivityTaskSleepTokenError::RootIdentityMismatch)?;
        if identity(&attached) != identity(&root) || identity(&root) != identity(&endpoint) {
            return Err(ActivityTaskSleepTokenError::RootIdentityMismatch);
        }
        let mut state = self.lock_state().map_err(|_| ActivityTaskSleepTokenError::OwnerPoisoned)?;
        if state.sleep_token_root.is_some() {
            return Err(ActivityTaskSleepTokenError::RootEndpointAlreadyAttached);
        }
        state.sleep_token_root = Some(endpoint);
        Ok(())
    }

    fn sleep_token_root(&self) -> Result<Arc<dyn ActivityTaskSleepTokenRoot>, ActivityTaskSleepTokenError> {
        self.lock_state().map_err(|_| ActivityTaskSleepTokenError::OwnerPoisoned)?
            .sleep_token_root.clone().ok_or(ActivityTaskSleepTokenError::RootEndpointUnfinished)
    }

    /// Reads the original KeyguardController display state during Root sleep-token release.
    #[cfg(target_os = "android")]
    pub fn is_keyguard_display_occluded(&self, display_id: i32) -> bool {
        self.supervisor.keyguard_controller().is_display_occluded(display_id)
    }

    /// Original acquire: duplicate display is a no-op; otherwise Root create, then local
    /// SparseArray append, then ATMS sleep update, all under the one reentrant global monitor.
    /// If the sleep update fails, the Root/local token entries remain committed.
    pub fn acquire_sleep_token(
        &self,
        acquirer: &ActivityTaskSleepTokenAcquirer,
        display_id: i32,
        is_swapping_display: bool,
    ) -> Result<(), ActivityTaskSleepTokenError> {
        let _global_monitor = self.global_lock.monitor.enter();
        if acquirer.tokens.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .contains_key(&display_id) {
            return Ok(());
        }
        let root = self.sleep_token_root()?;
        let token = root.create_sleep_token(&acquirer.tag, display_id, is_swapping_display)?;
        let previous = acquirer.tokens.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(display_id, token);
        drop(previous);
        self.update_sleep_if_needed_locked()
    }

    /// Original release: absent display is a no-op; Root removal (and any conditional sleep
    /// update it performs) precedes deleting the acquirer's own display entry. On failure the
    /// entry remains, even if Root has already performed part of its removal.
    pub fn release_sleep_token(
        &self,
        acquirer: &ActivityTaskSleepTokenAcquirer,
        display_id: i32,
    ) -> Result<(), ActivityTaskSleepTokenError> {
        let _global_monitor = self.global_lock.monitor.enter();
        let token = acquirer.tokens.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&display_id).cloned();
        let Some(token) = token else { return Ok(()); };
        self.sleep_token_root()?.remove_sleep_token(token)?;
        let removed = acquirer.tokens.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&display_id);
        drop(removed);
        Ok(())
    }

    /// Original sleep state, same Supervisor wake locks and mH OOM Runnable.
    #[cfg(target_os = "android")]
    pub fn update_sleep_if_needed_locked(&self) -> Result<(), ActivityTaskSleepTokenError> {
        self.update_sleep_if_needed_android().map_err(ActivityTaskSleepTokenError::Original)
    }

    #[cfg(target_os = "android")]
    fn update_sleep_if_needed_android(&self)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        use native_framework::native_handler_runtime::{CallbackFailure, HandlerError, MessageOptions};
        let _global_monitor = self.global_lock.monitor.enter();
        let root = self.supervisor.root_window_container()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let should_sleep = !root.has_awake_display().map_err(|error| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other, error)))?;
        let was_sleeping = self.is_sleeping();
        let mut update_oom_adj = false;
        if !should_sleep {
            if was_sleeping {
                self.sleeping.store(false, std::sync::atomic::Ordering::SeqCst);
                native_framework::native_framework_stats_log_activity::activity_manager_sleep_state_changed(2);
                // getTopResumedActivity is evaluated before the tracker-null test.
                let resumed = root.top_resumed_activity_for_sleep()?;
                let tracker = self.lock_state().map_err(CallbackFailure::new)?.current_app_time_tracker.clone();
                if tracker.is_some() && resumed.is_some() {
                    return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                        "AppTimeTracker.start live tracker is not paired")));
                }
                self.lock_state().map_err(CallbackFailure::new)?.top_process_state = 2;
                native_framework::native_log_output::debug_record(native_framework::native_log_output::SYSTEM,
                    "ActivityTaskManager", "Top Process State changed to PROCESS_STATE_TOP");
                self.supervisor.come_out_of_sleep_if_needed()?;
            }
            root.apply_sleep_tokens(true)?;
            if was_sleeping { update_oom_adj = true; }
        } else if !self.is_sleeping() {
            self.sleeping.store(true, std::sync::atomic::Ordering::SeqCst);
            native_framework::native_framework_stats_log_activity::activity_manager_sleep_state_changed(1);
            let tracker = self.lock_state().map_err(CallbackFailure::new)?.current_app_time_tracker.clone();
            if tracker.is_some() {
                return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                    "AppTimeTracker.stop live tracker is not paired")));
            }
            self.lock_state().map_err(CallbackFailure::new)?.top_process_state = 12;
            native_framework::native_log_output::debug_record(native_framework::native_log_output::SYSTEM,
                "ActivityTaskManager", "Top Process State changed to PROCESS_STATE_TOP_SLEEPING");
            self.supervisor.going_to_sleep()?;
            self.update_resumed_app_trace(None)?;
            update_oom_adj = true;
        }
        if update_oom_adj {
            self.task_handler.remove_callbacks(self.update_oom_adj_callback, None);
            match self.task_handler.typed(Arc::new(UpdateOomAdjRunnable)).send(self.supervisor.clone(),
                MessageOptions { callback_token: Some(self.update_oom_adj_callback), ..MessageOptions::default() }) {
                Ok(()) | Err(HandlerError::QueueClosed) => (),
                Err(error) => return Err(CallbackFailure::new(error)),
            }
        }
        Ok(())
    }

    /// The unselected Host projection has no Android wake-lock/Stats/AMS effect chain.
    #[cfg(not(target_os = "android"))]
    pub fn update_sleep_if_needed_locked(&self) -> Result<(), ActivityTaskSleepTokenError> {
        let _global_monitor = self.global_lock.monitor.enter();
        let root = self.supervisor.root_window_container()
            .ok_or(ActivityTaskSleepTokenError::RootEndpointUnfinished)?;
        let awake = root.has_awake_display().map_err(ActivityTaskSleepTokenError::RootFailure)?;
        let was_sleeping = self.is_sleeping();
        if awake && !was_sleeping {
            return root.apply_sleep_tokens(true)
                .map_err(ActivityTaskSleepTokenError::RootFailure);
        }
        Err(ActivityTaskSleepTokenError::SleepStateUnfinished)
    }
}
