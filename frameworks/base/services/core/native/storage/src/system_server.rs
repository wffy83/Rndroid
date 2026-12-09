// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Production system_server composition for StorageManager's process/AppData projection.
//!
//! Android 14 `StorageManagerService` owns one default-priority `HandlerThread` named
//! `StorageManagerService`. This composition owns that exact one thread and rejects a second
//! production authority in the process. The mutable [`ProcessStorageOwner`] is never exposed:
//! queued producer updates run on that Handler; lifecycle/AppOps updates retain their original
//! synchronous caller and Storage lock. AMS reads the immutable [`ProcessStorageSnapshotAdapter`].

#[cfg(target_os = "android")]
use native_framework::native_package_manager_internal_client;

use super::vold_listener::{
    StorageManagerSystemUnlockedUsersProducer, StorageManagerVoldProducer,
    StorageManagerVoldResetEffectsSource, StorageSessionControllerResetAdapter,
};
use super::cloud_media_provider::CloudMediaProviderState;
use super::{
    AppOpMode, AppOpStorageAction, ApplicationDataPrivateVolumeMount,
    ExternalStorageServiceResetFailureKiller, NativeExternalStorageSessionResetAttachment,
    NativeStorageSessionControllerResetAttachment, PackageAppOpsFacts, ProcessStorageConfig,
    ProcessStorageError, ProcessStorageOwner, ProcessStorageSnapshotAdapter, ProviderAppIds,
    StorageAppOp, StorageUserDataPreparerBatchCompletion,
    UidProcessStorageFacts, VerifiedApplicationBindAppDataPathReceipt,
};
use native_framework::native_handler_runtime::{
    Handler, HandlerExecutor, HandlerThread,
    THREAD_PRIORITY_DEFAULT,
};
use crate::native_package_service::PackageLegacyObbMigrationSource;
use crate::native_user_package_install_user_facts::PackageInstallUserFactsSnapshot;
use crate::native_user_storage_reset_facts::UserStorageResetFactsSource;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, MutexGuard, Weak};
#[path = "process_mount.rs"]
mod process_mount;
#[path = "user_starting.rs"]
mod user_starting;
use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::INativePackageManager::INativePackageManager as StoragePackageService;
use native_appops_service_aidl::aidl::com::android::server::appop::nativeappops::INativeAppOps::INativeAppOps as StorageAppOpsService;

/// Exact API-34 `StorageManagerService.TAG` and HandlerThread name.
pub const STORAGE_MANAGER_THREAD_NAME: &str = "StorageManagerService";

/// Narrow LocalServices edge used by StorageManagerService.systemReady.
pub trait StorageManagerScreenObserverSource: Send + Sync + 'static {
    fn register_screen_observer(
        &self,
        observer: Arc<dyn StorageManagerScreenObserver>,
    ) -> Result<(), String>;
}

pub trait StorageManagerScreenObserver: Send + Sync + 'static {
    fn on_awake_state_changed(&self, is_awake: bool);
    fn on_keyguard_state_changed(&self, is_showing: bool);
}

static STORAGE_MANAGER_PRODUCTION_CLAIMED: AtomicBool = AtomicBool::new(false);

struct StorageManagerProductionClaim;

impl StorageManagerProductionClaim {
    fn acquire() -> io::Result<Arc<Self>> {
        STORAGE_MANAGER_PRODUCTION_CLAIMED
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| {
                io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "StorageManager production authority already exists",
                )
            })?;
        Ok(Arc::new(Self))
    }
}

impl Drop for StorageManagerProductionClaim {
    fn drop(&mut self) {
        STORAGE_MANAGER_PRODUCTION_CLAIMED.store(false, Ordering::Release);
    }
}

/// Failure to enqueue or complete one StorageManager Handler mutation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum StorageManagerMutationError {
    /// Same original failure, including its Throwable/readout/source lifetime.
    Original(native_framework::native_handler_runtime::CallbackFailure),
    Handler(String),
    HandlerExited,
    Bridge(String),
    UserFacts(String),
    ResetEffects(String),
    PackageFacts(String),
    Storage(ProcessStorageError),
}

impl fmt::Display for StorageManagerMutationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Original(error) => fmt::Display::fmt(error, formatter),
            Self::Handler(message) => {
                write!(formatter, "StorageManager Handler rejected work: {message}")
            }
            Self::HandlerExited => formatter
                .write_str("StorageManager Handler exited before completing an accepted mutation"),
            Self::Bridge(message) => {
                write!(formatter, "StorageManager vold bridge failed: {message}")
            }
            Self::UserFacts(message) => {
                write!(
                    formatter,
                    "StorageManager User reset facts are unavailable or stale: {message}"
                )
            }
            Self::ResetEffects(message) => {
                write!(
                    formatter,
                    "StorageManager reset effects are unavailable or stale: {message}"
                )
            }
            Self::PackageFacts(message) => {
                write!(
                    formatter,
                    "StorageManager Package legacy OBB facts are unavailable or stale: {message}"
                )
            }
            Self::Storage(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for StorageManagerMutationError {}

impl StorageManagerMutationError {
    pub(crate) fn into_callback_failure(self)
        -> native_framework::native_handler_runtime::CallbackFailure {
        match self {
            Self::Original(error) => error,
            error => native_framework::native_handler_runtime::CallbackFailure::new(error),
        }
    }
}

impl From<ProcessStorageError> for StorageManagerMutationError {
    fn from(error: ProcessStorageError) -> Self {
        Self::Storage(error)
    }
}

/// Complete vold replay consumed only after a death/reset invalidation has completed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VoldStorageRecoverySnapshot {
    /// Complete `getUnlockedUsers()` result for Storage's local key state. This is deliberately
    /// distinct from `mSystemUnlockedUsers`, which only drives IVold's reset `onUserStarted`
    /// replay and is retained inside the vold producer.
    /// Omitted known users are authoritatively locked.
    pub unlocked_users: BTreeSet<u32>,
    /// Users whose emulated FUSE volume is mounted after legacy OBB migration.
    pub fuse_mounted_users: BTreeSet<u32>,
    /// Complete mounted-writable private-volume sequence, including internal storage (`None`).
    ///
    /// The vector is already in the live VolumeInfo acquisition order for this IVold generation.
    /// Storage must retain that order alongside its UUID lookup indexes; consumers must not derive
    /// a replacement order by sorting UUIDs, hashes, or paths.
    pub private_volume_mounts: Vec<ApplicationDataPrivateVolumeMount>,
}

