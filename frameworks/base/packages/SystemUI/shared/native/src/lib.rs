// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original SystemUI shared library classes linked into the caller's original
//! APP product. This crate has no process, shared-object or service authority.
pub mod plugins;
pub mod package_manager_wrapper;
pub mod activity_manager_wrapper;
pub mod uncaught_exception_pre_handler_manager;
pub mod sys_ui_stats_log;
pub mod quick_step_contract;
pub mod remote_animation_runner_compat;

use native_application_abi::SharedReference;
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex, MutexGuard};
/// Original repeatable Runnable body with its owned callback failure.
pub type Action = Arc<dyn Fn() -> Result<(), CallbackFailure> + Send + Sync>;
/// The original caller-supplied Executor, not a library-owned queue or thread.
pub trait Executor: Send + Sync {
    /// Executes on the caller's original executor, retaining its actual queued source.
    fn execute(&self, action: Action, source: &SharedReference) -> Result<(), CallbackFailure>;
}
fn lock<T>(field: &Mutex<T>) -> MutexGuard<'_, T> {
    field.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
#[derive(Debug)]
/// Explicit boundary for an original branch whose actual supply is not paired.
pub struct Unpaired(/** Original boundary diagnostic, not an Android Throwable class. */ pub &'static str);
impl std::fmt::Display for Unpaired {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { out.write_str(self.0) }
}
impl std::error::Error for Unpaired {}

// Original selected cold component owners in their existing product.
pub mod listener_list;
pub mod task_stack_change_listeners;
pub mod task;
pub mod thumbnail_data;
pub mod preview_position_helper;

/// Original shared SystemGestureExclusionListenerCompat static APK owner.
pub mod system_gesture_exclusion_listener_compat;
