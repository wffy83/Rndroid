// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Sole production composition path for the API-34 CredentialManager owner.
//!
//! Credential constructs its owner before it constructs a Binder facade. The final system_server
//! host then supplies the real Package/User lifecycle sources, D03's provider-bind edge, and the
//! selector/PendingIntent consumer. Per-user cache construction happens only on User's unlocking
//! edge. There is no partially-ready Binder, synthetic provider, or private worker queue.

use crate::binder_service::{CredentialUiAttachment, NativeCredentialManagerService};
use crate::{
    CredentialAuthority, CredentialEnvironment, CredentialScheduler, CredentialUiConsumer,
    ProviderEndpointResolver,
};
use binder::Strong;
use native_credential_aidl::aidl::com::android::server::credentials::nativeowner::INativeCredentialManager::INativeCredentialManager;
use std::sync::{Arc, Mutex, MutexGuard};

/// D02 inputs available when Credential constructs its owner state.
///
/// Provider application main-Looper dispatch and app callback executors remain in their own
/// `libnative_credential_provider` and `libnative_credential_client` targets. The scheduler is a
/// handle to system_server's existing process-main Looper; it must never be a private queue.
pub struct NativeCredentialSystemServerDependencies {
    /// Live Package/Permission/User/DevicePolicy/Settings/DeviceConfig facts. The supplying
    /// owners retain all durable state; Credential does not prefetch user, Settings, DeviceConfig,
    /// resource, or DevicePolicy state during `onStart`.
    pub environment: Arc<dyn CredentialEnvironment>,
    /// Existing system_server main Handler queue used by RemoteCredentialService completion,
    /// ResultReceiver delivery, timeout, cancellation, and package-lifecycle completion.
    pub service_scheduler: Arc<dyn CredentialScheduler>,
}

/// Lifetime returned by a real Credential lifecycle source.
///
/// Dropping it unregisters exactly the observer passed to that source. It is deliberately an
/// owner-local token rather than a shared lifecycle framework.
pub trait CredentialLifecycleRegistration: Send + Sync {}

/// Credential's exact `AbstractMasterSystemService.SettingsObserver` projection.
///
/// The callback represents either `Settings.Secure.CREDENTIAL_SERVICE` or
/// `Settings.Secure.USER_SETUP_COMPLETE` for one concrete user. It carries no resolved provider
/// names: this owner reads the live secure setting and Package service-info fact under its own
/// resolver/cache lock, as the Java authority does.
pub trait CredentialSettingsLifecycleObserver: Send + Sync {
    fn credential_service_or_user_setup_changed(&self, user_id: i32) -> Result<(), String>;
}

/// Real Settings observer source supplied by the final system_server host.
///
/// It is installed at the Credential equivalent of
/// `AbstractMasterSystemService.onBootPhase(PHASE_THIRD_PARTY_APPS_CAN_START)`, using the existing
/// `BackgroundThread.getHandler()` / `android.bg` Handler—not Credential's process-main scheduler
/// and not a new executor. It observes exactly `CREDENTIAL_SERVICE` and `USER_SETUP_COMPLETE` for
/// `USER_ALL`, then invokes this observer outside Settings locks with only the changed user id.
/// Registration deliberately has no synthetic all-user replay: User's later unlocking edge reads
/// the live value. The source takes an observer-registration cut before returning, so a subsequent
/// change cannot be lost; on error it must unregister and never issue a callback later.
pub trait CredentialSettingsLifecycleSource: Send + Sync {
    fn register_credential_settings_observer(
        &self,
        observer: Arc<dyn CredentialSettingsLifecycleObserver>,
    ) -> Result<Box<dyn CredentialLifecycleRegistration>, String>;
}

/// Package's exact `PackageMonitor.onPackageRemoved` projection for Credential.
///
/// The Package owner calls this after it has removed its authoritative component/package record,
/// on the original Package lifecycle dispatcher and without retaining a Package global lock across
/// Credential. API-34 does not clear Binder identity around this direct callback, so neither this
/// projection nor its source may add a blanket identity wrapper. Package supplies only its own
/// removed package identity; Credential derives matching components from its exact cached
/// configured-user `CredentialManagerServiceImpl` set, never from a host-provided vector or a
/// post-removal Package re-query.
pub trait CredentialPackageLifecycleObserver: Send + Sync {
    fn package_update_started(&self, user_id: i32, package_name: &str) -> Result<(), String>;
    fn package_update_finished(&self, user_id: i32, package_name: &str);
    /// Returns the API-34 `PackageMonitor.onHandleForceStop(..., doit)` result. `package_names`
    /// is PackageMonitor's original array; Credential needs no action discriminator because its
    /// inherited default restart policy is lazy for both the relevant restart and force-stop
    /// cache-removal paths.
    fn package_force_stopped(&self, user_id: i32, package_names: &[String], doit: bool) -> bool;
    fn package_removed(&self, user_id: i32, package_name: &str) -> Result<(), String>;
}

