// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PackageManagerService-owned API-34 `systemReady` Settings observation.

use super::{PackagePermissionPolicyProjection, PackageSnapshotAuthority};
use native_framework::native_storage_listener_client::{
    NativeStorageManagerListenerClient, StorageListenerRegistration,
};
use crate::native_user_client::UserSnapshotAuthority;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, Weak};

/// Constructor-time PMS getInstantAppResolver, using the existing resolver and caller identity.
pub(super) fn resolve_instant_app_resolver(
    snapshot: &super::PackageSnapshot,
    configured: &[Option<String>],
) -> Result<Option<(String, String)>, String> {
    use crate::native_package_state::component_resolver::{
        ComponentQuery, ComponentResolver, IntentQuery, MATCH_DIRECT_BOOT_AWARE,
        MATCH_DIRECT_BOOT_UNAWARE, MATCH_SYSTEM_ONLY,
    };
    use crate::native_package_state::manifest::ComponentKind;
    let debuggable = rustutils::system_properties::read_bool("ro.debuggable", false)
        .map_err(|e| e.to_string())?;
    if configured.is_empty() && !debuggable {
        return Ok(None);
    }
    let caller = binder::ThreadState::get_calling_uid() as i32;
    let manifests = snapshot
        .manifests
        .as_ref()
        .ok_or_else(|| "InstantAppResolver requires the Package manifest authority".to_owned())?;
    let apps_filter = snapshot
        .apps_filter
        .as_ref()
        .ok_or_else(|| "InstantAppResolver requires AppsFilter".to_owned())?;
    let results = ComponentResolver::new(
        &snapshot.settings,
        manifests,
        &snapshot.user_states,
        apps_filter,
    )
    .query(&ComponentQuery {
        intent: IntentQuery {
            action: Some("android.intent.action.RESOLVE_INSTANT_APP_PACKAGE".to_owned()),
            ..Default::default()
        },
        kind: ComponentKind::Service,
        flags: MATCH_DIRECT_BOOT_AWARE
            | MATCH_DIRECT_BOOT_UNAWARE
            | if debuggable { 0 } else { MATCH_SYSTEM_ONLY },
        user_id: 0,
        calling_uid: caller,
    });
    for service in results {
        if snapshot
            .visibility_state
            .is_hidden_until_installed(&service.package_name)
            && !snapshot
                .user_states
                .registry(0)
                .map_or(false, |users| users.state(&service.package_name).installed)
        {
            continue;
        }
        if debuggable
            || configured
                .iter()
                .any(|name| name.as_deref() == Some(&service.package_name))
        {
            return Ok(Some((service.package_name, service.class_name)));
        }
    }
    Ok(None)
}

impl super::UnpublishedNativePackageOwner {
    /// Original ModuleInfoProvider.systemReady after PMS receiver registration.
    pub fn module_info_system_ready(
        &self,
        context: &dyn super::ModuleInfoContextSource,
    ) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.module_info.system_ready(context)
    }
    /// Uses the retained constructor result, never treating missing construction as null.
    pub fn check_system_ready_instant_app_receiver(&self) -> Result<(), String> {
        match &self.instant_app_resolver_component {
            None => Ok(()),
            Some(component) => Err(format!(
                "InstantAppResolverConnection BOOT_COMPLETED registration/binding for {component:?} is unfinished")),
        }
    }
}

/// Content/Settings boundary used by PMS's two `ContentObserver` registrations.
pub trait PackageSystemReadySettingsSource: Send + Sync + 'static {
    /// Reads `Global.ENABLE_EPHEMERAL_FEATURE` with the API-34 default of enabled.
    fn ephemeral_feature_enabled(&self) -> Result<bool, String>;
    /// Reads `Secure.INSTANT_APPS_ENABLED` for one real Package user with the API-34 default.
    fn instant_apps_enabled(&self, user_id: u32) -> Result<bool, String>;
    /// Reads `Global.COMPATIBILITY_MODE` with the API-34 default of enabled.
    fn compatibility_mode_enabled(&self) -> Result<bool, String>;
    /// Registers the same callback identity for both USER_ALL Settings URIs.
    fn register_observers(
        &self,
        observer: Arc<dyn PackageSystemReadySettingsObserver>,
    ) -> Result<Box<dyn PackageSystemReadySettingsRegistration>, String>;
}

