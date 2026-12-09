// Copyright (C) 2023 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! The original Shelf/PiP tabletop state derived from posture and display configuration.
use crate::{
    device_posture_controller::{DevicePostureController, PostureListener, HALF_OPENED, UNKNOWN},
    display_controller::{DisplayController, OnDisplaysChangedListener},
    display_layout::context_resources,
    display_policy_resources::CONFIG_DEVICETABLETOPROTATIONS,
    handler_executor::{HandlerExecutor, Runnable},
    shell_init::ShellInit,
    shell_protolog::ShellProtoLog,
};
use native_application_client::InwardApplicationContext;
use native_configuration_client::Configuration;
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use once_cell::sync::OnceCell;
use std::{collections::BTreeSet, sync::{Arc, Mutex, PoisonError, Weak}};

const DEFAULT_DISPLAY: i32 = 0;
const ROTATION_UNDEFINED: i32 = -1;
const ENTER_DELAY_MS: i64 = 1000;
const PREFER_TOP: &str = "persist.wm.debug.prefer_top_half_in_tabletop";

/// APP class initialization and its same process-wide property read.
pub struct ClassFields(OnceCell<Result<bool, CallbackFailure>>);

impl ClassFields {
    /// Installs the class fields without doing an early SystemProperties read.
    pub fn new() -> Self {
        Self(OnceCell::new())
    }

    fn prefer_top(&self) -> Result<bool, CallbackFailure> {
        self.0.get_or_init(|| native_system_properties_read_sdk::get_boolean(PREFER_TOP, true)).clone()
    }
}

impl Default for ClassFields {
    fn default() -> Self {
        Self::new()
    }
}

/// Original callback for PiP and other Shell floating windows.
pub trait TabletopListener: Send + Sync {
    /// Delivers both the restart/replay value and the debounced live update.
    fn on_tabletop_mode_changed(&self, in_tabletop: bool) -> Result<(), CallbackFailure>;
}

struct Fields {
    rotations: BTreeSet<i32>,
    posture: i32,
    rotation: i32,
    last_delivered: Option<bool>,
    listeners: Vec<Arc<dyn TabletopListener>>,
}

impl Fields {
    fn in_tabletop(&self) -> bool {
        self.posture == HALF_OPENED && self.rotations.contains(&self.rotation)
    }
}

/// Original TabletopModeController retained by the WM component and its consumers.
pub struct TabletopModeController {
    context: InwardApplicationContext,
    posture: Arc<DevicePostureController>,
    display: Weak<DisplayController>,
    executor: Arc<HandlerExecutor>,
    logging: Arc<ShellProtoLog>,
    preferred_half: i32,
    enter: Arc<Runnable>,
    listener: Arc<Listener>,
    fields: Mutex<Fields>,
}

struct Listener(Weak<TabletopModeController>);

impl TabletopModeController {
    /// Registers the real onInit in constructor order on the shared ShellInit.
    pub fn new(context: InwardApplicationContext, init: &ShellInit, posture: Arc<DevicePostureController>,
        display: &Arc<DisplayController>, executor: Arc<HandlerExecutor>, classes: &ClassFields,
        logging: Arc<ShellProtoLog>) -> Result<Arc<Self>, CallbackFailure> {
        let preferred_half = i32::from(!classes.prefer_top()?);
        let controller = Arc::new_cyclic(|same: &Weak<Self>| {
            let enclosing = same.clone();
            let enter = Runnable::new(move || {
                if let Some(owner) = enclosing.upgrade() {
                    owner.enter_if_still_in_mode()?;
                }
                Ok(())
            });
            Self {
                context, posture, display: Arc::downgrade(display), executor, logging,
                preferred_half, enter, listener: Arc::new(Listener(same.clone())),
                fields: Mutex::new(Fields {
                    rotations: BTreeSet::new(), posture: UNKNOWN, rotation: ROTATION_UNDEFINED,
                    last_delivered: None, listeners: Vec::new(),
                }),
            }
        });
        let retained = controller.clone();
        init.add_init_callback(Runnable::new(move || retained.on_init()), "TabletopModeController")?;
        Ok(controller)
    }