/// Storage-only wakeup edge from UserManager's known-user producer to the pending vold replay.
/// Implementations only post an owner-specific typed Storage Handler command.
pub trait StorageVoldReplayWaker: Send + Sync {
    fn known_users_changed(&self);
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Narrow, owner-neutral producer endpoint. It owns no Package/User/vold state.
#[derive(Clone)]
pub struct StorageManagerMutationEndpoint {
    handler: Handler,
    executor: HandlerExecutor,
    owner: Arc<ProcessStorageOwner>,
    active: Arc<AtomicBool>,
    vold_replay_waker: Arc<Mutex<Option<Arc<dyn StorageVoldReplayWaker>>>>,
    _production_claim: Arc<StorageManagerProductionClaim>,
}

impl StorageManagerMutationEndpoint {
    /// Original volatile mMediaStoreAuthorityAppId, supplied by servicesReady's provider query.
    pub(crate) fn media_store_app_id(&self) -> Option<u32> {
        self.owner.snapshots.load().providers.media_store
    }

    pub(crate) fn attach_volume_query(&self, source: Arc<dyn super::StorageVolumeQuery>) -> Result<(), ProcessStorageError> {
        self.owner.attach_volume_query(source)
    }
    fn execute<R, F>(&self, mutation: F) -> Result<R, StorageManagerMutationError>
    where
        R: Send + 'static,
        F: FnOnce(&ProcessStorageOwner) -> Result<R, ProcessStorageError> + Send + 'static,
    {
        if !self.active.load(Ordering::Acquire) {
            return Err(StorageManagerMutationError::HandlerExited);
        }
        if self.handler.is_current_thread() {
            return mutation(&self.owner).map_err(StorageManagerMutationError::Storage);
        }
        let (sender, receiver) = mpsc::sync_channel(1);
        let owner = Arc::clone(&self.owner);
        self.executor.execute(move || {
            let _ = sender.send(mutation(&owner));
        }).map_err(|error| StorageManagerMutationError::Handler(error.to_string()))?;
        receiver.recv().map_err(|_| StorageManagerMutationError::HandlerExited)?
            .map_err(StorageManagerMutationError::Storage)
    }

    pub(crate) fn set_vold_replay_waker(&self, waker: Arc<dyn StorageVoldReplayWaker>) {
        *lock_unpoisoned(&self.vold_replay_waker) = Some(waker);
    }

    pub(crate) fn clear_vold_replay_waker(&self) {
        *lock_unpoisoned(&self.vold_replay_waker) = None;
    }

    /// Atomically installs one nonzero, complete Package projection on StorageManager's Handler.
    pub fn replace_package_facts(
        &self,
        package_generation: u64,
        facts: Vec<UidProcessStorageFacts>,
    ) -> Result<u64, StorageManagerMutationError> {
        self.execute(move |owner| {
            owner.replace_package_facts(package_generation, facts)?;
            Ok(owner.generation())
        })
    }

    /// Replaces AppOps' UID and package modes used by process external-storage specialization.
    pub fn replace_app_ops_facts(
        &self,
        uid_facts: BTreeMap<u32, PackageAppOpsFacts>,
        package_facts: BTreeMap<(u32, String), PackageAppOpsFacts>,
    ) -> Result<u64, StorageManagerMutationError> {
        self.execute(move |owner| {
            owner.replace_app_ops_facts(uid_facts, package_facts);
            Ok(owner.generation())
        })
    }

    /// Replaces API-34's separately snapshotted OP_LEGACY_STORAGE UID set.
    pub fn replace_legacy_storage_uids(
        &self,
        uids: BTreeSet<u32>,
    ) -> Result<u64, StorageManagerMutationError> {
        self.execute(move |owner| {
            owner.replace_legacy_storage_uids(uids);
            Ok(owner.generation())
        })
    }

    /// Applies one synchronous StorageManagerInternal AppOps change. Integration executes a
    /// returned AMS kill outside both owners' locks.
    pub fn on_app_op_changed(
        &self,
        op: StorageAppOp,
        uid: u32,
        package_name: Option<String>,
        mode: AppOpMode,
        previous_mode: AppOpMode,
    ) -> Result<Option<AppOpStorageAction>, StorageManagerMutationError> {
        self.execute(move |owner| {
            Ok(owner.on_app_op_changed(op, uid, package_name.as_deref(), mode, previous_mode))
        })
    }

    /// Publishes the exact MediaStore/Downloads/Documents provider appIds from PackageManager.
    pub fn set_provider_app_ids(
        &self,
        providers: ProviderAppIds,
    ) -> Result<u64, StorageManagerMutationError> {
        self.execute(move |owner| {
            owner.set_provider_app_ids(providers);
            Ok(owner.generation())
        })
    }

