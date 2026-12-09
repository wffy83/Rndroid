// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/locksettings/recoverablekeystore/KeyStoreProxy.java
// Copyright (C) 2017 The Android Open Source Project

//! Original RKS KeyStoreProxy/KeyStoreProxyImpl, shared by PlatformKeyManager and ApplicationKeyStorage.
use std::error::Error;

/// Original KeyStoreProxy.deleteEntry failure categories, before ApplicationKeyStorage's catch.
#[derive(Debug)]
pub enum KeyStoreDeleteError {
    /// java.security.KeyStoreException: retain the nullable message and original cause.
    KeyStore {
        /// Original getMessage, including UTF-16 and null.
        message: Option<Vec<u16>>,
        /// Owned original failure, not its formatted replacement.
        cause: Box<dyn Error + Send + Sync>,
    },
    /// Runtime failures are not caught by ApplicationKeyStorage.
    Runtime(Box<dyn Error + Send + Sync>),
}

/// Original RecoverableKeyStore KeyStoreProxy interface, limited to its admitted deletion call.
pub trait KeyStoreProxy: Send + Sync {
    /// Deletes the supplied complete alias in the already-loaded AndroidKeyStore namespace.
    fn delete_entry(&self, alias: &[u16]) -> Result<(), KeyStoreDeleteError>;
}

// Original KeyStoreProxyImpl, using the loaded shared AndroidKeyStore instead of a local key map.
pub(super) struct KeyStoreProxyImpl(native_framework::native_android_keystore_client::AndroidKeyStore);
impl KeyStoreProxy for KeyStoreProxyImpl {
    fn delete_entry(&self, alias: &[u16]) -> Result<(), KeyStoreDeleteError> {
        self.0.delete_entry(alias).map_err(|error| {
            if error.is_key_store_exception() {
                KeyStoreDeleteError::KeyStore { message: error.message(), cause: Box::new(error) }
            } else { KeyStoreDeleteError::Runtime(Box::new(error)) }
        })
    }
}

impl KeyStoreProxyImpl {
    /// Each call constructs a new loaded AndroidKeyStore/KeyStore2, not a global service cache.
    pub(super) fn load() -> Self {
        Self(native_framework::native_android_keystore_client::AndroidKeyStore::load(-1))
    }
}
