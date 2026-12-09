// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/biometrics/sensors/SensorList.java
// Copyright (C) 2023 The Android Open Source Project

//! Original SensorList: SparseArray membership and the SAME ActivityManager observer.
//! The list owns sensors, not a second user registry, Handler or HAL session.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::Strong;
use native_framework::native_activity_manager_framework_client::INativeActivityManager;
use native_framework::native_activity_manager_framework_client::user_switch::{
    synchronous_observer, SynchronousUserSwitchCallbacks,
};
use native_framework::native_handler_runtime::CallbackFailure;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

/// The modality provider's original sensor collection, ordered by signed sensor ID.
pub struct SensorList<S> {
    sensors: Mutex<BTreeMap<i32, Arc<S>>>,
    activity_manager: Strong<dyn INativeActivityManager>,
}

impl<S> SensorList<S> {
    /// Original constructor captures ActivityManager once, without registering observers.
    pub fn new(activity_manager: Strong<dyn INativeActivityManager>) -> Self {
        Self { sensors: Mutex::new(BTreeMap::new()), activity_manager }
    }

    /// Original put precedes registerUserSwitchObserver and its synchronous USER_SYSTEM
    /// callback. Failure leaves the inserted sensor and any accepted observer intact.
    /// The caller supplies the real provider's callback/root, never a replacement generation.
    pub fn add_sensor(&self, sensor_id: i32, sensor: Arc<S>, session_user: i32,
        callback: Arc<dyn SynchronousUserSwitchCallbacks>) -> Result<(), CallbackFailure> {
        let replaced = self.sensors.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(sensor_id, sensor);
        // The SparseArray has already committed. No private collection lock spans
        // Binder, the initial synchronous callback or replaced-sensor destruction.
        drop(replaced);
        let observer = synchronous_observer(Arc::clone(&callback));
        let result: binder::Result<()> = (|| {
            self.activity_manager.registerUserSwitchObserver(
                Some(&observer.as_binder()), Some("SensorList"))?;
            if session_user == -10000 { callback.on_user_switching(0)?; }
            Ok(())
        })();
        match result {
            Ok(()) => Ok(()),
            Err(status) if native_framework::native_binder_death::is_remote_aidl_exception_status(&status) => {
                // Original SensorList deliberately logs no Throwable argument.
                native_framework::native_log_output::error_nullable(3,
                    Some(&"SensorList".to_utf16_vec()),
                    Some(&"Unable to register user switch observer".to_utf16_vec()))?;
                Ok(())
            },
            Err(status) => Err(native_framework::native_binder_failure_sdk::status_to_callback_failure(status)),
        }
    }

    /// Same current sensor, not a copied state view or independently cached provider.
    pub fn get(&self, sensor_id: i32) -> Option<Arc<S>> {
        self.sensors.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&sensor_id).cloned()
    }

    /// Original SparseArray.contains.
    pub fn contains(&self, sensor_id: i32) -> bool {
        self.sensors.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .contains_key(&sensor_id)
    }

    /// Original SparseArray.size; no collection snapshot is added to provider iteration.
    pub fn size(&self) -> usize {
        self.sensors.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len()
    }

    /// Original getSensorProperties builds a new ordered list of the same
    /// Sensor objects. Membership is assigned only during Provider construction;
    /// this native copy keeps those actual references, not independent properties.
    pub fn values(&self) -> Vec<Arc<S>> {
        self.sensors.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .values().cloned().collect()
    }

    /// Original keyAt/valueAt fetch at this iteration point, while retaining the actual
    /// sensor through its caller's operation. Provider loops re-read size on each iteration.
    pub fn at(&self, position: usize) -> Result<(i32, Arc<S>), CallbackFailure> {
        self.sensors.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter().nth(position).map(|(id, sensor)| (*id, Arc::clone(sensor)))
            .ok_or_else(|| native_framework::native_throwable_sdk::array_index_out_of_bounds_message(
                Some(&format!("Array index out of range: {position}").to_utf16_vec())))
    }
}
