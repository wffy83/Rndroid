// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Launcher InstanceIdSequence and its own original SecureRandom.
//! Security/provider/SPI/RNG state never lives in this APP.
use super::instance_id::{InstanceId, INSTANCE_ID_MAX};
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;
pub struct InstanceIdSequence {
    random: native_message_digest_sdk::SecureRandom,
    maximum: i32,
}
impl InstanceIdSequence {
    pub fn new() -> Result<Self, CallbackFailure> { Self::with_maximum(INSTANCE_ID_MAX) }
    pub fn with_maximum(maximum: i32) -> Result<Self, CallbackFailure> {
        // The original field initializer precedes the constructor's clamp.
        let random = native_message_digest_sdk::SecureRandom::new()?;
        let maximum = native_java_math_sdk::min_int(native_java_math_sdk::max_int(1, maximum), INSTANCE_ID_MAX);
        Ok(Self { random, maximum })
    }
    pub fn new_instance_id(&self) -> Result<Arc<InstanceId>, CallbackFailure> {
        let value = 1_i32.wrapping_add(self.random.next_int(self.maximum)?);
        Ok(InstanceId::new(value))
    }
}
