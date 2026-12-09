// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Unpublished system_server composition and real-owner injection boundaries.

use super::binder_service::{
    DataLoaderPackageResolverSlot, DataLoaderPublication, NativeDataLoaderManagerService,
};
use super::runtime::NativeDataLoaderRuntime;
use super::DATA_LOADER_MANAGER_SERVICE_NAME;
use binder::{SpIBinder, Strong};
use native_data_loader_aidl::aidl::android::content::pm::IDataLoaderManager::IDataLoaderManager;
use std::sync::{Arc, Mutex, MutexGuard};

/// Exact package/class value semantics of Android `ComponentName` needed by this owner.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct DataLoaderComponentName {
    pub package_name: String,
    pub class_name: String,
}

impl DataLoaderComponentName {
    pub fn flatten(&self) -> String {
        format!("{}/{}", self.package_name, self.class_name)
    }
}

/// Binder identity captured for Package's visibility and cross-user service resolution.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DataLoaderPackageCaller {
    pub uid: i32,
    pub pid: i32,
    pub user_id: i32,
}

/// Package owner query corresponding to explicit ACTION_LOAD_DATA service resolution.
pub trait DataLoaderPackageResolver: Send + Sync {
    /// Resolve the requested explicit component for `android.intent.action.LOAD_DATA` as the
    /// captured calling user. Every invocation must enter Package's live component resolver:
    /// callers use this once before accepting the Binder request and again on the
    /// DataLoaderManager Handler immediately before the real service bind. No enabled,
    /// direct-boot, instant-app, visibility, exported or permission decision may be cached in
    /// this adapter. This owner consumes only Package's first returned component.
    fn resolve_data_loader_service(
        &self,
        requested: &DataLoaderComponentName,
        caller: DataLoaderPackageCaller,
    ) -> Result<Option<DataLoaderComponentName>, String>;
}

/// Exact D03 ActiveServices bind request. `auto_create` is always true in production.
///
/// `component` is only the ephemeral name returned by Package. It is not an authorization token:
/// D03 must resolve it again through the normal ActiveServices path at bind time.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DataLoaderServiceBindRequest {
    pub connection_id: u64,
    pub component: DataLoaderComponentName,
    pub user_id: i32,
    pub auto_create: bool,
}

/// ServiceConnection callbacks D03 delivers through the supplied DataLoaderManager Handler.
pub trait DataLoaderServiceBindingCallbacks: Send + Sync {
    fn on_service_connected(
        self: Arc<Self>,
        component: DataLoaderComponentName,
        endpoint: SpIBinder,
    );
    fn on_service_disconnected(self: Arc<Self>, component: DataLoaderComponentName);
    fn on_binding_died(self: Arc<Self>, component: DataLoaderComponentName);
    fn on_null_binding(self: Arc<Self>, component: DataLoaderComponentName);
}

/// Narrow in-process injection from D03's real ActiveServices authority.
pub trait DataLoaderServiceBindingEffects: Send + Sync {
    /// Implements `bindServiceAsUser(..., BIND_AUTO_CREATE, handler, UserHandle.of(userId))`.
    /// The call must originate as system_server (`uid=SYSTEM_UID`, package `android`) after
    /// clearing any Binder identity inherited by the Handler thread, and must use the ordinary
    /// ActiveServices resolver. That resolver performs the current user/running/direct-boot,
    /// component enabled, instant-app/visibility, exported, permission and AppOps checks before
    /// creating its ServiceRecord/ConnectionRecord. A previously resolved component is never a
    /// substitute for these bind-time checks.
    ///
    /// D03 retains `callbacks` for the lifetime of `connection_id` and must preserve its normal
    /// ServiceRecord/connection/process/death state; it must not directly instantiate an app.
    fn bind_data_loader_service(
        &self,
        request: DataLoaderServiceBindRequest,
        callbacks: Arc<dyn DataLoaderServiceBindingCallbacks>,
    ) -> Result<bool, String>;

    /// Implements Context.unbindService for the identical connection object.
    fn unbind_data_loader_service(&self, connection_id: u64) -> Result<(), String>;
}

/// Existing system_server Slog edge. Diagnostics never alter the state machine.
pub trait DataLoaderDiagnostics: Send + Sync {
    fn info(&self, message: &str);
    fn error(&self, message: &str);
}

/// Mandatory D02 dependencies. Package and D03 attach at their real startup edges.
pub struct NativeDataLoaderManagerSystemServerDependencies {
    pub diagnostics: Arc<dyn DataLoaderDiagnostics>,
}