    /// Replaces UserManager's complete known-user set. Stopped users remain in this set.
    pub fn replace_known_users(
        &self,
        users: BTreeSet<u32>,
    ) -> Result<u64, StorageManagerMutationError> {
        let vold_replay_waker = Arc::clone(&self.vold_replay_waker);
        self.execute(move |owner| {
            owner.replace_known_users(users);
            let wakeup = lock_unpoisoned(&vold_replay_waker).clone();
            if let Some(wakeup) = wakeup {
                wakeup.known_users_changed();
            }
            Ok(owner.generation())
        })
    }

    /// Completes User's generation-checked Package-install lifecycle return edge.
    pub fn replace_install_user_facts(
        &self,
        facts: PackageInstallUserFactsSnapshot,
    ) -> Result<u64, StorageManagerMutationError> {
        self.execute(move |owner| {
            owner.replace_install_user_facts(&facts)?;
            Ok(owner.generation())
        })
    }

    /// Publishes a complete vold reconnect replay in fail-closed order.
    ///
    /// Volume roots are descriptor-verified first; those updates clear preparation and receipt
    /// state. Key and FUSE readiness become visible only afterwards. AppData producers must then
    /// republish successful DE/CE preparation and fresh verified receipts.
    pub fn on_vold_reconnected(
        &self,
        recovery: VoldStorageRecoverySnapshot,
    ) -> Result<u64, StorageManagerMutationError> {
        self.execute(move |owner| {
            owner.replace_application_data_private_volume_mounts(recovery.private_volume_mounts)?;
            owner.replace_unlocked_users(recovery.unlocked_users)?;
            owner.on_vold_reconnected(recovery.fuse_mounted_users)?;
            Ok(owner.generation())
        })
    }

    /// Invalidates vold/FUSE, key, private-volume, preparation and AppData receipt state before
    /// the death recipient begins reconnect. This call completes on StorageManager's Handler.
    pub fn on_vold_disconnected(&self) -> Result<u64, StorageManagerMutationError> {
        self.execute(move |owner| {
            owner.on_vold_disconnected();
            Ok(owner.generation())
        })
    }

    /// Replaces the complete unlocked-user set outside a full vold reconnect.
    pub fn replace_unlocked_users(
        &self,
        users: BTreeSet<u32>,
    ) -> Result<u64, StorageManagerMutationError> {
        self.execute(move |owner| {
            owner.replace_unlocked_users(users)?;
            Ok(owner.generation())
        })
    }

    /// Records API-34's post-IVold single-user key transition on Storage's existing Handler.
    pub(crate) fn set_user_key_unlocked(
        &self,
        user_id: u32,
        unlocked: bool,
    ) -> Result<u64, StorageManagerMutationError> {
        self.execute(move |owner| {
            owner.set_user_key_unlocked_if_known(user_id, unlocked)?;
            Ok(owner.generation())
        })
    }

    /// Applies the original synchronous StorageManagerInternal call on its caller thread.
    pub fn mark_ce_storage_prepared(
        &self,
        user_id: u32,
    ) -> Result<u64, StorageManagerMutationError> {
        self.owner.mark_ce_storage_prepared(user_id);
        Ok(self.owner.generation())
    }

    /// Replaces all mounted-writable private roots after their live filesystem identity is
    /// verified. Any mount transition invalidates preparation and all old receipts.
    pub fn replace_private_volume_mounts(
        &self,
        mounts: Vec<ApplicationDataPrivateVolumeMount>,
    ) -> Result<u64, StorageManagerMutationError> {
        self.execute(move |owner| {
            owner.replace_application_data_private_volume_mounts(mounts)?;
            Ok(owner.generation())
        })
    }

    /// Invalidates every private-volume root as soon as a live VolumeInfo callback makes the
    /// previously complete projection non-current. A later completion must republish all roots.
    pub(crate) fn invalidate_private_volume_projection(
        &self,
    ) -> Result<u64, StorageManagerMutationError> {
        self.execute(move |owner| {
            owner.invalidate_mounted_private_volumes();
            Ok(owner.generation())
        })
    }

    /// Invalidates a volume immediately on eject/unmount/remove. `None` is internal storage.
    pub fn on_private_volume_unmounted(
        &self,
        volume_uuid: Option<String>,
    ) -> Result<u64, StorageManagerMutationError> {
        self.execute(move |owner| {
            owner.on_private_volume_unmounted(volume_uuid)?;
            Ok(owner.generation())
        })
    }

    /// Publishes one emulated-volume transition after mount and any legacy OBB migration. The
    /// returned remount action is executed by Integration outside Storage/AMS locks.
    pub fn on_emulated_fuse_state(
        &self,
        user_id: u32,
        mounted_after_migration: bool,
    ) -> Result<Option<super::StorageRecoveryAction>, StorageManagerMutationError> {
        self.execute(move |owner| {
            let action = owner.on_emulated_fuse_state(user_id, mounted_after_migration)?;
            Ok(action)
        })
    }

    /// Records only completed UserDataPreparer effects. This metadata update runs on the
    /// caller under a short Storage data loan, not a synchronous Handler hop while Package's
    /// mInstallLock is held. No cached user/volume/path readiness gates the Android operation.
    pub(crate) fn complete_user_data_preparer_batch(
        &self,
        completion: StorageUserDataPreparerBatchCompletion,
    ) -> Result<u64, StorageManagerMutationError> {
        if !self.active.load(Ordering::Acquire) {
            return Err(StorageManagerMutationError::HandlerExited);
        }
        if matches!(&completion.operation, super::StorageUserDataPreparerBatchOperation::Reconcile { .. }) {
            self.owner.invalidate_reconciled_user_data(&completion)?;
        } else {
            self.owner.complete_user_data_preparer_batch(completion)?;
        }
        Ok(self.owner.generation())
    }

