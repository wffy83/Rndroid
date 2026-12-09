// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/locksettings/recoverablekeystore/storage/ApplicationKeyStorage.java
// Copyright (C) 2017 The Android Open Source Project

//! ApplicationKeyStorage's deletion path. The original KeyStoreProxy must be supplied by the
//! AndroidKeyStore owner; no fallback implementation or private key database is provided here.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use std::{error::Error, sync::Arc};

use crate::locksettings_storage::key_store_proxy::{KeyStoreDeleteError, KeyStoreProxy, KeyStoreProxyImpl};

/// ApplicationKeyStorage's outgoing failure. This is not a complete Throwable/stack model.
#[derive(Debug)]
pub enum ApplicationKeyError {
    /// Original ServiceSpecificException, which does not support exception chaining.
    ServiceSpecific {
        /// RecoveryController.ERROR_SERVICE_INTERNAL_ERROR.
        code: i32,
        /// Original KeyStoreException.getMessage, not its toString or cause.
        message: Option<Vec<u16>>,
    },
    /// Uncaught original runtime failure.
    Runtime(Box<dyn Error + Send + Sync>),
}

/// Application aliases remain owned by the original AndroidKeyStore proxy, not by RKS SQLite.
pub struct ApplicationKeyStorage { key_store: Arc<dyn KeyStoreProxy> }
impl ApplicationKeyStorage {
    /// Original getInstance/default namespace. Shared Binder/Throwable gaps still prevent
    /// treating this unintegrated constructor as verified service readiness.
    pub fn get_instance() -> Self {
        Self::new(Arc::new(KeyStoreProxyImpl::load()))
    }
    /// Original constructor. The caller must provide the loaded default-application KeyStore.
    pub fn new(key_store: Arc<dyn KeyStoreProxy>) -> Self { Self { key_store } }

    /// Original deleteEntry: log, build the full alias, delete, catch only KeyStoreException.
    pub fn delete_entry(&self, user_id: i32, uid: i32, alias: Option<&[u16]>)
        -> Result<(), ApplicationKeyError> {
        let null_alias: Vec<u16> = "null".to_utf16_vec();
        let alias = alias.unwrap_or(&null_alias);
        let mut message: Vec<u16> = format!("Del {user_id}/{uid}/").to_utf16_vec();
        message.extend_from_slice(alias);
        native_framework::native_log_println::println(4,
            &"RecoverableAppKeyStore".to_utf16_vec(), &message);
        let mut internal_alias: Vec<u16> = format!(
            "com.android.server.locksettings.recoverablekeystore/application/{user_id}/{uid}/")
            .to_utf16_vec();
        internal_alias.extend_from_slice(alias);
        self.key_store.delete_entry(&internal_alias).map_err(|error| match error {
            KeyStoreDeleteError::KeyStore { message, .. } =>
                ApplicationKeyError::ServiceSpecific { code: 22, message },
            KeyStoreDeleteError::Runtime(error) => ApplicationKeyError::Runtime(error),
        })
    }
}
