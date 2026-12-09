// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/locksettings/ManagedProfilePasswordCache.java
// Copyright (C) 2020 The Android Open Source Project

//! ManagedProfilePasswordCache's original empty encrypted-password cache.
use native_framework::native_android_keystore_client::AndroidKeyStore;
use native_monitor_client::Monitor;
use std::{collections::BTreeMap, sync::Arc};

/// Retains LSS's exact loaded KeyStore, not another namespace/cache instance.
/// Encrypt/retrieve/remove APIs await their original crypto path; none are faked here.
pub struct ManagedProfilePasswordCache {
    _passwords_monitor: Monitor,
    _encrypted_passwords: BTreeMap<i32, Vec<u8>>,
    _key_store: Arc<AndroidKeyStore>,
}
impl ManagedProfilePasswordCache {
    /// Original constructor performs no lookup, key generation or RNG call.
    pub fn new(key_store: Arc<AndroidKeyStore>) -> Self {
        Self { _passwords_monitor: Monitor::new(), _encrypted_passwords: BTreeMap::new(),
            _key_store: key_store }
    }
}