    /// Invalidates DE/CE readiness and all receipts for a failed/destroyed user-storage attempt.
    pub fn invalidate_user_storage_preparation(
        &self,
        user_id: u32,
        invalidate_de: bool,
        invalidate_ce: bool,
    ) -> Result<u64, StorageManagerMutationError> {
        self.execute(move |owner| {
            owner.invalidate_user_storage_preparation(user_id, invalidate_de, invalidate_ce);
            Ok(owner.generation())
        })
    }

    /// Mirrors `StorageSessionController.onUserStopping`: external sessions are no longer ready,
    /// and the next start must establish fresh directory receipts.
    pub fn on_user_stopping(&self, user_id: u32) -> Result<u64, StorageManagerMutationError> {
        self.execute(move |owner| {
            owner.on_user_stopping(user_id);
            Ok(owner.generation())
        })
    }

    /// Removes every Storage projection for a deleted user.
    pub fn on_user_removed(&self, user_id: u32) -> Result<u64, StorageManagerMutationError> {
        self.execute(move |owner| {
            owner.on_user_removed(user_id);
            Ok(owner.generation())
        })
    }

    /// Begins clear/destroy/migrate/recreate by revoking the old directory identity.
    pub fn invalidate_app_data(
        &self,
        user_id: u32,
        package_name: String,
    ) -> Result<u64, StorageManagerMutationError> {
        self.execute(move |owner| {
            owner.invalidate_application_bind_app_data(user_id, &package_name);
            Ok(owner.generation())
        })
    }

    /// Publishes one fresh native filesystem-verification receipt after AppData completion.
    pub fn publish_app_data_receipt(
        &self,
        receipt: VerifiedApplicationBindAppDataPathReceipt,
    ) -> Result<u64, StorageManagerMutationError> {
        self.execute(move |owner| owner.publish_application_bind_app_data_receipt(receipt))
    }

    /// Replaces the complete verified receipt set after boot/reconnect reconciliation.
    pub fn replace_app_data_receipts(
        &self,
        receipts: Vec<VerifiedApplicationBindAppDataPathReceipt>,
    ) -> Result<u64, StorageManagerMutationError> {
        self.execute(move |owner| owner.replace_application_bind_app_data_receipts(receipts))
    }
}

/// Storage-owned publication of actual UserDataPreparer effects, not a second Handler route.
#[derive(Clone)]
pub struct UserDataPreparerCompletionProducer {
    endpoint: StorageManagerMutationEndpoint,
}

impl UserDataPreparerCompletionProducer {
    fn new(endpoint: StorageManagerMutationEndpoint) -> Self {
        Self { endpoint }
    }

