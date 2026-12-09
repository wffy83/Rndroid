// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SettingsProvider's one system_server-process construction and publication handoff.
//!
//! `com.android.providers.settings` is a `sharedUserId=android.uid.system` provider whose
//! manifest process is `system`; Android 14 does not start a separate SettingsProvider process.
//! This owner object is therefore retained by the one Native system_server ActivityThread
//! provider component. It has no registry, fallback dependencies, launcher, or process-global
//! publication cache.
//! The manifest declares no SettingsProvider-specific `Application`, so `systemMain`'s existing
//! framework Application remains the only Application lifecycle owner; this module implements
//! only the provider's actual `onCreate` construction and release sequence.
//!
//! The matching D03 integration is deliberately narrow: it must pre-register the exact
//! generation-bound SettingsProvider `LoadedPackage`/ApplicationInfo/image tuple for user 0; inject this
//! host only for package `com.android.providers.settings`, process `system`, UID 1000, authority
//! `settings`, and the matching component generation; allocate and retain one nonzero endpoint
//! identity before the Provider factory; call the three lifecycle methods below at factory,
//! `onCreate`, and successful `publishContentProviders`; and call the detach method on every
//! publish failure or local-provider death before record removal. No generic image capability,
//! process launcher, direct Role/Package projection, or substitute source is valid.

use super::{
    compose_unpublished_settings_provider_endpoint, NativeSettingsContentDependencies,
    NativeSettingsServiceDependencies, UnpublishedNativeSettingsProviderEndpoint,
    DEVICE_CONFIG_SERVICE_NAME, SETTINGS_SERVICE_NAME,
};
use crate::NativeSettingsContentProvider;
use native_handler_runtime::{callback_failure_from_io, CallbackFailure, Handler, HandlerExecutor, HandlerThread, THREAD_PRIORITY_BACKGROUND};
use native_settings_provider::{
    NativeSettingsProvider, SettingsNotificationScheduler, SettingsStateBootstrapAuthority,
};
use std::sync::{Arc, Mutex, MutexGuard};

const SETTINGS_PROVIDER_HANDLER_THREAD_NAME: &str = "SettingsProvider";

/// SettingsProvider's local IUserRestrictionsListener target. Lists contain the true restriction
/// keys of the two original User snapshots; false/absent values have identical diff semantics.
pub trait SettingsUserRestrictionsListener: Send + Sync + 'static {
    /// Invoked at User's original local callback position, without an extra Handler hop.
    fn on_restrictions_changed(
        &self, user_id: i32, current: &[String], previous: &[String],
    ) -> Result<(), String>;
}

/// The two Settings-owned registered receiver targets. Payload bytes retain their producer's
/// wire format; this interface is not a Bundle decoder or a cross-owner event bus.
pub trait SettingsStartupBroadcastListener: Send + Sync + 'static {
    /// Invoked on the original receiver's fixed scheduler. Unimplemented event operations must
    /// remain errors in their original owner, never fabricated successful deliveries.
    fn on_broadcast(
        &self, action: &str, data_uri: Option<&str>, payload: &[u8], sending_user: i32,
    ) -> Result<(), String>;
}

/// SettingsRegistry startup policy inside the Settings image, over its live User/Package adapters.
pub trait SettingsRegistryStartup: Send + Sync + 'static {
    /// A rejected registration or uncaught registration error cannot leave a live ready process.
    fn fail_registration(&self, detail: &str) -> !;
    /// Context user receiver first, then Core PackageMonitor on shared android.bg.
    fn register_broadcast_receivers(
        &self, user: Arc<dyn SettingsStartupBroadcastListener>,
        package: Arc<dyn SettingsStartupBroadcastListener>,
    ) -> Result<(), String>;
    /// Mirrors syncSsaidTableOnStartLocked before raw service publication.
    fn synchronize_ssaid(
        &self, authority: &NativeSettingsProvider, bootstrap: &dyn SettingsStateBootstrapAuthority,
    ) -> Result<(), CallbackFailure>;
    /// The live UserManager lookup used by SettingsRegistry's lazy state initialization.
    fn user_exists_for_settings_registry(&self, user_id: i32) -> Result<bool, String>;
    /// Called after both broadcast registrations by the original Settings Handler startup task.
    /// A successful registration is permanent for this system process; there is no unregister.
    fn register_user_restrictions_listener(
        &self, listener: Arc<dyn SettingsUserRestrictionsListener>,
    ) -> Result<(), String>;
}

