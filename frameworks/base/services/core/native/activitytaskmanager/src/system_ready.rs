// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API-34 `ActivityTaskManagerService.onSystemReady` and only its synchronous owner edges.

use crate::native_activity_task_manager::ActivityTaskGlobal;
#[cfg(target_os = "android")]
use crate::native_activity_task_manager::launch_params_persister::LaunchParamsPersister;
use crate::native_activity_task_manager::vr_controller::VrController;
#[cfg(target_os = "android")]
use crate::native_activity_task_manager::activity_client_controller::ActivityClientController;
#[cfg(target_os = "android")]
use crate::native_activity_task_manager::recent_tasks::RecentTasksState;
use native_framework::native_handler_runtime::{Handler, HandlerExecutor};
use native_framework::native_intent::ComponentName;
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::sync::atomic::{AtomicI32, Ordering};

const USER_SYSTEM: u32 = 0;
const INVALID_UID: i32 = -1;
const FEATURE_CANT_SAVE_STATE: &str = "android.software.cant_save_state";
const FEATURE_LEANBACK: &str = "android.software.leanback";
const FEATURE_COMPANION_DEVICE_SETUP: &str = "android.software.companion_device_setup";

/// RRO-resolved framework resource read by `RecentTasks.onSystemReadyLocked`.
pub trait ActivityTaskManagerResourcesSource: Send + Sync + 'static {
    /// Returns current `config_recentsComponentName`.
    fn recents_component_name(&self) -> Result<String, String>;
    /// `RecentTasks` constructor's live `config_hasRecents` read.
    fn has_visible_recent_tasks(&self) -> Result<bool, String>;
    /// Reads the selected pair in original min-then-max order from the same Context Resources.
    fn visible_recent_task_limits(&self, mode: RecentTasksResourceMode)
        -> Result<(i32, i32), String>;
    /// `config_activeTaskDurationHours`, read after the limit pair.
    fn active_task_duration_hours(&self) -> Result<i32, String>;
}

/// The branch selected by ActivityManager's process-shared low-RAM state and ro.recents.grid.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RecentTasksResourceMode {
    /// Limits selected when ActivityManager reports a low-RAM device.
    LowRam,
    /// Limits selected when `ro.recents.grid` is enabled.
    Grid,
    /// Default visible-Recents limits.
    Default,
}

/// `LaunchParamsPersister.PackageListObserver` callback.
pub trait ActivityTaskManagerPackageRemovedObserver: Send + Sync + 'static {
    /// Delivers PackageManagerInternal's completed package removal.
    fn on_package_removed(&self, package_name: &str, uid: i32) -> Result<(), String>;
}

/// Drop token for PackageManagerInternal's live PackageList registration.
pub trait ActivityTaskManagerPackageListRegistration: Send + 'static {}

/// PackageManager/PackageManagerInternal reads reached from this ATMS phase.
pub trait ActivityTaskManagerPackageSource: Send + Sync + 'static {
    /// Live `PackageManager.hasSystemFeature(name)` result.
    fn has_system_feature(&self, name: &str) -> Result<bool, String>;

    /// Application UID with MATCH_UNINSTALLED_PACKAGES and MATCH_DISABLED_COMPONENTS.
    fn application_uid_including_uninstalled_disabled(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<Option<u32>, String>;

    /// Atomically registers removal observation and returns PackageList's current package set.
    fn register_package_list(
        &self,
        observer: Arc<dyn ActivityTaskManagerPackageRemovedObserver>,
    ) -> Result<
        (
            Vec<String>,
            Box<dyn ActivityTaskManagerPackageListRegistration>,
        ),
        String,
    >;
}

/// Opaque retained result of `AssistUtils`'s ServiceManager lookup.
pub trait ActivityTaskManagerAssistService: Send + Sync + 'static {}

/// Only this original onSystemReady boundary carries native diagnostics or the
/// actual unchecked owner failure. The latter is never rendered into its transport.
#[derive(Debug)]
pub enum ActivityTaskManagerSystemReadyError {
    /// Existing Native phase diagnostic without a separate callback failure.
    Native(String),
    /// Original callback failure retained unchanged for the caller's failure path.
    Original(native_framework::native_handler_runtime::CallbackFailure),
}
impl From<String> for ActivityTaskManagerSystemReadyError {
    fn from(message: String) -> Self { Self::Native(message) }
}
impl From<native_framework::native_handler_runtime::CallbackFailure>
    for ActivityTaskManagerSystemReadyError {
    fn from(failure: native_framework::native_handler_runtime::CallbackFailure) -> Self {
        Self::Original(failure)
    }
}
impl std::fmt::Display for ActivityTaskManagerSystemReadyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self { Self::Native(message) => write!(f, "lock-task external effect failed: {message}"),
            Self::Original(failure) => std::fmt::Display::fmt(failure, f) }
    }
}
impl std::error::Error for ActivityTaskManagerSystemReadyError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self { Self::Original(failure) => Some(failure), Self::Native(_) => None }
    }
}