/// Package-owned callback reached on the existing PackageManager Handler.
pub trait PackageSystemReadySettingsObserver: Send + Sync + 'static {
    /// Re-reads both Settings keys for every current Package user on PackageManager's Handler.
    fn on_settings_changed(&self) -> Result<(), String>;
}

/// Opaque lifetime of the two real ContentService registrations.
pub trait PackageSystemReadySettingsRegistration: Send + Sync + 'static {}

impl<T> PackageSystemReadySettingsRegistration for T where T: Send + Sync + 'static {}

/// Package facts passed to PlatformCompat's non-logging application evaluation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageSystemReadyCompatApplication {
    /// Active package name from the current Package snapshot.
    pub package_name: String,
    /// User-zero UID/appId spelling used by PMS's state-free ApplicationInfo.
    pub uid: i32,
    /// Manifest target SDK used by the enabled-after-target-SDK rule.
    pub target_sdk_version: i32,
    /// Current package version used by bounded compatibility overrides.
    pub version_code: i64,
    /// Whether release-build override policy treats this package as debuggable.
    pub debuggable: bool,
}

/// Dynamic external facts consumed by `AppsFilterImpl.FeatureConfigImpl.onSystemReady`.
pub trait PackageSystemReadyAppsFilterSource: Send + Sync + 'static {
    /// Reads DeviceConfig, publishes that initial value to `observer`, then registers the
    /// DeviceConfig and PlatformCompat listeners in API-34 order.
    fn initialize(
        &self,
        observer: Arc<dyn PackageSystemReadyAppsFilterObserver>,
    ) -> Result<Box<dyn PackageSystemReadyAppsFilterRegistration>, String>;

    /// Evaluates change 135549675 without CompatChangeReporter side effects.
    fn package_filtering_enabled(
        &self,
        application: &PackageSystemReadyCompatApplication,
    ) -> Result<bool, String>;
}

/// Package-owned callback surface used by DeviceConfig and PlatformCompat.
pub trait PackageSystemReadyAppsFilterObserver: Send + Sync + 'static {
    /// Applies a new global package-query filtering decision.
    fn on_global_filtering_changed(&self, enabled: bool) -> Result<(), String>;
    /// Re-evaluates one changed package through PlatformCompat.
    fn on_compat_changed(&self, package_name: &str) -> Result<(), String>;
}

/// Opaque lifetime of AppsFilter's DeviceConfig callback registration.
pub trait PackageSystemReadyAppsFilterRegistration: Send + Sync + 'static {}

impl<T> PackageSystemReadyAppsFilterRegistration for T where T: Send + Sync + 'static {}

/// Original Telephony `CarrierAppUtils` boot overload invoked by PMS after AppsFilter.
pub trait PackageSystemReadyCarrierAppsSource: Send + Sync + 'static {
    /// Disables system-user carrier applications until privileged, or follows its empty-candidate
    /// early return without reaching Settings/Telephony/Permission.
    fn disable_until_privileged_for_system_user(&self) -> Result<(), String>;
}

/// The existing LegacyPermissionManagerInternal operations reached from PMS `systemReady`.
///
/// The SystemServer adapter must forward both calls to the same Permission composition whose
/// `PermissionManagerServiceImpl.onSystemReady` completed immediately before this Package-owned
/// sequence. Package owns only the call order and never retains Permission state.
pub trait PackageSystemReadyDefaultPermissionAuthority: Send + Sync + 'static {
    /// Runs the original synchronous default-permission policy for one selected living user.
    fn grant_default_permissions(&self, user_id: u32) -> Result<(), String>;

    /// Posts DefaultPermissionGrantPolicy's lazy exception-file read on its existing Handler.
    fn schedule_read_default_permission_exceptions(&self);
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum SettingsPhase {
    NotStarted,
    Observing,
    Ready,
    Failed(String),
}

