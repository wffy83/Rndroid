// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Production system_server composition for Android 14 PackageInstaller.
//!
//! PackageInstaller owns one `PackageInstaller` HandlerThread. Its throttled settings writes use
//! the process-shared `android.io` Handler supplied by the D01 runtime, and its Binder is handed
//! directly to PackageManager for `getPackageInstaller()` rather than registered independently.

use super::{
    NativeGentleUpdateConstraintEffects, NativePackageInstallerService,
    PackageInstallerActivityManagerEffectsSource,
    PackageInstallerApexEnvironmentSource, PackageInstallerAppOpsEnvironmentSource,
    PackageInstallerConfigurationEnvironmentSource,
    PackageInstallerConstraintEffectsSource, PackageInstallerDevicePolicyEnvironmentSource,
    PackageInstallerInstallVolumeResourcesSource, PackageInstallerInstallVolumeSettingsSource,
    PackageInstallerInstallVolumeStorageSource,
    PackageInstallerInstallVolumeSystemPropertiesSource,
    PackageInstallerPackageEffectsSource, PackageInstallerPackageEnvironmentSource,
    PackageInstallerPermissionEnvironmentSource, PackageInstallerPlatformEnvironmentSource,
    PackageInstallerScheduler, PackageInstallerStagedApexTransitionObserver,
    PackageInstallerStagedSessionSource, PackageInstallerStagingEffectsSource,
    PackageInstallerStorage, PackageInstallerStreamingStorage, PackageInstallerUiEffectsSource,
    PackageInstallerSystemConfigEnvironmentSource, PackageInstallerUserEnvironmentSource,
    PackageInstallerVerificationEffectsSource,
    PackageInstallerUidImportanceSource,
    PackageInstallerOperationEffects, ProductionPackageInstallerEffects,
    ProductionPackageInstallerEnvironment, SessionSnapshot, SessionStore,
    StagedApexTransitionRegistration, StagedRestoreBootFacts,
};
use super::production::{
    LatePackageInstallerConfigurationEnvironmentSource,
    LatePackageInstallerConstraintEffectsSource, LatePackageInstallerDevicePolicyEnvironmentSource,
    LatePackageInstallerInstallVolumeSources,
    LatePackageInstallerStagingEffectsSource, LatePackageInstallerUiEffectsSource,
};
use super::storage::LatePackageInstallerStorage;
use super::streaming::LatePackageInstallerStreamingStorage;
use binder::Strong;
use native_framework::native_handler_runtime::{
    Handler, HandlerExecutor, HandlerThread, MessageOptions, TypedEventDispatcher, TypedHandler,
    THREAD_PRIORITY_DEFAULT,
};
use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::INativePackageInstaller::INativePackageInstaller;
use crate::native_data_loader_client::NativeDataLoaderManagerClient;
use std::path::PathBuf;
use std::sync::{mpsc, Arc, Mutex, MutexGuard};

/// Exact API-34 owner thread name (`PackageInstallerService.TAG`).
pub const PACKAGE_INSTALLER_THREAD_NAME: &str = "PackageInstaller";

const PERSIST_RETRY_MAX_ATTEMPTS: u32 = 5;
const PERSIST_FIRST_DELAY_MILLIS: u64 = 1_000;
const PERSIST_BACKOFF_BASE: u64 = 2;

struct PersistRequest {
    id: u64,
    store: Arc<SessionStore>,
    snapshot: SessionSnapshot,
}

impl Clone for PersistRequest {
    fn clone(&self) -> Self {
        Self {
            id: self.id,
            store: self.store.clone(),
            snapshot: self.snapshot.clone(),
        }
    }
}

#[derive(Default)]
struct PersistState {
    last_request: u64,
    last_committed: Option<u64>,
    current_retry: u32,
    latest: Option<PersistRequest>,
}

struct PersistEvent;

/// Owner-local API-34 `RequestThrottle` bound to the existing IoThread Handler.
struct PackageInstallerPersistThrottle {
    state: Mutex<PersistState>,
    write_serial: Mutex<()>,
    handler: TypedHandler<PersistEvent>,
}

impl PackageInstallerPersistThrottle {
    fn new(io_handler: &Handler) -> Arc<Self> {
        Arc::new_cyclic(|weak: &std::sync::Weak<Self>| {
            let weak = weak.clone();
            let dispatcher: Arc<dyn TypedEventDispatcher<PersistEvent>> =
                Arc::new(move |_event: PersistEvent| {
                    if let Some(throttle) = weak.upgrade() {
                        throttle.run_internal();
                    }
                });
            Self {
                state: Mutex::new(PersistState::default()),
                write_serial: Mutex::new(()),
                handler: io_handler.typed(dispatcher),
            }
        })
    }

    fn schedule(
        self: &Arc<Self>,
        store: Arc<SessionStore>,
        snapshot: SessionSnapshot,
    ) -> Result<(), String> {
        self.record(store, snapshot)?;
        self.handler
            .send(PersistEvent, MessageOptions::default())
            .map_err(|error| {
                format!("android.io rejected PackageInstaller settings write: {error}")
            })
    }

    fn run_now(
        self: &Arc<Self>,
        store: Arc<SessionStore>,
        snapshot: SessionSnapshot,
    ) -> Result<(), String> {
        self.record(store, snapshot)?;
        // RequestThrottle.runNow() returns the write result, but every API-34 PackageInstaller
        // caller intentionally ignores that boolean. A failed write is logged and retried on
        // IoThread; it does not turn a completed session transition into a Binder exception.
        self.run_internal();
        Ok(())
    }

    fn record(&self, store: Arc<SessionStore>, snapshot: SessionSnapshot) -> Result<(), String> {
        let mut state = self.lock_state()?;
        state.last_request = state
            .last_request
            .checked_add(1)
            .ok_or_else(|| "PackageInstaller persistence request counter overflow".to_owned())?;
        state.latest = Some(PersistRequest {
            id: state.last_request,
            store,
            snapshot,
        });
        Ok(())
    }

