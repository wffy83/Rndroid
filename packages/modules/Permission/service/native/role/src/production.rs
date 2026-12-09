// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The single unpublished production composition for Android 14's Role service.
//!
//! `RoleService` itself owns the Role Binder, per-user `roles.xml`, default-grant throttling,
//! listener delivery, and the RoleManagerLocal view.  Package owns the package-state fingerprint,
//! User owns alive-user/restriction state, Permission/AMS owns permission decisions, AppOps owns
//! package ownership checks, and D03 owns the actual PermissionController component bind.  This
//! file joins those already-real owners without creating a replacement authority, thread, Looper,
//! executor, or Binder process.

#[cfg(target_os = "android")]
use native_framework::native_role_controller_manager;

use super::{NativeRoleEnvironment, NativeRoleService};
use binder::binder_impl::IBinderInternal;
use binder::Strong;
use crate::native_activity_manager_runtime::permission::ActivityManagerPermissionAuthority;
use crate::native_appops_runtime::RoleServiceAppOpsSource;
use native_handler_runtime::Handler;
use crate::native_package_service::PackageSnapshotAuthority;
use crate::native_permission_foreground_thread::PermissionForegroundThread;
use native_role_controller_manager::{
    NativeRoleControllerComponentBindingFactory, NativeRoleControllerConnectorFactory,
    RoleControllerBindingFactory, RoleControllerComponentRoute,
};
use crate::native_role_runtime::service::{
    DefaultHomeRoleLocalProjection, DefaultRoleGrantError,
    DevicePolicyManagementRoleLocalProjection, NativeRoleUserStateRuntimeFactory,
    RoleControllerManagerFactory, RoleManagerLocal, RolePackageStateHashSource,
    RoleServiceAuthority, RoleServiceEnvironment, RoleServiceRuntime, RoleUserStateRuntimeFactory,
    RoleServiceError, SystemActivityRecognizerRoleLocalProjection, ROLE_DEVICE_POLICY_MANAGEMENT,
};
use native_role_service_aidl::aidl::com::android::role::nativerole::INativeRole::INativeRole;
use crate::native_role_state::{
    LegacyRoleStateSource, NativeRoleLegacyPlatformStateSource, PlatformLegacyRoleStateAdapter,
    RoleLegacyPackageSource, RoleLegacyPlatformStateSource, RoleLegacyResourceSource,
    RoleLegacySecureSettingsSource,
};
use crate::native_user_client::UserSnapshotAuthority;
use std::sync::{Arc, Mutex, MutexGuard};

/// `Context.ROLE_SERVICE`, retained here so the host has one owner-local publication contract.
pub const ROLE_SERVICE_NAME: &str = "role";

/// Android's `UserHandle.PER_USER_RANGE`, used only to decode Package's real `EXTRA_UID`.
const PER_USER_RANGE: u32 = 100_000;

/// Every real owner required before Role's Binder can be released to system_server.
///
/// `activity_manager_background_handler` must be the existing `android.bg` Handler returned by
/// the AMS construction path.  Role only creates its per-user private Handler identities on that
/// queue; it never creates, starts, moves, quits, or joins BackgroundThread.
pub struct NativeRoleSystemServerDependencies {
    pub activity_manager_permissions: Arc<ActivityManagerPermissionAuthority>,
    pub appops: Arc<RoleServiceAppOpsSource>,
    pub packages: PackageSnapshotAuthority,
    pub users: UserSnapshotAuthority,
    pub service_pid: i32,
    /// Narrow authoritative inputs for Role's legacy roles.xml migration. Role itself owns the
    /// `/data/system/users/<user>/roles.xml` AtomicFile recovery and invokes these facts only in
    /// AOSP's Assistant, Browser, Dialer, SMS, Home, Emergency order. No cached or synthetic
    /// migration source is accepted by production composition.
    pub legacy_secure_settings: Arc<dyn RoleLegacySecureSettingsSource>,
    pub legacy_packages: Arc<dyn RoleLegacyPackageSource>,
    pub legacy_resources: Arc<dyn RoleLegacyResourceSource>,
    /// D03's real component route to the PermissionController Role endpoint. Role adapts it to
    /// `ServiceConnector`; it never replaces bindService with a local Binder or service lookup.
    pub role_controller_route: Arc<dyn RoleControllerComponentRoute>,
    pub activity_manager_background_handler: Handler,
    /// The already-created system_server main Handler used by RoleController request deadlines.
    pub system_server_main_handler: Handler,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum RolePublicationState {
    ConstructedUnpublished,
    ConstructorHooksReleased,
    ConstructorComplete,
    BinderReleased,
    Published,
    PackageHooksReleased,
    PackageLifecycleAttached,
    PermissionControllerBinderReleased,
    PermissionControllerBinderFailed,
    Shutdown,
}

/// Narrow Role-owned source used by DevicePolicy's management-role consumers.
///
/// The final system-server host adapts it to DevicePolicy's profile-broadcast and package-removal
/// traits; Role intentionally does not depend on its DevicePolicy consumer crate. This object is
/// not a second role authority: it has one reference to Role's live local projection and a shared
/// publication gate only.
#[derive(Clone)]
pub struct NativeDevicePolicyManagementRoleProjection {
    local: DevicePolicyManagementRoleLocalProjection,
    publication: Arc<Mutex<RolePublicationState>>,
}

impl NativeDevicePolicyManagementRoleProjection {
    /// Requires the complete Role Binder authority to have been published.
    ///
    /// Package deletion reaches this projection through DevicePolicy after all three owners are
    /// composed.  Treating constructor-local readiness as sufficient there could turn a partial
    /// boot into an empty holder result, so the removal preflight uses this stricter gate.
    pub fn ensure_device_policy_management_role_ready(&self) -> Result<(), String> {
        let publication = self.publication_state()?;
        ensure_device_policy_management_role_ready(*publication)
    }

