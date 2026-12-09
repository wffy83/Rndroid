// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/locksettings/recoverablekeystore/PlatformKeyManager.java
// Copyright (C) 2017 The Android Open Source Project

//! Original PlatformKeyManager construction, before any platform-key generation or authentication.
use crate::locksettings_storage::{RecoverableKeyStoreDb, key_store_proxy::{KeyStoreProxy, KeyStoreProxyImpl}};
use native_framework::native_context_impl::{ApplicationContext, NativeApplicationContext};
use std::sync::Arc;

/// RKS's independent platform-key manager. The construction path performs no daemon request,
/// Keyguard lookup, random generation or database access. Those operations are not exposed here.
pub struct PlatformKeyManager {
    // Original fields retained for subsequent methods, not replaced with a private Context or
    // key database. Application identity is rooted by the actual ActivityThread for process life.
    #[allow(dead_code)]
    context: Option<ApplicationContext>,
    #[allow(dead_code)]
    key_store: Arc<dyn KeyStoreProxy>,
    #[allow(dead_code)]
    database: Arc<RecoverableKeyStoreDb>,
}
impl PlatformKeyManager {
    /// Original getInstance is NOT a singleton. Context.getApplicationContext precedes loading
    /// a new AndroidKeyStore; Platform/Application must not share their KeyStore2 cache objects.
    pub fn get_instance(context: &NativeApplicationContext, database: Arc<RecoverableKeyStoreDb>) -> Self {
        let application = context.application_context();
        let key_store = Arc::new(KeyStoreProxyImpl::load());
        Self::new(application, key_store, database)
    }
    /// Original injectable constructor; it only stores the supplied original owner references.
    pub fn new(context: Option<ApplicationContext>, key_store: Arc<dyn KeyStoreProxy>,
        database: Arc<RecoverableKeyStoreDb>) -> Self {
        Self { context, key_store, database }
    }
}