/// Real Package lifecycle source supplied by the final system_server host.
///
/// Registration is one ordered handoff: the source installs the observer, takes its package-event
/// cut, replays every update-start/update-finish, force-stop query/pass, and removal which raced
/// Credential construction with the original user/package payload, and only then returns the
/// retained registration. `onPackageDataCleared` is a no-op for Credential's inherited multiple
/// mode and `onPackageModified` only repairs Java's null-service placeholder, which Native does
/// not retain after failed construction; the source must not invent substitute callbacks for
/// either. A callback is never delivered while a Package global state lock is held. This closes
/// the restore-to-registration window without a host copy of Credential cache state or a generic
/// event bus. If registration returns an error, the source must already have unregistered the
/// observer and must never issue it a later callback.
pub trait CredentialPackageLifecycleSource: Send + Sync {
    fn register_and_replay_credential_package_observer(
        &self,
        observer: Arc<dyn CredentialPackageLifecycleObserver>,
    ) -> Result<Box<dyn CredentialLifecycleRegistration>, String>;
}

/// Credential's exact `SystemService` lifecycle projection.
///
/// `user_unlocking` is API-34 `AbstractMasterSystemService.onUserUnlocking`: it occurs on the
/// UserController/AMS lifecycle Handler after the User, Package, and Settings facts needed to
/// construct Credential's service cache are available, but before `finishUserUnlocked`.
/// DevicePolicy is deliberately read later at its direct provider-list/UI call sites.
/// `user_stopped` is the later `onUserStopped` edge after app-process teardown, where API-34
/// removes the provider caches and clears `CredentialDescriptionRegistry`. Neither direct callback has an AOSP
/// `clearCallingIdentity` boundary. API-34 CredentialManagerService has no separate
/// `onUserRemoved` override: the User source must deliver this stopped edge before it discards the
/// corresponding User/Package/Settings facts, rather than inventing a Credential removal event.
pub trait CredentialUserLifecycleObserver: Send + Sync {
    fn user_unlocking(&self, user_id: i32) -> Result<(), String>;
    fn user_stopped(&self, user_id: i32) -> Result<(), String>;
}

/// Real User/AMS lifecycle source supplied by the final system_server host.
///
/// In a normal API-34 boot, `CredentialManagerService` is started from SystemServer before
/// UserController dispatches `USER_UNLOCK_MSG`; SystemServiceManager therefore invokes
/// `onUserUnlocking` directly and has no general late-listener replay. Native composition may be
/// attached after that normal point, so this narrow handoff takes one ordered UserController state
/// cut while installing the observer. For every user that is already `RUNNING_UNLOCKING` or
/// `RUNNING_UNLOCKED`, it replays exactly one `user_unlocking` cache-construction effect before
/// any later callback can run. A user that is already stopping, stopped, removed, or absent gets
/// no synthetic callback; if stop races an unlocking replay, the source delivers unlocking then
/// stopped in original order. A generic user-started event is not equivalent.
///
/// Replay and later callbacks remain on their original AOSP lifecycle Handler; the source must
/// not call this owner while holding a User or AMS global lock and must not replace these edges
/// with an executor. If registration returns an error, the source must already have unregistered
/// the observer and must never issue it a later callback.
pub trait CredentialUserLifecycleSource: Send + Sync {
    fn register_and_replay_credential_user_observer(
        &self,
        observer: Arc<dyn CredentialUserLifecycleObserver>,
    ) -> Result<Box<dyn CredentialLifecycleRegistration>, String>;
}