// Registered now, but these event operations are not reached by the matched startup load.
// They remain explicit owner-local failures until their producer payload and policy closures
// are implemented; registration is not evidence that user/package lifecycle events are verified.
struct SettingsStartupReceiver {
    authority: NativeSettingsProvider,
    endpoint_id: u64,
}

impl SettingsStartupBroadcastListener for SettingsStartupReceiver {
    fn on_broadcast(
        &self, action: &str, _data_uri: Option<&str>, _payload: &[u8], _sending_user: i32,
    ) -> Result<(), String> {
        self.authority.require_initialized_provider_endpoint(self.endpoint_id)
            .map_err(|error| error.to_string())?;
        Err(format!("Settings user receiver event {action} requires its original producer/owner semantic closure"))
    }
}

struct SettingsPackageReceiver {
    authority: NativeSettingsProvider,
    endpoint_id: u64,
    bootstrap: Arc<dyn SettingsStateBootstrapAuthority>,
    startup: Arc<dyn SettingsRegistryStartup>,
}

impl SettingsStartupBroadcastListener for SettingsPackageReceiver {
    fn on_broadcast(&self, action: &str, _data_uri: Option<&str>, payload: &[u8], _sending_user: i32)
        -> Result<(), String> {
        self.authority.require_initialized_provider_endpoint(self.endpoint_id)
            .map_err(|error| error.to_string())?;
        let (uid, package) = payload.split_at_checked(size_of::<i32>())
            .ok_or_else(|| "Settings PackageMonitor callback is missing its UID".to_owned())?;
        let uid = i32::from_le_bytes(uid.try_into().expect("checked UID width"));
        match action {
            "android.intent.action.PACKAGE_REMOVED" | "android.intent.action.PACKAGE_DATA_CLEARED" => {
                let package = std::str::from_utf8(package).map_err(|error| error.to_string())?;
                self.authority.remove_system_settings_for_package(package, uid)
            }
            "android.intent.action.UID_REMOVED" if package.is_empty() =>
                self.authority.remove_ssaid_for_uid(uid, self.bootstrap.as_ref(), |user| {
                    self.startup.user_exists_for_settings_registry(user)
                }),
            _ => return Err(format!("Invalid Settings PackageMonitor callback {action}")),
        }.map_err(|error| error.to_string())
    }
}

struct SettingsRestrictionsListener {
    authority: NativeSettingsProvider,
    endpoint_id: u64,
}

impl SettingsUserRestrictionsListener for SettingsRestrictionsListener {
    fn on_restrictions_changed(
        &self, _user_id: i32, current: &[String], previous: &[String],
    ) -> Result<(), String> {
        self.authority.require_initialized_provider_endpoint(self.endpoint_id)
            .map_err(|error| error.to_string())?;
        // AOSP checks these groups in order; other restrictions do not cause Settings updates.
        // No writes are synthesized for unreached changes. In particular, a null calling package
        // must not be replaced with "android" to make the future update branch appear functional.
        for name in ["no_share_location", "no_install_unknown_sources",
            "no_install_unknown_sources_globally", "no_debugging_features",
            "ensure_verify_apps", "no_config_mobile_networks"] {
            if current.iter().any(|key| key == name) != previous.iter().any(|key| key == name) {
                return Err(format!("Settings restriction update {name} requires grouped mLock, nullable caller and force-notify closure"));
            }
        }
        Ok(())
    }
}