#[derive(Default)]
struct LifecycleState {
    d03_attached: bool,
    package_attached: bool,
    binder_released: bool,
    published: bool,
    shutdown: bool,
}

#[derive(Default)]
struct DataLoaderLifecycle {
    state: Mutex<LifecycleState>,
}

impl DataLoaderLifecycle {
    fn mark_d03_attached(&self) -> Result<(), String> {
        let mut state = self.lock()?;
        if state.shutdown {
            return Err("DataLoaderManager shutdown has begun".to_owned());
        }
        if state.d03_attached {
            return Err("DataLoaderManager D03 edge was attached more than once".to_owned());
        }
        state.d03_attached = true;
        Ok(())
    }

    fn release_binder(&self) -> Result<(), String> {
        let mut state = self.lock()?;
        if state.shutdown {
            return Err("DataLoaderManager shutdown has begun".to_owned());
        }
        if state.binder_released {
            return Err("DataLoaderManager Binder was released more than once".to_owned());
        }
        state.binder_released = true;
        Ok(())
    }

    fn mark_published(&self) -> Result<(), String> {
        let mut state = self.lock()?;
        if state.shutdown {
            return Err("DataLoaderManager shutdown has begun".to_owned());
        }
        if !state.binder_released {
            return Err("DataLoaderManager publication preceded Binder release".to_owned());
        }
        if state.published {
            return Err("DataLoaderManager publication was marked more than once".to_owned());
        }
        state.published = true;
        Ok(())
    }

    fn begin_shutdown(&self) -> Result<bool, String> {
        let mut state = self.lock()?;
        if state.shutdown {
            return Ok(false);
        }
        state.shutdown = true;
        Ok(true)
    }

    fn attach_package_resolver(
        &self,
        slot: &DataLoaderPackageResolverSlot,
        package: Arc<dyn DataLoaderPackageResolver>,
    ) -> Result<(), String> {
        let mut state = self.lock()?;
        if state.shutdown {
            return Err("DataLoaderManager shutdown has begun".to_owned());
        }
        if !state.published {
            return Err(
                "DataLoaderManager Package attachment preceded Binder publication".to_owned(),
            );
        }
        if state.package_attached {
            return Err(
                "DataLoaderManager Package resolver was attached more than once".to_owned(),
            );
        }
        slot.attach(package)?;
        state.package_attached = true;
        Ok(())
    }

    fn lock(&self) -> Result<MutexGuard<'_, LifecycleState>, String> {
        self.state
            .lock()
            .map_err(|_| "DataLoaderManager lifecycle lock is poisoned".to_owned())
    }
}

impl DataLoaderPublication for DataLoaderLifecycle {
    fn require_published(&self) -> Result<(), String> {
        let state = self.lock()?;
        if state.shutdown {
            return Err("DataLoaderManager shutdown has begun".to_owned());
        }
        if !state.published {
            return Err("DataLoaderManager Binder is not published".to_owned());
        }
        Ok(())
    }
}

/// Complete but unregistered DataLoaderManager authority.
///
/// API 34 constructs the HandlerThread and publishes this Binder before PackageManager starts.
/// The real Package resolver and D03 ActiveServices route are independent, write-once owner
/// edges: the host may attach ActiveServices as soon as it exists or later after publication, and
/// attaches Package after PMS is live. A Binder request before either edge is attached fails
/// closed in the Binder service before it allocates a connection generation.
#[must_use = "the host must publish, attach D03 and Package at their real startup edges, and retain the owner"]
pub struct UnpublishedNativeDataLoaderManagerService {
    binder: Strong<dyn IDataLoaderManager>,
    runtime: Arc<NativeDataLoaderRuntime>,
    package: Arc<DataLoaderPackageResolverSlot>,
    lifecycle: Arc<DataLoaderLifecycle>,
}