    /// Records only the effects already completed under Package's original install lock.
    pub fn complete_batch(
        &self,
        completion: StorageUserDataPreparerBatchCompletion,
    ) -> Result<u64, StorageManagerMutationError> {
        self.endpoint.complete_user_data_preparer_batch(completion)
    }
}

/// Unique Storage production composition retained by system_server.
pub struct StorageManagerProductionComposition {
    callbacks: Arc<super::listener_registration::StorageManagerCallbacks>,
    _cloud_media_providers: Arc<CloudMediaProviderState>,
    mount_binder: binder::SpIBinder,
    volume_list_lifecycle: Arc<Mutex<Option<Weak<StorageManagerLifecycle>>>>,
    owned_thread: Option<HandlerThread>,
    endpoint: StorageManagerMutationEndpoint,
    snapshots: ProcessStorageSnapshotAdapter,
    active: Arc<AtomicBool>,
    vold_producer: Option<Arc<StorageManagerVoldProducer>>,
    system_unlocked_users: StorageManagerSystemUnlockedUsersProducer,
    user_data_preparer_completion: UserDataPreparerCompletionProducer,
    _production_claim: Arc<StorageManagerProductionClaim>,
}

/// Complete cross-owner inputs that must already be paired before Storage may contact vold.
///
/// `external_storage_session_reset` is Storage's own transport returned by
/// `NativeExternalStorageSessionResetBinder::attach`; its closer therefore already names the
/// unique AMS projection. Integration must first give a clone of its sink and its exact receipt
/// back to that projection, then construct `reset_failure_killer` over the resulting AMS
/// attachment receipt. The killer's currentness check proves that pairing without moving any AMS
/// state or Package facts into Storage.
pub struct StorageManagerProductionDependencies {
    /// Original StorageManagerService constructor's system Context.
    pub context: native_framework::native_context_impl::NativeApplicationContext,
    /// This same ActivityThread's existing mH executor, used only when the original Context
    /// CachedServiceFetcher first constructs StorageManager during a volume operation.
    pub main_executor: HandlerExecutor,
    /// Original uncaught Handler failure boundary; reset's own catch is handled in Storage.
    pub uncaught_failure: fn(&str) -> !,
    pub external_storage_binding: Arc<dyn super::ExternalStorageServiceBindingSource>,
    pub external_storage_packages: Arc<dyn crate::native_package_service::activity_manager_consumer::PackageExternalStorageServiceFactsSource>,
    /// The exact shared BackgroundThread Handler used by AOSP's daemon connection retries.
    pub background_handler: Handler,
    /// Existing FgThread Handler; Storage creates only its own Handler identity on that Looper.
    pub foreground_handler: Handler,
    pub internal_broadcasts: Arc<dyn super::StorageInternalBroadcastSource>,
    pub external_storage_session_reset: NativeExternalStorageSessionResetAttachment,
    pub reset_failure_killer: Arc<dyn ExternalStorageServiceResetFailureKiller>,
}

/// Successful pre-vold production startup plus the Storage-owned lifecycle ingress handles.
///
/// Integration retains the composition for process lifetime and routes only real
/// `StorageUserConnection` session mutations through `storage_session_controller`.
pub struct StorageManagerProductionStart {
    pub composition: StorageManagerProductionComposition,
    pub storage_session_controller: NativeStorageSessionControllerResetAttachment,
}

impl StorageManagerProductionComposition {
    /// Constructs API-34 StorageManager and atomically installs reset dependencies before vold.
    ///
    /// There is deliberately no dependency-free production `start`: the old form queued the
    /// first IVold connection before Integration could install the native reset authority and
    /// created an observable empty-controller window. The caller must complete the AMS
    /// sink/receipt pairing described by [`StorageManagerProductionDependencies`] first.
    pub fn start_with_dependencies(
        config: ProcessStorageConfig,
        dependencies: StorageManagerProductionDependencies,
    ) -> io::Result<StorageManagerProductionStart> {
        let permission_enforcer = dependencies.context.permission_enforcer()
            .map_err(|error| io::Error::new(io::ErrorKind::Other, format!("Storage PermissionEnforcer: {error:?}")))?;
        let attachment_receipt = dependencies.external_storage_session_reset.receipt;
        match dependencies
            .reset_failure_killer
            .reset_attachment_is_current(attachment_receipt)
        {
            Ok(true) => {}
            Ok(false) => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "AMS has not retained the current ExternalStorageService reset attachment",
                ));
            }
            Err(error) => {
                return Err(io::Error::new(
                    io::ErrorKind::Other,
                    format!("validating ExternalStorageService reset attachment: {error}"),
                ));
            }
        }
        let production_claim = StorageManagerProductionClaim::acquire()?;
        let thread = HandlerThread::start(STORAGE_MANAGER_THREAD_NAME, THREAD_PRIORITY_DEFAULT)?;
        let handler = thread.create_handler(false, false);
        Self::attach(
            config,
            handler,
            thread,
            production_claim,
            dependencies,
            attachment_receipt,
            permission_enforcer,
        )
    }

    fn attach(
        config: ProcessStorageConfig,
        handler: Handler,
        owned_thread: HandlerThread,
        production_claim: Arc<StorageManagerProductionClaim>,
        dependencies: StorageManagerProductionDependencies,
        attachment_receipt: super::ExternalStorageSessionResetAttachmentReceipt,
        permission_enforcer: native_framework::native_context_impl::NativeContextPermissionEnforcer,
    ) -> io::Result<StorageManagerProductionStart> {
        let vold_app_data_isolation_enabled = config.vold_app_data_isolation_enabled;
        let (owner, snapshots) = ProcessStorageOwner::new(config);
        let owner = Arc::new(owner);
        let active = Arc::new(AtomicBool::new(true));
        let callbacks = super::listener_registration::StorageManagerCallbacks::new(
            &dependencies.foreground_handler,
        );
        let endpoint = StorageManagerMutationEndpoint {
            executor: HandlerExecutor::new(&handler),
            handler: handler.clone(),
            owner,
            active: Arc::clone(&active),
            vold_replay_waker: Arc::new(Mutex::new(None)),
            _production_claim: Arc::clone(&production_claim),
        };
        // StorageManagerService's field-initialized LocalService is published in its
        // constructor after mHandler/mCloudMediaProviders exist, not after Lifecycle.onStart.
        // A later constructor failure does not silently roll back an accepted LocalService.
        let cloud_media_providers = CloudMediaProviderState::new(&handler);
        if let Err(error) = cloud_media_providers.publish_local_service() {
            let _ = owned_thread.quit(true);
            let _ = owned_thread.join();
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, error));
        }
        let user_data_preparer_completion =
            UserDataPreparerCompletionProducer::new(endpoint.clone());
        let vold_producer = match StorageManagerVoldProducer::new(
            handler,
            dependencies.background_handler,
            endpoint.clone(),
            vold_app_data_isolation_enabled,
            dependencies.context.clone(),
            dependencies.main_executor,
            Arc::clone(&callbacks),
            dependencies.internal_broadcasts,
            dependencies.uncaught_failure,
        ) {
            Ok(producer) => producer,
            Err(error) => {
                let _ = owned_thread.quit(true);
                let _ = owned_thread.join();
                return Err(io::Error::new(io::ErrorKind::Other, error.to_string()));
            }
        };
        let system_unlocked_users = vold_producer.system_unlocked_users_producer();
        let volume_list_lifecycle = Arc::new(Mutex::new(None));
        let mount_binder = callbacks.binder(Arc::clone(&active),
            vold_producer.user_storage_producer(), dependencies.context.clone(),
            permission_enforcer,
            Arc::clone(&volume_list_lifecycle), cloud_media_providers.clone(),
            endpoint.clone());
        endpoint.set_vold_replay_waker(vold_producer.replay_waker());
        let storage_session_controller = match vold_producer
            .attach_native_storage_session_controller_reset_effects_source(
                dependencies.external_storage_session_reset.binder,
                Arc::clone(&dependencies.reset_failure_killer),
                dependencies.external_storage_packages,
                dependencies.external_storage_binding,
            ) {
            Ok(attachment) => attachment,
            Err(error) => {
                endpoint.clear_vold_replay_waker();
                vold_producer.shutdown();
                let _ = owned_thread.quit(true);
                let _ = owned_thread.join();
                return Err(io::Error::new(io::ErrorKind::Other, error.to_string()));
            }
        };
        match dependencies
            .reset_failure_killer
            .reset_attachment_is_current(attachment_receipt)
        {
            Ok(true) => {}
            Ok(false) => {
                endpoint.clear_vold_replay_waker();
                vold_producer.shutdown();
                let _ = owned_thread.quit(true);
                let _ = owned_thread.join();
                return Err(io::Error::new(
                    io::ErrorKind::Other,
                    "ExternalStorageService reset attachment became stale before vold start",
                ));
            }
            Err(error) => {
                endpoint.clear_vold_replay_waker();
                vold_producer.shutdown();
                let _ = owned_thread.quit(true);
                let _ = owned_thread.join();
                return Err(io::Error::new(
                    io::ErrorKind::Other,
                    format!("revalidating ExternalStorageService reset attachment: {error}"),
                ));
            }
        }
        // Original constructor tail, after LocalService/receiver/internal-volume setup and
        // before Lifecycle.start connects the daemons. Watchdog retains this same Storage
        // producer; it does not register another Handler or a copied Storage lock.
        let watchdog = match crate::native_watchdog::Watchdog::process_shared() {
            Ok(watchdog) => watchdog,
            Err(error) => {
                endpoint.clear_vold_replay_waker();
                vold_producer.shutdown();
                let _ = owned_thread.quit(true);
                let _ = owned_thread.join();
                return Err(error);
            }
        };
        watchdog.add_monitor(vold_producer.clone());
        Ok(StorageManagerProductionStart {
            composition: Self {
                callbacks,
                _cloud_media_providers: cloud_media_providers,
                mount_binder,
                volume_list_lifecycle,
                owned_thread: Some(owned_thread),
                endpoint,
                snapshots,
                active,
                vold_producer: Some(vold_producer),
                system_unlocked_users,
                user_data_preparer_completion,
                _production_claim: production_claim,
            },
            storage_session_controller,
        })
    }

    /// The canonical mount service, retaining this Storage owner's listener registry.
    pub fn mount_binder(&self) -> binder::SpIBinder {
        self.mount_binder.clone()
    }

    /// The original Lifecycle instance: publish `mount`, then start daemon connections, and
    /// receive boot phases on SystemServer's main thread. It shares this composition's owners.
    pub fn lifecycle(
        &self,
        package: Arc<dyn crate::native_package_service::activity_manager_consumer::SystemContentProviderMetadataSource>,
        package_local: crate::native_package_service::storage_local::StoragePackageLocal,
        package_monitor_factory: Arc<dyn StorageLegacyPackageMonitorFactory>,
    ) -> Arc<StorageManagerLifecycle> {
        let lifecycle = Arc::new_cyclic(|self_reference| StorageManagerLifecycle {
            binder: self.mount_binder.clone(),
            producer: Arc::clone(self.vold_producer.as_ref().expect("Storage vold producer retained")),
            endpoint: self.endpoint.clone(),
            package,
            package_local,
            services: Mutex::new((None, None)),
            screen_observer_source: Mutex::new(None),
            package_monitor_factory,
            package_monitors: Mutex::new(BTreeMap::new()),
            self_reference: self_reference.clone(),
        });
        *lock_unpoisoned(&self.volume_list_lifecycle) = Some(Arc::downgrade(&lifecycle));
        lifecycle
    }

    /// Producer command endpoint; it never exposes mutable Storage state.
    pub fn mutation_endpoint(&self) -> StorageManagerMutationEndpoint {
        self.endpoint.clone()
    }

    /// Immutable lock-free adapter consumed by AMS and AppData.
    pub fn snapshot_adapter(&self) -> ProcessStorageSnapshotAdapter {
        self.snapshots.clone()
    }

    /// Completion sink used only by Storage's real VolumeInfo/legacy-OBB lifecycle after its
    /// complete replay boundary. It does not expose the Binder observer or mutable state.
    pub fn vold_completion_sink(&self) -> super::StorageManagerVoldCompletionSink {
        self.vold_producer
            .as_ref()
            .expect("StorageManager vold producer is retained")
            .completion_sink()
    }

    /// Attaches UserManager's one live reset-facts source to Storage exactly once.
    ///
    /// The host obtains this from `UnpublishedNativeUserService::storage_reset_facts_source()`
    /// once User's registry exists, then calls this before forwarding
    /// the first real VolumeInfo/FUSE completion for a vold connection. Storage performs the
    /// source reads and all IVold reset work on its own existing Handler; this method neither
    /// copies User's registry nor subscribes to a second lifecycle stream.
    pub fn attach_user_storage_reset_facts_source(
        &self,
        source: Arc<dyn UserStorageResetFactsSource>,
    ) -> Result<(), StorageManagerMutationError> {
        self.vold_producer
            .as_ref()
            .expect("StorageManager vold producer is retained")
            .attach_user_reset_facts_source(source)
    }

    /// Attaches the frozen generic API-34 reset-effects pairing exactly once.
    ///
    /// This preserves the earlier all-effects source contract for already-integrated callers.
    /// New production hosts should use [`Self::attach_native_vold_reset_effects_source`] so
    /// Storage owns the real IStoraged Binder lease and only the actual
    /// `StorageSessionController.onReset` authority remains external.  A successful return here
    /// acknowledges attachment only; it is not a reset, a storaged call, or a VolumeInfo/FUSE
    /// completion.
    pub fn attach_vold_reset_effects_source(
        &self,
        source: Arc<dyn StorageManagerVoldResetEffectsSource>,
    ) -> Result<(), StorageManagerMutationError> {
        self.vold_producer
            .as_ref()
            .expect("StorageManager vold producer is retained")
            .attach_vold_reset_effects_source(source)
    }

    /// Attaches the concrete Storage-owned reset-effects source.
    ///
    /// The caller supplies only the real `StorageSessionController.onReset(mVold, runnable)`
    /// authority.  Storage resolves `IStoraged` through its already-active IVold observer,
    /// leases it with a Binder-death receipt, and invokes it on this existing StorageManager
    /// Handler immediately after each matching IVold `onUserStarted`.  A stale controller,
    /// storaged death, service replacement, or IVold generation mismatch fails that replay
    /// closed and reconnects instead of retaining a partial reset.
    pub fn attach_native_vold_reset_effects_source(
        &self,
        storage_session_controller: Arc<dyn StorageSessionControllerResetAdapter>,
    ) -> Result<(), StorageManagerMutationError> {
        self.vold_producer
            .as_ref()
            .expect("StorageManager vold producer is retained")
            .attach_native_vold_reset_effects_source(storage_session_controller)
    }

    /// Attaches PackageManagerInternal's unique legacy-OBB migration source exactly once.
    ///
    /// Integration obtains it through
    /// `PackageManagerNativeService::take_legacy_obb_migration_source()` while Package remains
    /// unpublished, then attaches it before the first real `TYPE_EMULATED`/
    /// `STATE_MOUNTED` callback. Storage invokes it only on its own Handler, after vold reset
    /// and outside its state lock; the source provides neither a VolumeInfo-complete signal nor
    /// a FUSE set. A late attachment may consume only the still-current post-reset VolumeInfo
    /// facts already reduced by this Storage authority. A successful return acknowledges only
    /// one-time attachment, never a migration or vold replay completion.
    pub fn attach_package_legacy_obb_migration_source(
        &self,
        source: PackageLegacyObbMigrationSource,
    ) -> Result<(), StorageManagerMutationError> {
        self.vold_producer
            .as_ref()
            .expect("StorageManager vold producer is retained")
            .attach_package_legacy_obb_migration_source(source)
    }

    /// Exact Storage lifecycle receipt sink for `mSystemUnlockedUsers`.
    ///
    /// The host routes only Storage's existing complete-unlock and cleanup handler edges here;
    /// User roster/lifecycle facts and vold's `getUnlockedUsers()` reply are not substitutes.
    pub fn system_unlocked_users_producer(&self) -> StorageManagerSystemUnlockedUsersProducer {
        self.system_unlocked_users.clone()
    }

    /// Active-generation IVold endpoint used by UserManager/UserDataPreparer composition.
    ///
    /// The returned handle has no state or thread of its own. Integration wraps it only to join
    /// Storage's raw user-storage transport with Environment's separate directory/serial facts
    /// required by User's full storage-owner contract.
    pub fn user_storage_vold_producer(&self) -> super::StorageManagerUserStorageVoldProducer {
        self.vold_producer
            .as_ref()
            .expect("StorageManager vold producer is retained")
            .user_storage_producer()
    }

    /// Typed completion producer consumed by UserDataPreparer's final DE/CE batch edge.
    pub fn user_data_preparer_completion_producer(&self) -> UserDataPreparerCompletionProducer {
        self.user_data_preparer_completion.clone()
    }

    /// TID of the one owner-created HandlerThread.
    pub fn owned_thread_id(&self) -> i32 {
        self.owned_thread
            .as_ref()
            .expect("StorageManager owner thread is retained")
            .thread_id()
    }
}