    fn on_init(&self) -> Result<(), CallbackFailure> {
        self.posture.register_listener(self.listener.clone())?;
        let display = self.display.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        display.add_display_window_listener(self.listener.clone())?;
        let application = self.context.rooted()?;
        let context = Context::from_borrowed(application.as_abi());
        let rotations = context_resources(&context)?.int_array(CONFIG_DEVICETABLETOPROTATIONS)
            .map_err(|error| error.into_callback_failure())?;
        if rotations.is_empty() {
            return self.logging.foldable_error(1945591550,
                "No valid config_deviceTabletopRotations, can not tell tabletop mode in WMShell", &[]);
        }
        for angle in rotations {
            if matches!(angle, 0 | 90 | 180 | 270) {
                self.fields.lock().unwrap_or_else(PoisonError::into_inner).rotations.insert(angle / 90);
            } else {
                let argument = angle.to_string().encode_utf16().collect::<Vec<_>>();
                self.logging.foldable_error(233743459,
                    "Invalid surface rotation angle in config_deviceTabletopRotations: %d", &[Some(&argument)])?;
            }
        }
        Ok(())
    }

    /// Original preferred half: 0 for top, 1 for bottom.
    pub fn preferred_half(&self) -> i32 {
        self.preferred_half
    }

    /// Same callback object, immediately replaying the instantaneous predicate.
    pub fn register_listener(&self, listener: Arc<dyn TabletopListener>) -> Result<(), CallbackFailure> {
        let current = {
            let mut fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
            if fields.listeners.iter().any(|stored| Arc::ptr_eq(stored, &listener)) {
                return Ok(());
            }
            let current = fields.in_tabletop();
            fields.listeners.push(listener.clone());
            current
        };
        listener.on_tabletop_mode_changed(current)
    }

    /// Removes this same callback without changing the original posture/rotation state.
    pub fn unregister_listener(&self, listener: &Arc<dyn TabletopListener>) {
        let retired = {
            let mut fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
            fields.listeners.iter().position(|stored| Arc::ptr_eq(stored, listener))
                .map(|index| fields.listeners.remove(index))
        };
        drop(retired);
    }

    fn update(&self, posture: Option<i32>, rotation: Option<i32>) -> Result<(), CallbackFailure> {
        let entered = {
            let mut fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
            let posture = posture.unwrap_or(fields.posture);
            let rotation = rotation.unwrap_or(fields.rotation);
            if posture == fields.posture && rotation == fields.rotation {
                return Ok(());
            }
            let previous = fields.in_tabletop();
            fields.posture = posture;
            fields.rotation = rotation;
            !previous && fields.in_tabletop()
        };
        self.executor.remove_callbacks(&self.enter);
        if entered {
            self.executor.execute_delayed(self.enter.clone(), ENTER_DELAY_MS)
        } else {
            self.broadcast_if_changed(false)
        }
    }

    fn enter_if_still_in_mode(&self) -> Result<(), CallbackFailure> {
        let still_in_mode = self.fields.lock().unwrap_or_else(PoisonError::into_inner).in_tabletop();
        if still_in_mode {
            self.broadcast_if_changed(true)?;
        }
        Ok(())
    }

    fn broadcast_if_changed(&self, entered: bool) -> Result<(), CallbackFailure> {
        let listeners = {
            let fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
            if fields.last_delivered == Some(entered) {
                return Ok(());
            }
            fields.listeners.clone()
        };
        for listener in listeners {
            listener.on_tabletop_mode_changed(entered)?;
        }
        self.fields.lock().unwrap_or_else(PoisonError::into_inner).last_delivered = Some(entered);
        Ok(())
    }
}

impl PostureListener for Listener {
    fn on_device_posture_changed(&self, posture: i32) -> Result<(), CallbackFailure> {
        if let Some(owner) = self.0.upgrade() {
            owner.update(Some(posture), None)?;
        }
        Ok(())
    }
}

impl OnDisplaysChangedListener for Listener {
    fn on_display_configuration_changed(&self, display_id: i32, configuration: Option<&Configuration>)
        -> Result<(), CallbackFailure> {
        let rotation = configuration.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .window_display_rotation()?;
        if display_id == DEFAULT_DISPLAY {
            if let Some(owner) = self.0.upgrade() {
                owner.update(None, Some(rotation))?;
            }
        }
        Ok(())
    }
}
