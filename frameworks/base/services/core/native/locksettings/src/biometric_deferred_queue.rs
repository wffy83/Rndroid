// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/locksettings/BiometricDeferredQueue.java
// Copyright (C) 2020 The Android Open Source Project

//! BiometricDeferredQueue construction: retained SP/Handler and three separate empty lists.
use crate::locksettings_storage::SyntheticPasswordManager;
use native_framework::native_handler_runtime::Handler;
use std::sync::{Arc, Mutex};
use native_framework::native_context_impl::{NativeContextFingerprintManager, NativeContextFaceManager,
    NativeContextBiometricManager};

// No successful-authentication producer yet. Never synthesize a GateKeeper password or HAT.
enum UserAuthInfo {}
/// Original deferred-queue owner; construction posts no work and discovers no sensors.
pub struct BiometricDeferredQueue {
    _sp_manager: Arc<SyntheticPasswordManager>,
    _handler: Handler,
    _fingerprint_resets: Vec<UserAuthInfo>,
    _face_resets: Vec<UserAuthInfo>,
    _biometric_resets: Vec<UserAuthInfo>,
    fingerprint_manager: Mutex<Option<NativeContextFingerprintManager>>,
    face_manager: Mutex<Option<NativeContextFaceManager>>,
    biometric_manager: Mutex<Option<NativeContextBiometricManager>>,
    // Face task remains null until a successful-authentication producer is admitted.
}
impl BiometricDeferredQueue {
    /// Same supplied Handler identity, not a newly derived Handler or queue.
    pub fn new(sp_manager: Arc<SyntheticPasswordManager>, handler: Handler) -> Self {
        Self { _sp_manager: sp_manager, _handler: handler, _fingerprint_resets: Vec::new(),
            _face_resets: Vec::new(), _biometric_resets: Vec::new(),
            fingerprint_manager: Mutex::new(None), face_manager: Mutex::new(None),
            biometric_manager: Mutex::new(None) }
    }
    /// Original systemReady only assigns the three nullable manager references, in order.
    /// Short Rust reference locks do not introduce an Android monitor or dispatch work.
    pub fn system_ready(&self, fingerprint: Option<NativeContextFingerprintManager>,
        face: Option<NativeContextFaceManager>, biometric: Option<NativeContextBiometricManager>) {
        // FingerprintManager is a real retained Framework instance. Assign at the original
        // point and release the replaced manager outside the temporary reference lock.
        let old = std::mem::replace(&mut *self.fingerprint_manager.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), fingerprint);
        drop(old);
        // Face's selected constructor is still unpaired, so this forward type has no Some.
        *self.face_manager.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = face;
        let old = std::mem::replace(&mut *self.biometric_manager.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), biometric);
        drop(old);
    }
}