/// Binder object released exactly once for the host's later ServiceManager publication phase.
#[must_use = "SystemServer must register this Binder as credential and acknowledge publication"]
pub struct NativeCredentialUnpublishedBinders {
    /// Publish only as Android's existing `credential` service.
    pub credential: Strong<dyn INativeCredentialManager>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum LifecycleAttachment {
    Unattached,
    Attaching,
    Attached,
}

struct CompositionState {
    provider_endpoint_resolver: Option<Arc<dyn ProviderEndpointResolver>>,
    service: Option<NativeCredentialManagerService>,
    settings_lifecycle: LifecycleAttachment,
    package_lifecycle: LifecycleAttachment,
    user_lifecycle: LifecycleAttachment,
    binder_released: bool,
    published: bool,
    failure: Option<String>,
}

struct NativeCredentialOwnerInner {
    authority: Arc<CredentialAuthority>,
    scheduler: Arc<dyn CredentialScheduler>,
    ui: Arc<CredentialUiAttachment>,
    composition: Mutex<CompositionState>,
}

impl NativeCredentialOwnerInner {
    fn composition(&self) -> Result<MutexGuard<'_, CompositionState>, String> {
        self.composition
            .lock()
            .map_err(|_| "Credential unpublished-composition lock poisoned".to_owned())
    }

    fn ensure_unpublished(state: &CompositionState) -> Result<(), String> {
        Self::ensure_not_failed(state)?;
        if state.binder_released {
            return Err(
                "Credential Binder was already released; late attachment is forbidden".to_owned(),
            );
        }
        Ok(())
    }

    /// Settings' phase-600 ContentObserver and D04's operation-time selector capability are the
    /// only attachments allowed after API-34 `CredentialManagerService.onStart()` publication.
    /// Package/User lifecycle and provider binding remain unpublished-Binder requirements.
    fn ensure_not_failed(state: &CompositionState) -> Result<(), String> {
        if let Some(failure) = &state.failure {
            return Err(format!("Credential composition is invalid: {failure}"));
        }
        Ok(())
    }

    fn fail(state: &mut CompositionState, message: impl Into<String>) -> String {
        let message = message.into();
        state.failure.get_or_insert_with(|| message.clone()).clone()
    }

    fn service(&self) -> Result<Option<NativeCredentialManagerService>, String> {
        let state = self.composition()?;
        if let Some(failure) = &state.failure {
            return Err(format!("Credential composition is invalid: {failure}"));
        }
        Ok(state.service.clone())
    }
}

/// One Credential owner retained by SystemServer until shutdown.
///
/// The host attaches the real Provider, Package, and User/AMS dependencies before it releases the
/// Binder from `onStart()`. API-34 attaches Settings' observer later at
/// `PHASE_THIRD_PARTY_APPS_CAN_START`. D04's selector/AMS PendingIntent consumer may likewise be
/// attached later because it gates an individual UI operation rather than service publication.
/// The host registers the released Binder under `credential` and acknowledges success through
/// [`Self::publication_complete`].
#[must_use = "SystemServer must attach required owners and publish the credential Binder"]
pub struct NativeCredentialSystemServerComposition {
    // These registrations are dropped before `inner`, so no Settings/Package/User callback can
    // retain a live owner during teardown.
    settings_lifecycle_registration: Mutex<Option<Box<dyn CredentialLifecycleRegistration>>>,
    package_lifecycle_registration: Mutex<Option<Box<dyn CredentialLifecycleRegistration>>>,
    user_lifecycle_registration: Mutex<Option<Box<dyn CredentialLifecycleRegistration>>>,
    inner: Arc<NativeCredentialOwnerInner>,
}

impl NativeCredentialSystemServerComposition {
    /// Constructs Credential against live D02 facts while leaving the Binder unconstructed.
    ///
    /// API-34 `CredentialManagerService.onStart` only publishes its Binder; it does not enumerate
    /// users or pre-read DeviceConfig, hybrid-resource, Settings, Package, or DevicePolicy facts.
    /// Per-user state is constructed by the later User/AMS unlocking handoff. No empty registry,
    /// fixture provider, delayed readiness path, or ServiceManager endpoint is installed.
    pub fn compose_for_system_server(
        dependencies: NativeCredentialSystemServerDependencies,
    ) -> Result<NativeCredentialSystemServerComposition, String> {
        let NativeCredentialSystemServerDependencies {
            environment,
            service_scheduler,
        } = dependencies;
        let authority = Arc::new(CredentialAuthority::new(
            environment,
            service_scheduler.clone(),
        ));
        let ui = Arc::new(CredentialUiAttachment::new());
        let inner = Arc::new(NativeCredentialOwnerInner {
            authority,
            scheduler: service_scheduler,
            ui,
            composition: Mutex::new(CompositionState {
                provider_endpoint_resolver: None,
                service: None,
                settings_lifecycle: LifecycleAttachment::Unattached,
                package_lifecycle: LifecycleAttachment::Unattached,
                user_lifecycle: LifecycleAttachment::Unattached,
                binder_released: false,
                published: false,
                failure: None,
            }),
        });
        Ok(Self {
            settings_lifecycle_registration: Mutex::new(None),
            package_lifecycle_registration: Mutex::new(None),
            user_lifecycle_registration: Mutex::new(None),
            inner,
        })
    }

