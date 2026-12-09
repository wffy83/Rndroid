// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/hardware/fingerprint/Fingerprint.java
// Copyright (C) 2015 The Android Open Source Project

//! Original Fingerprint/Identifier object, in the shared Framework package. The
//! mutable name/device fields belong to this same allocation, not the service cache.
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicI64, Ordering};

/// Selected original BiometricAuthenticator.Identifier calls used by user state.
pub trait Identifier: Send + Sync {
    /// Original getBiometricId.
    fn biometric_id(&self) -> i32;
    /// Original nullable CharSequence; reached producers supply immutable String units.
    fn name(&self) -> Option<Arc<[u16]>>;
    /// Original setName on this same object.
    fn set_name(&self, name: Option<Arc<[u16]>>);
}

/// Original android.hardware.fingerprint.Fingerprint constructor and fields.
pub struct Fingerprint {
    name: Mutex<Option<Arc<[u16]>>>,
    group_id: i32,
    finger_id: i32,
    device_id: AtomicI64,
}
impl Fingerprint {
    /// Original four-argument constructor; no name normalization or null substitution.
    pub fn new(name: Option<Arc<[u16]>>, group_id: i32, finger_id: i32, device_id: i64)
        -> Arc<Self> {
        Arc::new(Self { name: Mutex::new(name), group_id, finger_id,
            device_id: AtomicI64::new(device_id) })
    }
    /// Original getGroupId.
    pub fn group_id(&self) -> i32 { self.group_id }
    /// Original Identifier.getDeviceId.
    pub fn device_id(&self) -> i64 { self.device_id.load(Ordering::Relaxed) }
    /// Original Identifier.setDeviceId; it does not replace this Fingerprint.
    pub fn set_device_id(&self, value: i64) { self.device_id.store(value, Ordering::Relaxed); }
    /// FingerprintUserState.getCopy creates a new Fingerprint retaining the same
    /// immutable original name String, never aliasing this object's mutable name slot.
    pub fn copied(&self) -> Arc<Self> {
        Self::new(self.name(), self.group_id, self.finger_id, self.device_id())
    }
}
impl Identifier for Fingerprint {
    fn biometric_id(&self) -> i32 { self.finger_id }
    fn name(&self) -> Option<Arc<[u16]>> {
        self.name.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
    fn set_name(&self, name: Option<Arc<[u16]>>) {
        let previous = std::mem::replace(&mut *self.name.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), name);
        drop(previous);
    }
}