struct SettingsState {
    phase: SettingsPhase,
    web_instant_apps_disabled: BTreeMap<u32, bool>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum AppsFilterPhase {
    NotStarted,
    Observing,
    Ready,
    Failed(String),
}

struct AppsFilterRuntime {
    phase: AppsFilterPhase,
    source: Option<Arc<dyn PackageSystemReadyAppsFilterSource>>,
    registration: Option<Box<dyn PackageSystemReadyAppsFilterRegistration>>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum PreSettingsPhase {
    NotStarted,
    InProgress,
    Complete,
    Failed(String),
}

/// The one PMS-local state carried by `mWebInstantAppsDisabled` and the compatibility switch.
/// It owns no SettingsProvider, user registry, observer thread, or executor.
pub struct NativePackageSystemReadySettingsOwner {
    packages: PackageSnapshotAuthority,
    enabled_settings: Arc<super::enabled_settings::EnabledSettings>,
    runtime_permissions: Arc<PackagePermissionPolicyProjection>,
    source: Arc<dyn PackageSystemReadySettingsSource>,
    state: Mutex<SettingsState>,
    registrations: Mutex<Option<Box<dyn PackageSystemReadySettingsRegistration>>>,
    apps_filter: Mutex<AppsFilterRuntime>,
    pre_settings_phase: Mutex<PreSettingsPhase>,
    settings_cleanup_phase: Mutex<PreSettingsPhase>,
    storage_listener: Mutex<Option<StorageListenerRegistration>>,
    existing_packages: Mutex<Option<std::collections::BTreeSet<String>>>,
    per_uid_read_timeouts: Mutex<Option<ReadTimeouts>>,
}

// The original cache starts null. Its computing getter is not yet exposed; an uninhabited
// payload prevents an invented empty array from being treated as a computed result.
enum ReadTimeouts {}

impl NativePackageSystemReadySettingsOwner {
    /// Clears PMS's pre-scan package set at the original systemReady tail.
    pub fn clear_existing_packages(&self) -> Result<(), String> {
        // PMS clears this unconditionally, including on upgrades. Pre-scan capture and its
        // installAllowlistedSystemPackages consumer are earlier, separate unfinished work;
        // clearing a nullable field must not introduce a new upgrade failure here.
        *self
            .existing_packages
            .lock()
            .map_err(|_| "PMS existing packages lock poisoned")? = None;
        Ok(())
    }

    /// Original DeviceConfig listener invalidates the nullable PMS read-timeout cache.
    pub fn invalidate_per_uid_read_timeouts(&self) -> Result<(), String> {
        *self
            .per_uid_read_timeouts
            .lock()
            .map_err(|_| "PMS read-timeouts lock poisoned")? = None;
        Ok(())
    }
    /// PMS's registered overlay receiver posts the package change on its original Handler.
    pub fn on_overlay_changed(&self, package_name: Option<&str>)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.enabled_settings.on_overlay_changed(package_name)
    }

    pub(super) fn new(
        packages: PackageSnapshotAuthority,
        enabled_settings: Arc<super::enabled_settings::EnabledSettings>,
        runtime_permissions: Arc<PackagePermissionPolicyProjection>,
        source: Arc<dyn PackageSystemReadySettingsSource>,
    ) -> Arc<Self> {
        Arc::new(Self {
            packages,
            enabled_settings,
            runtime_permissions,
            source,
            state: Mutex::new(SettingsState {
                phase: SettingsPhase::NotStarted,
                web_instant_apps_disabled: BTreeMap::new(),
            }),
            registrations: Mutex::new(None),
            apps_filter: Mutex::new(AppsFilterRuntime {
                phase: AppsFilterPhase::NotStarted,
                source: None,
                registration: None,
            }),
            pre_settings_phase: Mutex::new(PreSettingsPhase::NotStarted),
            settings_cleanup_phase: Mutex::new(PreSettingsPhase::NotStarted),
            storage_listener: Mutex::new(None),
            existing_packages: Mutex::new(None),
            per_uid_read_timeouts: Mutex::new(None),
        })
    }

