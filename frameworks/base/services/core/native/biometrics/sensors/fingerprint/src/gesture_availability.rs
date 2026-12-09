// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original GestureAvailabilityDispatcher object selected by FingerprintService.
//! The acquisition/registered-client Binder API is not yet selected by this startup
//! path; it is not reported as registered or successful by this constructor.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_biometric_sensors::scheduler::GestureAvailability;
use native_framework::{native_handler_runtime::CallbackFailure, native_log_output};
use std::collections::HashMap;
use std::sync::Mutex;

struct Fields { active_sensors: HashMap<i32, bool>, is_active: bool }
pub(in crate::fingerprint_provider) struct GestureAvailabilityDispatcher { fields: Mutex<Fields> }
impl GestureAvailabilityDispatcher {
    pub(in crate::fingerprint_provider) fn new() -> Self {
        Self { fields: Mutex::new(Fields { active_sensors: HashMap::new(), is_active: false }) }
    }
}
impl GestureAvailability for GestureAvailabilityDispatcher {
    fn mark_sensor_active(&self, sensor: i32, active: bool) -> Result<(), CallbackFailure> {
        let change = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.active_sensors.insert(sensor, active);
            let next = fields.active_sensors.values().any(|active| *active);
            (next != fields.is_active).then_some((fields.is_active, next))
        };
        if let Some((previous, next)) = change {
            native_log_output::debug_nullable(3, Some(&"GestureAvailabilityTracker".to_utf16_vec()),
                Some(&format!("Notifying gesture availability, active={previous}").to_utf16_vec()))?;
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_active = next;
            // No addClientActiveCallback transaction is admitted by the selected
            // service interface yet. Its original empty CopyOnWriteArrayList has
            // no invocations here. A future registration must pair that real API
            // and its callback/death/error loop, not turn this into a success stub.
        }
        Ok(())
    }
}