    /// Requires the AOSP constructor-time LocalManager/user-removal attachment to have finished.
    ///
    /// `RoleService` adds `RoleManagerLocal` in its constructor, before it publishes the Binder.
    /// `ConstructorComplete` is the Native host acknowledgement of that exact point, so a DPM
    /// dependency may be constructed earlier but cannot be used until the real local owner is
    /// attached.
    pub fn ensure_device_policy_profile_broadcast_role_ready(&self) -> Result<(), String> {
        let publication = self.publication_state()?;
        match *publication {
            RolePublicationState::ConstructorComplete
            | RolePublicationState::BinderReleased
            | RolePublicationState::Published
            | RolePublicationState::PackageHooksReleased
            | RolePublicationState::PackageLifecycleAttached
            | RolePublicationState::PermissionControllerBinderReleased
            | RolePublicationState::PermissionControllerBinderFailed => Ok(()),
            RolePublicationState::ConstructedUnpublished
            | RolePublicationState::ConstructorHooksReleased
            | RolePublicationState::Shutdown => Err(
                "Role DevicePolicy projection is unavailable before RoleManagerLocal and USER_REMOVED lifecycle attachment"
                    .to_owned(),
            ),
        }
    }

    /// Reads Role's first `DEVICE_POLICY_MANAGEMENT` holder for a concrete user.
    ///
    /// DevicePolicy must call this while its own `BinderCallingIdentity::clear()` guard is alive.
    /// No Binder transaction, ServiceManager lookup, identity transition, or local Role-state
    /// copy occurs here.
    pub fn device_policy_management_role_holder_after_identity_clear(
        &self,
        user_id: i32,
    ) -> Result<Option<String>, String> {
        self.ensure_device_policy_profile_broadcast_role_ready()?;
        self.local
            .device_policy_management_role_holder_after_identity_clear(user_id)
    }

    /// Live first-holder query for the package-delete preflight's Role edge.
    ///
    /// The returned package is copied while holding RoleUserState's lock and no state is cached in
    /// this adapter. Missing users/roles yield `None`; invalid input, persistence failure, User
    /// authority failure, and incomplete Role publication are propagated fail-closed.
    pub fn first_holder(&self, role_name: &str, user_id: i32) -> Result<Option<String>, String> {
        self.ensure_device_policy_management_role_ready()?;
        self.local.first_holder(role_name, user_id)
    }

    /// Dedicated DPM package-removal projection for API-34's management role.
    pub fn device_policy_management_first_holder(
        &self,
        user_id: i32,
    ) -> Result<Option<String>, String> {
        self.first_holder(ROLE_DEVICE_POLICY_MANAGEMENT, user_id)
    }

    fn publication_state(&self) -> Result<MutexGuard<'_, RolePublicationState>, String> {
        self.publication
            .lock()
            .map_err(|_| "Role publication state lock poisoned".to_owned())
    }
}

/// Live Role-owned HOME-holder source for PackageManager's `DefaultAppProvider`.
///
/// Final system-server composition may retain this cloneable handle while wiring Package, but
/// every query reaches Role's current per-user state. The handle contains no holder, generation,
/// or default-application cache and shares Role's real publication lifecycle.
#[derive(Clone)]
pub struct NativeDefaultHomeRoleProjection {
    local: DefaultHomeRoleLocalProjection,
    publication: Arc<Mutex<RolePublicationState>>,
}

impl NativeDefaultHomeRoleProjection {
    /// Returns the current first HOME holder after Package cleared Binder identity.
    ///
    /// Package supplies the already-resolved profile-parent user. Before Role publication, after
    /// shutdown, or on Role/User persistence failure this method fails closed; an authoritative
    /// missing user or HOME holder remains `None`.
    pub fn default_home_package_after_identity_clear(
        &self,
        user_id: i32,
    ) -> Result<Option<String>, String> {
        let publication = self.publication_state()?;
        ensure_default_home_role_ready(*publication)?;
        drop(publication);
        self.local
            .default_home_package_after_identity_clear(user_id)
    }

    fn publication_state(&self) -> Result<MutexGuard<'_, RolePublicationState>, String> {
        self.publication
            .lock()
            .map_err(|_| "Role publication state lock poisoned".to_owned())
    }
}

/// Narrow Role-owned source for AppOpsPolicy's system activity-recognizer facts.
///
/// The final system-server host adapts this live query to AppOpsPolicy. It carries only Role's
/// system-user projection and the existing Role publication gate: no AppOps trait, holder cache,
/// or copied Role state is introduced here.
#[derive(Clone)]
pub struct NativeSystemActivityRecognizerRoleProjection {
    local: SystemActivityRecognizerRoleLocalProjection,
    publication: Arc<Mutex<RolePublicationState>>,
}

impl NativeSystemActivityRecognizerRoleProjection {
    /// Requires the complete Role Binder authority to have been published.
    ///
    /// Treating constructor-local state as a valid empty role would make an incomplete Role boot
    /// indistinguishable from AOSP's real no-holder result, so this projection fails closed until
    /// the authoritative Binder publication point.
    pub fn ensure_system_activity_recognizer_role_ready(&self) -> Result<(), String> {
        let publication = self.publication_state()?;
        ensure_system_activity_recognizer_role_ready(*publication)
    }