    /// Registers PMS's StorageEventHelper on the real StorageManager after User.systemReady.
    /// Retains its Binder identity for the lifetime of this Package owner, without a PMS registry.
    pub fn register_storage_listener(
        &self,
        storage: &NativeStorageManagerListenerClient,
    ) -> Result<(), String> {
        if *self
            .settings_cleanup_phase
            .lock()
            .map_err(|_| "Package Settings cleanup lock poisoned".to_owned())?
            != PreSettingsPhase::Complete
        {
            return Err(
                "Package Storage listener requires Settings preferred-activity cleanup".to_owned(),
            );
        }
        let mut registration = self
            .storage_listener
            .lock()
            .map_err(|_| "Package Storage listener lock poisoned".to_owned())?;
        if registration.is_some() {
            return Err("Package Storage listener registered more than once".to_owned());
        }
        *registration = Some(storage.register_listener(Arc::new(
            super::storage_event_helper::PackageStorageEventHelper,
        ))?);
        Ok(())
    }

    /// Runs PMS's default-permission selection immediately after Permission `onSystemReady`.
    ///
    /// API 34 snapshots `getUsers(true, true, false)`, evaluates every user's Package Settings
    /// upgrade bit, and only then starts the first grant. This preserves that separation: a grant
    /// cannot change a later user's selection. A nonempty list is processed synchronously in User
    /// registry order and stops on the first exception; only the empty list posts the lazy
    /// exception-file preload. The actual grants and all delayed Package Settings writes remain
    /// in the supplied Permission authority and Package's already-attached persistence owner.
    pub fn finish_default_permission_grants(
        &self,
        users: &UserSnapshotAuthority,
        permissions: &dyn PackageSystemReadyDefaultPermissionAuthority,
    ) -> Result<(), String> {
        if *self
            .settings_cleanup_phase
            .lock()
            .map_err(|_| "Package Settings cleanup phase lock poisoned".to_owned())?
            != PreSettingsPhase::Complete
        {
            return Err(
                "Package default-permission grants require Settings preferred-activity cleanup"
                    .to_owned(),
            );
        }

        let living_users = users.queried_user_ids(
            /* exclude_dying= */ true, /* exclude_pre_created= */ false,
        )?;
        let mut grant_users = Vec::new();
        for user_id in living_users {
            if self
                .runtime_permissions
                .is_runtime_permissions_upgrade_needed(user_id)?
            {
                grant_users.push(user_id);
            }
        }

        if grant_users.is_empty() {
            permissions.schedule_read_default_permission_exceptions();
        } else {
            for user_id in grant_users {
                permissions.grant_default_permissions(user_id)?;
            }
        }
        Ok(())
    }

    /// Registers both USER_ALL observers, then invokes the same owner callback synchronously.
    pub(crate) fn start(self: &Arc<Self>) -> Result<(), String> {
        {
            let mut state = self.lock_state()?;
            if state.phase != SettingsPhase::NotStarted {
                return Err(
                    "Package systemReady Settings observation started more than once".to_owned(),
                );
            }
            state.phase = SettingsPhase::Observing;
        }
        let observer: Arc<dyn PackageSystemReadySettingsObserver> =
            Arc::new(PackageSystemReadySettingsObserverHandle {
                owner: Arc::downgrade(self),
            });
        let registration = match self.source.register_observers(observer) {
            Ok(registration) => registration,
            Err(error) => return Err(self.fail(error)),
        };
        {
            let mut slot = self.registrations.lock().map_err(|_| {
                "Package systemReady Settings registration lock poisoned".to_owned()
            })?;
            if slot.is_some() {
                return Err(self.fail(
                    "Package systemReady Settings registrations installed more than once"
                        .to_owned(),
                ));
            }
            *slot = Some(registration);
        }
        if let Err(error) = self.refresh_instant_app_settings() {
            return Err(self.fail(error));
        }
        self.lock_state()?.phase = SettingsPhase::Ready;
        Ok(())
    }