/// Context/ServiceManager lookup performed by `new AssistUtils(mContext)`.
pub trait ActivityTaskManagerAssistServiceSource: Send + Sync + 'static {
    /// Returns current `voiceinteraction`, including Android's legitimate null result.
    fn current_service(&self) -> Result<Option<Arc<dyn ActivityTaskManagerAssistService>>,
        native_framework::native_handler_runtime::CallbackFailure>;
}

/// Persistent-VR listener retained by `VrController` when VrManagerInternal exists.
pub trait ActivityTaskManagerVrPersistentModeListener: Send + Sync + 'static {
    /// Delivers a persistent-mode transition.
    fn on_persistent_vr_state_changed(&self, enabled: bool) -> Result<(), String>;
}

/// Original `VrManagerInternal` surface reached at this phase.
pub trait ActivityTaskManagerVrService: Send + Sync + 'static {
    /// Registers the one `VrController` listener.
    fn add_persistent_mode_state_listener(
        &self,
        listener: Arc<dyn ActivityTaskManagerVrPersistentModeListener>,
    ) -> Result<(), String>;
}

/// Dynamic LocalServices lookup for optional VR.
pub trait ActivityTaskManagerVrServiceSource: Send + Sync + 'static {
    /// Returns currently published `VrManagerInternal`, if any.
    fn current_service(&self) -> Result<Option<Arc<dyn ActivityTaskManagerVrService>>, String>;
}

/// Three live DeviceConfig values owned by Activity Security Model feature gating.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ActivitySecurityModelConfig {
    /// `ActivitySecurity__asm_toasts_enabled`, defaulting to zero.
    pub toasts_enabled: i32,
    /// `ActivitySecurity__asm_restrictions_enabled`, defaulting to zero.
    pub restrictions_enabled: i32,
    /// Trimmed non-empty entries from `ActivitySecurity__asm_exempted_packages`.
    pub exempted_packages: BTreeSet<String>,
}

/// Drop token for DeviceConfig's namespace listener.
pub trait ActivityTaskManagerDeviceConfigRegistration: Send + 'static {}

/// ASM callback dispatched on ATMS's supplied main executor.
pub trait ActivityTaskManagerDeviceConfigListener: Send + Sync + 'static {
    /// Applies a fresh read of all three properties after a namespace change.
    fn on_properties_changed(&self, config: ActivitySecurityModelConfig);
}

/// SettingsProvider/DeviceConfig owner projection used by ASM initialization.
pub trait ActivityTaskManagerDeviceConfigSource: Send + Sync + 'static {
    /// Matches initial `updateFromDeviceConfig`, then listener registration on main executor.
    fn initialize(
        &self,
        executor: HandlerExecutor,
        listener: Arc<dyn ActivityTaskManagerDeviceConfigListener>,
    ) -> Result<
        (
            ActivitySecurityModelConfig,
            Box<dyn ActivityTaskManagerDeviceConfigRegistration>,
        ),
        String,
    >;
}

#[cfg_attr(target_os = "android", derive(Default))]
pub(in crate::native_activity_task_manager) struct ActivityTaskManagerSystemReadyState {
    complete: bool,
    // Original ATMS.mHasHeavyWeightFeature: onSystemReady writes this one field;
    // ActivityStarter and Supervisor read it under the same global monitor.
    pub(super) has_heavy_weight_feature: bool,
    has_leanback_feature: bool,
    has_companion_device_setup_feature: bool,
    #[cfg(not(target_os = "android"))]
    recents_component: Option<ComponentName>,
    #[cfg(not(target_os = "android"))]
    recents_uid: Arc<AtomicI32>,
    #[cfg(not(target_os = "android"))]
    launch_params_packages: BTreeSet<String>,
    #[cfg(not(target_os = "android"))]
    package_registration: Option<Box<dyn ActivityTaskManagerPackageListRegistration>>,
    #[cfg(not(target_os = "android"))]
    assist_service: Option<Arc<dyn ActivityTaskManagerAssistService>>,
    asm: ActivitySecurityModelConfig,
    device_config_registration: Option<Box<dyn ActivityTaskManagerDeviceConfigRegistration>>,
}