    /// Returns the current system-user activity-recognizer holders in `ArraySet` order.
    ///
    /// Each call passes through Role's live per-user state and returns a fresh vector. Missing
    /// roles and no holders retain AOSP's empty-list result; a failed Role-state restoration is
    /// propagated rather than fabricated as no holders.
    pub fn system_activity_recognizer_holders(&self) -> Result<Vec<String>, String> {
        self.ensure_system_activity_recognizer_role_ready()?;
        self.local.system_activity_recognizer_holders()
    }

    /// Tests current system-user membership for AppOpsPolicy without retaining holder state.
    ///
    /// Integration implements AppOps' consumer-owned trait as a thin call to this method. Keeping
    /// that trait out of Role avoids a dependency on AppOps' Binder-service crate while preserving
    /// a live owner query on every operation.
    pub fn is_system_activity_recognizer_role_holder(
        &self,
        package_name: &str,
    ) -> Result<bool, String> {
        Ok(self
            .system_activity_recognizer_holders()?
            .iter()
            .any(|holder| holder == package_name))
    }

    fn publication_state(&self) -> Result<MutexGuard<'_, RolePublicationState>, String> {
        self.publication
            .lock()
            .map_err(|_| "Role publication state lock poisoned".to_owned())
    }
}

/// Android package-broadcast facts consumed by Role after Package's authority commit.
///
/// This is deliberately not a general Package event bus. D03 supplies one of these only from the
/// all-user, `SYSTEM_HIGH_PRIORITY` broadcast point installed by `RoleService.onStart()`, after
/// Package committed its own state and classified `EXTRA_REPLACING`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RolePackageLifecycleEvent {
    Added { uid: i32 },
    Changed { uid: i32 },
    Removed { uid: i32, replacing: bool },
}

impl RolePackageLifecycleEvent {
    fn uid(self) -> i32 {
        match self {
            Self::Added { uid } | Self::Changed { uid } | Self::Removed { uid, .. } => uid,
        }
    }
}

/// Package's exact post-commit broadcast-to-Role hook.
///
/// It only contains Role's `maybeGrantDefaultRolesAsync` reaction. Package remains the source of
/// the broadcast action, UID, replacement classification, and publication ordering; the throttle
/// remains owned by Role on Permission's ForegroundThread.
#[derive(Clone)]
pub struct NativeRolePackageLifecycleAdapter {
    runtime: RoleServiceRuntime,
    publication: Arc<Mutex<RolePublicationState>>,
}

impl NativeRolePackageLifecycleAdapter {
    /// Delivers one actual Package broadcast at RoleService's receiver point.
    ///
    /// An absent `EXTRA_UID` is represented by Android's `Intent.getIntExtra(..., -1)` default.
    /// `UserHandle.getUserId(-1)` uses Java's truncating integer division and therefore selects
    /// system user 0; preserve that observable fallback instead of rejecting it. Values whose
    /// quotient is a negative user remain invalid for the Native per-user authority. Handler
    /// queue rejection remains intentionally ignored inside `maybe_grant_default_roles_async`,
    /// matching `ThrottledRunnable.run()`.
    pub fn on_package_event(&self, event: RolePackageLifecycleEvent) -> Result<(), RoleServiceError> {
        let publication = self.publication_state()?;
        ensure_package_lifecycle_ready(*publication)?;
        drop(publication);
        self.runtime.ensure_running()?;
        let user_id = user_id_from_package_uid(event.uid())?;
        match event {
            RolePackageLifecycleEvent::Added { .. }
            | RolePackageLifecycleEvent::Changed { .. }
            | RolePackageLifecycleEvent::Removed {
                replacing: false, ..
            } => self.runtime.maybe_grant_default_roles_async(user_id)
                .map_err(|error| RoleServiceError::Original(Arc::new(error)))?,
            RolePackageLifecycleEvent::Removed {
                replacing: true, ..
            } => {
                // AOSP waits for the subsequent ACTION_PACKAGE_ADDED while an update replaces
                // the old package.
            }
        }
        Ok(())
    }

    fn publication_state(&self) -> Result<MutexGuard<'_, RolePublicationState>, String> {
        self.publication
            .lock()
            .map_err(|_| "Role publication state lock poisoned".to_owned())
    }
}

/// Android user lifecycle facts which RoleService actually consumes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RoleUserLifecycleEvent {
    Starting { user_id: i32 },
    Removed { user_id: i32 },
}

impl RoleUserLifecycleEvent {
    fn user_id(self) -> i32 {
        match self {
            Self::Starting { user_id } | Self::Removed { user_id } => user_id,
        }
    }
}

/// User lifecycle hooks corresponding to RoleService's system-service and USER_REMOVED receiver.
#[derive(Clone)]
pub struct NativeRoleUserLifecycleAdapter {
    runtime: RoleServiceRuntime,
    service: NativeRoleService,
    publication: Arc<Mutex<RolePublicationState>>,
}

impl NativeRoleUserLifecycleAdapter {
    /// Delivers one lifecycle stage after D03 committed the corresponding User transition.
    ///
    /// Role has no user-stop handler. In particular, persistent role state is removed only for
    /// the committed `ACTION_USER_REMOVED` path, not for stopping, locking, or switching a user.
    pub fn on_user_event(&self, event: RoleUserLifecycleEvent) -> Result<(), RoleServiceError> {
        let publication = self.publication_state()?;
        ensure_user_lifecycle_ready(*publication)?;
        drop(publication);
        self.runtime.ensure_running()?;
        let user_id = user_id_from_signed_handle(event.user_id())?;
        match event {
            RoleUserLifecycleEvent::Starting { .. } => self.on_user_starting(user_id),
            RoleUserLifecycleEvent::Removed { .. } => {
                self.on_user_removed(user_id);
                Ok(())
            }
        }
    }

