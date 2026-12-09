// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! KeyguardViewMediator's actual PowerManager and showKeyguard WakeLock.
use native_context_sdk::{Error, PowerManager, PowerWakeLock};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex, PoisonError};

const PARTIAL_WAKE_LOCK: i32 = 1;
const WAKE_REASON_CAMERA_LAUNCH: i32 = 5;
const CAMERA_GESTURE_DETAILS: &str = "com.android.systemui:CAMERA_GESTURE_PREVENT_LOCK";

pub struct KeyguardPower {
    manager: PowerManager,
    show_wake_lock: Mutex<Option<Arc<PowerWakeLock>>>,
}

impl KeyguardPower {
    pub(crate) fn new(manager: PowerManager) -> Self {
        Self { manager, show_wake_lock: Mutex::new(None) }
    }

    pub(crate) fn setup_show_wake_lock(&self) -> Result<(), CallbackFailure> {
        let wake_lock = self.manager.new_wake_lock(PARTIAL_WAKE_LOCK, "show keyguard")
            .map_err(Error::into_callback_failure)?;
        wake_lock.set_reference_counted(false);
        let retired = self.show_wake_lock.lock().unwrap_or_else(PoisonError::into_inner)
            .replace(Arc::new(wake_lock));
        drop(retired);
        Ok(())
    }

    fn wake_lock(&self) -> Result<Arc<PowerWakeLock>, CallbackFailure> {
        self.show_wake_lock.lock().unwrap_or_else(PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    pub(crate) fn acquire_show_wake_lock(&self) -> Result<(), CallbackFailure> {
        self.wake_lock()?.acquire_original().map_err(Error::into_callback_failure)
    }

    pub(crate) fn release_show_wake_lock(&self) -> Result<(), CallbackFailure> {
        self.wake_lock()?.release_original().map_err(Error::into_callback_failure)
    }

    pub(crate) fn is_interactive(&self) -> Result<bool, CallbackFailure> {
        self.manager.is_interactive().map_err(Error::into_callback_failure)
    }

    pub(crate) fn user_activity(&self) -> Result<(), CallbackFailure> {
        self.manager.user_activity(native_system_clock_client::uptime_millis(), false)
            .map_err(Error::into_callback_failure)
    }

    pub(crate) fn wake_for_camera(&self) -> Result<(), CallbackFailure> {
        self.manager.wake_up(native_system_clock_client::uptime_millis(), WAKE_REASON_CAMERA_LAUNCH,
            CAMERA_GESTURE_DETAILS).map_err(Error::into_callback_failure)
    }
}