    /// Executes `AppsFilterImpl.onSystemReady`'s reached semantic branch after Settings
    /// observation: finish the deferred actor map for this product, initialize DeviceConfig,
    /// then register DeviceConfig and PlatformCompat listeners.
    pub fn start_apps_filter(
        self: &Arc<Self>,
        source: Arc<dyn PackageSystemReadyAppsFilterSource>,
    ) -> Result<(), String> {
        if self.lock_state()?.phase != SettingsPhase::Ready {
            return Err("Package AppsFilter systemReady requires Settings observation".to_owned());
        }
        let system_config = crate::native_system_config::android_system_config()
            .map_err(|error| format!("reading SystemConfig for AppsFilter actors: {error}"))?;
        if !system_config.named_actors().is_empty() {
            return Err(
                "Package AppsFilter current product path reached named overlay actors without a completed OverlayReferenceMapper projection"
                    .to_owned(),
            );
        }
        {
            let mut runtime = self.lock_apps_filter()?;
            if runtime.phase != AppsFilterPhase::NotStarted {
                return Err("Package AppsFilter systemReady started more than once".to_owned());
            }
            runtime.phase = AppsFilterPhase::Observing;
            runtime.source = Some(source.clone());
        }
        let observer: Arc<dyn PackageSystemReadyAppsFilterObserver> =
            Arc::new(PackageSystemReadyAppsFilterObserverHandle {
                owner: Arc::downgrade(self),
            });
        let registration = match source.initialize(observer) {
            Ok(registration) => registration,
            Err(error) => return Err(self.fail_apps_filter(error)),
        };
        let mut runtime = self.lock_apps_filter()?;
        if runtime.registration.is_some() {
            let error = "Package AppsFilter registrations installed more than once".to_owned();
            runtime.phase = AppsFilterPhase::Failed(error.clone());
            return Err(error);
        }
        runtime.registration = Some(registration);
        runtime.phase = AppsFilterPhase::Ready;
        Ok(())
    }

    /// Runs the next three API-34 PMS steps in source order: CarrierAppUtils, SKU filtering, and
    /// the compatibility-mode Settings read. The reference product exits both mutation helpers
    /// through their authoritative empty-input branches.
    pub fn finish_pre_settings_steps(
        &self,
        carrier_apps: &dyn PackageSystemReadyCarrierAppsSource,
    ) -> Result<(), String> {
        if self.lock_apps_filter()?.phase != AppsFilterPhase::Ready {
            return Err("Package carrier-app step requires ready AppsFilter".to_owned());
        }
        {
            let mut phase = self.lock_pre_settings_phase()?;
            if *phase != PreSettingsPhase::NotStarted {
                return Err(
                    "Package pre-Settings systemReady steps started more than once".to_owned(),
                );
            }
            *phase = PreSettingsPhase::InProgress;
        }
        let result = (|| {
            carrier_apps.disable_until_privileged_for_system_user()?;

            let framework_config = self
                .packages
                .snapshot
                .read()
                .map_err(|_| "Package snapshot read lock poisoned for SKU filtering".to_owned())?
                .framework_package_config
                .clone()
                .ok_or_else(|| {
                    "Package framework Resources are unavailable for SKU filtering".to_owned()
                })?;
            let disabled_apks = framework_config
                .sku_disabled_apks()
                .map_err(|error| format!("reading SKU-disabled APK resources: {error}"))?;
            if !disabled_apks.is_empty() {
                let sku = rustutils::system_properties::read("ro.boot.hardware.sku")
                    .map_err(|error| format!("reading hardware SKU: {error}"))?
                    .unwrap_or_default();
                let matching_skus = framework_config
                    .matching_skus()
                    .map_err(|error| format!("reading matching SKU resources: {error}"))?;
                if sku.is_empty() || !matching_skus.iter().any(|candidate| candidate == &sku) {
                    return Err(format!(
                        "Package current path reached {} SKU-disabled package(s) for unmatched SKU {sku:?}; setSystemAppState effects are not yet in the D01-D03 closure",
                        disabled_apks.len()
                    ));
                }
            }

            self.read_compatibility_mode()
        })();
        let mut phase = self.lock_pre_settings_phase()?;
        *phase = match &result {
            Ok(_) => PreSettingsPhase::Complete,
            Err(error) => PreSettingsPhase::Failed(error.clone()),
        };
        result
    }