    /// Invoked by the system-service lifecycle on its main thread.
    ///
    /// Java logs a completed controller rejection or 30-second wait timeout and continues user
    /// start, but a missing recovered Role state/hash/controller route occurs before a valid
    /// future exists and must remain a fail-closed lifecycle error.
    fn on_user_starting(&self, user_id: u32) -> Result<(), RoleServiceError> {
        match self.runtime.on_user_starting(user_id) {
            Ok(())
            | Err(DefaultRoleGrantError::ControllerRejected)
            | Err(DefaultRoleGrantError::TimedOut) => Ok(()),
            Err(DefaultRoleGrantError::Original(error)) => Err(RoleServiceError::Original(error)),
            Err(error) => Err(RoleServiceError::Owner(format!("Role user-start initialization failed: {error}"))),
        }
    }

    /// Invoked only when D03 delivers the committed `ACTION_USER_REMOVED` lifecycle event.
    /// It removes Role's listener/controller/state maps and cancels/deletes the user's own
    /// `roles.xml`, matching RoleService's receiver rather than a user-stop transition.
    fn on_user_removed(&self, user_id: u32) {
        self.service.remove_user(user_id);
    }

    fn publication_state(&self) -> Result<MutexGuard<'_, RolePublicationState>, String> {
        self.publication
            .lock()
            .map_err(|_| "Role publication state lock poisoned".to_owned())
    }
}

/// Constructor-phase hooks which must be attached before Role's Binder is published.
///
/// The host performs these in the same order as `RoleService`'s constructor: add RoleManagerLocal
/// first, then register the all-user `ACTION_USER_REMOVED` receiver using `user_lifecycle()`. It
/// then acknowledges both actions with `constructor_complete()` before calling `onStart`'s Binder
/// publication path.
#[must_use = "the host must attach RoleManagerLocal and the user-removed lifecycle before publication"]
pub struct NativeRoleConstructorHooks {
    local_manager: RoleManagerLocal,
    user_lifecycle: NativeRoleUserLifecycleAdapter,
}

impl NativeRoleConstructorHooks {
    pub fn local_manager(&self) -> RoleManagerLocal {
        self.local_manager.clone()
    }

    pub fn user_lifecycle(&self) -> NativeRoleUserLifecycleAdapter {
        self.user_lifecycle.clone()
    }
}

/// Sole construction result for the system-server Role owner.
///
/// The host must preserve Android 14's order exactly:
///
/// 1. obtain [`Self::constructor_hooks`], install `RoleManagerLocal`, and register the all-user
///    USER_REMOVED receiver;
/// 2. acknowledge both constructor hooks with [`Self::constructor_complete`];
/// 3. obtain [`Self::unpublished_binder`], publish that one Binder as [`ROLE_SERVICE_NAME`], and
///    call [`Self::publication_complete`] only after registration succeeds;
/// 4. obtain [`Self::on_start_package_lifecycle`], register the all-user high-priority Package
///    receiver, and call [`Self::package_lifecycle_complete`];
/// 5. only then obtain [`Self::permission_controller_private_binder`] once for Integration's
///    exact five-owner PermissionController capability source.
///
/// No duplicate Role Binder can be obtained from this object. [`Self::shutdown`] is an orderly
/// process-teardown boundary, not a User removal or durable-state deletion path.
#[must_use = "the host must publish the Role Binder and complete the publication phase"]
pub struct NativeRoleSystemServerComposition {
    binder: Strong<dyn INativeRole>,
    service: NativeRoleService,
    local_manager: RoleManagerLocal,
    default_home_role: NativeDefaultHomeRoleProjection,
    device_policy_management_role: NativeDevicePolicyManagementRoleProjection,
    system_activity_recognizer_role: NativeSystemActivityRecognizerRoleProjection,
    package: NativeRolePackageLifecycleAdapter,
    user: NativeRoleUserLifecycleAdapter,
    publication: Arc<Mutex<RolePublicationState>>,
    // Retain the exact AOSP shared owner; Role never terminates it.
    _permission_foreground_thread: Arc<PermissionForegroundThread>,
}