    fn run_internal(self: &Arc<Self>) {
        let request = {
            let Ok(state) = self.lock_state() else {
                log::error!("PackageInstaller persistence state lock is poisoned");
                return;
            };
            let Some(request) = state.latest.clone() else {
                return;
            };
            if state.last_committed == Some(state.last_request) {
                return;
            }
            request
        };

        // Native Binder calls can invoke runNow while an IoThread request is executing. AOSP
        // serializes PackageInstaller writes with mSessions; this narrow lock provides the same
        // ordering without moving PackageInstaller state into the shared runtime.
        let write_guard = match self.write_serial.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        {
            let Ok(state) = self.lock_state() else {
                log::error!("PackageInstaller persistence state lock is poisoned");
                return;
            };
            if state
                .last_committed
                .map_or(false, |committed| committed >= request.id)
            {
                return;
            }
        }

        let result = request.store.write_snapshot(&request.snapshot);
        drop(write_guard);

        let retry_delay = {
            let Ok(mut state) = self.lock_state() else {
                log::error!("PackageInstaller persistence state lock is poisoned");
                return;
            };
            match result {
                Ok(()) => {
                    state.current_retry = 0;
                    state.last_committed = Some(request.id);
                    None
                }
                Err(error) => {
                    log::error!("PackageInstaller settings write failed: {error}");
                    let retry = state.current_retry;
                    state.current_retry = state.current_retry.saturating_add(1);
                    if retry < PERSIST_RETRY_MAX_ATTEMPTS {
                        Some(
                            PERSIST_FIRST_DELAY_MILLIS
                                .saturating_mul(PERSIST_BACKOFF_BASE.saturating_pow(retry)),
                        )
                    } else {
                        state.current_retry = 0;
                        None
                    }
                }
            }
        };

        if let Some(delay) = retry_delay {
            if let Err(error) =
                self.handler
                    .send_delayed(PersistEvent, delay, MessageOptions::default())
            {
                log::error!(
                    "android.io rejected PackageInstaller settings retry after {delay}ms: {error}"
                );
            }
        }
    }

    fn lock_state(&self) -> Result<MutexGuard<'_, PersistState>, String> {
        self.state
            .lock()
            .map_err(|_| "PackageInstaller persistence state lock is poisoned".to_owned())
    }
}

struct HandlerPackageInstallerScheduler {
    owner: HandlerExecutor,
    owner_handler: Handler,
    persistence: Arc<PackageInstallerPersistThrottle>,
}

impl PackageInstallerScheduler for HandlerPackageInstallerScheduler {
    fn is_owner_thread(&self) -> bool {
        self.owner_handler.is_current_thread()
    }

    fn post(&self, task: Box<dyn FnOnce() + Send>) -> Result<(), String> {
        self.owner
            .execute(task)
            .map_err(|error| format!("PackageInstaller Handler rejected task: {error}"))
    }

    fn run_sync(&self, task: Box<dyn FnOnce() -> Result<(), String> + Send>) -> Result<(), String> {
        if self.owner_handler.is_current_thread() {
            return task();
        }
        let (sender, receiver) = mpsc::sync_channel(1);
        self.owner
            .execute(move || {
                let _ = sender.send(task());
            })
            .map_err(|error| format!("PackageInstaller Handler rejected sync task: {error}"))?;
        receiver
            .recv()
            .map_err(|_| "PackageInstaller Handler exited before completing sync task".to_owned())?
    }

    fn schedule_persist(
        &self,
        store: Arc<SessionStore>,
        snapshot: SessionSnapshot,
    ) -> Result<(), String> {
        self.persistence.schedule(store, snapshot)
    }

    fn persist_now(
        &self,
        store: Arc<SessionStore>,
        snapshot: SessionSnapshot,
    ) -> Result<(), String> {
        self.persistence.run_now(store, snapshot)
    }
}

struct PackageInstallerOwnerRuntime {
    thread: Mutex<Option<HandlerThread>>,
}

impl PackageInstallerOwnerRuntime {
    fn shutdown(&self) -> Result<(), String> {
        let thread = {
            let mut slot = self
                .thread
                .lock()
                .map_err(|_| "PackageInstaller HandlerThread lock is poisoned".to_owned())?;
            let Some(thread) = slot.as_ref() else {
                return Ok(());
            };
            if thread.is_current_thread() {
                return Err("PackageInstaller HandlerThread cannot join itself".to_owned());
            }
            slot.take()
                .expect("PackageInstaller thread slot was present")
        };
        thread
            .quit(true)
            .map_err(|error| format!("quitting PackageInstaller HandlerThread: {error}"))?;
        thread
            .join()
            .map_err(|_| "joining PackageInstaller HandlerThread panicked".to_owned())?
            .map_err(|error| format!("PackageInstaller HandlerThread exited: {error}"))
    }
}

impl Drop for PackageInstallerOwnerRuntime {
    fn drop(&mut self) {
        let Ok(slot) = self.thread.get_mut() else { return };
        let Some(thread) = slot.take() else { return };
        if thread.is_current_thread() {
            let _ = thread.quit(true);
        } else {
            let _ = thread.quit(true);
            let _ = thread.join();
        }
    }
}

/// Mandatory real-owner inputs for PackageInstaller construction in PackageManager's constructor.
///
/// Every field is a typed live owner handle. This surface intentionally does not accept a
/// pre-composed `PackageInstallerEnvironment` or `PackageInstallerEffects`, because doing so
/// would let the shared host substitute a cache, fallback, or second install authority. D05
/// Storage and the later D04/UI operation owners attach through the returned unpublished owner.
pub struct NativePackageInstallerSystemServerDependencies {
    /// Android `/data` root; the owner restores `/data/system/install_sessions.xml`.
    pub data_root: PathBuf,
    pub package_environment: Arc<dyn PackageInstallerPackageEnvironmentSource>,
    pub system_config_environment: Arc<dyn PackageInstallerSystemConfigEnvironmentSource>,
    pub apex_environment: Arc<dyn PackageInstallerApexEnvironmentSource>,
    pub app_ops_environment: Arc<dyn PackageInstallerAppOpsEnvironmentSource>,
    pub permission_environment: Arc<dyn PackageInstallerPermissionEnvironmentSource>,
    pub user_environment: Arc<dyn PackageInstallerUserEnvironmentSource>,
    pub platform_environment: Arc<dyn PackageInstallerPlatformEnvironmentSource>,
    /// Package's one live PackageHandler/install transaction authority. No PackageInstaller-owned
    /// install queue or Package snapshot is accepted by this composition surface.
    pub package_effects: Arc<dyn PackageInstallerPackageEffectsSource>,
    pub verification_effects: Arc<dyn PackageInstallerVerificationEffectsSource>,
    pub activity_manager_effects: Arc<dyn PackageInstallerActivityManagerEffectsSource>,
    /// Existing system_server DataLoader manager Binder client and mature IncrementalService
    /// lifecycle token. The adapter is created here and attached to the sole PackageInstaller
    /// Handler after that Handler exists.
    pub data_loader_manager: NativeDataLoaderManagerClient,
    pub incremental_service: super::IncrementalServiceHandle,
    /// The Handler returned by D01's one process-shared `IoThread::getHandler()` equivalent.
    pub android_io_handler: Handler,
}