impl Drop for StorageManagerProductionComposition {
    fn drop(&mut self) {
        if let Err(error) = self.callbacks.shutdown() {
            // Native teardown cannot return an exception. Preserve the failure diagnostic
            // and still stop the remaining owned resources; this is not successful kill().
            eprintln!("Storage callback teardown: {error}");
        }
        self.endpoint.clear_vold_replay_waker();
        if let Some(producer) = self.vold_producer.take() {
            producer.shutdown();
        }
        self.active.store(false, Ordering::Release);
        let Some(thread) = self.owned_thread.take() else {
            return;
        };
        let _ = thread.quit(true);
        let _ = thread.join();
    }
}

/// StorageManagerService.Lifecycle, not a second Storage or Package authority.
pub struct StorageManagerLifecycle {
    binder: binder::SpIBinder,
    producer: Arc<StorageManagerVoldProducer>,
    endpoint: StorageManagerMutationEndpoint,
    package: Arc<dyn crate::native_package_service::activity_manager_consumer::SystemContentProviderMetadataSource>,
    // mIPackageManager and mIAppOpsService are nullable lookup results, not readiness receipts.
    services: Mutex<(Option<binder::Strong<dyn StoragePackageService>>, Option<binder::Strong<dyn StorageAppOpsService>>)>,
    package_local: crate::native_package_service::storage_local::StoragePackageLocal,
    screen_observer_source: Mutex<Option<Arc<dyn StorageManagerScreenObserverSource>>>,
    package_monitor_factory: Arc<dyn StorageLegacyPackageMonitorFactory>,
    package_monitors: Mutex<BTreeMap<i32, Box<dyn StorageLegacyPackageMonitorRegistration>>>,
    self_reference: Weak<StorageManagerLifecycle>,
}