impl NativeRoleSystemServerComposition {
    /// Creates the one complete but unpublished Role authority/Binder pair.
    ///
    /// The PermissionController component is resolved first, just as RoleService's constructor
    /// initializes `RoleControllerManager` before `onStart()` publishes `role`.  Per-user Role
    /// state remains lazily restored by `RoleUserState` at its AOSP call sites.
    pub fn compose_for_system_server(
        dependencies: NativeRoleSystemServerDependencies,
    ) -> Result<Self, RoleServiceError> {
        let NativeRoleSystemServerDependencies {
            activity_manager_permissions,
            appops,
            packages,
            users,
            service_pid,
            legacy_secure_settings,
            legacy_packages,
            legacy_resources,
            role_controller_route,
            activity_manager_background_handler,
            system_server_main_handler,
        } = dependencies;

        // `service_pid` is carried into the caller-sensitive AppOps projection below. It must
        // be the real system_server PID, just as D03 requires for its ActiveServices route; a
        // zero or negative value could otherwise turn an incomplete host construction into an
        // incorrect caller identity. Reject it before acquiring any shared owner or resolving
        // the PermissionController component.
        validate_system_server_pid(service_pid)?;

        // RoleService initializes its `mListenerHandler` from ForegroundThread during
        // construction.  Ask that real Permission-module singleton for the existing instance;
        // this never substitutes an injected or owner-local thread.
        let permission_foreground_thread = PermissionForegroundThread::process_shared()?;
        let foreground_handler = PermissionForegroundThread::get_handler()?;
        let role_controller_bindings: Arc<dyn RoleControllerBindingFactory> = Arc::new(
            NativeRoleControllerComponentBindingFactory::new(role_controller_route),
        );
        let controller_factory = NativeRoleControllerConnectorFactory::new(
            role_controller_bindings,
            foreground_handler.clone(),
            system_server_main_handler,
        );
        controller_factory
            .initialize_remote_service_component_name()
            .map_err(|error| {
                format!(
                    "RoleController component resolution failed before Role publication: {error}"
                )
            })?;

        let legacy_platform_state: Arc<dyn RoleLegacyPlatformStateSource> =
            Arc::new(NativeRoleLegacyPlatformStateSource::new(
                legacy_secure_settings,
                legacy_packages,
                legacy_resources,
            ));
        let legacy_state_source: Arc<dyn LegacyRoleStateSource> =
            Arc::new(PlatformLegacyRoleStateAdapter::new(legacy_platform_state));
        let user_state_factory: Arc<dyn RoleUserStateRuntimeFactory> =
            Arc::new(NativeRoleUserStateRuntimeFactory::new_on_handler(
                legacy_state_source,
                activity_manager_background_handler,
            ));
        let controller_factory: Arc<dyn RoleControllerManagerFactory> =
            Arc::new(move |user_id| controller_factory.manager_for_user(user_id));
        let environment = Arc::new(NativeRoleEnvironment::new(
            activity_manager_permissions,
            appops,
            packages,
            users,
            service_pid,
        ));
        let package_hash_source: Arc<dyn RolePackageStateHashSource> = environment.clone();
        let role_environment: Arc<dyn RoleServiceEnvironment> = environment;
        let runtime = RoleServiceRuntime::new(
            package_hash_source,
            user_state_factory,
            controller_factory,
            foreground_handler.as_ref(),
        );
        let local_manager = runtime.local_manager();
        let system_activity_recognizer_role = runtime.system_activity_recognizer_local_projection();
        let authority = RoleServiceAuthority::new(runtime.clone(), role_environment);
        let default_home_role = authority.default_home_local_projection();
        let device_policy_management_role = authority.device_policy_management_local_projection();
        let service = NativeRoleService::new(authority);
        let binder = service.clone().into_binder();
        let publication = Arc::new(Mutex::new(RolePublicationState::ConstructedUnpublished));

        Ok(Self {
            binder,
            local_manager,
            default_home_role: NativeDefaultHomeRoleProjection {
                local: default_home_role,
                publication: Arc::clone(&publication),
            },
            device_policy_management_role: NativeDevicePolicyManagementRoleProjection {
                local: device_policy_management_role,
                publication: Arc::clone(&publication),
            },
            system_activity_recognizer_role: NativeSystemActivityRecognizerRoleProjection {
                local: system_activity_recognizer_role,
                publication: Arc::clone(&publication),
            },
            package: NativeRolePackageLifecycleAdapter {
                runtime: runtime.clone(),
                publication: Arc::clone(&publication),
            },
            user: NativeRoleUserLifecycleAdapter {
                runtime,
                service: service.clone(),
                publication: Arc::clone(&publication),
            },
            service,
            publication,
            _permission_foreground_thread: permission_foreground_thread,
        })
    }

    /// Returns Role's live HOME-holder source for PackageManager's `DefaultAppProvider` adapter.
    ///
    /// The source can be attached while composing system_server, but rejects use until the real
    /// Role Binder is published. It retains no result between calls and observes the same
    /// RoleUserState mutations and recovery lifecycle as Role's Binder authority.
    pub fn default_home_role_projection(&self) -> NativeDefaultHomeRoleProjection {
        self.default_home_role.clone()
    }

    /// Returns the DPM-specific local Role source for final system-server wiring.
    ///
    /// It can be handed to DPM while Role is still being composed; DPM must invoke the source's
    /// readiness method before publication, which rejects calls until the actual LocalManager
    /// registration and USER_REMOVED lifecycle attachment are acknowledged.
    pub fn device_policy_management_role_projection(
        &self,
    ) -> NativeDevicePolicyManagementRoleProjection {
        self.device_policy_management_role.clone()
    }

    /// Returns the system-user activity-recognizer source for final AppOpsPolicy wiring.
    ///
    /// Integration may retain this source during construction, but must query it only after Role
    /// publication. The source itself enforces that gate and retains no holder result between
    /// calls.
    pub fn system_activity_recognizer_role_projection(
        &self,
    ) -> NativeSystemActivityRecognizerRoleProjection {
        self.system_activity_recognizer_role.clone()
    }