#[cfg(not(target_os = "android"))]
impl Default for ActivityTaskManagerSystemReadyState {
    fn default() -> Self {
        Self {
            complete: false,
            has_heavy_weight_feature: false,
            has_leanback_feature: false,
            has_companion_device_setup_feature: false,
            #[cfg(not(target_os = "android"))]
            recents_component: None,
            #[cfg(not(target_os = "android"))]
            recents_uid: Arc::new(AtomicI32::new(INVALID_UID)),
            launch_params_packages: BTreeSet::new(),
            package_registration: None,
            #[cfg(not(target_os = "android"))]
            assist_service: None,
            asm: ActivitySecurityModelConfig::default(),
            device_config_registration: None,
        }
    }
}

/// Read-only diagnostic snapshot of this exact boundary.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ActivityTaskManagerSystemReadySnapshot {
    /// Whether `onSystemReady` completed once.
    pub complete: bool,
    /// `FEATURE_CANT_SAVE_STATE` result.
    pub has_heavy_weight_feature: bool,
    /// `FEATURE_LEANBACK` result.
    pub has_leanback_feature: bool,
    /// `FEATURE_COMPANION_DEVICE_SETUP` result.
    pub has_companion_device_setup_feature: bool,
    /// Resolved configured Recents component, if Package returned an application.
    pub recents_component: Option<ComponentName>,
    /// Full system-user Recents UID, or `-1`.
    pub recents_uid: i32,
    /// Whether AssistUtils retained the current voice-interaction service.
    pub assist_service_present: bool,
    /// Whether VrController retained a current VrManagerInternal.
    pub vr_service_present: bool,
    /// Most recently delivered persistent-VR state.
    pub persistent_vr_mode_enabled: bool,
    /// Current ASM values after initial read or callback delivery.
    pub asm: ActivitySecurityModelConfig,
}

#[derive(Default)]
struct LateDependencies {
    package: Option<Arc<dyn ActivityTaskManagerPackageSource>>,
    assist: Option<Arc<dyn ActivityTaskManagerAssistServiceSource>>,
    device_config: Option<Arc<dyn ActivityTaskManagerDeviceConfigSource>>,
    vr: Option<Arc<dyn ActivityTaskManagerVrServiceSource>>,
}

pub(in crate::native_activity_task_manager) struct ActivityTaskManagerSystemReadyRuntime {
    global_lock: Weak<ActivityTaskGlobal>,
    // Same original RecentTasks field, not a copied UID. isCallerRecents does not take
    // mGlobalLock, including when Package is called while the ATMS thread already holds it.
    recents_uid: Arc<AtomicI32>,
    #[cfg(target_os = "android")]
    recent_tasks: Arc<RecentTasksState>,
    #[cfg(target_os = "android")]
    activity_client_controller: Arc<ActivityClientController>,
    #[cfg(target_os = "android")]
    launch_params_persister: Arc<LaunchParamsPersister>,
    vr_controller: Arc<VrController>,
    main_executor: HandlerExecutor,
    resources: Arc<dyn ActivityTaskManagerResourcesSource>,
    late: Mutex<LateDependencies>,
}

impl ActivityTaskManagerSystemReadyRuntime {
    pub(in crate::native_activity_task_manager) fn new(
        system_server_main_handler: &Handler,
        global_lock: Weak<ActivityTaskGlobal>,
        resources: Arc<dyn ActivityTaskManagerResourcesSource>,
        #[cfg(target_os = "android")] recent_tasks: Arc<RecentTasksState>,
        #[cfg(target_os = "android")] activity_client_controller: Arc<ActivityClientController>,
        #[cfg(target_os = "android")] launch_params_persister: Arc<LaunchParamsPersister>,
        vr_controller: Arc<VrController>,
    ) -> Self {
        #[cfg(target_os = "android")]
        let recents_uid = recent_tasks.recents_uid();
        #[cfg(not(target_os = "android"))]
        let recents_uid = Arc::clone(&global_lock.upgrade().expect("ATMS constructor owns state")
            .lock().expect("new ATMS global lock").system_ready.recents_uid);
        Self {
            global_lock,
            recents_uid,
            #[cfg(target_os = "android")]
            recent_tasks,
            #[cfg(target_os = "android")]
            activity_client_controller,
            #[cfg(target_os = "android")]
            launch_params_persister,
            vr_controller,
            main_executor: HandlerExecutor::new(system_server_main_handler),
            resources,
            late: Mutex::new(LateDependencies::default()),
        }
    }

    pub(in crate::native_activity_task_manager) fn attach_package(
        &self,
        source: Arc<dyn ActivityTaskManagerPackageSource>,
    ) -> Result<(), String> {
        attach_once(&mut self.lock_late()?.package, source, "Package")
    }