    /// Runs Settings.systemReady's dangling preferred-component cleanup under the original PMS
    /// monitor and posts changed users to Settings' immediate PackageManagerBg write path.
    pub fn clean_dangling_preferred_activities(&self) -> Result<(), String> {
        if *self.lock_pre_settings_phase()? != PreSettingsPhase::Complete {
            return Err("Package Settings cleanup requires the compatibility-mode step".to_owned());
        }
        let mut phase = self
            .settings_cleanup_phase
            .lock()
            .map_err(|_| "Package Settings cleanup phase lock poisoned".to_owned())?;
        if *phase != PreSettingsPhase::NotStarted {
            return Err("Package Settings cleanup started more than once".to_owned());
        }
        *phase = PreSettingsPhase::InProgress;
        let result: Result<(), String> = self.packages.mutation_lock.with_lock(|| {
            let persistence = self
                .packages
                .restrictions_persistence
                .lock()
                .map_err(|_| "Package restrictions persistence lock poisoned".to_owned())?
                .clone()
                .ok_or_else(|| {
                    "Package Settings cleanup requires restrictions persistence".to_owned()
                })?;
            let mut snapshot = self.packages.snapshot.write().map_err(|_| {
                "Package snapshot write lock poisoned for Settings cleanup".to_owned()
            })?;
            let generation = snapshot
                .generation
                .checked_add(1)
                .ok_or_else(|| "Package snapshot generation overflow".to_owned())?;
            let resolver = crate::native_package_state::component_resolver::ComponentResolver::new(
                &snapshot.settings,
                snapshot.manifests.as_ref().ok_or_else(|| {
                    "Package Settings cleanup requires active manifests".to_owned()
                })?,
                &snapshot.user_states,
                snapshot
                    .apps_filter
                    .as_ref()
                    .ok_or_else(|| "Package Settings cleanup requires AppsFilter".to_owned())?,
            );
            let mut changed = Vec::new();
            for user_id in snapshot.user_states.user_ids() {
                let registry = snapshot
                    .user_states
                    .registry(user_id)
                    .expect("enumerated Package user");
                let dangling = registry
                    .preferred_activity_components()
                    .into_iter()
                    .filter(|component| !resolver.is_activity_defined(component))
                    .collect::<Vec<_>>();
                if !dangling.is_empty() {
                    changed.push((user_id, dangling));
                }
            }
            for (user_id, dangling) in &changed {
                let registry = snapshot
                    .user_states
                    .registry_mut(*user_id)
                    .expect("locked Package user");
                for component in dangling {
                    log::warn!("Removing dangling preferred activity: {component}");
                    registry.remove_preferred_activity(component);
                }
            }
            // Settings.systemReady calls onChanged even when no filter was removed.
            snapshot.generation = generation;
            snapshot.on_computer_state_changed();
            drop(snapshot);
            for (user_id, _) in changed {
                persistence.schedule_user_write(user_id)?;
            }
            Ok(())
        });
        *phase = match &result {
            Ok(()) => PreSettingsPhase::Complete,
            Err(error) => PreSettingsPhase::Failed(error.clone()),
        };
        result
    }