/// Constructor inputs reached by the current empty-session PackageInstaller boot path. Install,
/// verification, and committed-session effects attach later as one operation-only edge.
pub struct NativePackageInstallerBootSystemServerDependencies {
    /// Android `/data` root; the owner restores `/data/system/install_sessions.xml`.
    pub data_root: PathBuf,
    pub package_environment: Arc<dyn PackageInstallerPackageEnvironmentSource>,
    pub system_config_environment: Arc<dyn PackageInstallerSystemConfigEnvironmentSource>,
    pub apex_environment: Arc<dyn PackageInstallerApexEnvironmentSource>,
    pub app_ops_environment: Arc<dyn PackageInstallerAppOpsEnvironmentSource>,
    pub permission_environment: Arc<dyn PackageInstallerPermissionEnvironmentSource>,
    pub user_environment: Arc<dyn PackageInstallerUserEnvironmentSource>,
    pub platform_environment: Arc<dyn PackageInstallerPlatformEnvironmentSource>,
    pub data_loader_manager: NativeDataLoaderManagerClient,
    pub incremental_service: super::IncrementalServiceHandle,
    pub android_io_handler: Handler,
}

#[derive(Clone, Copy, Default, Eq, PartialEq)]
enum SystemReadyState {
    #[default]
    NotStarted,
    InProgress,
    Ready,
}

/// State of the single direct PackageInstaller -> Package composition transaction.
///
/// Package's staged-session source and nested Binder are both exact-once attachments.  There is
/// no safe rollback after the source has crossed into Package, so a failed attempt is terminal
/// for this unpublished owner.  In particular, a Binder release alone is never evidence that
/// Package retained it.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum PackageOwnerAttachmentState {
    #[default]
    NotStarted,
    InProgress,
    Attached,
    Failed,
}

#[derive(Default)]
struct LifecycleState {
    binder_released: bool,
    package_owner_attachment: PackageOwnerAttachmentState,
    system_ready: SystemReadyState,
    staged_sessions_restored: SystemReadyState,
    activity_manager_ready: bool,
    boot_completed: SystemReadyState,
    shutdown: bool,
}

/// Complete PackageInstaller owner before PackageManager receives its nested Binder.
#[must_use = "PackageManager must retain the nested Binder and drive systemReady, final staged restore, and activity-manager-ready"]
pub struct UnpublishedNativePackageInstallerOwner {
    service: NativePackageInstallerService,
    binder: Mutex<Option<Strong<dyn INativePackageInstaller>>>,
    callback_target: super::PackageInstallerCallbackTarget,
    runtime: Arc<PackageInstallerOwnerRuntime>,
    // Serializes the non-rollbackable direct Package attachment with shutdown. It is not an
    // owner-state store: LifecycleState below remains the sole publication gate.
    package_attachment_gate: Mutex<()>,
    lifecycle: Mutex<LifecycleState>,
    storage: Arc<LatePackageInstallerStorage>,
    streaming_storage: Arc<LatePackageInstallerStreamingStorage>,
    device_policy: Arc<LatePackageInstallerDevicePolicyEnvironmentSource>,
    configuration: Arc<LatePackageInstallerConfigurationEnvironmentSource>,
    install_volume: Arc<LatePackageInstallerInstallVolumeSources>,
    ui: Arc<LatePackageInstallerUiEffectsSource>,
    staging: Arc<LatePackageInstallerStagingEffectsSource>,
    constraints: Arc<LatePackageInstallerConstraintEffectsSource>,
    effects: Arc<ProductionPackageInstallerEffects>,
    owner_handler: Handler,
}

/// The two narrow views exported by D05's one live Storage owner.
///
/// They may be distinct adapter objects, but both must forward to the same D05 authority. The
/// PackageInstaller attachment installs them together before systemReady and never replaces them.
pub struct PackageInstallerStorageSources {
    pub sessions: Arc<dyn PackageInstallerStorage>,
    pub streaming: Arc<dyn PackageInstallerStreamingStorage>,
}

/// Package-owned publication sink used during PMS construction.
///
/// A Package adapter implements these exact operations over one unpublished Package instance.
/// PackageInstaller controls their non-retryable ordering; Integration supplies one adapter and
/// never receives session data or a Package registry handle with which to compose state.
pub trait PackageInstallerPackagePublicationSource: Send + Sync {
    fn attach_staged_session_source(
        &self,
        source: Arc<dyn PackageInstallerStagedSessionSource>,
    ) -> Result<(), String>;
    fn staged_apex_transition_observer(
        &self,
    ) -> Result<Arc<dyn PackageInstallerStagedApexTransitionObserver>, String>;
    fn attach_package_installer_binder(
        &self,
        binder: Strong<dyn INativePackageInstaller>,
    ) -> Result<(), String>;
}

/// Retained direct PackageInstaller → Package attachment.
///
/// Keep this object alive with the system_server process. The observer producer stores a Weak;
/// dropping this object models the Package consumer's lifecycle end and unregisters just this
/// observer entry without retaining PackageInstaller state in Package.
#[must_use = "retain this for the lifetime of Package's staged-APEX observer attachment"]
pub struct PackageInstallerPackageOwnerAttachment {
    _observer: Arc<dyn PackageInstallerStagedApexTransitionObserver>,
    _registration: StagedApexTransitionRegistration,
}

fn package_owner_attachment_required_error(
    state: PackageOwnerAttachmentState,
    operation: &str,
) -> String {
    match state {
        PackageOwnerAttachmentState::NotStarted => format!(
            "PackageInstaller {operation} requires the direct staged-session source and nested Binder attachment to Package"
        ),
        PackageOwnerAttachmentState::InProgress => format!(
            "PackageInstaller {operation} is blocked while the direct Package attachment is in progress"
        ),
        PackageOwnerAttachmentState::Attached => format!(
            "PackageInstaller {operation} is invalid because the direct Package attachment already completed"
        ),
        PackageOwnerAttachmentState::Failed => format!(
            "PackageInstaller {operation} is blocked because the non-retryable direct Package attachment failed"
        ),
    }
}

impl UnpublishedNativePackageInstallerOwner {
    /// Returns PackageManager's private API-34 low-storage edge into this exact nested owner.
    pub fn low_storage_source(&self) -> Arc<dyn super::PackageInstallerLowStorageSource> {
        Arc::new(self.service.clone())
    }

    /// Supplies PackageManagerNative/StagingManager with a live read-only view of the sole
    /// PackageInstaller session authority. The handle may be wired during composition, but every
    /// query fails closed until [`Self::restore_and_apply_staged_sessions`] has completed the
    /// final PMS staged-session phase.
    fn staged_session_source(&self) -> Arc<dyn PackageInstallerStagedSessionSource> {
        self.service.staged_session_source()
    }