    /// Mandatory live Settings handoff at `PHASE_THIRD_PARTY_APPS_CAN_START`.
    ///
    /// This is deliberately not an `onStart()`/Binder-publication prerequisite. In a normal boot,
    /// User/AMS unlocking callbacks occur only after phase 600; a late Native composition instead
    /// restores already-unlocked users through the User source's ordered state-cut replay. The
    /// source owns the shared `android.bg` Handler and passes only a user id; Credential owns
    /// resolver state, raw Settings reads, direct Package validation, and its cache update.
    pub fn attach_settings_lifecycle(
        &self,
        source: Arc<dyn CredentialSettingsLifecycleSource>,
    ) -> Result<(), String> {
        {
            let mut state = self.inner.composition()?;
            NativeCredentialOwnerInner::ensure_not_failed(&state)?;
            if !state.published {
                return Err(
                    "Credential Settings observer cannot attach before credential Binder publication"
                        .to_owned(),
                );
            }
            match state.settings_lifecycle {
                LifecycleAttachment::Unattached => {
                    state.settings_lifecycle = LifecycleAttachment::Attaching;
                }
                LifecycleAttachment::Attaching => {
                    return Err(
                        "Credential Settings observer attachment is already in progress".to_owned(),
                    );
                }
                LifecycleAttachment::Attached => {
                    return Err(
                        "Credential Settings observer was attached more than once".to_owned()
                    );
                }
            }
        }

        let observer: Arc<dyn CredentialSettingsLifecycleObserver> =
            Arc::new(NativeCredentialSettingsLifecycleAdapter {
                inner: self.inner.clone(),
            });
        let registration = match source.register_credential_settings_observer(observer) {
            Ok(registration) => registration,
            Err(error) => {
                let mut state = self.inner.composition()?;
                state.settings_lifecycle = LifecycleAttachment::Unattached;
                return Err(format!(
                    "Credential Settings observer attachment failed: {error}"
                ));
            }
        };
        let mut retained = self
            .settings_lifecycle_registration
            .lock()
            .map_err(|_| "Credential Settings-registration lock poisoned".to_owned())?;
        if retained.is_some() {
            return Err("Credential Settings registration was retained unexpectedly".to_owned());
        }
        *retained = Some(registration);
        drop(retained);

        let mut state = self.inner.composition()?;
        if state.settings_lifecycle != LifecycleAttachment::Attaching {
            return Err(
                "Credential Settings observer attachment lost its publication phase".to_owned(),
            );
        }
        state.settings_lifecycle = LifecycleAttachment::Attached;
        Ok(())
    }

    /// Mandatory Package lifecycle handoff before Binder publication.
    ///
    /// API-34 registers the inherited PackageMonitor during owner construction; it is independent
    /// of the later Settings observer and User lifecycle dispatch. The source's ordered replay is
    /// the only required construction-to-registration handoff.
    pub fn attach_package_lifecycle(
        &self,
        source: Arc<dyn CredentialPackageLifecycleSource>,
    ) -> Result<(), String> {
        {
            let mut state = self.inner.composition()?;
            NativeCredentialOwnerInner::ensure_unpublished(&state)?;
            match state.package_lifecycle {
                LifecycleAttachment::Unattached => {
                    state.package_lifecycle = LifecycleAttachment::Attaching;
                }
                LifecycleAttachment::Attaching => {
                    return Err(
                        "Credential Package lifecycle attachment is already in progress".to_owned(),
                    );
                }
                LifecycleAttachment::Attached => {
                    return Err(
                        "Credential Package lifecycle was attached more than once".to_owned()
                    );
                }
            }
        }

        let observer: Arc<dyn CredentialPackageLifecycleObserver> =
            Arc::new(NativeCredentialPackageLifecycleAdapter {
                inner: self.inner.clone(),
            });
        let registration = match source.register_and_replay_credential_package_observer(observer) {
            Ok(registration) => registration,
            Err(error) => {
                let mut state = self.inner.composition()?;
                state.package_lifecycle = LifecycleAttachment::Unattached;
                return Err(format!(
                    "Credential Package lifecycle attachment failed: {error}"
                ));
            }
        };
        let mut retained = self
            .package_lifecycle_registration
            .lock()
            .map_err(|_| "Credential Package lifecycle-registration lock poisoned".to_owned())?;
        if retained.is_some() {
            return Err(
                "Credential Package lifecycle registration was retained unexpectedly".to_owned(),
            );
        }
        *retained = Some(registration);
        drop(retained);

        let mut state = self.inner.composition()?;
        if state.package_lifecycle != LifecycleAttachment::Attaching {
            return Err(
                "Credential Package lifecycle attachment lost its publication phase".to_owned(),
            );
        }
        state.package_lifecycle = LifecycleAttachment::Attached;
        Ok(())
    }