    /// Releases the constructor-phase LocalManager/user-removal hooks exactly once.
    ///
    /// The host must add `RoleManagerLocal` before registering the all-user removal callback and
    /// then call [`Self::constructor_complete`]. This mirrors `RoleService`'s constructor; no
    /// Binder can be released while either hook remains unacknowledged.
    pub fn constructor_hooks(&self) -> Result<NativeRoleConstructorHooks, String> {
        let mut publication = self.publication_state()?;
        match *publication {
            RolePublicationState::ConstructedUnpublished => {
                *publication = RolePublicationState::ConstructorHooksReleased;
                Ok(NativeRoleConstructorHooks {
                    local_manager: self.local_manager.clone(),
                    user_lifecycle: self.user.clone(),
                })
            }
            RolePublicationState::ConstructorHooksReleased
            | RolePublicationState::ConstructorComplete
            | RolePublicationState::BinderReleased
            | RolePublicationState::Published
            | RolePublicationState::PackageHooksReleased
            | RolePublicationState::PackageLifecycleAttached
            | RolePublicationState::PermissionControllerBinderReleased
            | RolePublicationState::PermissionControllerBinderFailed
            | RolePublicationState::Shutdown => {
                Err("Role constructor hooks have already been released for attachment".to_owned())
            }
        }
    }

    /// Acknowledges that RoleManagerLocal and the USER_REMOVED receiver were attached.
    pub fn constructor_complete(&self) -> Result<(), String> {
        let mut publication = self.publication_state()?;
        match *publication {
            RolePublicationState::ConstructorHooksReleased => {
                *publication = RolePublicationState::ConstructorComplete;
                Ok(())
            }
            RolePublicationState::ConstructedUnpublished => Err(
                "Role constructor completed before its LocalManager/user lifecycle hooks were released"
                    .to_owned(),
            ),
            RolePublicationState::ConstructorComplete
            | RolePublicationState::BinderReleased
            | RolePublicationState::Published
            | RolePublicationState::PackageHooksReleased
            | RolePublicationState::PackageLifecycleAttached
            | RolePublicationState::PermissionControllerBinderReleased
            | RolePublicationState::PermissionControllerBinderFailed
            | RolePublicationState::Shutdown => {
                Err("Role constructor was completed more than once".to_owned())
            }
        }
    }

    /// Releases the one Binder instance for `RoleService.onStart()` registration as `role`.
    pub fn unpublished_binder(&self) -> Result<Strong<dyn INativeRole>, String> {
        let mut publication = self.publication_state()?;
        match *publication {
            RolePublicationState::ConstructorComplete => {
                *publication = RolePublicationState::BinderReleased;
                Ok(self.binder.clone())
            }
            RolePublicationState::ConstructedUnpublished
            | RolePublicationState::ConstructorHooksReleased => Err(
                "Role Binder was requested before constructor LocalManager/user lifecycle attachment"
                    .to_owned(),
            ),
            RolePublicationState::BinderReleased
            | RolePublicationState::Published
            | RolePublicationState::PackageHooksReleased
            | RolePublicationState::PackageLifecycleAttached
            | RolePublicationState::PermissionControllerBinderReleased
            | RolePublicationState::PermissionControllerBinderFailed
            | RolePublicationState::Shutdown => {
                Err("Role Binder has already been released for publication".to_owned())
            }
        }
    }

    /// Records successful ServiceManager registration after [`Self::unpublished_binder`].
    pub fn publication_complete(&self) -> Result<(), String> {
        let mut publication = self.publication_state()?;
        match *publication {
            RolePublicationState::BinderReleased => {
                *publication = RolePublicationState::Published;
                Ok(())
            }
            RolePublicationState::ConstructedUnpublished
            | RolePublicationState::ConstructorHooksReleased
            | RolePublicationState::ConstructorComplete => {
                Err("Role publication completed before its Binder was released".to_owned())
            }
            RolePublicationState::Published
            | RolePublicationState::PackageHooksReleased
            | RolePublicationState::PackageLifecycleAttached
            | RolePublicationState::PermissionControllerBinderReleased
            | RolePublicationState::PermissionControllerBinderFailed
            | RolePublicationState::Shutdown => {
                Err("Role publication was completed more than once".to_owned())
            }
        }
    }

    /// Releases the Package broadcast hook once the `role` Binder registration succeeded.
    ///
    /// The host registers its all-user Package Added/Changed/Removed callback after this call,
    /// at `SYSTEM_HIGH_PRIORITY`, and feeds it only the post-commit
    /// [`RolePackageLifecycleEvent`] values. It must acknowledge the actual registration with
    /// [`Self::package_lifecycle_complete`] before delivering an event or handing Role's Binder
    /// to PermissionController. It must not use this hook for direct package-state mutations or
    /// before ServiceManager publication.
    pub fn on_start_package_lifecycle(&self) -> Result<NativeRolePackageLifecycleAdapter, String> {
        let mut publication = self.publication_state()?;
        match *publication {
            RolePublicationState::Published => {
                *publication = RolePublicationState::PackageHooksReleased;
                Ok(self.package.clone())
            }
            RolePublicationState::ConstructedUnpublished
            | RolePublicationState::ConstructorHooksReleased
            | RolePublicationState::ConstructorComplete
            | RolePublicationState::BinderReleased => Err(
                "Role Package lifecycle was requested before successful Binder publication"
                    .to_owned(),
            ),
            RolePublicationState::PackageHooksReleased
            | RolePublicationState::PackageLifecycleAttached
            | RolePublicationState::PermissionControllerBinderReleased
            | RolePublicationState::PermissionControllerBinderFailed
            | RolePublicationState::Shutdown => {
                Err("Role Package lifecycle has already been released for registration".to_owned())
            }
        }
    }