    /// Attaches PackageInstaller's one concrete Binder and its live staged-APEX source to the
    /// one unpublished Package owner.
    ///
    /// This is the direct production composition path for Package's PackageInstaller publication
    /// gate. It performs no state copy or readiness shortcut:
    ///
    /// 1. attach the source adapter while it is still fail-closed;
    /// 2. retain Package's payload-free observer with PackageInstaller;
    /// 3. release the exact nested `INativePackageInstaller` Binder once and hand its same
    ///    `SpIBinder` to Package.
    ///
    /// The caller must retain the returned attachment, then attach D05 Storage and drive
    /// [`Self::on_system_ready`] followed by [`Self::restore_and_apply_staged_sessions`]. Any
    /// failure makes this unpublished owner terminal: Package's exact-once source may already be
    /// attached, and a released Binder is not proof that Package retained it. This method never
    /// replaces the source, retries a partial transaction, or invents a ready session set.
    pub fn attach_to_package_owner(
        &self,
        package_owner: &dyn PackageInstallerPackagePublicationSource,
    ) -> Result<PackageInstallerPackageOwnerAttachment, String> {
        let _attachment_gate = match self.package_attachment_gate.lock() {
            Ok(gate) => gate,
            Err(_) => {
                self.fail_package_owner_attachment();
                return Err(
                    "PackageInstaller direct Package attachment gate is poisoned".to_owned(),
                );
            }
        };
        self.begin_package_owner_attachment()?;

        // This order is API-34 composition order and intentionally cannot be retried after an
        // error: Package retains the source before it can retain the nested Binder.  Keep all
        // external calls outside the lifecycle mutex; the in-progress state blocks concurrent
        // Storage/systemReady from mistaking Binder release for a completed Package handoff.
        let attachment = (|| {
            package_owner
                .attach_staged_session_source(self.staged_session_source())
                .map_err(|error| {
                    format!(
                        "attaching PackageInstaller staged-session source to Package failed: {error}"
                    )
                })?;

            let observer: Arc<dyn PackageInstallerStagedApexTransitionObserver> =
                package_owner.staged_apex_transition_observer().map_err(|error| {
                    format!(
                        "obtaining Package staged-APEX observer after source attachment failed: {error}"
                    )
                })?;
            let registration = self
                .register_staged_apex_transition_observer(&observer)
                .map_err(|error| {
                    format!(
                        "registering Package staged-APEX observer after source attachment failed: {error}"
                    )
                })?;
            let binder = self.release_binder_for_package().map_err(|error| {
                format!(
                    "releasing PackageInstaller Binder after staged-session attachment failed: {error}"
                )
            })?;
            if let Err(error) = package_owner.attach_package_installer_binder(binder) {
                drop(registration);
                return Err(format!(
                    "PackageInstaller Binder handoff to Package failed after staged-session attachment: {error}"
                ));
            }
            Ok(PackageInstallerPackageOwnerAttachment {
                _observer: observer,
                _registration: registration,
            })
        })();

        match attachment {
            Ok(attachment) => {
                if let Err(error) = self.complete_package_owner_attachment() {
                    // The direct Package attachment has already happened, but shutdown or a
                    // poisoned lifecycle lock means this owner can no longer prove the complete
                    // transaction to its later lifecycle gates. Fail closed permanently.
                    self.fail_package_owner_attachment();
                    drop(attachment);
                    return Err(error);
                }
                Ok(attachment)
            }
            Err(error) => {
                self.fail_package_owner_attachment();
                Err(error)
            }
        }
    }

    /// Attaches D05's real PackageInstaller Storage authority after StorageManager has started.
    ///
    /// API 34 creates PackageInstaller with PackageManager before StorageManagerService starts.
    /// PackageManager must first take its nested Binder; this exact-once edge then attaches D05
    /// after Storage starts and before the PackageManager `systemReady` lifecycle gate begins
    /// recovery/publication.
    pub fn attach_storage(&self, storage: PackageInstallerStorageSources) -> Result<(), String> {
        let lifecycle = self.lock_lifecycle()?;
        if lifecycle.shutdown {
            return Err("PackageInstaller is shutting down".to_owned());
        }
        if lifecycle.package_owner_attachment != PackageOwnerAttachmentState::Attached {
            return Err(package_owner_attachment_required_error(
                lifecycle.package_owner_attachment,
                "Storage attachment",
            ));
        }
        if !lifecycle.binder_released {
            return Err(
                "PackageInstaller Storage must attach after PackageManager Binder construction"
                    .to_owned(),
            );
        }
        if lifecycle.system_ready != SystemReadyState::NotStarted {
            return Err(
                "PackageInstaller Storage must attach before systemReady reconciliation".to_owned(),
            );
        }
        // Keep the lifecycle lock until the no-I/O attachment has completed so a concurrent
        // systemReady call cannot pass its gate between the check and exact-once installation.
        // Both views are private until this point, so the two prechecks plus installations are
        // one composition transaction with no externally reachable intermediate state.
        self.storage.can_attach()?;
        self.streaming_storage.can_attach()?;
        self.service.attach_storage(storage.sessions)?;
        self.streaming_storage.attach(storage.streaming)
    }

    /// Attaches only Storage's session/stage authority for the matched empty-session boot. The
    /// DataLoader streaming view is operation-only and remains unavailable until explicitly
    /// attached; no placeholder is accepted.
    pub fn attach_storage_for_boot_restore(
        &self,
        sessions: Arc<dyn PackageInstallerStorage>,
    ) -> Result<(), String> {
        let lifecycle = self.lock_lifecycle()?;
        if lifecycle.shutdown {
            return Err("PackageInstaller is shutting down".to_owned());
        }
        if lifecycle.package_owner_attachment != PackageOwnerAttachmentState::Attached {
            return Err(package_owner_attachment_required_error(
                lifecycle.package_owner_attachment,
                "Storage attachment",
            ));
        }
        if !lifecycle.binder_released {
            return Err(
                "PackageInstaller Storage must attach after PackageManager Binder construction"
                    .to_owned(),
            );
        }
        if lifecycle.system_ready != SystemReadyState::NotStarted {
            return Err(
                "PackageInstaller Storage must attach before systemReady reconciliation".to_owned(),
            );
        }
        self.storage.can_attach()?;
        self.service.attach_storage(sessions)
    }

