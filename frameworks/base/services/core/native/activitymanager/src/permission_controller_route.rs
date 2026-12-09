// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PermissionController's system-server Context adapter. LoadedApk owns all registration state.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::SpIBinder;
use native_framework::native_activity_thread_runtime::{ContextBindError, ContextUnbindError};
use native_framework::native_handler_runtime::CallbackFailure;
use crate::native_permission_controller_one_time::controller_manager::ServiceUnbindError;
use native_framework::native_activity_thread_runtime::{
    BindServiceRequest, NativeApplicationContext, NativeServiceConnection,
    NativeServiceConnectionCallbacks, NativeSystemActivityThread,
};
use native_framework::native_async_task_executor::Executor;
use native_framework::native_intent::{ComponentName, Intent};
use crate::native_permission_controller_one_time::controller_manager::{
    OneTimePermissionControllerComponentConnection, OneTimePermissionControllerComponentRoute, PERMISSION_CONTROLLER_SERVICE_INTERFACE,
};
use std::sync::{Arc, Mutex, MutexGuard};

/// Each ServiceConnector gets its original derived Context, not a second binding registry.
pub struct NativePermissionControllerActiveServicesRoute {
    thread: Arc<NativeSystemActivityThread>,
    context: NativeApplicationContext,
    // Only the Rust callback projection is retained here. Binding state, callback Binder,
    // flags and forget/death handling reside in the Context's shared LoadedApk.
    connection: Mutex<Option<(Arc<dyn OneTimePermissionControllerComponentConnection>, NativeServiceConnection)>>,
}

impl NativePermissionControllerActiveServicesRoute {
    /// Retains the process's actual System Context; each connector derives its user Context.
    pub fn new(thread: Arc<NativeSystemActivityThread>)
        -> Result<Self, String> {
        Ok(Self { context: thread.application_context(), thread,
            connection: Mutex::new(None) })
    }

    fn native_connection(&self, connection: Arc<dyn OneTimePermissionControllerComponentConnection>)
        -> Result<NativeServiceConnection, String> {
        let mut slot = lock_unpoisoned(&self.connection);
        if let Some((original, native)) = slot.as_ref() {
            if !std::ptr::eq(Arc::as_ptr(original).cast::<()>(),
                Arc::as_ptr(&connection).cast::<()>()) {
                return Err("ServiceConnector callback projection changed identity".to_owned());
            }
            return Ok(native.clone());
        }
        let native = NativeServiceConnection::new(Arc::new(
            PermissionControllerServiceConnectionCallbacks { connection: connection.clone() }));
        *slot = Some((connection, native.clone()));
        Ok(native)
    }
}

impl OneTimePermissionControllerComponentRoute for NativePermissionControllerActiveServicesRoute {
    fn for_user(&self, user_id: u32) -> Result<Arc<dyn OneTimePermissionControllerComponentRoute>, String> {
        i32::try_from(user_id).map_err(|_| "Android user ID exceeds int range".to_owned())?;
        Ok(Arc::new(Self { thread: self.thread.clone(),
            context: self.context.create_system_context_as_user(user_id),
            connection: Mutex::new(None) }))
    }

    fn permission_controller_package_name(&self) -> Result<String, String> {
        self.context.package_manager().map_err(|error| error.to_string())?
            .ok_or_else(|| "PermissionController Context has no PackageManager".to_owned())?
            .permission_controller_package_name().map_err(|error| error.to_string())
    }

    fn resolve_permission_controller_component(&self, service_interface: &str,
        permission_controller_package_name: &str, user_id: u32) -> Result<ComponentName, String> {
        // PermissionControllerManager.resolveService uses the original Context PM path;
        // PMS supplies its live User direct-boot defaults before querying the resolver.
        let package = permission_controller_package_name.to_utf16_vec();
        let component = self.context.package_manager().map_err(|error| error.to_string())?
            .ok_or_else(|| "PermissionController Context has no PackageManager".to_owned())?
            .system_service_components(service_interface, Some(&package), user_id as i32)
            .map_err(|error| error.to_string())?
            .into_iter().next().ok_or_else(|| format!(
                "Package found no {service_interface:?} service in PermissionController {permission_controller_package_name:?} for user {user_id}"))?;
        Ok(ComponentName::new(component.packageName, component.className))
    }

    fn bind_permission_controller(&self, component: &ComponentName, user_id: u32,
        binding_flags: u32, callback_executor: Arc<dyn Executor>,
        connection: Arc<dyn OneTimePermissionControllerComponentConnection>) -> Result<bool, CallbackFailure> {
        let connection = self.native_connection(connection)
            .map_err(|error| ContextBindError::Local(error).into_callback_failure())?;
        let mut intent = Intent::with_action(PERMISSION_CONTROLLER_SERVICE_INTERFACE);
        intent.component = Some(component.clone());
        self.thread.bind_service_with_executor(&self.context, callback_executor, &connection,
            BindServiceRequest { intent, user_id: i32::try_from(user_id)
                .map_err(|_| ContextBindError::Local("Android user ID exceeds int range".to_owned())
                    .into_callback_failure())?,
                flags: u64::from(binding_flags), instance_name: None })
            .map_err(ContextBindError::into_callback_failure)
    }

    fn unbind_permission_controller(&self, connection: Arc<dyn OneTimePermissionControllerComponentConnection>)
        -> Result<(), ServiceUnbindError> {
        let connection = self.native_connection(connection).map_err(|error|
            ServiceUnbindError::Failed(ContextBindError::Local(error).into_callback_failure()))?;
        self.thread.unbind_service_from_context(&self.context, &connection)
            .map_err(|error| match error {
                ContextUnbindError::IllegalArgument(message) => ServiceUnbindError::IllegalArgument(message),
                error @ ContextUnbindError::Binder(_) =>
                    ServiceUnbindError::Failed(error.into_callback_failure()),
            })
    }
}

struct PermissionControllerServiceConnectionCallbacks {
    connection: Arc<dyn OneTimePermissionControllerComponentConnection>,
}

impl NativeServiceConnectionCallbacks for PermissionControllerServiceConnectionCallbacks {
    fn on_service_connected(
        &self,
        component: &ComponentName,
        endpoint: &SpIBinder,
    ) -> Result<(), String> {
        self.connection
            .on_service_connected(component, Some(endpoint.clone()), false);
        Ok(())
    }

    fn on_service_disconnected(&self, component: &ComponentName) -> Result<(), String> {
        self.connection.on_service_disconnected(component);
        Ok(())
    }

    fn on_binding_died(&self, component: &ComponentName) -> Result<(), String> {
        self.connection.on_service_connected(component, None, true);
        Ok(())
    }

    fn on_null_binding(&self, component: &ComponentName) -> Result<(), String> {
        self.connection.on_service_connected(component, None, false);
        Ok(())
    }
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}