/// Exact live dependencies consumed while constructing SettingsProvider in system_server.
///
/// The D03 image/component host supplies these only after it has verified the SettingsProvider
/// Package, ApplicationInfo, process, UID, user, and generation tuple. Every trait is a narrow adapter
/// to its existing owner; this struct deliberately contains neither a default implementation nor
/// a process-local substitute.
pub struct NativeSettingsProviderSystemProcessDependencies {
    /// Nonzero identity allocated for the exact local ContentProvider endpoint that D03 will
    /// install and later publish through AMS.
    pub endpoint_id: u64,
    /// `UserManager.getMaxSupportedUsers()` captured by the real system-server composition.
    pub max_supported_users: u32,
    /// SettingsProvider's owner-local DatabaseHelper/UpgradeController preparation authority.
    /// The image constructs the SettingsState bootstrap from the real build ID and raw
    /// cryptographic projection; Integration never implements bootstrap policy.
    pub bootstrap: Arc<dyn SettingsStateBootstrapAuthority>,
    /// Original SettingsRegistry startup implementation, never Integration policy.
    pub startup: Arc<dyn SettingsRegistryStartup>,
    /// ActivityThread's existing system-server main Handler used for Settings notifications and
    /// Backup callbacks. It must not be a newly created HandlerThread.
    pub notification_scheduler: Arc<dyn SettingsNotificationScheduler>,
    /// Settings-owned policy objects composed over Permission, Package, AMS, AppOps/User,
    /// PlatformCompat, ContentService/Backup, and generated DeviceConfig inputs.
    pub content: NativeSettingsContentDependencies,
    /// AMS current-user and UserManager adapters used exclusively by the raw `settings` shell
    /// Binder.
    pub settings_service: NativeSettingsServiceDependencies,
}

/// The one SettingsProvider host retained by its system-server ContentProvider component.
///
/// The normal sequence is strictly:
///
/// 1. [`Self::construct_for_provider_factory`] creates the invisible local transport needed by
///    D03's pre-`attachInfo` endpoint check;
/// 2. [`Self::publish_raw_services_from_on_create`] runs during that component's `onCreate` and
///    publishes the real raw `settings` then `device_config` Binders;
/// 3. [`Self::acknowledge_after_activity_thread_publication`] runs only after the one successful
///    `publishContentProviders` transaction for the same endpoint; and
/// 4. [`Self::detach_after_activity_thread_provider_death`] marks the endpoint dead and releases
///    this component's HandlerThread reference before ActivityThread removes the local provider.
///    Releasing that reference does not stop or join the original provider thread.
///
/// The host intentionally does not expose process-local Role or Package projections. Other
/// owners must acquire the published `settings` ContentProvider through their typed D05 route.
#[must_use = "the SettingsProvider component must retain this until exact provider death"]
pub struct NativeSettingsProviderSystemProcessHost {
    endpoint_id: u64,
    state: Mutex<NativeSettingsProviderSystemProcessHostState>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum NativeSettingsProviderSystemProcessHostPhase {
    AwaitingProviderOnCreate,
    PublishingRawServices,
    AwaitingActivityThreadPublication,
    AcknowledgingActivityThreadPublication,
    Published,
    Detached,
}

struct NativeSettingsProviderSystemProcessHostState {
    phase: NativeSettingsProviderSystemProcessHostPhase,
    endpoint: Option<UnpublishedNativeSettingsProviderEndpoint>,
    persistence_thread: Option<Arc<HandlerThread>>,
    authority: Option<NativeSettingsProvider>,
    bootstrap: Option<Arc<dyn SettingsStateBootstrapAuthority>>,
    notification_scheduler: Option<Arc<dyn SettingsNotificationScheduler>>,
    packages: Option<Arc<dyn super::SettingsProviderPackageAuthority>>,
    startup: Option<Arc<dyn SettingsRegistryStartup>>,
}

impl NativeSettingsProviderSystemProcessHost {
    /// Constructs the local Settings authority and transport for D03's provider factory.
    ///
    /// Current ActivityThread asks a Native provider for its endpoint identity before its
    /// `attachInfo`/`onCreate` callbacks. Only the authority and its transport are constructed
    /// here. The same authority receives its handlers and disk state during `onCreate`;
    /// endpoint preflight neither starts the SettingsProvider thread nor reads Settings files.
    pub fn construct_for_provider_factory(
        dependencies: NativeSettingsProviderSystemProcessDependencies,
    ) -> Result<Self, String> {
        if dependencies.endpoint_id == 0 {
            return Err(
                "SettingsProvider requires D03's nonzero local ContentProvider endpoint identity"
                    .to_owned(),
            );
        }

        let authority = NativeSettingsProvider::construct_default(
            dependencies.max_supported_users,
        ).map_err(|error| format!("construct SettingsProvider authority: {error}"))?;
        let host_authority = authority.clone();
        let packages = dependencies.content.packages.clone();
        let endpoint = compose_unpublished_settings_provider_endpoint(
            dependencies.endpoint_id,
            authority,
            dependencies.content,
            dependencies.settings_service,
        ).map_err(|error| format!("compose SettingsProvider local endpoint: {error}"))?;

        Ok(Self {
            endpoint_id: dependencies.endpoint_id,
            state: Mutex::new(NativeSettingsProviderSystemProcessHostState {
                phase: NativeSettingsProviderSystemProcessHostPhase::AwaitingProviderOnCreate,
                endpoint: Some(endpoint),
                persistence_thread: None,
                authority: Some(host_authority),
                bootstrap: Some(dependencies.bootstrap),
                notification_scheduler: Some(dependencies.notification_scheduler),
                packages: Some(packages),
                startup: Some(dependencies.startup),
            }),
        })
    }

