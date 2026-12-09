// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/locksettings/RebootEscrowManager.java
// Copyright (C) 2020 The Android Open Source Project

//! RebootEscrowManager/Injector construction before any provider/key/network/wake-lock access.
use crate::locksettings_storage::LockSettingsStorage;
use native_framework::native_context_impl::{NativeApplicationContext, NativeContextUserManager};
use native_framework::native_handler_runtime::Handler;
use native_monitor_client::Monitor;
use std::sync::Arc;
use std::sync::Mutex;
use native_framework::native_lock_settings_internal::RebootEscrowListener;

/// Typed reference to the original LSS callback object. Construction only retains it; it does
/// not invoke isUserSecure/onRebootEscrowRestored. Add those operations together with their
/// actual restore producer/consumer, not as artificial construction dependencies or fake APIs.
pub trait RebootEscrowCallbacks: Send + Sync {}
struct RebootEscrowKeyStoreManager { _key_store_lock: Monitor }
impl RebootEscrowKeyStoreManager {
    fn new() -> Self {
        // The original class has no loaded KeyStore field. Namespace 120 is selected only
        // inside get/generate/clear operations, never eagerly at construction.
        Self { _key_store_lock: Monitor::new() }
    }
}
struct Injector {
    _context: NativeApplicationContext,
    _storage: Arc<LockSettingsStorage>,
    key_store: Arc<RebootEscrowKeyStoreManager>,
    // Original provider is null until its actual lazy selection entry.
}
#[derive(Clone, Copy)]
struct RebootEscrowEvent {
    _event_id: i32, _user_id: Option<i32>, _wall_time: i64, _timestamp: i64,
}
struct RebootEscrowEventLog { _entries: [Option<RebootEscrowEvent>; 16], _next_index: usize }
/// Original constructor state/retained dependencies, not an escrow readiness service.
pub struct RebootEscrowManager {
    _key_generation_lock: Monitor,
    _injector: Injector,
    _callbacks: Arc<dyn RebootEscrowCallbacks>,
    _storage: Arc<LockSettingsStorage>,
    _user_manager: Option<NativeContextUserManager>,
    _events: RebootEscrowEventLog,
    _key_store: Arc<RebootEscrowKeyStoreManager>,
    _handler: Handler,
    _load_error: i32,
    _wanted: bool,
    _ready: bool,
    _timed_out: bool,
    _load_with_retry: bool,
    // Listener field is independent of prepare/provider/key selection.
    #[allow(dead_code)] // Retained for the original later readiness-change Handler callback.
    listener: Mutex<Option<Arc<dyn RebootEscrowListener>>>,
    // Pending key/WakeLock/NetworkCallback remain uninitialized. No constant-null
    // implementation of their unimplemented producer/consumer APIs is supplied.
}
impl RebootEscrowManager {
    /// Original Injector first, then UserManager, empty event ring, same key manager/Handler.
    /// Lookup errors propagate; a null UserManager stays null until an actual dereference.
    pub(in crate::locksettings_storage) fn new(context: NativeApplicationContext, callbacks: Arc<dyn RebootEscrowCallbacks>,
        storage: Arc<LockSettingsStorage>, handler: Handler) -> binder::Result<Self> {
        let injector = Injector { _context: context.clone(), _storage: storage.clone(),
            key_store: Arc::new(RebootEscrowKeyStoreManager::new()) };
        let key_generation_lock = Monitor::new();
        let user_manager = context.user_manager()?;
        let events = RebootEscrowEventLog { _entries: [None; 16], _next_index: 0 };
        let key_store = injector.key_store.clone();
        Ok(Self { _key_generation_lock: key_generation_lock, _injector: injector,
            _callbacks: callbacks, _storage: storage, _user_manager: user_manager, _events: events,
            _key_store: key_store, _handler: handler, _load_error: 0, _wanted: false, _ready: false,
            _timed_out: false, _load_with_retry: false, listener: Mutex::new(None) })
    }

    /// Original RebootEscrowManager.setRebootEscrowListener is only a field assignment.
    pub(in crate::locksettings_storage) fn set_reboot_escrow_listener(&self, listener: Arc<dyn RebootEscrowListener>) {
        let old = self.listener.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .replace(listener);
        drop(old);
    }

    /// Original phase-550 load entry. AOSP first enumerates users and only schedules the
    /// asynchronous provider path when escrow material exists. The diagnostic image has no
    /// reboot-escrow feature/provider; preserve that empty-data fast path and keep a real
    /// provider request explicit until its file/key/network callbacks are wired.
    pub(in crate::locksettings_storage) fn load_reboot_escrow_data_if_available(
        &self,
    ) -> Result<(), crate::locksettings_storage::LockSettingsReadyError> {
        let package = self._injector._context.package_manager()
            .map_err(crate::locksettings_storage::LockSettingsReadyError::Context)?
            .ok_or_else(|| crate::locksettings_storage::LockSettingsReadyError::Context(
                binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                    Some("PackageManager is null"))))?;
        let supported = package.has_system_feature(
            Some("android.hardware.reboot_escrow"), 0)
            .map_err(crate::locksettings_storage::LockSettingsReadyError::Context)?;
        if !supported {
            native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM, "RebootEscrowManager",
                "No reboot escrow provider feature; skipping empty escrow load");
            return Ok(());
        }
        let data_root = native_framework::native_environment_root::data_platform_path()
            .map_err(|error| crate::locksettings_storage::LockSettingsReadyError::Resources(error.to_string()))?;
        let users = self._user_manager.as_ref().ok_or(
            crate::locksettings_storage::LockSettingsReadyError::Pending("reboot escrow UserManager"))?
            .users().map_err(crate::locksettings_storage::LockSettingsReadyError::Context)?;
        let has_data = users.into_iter().any(|user| data_root.join("system_de")
            .join(user.id.to_string()).join("reboot.escrow.key").is_file());
        if !has_data {
            native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM, "RebootEscrowManager",
                "No reboot escrow data found; skipping empty escrow load");
            return Ok(());
        }
        Err(crate::locksettings_storage::LockSettingsReadyError::Pending(
            "reboot escrow provider/file/key restore"))
    }
    /// Original callToRebootEscrowIfNeeded starts with mRebootEscrowWanted; a normal boot
    /// without a prepareRebootEscrow request returns before touching provider, keys or disk.
    pub(in crate::locksettings_storage) fn call_to_reboot_escrow_if_needed(&self, _user: i32, _version: u8,
        _synthetic_password: &[u8]) -> Result<(), &'static str> {
        if !self._wanted { return Ok(()); }
        Err("RebootEscrowManager requested escrow storage/provider path")
    }
}