    /// Acknowledges the exact all-user Package receiver registration from [`Self::on_start_package_lifecycle`].
    ///
    /// This is the completion edge for the second half of `RoleService.onStart()`. It is kept
    /// separate from Binder publication so a partially installed receiver cannot look like a
    /// fully started Role authority to the PermissionController process.
    pub fn package_lifecycle_complete(&self) -> Result<(), String> {
        let mut publication = self.publication_state()?;
        match *publication {
            RolePublicationState::PackageHooksReleased => {
                *publication = RolePublicationState::PackageLifecycleAttached;
                Ok(())
            }
            RolePublicationState::ConstructedUnpublished
            | RolePublicationState::ConstructorHooksReleased
            | RolePublicationState::ConstructorComplete
            | RolePublicationState::BinderReleased
            | RolePublicationState::Published => Err(
                "Role Package lifecycle completed before its receiver hook was released".to_owned(),
            ),
            RolePublicationState::PackageLifecycleAttached
            | RolePublicationState::PermissionControllerBinderReleased
            | RolePublicationState::PermissionControllerBinderFailed
            | RolePublicationState::Shutdown => {
                Err("Role Package lifecycle was completed more than once".to_owned())
            }
        }
    }

    /// Releases the already-published Role Binder once for PermissionController's private
    /// per-process capability bundle.
    ///
    /// The returned Binder is the same local authority registered as `role`; this method neither
    /// creates a second Binder nor consults ServiceManager. It becomes available only after the
    /// all-user Package receiver is attached, completing `RoleService.onStart()`. Integration
    /// retains the one Strong reference in its exact five-owner source and must revalidate
    /// liveness/currentness at the final `bindApplication` receipt. A Binder death at this
    /// release point permanently closes this handoff instead of allowing a later call to make a
    /// failed authority look ready.
    pub fn permission_controller_private_binder(&self) -> Result<Strong<dyn INativeRole>, String> {
        let mut publication = self.publication_state()?;
        match *publication {
            RolePublicationState::PackageLifecycleAttached => {
                if !self.binder.as_binder().is_binder_alive() {
                    *publication = RolePublicationState::PermissionControllerBinderFailed;
                    return Err(
                        "Role Binder died before PermissionController private handoff".to_owned(),
                    );
                }
                *publication = RolePublicationState::PermissionControllerBinderReleased;
                Ok(self.binder.clone())
            }
            RolePublicationState::ConstructedUnpublished
            | RolePublicationState::ConstructorHooksReleased
            | RolePublicationState::ConstructorComplete
            | RolePublicationState::BinderReleased
            | RolePublicationState::Published
            | RolePublicationState::PackageHooksReleased => Err(
                "PermissionController Role Binder was requested before complete Role onStart lifecycle attachment"
                    .to_owned(),
            ),
            RolePublicationState::PermissionControllerBinderReleased => Err(
                "PermissionController Role Binder was already released".to_owned(),
            ),
            RolePublicationState::PermissionControllerBinderFailed => Err(
                "PermissionController Role Binder handoff previously failed after Binder death"
                    .to_owned(),
            ),
            RolePublicationState::Shutdown => Err(
                "PermissionController Role Binder was requested after Role shutdown".to_owned(),
            ),
        }
    }

    /// Stops only Role-owned callbacks and state handles during orderly system-server teardown.
    ///
    /// Android 14 `RoleService` has no independent worker thread or durable-state deletion at
    /// shutdown. This therefore unregisters Role listeners, cancels only Role's queued default
    /// grants, drops Role's in-memory per-user/controller maps, and rejects future Role Binder or
    /// lifecycle work. It deliberately does not quit Permission ForegroundThread, `android.bg`,
    /// the system-main Handler, or delete `roles.xml`.
    pub fn shutdown(&self) -> Result<(), String> {
        {
            let mut publication = self.publication_state()?;
            if *publication == RolePublicationState::Shutdown {
                return Err("Role shutdown was requested more than once".to_owned());
            }
            *publication = RolePublicationState::Shutdown;
        }
        self.service.shutdown();
        Ok(())
    }

    fn publication_state(&self) -> Result<MutexGuard<'_, RolePublicationState>, String> {
        self.publication
            .lock()
            .map_err(|_| "Role publication state lock poisoned".to_owned())
    }
}

fn user_id_from_package_uid(uid: i32) -> Result<u32, String> {
    // `UserHandle.getUserId(int)` performs Java signed integer division. Rust's signed division
    // has the same truncation-toward-zero rule, which is significant for Intent's default -1.
    let user_id = uid / PER_USER_RANGE as i32;
    u32::try_from(user_id).map_err(|_| {
        format!("Role Package broadcast UID {uid} resolved to invalid user ID {user_id}")
    })
}

fn user_id_from_signed_handle(user_id: i32) -> Result<u32, String> {
    u32::try_from(user_id).map_err(|_| format!("Role User lifecycle has invalid user ID {user_id}"))
}

fn validate_system_server_pid(service_pid: i32) -> Result<(), String> {
    if service_pid <= 0 {
        Err(format!(
            "system_server PID {service_pid} is invalid for Role service composition"
        ))
    } else {
        Ok(())
    }
}

fn ensure_device_policy_management_role_ready(
    publication: RolePublicationState,
) -> Result<(), String> {
    match publication {
        RolePublicationState::Published
        | RolePublicationState::PackageHooksReleased
        | RolePublicationState::PackageLifecycleAttached
        | RolePublicationState::PermissionControllerBinderReleased
        | RolePublicationState::PermissionControllerBinderFailed => Ok(()),
        RolePublicationState::ConstructedUnpublished
        | RolePublicationState::ConstructorHooksReleased
        | RolePublicationState::ConstructorComplete
        | RolePublicationState::BinderReleased
        | RolePublicationState::Shutdown => Err(
            "Role DevicePolicy management-role projection is unavailable before Role Binder publication"
                .to_owned(),
        ),
    }
}