    /// Returns the exact local transport that D03 must install for this component.
    ///
    /// This is a process-local construction handoff, not a system_server Settings data source.
    /// Role and Package must never retain it; they consume the provider only after normal
    /// ActivityThread/AMS publication through the typed ContentProvider client path.
    pub fn content_provider_for_activity_thread(
        &self,
        endpoint_id: u64,
    ) -> Result<Arc<NativeSettingsContentProvider>, String> {
        let state = lock_state(&self.state);
        let endpoint = require_live_endpoint(&state, endpoint_id, "obtain provider transport")?;
        Ok(endpoint.content_provider())
    }

    /// Publishes raw `settings` then raw `device_config` exactly once from Provider `onCreate`.
    ///
    /// The Binders were composed before `attachInfo` solely because the current D03 transport
    /// preflight needs their shared endpoint identity. This method is their first visible action,
    /// preserving SettingsProvider's API-34 `onCreate` publication order. A failure after the
    /// first ServiceManager registration is terminal for this system_server process: the service
    /// name cannot be unregistered or rebound safely, so a caller must fail startup rather than
    /// construct another provider generation.
    pub fn publish_raw_services_from_on_create(&self, endpoint_id: u64) -> Result<(), CallbackFailure> {
        let (settings_binder, device_config_binder, authority, bootstrap, scheduler, packages, startup) = {
            let mut state = lock_state(&self.state);
            match state.phase {
                NativeSettingsProviderSystemProcessHostPhase::AwaitingProviderOnCreate => {}
                NativeSettingsProviderSystemProcessHostPhase::Detached => {
                    return Err(startup_boundary("SettingsProvider onCreate arrived after provider death".to_owned()))
                }
                _ => {
                    return Err(
                        startup_boundary("SettingsProvider raw Binder publication was attempted more than once"
                            .to_owned()),
                    )
                }
            }
            let endpoint = require_live_endpoint(&state, endpoint_id, "publish raw services").map_err(startup_boundary)?;
            let settings_binder = endpoint.settings_binder();
            let device_config_binder = endpoint.device_config_binder();
            let authority = state.authority.clone()
                .ok_or_else(|| startup_boundary("SettingsProvider onCreate authority was released".to_owned()))?;
            let bootstrap = state.bootstrap.clone()
                .ok_or_else(|| startup_boundary("SettingsProvider onCreate bootstrap was released".to_owned()))?;
            let scheduler = state.notification_scheduler.take()
                .ok_or_else(|| startup_boundary("SettingsProvider onCreate scheduler was released".to_owned()))?;
            let packages = state.packages.take()
                .ok_or_else(|| startup_boundary("SettingsProvider onCreate package cache source was released".to_owned()))?;
            let startup = state.startup.take()
                .ok_or_else(|| startup_boundary("SettingsProvider onCreate startup source was released".to_owned()))?;
            state.phase = NativeSettingsProviderSystemProcessHostPhase::PublishingRawServices;
            (settings_binder, device_config_binder, authority, bootstrap, scheduler, packages, startup)
        };

        let persistence_thread = Arc::new(HandlerThread::construct(
            SETTINGS_PROVIDER_HANDLER_THREAD_NAME,
            THREAD_PRIORITY_BACKGROUND,
        ).map_err(callback_failure_from_io)?);
        // Like mHandlerThread, this field is assigned before start or getLooper can fail.
        // The local Arc borrows the same SDK reference without holding the state lock.
        lock_state(&self.state).persistence_thread = Some(Arc::clone(&persistence_thread));
        persistence_thread.start_constructed().map_err(callback_failure_from_io)?;
        let handler = Handler::new_on_queue(persistence_thread.looper_queue().as_ref())?;
        authority.attach_provider_schedulers(handler.clone(), scheduler)
            .map_err(|error| error.into_callback_failure())?;
        packages.cache_system_packages().map_err(startup_boundary)?;
        authority.initialize_default_with_bootstrap(bootstrap.as_ref())
            .map_err(|error| error.into_callback_failure())?;

        startup.synchronize_ssaid(&authority, bootstrap.as_ref())?;

        authority.complete_provider_initialization(endpoint_id)
            .map_err(|error| error.into_callback_failure())?;

        let registration = Arc::clone(&startup);
        let registration_authority = authority;
        HandlerExecutor::new(&handler).execute(move || {
            let result = registration.register_broadcast_receivers(
                Arc::new(SettingsStartupReceiver {
                    authority: registration_authority.clone(), endpoint_id,
                }),
                Arc::new(SettingsPackageReceiver {
                    authority: registration_authority.clone(), endpoint_id,
                    bootstrap, startup: registration.clone(),
                }),
            ).and_then(|()| registration.register_user_restrictions_listener(
                Arc::new(SettingsRestrictionsListener { authority: registration_authority, endpoint_id }),
            ));
            if let Err(error) = result { registration.fail_registration(&error); }
        }).unwrap_or_else(|error| startup.fail_registration(&format!(
            "SettingsProvider Handler rejected receiver registration: {error}"
        )));

        if let Err(error) = binder::add_service(SETTINGS_SERVICE_NAME, settings_binder) {
            return Err(native_binder_death::failure::status_to_callback_failure(error.into()));
        }
        if let Err(error) = binder::add_service(DEVICE_CONFIG_SERVICE_NAME, device_config_binder) {
            return Err(native_binder_death::failure::status_to_callback_failure(error.into()));
        }

        let publication_finished = {
            let mut state = lock_state(&self.state);
            if matches!(
                state.phase,
                NativeSettingsProviderSystemProcessHostPhase::PublishingRawServices
            ) {
                state.phase =
                    NativeSettingsProviderSystemProcessHostPhase::AwaitingActivityThreadPublication;
                true
            } else {
                false
            }
        };
        if !publication_finished {
            return Err(startup_boundary(
                "SettingsProvider host changed state during raw Binder publication".to_owned(),
            ));
        }
        Ok(())
    }

