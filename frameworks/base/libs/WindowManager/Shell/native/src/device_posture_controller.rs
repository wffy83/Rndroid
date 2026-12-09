// Copyright (C) 2023 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Shell's DevicePostureController over the Framework DeviceStateManager.
use crate::{
    display_layout::context_resources,
    display_policy_resources::CONFIG_DEVICE_STATE_POSTURES,
    handler_executor::{HandlerExecutor, Runnable},
    shell_init::ShellInit,
};
use native_application_client::InwardApplicationContext;
use native_context_sdk::{Context, DeviceStateCallback, Error};
use native_handler_runtime::CallbackFailure;
use std::{collections::BTreeMap, sync::{Arc, Mutex, PoisonError, Weak}};

pub(crate) const UNKNOWN: i32 = 0;
pub(crate) const HALF_OPENED: i32 = 2;

/// The original listener receives the current posture when it registers.
pub trait PostureListener: Send + Sync {
    /// Delivers a posture value from config_device_state_postures on Shell MAIN.
    fn on_device_posture_changed(&self, posture: i32) -> Result<(), CallbackFailure>;
}

struct Fields {
    state_to_posture: BTreeMap<i32, i32>,
    posture: i32,
    listeners: Vec<Arc<dyn PostureListener>>,
}

/// Maps the actual device state to the original Shell posture values.
pub struct DevicePostureController {
    context: InwardApplicationContext,
    executor: Arc<HandlerExecutor>,
    fields: Mutex<Fields>,
}

struct DeviceCallback(Weak<DevicePostureController>);

impl DevicePostureController {
    /// Registers the original ShellInit callback, with no early device-state query.
    pub fn new(context: InwardApplicationContext, init: &ShellInit, executor: Arc<HandlerExecutor>)
        -> Result<Arc<Self>, CallbackFailure> {
        let owner = Arc::new(Self {
            context, executor,
            fields: Mutex::new(Fields {
                state_to_posture: BTreeMap::new(), posture: UNKNOWN, listeners: Vec::new(),
            }),
        });
        let retained = owner.clone();
        init.add_init_callback(Runnable::new(move || retained.on_init()), "DevicePostureController")?;
        Ok(owner)
    }

    fn on_init(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let application = self.context.rooted()?;
        let context = Context::from_borrowed(application.as_abi());
        let pairs = context_resources(&context)?.string_array_classified(CONFIG_DEVICE_STATE_POSTURES)
            .map_err(|error| error.into_callback_failure())?;
        for pair in pairs {
            let pair = pair.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if let Some((state, posture)) = posture_pair(&pair) {
                self.fields.lock().unwrap_or_else(PoisonError::into_inner).state_to_posture.insert(state, posture);
            }
        }
        if let Some(manager) = context.device_state_manager_or_none().map_err(Error::into_callback_failure)? {
            manager.register_callback(self.executor.clone(), Arc::new(DeviceCallback(Arc::downgrade(self))),
                &application.application_reference())?;
        }
        Ok(())
    }

    /// Keep one registration for this same listener. Replay follows insertion.
    pub fn register_listener(&self, listener: Arc<dyn PostureListener>) -> Result<(), CallbackFailure> {
        let posture = {
            let mut fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
            if fields.listeners.iter().any(|stored| Arc::ptr_eq(stored, &listener)) {
                return Ok(());
            }
            fields.listeners.push(listener.clone());
            fields.posture
        };
        listener.on_device_posture_changed(posture)
    }

    /// Retires the original registration, leaving already accepted dispatches rooted.
    pub fn unregister_listener(&self, listener: &Arc<dyn PostureListener>) {
        let retired = {
            let mut fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
            fields.listeners.iter().position(|stored| Arc::ptr_eq(stored, listener))
                .map(|index| fields.listeners.remove(index))
        };
        drop(retired);
    }

    fn on_device_state_changed(&self, state: i32) -> Result<(), CallbackFailure> {
        let (posture, listeners) = {
            let mut fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
            let posture = fields.state_to_posture.get(&state).copied().unwrap_or(UNKNOWN);
            if posture == fields.posture {
                return Ok(());
            }
            fields.posture = posture;
            (posture, fields.listeners.clone())
        };
        for listener in listeners {
            listener.on_device_posture_changed(posture)?;
        }
        Ok(())
    }
}

impl DeviceStateCallback for DeviceCallback {
    fn on_state_changed(&self, state: i32) -> Result<(), CallbackFailure> {
        if let Some(owner) = self.0.upgrade() {
            owner.on_device_state_changed(state)?;
        }
        Ok(())
    }
}

fn posture_pair(value: &str) -> Option<(i32, i32)> {
    // Java String.split removes trailing empty fields.
    let mut fields = value.trim_end_matches(':').split(':');
    let state = fields.next()?.encode_utf16().collect::<Vec<_>>();
    let posture = fields.next()?.encode_utf16().collect::<Vec<_>>();
    if fields.next().is_some() {
        return None;
    }
    Some((native_decimal_parse::i32_from_utf16(&state)?,
        native_decimal_parse::i32_from_utf16(&posture)?))
}