    /// Attaches Storage's operation-only DataLoader streaming view exactly once.
    pub fn attach_streaming_storage(
        &self,
        streaming: Arc<dyn PackageInstallerStreamingStorage>,
    ) -> Result<(), String> {
        let lifecycle = self.lock_lifecycle()?;
        if lifecycle.shutdown {
            return Err("PackageInstaller is shutting down".to_owned());
        }
        self.streaming_storage.attach(streaming)
    }

    /// Attaches StorageManager's live volume/capacity capability exactly once.
    ///
    /// This is separate from stage attachment because Storage owns both capabilities but PI's
    /// placement policy consumes neither stage state nor a Storage-selected result.
    pub fn attach_install_volume_storage(
        &self,
        source: Arc<dyn PackageInstallerInstallVolumeStorageSource>,
    ) -> Result<(), String> {
        let lifecycle = self.lock_lifecycle()?;
        if lifecycle.shutdown {
            return Err("PackageInstaller is shutting down".to_owned());
        }
        self.install_volume.attach_storage(source)
    }

    /// Attaches SettingsProvider's live `force_allow_on_external` fact exactly once.
    pub fn attach_install_volume_settings(
        &self,
        source: Arc<dyn PackageInstallerInstallVolumeSettingsSource>,
    ) -> Result<(), String> {
        let lifecycle = self.lock_lifecycle()?;
        if lifecycle.shutdown {
            return Err("PackageInstaller is shutting down".to_owned());
        }
        self.install_volume.attach_settings(source)
    }

    /// Attaches Resources/RRO's live `config_allow3rdPartyAppOnInternal` fact exactly once.
    pub fn attach_install_volume_resources(
        &self,
        source: Arc<dyn PackageInstallerInstallVolumeResourcesSource>,
    ) -> Result<(), String> {
        let lifecycle = self.lock_lifecycle()?;
        if lifecycle.shutdown {
            return Err("PackageInstaller is shutting down".to_owned());
        }
        self.install_volume.attach_resources(source)
    }

    /// Attaches SystemProperties' live maximum-size-check escape hatch exactly once.
    pub fn attach_install_volume_system_properties(
        &self,
        source: Arc<dyn PackageInstallerInstallVolumeSystemPropertiesSource>,
    ) -> Result<(), String> {
        let lifecycle = self.lock_lifecycle()?;
        if lifecycle.shutdown {
            return Err("PackageInstaller is shutting down".to_owned());
        }
        self.install_volume.attach_system_properties(source)
    }

    /// Attaches StagingManager after its later SystemServer dependencies exist and before PMS
    /// enters PackageInstaller `systemReady`.
    pub fn attach_staging(
        &self,
        staging: Arc<dyn PackageInstallerStagingEffectsSource>,
    ) -> Result<(), String> {
        let lifecycle = self.lock_lifecycle()?;
        if lifecycle.shutdown {
            return Err("PackageInstaller is shutting down".to_owned());
        }
        if lifecycle.system_ready != SystemReadyState::NotStarted {
            return Err("PackageInstaller Staging must attach before systemReady".to_owned());
        }
        self.staging.attach(staging)
    }

    /// Attaches GentleUpdate's real AMS/JobScheduler-backed constraint endpoint before
    /// `systemReady`; no early placeholder or default-success evaluator is accepted.
    pub fn attach_constraints(
        &self,
        constraints: Arc<dyn PackageInstallerConstraintEffectsSource>,
    ) -> Result<(), String> {
        let lifecycle = self.lock_lifecycle()?;
        if lifecycle.shutdown {
            return Err("PackageInstaller is shutting down".to_owned());
        }
        if lifecycle.system_ready != SystemReadyState::NotStarted {
            return Err("PackageInstaller constraints must attach before systemReady".to_owned());
        }
        self.constraints.attach(constraints)
    }

    /// Constructs and attaches PackageInstaller's real GentleUpdate owner on this owner's one
    /// Handler. ActivityManager and Package remain the live authorities for callbacks and UID
    /// name resolution.
    pub fn attach_gentle_update_constraints(
        &self,
        activity_manager: Arc<dyn PackageInstallerUidImportanceSource>,
        packages: Arc<dyn PackageInstallerPackageEnvironmentSource>,
    ) -> Result<(), String> {
        self.attach_constraints(NativeGentleUpdateConstraintEffects::new(
            activity_manager,
            packages,
            &self.owner_handler,
        ))
    }

    /// Attaches the real non-boot Package, verification, and AMS effects as one edge. The current
    /// empty restore does not require it; the first operation or non-empty staged root does.
    pub fn attach_operation_effects(
        &self,
        effects: PackageInstallerOperationEffects,
    ) -> Result<(), String> {
        let lifecycle = self.lock_lifecycle()?;
        if lifecycle.shutdown {
            return Err("PackageInstaller is shutting down".to_owned());
        }
        self.effects.attach_operation_effects(effects)
    }

    /// Attaches D02's later-started DevicePolicy endpoint exactly once.
    ///
    /// DevicePolicy is not consulted by session-file recovery, so this may occur after
    /// PackageInstaller systemReady. Until it succeeds, organization-management, silent-install,
    /// and secure-FRP authorization calls fail closed at their individual boundaries.
    pub fn attach_device_policy(
        &self,
        device_policy: Arc<dyn PackageInstallerDevicePolicyEnvironmentSource>,
    ) -> Result<(), String> {
        let lifecycle = self.lock_lifecycle()?;
        if lifecycle.shutdown {
            return Err("PackageInstaller is shutting down".to_owned());
        }
        self.device_policy.attach(device_policy)
    }

    /// Attaches the real Settings/DeviceConfig fact source exactly once.
    /// Missing configuration blocks only the secure-FRP/preapproval operations that query it.
    pub fn attach_configuration(
        &self,
        configuration: Arc<dyn PackageInstallerConfigurationEnvironmentSource>,
    ) -> Result<(), String> {
        let lifecycle = self.lock_lifecycle()?;
        if lifecycle.shutdown {
            return Err("PackageInstaller is shutting down".to_owned());
        }
        self.configuration.attach(configuration)
    }

    /// Attaches the real PackageInstaller UI/PendingIntent consumer exactly once.
    /// Missing UI blocks only UI-bearing operations and is never treated as user approval.
    pub fn attach_ui(&self, ui: Arc<dyn PackageInstallerUiEffectsSource>) -> Result<(), String> {
        let lifecycle = self.lock_lifecycle()?;
        if lifecycle.shutdown {
            return Err("PackageInstaller is shutting down".to_owned());
        }
        self.ui.attach(ui)
    }

