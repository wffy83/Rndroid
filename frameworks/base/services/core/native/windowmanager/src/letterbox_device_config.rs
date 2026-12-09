// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 LetterboxConfigurationDeviceConfig, not a second DeviceConfig authority.
//! Its listener retains the original five WMS flag values and uses System UI's main executor.

use native_framework::native_context_impl::NativeApplicationContext;
use native_device_config_read::{DeviceConfigInterface, NativeDeviceConfigProperties};
use native_device_config_system_server::SystemServerDeviceConfig;
use native_framework::native_handler_runtime::{CallbackFailure, HandlerExecutor};
use std::sync::{Arc, Mutex};

const NAMESPACE: &str = "window_manager";
type Listener = dyn Fn(NativeDeviceConfigProperties) -> Result<(), CallbackFailure> + Send + Sync;

/// Only the five flag names recognized by the original class; unknown Java String input
/// throws AssertionError, so this internal Native signature does not admit such a value.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::window_manager) enum LetterboxFlag {
    /// `enable_compat_camera_treatment`.
    CameraCompatTreatment,
    /// `enable_display_rotation_immersive_app_compat_policy`.
    DisplayRotationImmersiveCompat,
    /// `allow_ignore_orientation_request`.
    AllowIgnoreOrientationRequest,
    /// `enable_compat_fake_focus`.
    CompatFakeFocus,
    /// `enable_letterbox_translucent_activity`.
    TranslucentActivity,
}

impl LetterboxFlag {
    fn key(self) -> &'static str {
        match self {
            Self::CameraCompatTreatment => "enable_compat_camera_treatment",
            Self::DisplayRotationImmersiveCompat => "enable_display_rotation_immersive_app_compat_policy",
            Self::AllowIgnoreOrientationRequest => "allow_ignore_orientation_request",
            Self::CompatFakeFocus => "enable_compat_fake_focus",
            Self::TranslucentActivity => "enable_letterbox_translucent_activity",
        }
    }

    fn index(self) -> usize {
        match self {
            Self::CameraCompatTreatment => 0,
            Self::DisplayRotationImmersiveCompat => 1,
            Self::AllowIgnoreOrientationRequest => 2,
            Self::CompatFakeFocus => 3,
            Self::TranslucentActivity => 4,
        }
    }
}

struct ActiveFlag { hash: i32, flag: LetterboxFlag }

struct Values {
    // All five original field initializers use true. Inactive flags never read DeviceConfig.
    current: [bool; 5],
    // ArraySet.valueAt order is signed Java String.hashCode order. Equal hashes retain
    // insertion order; the callback deliberately visits this vector in reverse.
    active: Vec<ActiveFlag>,
}
impl Default for Values {
    fn default() -> Self { Self { current: [true; 5], active: Vec::new() } }
}

struct State {
    config: SystemServerDeviceConfig,
    values: Mutex<Values>,
}

impl State {
    fn read_and_save(&self, flag: LetterboxFlag) -> binder::Result<()> {
        // Original callback rereads the live DeviceConfig value, not the Properties snapshot.
        let value = self.config.get_boolean(NAMESPACE, flag.key(), true)?;
        self.values.lock().unwrap_or_else(|error| error.into_inner()).current[flag.index()] = value;
        Ok(())
    }

    fn on_properties_changed(&self, properties: NativeDeviceConfigProperties)
        -> Result<(), CallbackFailure> {
        // Activation occurs in LetterboxConfiguration's constructor before the main queue
        // begins dispatching. Keep the Java ArraySet reverse traversal but never hold the
        // short Rust data lock through a DeviceConfig Binder read or owner callback.
        let active: Vec<LetterboxFlag> = self.values.lock().unwrap_or_else(|error| error.into_inner())
            .active.iter().rev().map(|entry| entry.flag).collect();
        for flag in active {
            if properties.properties.contains_key(flag.key()) {
                self.read_and_save(flag).map_err(CallbackFailure::new)?;
            }
        }
        Ok(())
    }
}

fn java_string_hash(value: &str) -> i32 {
    value.encode_utf16().fold(0_i32, |hash, unit| hash.wrapping_mul(31).wrapping_add(i32::from(unit)))
}

/// One LetterboxConfiguration-owned active flag cache. Its DeviceConfig listener survives
/// wrapper drop because the original static listener table has no matching remove call.
pub(in crate::window_manager) struct LetterboxConfigurationDeviceConfig {
    state: Arc<State>,
    _listener: Arc<Listener>,
}

impl LetterboxConfigurationDeviceConfig {
    /// Original constructor registers on `systemUiContext.getMainExecutor()` before any
    /// LetterboxConfiguration resource reads or activation calls.
    pub(in crate::window_manager) fn new(system_ui_context: &NativeApplicationContext,
        config: SystemServerDeviceConfig) -> binder::Result<Self> {
        let executor = HandlerExecutor::new(&system_ui_context.main_thread_handler()?);
        let state = Arc::new(State { config, values: Mutex::new(Values::default()) });
        let callback_state = Arc::clone(&state);
        let listener: Arc<Listener> = Arc::new(move |properties| {
            callback_state.on_properties_changed(properties)
        });
        state.config.register_handler_namespace_listener(NAMESPACE, executor, Arc::clone(&listener))?;
        Ok(Self { state, _listener: listener })
    }

    /// `updateFlagActiveStatus`: inactive means no registration in mActiveDeviceConfigsSet
    /// and no read; an already-active key is still reread on repeated activation.
    pub(in crate::window_manager) fn update_flag_active_status(&self, is_active: bool, flag: LetterboxFlag)
        -> binder::Result<()> {
        if !is_active { return Ok(()); }
        {
            let mut values = self.state.values.lock().unwrap_or_else(|error| error.into_inner());
            if !values.active.iter().any(|entry| entry.flag == flag) {
                let hash = java_string_hash(flag.key());
                let index = values.active.partition_point(|entry| entry.hash <= hash);
                values.active.insert(index, ActiveFlag { hash, flag });
            }
        }
        self.state.read_and_save(flag)
    }

    /// Returns the original field value, including the true default for inactive keys.
    pub(in crate::window_manager) fn get_flag(&self, flag: LetterboxFlag) -> bool {
        self.state.values.lock().unwrap_or_else(|error| error.into_inner()).current[flag.index()]
    }
}
