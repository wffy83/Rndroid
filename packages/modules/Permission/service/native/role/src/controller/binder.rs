// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Generated Binder client and component-binding route for the Native PermissionController Role
//! endpoint.

use super::{RemoteRoleController, RemoteRoleControllerCallback, RoleControllerBindingFactory};
use binder::{BinderFeatures, Interface, SpIBinder, Strong};
use native_handler_runtime::Executor;
use crate::native_intent::ComponentName;
use native_role_controller_aidl::aidl::com::android::permissioncontroller::role::nativerolecontroller::INativeRoleController::INativeRoleController;
use native_role_controller_aidl::aidl::com::android::permissioncontroller::role::nativerolecontroller::INativeRoleControllerCallback::{
    BnNativeRoleControllerCallback, INativeRoleControllerCallback,
};
use super::native_service_connector::{
    self, platform_binder::PlatformServiceBinder, ConnectedService, ServiceBinding, ServiceConnection,
};
use std::sync::{Arc, Mutex, MutexGuard};


/// `RoleControllerService.SERVICE_INTERFACE` used for the package-constrained resolver query.
pub const ROLE_CONTROLLER_SERVICE_INTERFACE: &str = "android.app.role.RoleControllerService";

/// Exact D03 Context/ActiveServices route consumed by RoleControllerManager.
///
/// The implementation is owned by the system-server or app-process component host. It first gets
/// Package's installed PermissionController package name, then resolves only that package's
/// service for [`ROLE_CONTROLLER_SERVICE_INTERFACE`], and finally performs the matching
/// `bindServiceAsUser` / `unbindService` pair.  It must invoke connection callbacks using
/// `callback_executor`, preserve the supplied connection object's Binder identity for unbind,
/// and forward the real `IServiceConnection.connected(component, binder, dead)` states. It must
/// return an error rather than substitute a local service, a ServiceManager lookup, or a
/// successful empty binding when Package/AMS/component state is unavailable.
pub trait RoleControllerComponentRoute: Send + Sync + 'static {
    /// Creates the original ServiceConnector Context-as-user once, before any binding attempt.
    fn for_user(&self, user_id: u32) -> Result<Arc<dyn RoleControllerComponentRoute>, String>;

    /// Returns Package's current `getPermissionControllerPackageName()` result.
    fn permission_controller_package_name(&self) -> Result<String, String>;

    /// Resolves the one explicit service selected by the exact AOSP Intent query.
    ///
    /// The implementation creates an Intent with `service_interface`, constrains it with
    /// `permission_controller_package_name`, calls Package's real `resolveService`, and returns
    /// that service's `ComponentName`. It does not resolve an unconstrained action.
    fn resolve_role_controller_component(
        &self,
        service_interface: &str,
        permission_controller_package_name: &str,
    ) -> Result<ComponentName, String>;

    /// Calls the real per-user component binding route.
    ///
    /// `binding_flags` is the exact `ServiceConnector` request (including `BIND_AUTO_CREATE`) and
    /// must be forwarded unchanged to D03's `bindServiceAsUser` equivalent.
    fn bind_role_controller(
        &self,
        component: &ComponentName,
        user_id: u32,
        binding_flags: u32,
        callback_executor: Arc<dyn Executor>,
        connection: Arc<dyn RoleControllerComponentConnection>,
    ) -> Result<bool, native_handler_runtime::CallbackFailure>;

    /// Unbinds exactly the connection object passed to `bind_role_controller`.
    fn unbind_role_controller(
        &self,
        connection: Arc<dyn RoleControllerComponentConnection>,
    ) -> Result<(), native_service_connector::ServiceUnbindError>;
}

/// Raw D03 `IServiceConnection` lifecycle delivered to Role's binding adapter.
///
/// D03 calls this on the executor given to [`RoleControllerComponentRoute::bind_role_controller`]
/// after it has validated the actual component lifecycle. `endpoint` is the same raw Binder that
/// ActiveServices published; `dead` is D03's `onBindingDied` indication. A temporary disconnect
/// retains the Context binding and is therefore distinct from binding death.
pub trait RoleControllerComponentConnection: Send + Sync + 'static {
    fn on_service_connected(
        &self,
        component: &ComponentName,
        endpoint: Option<SpIBinder>,
        dead: bool,
    );

    fn on_service_disconnected(&self, component: &ComponentName);
}

