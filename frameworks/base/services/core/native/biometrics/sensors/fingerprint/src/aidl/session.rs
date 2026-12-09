// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original AidlSession holder. The callback's inward Sensor reference is weak;
//! the actual HAL Binder endpoint supplies the outward Sensor/code lifetime.
use super::{hal::FingerprintSession, sensor::HalSessionCallback};
use std::sync::Arc;

/// Same completed session metadata, committed by Sensor's UserStartedCallback.
pub struct AidlSession {
    version: i32,
    session: Arc<FingerprintSession>,
    user: i32,
    callback: Arc<HalSessionCallback>,
}
impl AidlSession {
    /// Original assignment order; no HAL lookup, registration or alternate cache.
    pub fn new(version: i32, session: Arc<FingerprintSession>, user: i32,
        callback: Arc<HalSessionCallback>) -> Arc<Self> {
        Arc::new(Self { version, session, user, callback })
    }
    /// Same Binder session returned by createSession.
    pub fn session(&self) -> &Arc<FingerprintSession> { &self.session }
    /// Original user whose session was committed, including USER_NULL comparisons.
    pub fn user_id(&self) -> i32 { self.user }
    /// Original version >= 2 context-method capability.
    pub fn has_context_methods(&self) -> bool { self.version >= 2 }
    /// Same logical callback, not a second Stub or Binder registration.
    pub fn callback(&self) -> &Arc<HalSessionCallback> { &self.callback }
}
