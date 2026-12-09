// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Launcher InstanceId value, including its signed constructor clamp.
use std::sync::Arc;
pub const INSTANCE_ID_MAX: i32 = 1 << 20;
pub struct InstanceId(i32);
impl InstanceId {
    pub fn new(id: i32) -> Arc<Self> {
        Arc::new(Self(native_java_math_sdk::min_int(
            native_java_math_sdk::max_int(0, id), INSTANCE_ID_MAX)))
    }
    pub fn id(&self) -> i32 { self.0 }
    pub fn fake_instance_id(id: i32) -> Arc<Self> { Self::new(id) }
}
