// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/vibrator/InputDeviceDelegate.java
// Copyright (C) 2020 The Android Open Source Project

//! InputDeviceDelegate's original constructor. InputManager is NOT queried here: that lookup
//! belongs to onSystemReady under mLock, after the real Input service exists.
//! No device query, registration, vibration or system-ready API is implemented by a default.
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_handler_runtime::Handler;
use native_monitor_client::Monitor;

/// Service-local original Context/Handler/lock identity, with no private input owner or worker.
/// The original null InputManager, false flag and empty device collection have no storage or
/// exposed operation yet. Their material representation accompanies the real phase-500 path;
/// this constructor does not claim that the input-listener/delegation path is complete.
pub struct InputDeviceDelegate {
    _lock: Monitor,
    _handler: Handler,
    _context: NativeApplicationContext,
}
impl InputDeviceDelegate {
    /// Retains the exact Context and Handler supplied by VibratorManagerService.
    /// Does not select the main/background Handler or perform a premature service lookup.
    pub fn new(context: NativeApplicationContext, handler: Handler) -> Self {
        Self { _lock: Monitor::new(), _handler: handler, _context: context }
    }
}
