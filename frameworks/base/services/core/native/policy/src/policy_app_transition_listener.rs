// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! PhoneWindowManager.init's anonymous AppTransitionListener. WMS and ATMS retain the same
//! Arc in their original ordered registries; the listener refers back to Policy weakly.

use crate::native_phone_window_manager::PhoneWindowManager;
use crate::native_activity_task_manager::ActivityTaskAppTransitionListener;
use native_framework::native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Weak};

/// The one Policy listener passed to WindowManagerInternal.registerAppTransitionListener.
pub struct PolicyAppTransitionListener {
    policy: Weak<PhoneWindowManager>,
}

impl ActivityTaskAppTransitionListener for PolicyAppTransitionListener {
    fn on_app_transition_cancelled_locked(&self, keyguard_going_away_cancelled: bool)
        -> Result<(), CallbackFailure> {
        let policy = self.policy.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        policy.on_app_transition_cancelled(keyguard_going_away_cancelled)
    }

    fn on_app_transition_finished_locked(self: Arc<Self>, token: &binder::SpIBinder) -> Result<(), CallbackFailure> {
        self.on_finished(token)
    }
}

impl PolicyAppTransitionListener {
    /// Allocated in PhoneWindowManager.init immediately before the WMS LocalService call.
    pub fn new(policy: Weak<PhoneWindowManager>) -> Self { Self { policy } }

    /// Original onAppTransitionStartingLocked return is OR-ed into WMS redo-layout flags.
    pub fn on_starting(&self, _start_time: i64, _duration: i64)
        -> Result<i32, native_framework::native_handler_runtime::CallbackFailure> {
        let _policy = self.policy.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // Original onStarting invokes handleTransitionForKeyguardLw(false, false).
        // Both branches are skipped, irrespective of current occlusion state.
        Ok(0)
    }

    /// The finished callback conditionally calls lockNow, never an empty acknowledgement.
    pub fn on_finished(&self, _token: &binder::SpIBinder)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let policy = self.policy.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        policy.on_app_transition_finished()
    }
}