    pub(in crate::native_activity_task_manager) fn attach_assist(
        &self,
        source: Arc<dyn ActivityTaskManagerAssistServiceSource>,
    ) -> Result<(), String> {
        attach_once(&mut self.lock_late()?.assist, source, "AssistUtils")
    }

    pub(in crate::native_activity_task_manager) fn attach_device_config(
        &self,
        source: Arc<dyn ActivityTaskManagerDeviceConfigSource>,
    ) -> Result<(), String> {
        attach_once(
            &mut self.lock_late()?.device_config,
            source,
            "ASM DeviceConfig",
        )
    }

    pub(in crate::native_activity_task_manager) fn attach_vr(
        &self,
        source: Arc<dyn ActivityTaskManagerVrServiceSource>,
    ) -> Result<(), String> {
        attach_once(&mut self.lock_late()?.vr, source, "VrManagerInternal")
    }

    pub(in crate::native_activity_task_manager) fn on_system_ready(&self) -> Result<(), ActivityTaskManagerSystemReadyError> {
        let (package, assist, device_config, vr) = {
            let late = self.lock_late()?;
            (
                late.package
                    .clone()
                    .ok_or_else(|| "ATMS systemReady Package source is unavailable".to_owned())?,
                late.assist.clone().ok_or_else(|| {
                    "ATMS systemReady AssistUtils source is unavailable".to_owned()
                })?,
                late.device_config.clone().ok_or_else(|| {
                    "ATMS systemReady ASM DeviceConfig source is unavailable".to_owned()
                })?,
                late.vr.clone(),
            )
        };
        let global = self
            .global_lock
            .upgrade()
            .ok_or_else(|| "ATMS owner was released before systemReady".to_owned())?;
        // AOSP holds the recursive WindowManagerGlobalLock through this entire sequence.
        // Never hold Rust's non-recursive state borrow while calling Package/VR/DeviceConfig:
        // synchronous callbacks may re-enter this same ATMS owner.
        let _global_monitor = global.enter_monitor();
        if global.lock()?.system_ready.complete {
            return Ok(());
        }

        let has_heavy_weight_feature = package.has_system_feature(FEATURE_CANT_SAVE_STATE)?;
        global.lock()?.system_ready.has_heavy_weight_feature = has_heavy_weight_feature;
        let has_leanback_feature = package.has_system_feature(FEATURE_LEANBACK)?;
        global.lock()?.system_ready.has_leanback_feature = has_leanback_feature;
        let has_companion_device_setup_feature =
            package.has_system_feature(FEATURE_COMPANION_DEVICE_SETUP)?;
        global.lock()?.system_ready.has_companion_device_setup_feature =
            has_companion_device_setup_feature;

        self.vr_controller.on_system_ready(vr.as_ref().ok_or_else(||
            "ATMS systemReady VrManagerInternal LocalServices source is unavailable".to_owned())?
            .as_ref())?;

        let raw_recents = self.resources.recents_component_name()?;
        let (recents_component, recents_uid) = if raw_recents.is_empty() {
            (None, INVALID_UID)
        } else if let Some(component) = ComponentName::unflatten(&raw_recents) {
            let uid = package
                .application_uid_including_uninstalled_disabled(
                    component.package_name(),
                    USER_SYSTEM,
                )?
                .and_then(|uid| i32::try_from(uid).ok())
                .unwrap_or(INVALID_UID);
            if uid == INVALID_UID {
                (None, INVALID_UID)
            } else {
                (Some(component), uid)
            }
        } else {
            (None, INVALID_UID)
        };

        // `RecentTasks.onSystemReadyLocked` writes its own component/UID and clears its own
        // ordered list at this exact point, under the original ATMS global monitor.
        #[cfg(target_os = "android")]
        self.recent_tasks.on_system_ready(recents_component, recents_uid);
        #[cfg(not(target_os = "android"))]
        if recents_uid != INVALID_UID {
            let mut state = global.lock()?;
            state.system_ready.recents_uid.store(recents_uid, Ordering::Relaxed);
            state.system_ready.recents_component = recents_component;
        }
        #[cfg(target_os = "android")]
        let observer = self.launch_params_persister.package_observer();
        #[cfg(not(target_os = "android"))]
        let observer: Arc<dyn ActivityTaskManagerPackageRemovedObserver> =
            Arc::new(LaunchParamsPackageObserver {
                global_lock: self.global_lock.clone(),
            });
        let (package_names, package_registration) = package.register_package_list(observer)?;
        // Java assigns mPackageList immediately, before AssistUtils and ASM initialization.
        // Preserve that observable registration even if either later call fails.
        #[cfg(target_os = "android")]
        self.launch_params_persister.install_package_list(
            &_global_monitor, package_names, package_registration);
        let assist_service = assist.current_service()?;
        #[cfg(target_os = "android")]
        self.activity_client_controller.on_system_ready(assist_service);
        let listener: Arc<dyn ActivityTaskManagerDeviceConfigListener> =
            Arc::new(AsmDeviceConfigListener {
                global_lock: self.global_lock.clone(),
            });
        let (asm, device_config_registration) =
            device_config.initialize(self.main_executor.clone(), listener)?;

        let mut state = global.lock()?;
        #[cfg(not(target_os = "android"))]
        { state.system_ready.launch_params_packages = package_names.into_iter().collect();
          state.system_ready.package_registration = Some(package_registration); }
        #[cfg(not(target_os = "android"))]
        { state.system_ready.assist_service = assist_service; }
        state.system_ready.asm = asm;
        state.system_ready.device_config_registration = Some(device_config_registration);
        state.system_ready.complete = true;
        Ok(())
    }