    /// Acknowledges the one successful ActivityThread/AMS ContentProvider publication.
    ///
    /// `published_endpoint_id` must be the endpoint in the exact `PublishedContentProviderBinder`
    /// that AMS accepted. The temporary Settings-owned projections created by the underlying
    /// authority are immediately dropped; this host never transfers direct in-process Settings
    /// state to Role or Package.
    pub fn acknowledge_after_activity_thread_publication(
        &self,
        published_endpoint_id: u64,
    ) -> Result<(), String> {
        let acknowledgement = {
            let mut state = lock_state(&self.state);
            match state.phase {
                NativeSettingsProviderSystemProcessHostPhase::AwaitingActivityThreadPublication => {}
                NativeSettingsProviderSystemProcessHostPhase::Detached => {
                    return Err(
                        "SettingsProvider publication acknowledgement arrived after provider death"
                            .to_owned(),
                    )
                }
                _ => {
                    return Err(
                        "SettingsProvider publication acknowledgement is not at the exact post-publish boundary"
                            .to_owned(),
                    )
                }
            }
            require_live_endpoint(
                &state,
                published_endpoint_id,
                "acknowledge ActivityThread publication",
            )?;
            state.phase =
                NativeSettingsProviderSystemProcessHostPhase::AcknowledgingActivityThreadPublication;
            state
                .endpoint
                .as_ref()
                .expect("validated SettingsProvider endpoint remains retained")
                .acknowledge_publication()
        };

        match acknowledgement {
            Ok(projections) => {
                // These are Settings-owner implementation projections. Cross-process Role and
                // Package consumers acquire `content://settings` instead of receiving them.
                drop(projections);
                let mut state = lock_state(&self.state);
                if !matches!(
                    state.phase,
                    NativeSettingsProviderSystemProcessHostPhase::AcknowledgingActivityThreadPublication
                ) {
                    return Err(
                        "SettingsProvider host changed state during publication acknowledgement"
                            .to_owned(),
                    );
                }
                state.phase = NativeSettingsProviderSystemProcessHostPhase::Published;
                Ok(())
            }
            Err(error) => {
                let mut state = lock_state(&self.state);
                if matches!(
                    state.phase,
                    NativeSettingsProviderSystemProcessHostPhase::AcknowledgingActivityThreadPublication
                ) {
                    state.phase =
                        NativeSettingsProviderSystemProcessHostPhase::AwaitingActivityThreadPublication;
                }
                Err(format!(
                    "acknowledge SettingsProvider ActivityThread publication: {error}"
                ))
            }
        }
    }