    /// Registers PackageManagerNative's payload-free staged-APEX notifier during the sole
    /// [`Self::attach_to_package_owner`] transaction. It follows source attachment and precedes
    /// `restore_and_apply_staged_sessions(StagedRestoreBootFacts)` so final staged recovery produces its initial
    /// transition. Duplicate registrations create
    /// independent API-34 observer-list entries; dropping either returned handle unregisters only
    /// that entry. The producer stores only a Weak, so Integration must retain the observer Arc
    /// alongside this registration; dropping the Arc models consumer death and suppresses queued
    /// delivery without retaining Package state in PackageInstaller.
    fn register_staged_apex_transition_observer(
        &self,
        observer: &Arc<dyn PackageInstallerStagedApexTransitionObserver>,
    ) -> Result<StagedApexTransitionRegistration, String> {
        let lifecycle = self.lock_lifecycle()?;
        if lifecycle.shutdown {
            return Err("PackageInstaller is shutting down".to_owned());
        }
        let registration = self
            .service
            .register_staged_apex_transition_observer(observer);
        drop(lifecycle);
        Ok(registration)
    }

    /// Begins the one non-rollbackable Package attachment transaction.
    fn begin_package_owner_attachment(&self) -> Result<(), String> {
        let mut lifecycle = self.lock_lifecycle()?;
        if lifecycle.shutdown {
            return Err("PackageInstaller is shutting down".to_owned());
        }
        if lifecycle.system_ready != SystemReadyState::NotStarted {
            return Err(
                "PackageInstaller must attach to Package before systemReady reconciliation"
                    .to_owned(),
            );
        }
        match lifecycle.package_owner_attachment {
            PackageOwnerAttachmentState::NotStarted => {
                if lifecycle.binder_released {
                    return Err(
                        "PackageInstaller Binder was already released before Package attachment"
                            .to_owned(),
                    );
                }
                lifecycle.package_owner_attachment = PackageOwnerAttachmentState::InProgress;
                Ok(())
            }
            state => Err(package_owner_attachment_required_error(
                state,
                "a new Package attachment",
            )),
        }
    }

    /// Records the only successful terminal state after Package has retained both dependencies.
    fn complete_package_owner_attachment(&self) -> Result<(), String> {
        let mut lifecycle = self.lock_lifecycle()?;
        if lifecycle.shutdown {
            return Err(
                "PackageInstaller shut down while attaching its nested Binder to Package"
                    .to_owned(),
            );
        }
        if lifecycle.package_owner_attachment != PackageOwnerAttachmentState::InProgress {
            return Err(package_owner_attachment_required_error(
                lifecycle.package_owner_attachment,
                "completion of the Package attachment",
            ));
        }
        lifecycle.package_owner_attachment = PackageOwnerAttachmentState::Attached;
        Ok(())
    }

    /// Once Package's source attachment has been attempted, only fail-closed shutdown remains
    /// safe. Deliberately ignore a poisoned lock here so the original external failure remains
    /// visible; every subsequent public lifecycle entry rejects a poisoned lifecycle lock.
    fn fail_package_owner_attachment(&self) {
        if let Ok(mut lifecycle) = self.lifecycle.lock() {
            if lifecycle.package_owner_attachment == PackageOwnerAttachmentState::InProgress {
                lifecycle.package_owner_attachment = PackageOwnerAttachmentState::Failed;
            }
        }
    }

    /// Original concrete local cast support. The consumer still performs the original
    /// ServiceManager("package").getPackageInstaller() lookup and must match this exact Binder.
    pub fn launcher_callback_target(&self) -> super::PackageInstallerCallbackTarget {
        self.callback_target.clone()
    }

    /// Releases the unique Binder that PackageManager returns from `getPackageInstaller()`.
    /// There is intentionally no PackageInstaller ServiceManager publication API.
    fn release_binder_for_package(&self) -> Result<Strong<dyn INativePackageInstaller>, String> {
        let mut lifecycle = self.lock_lifecycle()?;
        if lifecycle.shutdown {
            return Err("PackageInstaller is shutting down".to_owned());
        }
        if lifecycle.binder_released {
            return Err(
                "PackageInstaller Binder was already released to PackageManager".to_owned(),
            );
        }
        if lifecycle.system_ready != SystemReadyState::NotStarted {
            return Err(
                "PackageInstaller Binder must be constructed with PackageManager before systemReady"
                    .to_owned(),
            );
        }
        if lifecycle.package_owner_attachment != PackageOwnerAttachmentState::InProgress {
            return Err(package_owner_attachment_required_error(
                lifecycle.package_owner_attachment,
                "PackageInstaller Binder release",
            ));
        }
        let binder = self
            .binder
            .lock()
            .map_err(|_| "PackageInstaller Binder handoff lock is poisoned".to_owned())?
            .take()
            .ok_or_else(|| "PackageInstaller Binder handoff was already consumed".to_owned())?;
        lifecycle.binder_released = true;
        Ok(binder)
    }

    /// Mirrors `PackageManagerService.systemReady()` calling
    /// `PackageInstallerService.systemReady()` before the activity-manager-ready boot phase.
    pub fn on_system_ready(&self) -> Result<(), String> {
        {
            let mut lifecycle = self.lock_lifecycle()?;
            if lifecycle.shutdown {
                return Err("PackageInstaller is shutting down".to_owned());
            }
            if lifecycle.package_owner_attachment != PackageOwnerAttachmentState::Attached {
                return Err(package_owner_attachment_required_error(
                    lifecycle.package_owner_attachment,
                    "systemReady reconciliation",
                ));
            }
            if !lifecycle.binder_released {
                return Err(
                    "PackageInstaller systemReady preceded PackageManager Binder construction"
                        .to_owned(),
                );
            }
            if !self.service.storage_attached() {
                return Err(
                    "PackageInstaller systemReady requires an attached Storage authority"
                        .to_owned(),
                );
            }
            match lifecycle.system_ready {
                SystemReadyState::Ready => return Ok(()),
                SystemReadyState::InProgress => {
                    return Err("PackageInstaller systemReady is already in progress".to_owned())
                }
                SystemReadyState::NotStarted => {}
            }
            lifecycle.system_ready = SystemReadyState::InProgress;
        }
        match self.service.on_system_ready() {
            Ok(()) => {
                let mut lifecycle = self.lock_lifecycle()?;
                if lifecycle.shutdown {
                    drop(lifecycle);
                    let _ = self.service.begin_shutdown();
                    return Err(
                        "PackageInstaller shut down during systemReady reconciliation".to_owned(),
                    );
                }
                lifecycle.system_ready = SystemReadyState::Ready;
                Ok(())
            }
            Err(error) => {
                if let Ok(mut lifecycle) = self.lifecycle.lock() {
                    lifecycle.system_ready = SystemReadyState::NotStarted;
                }
                Err(error)
            }
        }
    }