    /// Publishes `Global.COMPATIBILITY_MODE` for PackageInfoUtils at its PMS source position.
    fn read_compatibility_mode(&self) -> Result<(), String> {
        {
            let state = self.lock_state()?;
            if state.phase != SettingsPhase::Ready {
                return Err(
                    "Package compatibility mode read requires active Settings observers".to_owned(),
                );
            }
        }
        if self.lock_apps_filter()?.phase != AppsFilterPhase::Ready {
            return Err(
                "Package compatibility mode read requires AppsFilter systemReady".to_owned(),
            );
        }
        let enabled = self.source.compatibility_mode_enabled()?;
        self.packages.mutation_lock.with_lock(|| {
            let mut snapshot = self.packages.snapshot.write().map_err(|_| {
                "Package snapshot write lock poisoned for compatibility mode".to_owned()
            })?;
            if snapshot.compatibility_mode_enabled != enabled {
                let generation = snapshot
                    .generation
                    .checked_add(1)
                    .ok_or_else(|| "Package snapshot generation overflow".to_owned())?;
                snapshot.compatibility_mode_enabled = enabled;
                snapshot.generation = generation;
            }
            Ok(())
        })
    }

    /// Returns PMS's current per-user instant-app disable decision after observer initialization.
    pub fn web_instant_apps_disabled(&self, user_id: u32) -> Result<Option<bool>, String> {
        let state = self.lock_state()?;
        if state.phase != SettingsPhase::Ready {
            return Err(
                "Package web-instant-app state is unavailable before systemReady".to_owned(),
            );
        }
        Ok(state.web_instant_apps_disabled.get(&user_id).copied())
    }

    fn refresh_instant_app_settings(&self) -> Result<(), String> {
        let ephemeral_disabled = !self.source.ephemeral_feature_enabled()?;
        let user_ids = self
            .packages
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?
            .user_states
            .user_ids()
            .collect::<Vec<_>>();
        let mut disabled = BTreeMap::new();
        for user_id in user_ids {
            let instant_disabled =
                ephemeral_disabled || !self.source.instant_apps_enabled(user_id)?;
            disabled.insert(user_id, instant_disabled);
        }
        self.lock_state()?.web_instant_apps_disabled = disabled;
        Ok(())
    }

    fn fail(&self, error: String) -> String {
        if let Ok(mut state) = self.lock_state() {
            state.phase = SettingsPhase::Failed(error.clone());
        }
        error
    }

    fn update_global_filtering(&self, enabled: bool) -> Result<(), String> {
        self.packages.mutation_lock.with_lock(|| {
            let mut snapshot =
                self.packages.snapshot.write().map_err(|_| {
                    "Package snapshot write lock poisoned for AppsFilter".to_owned()
                })?;
            let apps_filter = snapshot.apps_filter.as_mut().ok_or_else(|| {
                "Package AppsFilter authority is incomplete at systemReady".to_owned()
            })?;
            if Arc::make_mut(apps_filter).set_globally_enabled(enabled) {
                snapshot.generation = snapshot
                    .generation
                    .checked_add(1)
                    .filter(|generation| *generation != 0)
                    .ok_or_else(|| "Package snapshot generation overflow".to_owned())?;
            }
            Ok(())
        })
    }

