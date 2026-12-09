// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The one production composition for `Context.RESTRICTIONS_SERVICE`.
//!
//! `RestrictionsManagerService` owns no durable record and no Handler/Looper in AOSP. User owns
//! per-package application-restrictions XML, DevicePolicy owns provider/policy persistence,
//! Package owns package identity and resolution, and ActivityManager owns asynchronous broadcast
//! delivery. This module only captures the same construction-time owner handles as the Java
//! service and provides its one real late `Context -> AMS` route. It creates no replacement
//! state, callback registry, executor, or thread.

use super::NativeRestrictionsService;
use binder::Strong;
use native_restrictions_activity_manager_consumer::ActivityManagerRestrictionsBroadcastSource;
use native_restrictions_service_aidl::aidl::com::android::server::restrictions::nativerestrictions::INativeRestrictions::INativeRestrictions;
use native_restrictions_state::{
    RestrictionsAuthority, RestrictionsBroadcast, RestrictionsBroadcastSource,
    RestrictionsDevicePolicyBindings, RestrictionsPackageSource, RestrictionsUserSource,
};
use std::sync::{Arc, Mutex, MutexGuard};

/// The one owner-local route used by both User's committed app-restrictions notifications and
/// RestrictionsManagerService's request/response sends.
///
/// Java holds a `Context`, whose ActivityManager route already exists before both DevicePolicy
/// recovery and `StartRestrictionManager`. The host therefore creates this route early, attaches
/// its same instance to User before any DevicePolicy/User application-restrictions mutation, and
/// attaches the real AMS queue before either recovery or Restrictions Binder publication. This is
/// an owner-topology prerequisite, not an ActivityManager `mProcessesReady`/delivery-readiness
/// gate: the real queue retains its own later process-delivery behavior.
pub struct NativeRestrictionsBroadcastRoute {
    activity_manager: Mutex<Option<Arc<ActivityManagerRestrictionsBroadcastSource>>>,
}

impl Default for NativeRestrictionsBroadcastRoute {
    fn default() -> Self {
        Self::new()
    }
}

impl NativeRestrictionsBroadcastRoute {
    /// Creates the unbound, owner-specific `Context.sendBroadcastAsUser` route.
    pub fn new() -> Self {
        Self {
            activity_manager: Mutex::new(None),
        }
    }

    /// Installs the one already-composed real AMS broadcast consumer.
    ///
    /// The source wraps `BroadcastQueueAuthority`, whose constructor already receives the real
    /// Package, User, Permission/AppOps, process, component, and application-thread owners.
    /// This method deliberately has no generic callback or fallback source parameter.
    pub fn attach_activity_manager(
        &self,
        source: Arc<ActivityManagerRestrictionsBroadcastSource>,
    ) -> Result<(), String> {
        let mut slot = self.activity_manager_state()?;
        if slot.is_some() {
            return Err("Restrictions ActivityManager broadcast route is already attached".into());
        }
        *slot = Some(source);
        Ok(())
    }

    /// Ensures the actual D03 broadcast authority is installed before a production owner can
    /// recover persistent application restrictions or expose the Restrictions Binder.
    ///
    /// This deliberately asks only whether the one real queue is wired. It neither observes nor
    /// waits for `mProcessesReady`, receivers, application threads, or any later AMS condition.
    pub fn ensure_delivery_attached(&self) -> Result<(), String> {
        self.activity_manager().map(|_| ())
    }

    fn activity_manager(&self) -> Result<Arc<ActivityManagerRestrictionsBroadcastSource>, String> {
        self.activity_manager_state()?.clone().ok_or_else(|| {
            "Restrictions broadcast route is not attached to ActivityManager".to_owned()
        })
    }

    fn activity_manager_state(
        &self,
    ) -> Result<MutexGuard<'_, Option<Arc<ActivityManagerRestrictionsBroadcastSource>>>, String>
    {
        self.activity_manager
            .lock()
            .map_err(|_| "Restrictions ActivityManager broadcast route lock poisoned".to_owned())
    }
}

impl RestrictionsBroadcastSource for NativeRestrictionsBroadcastRoute {
    fn enqueue_restrictions_broadcast(
        &self,
        broadcast: RestrictionsBroadcast,
    ) -> Result<(), String> {
        // Clone the one endpoint under this short topology lock, then release it before crossing
        // into AMS. No Restrictions lock can span Package/User/Permission/AppOps or application
        // receiver work performed by the real broadcast queue.
        let activity_manager = self.activity_manager()?;
        activity_manager.enqueue_restrictions_broadcast(broadcast)
    }
}