    /// Detaches exactly the provider endpoint whose ActivityThread record died or failed.
    ///
    /// A raw Binder may still be held by ServiceManager until system_server exits; after this
    /// method every such call reaches the detached endpoint and fails closed. Android 14 has no
    /// separate SettingsProvider process to restart, and raw service names cannot be safely
    /// republished in a live system_server, so this host is terminal after release.
    pub fn detach_after_activity_thread_provider_death(
        &self,
        endpoint_id: u64,
    ) -> Result<(), String> {
        if endpoint_id != self.endpoint_id {
            return Err("SettingsProvider detach is for a different endpoint".to_owned());
        }
        let (endpoint, persistence_thread, _authority, _bootstrap, _scheduler, _packages, _startup) = {
            let mut state = lock_state(&self.state);
            match state.phase {
                NativeSettingsProviderSystemProcessHostPhase::AcknowledgingActivityThreadPublication => {
                    return Err(
                        "SettingsProvider provider death raced an in-progress exact-once publication transition"
                            .to_owned(),
                    )
                }
                NativeSettingsProviderSystemProcessHostPhase::Detached => {
                    return Err("SettingsProvider endpoint was already detached".to_owned());
                }
                NativeSettingsProviderSystemProcessHostPhase::AwaitingProviderOnCreate
                // A failed onCreate retains its prefix until this actual detach callback.
                | NativeSettingsProviderSystemProcessHostPhase::PublishingRawServices
                | NativeSettingsProviderSystemProcessHostPhase::AwaitingActivityThreadPublication
                | NativeSettingsProviderSystemProcessHostPhase::Published => {}
            }
            require_live_endpoint(&state, endpoint_id, "detach provider endpoint")?;
            state.phase = NativeSettingsProviderSystemProcessHostPhase::Detached;
            (
                state.endpoint.take(),
                state.persistence_thread.take(),
                state.authority.take(),
                state.bootstrap.take(),
                state.notification_scheduler.take(),
                state.packages.take(),
                state.startup.take(),
            )
        };
        release_settings_provider_parts(endpoint, persistence_thread);
        Ok(())
    }

    /// Runs SettingsProvider's existing user-start hook after User has made that exact user live.
    ///
    /// This performs the owner-local migration/restore preparation before exposing that user's
    /// Secure/System/SSAID documents. It does not resolve a user ID, infer a lifecycle event, or
    /// retain a User snapshot; D02 User must call it only from its authoritative user-start path.
    pub fn start_user_from_user_lifecycle(&self, user_id: i32) -> Result<(), String> {
        let (authority, bootstrap) = self.published_user_lifecycle_dependencies("start user")?;
        authority
            .start_settings_user_with_bootstrap(user_id, bootstrap.as_ref())
            .map_err(|error| format!("start SettingsProvider user {user_id}: {error}"))
    }