/// Storage-owned Framework registration assembly. Its implementation is linked beside this
/// authority in system_server, not into the low-level Storage consumer crate. This is an
/// internal same-owner Rust interface, not an exported owner/APP ABI or another authority.
pub trait StorageLegacyPackageMonitorFactory: Send + Sync + 'static {
    fn register(
        &self,
        owner: Arc<StorageManagerLifecycle>,
        context: native_framework::native_context_impl::NativeApplicationContext,
        handler: &Handler,
        user_id: i32,
        process_uid: u32,
    ) -> Result<Box<dyn StorageLegacyPackageMonitorRegistration>, String>;
}

/// One original PackageMonitor registration. Lifecycle retains the per-user map and invokes
/// unregister only after StorageSessionController.onUserStopping and its original catch.
/// Dropping this internal handle must not unregister accepted Framework receiver filters.
pub trait StorageLegacyPackageMonitorRegistration: Send + 'static {
    fn unregister(&mut self) -> Result<(), String>;
}

struct StorageScreenObserver {
    producer: Arc<StorageManagerVoldProducer>,
}

impl StorageManagerScreenObserver for StorageScreenObserver {
    fn on_awake_state_changed(&self, _is_awake: bool) {}

    fn on_keyguard_state_changed(&self, is_showing: bool) {
        self.producer.secure_keyguard_state_changed(is_showing);
    }
}