/// Recovered owner handles captured when the API-34 Restrictions service is constructed.
///
/// `user` is the already-published User Binder/authority snapshot (`mUm`); `device_policy`
/// contains the independent `mDpm` and `mDpmInternal` snapshots; `package` is the live Package
/// query used only by request/local-approval calls; and `broadcast_route` is the already-wired
/// Context-to-AMS path. Permission/AppOps are intentionally not a second Restrictions dependency:
/// their receiver and delivery checks stay in the one ActivityManager broadcast queue.
pub struct NativeRestrictionsSystemServerDependencies {
    pub user: Arc<dyn RestrictionsUserSource>,
    pub device_policy: RestrictionsDevicePolicyBindings,
    pub package: Arc<dyn RestrictionsPackageSource>,
    pub broadcast_route: Arc<NativeRestrictionsBroadcastRoute>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum RestrictionsPublicationState {
    Unpublished,
    BinderReleased,
    Published,
}

/// The sole API-34 Restrictions service composition.
///
/// The host must use the following AOSP construction order:
///
/// 1. Recover and publish User, then capture its real app-restrictions authority.
/// 2. Create one [`NativeRestrictionsBroadcastRoute`] and attach that same route to User before
///    any owner can commit an application-restrictions mutation.
/// 3. After the real Package, Permission, and AppOps owner state required by D03 is available,
///    compose the real AMS BroadcastQueue and attach its
///    [`ActivityManagerRestrictionsBroadcastSource`] to the route. The queue itself preserves
///    Android's later `mProcessesReady` behavior; this step does not wait for it.
/// 4. Recover/publish DevicePolicy. Its pre-publication replay may commit User application
///    restrictions, so it must already have the same real broadcast route.
/// 5. Capture DevicePolicy's separate Binder and LocalService results, then compose and register
///    this Binder as `restrictions` at `StartRestrictionManager`.
///
/// Package is deliberately not a startup readiness gate: Java obtains it during a request. AMS
/// process readiness is not one either. The already-constructed AMS broadcast authority is,
/// however, a required construction edge: it is the only `Context.sendBroadcastAsUser` consumer
/// available to User and DevicePolicy recovery before this Binder can be published.
#[must_use = "the host must publish the Restrictions Binder and complete its publication phase"]
pub struct NativeRestrictionsSystemServerComposition {
    binder: Strong<dyn INativeRestrictions>,
    publication: Mutex<RestrictionsPublicationState>,
}

impl NativeRestrictionsSystemServerComposition {
    /// Creates the only unpublished Binder endpoint.
    ///
    /// This mirrors `RestrictionsManagerImpl(Context)`: all construction-time service handles
    /// are captured now and Package remains a live query. The actual AMS broadcast route must
    /// already be installed, because AOSP has constructed ActivityManager before DevicePolicy
    /// recovery and `StartRestrictionManager`. This is not a process-ready preflight. A missing
    /// normal-product owner is never converted to an apparent successful low-level-factory
    /// configuration.
    pub fn compose_for_system_server(
        dependencies: NativeRestrictionsSystemServerDependencies,
    ) -> Result<Self, String> {
        let NativeRestrictionsSystemServerDependencies {
            user,
            device_policy,
            package,
            broadcast_route,
        } = dependencies;
        // `AbsentForLowLevelFactoryTest` preserves a Java test-only construction shape inside
        // the state authority, but is never a valid product topology.  Check it before the
        // Binder exists so an omitted real DevicePolicy projection cannot publish a service that
        // merely reports no provider or silently drops requests/responses.
        device_policy.ensure_manager_attached_for_production()?;

        // `user` and `package` are intentionally non-optional typed inputs: their concrete
        // adapters must be composed by the system-server host from the one User and Package
        // authorities, rather than being replaced here with owner-local state.  AMS is attached
        // later than those owners, so it has the separate explicit readiness gate below.
        broadcast_route.ensure_delivery_attached()?;
        let broadcast_source: Arc<dyn RestrictionsBroadcastSource> = broadcast_route;
        let authority = Arc::new(RestrictionsAuthority::new(
            user,
            device_policy,
            package,
            broadcast_source,
        ));
        let binder = NativeRestrictionsService::new(authority).into_binder();
        Ok(Self {
            binder,
            publication: Mutex::new(RestrictionsPublicationState::Unpublished),
        })
    }

    /// Returns the Binder for the one ServiceManager registration as `restrictions`.
    ///
    /// This one-way handoff matches `SystemService.publishBinderService`; it intentionally does
    /// not wait for AMS's later process-ready phase.
    pub fn unpublished_binder(&self) -> Result<Strong<dyn INativeRestrictions>, String> {
        let mut state = self.publication_state()?;
        match *state {
            RestrictionsPublicationState::Unpublished => {
                *state = RestrictionsPublicationState::BinderReleased;
                Ok(self.binder.clone())
            }
            RestrictionsPublicationState::BinderReleased
            | RestrictionsPublicationState::Published => {
                Err("Restrictions Binder has already been released for publication".to_owned())
            }
        }
    }

    /// Records successful ServiceManager registration. Restrictions has no later `systemReady`
    /// callback or worker to start; requests remain synchronous on the Binder thread until they
    /// enter the existing ActivityManager queue.
    pub fn publication_complete(&self) -> Result<(), String> {
        let mut state = self.publication_state()?;
        match *state {
            RestrictionsPublicationState::BinderReleased => {
                *state = RestrictionsPublicationState::Published;
                Ok(())
            }
            RestrictionsPublicationState::Unpublished => {
                Err("Restrictions publication completed before its Binder was released".to_owned())
            }
            RestrictionsPublicationState::Published => {
                Err("Restrictions publication was completed more than once".to_owned())
            }
        }
    }

    fn publication_state(&self) -> Result<MutexGuard<'_, RestrictionsPublicationState>, String> {
        self.publication
            .lock()
            .map_err(|_| "Restrictions publication state lock poisoned".to_owned())
    }
}