    /// Mirrors the final `PackageManagerService.systemReady()` invocation of
    /// `PackageInstallerService.restoreAndApplyStagedSessionIfNeeded()`.
    ///
    /// This follows ordinary PackageInstaller `systemReady` and the real Package install,
    /// verification, StagingManager, and D03 attachments. Until this method succeeds, the
    /// Package-attached staged-session source remains fail-closed and Package cannot release
    /// either `package` Binder endpoint. `boot` must be captured at this lifecycle call from
    /// Package's upgrading authority and the live system-property authority; it is not a host
    /// default or a PackageInstaller-owned cache.
    pub fn restore_and_apply_staged_sessions(
        &self,
        boot: StagedRestoreBootFacts,
    ) -> Result<(), String> {
        {
            let mut lifecycle = self.lock_lifecycle()?;
            if lifecycle.shutdown {
                return Err("PackageInstaller is shutting down".to_owned());
            }
            if lifecycle.system_ready != SystemReadyState::Ready {
                return Err(
                    "PackageInstaller staged-session restore preceded systemReady".to_owned(),
                );
            }
            match lifecycle.staged_sessions_restored {
                SystemReadyState::Ready => return Ok(()),
                SystemReadyState::InProgress => {
                    return Err(
                        "PackageInstaller staged-session restore is already in progress".to_owned(),
                    )
                }
                SystemReadyState::NotStarted => {}
            }
            lifecycle.staged_sessions_restored = SystemReadyState::InProgress;
        }
        match self.service.restore_and_apply_staged_sessions(boot) {
            Ok(()) => {
                let mut lifecycle = self.lock_lifecycle()?;
                if lifecycle.shutdown {
                    drop(lifecycle);
                    let _ = self.service.begin_shutdown();
                    return Err(
                        "PackageInstaller shut down during staged-session restore".to_owned()
                    );
                }
                lifecycle.staged_sessions_restored = SystemReadyState::Ready;
                Ok(())
            }
            Err(error) => {
                if let Ok(mut lifecycle) = self.lifecycle.lock() {
                    lifecycle.staged_sessions_restored = SystemReadyState::NotStarted;
                }
                Err(error)
            }
        }
    }

    /// Mirrors PackageInstaller's SystemService lifecycle at
    /// `PHASE_ACTIVITY_MANAGER_READY`.
    pub fn on_activity_manager_ready(&self) -> Result<(), String> {
        let mut lifecycle = self.lock_lifecycle()?;
        if lifecycle.shutdown {
            return Err("PackageInstaller is shutting down".to_owned());
        }
        if lifecycle.system_ready != SystemReadyState::Ready
            || lifecycle.staged_sessions_restored != SystemReadyState::Ready
        {
            return Err(
                "PackageInstaller reached activity-manager-ready before staged-session restore"
                    .to_owned(),
            );
        }
        if lifecycle.activity_manager_ready {
            return Ok(());
        }
        self.service.on_activity_manager_ready();
        lifecycle.activity_manager_ready = true;
        Ok(())
    }

    /// Mirrors StagingManager's PHASE_BOOT_COMPLETED lifecycle and its BOOT_COMPLETED future.
    pub fn on_boot_completed(&self) -> Result<(), String> {
        {
            let mut lifecycle = self.lock_lifecycle()?;
            if lifecycle.shutdown {
                return Err("PackageInstaller is shutting down".to_owned());
            }
            if lifecycle.staged_sessions_restored != SystemReadyState::Ready {
                return Err(
                    "PackageInstaller BOOT_COMPLETED preceded staged-session restore".to_owned(),
                );
            }
            match lifecycle.boot_completed {
                SystemReadyState::Ready => return Ok(()),
                SystemReadyState::InProgress => {
                    return Err("PackageInstaller BOOT_COMPLETED is already in progress".to_owned())
                }
                SystemReadyState::NotStarted => {
                    lifecycle.boot_completed = SystemReadyState::InProgress;
                }
            }
        }
        if let Err(error) = self.service.on_staged_boot_completed() {
            if let Ok(mut lifecycle) = self.lifecycle.lock() {
                lifecycle.boot_completed = SystemReadyState::NotStarted;
            }
            return Err(error);
        }
        let mut lifecycle = self.lock_lifecycle()?;
        if lifecycle.shutdown {
            return Err("PackageInstaller shut down during BOOT_COMPLETED".to_owned());
        }
        lifecycle.boot_completed = SystemReadyState::Ready;
        Ok(())
    }

    /// Mirrors `DeletePackageHelper` notifying PackageInstaller after an installer package is
    /// removed. Session recovery must have completed so the callback observes the sole restored
    /// session graph rather than an empty pre-ready map.
    pub fn on_installer_package_deleted(&self, app_id: i32, user_id: i32) -> Result<(), String> {
        {
            let lifecycle = self.lock_lifecycle()?;
            if lifecycle.shutdown {
                return Err("PackageInstaller is shutting down".to_owned());
            }
            if lifecycle.staged_sessions_restored != SystemReadyState::Ready {
                return Err(
                    "installer-package deletion arrived before staged-session restore".to_owned(),
                );
            }
        }
        self.service.on_installer_package_deleted(app_id, user_id)
    }

    /// Mirrors `StorageEventHelper` reconciling PackageInstaller stages when a private volume is
    /// mounted. The Storage owner remains the sole volume/stage authority.
    pub fn on_private_volume_mounted(&self, volume_uuid: &str) -> Result<(), String> {
        {
            let lifecycle = self.lock_lifecycle()?;
            if lifecycle.shutdown {
                return Err("PackageInstaller is shutting down".to_owned());
            }
            if lifecycle.staged_sessions_restored != SystemReadyState::Ready {
                return Err("private-volume mount arrived before staged-session restore".to_owned());
            }
        }
        self.service.on_private_volume_mounted(volume_uuid)
    }

    /// Name of the sole owner thread, for product thread-topology diagnostics.
    pub fn handler_thread_name(&self) -> &'static str {
        PACKAGE_INSTALLER_THREAD_NAME
    }

    pub fn shutdown(&self) -> Result<(), String> {
        // Do not allow shutdown to split a successful Package source/Binder transaction after
        // Package has retained it but before this owner can publish the matching lifecycle state.
        // A prior panic has already made attachment fail closed; shutdown must still release the
        // real owner resources, so it deliberately recovers this serialization lock.
        let _attachment_gate = self
            .package_attachment_gate
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        {
            let mut lifecycle = self.lock_lifecycle()?;
            if lifecycle.shutdown {
                return Ok(());
            }
            lifecycle.shutdown = true;
        }
        // Revoke live source publication and clear Weak observer entries before quitting the
        // owner queue. Already queued transitions re-check registration IDs and become no-ops.
        let effects_shutdown = self.service.begin_shutdown();
        self.binder
            .lock()
            .map_err(|_| "PackageInstaller Binder handoff lock is poisoned".to_owned())?
            .take();
        let runtime_shutdown = self.runtime.shutdown();
        effects_shutdown.and(runtime_shutdown)
    }

    fn lock_lifecycle(&self) -> Result<MutexGuard<'_, LifecycleState>, String> {
        self.lifecycle
            .lock()
            .map_err(|_| "PackageInstaller lifecycle lock is poisoned".to_owned())
    }
}