impl StorageManagerLifecycle {
    pub fn attach_screen_observer_source(
        &self,
        source: Arc<dyn StorageManagerScreenObserverSource>,
    ) -> Result<(), String> {
        let mut slot = lock_unpoisoned(&self.screen_observer_source);
        if slot.is_some() {
            return Err("Storage ActivityTaskManager screen observer source attached twice".to_owned());
        }
        *slot = Some(source);
        Ok(())
    }

    fn system_ready(&self) -> Result<(), String> {
        let source = lock_unpoisoned(&self.screen_observer_source)
            .clone()
            .ok_or_else(|| "Storage ActivityTaskManager screen observer source is unavailable".to_owned())?;
        source.register_screen_observer(Arc::new(StorageScreenObserver {
            producer: Arc::clone(&self.producer),
        }))?;
        // Match Java systemReady(): observer registration precedes H_SYSTEM_READY enqueue.
        self.producer.system_ready();
        Ok(())
    }

    fn services_ready(&self) -> Result<(), String> {
        // API-34 does these lookups before querying provider identities; no provider acquisition
        // or process launch occurs. Each resolve obtains Package's live snapshot independently.
        self.producer.set_package_manager_internal(
            native_package_manager_internal_client::PackageManagerInternal::get());
        let package = binder::get_service("package");
        let appops = binder::get_service("appops");
        use binder::binder_impl::IBinderInternal;
        let package = package.map(native_package_uid_abi::from_original_binder).transpose()
            .map_err(|error| format!("Storage Package asInterface: {error}"))?;
        let appops = appops.map(|mut service| {
            service.get_extension()?.ok_or(binder::StatusCode::BAD_TYPE)
                .and_then(binder::FromIBinder::try_from)
        }).transpose().map_err(|error| format!("Storage AppOps asInterface: {error}"))?;
        *lock_unpoisoned(&self.services) = (package, appops);
        for (authority, kind) in [
            ("media", super::StorageProviderKind::Media),
            ("downloads", super::StorageProviderKind::Downloads),
            ("com.android.externalstorage.documents", super::StorageProviderKind::ExternalStorage),
        ] {
            if let Some(provider) = self.package.resolve_system_provider(authority)? {
                // Original volatile-field assignment happens on this lifecycle caller, not via
                // an extra Handler hop. Commit each result before performing the next lookup.
                self.endpoint.owner.set_service_provider(kind, provider.uid % 100_000,
                    provider.application_process_name);
            }
        }
        self.endpoint.owner.mark_provider_queries_complete();
        Ok(())
    }
}

impl crate::native_system_service::SystemService for StorageManagerLifecycle {
    fn name(&self) -> &'static str { "com.android.server.StorageManagerService$Lifecycle" }

    fn on_start(&self) -> Result<(), String> {
        binder::add_service("mount", self.binder.clone())
            .map_err(|error| format!("publishing mount failed: {error}"))?;
        self.producer.start();
        Ok(())
    }

    fn on_boot_phase(&self, phase: i32) -> Result<(), String> {
        match phase {
            crate::native_system_service::PHASE_SYSTEM_SERVICES_READY => self.services_ready(),
            crate::native_system_service::PHASE_ACTIVITY_MANAGER_READY => self.system_ready(),
            crate::native_system_service::PHASE_BOOT_COMPLETED => {
                self.producer.boot_completed();
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn on_user_starting(&self, user: &crate::native_system_service::TargetUser) -> Result<(), String> {
        self.snapshot_and_monitor_legacy_storage_app_op(user.user_id() as i32)
            .map_err(|error| match error {
                crate::native_system_service::SystemServicePhaseFailure::Diagnostic(message) => message,
                crate::native_system_service::SystemServicePhaseFailure::Original(failure) => failure.to_string(),
            })
    }

    fn on_user_starting_typed(&self, user: &crate::native_system_service::TargetUser)
        -> Result<(), crate::native_system_service::SystemServicePhaseFailure> {
        self.snapshot_and_monitor_legacy_storage_app_op(user.user_id() as i32)
    }

    fn on_user_stopping(&self, user: &crate::native_system_service::TargetUser) -> Result<(), String> {
        self.on_stop_user(user.user_id() as i32)
    }

    fn on_user_unlocking(&self, user: &crate::native_system_service::TargetUser) -> Result<(), String> {
        self.on_user_unlocking_typed(user).map_err(|error| match error {
            crate::native_system_service::SystemServicePhaseFailure::Diagnostic(message) => message,
            crate::native_system_service::SystemServicePhaseFailure::Original(error) => error.to_string(),
        })
    }
    fn on_user_unlocking_typed(&self, user: &crate::native_system_service::TargetUser)
        -> Result<(), crate::native_system_service::SystemServicePhaseFailure> {
        self.producer.on_unlock_user(user.user_id())
            .map_err(crate::native_system_service::SystemServicePhaseFailure::Original)
    }
    fn on_user_switching(&self, _from: Option<&crate::native_system_service::TargetUser>, _to: &crate::native_system_service::TargetUser) -> Result<(), String> {
        Err("Storage user-switch remount lifecycle is not implemented".to_owned())
    }
    fn on_user_stopped(&self, _user: &crate::native_system_service::TargetUser) -> Result<(), String> {
        Err("Storage onCleanupUser lifecycle is not implemented".to_owned())
    }
}