    /// Mandatory User/AMS lifecycle handoff. The source must replay the API-34
    /// unlocking-or-unlocked state cut before this method returns; a generic "user started" event
    /// is not equivalent. This SystemService lifecycle edge is independent of the phase-600
    /// Settings observer and inherited PackageMonitor registration.
    pub fn attach_user_lifecycle(
        &self,
        source: Arc<dyn CredentialUserLifecycleSource>,
    ) -> Result<(), String> {
        {
            let mut state = self.inner.composition()?;
            NativeCredentialOwnerInner::ensure_unpublished(&state)?;
            match state.user_lifecycle {
                LifecycleAttachment::Unattached => {
                    state.user_lifecycle = LifecycleAttachment::Attaching;
                }
                LifecycleAttachment::Attaching => {
                    return Err(
                        "Credential User/AMS lifecycle attachment is already in progress"
                            .to_owned(),
                    );
                }
                LifecycleAttachment::Attached => {
                    return Err(
                        "Credential User/AMS lifecycle was attached more than once".to_owned()
                    );
                }
            }
        }

        let observer: Arc<dyn CredentialUserLifecycleObserver> =
            Arc::new(NativeCredentialUserLifecycleAdapter {
                inner: self.inner.clone(),
            });
        let registration = match source.register_and_replay_credential_user_observer(observer) {
            Ok(registration) => registration,
            Err(error) => {
                let mut state = self.inner.composition()?;
                state.user_lifecycle = LifecycleAttachment::Unattached;
                return Err(format!(
                    "Credential User/AMS lifecycle attachment failed: {error}"
                ));
            }
        };
        let mut retained = self
            .user_lifecycle_registration
            .lock()
            .map_err(|_| "Credential User/AMS lifecycle-registration lock poisoned".to_owned())?;
        if retained.is_some() {
            return Err(
                "Credential User/AMS lifecycle registration was retained unexpectedly".to_owned(),
            );
        }
        *retained = Some(registration);
        drop(retained);

        let mut state = self.inner.composition()?;
        if state.user_lifecycle != LifecycleAttachment::Attaching {
            return Err(
                "Credential User/AMS lifecycle attachment lost its publication phase".to_owned(),
            );
        }
        state.user_lifecycle = LifecycleAttachment::Attached;
        Ok(())
    }

    /// Mandatory D03 late attachment for ServiceConnector-equivalent provider component binds.
    /// Exactly one attachment is accepted, and none is accepted after Binder handoff.
    pub fn attach_provider_endpoint_resolver(
        &self,
        resolver: Arc<dyn ProviderEndpointResolver>,
    ) -> Result<(), String> {
        let mut state = self.inner.composition()?;
        NativeCredentialOwnerInner::ensure_unpublished(&state)?;
        if state.provider_endpoint_resolver.is_some() {
            return Err(NativeCredentialOwnerInner::fail(
                &mut state,
                "Credential provider endpoint resolver was attached more than once",
            ));
        }
        state.provider_endpoint_resolver = Some(resolver);
        Ok(())
    }