    pub(in crate::native_activity_task_manager) fn is_caller_recents(&self, calling_uid: i32) -> Result<bool, String> {
        Ok(calling_uid % 100_000 == self.recents_uid.load(Ordering::Relaxed) % 100_000)
    }

    pub(in crate::native_activity_task_manager) fn snapshot(&self) -> Result<ActivityTaskManagerSystemReadySnapshot, String> {
        let global = self
            .global_lock
            .upgrade()
            .ok_or_else(|| "ATMS owner was released before snapshot".to_owned())?;
        let state = global
            .lock()
            .map_err(|_| "ATMS global lock poisoned during snapshot".to_owned())?;
        Ok(ActivityTaskManagerSystemReadySnapshot {
            complete: state.system_ready.complete,
            has_heavy_weight_feature: state.system_ready.has_heavy_weight_feature,
            has_leanback_feature: state.system_ready.has_leanback_feature,
            has_companion_device_setup_feature: state
                .system_ready
                .has_companion_device_setup_feature,
            recents_component: {
                #[cfg(target_os = "android")]
                { self.recent_tasks.recents_component() }
                #[cfg(not(target_os = "android"))]
                { state.system_ready.recents_component.clone() }
            },
            recents_uid: self.recents_uid.load(Ordering::Relaxed),
            assist_service_present: {
                #[cfg(target_os = "android")]
                { self.activity_client_controller.assist_service_present() }
                #[cfg(not(target_os = "android"))]
                { state.system_ready.assist_service.is_some() }
            },
            vr_service_present: self.vr_controller.service_present(),
            persistent_vr_mode_enabled: self.vr_controller.persistent_mode_enabled(),
            asm: state.system_ready.asm.clone(),
        })
    }

    fn lock_late(&self) -> Result<MutexGuard<'_, LateDependencies>, String> {
        self.late
            .lock()
            .map_err(|_| "ATMS systemReady dependency lock poisoned".to_owned())
    }
}

fn attach_once<T: ?Sized>(
    slot: &mut Option<Arc<T>>,
    value: Arc<T>,
    name: &str,
) -> Result<(), String> {
    if slot.is_some() {
        Err(format!("ATMS systemReady {name} source attached twice"))
    } else {
        *slot = Some(value);
        Ok(())
    }
}

#[cfg(not(target_os = "android"))]
struct LaunchParamsPackageObserver {
    global_lock: Weak<ActivityTaskGlobal>,
}

#[cfg(not(target_os = "android"))]
impl ActivityTaskManagerPackageRemovedObserver for LaunchParamsPackageObserver {
    fn on_package_removed(&self, package_name: &str, _uid: i32) -> Result<(), String> {
        let Some(global) = self.global_lock.upgrade() else {
            return Ok(());
        };
        global
            .lock()
            .map_err(|_| "ATMS global lock poisoned during PackageList callback".to_owned())?
            .system_ready
            .launch_params_packages
            .remove(package_name);
        Ok(())
    }
}

struct AsmDeviceConfigListener {
    global_lock: Weak<ActivityTaskGlobal>,
}

impl ActivityTaskManagerDeviceConfigListener for AsmDeviceConfigListener {
    fn on_properties_changed(&self, config: ActivitySecurityModelConfig) {
        let Some(global) = self.global_lock.upgrade() else {
            return;
        };
        match global.lock() {
            Ok(mut state) => state.system_ready.asm = config,
            Err(_) => log::error!("ATMS global lock poisoned during ASM callback"),
        };
    }
}
