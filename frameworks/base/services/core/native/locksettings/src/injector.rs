// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/location/injector/Injector.java
// Copyright (C) 2020 The Android Open Source Project

//! LockSettingsService.Injector: original Context and storage creation callback.
//! This does not construct/publish the unfinished LockSettingsService lifecycle.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::locksettings_storage::{LockSettingsStorage, LockSettingsStrongAuth, SynchronizedStrongAuthTracker,
    StrongAuthError, RecoverableKeyStoreManager, RecoverableManagerError,
    SyntheticPasswordManager, ManagedProfilePasswordCache, RebootEscrowManager, RebootEscrowCallbacks,
    password_slot_manager::PasswordSlotManager};
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_handler_runtime::{Handler, THREAD_PRIORITY_BACKGROUND};
use crate::native_service_thread::ServiceThread;
use native_framework::native_sqlite_runtime_client::DatabaseError;
use std::sync::Arc;

/// Original constructor dependency accessor, not a second service or readiness registry.
pub struct LockSettingsInjector {
    context: NativeApplicationContext,
    thread: Option<ServiceThread>,
    handler: Option<Handler>,
}
impl LockSettingsInjector {
    /// Original feature gate precedes Context.getSystemService, even on cached lookup.
    pub fn fingerprint_manager(&self) -> Result<Option<native_framework::native_context_impl::NativeContextFingerprintManager>,
        native_framework::native_context_impl::NativeBiometricConstructionError> {
        if !self.has_feature("android.hardware.fingerprint")? { return Ok(None); }
        self.context.fingerprint_manager()
    }
    /// Original face feature gate; HAL presence is not the PackageManager feature result.
    pub fn face_manager(&self) -> Result<Option<native_framework::native_context_impl::NativeContextFaceManager>,
        native_framework::native_context_impl::NativeBiometricConstructionError> {
        if !self.has_feature("android.hardware.biometrics.face")? { return Ok(None); }
        self.context.face_manager()
    }
    /// Original unconditional BiometricManager Context lookup.
    pub fn biometric_manager(&self) -> binder::Result<Option<native_framework::native_context_impl::NativeContextBiometricManager>> {
        self.context.biometric_manager()
    }
    fn has_feature(&self, feature: &str) -> binder::Result<bool> {
        self.context.package_manager()?.ok_or_else(|| binder::Status::new_exception_str(
            binder::ExceptionCode::NULL_POINTER, Some("PackageManager is null")))?
            .has_system_feature(Some(feature), 0)
    }
    /// Retains the original LSS Context; does not open databases or start background threads.
    pub fn new(context: NativeApplicationContext) -> Self { Self { context, thread: None, handler: None } }
    /// Original getJavaKeyStore uses SyntheticPasswordCrypto/KeyProperties namespace 103,
    /// distinct from the RKS Platform/Application KeyStore2 instances loaded with namespace -1.
    pub fn java_key_store(&self) -> native_framework::native_android_keystore_client::AndroidKeyStore {
        native_framework::native_android_keystore_client::AndroidKeyStore::load(103)
    }
    /// # Safety
    /// Original LSS construction point after actual Application/Thread initialization. Settings
    /// is the same system Context attachment, never a copied resolver or fabricated flag input.
    pub unsafe fn recoverable_key_store(&self,
        settings: &native_framework::native_content_settings_client::NativeRecoverableKeyStoreSettingsClient)
        -> Result<Arc<RecoverableKeyStoreManager>, RecoverableManagerError> {
        RecoverableKeyStoreManager::get_instance(&self.context, settings)
    }
    /// Original getHandler(getServiceThread()): one lazily started ServiceThread, background
    /// priority and allowIo=true; one conventional synchronous Handler with stable identity.
    pub fn handler(&mut self) -> std::io::Result<Handler> {
        if self.thread.is_none() {
            self.thread = Some(ServiceThread::start("LockSettingsService", THREAD_PRIORITY_BACKGROUND, true)?);
        }
        if self.handler.is_none() {
            self.handler = Some(self.thread.as_ref().unwrap().create_handler(false));
        }
        Ok(self.handler.as_ref().unwrap().clone())
    }
    /// Original constructor uses a separate StrongAuth Handler on the main Looper.
    pub fn strong_auth(&self) -> Result<LockSettingsStrongAuth, StrongAuthError> {
        LockSettingsStrongAuth::new(&self.context)
    }
    /// Original subclass is constructed on the calling Looper, after Storage/User lookups.
    pub fn strong_auth_tracker(&self) -> Result<SynchronizedStrongAuthTracker, StrongAuthError> {
        SynchronizedStrongAuthTracker::new(&self.context)
    }
    /// Original ActivityManager.getService: retain the shared Framework Singleton result.
    /// Construction makes no activity transaction and does not resolve the Native extension.
    pub fn activity_manager(&self) -> binder::Result<Option<binder::SpIBinder>> {
        native_framework::native_activity_manager_framework_client::get_service()
    }
    /// The LSS system Context's own UserManager cache, distinct from RKS's Application cache.
    pub fn user_manager(&self) -> binder::Result<Option<native_framework::native_context_impl::NativeContextUserManager>> {
        self.context.user_manager()
    }
    /// Original Context factory, including its themed outer Context and stable cache identity.
    pub fn notification_manager(&self)
        -> binder::Result<Option<native_framework::native_context_impl::NativeContextNotificationManager>> {
        self.context.notification_manager()
    }
    /// Original nullable mount reference. No StorageManager listener/client construction,
    /// private cache, Binder transaction or user-key query is performed by this accessor.
    /// Operations must use IStorageManager on this exact Binder when they are reached.
    pub fn storage_manager(&self) -> Result<Option<binder::SpIBinder>,
        native_framework::native_framework_service_manager::BinderFailure> {
        native_framework::native_framework_service_manager::get_service("mount")
    }
    /// Original accessor: same Context UserManager cache/Storage, then unloaded slot manager.
    pub fn synthetic_password_manager(&self, storage: Arc<LockSettingsStorage>)
        -> binder::Result<SyntheticPasswordManager> {
        let user_manager = self.user_manager()?;
        Ok(SyntheticPasswordManager::new(self.context.clone(), storage, user_manager, PasswordSlotManager::new()))
    }
    /// Original LSS KeyStore reference; no new load or copied service cache.
    pub fn managed_profile_password_cache(&self, key_store: Arc<native_framework::native_android_keystore_client::AndroidKeyStore>)
        -> ManagedProfilePasswordCache {
        ManagedProfilePasswordCache::new(key_store)
    }
    /// getHandler(getServiceThread()) is evaluated before the escrow constructor/its Injector.
    pub fn reboot_escrow_manager(&mut self, callbacks: Arc<dyn RebootEscrowCallbacks>,
        storage: Arc<LockSettingsStorage>) -> Result<RebootEscrowManager, RebootEscrowConstructionError> {
        let handler = self.handler().map_err(RebootEscrowConstructionError::Thread)?;
        RebootEscrowManager::new(self.context.clone(), callbacks, storage, handler)
            .map_err(RebootEscrowConstructionError::Context)
    }
    /// Original getStorage creates a new storage and then installs its onCreate callback.
    pub fn storage(&self) -> Result<LockSettingsStorage, DatabaseError> {
        let storage = LockSettingsStorage::new(self.context.clone())?;
        let cache = storage.cache.clone();
        storage.set_database_on_create_callback(Arc::new(move |database| {
            let disabled = native_framework::native_system_properties::get_boolean("ro.lockscreen.disable.default", false)
                .map_err(|error| DatabaseError::other(&error.to_string()))?;
            if disabled {
                LockSettingsStorage::write_key_value_in(database, &cache,
                    Some(&"lockscreen.disabled".to_utf16_vec()), Some(&[49]), 0)?;
            }
            Ok(())
        }));
        Ok(storage)
    }
}

/// Original constructor failures, before readiness/publication or escrow operations.
#[derive(Debug)]
pub enum RebootEscrowConstructionError {
    /// Actual ServiceThread start failure, never replaced with another executor.
    Thread(std::io::Error),
    /// Actual Context UserManager lookup failure.
    Context(binder::Status),
}
impl std::fmt::Display for RebootEscrowConstructionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self { Self::Thread(error) => error.fmt(f), Self::Context(error) => error.fmt(f) }
    }
}
impl std::error::Error for RebootEscrowConstructionError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self { Self::Thread(error) => Some(error), Self::Context(error) => Some(error) }
    }
}