    /// D04 selector/AMS PendingIntent operation capability. Exactly one live attachment is
    /// accepted before or after Binder publication. Until then, a request which reaches selector
    /// UI follows the normal terminal callback error path; publication and provider-only work do
    /// not become falsely blocked or ready.
    pub fn attach_ui_consumer(&self, ui: Arc<dyn CredentialUiConsumer>) -> Result<(), String> {
        let state = self.inner.composition()?;
        NativeCredentialOwnerInner::ensure_not_failed(&state)?;
        self.inner.ui.attach(ui)
    }

    /// Constructs and releases the sole Binder facade after every onStart-time mandatory
    /// attachment exists.
    ///
    /// Missing dependencies leave the owner unpublished and retryable; duplicate attachment or a
    /// poisoned composition invalidates it permanently. The returned Binder is handed off exactly
    /// once and must be registered by the host only after all system_server owner compositions
    /// have passed their own publication gates.
    pub fn release_binders_for_publication(
        &self,
    ) -> Result<NativeCredentialUnpublishedBinders, String> {
        let mut state = self.inner.composition()?;
        NativeCredentialOwnerInner::ensure_unpublished(&state)?;
        if state.package_lifecycle != LifecycleAttachment::Attached {
            return Err(
                "Credential Binder publication is blocked until Package lifecycle replay is attached"
                    .to_owned(),
            );
        }
        if state.user_lifecycle != LifecycleAttachment::Attached {
            return Err(
                "Credential Binder publication is blocked until User/AMS lifecycle replay is attached"
                    .to_owned(),
            );
        }
        let resolver = state.provider_endpoint_resolver.clone().ok_or_else(|| {
            "Credential Binder publication is blocked until the AMS provider resolver is attached exactly once"
                .to_owned()
        })?;
        let service = NativeCredentialManagerService::new(
            self.inner.authority.clone(),
            resolver,
            self.inner.scheduler.clone(),
            self.inner.ui.clone(),
        );
        let credential = service.as_binder();
        state.service = Some(service);
        state.binder_released = true;
        Ok(NativeCredentialUnpublishedBinders { credential })
    }

    /// Acknowledges successful `credential` ServiceManager registration. This cannot manufacture
    /// readiness: the host must first release the unique Binder and publish that exact endpoint.
    pub fn publication_complete(&self) -> Result<(), String> {
        let mut state = self.inner.composition()?;
        if let Some(failure) = &state.failure {
            return Err(format!("Credential composition is invalid: {failure}"));
        }
        if !state.binder_released {
            return Err(
                "Credential publication completed before its Binder was released".to_owned(),
            );
        }
        if state.published {
            return Err("Credential publication was completed more than once".to_owned());
        }
        state.published = true;
        Ok(())
    }
}

impl Drop for NativeCredentialSystemServerComposition {
    fn drop(&mut self) {
        // Stop Settings updates first, then User and Package callbacks, before the fields
        // containing the Credential authority/runtime fall out of scope. Each registration's
        // contract guarantees no callback survives its drop.
        if let Ok(registration) = self.settings_lifecycle_registration.get_mut() {
            registration.take();
        }
        if let Ok(registration) = self.user_lifecycle_registration.get_mut() {
            registration.take();
        }
        if let Ok(registration) = self.package_lifecycle_registration.get_mut() {
            registration.take();
        }
    }
}

/// Settings-owned lifecycle bridge for the sole Credential authority.
#[derive(Clone)]
pub struct NativeCredentialSettingsLifecycleAdapter {
    inner: Arc<NativeCredentialOwnerInner>,
}

impl NativeCredentialSettingsLifecycleAdapter {
    /// Runs on Settings' existing android.bg Handler after an observed
    /// `CREDENTIAL_SERVICE` or `USER_SETUP_COMPLETE` mutation. It carries no host-computed
    /// provider list; the Credential owner performs the resolver/cache refresh itself.
    pub fn on_credential_service_or_user_setup_changed(&self, user_id: i32) -> Result<(), String> {
        self.inner.authority.on_credential_settings_changed(user_id)
    }
}

impl CredentialSettingsLifecycleObserver for NativeCredentialSettingsLifecycleAdapter {
    fn credential_service_or_user_setup_changed(&self, user_id: i32) -> Result<(), String> {
        self.on_credential_service_or_user_setup_changed(user_id)
    }
}

/// Package-owned lifecycle bridge for the sole Credential authority.
#[derive(Clone)]
pub struct NativeCredentialPackageLifecycleAdapter {
    inner: Arc<NativeCredentialOwnerInner>,
}

