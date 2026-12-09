// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original TestProtocol's mutable sensor-rotation field for this APP image.
use std::sync::atomic::{AtomicBool, Ordering};
pub struct TestProtocolStatics {
    disable_sensor_rotation: AtomicBool,
}
impl TestProtocolStatics {
    pub fn new() -> Self {
        Self {
            disable_sensor_rotation: AtomicBool::new(false),
        }
    }
    pub fn disable_sensor_rotation(&self) -> bool {
        self.disable_sensor_rotation.load(Ordering::Relaxed)
    }
}