/// Production implementation of RoleControllerManager's component-binding factory.
///
/// This class owns only the resolved explicit `ComponentName` and per-connector bridge objects;
/// D03 continues to own component resolution, bind records, service process death, and Binder
/// publication. `ServiceConnector` continues to own request serialization, Binder death linkage,
/// rebind, and idle unbind behavior.
pub struct NativeRoleControllerComponentBindingFactory {
    route: Arc<dyn RoleControllerComponentRoute>,
    component: Mutex<Option<ComponentName>>,
}

impl NativeRoleControllerComponentBindingFactory {
    pub fn new(route: Arc<dyn RoleControllerComponentRoute>) -> Self {
        Self {
            route,
            component: Mutex::new(None),
        }
    }

    fn initialized_component(&self) -> Result<ComponentName, String> {
        lock_unpoisoned(&self.component).clone().ok_or_else(|| {
            "RoleController component was not resolved before per-user binding".to_owned()
        })
    }
}

impl RoleControllerBindingFactory for NativeRoleControllerComponentBindingFactory {
    fn initialize_remote_service_component_name(&self) -> Result<(), String> {
        let permission_controller_package_name = self.route.permission_controller_package_name()?;
        if permission_controller_package_name.is_empty() {
            return Err("Package returned an empty PermissionController package name".to_owned());
        }
        let component = self.route.resolve_role_controller_component(
            ROLE_CONTROLLER_SERVICE_INTERFACE,
            &permission_controller_package_name,
        )?;
        if component.package_name().is_empty() || component.class_name().is_empty() {
            return Err(
                "PermissionController RoleController resolver returned an empty component"
                    .to_owned(),
            );
        }
        if component.package_name() != permission_controller_package_name {
            return Err(format!(
                "PermissionController RoleController resolver returned component {component} outside Package's PermissionController package {permission_controller_package_name}"
            ));
        }
        let mut stored = lock_unpoisoned(&self.component);
        match stored.as_ref() {
            Some(previous) if previous == &component => Ok(()),
            Some(previous) => Err(format!(
                "PermissionController RoleController component changed after initialization: {previous} -> {component}"
            )),
            None => {
                *stored = Some(component);
                Ok(())
            }
        }
    }

    fn binding_for_user(
        &self,
        user_id: u32,
    ) -> Result<Arc<dyn ServiceBinding<dyn RemoteRoleController>>, String> {
        Ok(Arc::new(NativeRoleControllerServiceBinding {
            route: self.route.for_user(user_id)?,
            component: self.initialized_component()?,
            user_id,
            state: Mutex::new(RoleControllerServiceBindingState::default()),
        }))
    }
}

#[derive(Default)]
struct RoleControllerServiceBindingState {
    connection: Option<Arc<RoleControllerServiceBindingConnection>>,
}

/// One `ServiceConnector` binding backend for one Android user.
struct NativeRoleControllerServiceBinding {
    route: Arc<dyn RoleControllerComponentRoute>,
    component: ComponentName,
    user_id: u32,
    state: Mutex<RoleControllerServiceBindingState>,
}

impl ServiceBinding<dyn RemoteRoleController> for NativeRoleControllerServiceBinding {
    fn bind(&self, binding_flags: u32, callback_executor: Arc<dyn Executor>,
        connection: Arc<dyn ServiceConnection<dyn RemoteRoleController>>) -> Result<bool, native_handler_runtime::CallbackFailure> {
        // This is only a typed callback projection of ServiceConnector.this. Its identity
        // survives false/exceptional binds and unbind/rebind; LoadedApk owns registration.
        let route_connection = {
            let mut state = lock_unpoisoned(&self.state);
            if let Some(current) = state.connection.as_ref() {
                current.clone()
            } else {
                let current = Arc::new(RoleControllerServiceBindingConnection {
                    connector_connection: connection,
                });
                state.connection = Some(current.clone());
                current
            }
        };
        self.route.bind_role_controller(&self.component, self.user_id, binding_flags,
            callback_executor, route_connection)
    }

    fn unbind(&self) -> Result<(), native_service_connector::ServiceUnbindError> {
        let connection = lock_unpoisoned(&self.state).connection.clone()
            .ok_or_else(|| native_service_connector::ServiceUnbindError::IllegalArgument(
                "ServiceConnection not registered".to_owned()))?;
        self.route.unbind_role_controller(connection)
    }
}

struct RoleControllerServiceBindingConnection {
    connector_connection: Arc<dyn ServiceConnection<dyn RemoteRoleController>>,
}

impl RoleControllerServiceBindingConnection {
    fn binding_died(&self) {
        self.connector_connection.on_binding_died();
    }
}