impl NativeCredentialPackageLifecycleAdapter {
    /// `PackageMonitor.onPackageUpdateStarted()` on its original dispatcher. This is a direct
    /// owner callback with no Binder identity clearing and no Package-side component projection.
    pub fn on_package_update_started(
        &self,
        user_id: i32,
        package_name: &str,
    ) -> Result<(), String> {
        self.inner
            .authority
            .on_package_update_started(user_id, package_name)
    }

    /// `PackageMonitor.onPackageUpdateFinished()`. Credential's authority owns the update marker
    /// and any cached provider-info refresh; the host passes no resolved provider state.
    pub fn on_package_update_finished(&self, user_id: i32, package_name: &str) {
        self.inner
            .authority
            .on_package_update_finished(user_id, package_name);
    }

    /// `PackageMonitor.onHandleForceStop()` two-pass callback. The returned value is relayed to
    /// Package unchanged, preserving the `doit=false` query before the real mutation pass.
    pub fn on_package_force_stopped(
        &self,
        user_id: i32,
        package_names: &[String],
        doit: bool,
    ) -> bool {
        self.inner
            .authority
            .on_package_force_stopped(user_id, package_names, doit)
    }

    /// Invoked after Package has removed its authoritative package record. Credential itself
    /// derives matching entries from its configured-user cache, preserving Java's
    /// cache-dependent settings and registry behavior without accepting a host component vector.
    pub fn on_package_removed(&self, user_id: i32, package_name: &str) -> Result<(), String> {
        if let Some(service) = self.inner.service()? {
            return service.on_package_removed(user_id, package_name);
        }
        // Before publication there can be no request/provider runtime. Settings and registry
        // effects still go through the same restored authority so boot-time package reconciliation
        // cannot be lost. A stopped/non-restored user is a no-op, matching
        // `peekServiceListForUserLocked(userId) == null` in API 34.
        let _ = self
            .inner
            .authority
            .on_package_removed(user_id, package_name)?;
        Ok(())
    }
}

impl CredentialPackageLifecycleObserver for NativeCredentialPackageLifecycleAdapter {
    fn package_update_started(&self, user_id: i32, package_name: &str) -> Result<(), String> {
        self.on_package_update_started(user_id, package_name)
    }

    fn package_update_finished(&self, user_id: i32, package_name: &str) {
        self.on_package_update_finished(user_id, package_name)
    }

    fn package_force_stopped(&self, user_id: i32, package_names: &[String], doit: bool) -> bool {
        self.on_package_force_stopped(user_id, package_names, doit)
    }

    fn package_removed(&self, user_id: i32, package_name: &str) -> Result<(), String> {
        self.on_package_removed(user_id, package_name)
    }
}

/// User-owned lifecycle bridge for the sole Credential authority.
#[derive(Clone)]
pub struct NativeCredentialUserLifecycleAdapter {
    inner: Arc<NativeCredentialOwnerInner>,
}

impl NativeCredentialUserLifecycleAdapter {
    /// `AbstractMasterSystemService.onUserUnlocking`, after User/Package/Settings restoration and
    /// before the user becomes fully unlocked. Failure leaves this user fail-closed for Binder
    /// requests; it must not be replaced with an earlier generic started signal.
    pub fn on_user_unlocking(&self, user_id: i32) -> Result<(), String> {
        if let Some(service) = self.inner.service()? {
            service.on_user_unlocking(user_id)
        } else {
            self.inner.authority.on_user_unlocking(user_id)
        }
    }

    /// `AbstractMasterSystemService.onUserStopped`, after app-process teardown. Releases request,
    /// provider, selector, and registry state through the normal owner path.
    pub fn on_user_stopped(&self, user_id: i32) -> Result<(), String> {
        if let Some(service) = self.inner.service()? {
            service.on_user_stopped(user_id);
        } else {
            // No Binder facade exists before publication, so no transport resources can remain;
            // still clear User-owned registry/readiness state atomically with any provisional
            // authority sessions.
            let _ = self.inner.authority.on_user_stopped(user_id);
        }
        Ok(())
    }
}

impl CredentialUserLifecycleObserver for NativeCredentialUserLifecycleAdapter {
    fn user_unlocking(&self, user_id: i32) -> Result<(), String> {
        self.on_user_unlocking(user_id)
    }

    fn user_stopped(&self, user_id: i32) -> Result<(), String> {
        self.on_user_stopped(user_id)
    }
}