fn ensure_default_home_role_ready(publication: RolePublicationState) -> Result<(), String> {
    match publication {
        RolePublicationState::Published
        | RolePublicationState::PackageHooksReleased
        | RolePublicationState::PackageLifecycleAttached
        | RolePublicationState::PermissionControllerBinderReleased
        | RolePublicationState::PermissionControllerBinderFailed => Ok(()),
        RolePublicationState::ConstructedUnpublished
        | RolePublicationState::ConstructorHooksReleased
        | RolePublicationState::ConstructorComplete
        | RolePublicationState::BinderReleased
        | RolePublicationState::Shutdown => Err(
            "Role default-HOME projection is unavailable before Role Binder publication".to_owned(),
        ),
    }
}

fn ensure_system_activity_recognizer_role_ready(
    publication: RolePublicationState,
) -> Result<(), String> {
    match publication {
        RolePublicationState::Published
        | RolePublicationState::PackageHooksReleased
        | RolePublicationState::PackageLifecycleAttached
        | RolePublicationState::PermissionControllerBinderReleased
        | RolePublicationState::PermissionControllerBinderFailed => Ok(()),
        RolePublicationState::ConstructedUnpublished
        | RolePublicationState::ConstructorHooksReleased
        | RolePublicationState::ConstructorComplete
        | RolePublicationState::BinderReleased
        | RolePublicationState::Shutdown => Err(
            "Role system activity-recognizer projection is unavailable before Role Binder publication"
                .to_owned(),
        ),
    }
}

fn ensure_user_lifecycle_ready(publication: RolePublicationState) -> Result<(), String> {
    match publication {
        RolePublicationState::ConstructorComplete
        | RolePublicationState::BinderReleased
        | RolePublicationState::Published
        | RolePublicationState::PackageHooksReleased
        | RolePublicationState::PackageLifecycleAttached
        | RolePublicationState::PermissionControllerBinderReleased
        | RolePublicationState::PermissionControllerBinderFailed => Ok(()),
        RolePublicationState::ConstructedUnpublished
        | RolePublicationState::ConstructorHooksReleased => Err(
            "Role User lifecycle event arrived before RoleManagerLocal and USER_REMOVED attachment"
                .to_owned(),
        ),
        RolePublicationState::Shutdown => {
            Err("Role User lifecycle event arrived after Role shutdown".to_owned())
        }
    }
}

fn ensure_package_lifecycle_ready(publication: RolePublicationState) -> Result<(), String> {
    match publication {
        RolePublicationState::PackageLifecycleAttached
        | RolePublicationState::PermissionControllerBinderReleased
        | RolePublicationState::PermissionControllerBinderFailed => Ok(()),
        RolePublicationState::ConstructedUnpublished
        | RolePublicationState::ConstructorHooksReleased
        | RolePublicationState::ConstructorComplete
        | RolePublicationState::BinderReleased
        | RolePublicationState::Published
        | RolePublicationState::PackageHooksReleased => Err(
            "Role Package lifecycle event arrived before all-user Package receiver attachment"
                .to_owned(),
        ),
        RolePublicationState::Shutdown => {
            Err("Role Package lifecycle event arrived after Role shutdown".to_owned())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ensure_device_policy_management_role_ready, ensure_package_lifecycle_ready,
        ensure_user_lifecycle_ready, validate_system_server_pid, RolePublicationState,
    };

    #[test]
    fn system_server_pid_must_be_positive_before_role_composition() {
        assert!(validate_system_server_pid(1).is_ok());
        assert!(validate_system_server_pid(0).is_err());
        assert!(validate_system_server_pid(-1).is_err());
    }

    #[test]
    fn device_policy_management_first_holder_fails_closed_until_role_is_published() {
        for state in [
            RolePublicationState::ConstructedUnpublished,
            RolePublicationState::ConstructorHooksReleased,
            RolePublicationState::ConstructorComplete,
            RolePublicationState::BinderReleased,
        ] {
            assert!(ensure_device_policy_management_role_ready(state).is_err());
        }
        assert!(
            ensure_device_policy_management_role_ready(RolePublicationState::Published).is_ok()
        );
        assert!(ensure_device_policy_management_role_ready(
            RolePublicationState::PackageHooksReleased
        )
        .is_ok());
        assert!(ensure_device_policy_management_role_ready(
            RolePublicationState::PermissionControllerBinderReleased
        )
        .is_ok());
        assert!(
            ensure_device_policy_management_role_ready(RolePublicationState::Shutdown).is_err()
        );
    }

    #[test]
    fn lifecycle_events_remain_closed_until_their_real_host_attachments_complete() {
        assert!(
            ensure_user_lifecycle_ready(RolePublicationState::ConstructorHooksReleased).is_err()
        );
        assert!(ensure_user_lifecycle_ready(RolePublicationState::ConstructorComplete).is_ok());
        assert!(ensure_package_lifecycle_ready(RolePublicationState::Published).is_err());
        assert!(
            ensure_package_lifecycle_ready(RolePublicationState::PackageHooksReleased).is_err()
        );
        assert!(
            ensure_package_lifecycle_ready(RolePublicationState::PackageLifecycleAttached).is_ok()
        );
        assert!(ensure_user_lifecycle_ready(RolePublicationState::Shutdown).is_err());
        assert!(ensure_package_lifecycle_ready(RolePublicationState::Shutdown).is_err());
    }
}
