// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! RecoverableKeyStoreManager's original synchronized getInstance/construction path.
//! No LockSettings Binder readiness or crypto/session/scheduling operations are exposed here.
use crate::locksettings_storage::{ApplicationKeyStorage, CleanupError, CleanupManager, DatabaseContext,
    PlatformKeyManager, RecoverableKeyStoreDb, RecoverySnapshotStorage, SnapshotError};
use native_framework::native_content_settings_client::{NativeRecoverableKeyStoreSettingsClient, RecoverableKeyStoreFlagError};
use native_framework::native_context_impl::{ApplicationContext, NativeApplicationContext};
use native_monitor_client::Monitor;
use native_framework::native_sqlite_runtime_client::DatabaseError;
#[cfg(native_services_image)]
use native_framework::native_thread_pool_executor::RustScheduledPool as ScheduledThreadPool;
#[cfg(not(native_services_image))]
use native_thread_pool_executor_client::ScheduledThreadPool;
use once_cell::sync::Lazy;
use std::{cell::RefCell, collections::{BTreeMap, BTreeSet}, sync::Arc};

/// Original uncaught construction failures, not a disabled-feature or empty-database fallback.
#[derive(Debug)]
pub enum RecoverableManagerError {
    /// OpenHelper/SQLite failure and its original classification.
    Database(DatabaseError),
    /// Actual Settings/property failure before the optional remote-session store is selected.
    FeatureFlag(RecoverableKeyStoreFlagError),
    /// Environment/File construction failure.
    Snapshot(SnapshotError),
    /// UserManager/null-reference/database/ordered cleanup failure.
    Cleanup(CleanupError),
}

struct ContextDatabase(NativeApplicationContext);
impl DatabaseContext for ContextDatabase {
    fn database_path(&self, name: &[u16]) -> Result<Vec<u16>, DatabaseError> {
        self.0.get_database_path_utf16(name).map(|file| file.as_utf16().to_vec())
            .map_err(DatabaseError::from_context)
    }
}

// These original stores are empty at construction. No producer/lookup/session API is admitted
// yet: uninhabited entries prevent creating dummy sessions, keys or PendingIntents. They do not
// turn a future lookup into a constant "missing" answer. Real producers must define the entry
// ownership and original operations before exposing any such API; empty arrays do not pull in
// Java crypto/class-loading or Binder PendingIntent construction as dependencies by themselves.
enum RecoverySessionEntry {}
enum RemoteSessionEntry {}
enum SnapshotListenerEntry {}
struct RecoverySessionStorage { _by_uid: BTreeMap<i32, Vec<RecoverySessionEntry>> }
struct RemoteLockscreenValidationSessionStorage {
    _monitor: Monitor,
    _by_user: BTreeMap<i32, RemoteSessionEntry>,
}
struct RecoverySnapshotListenersStorage {
    _monitor: Monitor,
    _intents: BTreeMap<i32, SnapshotListenerEntry>,
    _pending: BTreeSet<i32>,
}
// The original generator owns the same DB. Its private Conscrypt AES wrapper constructor does
// no RNG work, and generateAndStoreKey explicitly initializes 256 bits before generation.
// Native generation/wrapping must use the original crypto owner when that path is admitted;
// this construction-only object exposes no key-generation or availability-success substitute.
struct RecoverableKeyGenerator { _database: Arc<RecoverableKeyStoreDb> }

/// Original singleton identity and all retained construction dependencies. This is NOT the
/// published LockSettings service or proof that its later recovery/crypto APIs are implemented.
pub struct RecoverableKeyStoreManager {
    _context: Option<ApplicationContext>,
    _database: Arc<RecoverableKeyStoreDb>,
    _sessions: RecoverySessionStorage,
    _executor: ScheduledThreadPool,
    _snapshots: Arc<RecoverySnapshotStorage>,
    _listeners: RecoverySnapshotListenersStorage,
    _platform_keys: PlatformKeyManager,
    _application_keys: Arc<ApplicationKeyStorage>,
    _cleanup: CleanupManager,
    _generator: RecoverableKeyGenerator,
    _remote_sessions: Option<RemoteLockscreenValidationSessionStorage>,
}
struct Singleton {
    monitor: Monitor,
    value: RefCell<Option<Arc<RecoverableKeyStoreManager>>>,
}
// All reference reads/writes are under the original recursive class monitor. No RefCell borrow
// crosses a callback or final reference release; reentrant construction retains AOSP ordering.
unsafe impl Sync for Singleton {}
static INSTANCE: Lazy<Singleton> = Lazy::new(|| Singleton {
    monitor: Monitor::new(), value: RefCell::new(None),
});

impl RecoverableKeyStoreManager {
    /// Original getInstance. No value is published if any construction/verification step fails.
    /// # Safety
    /// Call at the original system-server construction point with its actual Context/Settings
    /// attachment. Current Thread/group and rooted Application initialization are complete.
    pub unsafe fn get_instance(context: &NativeApplicationContext,
        settings: &NativeRecoverableKeyStoreSettingsClient)
        -> Result<Arc<Self>, RecoverableManagerError> {
        let _guard = INSTANCE.monitor.enter();
        if let Some(value) = INSTANCE.value.borrow().as_ref() { return Ok(value.clone()); }
        let database = Arc::new(RecoverableKeyStoreDb::new(Arc::new(ContextDatabase(context.clone())))
            .map_err(RecoverableManagerError::Database)?);
        let remote_sessions = if settings.lockscreen_transfer_enabled()
            .map_err(RecoverableManagerError::FeatureFlag)? {
            Some(RemoteLockscreenValidationSessionStorage {
                _monitor: Monitor::new(), _by_user: BTreeMap::new(),
            })
        } else { None };
        let platform_keys = PlatformKeyManager::get_instance(context, database.clone());
        let application_keys = Arc::new(ApplicationKeyStorage::get_instance());
        let snapshots = Arc::new(RecoverySnapshotStorage::new_instance()
            .map_err(RecoverableManagerError::Snapshot)?);
        let cleanup = CleanupManager::get_instance(context.application_context(), snapshots.clone(),
            database.clone(), application_keys.clone()).map_err(RecoverableManagerError::Cleanup)?;

        // Original new-expression argument evaluation order. The test-certificate helper is
        // stateless and its constructor does no work; no certificate/provider is initialized.
        let application_context = context.application_context();
        let sessions = RecoverySessionStorage { _by_uid: BTreeMap::new() };
        #[cfg(native_services_image)]
        let executor = ScheduledThreadPool::new_default(1).expect("original RKS constant core size");
        #[cfg(not(native_services_image))]
        let executor = ScheduledThreadPool::new(1).expect("original RKS constant core size");
        let listeners = RecoverySnapshotListenersStorage { _monitor: Monitor::new(),
            _intents: BTreeMap::new(), _pending: BTreeSet::new() };
        cleanup.verify_known_users().map_err(RecoverableManagerError::Cleanup)?;
        let generator = RecoverableKeyGenerator { _database: database.clone() };
        let value = Arc::new(Self { _context: application_context, _database: database,
            _sessions: sessions, _executor: executor, _snapshots: snapshots, _listeners: listeners,
            _platform_keys: platform_keys, _application_keys: application_keys, _cleanup: cleanup,
            _generator: generator, _remote_sessions: remote_sessions });
        let previous = INSTANCE.value.replace(Some(value.clone()));
        drop(previous); // Release outside the RefCell borrow, still under the original monitor.
        Ok(value)
    }
}