    /// Runs SettingsProvider's existing Handler-ordered user-stop hook.
    ///
    /// D02 User retains the stop event and all directory ownership; this host only unloads the
    /// already-owned Settings documents using the one SettingsProvider Handler queue.
    pub fn stop_user_from_user_lifecycle(&self, user_id: i32) -> Result<(), String> {
        let (authority, _) = self.published_user_lifecycle_dependencies("stop user")?;
        authority
            .stop_settings_user(user_id)
            .map_err(|error| format!("stop SettingsProvider user {user_id}: {error}"))
    }

    /// Runs SettingsProvider's existing user-removal hook before UserDataPreparer removes files.
    ///
    /// The hook only drops local documents and pending Settings writes; it never deletes the
    /// user's directory or substitutes User owner's removal semantics.
    pub fn remove_user_from_user_lifecycle(&self, user_id: i32) -> Result<(), String> {
        let (authority, _) = self.published_user_lifecycle_dependencies("remove user")?;
        authority
            .remove_settings_user(user_id)
            .map_err(|error| format!("remove SettingsProvider user {user_id}: {error}"))
    }

    fn published_user_lifecycle_dependencies(
        &self,
        operation: &str,
    ) -> Result<
        (
            NativeSettingsProvider,
            Arc<dyn SettingsStateBootstrapAuthority>,
        ),
        String,
    > {
        let state = lock_state(&self.state);
        if !matches!(
            state.phase,
            NativeSettingsProviderSystemProcessHostPhase::Published
        ) {
            return Err(format!(
                "SettingsProvider cannot {operation}: ActivityThread publication is not complete"
            ));
        }
        let authority = state.authority.clone().ok_or_else(|| {
            format!("SettingsProvider cannot {operation}: authority was released")
        })?;
        let bootstrap = state.bootstrap.clone().ok_or_else(|| {
            format!("SettingsProvider cannot {operation}: bootstrap was released")
        })?;
        Ok((authority, bootstrap))
    }

}

impl Drop for NativeSettingsProviderSystemProcessHost {
    fn drop(&mut self) {
        let state = self
            .state
            .get_mut()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        state.phase = NativeSettingsProviderSystemProcessHostPhase::Detached;
        let endpoint = state.endpoint.take();
        let persistence_thread = state.persistence_thread.take();
        let _authority = state.authority.take();
        let _bootstrap = state.bootstrap.take();
        let _scheduler = state.notification_scheduler.take();
        let _packages = state.packages.take();
        let _startup = state.startup.take();
        release_settings_provider_parts(endpoint, persistence_thread);
    }
}

fn lock_state(
    state: &Mutex<NativeSettingsProviderSystemProcessHostState>,
) -> MutexGuard<'_, NativeSettingsProviderSystemProcessHostState> {
    state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn require_live_endpoint<'a>(
    state: &'a NativeSettingsProviderSystemProcessHostState,
    endpoint_id: u64,
    operation: &str,
) -> Result<&'a UnpublishedNativeSettingsProviderEndpoint, String> {
    let endpoint = state
        .endpoint
        .as_ref()
        .ok_or_else(|| format!("SettingsProvider cannot {operation}: endpoint was released"))?;
    if endpoint_id == 0 || endpoint_id != endpoint.endpoint_id() {
        return Err(format!(
            "SettingsProvider cannot {operation}: endpoint identity does not match the local provider"
        ));
    }
    if !endpoint.is_alive() {
        return Err(format!(
            "SettingsProvider cannot {operation}: local provider endpoint is already dead"
        ));
    }
    Ok(endpoint)
}

fn release_settings_provider_parts(
    endpoint: Option<UnpublishedNativeSettingsProviderEndpoint>,
    persistence_thread: Option<Arc<HandlerThread>>,
) {
    if let Some(endpoint) = endpoint {
        endpoint.detach();
    }
    // HandlerThread's SDK Drop releases this reference, not the original business thread.
    drop(persistence_thread);
}

#[derive(Debug)]
struct StartupBoundary(String);
impl std::fmt::Display for StartupBoundary {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "NativeBoundary: {}", self.0)
    }
}
impl std::error::Error for StartupBoundary {}
/// Preserves a native startup protocol diagnostic without pretending it is an Android Throwable.
pub fn startup_boundary(detail: String) -> CallbackFailure {
    CallbackFailure::new(StartupBoundary(detail))
}