/// Constructs PackageInstaller using its exact owner HandlerThread and the supplied shared
/// IoThread Handler. D05 Storage is intentionally not a construction dependency: the caller
/// attaches it through [`UnpublishedNativePackageInstallerOwner::attach_storage`] after
/// StorageManagerService starts and before `on_system_ready`.
pub fn compose_native_package_installer(
    dependencies: NativePackageInstallerSystemServerDependencies,
) -> Result<UnpublishedNativePackageInstallerOwner, String> {
    let NativePackageInstallerSystemServerDependencies {
        data_root,
        package_environment,
        system_config_environment,
        apex_environment,
        app_ops_environment,
        permission_environment,
        user_environment,
        platform_environment,
        package_effects,
        verification_effects,
        activity_manager_effects,
        data_loader_manager,
        incremental_service,
        android_io_handler,
    } = dependencies;
    compose_native_package_installer_internal(
        NativePackageInstallerBootSystemServerDependencies {
            data_root,
            package_environment,
            system_config_environment,
            apex_environment,
            app_ops_environment,
            permission_environment,
            user_environment,
            platform_environment,
            data_loader_manager,
            incremental_service,
            android_io_handler,
        },
        Some(PackageInstallerOperationEffects {
            package: package_effects,
            verification: verification_effects,
            activity_manager: activity_manager_effects,
        }),
    )
}

/// Constructs the original PackageInstaller owner for the matched empty-session boot without
/// claiming readiness for install-operation owners that are not reached by that path.
pub fn compose_native_package_installer_for_boot_restore(
    dependencies: NativePackageInstallerBootSystemServerDependencies,
) -> Result<UnpublishedNativePackageInstallerOwner, String> {
    compose_native_package_installer_internal(dependencies, None)
}

fn compose_native_package_installer_internal(
    dependencies: NativePackageInstallerBootSystemServerDependencies,
    operation_effects: Option<PackageInstallerOperationEffects>,
) -> Result<UnpublishedNativePackageInstallerOwner, String> {
    let NativePackageInstallerBootSystemServerDependencies {
        data_root,
        package_environment,
        system_config_environment,
        apex_environment,
        app_ops_environment,
        permission_environment,
        user_environment,
        platform_environment,
        data_loader_manager,
        incremental_service,
        android_io_handler,
    } = dependencies;
    if !data_root.is_absolute() {
        return Err("PackageInstaller requires an absolute Android data root".to_owned());
    }

    let storage = Arc::new(LatePackageInstallerStorage::default());
    let streaming_storage = Arc::new(LatePackageInstallerStreamingStorage::default());
    let device_policy = Arc::new(LatePackageInstallerDevicePolicyEnvironmentSource::default());
    let configuration = Arc::new(LatePackageInstallerConfigurationEnvironmentSource::default());
    let install_volume = Arc::new(LatePackageInstallerInstallVolumeSources::default());
    let ui = Arc::new(LatePackageInstallerUiEffectsSource::default());
    let staging = Arc::new(LatePackageInstallerStagingEffectsSource::default());
    let constraints = Arc::new(LatePackageInstallerConstraintEffectsSource::default());

    let environment: Arc<dyn super::PackageInstallerEnvironment> = Arc::new(
        ProductionPackageInstallerEnvironment::new_with_install_volume_sources(
            package_environment,
            system_config_environment,
            apex_environment,
            app_ops_environment,
            permission_environment,
            user_environment,
            device_policy.clone(),
            configuration.clone(),
            install_volume.clone(),
            platform_environment,
        ),
    );
    let streaming = Arc::new(super::PackageInstallerStreamingAdapter::new(
        incremental_service,
        data_loader_manager,
        streaming_storage.clone(),
    )?);
    let effects = Arc::new(ProductionPackageInstallerEffects::new_for_boot_restore(
        streaming.clone(),
        staging.clone(),
        ui.clone(),
        constraints.clone(),
    ));
    if let Some(operation_effects) = operation_effects {
        effects.attach_operation_effects(operation_effects)?;
    }
    let service_effects: Arc<dyn super::PackageInstallerEffects> = effects.clone();

    let thread = HandlerThread::start(PACKAGE_INSTALLER_THREAD_NAME, THREAD_PRIORITY_DEFAULT)
        .map_err(|error| format!("starting PackageInstaller HandlerThread: {error}"))?;
    let owner_handler = thread.create_handler(false, false);
    let persistence = PackageInstallerPersistThrottle::new(&android_io_handler);
    let scheduler: Arc<dyn PackageInstallerScheduler> =
        Arc::new(HandlerPackageInstallerScheduler {
            owner: HandlerExecutor::new(&owner_handler),
            owner_handler: owner_handler.clone(),
            persistence,
        });
    let runtime = Arc::new(PackageInstallerOwnerRuntime {
        thread: Mutex::new(Some(thread)),
    });
    let store = Arc::new(SessionStore::for_data_root(data_root));
    let service = match NativePackageInstallerService::from_store(
        environment,
        store,
        scheduler,
        service_effects,
        storage.clone(),
    ) {
        Ok(service) => service,
        Err(error) => {
            let _ = runtime.shutdown();
            return Err(error);
        }
    };
    if let Err(error) = streaming.attach_executor(service.streaming_executor()) {
        let _ = service.begin_shutdown();
        let _ = runtime.shutdown();
        return Err(format!(
            "attaching PackageInstaller streaming to its owner Handler: {error}"
        ));
    }
    let binder = service.clone().into_binder();
    let callback_target = super::PackageInstallerCallbackTarget::new(&service, binder.as_binder());
    Ok(UnpublishedNativePackageInstallerOwner {
        service,
        binder: Mutex::new(Some(binder)),
        callback_target,
        runtime,
        package_attachment_gate: Mutex::new(()),
        lifecycle: Mutex::new(LifecycleState::default()),
        storage,
        streaming_storage,
        device_policy,
        configuration,
        install_volume,
        ui,
        staging,
        constraints,
        effects,
        owner_handler,
    })
}