impl RoleControllerComponentConnection for RoleControllerServiceBindingConnection {
    fn on_service_connected(
        &self,
        _component: &ComponentName,
        endpoint: Option<SpIBinder>,
        dead: bool,
    ) {
        if dead {
            self.binding_died();
            return;
        }
        let Some(endpoint) = endpoint else {
            // LoadedApk.ServiceDispatcher maps `connected(..., null, false)` to
            // ServiceConnection.onNullBinding(). ServiceConnector.Impl does not override that
            // callback, so its binding and queued work remain pending (tracked requests can still
            // hit their normal request timeout).
            return;
        };
        let controller = match endpoint
            .clone()
            .into_interface::<dyn INativeRoleController>()
        {
            Ok(controller) => controller,
            Err(_) => {
                self.binding_died();
                return;
            }
        };
        let interface: Arc<dyn RemoteRoleController> =
            Arc::new(BinderRemoteRoleController::new(controller));
        self.connector_connection
            .on_service_connected(ConnectedService {
                interface,
                binder: Arc::new(PlatformServiceBinder::new(endpoint)),
            });
    }

    fn on_service_disconnected(&self, _component: &ComponentName) {
        self.connector_connection.on_service_disconnected();
    }
}

pub struct BinderRemoteRoleController {
    remote: Strong<dyn INativeRoleController>,
}

impl BinderRemoteRoleController {
    pub fn new(remote: Strong<dyn INativeRoleController>) -> Self {
        Self { remote }
    }
}

struct BinderCallback {
    callback: Mutex<Option<Arc<dyn RemoteRoleControllerCallback>>>,
}

impl Interface for BinderCallback {}

impl INativeRoleControllerCallback for BinderCallback {
    fn r#onResult(&self, successful: bool) -> binder::Result<()> {
        if let Some(callback) = lock_unpoisoned(&self.callback).take() {
            callback.complete(successful);
        }
        Ok(())
    }
}

impl RemoteRoleController for BinderRemoteRoleController {
    fn grant_default_roles(
        &self,
        callback: Arc<dyn RemoteRoleControllerCallback>,
    ) -> Result<(), String> {
        let callback = binder_callback(callback);
        self.remote
            .r#grantDefaultRoles(&callback)
            .map_err(|error| format!("RoleController grantDefaultRoles failed: {error:?}"))
    }

    fn add_role_holder(
        &self,
        role_name: &str,
        package_name: &str,
        flags: i32,
        callback: Arc<dyn RemoteRoleControllerCallback>,
    ) -> Result<(), String> {
        let callback = binder_callback(callback);
        self.remote
            .r#onAddRoleHolder(role_name, package_name, flags, &callback)
            .map_err(|error| format!("RoleController onAddRoleHolder failed: {error:?}"))
    }

    fn remove_role_holder(
        &self,
        role_name: &str,
        package_name: &str,
        flags: i32,
        callback: Arc<dyn RemoteRoleControllerCallback>,
    ) -> Result<(), String> {
        let callback = binder_callback(callback);
        self.remote
            .r#onRemoveRoleHolder(role_name, package_name, flags, &callback)
            .map_err(|error| format!("RoleController onRemoveRoleHolder failed: {error:?}"))
    }

    fn clear_role_holders(
        &self,
        role_name: &str,
        flags: i32,
        callback: Arc<dyn RemoteRoleControllerCallback>,
    ) -> Result<(), String> {
        let callback = binder_callback(callback);
        self.remote
            .r#onClearRoleHolders(role_name, flags, &callback)
            .map_err(|error| format!("RoleController onClearRoleHolders failed: {error:?}"))
    }

    fn is_application_visible_for_role(
        &self,
        role_name: &str,
        package_name: &str,
        callback: Arc<dyn RemoteRoleControllerCallback>,
    ) -> Result<(), String> {
        let callback = binder_callback(callback);
        self.remote
            .r#isApplicationVisibleForRole(role_name, package_name, &callback)
            .map_err(|error| {
                format!("RoleController isApplicationVisibleForRole failed: {error:?}")
            })
    }

    fn is_role_visible(
        &self,
        role_name: &str,
        callback: Arc<dyn RemoteRoleControllerCallback>,
    ) -> Result<(), String> {
        let callback = binder_callback(callback);
        self.remote
            .r#isRoleVisible(role_name, &callback)
            .map_err(|error| format!("RoleController isRoleVisible failed: {error:?}"))
    }
}

fn binder_callback(
    callback: Arc<dyn RemoteRoleControllerCallback>,
) -> Strong<dyn INativeRoleControllerCallback> {
    BnNativeRoleControllerCallback::new_binder(
        BinderCallback {
            callback: Mutex::new(Some(callback)),
        },
        BinderFeatures::default(),
    )
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}