impl UnpublishedNativeDataLoaderManagerService {
    pub fn service_name() -> &'static str {
        DATA_LOADER_MANAGER_SERVICE_NAME
    }

    /// Injects the one real ActiveServices edge exactly once.
    ///
    /// This may occur before or after Binder publication. It is deliberately not publication
    /// readiness: API 34 publishes `dataloader_manager` from `onStart`, while the normal
    /// ActiveServices bind path is used only by a later bind request.
    pub fn attach_active_services(
        &self,
        bindings: Arc<dyn DataLoaderServiceBindingEffects>,
    ) -> Result<(), String> {
        self.lifecycle.mark_d03_attached()?;
        self.runtime.attach_bindings(bindings)
    }

    /// Attaches Package's live ACTION_LOAD_DATA resolver after PMS construction.
    ///
    /// API 34 publishes DataLoaderManager before starting PackageManager. Requests therefore
    /// fail closed until this one-shot edge is attached; no placeholder Package authority exists.
    pub fn attach_package_resolver(
        &self,
        package: Arc<dyn DataLoaderPackageResolver>,
    ) -> Result<(), String> {
        self.lifecycle
            .attach_package_resolver(&self.package, package)
    }

    pub fn release_binder_for_publication(&self) -> Result<Strong<dyn IDataLoaderManager>, String> {
        self.lifecycle.release_binder()?;
        Ok(self.binder.clone())
    }

    pub fn mark_published(&self) -> Result<(), String> {
        self.lifecycle.mark_published()
    }

    pub fn handler_thread_name(&self) -> &'static str {
        self.runtime.handler_thread_name()
    }

    pub fn shutdown(&self) -> Result<(), String> {
        if self.lifecycle.begin_shutdown()? {
            let result = self.runtime.shutdown();
            self.package.clear();
            result
        } else {
            Ok(())
        }
    }
}

/// Creates exactly HandlerThread("DataLoaderManager", THREAD_PRIORITY_DEFAULT) and no service is
/// published. The host may publish its one Binder immediately; D03 and Package attach later at
/// their real owner startup edges.
pub fn compose_native_data_loader_manager(
    dependencies: NativeDataLoaderManagerSystemServerDependencies,
) -> Result<UnpublishedNativeDataLoaderManagerService, String> {
    let runtime = Arc::new(NativeDataLoaderRuntime::new(dependencies.diagnostics)?);
    let lifecycle = Arc::new(DataLoaderLifecycle::default());
    let package = Arc::new(DataLoaderPackageResolverSlot::new());
    let publication: Arc<dyn DataLoaderPublication> = lifecycle.clone();
    let binder = NativeDataLoaderManagerService::new(runtime.clone(), package.clone(), publication)
        .into_binder();
    Ok(UnpublishedNativeDataLoaderManagerService {
        binder,
        runtime,
        package,
        lifecycle,
    })
}

#[cfg(test)]
mod tests {
    use super::{DataLoaderLifecycle, DataLoaderPackageResolverSlot, DataLoaderPublication};
    use super::super::system_server::{
        DataLoaderComponentName, DataLoaderPackageCaller, DataLoaderPackageResolver,
    };
    use std::sync::Arc;

    struct TestPackageResolver;

    impl DataLoaderPackageResolver for TestPackageResolver {
        fn resolve_data_loader_service(
            &self,
            _requested: &DataLoaderComponentName,
            _caller: DataLoaderPackageCaller,
        ) -> Result<Option<DataLoaderComponentName>, String> {
            Ok(None)
        }
    }

    #[test]
    fn binder_publication_does_not_wait_for_active_services_attachment() {
        let lifecycle = DataLoaderLifecycle::default();

        lifecycle.release_binder().unwrap();
        lifecycle.mark_published().unwrap();
        lifecycle.require_published().unwrap();
        lifecycle.mark_d03_attached().unwrap();
        assert!(lifecycle.mark_d03_attached().is_err());
    }

    #[test]
    fn active_services_can_attach_before_or_after_publication() {
        let early = DataLoaderLifecycle::default();
        early.mark_d03_attached().unwrap();
        early.release_binder().unwrap();
        early.mark_published().unwrap();

        let late = DataLoaderLifecycle::default();
        late.release_binder().unwrap();
        late.mark_published().unwrap();
        late.mark_d03_attached().unwrap();
    }

    #[test]
    fn package_resolver_remains_a_post_publication_one_shot_edge() {
        let lifecycle = DataLoaderLifecycle::default();
        let slot = DataLoaderPackageResolverSlot::new();

        assert!(lifecycle
            .attach_package_resolver(&slot, Arc::new(TestPackageResolver))
            .is_err());
        lifecycle.release_binder().unwrap();
        lifecycle.mark_published().unwrap();
        lifecycle
            .attach_package_resolver(&slot, Arc::new(TestPackageResolver))
            .unwrap();
        assert!(lifecycle
            .attach_package_resolver(&slot, Arc::new(TestPackageResolver))
            .is_err());
    }
}
