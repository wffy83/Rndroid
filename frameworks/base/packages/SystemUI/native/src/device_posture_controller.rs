// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SystemUI's DevicePostureControllerImpl on the original MAIN Executor.
use crate::concurrency::executor_impl::{ExecutorImpl, Runnable};
use native_application_client::InwardApplicationContext;
use native_context_sdk::{
    Context, DeviceStateCallback, DeviceStateExecutor, DeviceStateManager, DeviceStateRunnable, Error,
};
use native_handler_runtime::CallbackFailure;
use parking_lot::Mutex;
use std::sync::{Arc, Weak};

pub(crate) const UNKNOWN: i32 = 0;

struct DeviceCallback(Weak<DevicePostureController>);

impl DeviceStateCallback for DeviceCallback {
    fn on_state_changed(&self, state: i32) -> Result<(), CallbackFailure> {
        let Some(owner) = self.0.upgrade() else { return Ok(()) };
        let posture = owner.mapping.binary_search_by_key(&state, |(key, _)| *key)
            .map_or(UNKNOWN, |index| owner.mapping[index].1);
        let listeners = owner.listeners.lock().clone();
        for listener in listeners { listener(posture); }
        Ok(())
    }
}

impl DeviceStateExecutor for ExecutorImpl {
    fn execute_device_state(&self, task: DeviceStateRunnable) -> Result<(), CallbackFailure> {
        let task = Mutex::new(Some(task));
        self.execute(Runnable::new(move || {
            let task = task.lock().take();
            task.ok_or_else(native_throwable_sdk::null_pointer_failure)?.run()
        }))
    }
}

type PostureListener = dyn Fn(i32) + Send + Sync;

pub(crate) struct DevicePostureController {
    manager: DeviceStateManager,
    callback: Arc<DeviceCallback>,
    mapping: Box<[(i32, i32)]>,
    listeners: Mutex<Vec<Arc<PostureListener>>>,
}

impl DevicePostureController {
    pub(crate) fn new(
        context: &InwardApplicationContext, executor: Arc<ExecutorImpl>,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let root = context.rooted()?;
        let attached = Context::from_borrowed(root.as_abi());
        let resources = attached.context_resources()
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let pairs = resources.string_array_classified(crate::sysui_initialization_ids::CONFIG_DEVICE_STATE_POSTURES)
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
        let mut mapping: Vec<(i32, i32)> = Vec::with_capacity(pairs.len());
        for pair in pairs {
            let pair = pair.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if let Some((state, posture)) = posture_pair(&pair) {
                match mapping.binary_search_by_key(&state, |(key, _)| *key) {
                    Ok(index) => mapping[index].1 = posture,
                    Err(index) => mapping.insert(index, (state, posture)),
                }
            }
        }
        let manager = attached.device_state_manager().map_err(Error::into_callback_failure)?;
        let owner = Arc::new_cyclic(|owner| Self {
            manager,
            callback: Arc::new(DeviceCallback(owner.clone())),
            mapping: mapping.into_boxed_slice(),
            listeners: Mutex::new(Vec::new()),
        });
        owner.manager.register_bound_callback(executor, owner.callback.clone(), context.source_binding())?;
        Ok(owner)
    }

    /// The original SystemUI registration only reports future updates.
    pub(crate) fn add_callback(&self, listener: Arc<PostureListener>) {
        self.listeners.lock().push(listener);
    }

    pub(crate) fn remove_callback(&self, listener: &Arc<PostureListener>) {
        self.listeners.lock().retain(|registered| !Arc::ptr_eq(registered, listener));
    }
}

impl Drop for DevicePostureController {
    fn drop(&mut self) { self.manager.unregister_callback(&self.callback); }
}

fn posture_pair(value: &str) -> Option<(i32, i32)> {
    let (state, posture) = value.trim_end_matches(':').split_once(':')?;
    let state: Vec<u16> = state.encode_utf16().collect();
    let posture: Vec<u16> = posture.encode_utf16().collect();
    Some((native_decimal_parse::i32_from_utf16(&state)?, native_decimal_parse::i32_from_utf16(&posture)?))
}