    fn update_compat_package(&self, package_name: &str) -> Result<(), String> {
        let source = self
            .lock_apps_filter()?
            .source
            .clone()
            .ok_or_else(|| "Package AppsFilter source is unavailable".to_owned())?;
        loop {
            let (generation, application) = {
                let snapshot = self.packages.snapshot.read().map_err(|_| {
                    "Package snapshot read lock poisoned for AppsFilter compat".to_owned()
                })?;
                let Some(record) = snapshot.packages.package(package_name) else {
                    return Ok(());
                };
                let manifest = snapshot
                    .manifests
                    .as_ref()
                    .and_then(|manifests| manifests.package(package_name))
                    .ok_or_else(|| {
                        format!("Package AppsFilter compat target {package_name:?} has no manifest")
                    })?;
                let uid = i32::try_from(record.uid).map_err(|_| {
                    format!("Package AppsFilter UID for {package_name:?} exceeds signed range")
                })?;
                (
                    snapshot.generation,
                    PackageSystemReadyCompatApplication {
                        package_name: package_name.to_owned(),
                        uid,
                        target_sdk_version: manifest.target_sdk_version,
                        version_code: manifest.version_code,
                        debuggable: manifest.debuggable,
                    },
                )
            };
            let enabled = source.package_filtering_enabled(&application)?;
            let applied = self
                .packages
                .mutation_lock
                .with_lock(|| -> Result<bool, String> {
                    let mut snapshot = self.packages.snapshot.write().map_err(|_| {
                        "Package snapshot write lock poisoned for AppsFilter compat".to_owned()
                    })?;
                    if snapshot.generation != generation {
                        return Ok(false);
                    }
                    let apps_filter = snapshot.apps_filter.as_mut().ok_or_else(|| {
                        "Package AppsFilter authority is incomplete at compat callback".to_owned()
                    })?;
                    if Arc::make_mut(apps_filter).set_package_filtering_enabled(package_name, enabled) {
                        snapshot.generation = snapshot
                            .generation
                            .checked_add(1)
                            .filter(|next| *next != 0)
                            .ok_or_else(|| "Package snapshot generation overflow".to_owned())?;
                    }
                    // AppsFilter.FeatureConfigImpl.updateEnabledState notifies even when the
                    // package was already in the requested enabled state.
                    snapshot.on_computer_state_changed();
                    Ok(true)
                })?;
            if applied {
                return Ok(());
            }
        }
    }

    fn fail_apps_filter(&self, error: String) -> String {
        if let Ok(mut runtime) = self.lock_apps_filter() {
            runtime.phase = AppsFilterPhase::Failed(error.clone());
        }
        error
    }

    fn lock_state(&self) -> Result<MutexGuard<'_, SettingsState>, String> {
        self.state
            .lock()
            .map_err(|_| "Package systemReady Settings state lock poisoned".to_owned())
    }

    fn lock_apps_filter(&self) -> Result<MutexGuard<'_, AppsFilterRuntime>, String> {
        self.apps_filter
            .lock()
            .map_err(|_| "Package AppsFilter systemReady lock poisoned".to_owned())
    }

    fn lock_pre_settings_phase(&self) -> Result<MutexGuard<'_, PreSettingsPhase>, String> {
        self.pre_settings_phase
            .lock()
            .map_err(|_| "Package pre-Settings systemReady lock poisoned".to_owned())
    }
}

struct PackageSystemReadySettingsObserverHandle {
    owner: Weak<NativePackageSystemReadySettingsOwner>,
}

impl PackageSystemReadySettingsObserver for PackageSystemReadySettingsObserverHandle {
    fn on_settings_changed(&self) -> Result<(), String> {
        let owner = self
            .owner
            .upgrade()
            .ok_or_else(|| "Package systemReady Settings owner was released".to_owned())?;
        owner.refresh_instant_app_settings()
    }
}

struct PackageSystemReadyAppsFilterObserverHandle {
    owner: Weak<NativePackageSystemReadySettingsOwner>,
}

impl PackageSystemReadyAppsFilterObserver for PackageSystemReadyAppsFilterObserverHandle {
    fn on_global_filtering_changed(&self, enabled: bool) -> Result<(), String> {
        let owner = self
            .owner
            .upgrade()
            .ok_or_else(|| "Package AppsFilter owner was released".to_owned())?;
        owner.update_global_filtering(enabled)
    }

    fn on_compat_changed(&self, package_name: &str) -> Result<(), String> {
        let owner = self
            .owner
            .upgrade()
            .ok_or_else(|| "Package AppsFilter owner was released".to_owned())?;
        owner.update_compat_package(package_name)
    }
}
