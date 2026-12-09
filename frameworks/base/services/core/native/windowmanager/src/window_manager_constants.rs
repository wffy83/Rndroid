// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/wm/WindowManagerConstants.java
// Copyright (C) 2019 The Android Open Source Project

//! Android 14 WindowManagerConstants, owned by WindowManagerService.
//! The values are WMS state; DeviceConfig remains the shared settings owner.

use crate::native_activity_task_manager::{ActivityTaskManagerAuthority, WindowManagerGlobalLock};
use native_device_config_read::{DeviceConfigInterface, NativeDeviceConfigProperties};
use native_device_config_system_server::SystemServerDeviceConfig;
use native_framework::native_handler_runtime::{CallbackFailure, HandlerExecutor};
use std::fmt;
use std::sync::{Arc, Mutex};

const ANDROID: &str = "android";
const WINDOW_MANAGER: &str = "window_manager";
const LOG_DEBOUNCE: &str = "system_gesture_exclusion_log_debounce_millis";
const EXCLUSION_LIMIT: &str = "system_gesture_exclusion_limit_dp";
const PRE_Q_STICKY_IMMERSIVE: &str = "system_gestures_excluded_by_pre_q_sticky_immersive";
const MIN_EXCLUSION_LIMIT_DP: i32 = 200;

type Listener = dyn Fn(NativeDeviceConfigProperties) -> Result<(), CallbackFailure> + Send + Sync;
type UpdateDisplays = dyn Fn() -> Result<(), CallbackFailure> + Send + Sync;

#[derive(Default)]
struct Values {
    log_debounce_millis: i64,
    exclusion_limit_dp: i32,
    pre_q_sticky_immersive: bool,
}

struct State {
    global_lock: WindowManagerGlobalLock,
    config: SystemServerDeviceConfig,
    update_displays: Arc<UpdateDisplays>,
    // Rust data safety only; it does not replace ATMS's observable reentrant monitor.
    values: Mutex<Values>,
}

impl State {
    fn update_log_debounce(&self) -> binder::Result<()> {
        let value = self.config.get_long(WINDOW_MANAGER, LOG_DEBOUNCE, 0)?;
        self.values.lock().unwrap_or_else(|error| error.into_inner()).log_debounce_millis = value;
        Ok(())
    }

    fn update_exclusion_limit(&self) -> binder::Result<()> {
        let value = self.config.get_int(ANDROID, EXCLUSION_LIMIT, 0)?.max(MIN_EXCLUSION_LIMIT_DP);
        self.values.lock().unwrap_or_else(|error| error.into_inner()).exclusion_limit_dp = value;
        Ok(())
    }

    fn update_pre_q_sticky_immersive(&self) -> binder::Result<()> {
        let value = self.config.get_boolean(ANDROID, PRE_Q_STICKY_IMMERSIVE, false)?;
        self.values.lock().unwrap_or_else(|error| error.into_inner()).pre_q_sticky_immersive = value;
        Ok(())
    }

    fn on_android_properties_changed(&self, properties: NativeDeviceConfigProperties)
        -> Result<(), CallbackFailure> {
        self.global_lock.with_lock(|| {
            let mut update_exclusion = false;
            for key in properties.properties.keys() {
                match key.as_str() {
                    EXCLUSION_LIMIT => {
                        self.update_exclusion_limit().map_err(CallbackFailure::new)?;
                        update_exclusion = true;
                    }
                    PRE_Q_STICKY_IMMERSIVE => {
                        self.update_pre_q_sticky_immersive().map_err(CallbackFailure::new)?;
                        update_exclusion = true;
                    }
                    _ => {}
                }
            }
            if update_exclusion {
                (self.update_displays)()?;
            }
            Ok(())
        })
    }

    fn on_window_properties_changed(&self, properties: NativeDeviceConfigProperties)
        -> Result<(), CallbackFailure> {
        self.global_lock.with_lock(|| {
            for key in properties.properties.keys() {
                if key == LOG_DEBOUNCE {
                    self.update_log_debounce().map_err(CallbackFailure::new)?;
                }
            }
            Ok(())
        })
    }
}

/// WMS-owned settings constants. `start` registers the two original listener identities
/// before reading initial values; repeated starts reuse those identities.
pub(in crate::window_manager) struct WindowManagerConstants {
    state: Arc<State>,
    android_listener: Arc<Listener>,
    window_listener: Arc<Listener>,
}

impl WindowManagerConstants {
    /// Original WMS constructor supplies ATMS's exact global lock and a Root display traversal.
    /// The callback must call DisplayContent.updateSystemGestureExclusionLimit for every display.
    pub(in crate::window_manager) fn new(atm: &ActivityTaskManagerAuthority, config: SystemServerDeviceConfig,
        update_displays: Arc<UpdateDisplays>) -> Self {
        let state = Arc::new(State {
            global_lock: atm.window_manager_global_lock(), config, update_displays,
            values: Mutex::new(Values::default()),
        });
        let android_state = Arc::clone(&state);
        let android_listener: Arc<Listener> = Arc::new(move |properties| {
            android_state.on_android_properties_changed(properties)
        });
        let window_state = Arc::clone(&state);
        let window_listener: Arc<Listener> = Arc::new(move |properties| {
            window_state.on_window_properties_changed(properties)
        });
        Self { state, android_listener, window_listener }
    }

    /// AOSP start(new HandlerExecutor(mH)): both listeners precede the three initial reads.
    /// Listener registration is process-owned, not rolled back if a later read fails.
    pub(in crate::window_manager) fn start(&self, executor: HandlerExecutor) -> binder::Result<()> {
        self.state.config.register_handler_namespace_listener(
            ANDROID, executor.clone(), Arc::clone(&self.android_listener))?;
        self.state.config.register_handler_namespace_listener(
            WINDOW_MANAGER, executor, Arc::clone(&self.window_listener))?;
        self.state.update_log_debounce()?;
        self.state.update_exclusion_limit()?;
        self.state.update_pre_q_sticky_immersive()
    }

    /// Current log debounce, read independently like the original public field.
    pub(in crate::window_manager) fn log_debounce_millis(&self) -> i64 {
        self.state.values.lock().unwrap_or_else(|error| error.into_inner()).log_debounce_millis
    }

    /// Current gesture exclusion limit in density-independent pixels.
    pub(in crate::window_manager) fn exclusion_limit_dp(&self) -> i32 {
        self.state.values.lock().unwrap_or_else(|error| error.into_inner()).exclusion_limit_dp
    }

    /// Current pre-Q sticky immersive exemption.
    pub(in crate::window_manager) fn excluded_by_pre_q_sticky_immersive(&self) -> bool {
        self.state.values.lock().unwrap_or_else(|error| error.into_inner()).pre_q_sticky_immersive
    }

    /// Original dumpsys field order; each field is observed separately.
    pub(in crate::window_manager) fn dump(&self, writer: &mut impl fmt::Write) -> fmt::Result {
        writeln!(writer, "WINDOW MANAGER CONSTANTS (dumpsys window constants):")?;
        writeln!(writer, "  {LOG_DEBOUNCE}={}", self.log_debounce_millis())?;
        writeln!(writer, "  {EXCLUSION_LIMIT}={}", self.exclusion_limit_dp())?;
        writeln!(writer, "  {PRE_Q_STICKY_IMMERSIVE}={}", self.excluded_by_pre_q_sticky_immersive())?;
        writeln!(writer)
    }
}
