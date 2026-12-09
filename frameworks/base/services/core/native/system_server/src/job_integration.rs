// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SystemServer adapters for the original JobScheduler owner dependencies.
//!
//! These bridges own no JobSet, scheduler cache, or permission state. The Job service is
//! constructed only after its original constructor and boot phases are implemented.

use native_framework::native_activity_thread_runtime::{BindServiceRequest, ContextBindError, NativeApplicationContext,
    NativeServiceConnection, NativeServiceConnectionCallbacks, NativeSystemActivityThread};
use crate::native_job_store::{JobPackageUidSource, JobSchedulerCallerSource,
    JobServiceInfoForCaller, JobBindError, JobServiceBindRequest, JobServiceBinding,
    JobServiceBindingSource, JobServiceConnection, StoreError};
use crate::native_package_service::PackageSnapshotAuthority;
use crate::native_platform_compat_runtime::CompatAuthority;
use crate::native_system_service::SystemServiceBootState;
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_intent::{ComponentName, Intent};
use binder::SpIBinder;
use std::{collections::HashMap, sync::{Arc, Mutex, Weak}};

/// A live read-only lease of the same SystemServiceManager phase scalar queried by
/// QuotaTracker's original FgThread cleanup-alarm Runnable through LocalServices.
pub struct SystemServerQuotaBootState(pub SystemServiceBootState);

impl crate::native_count_quota_tracker::QuotaBootState for SystemServerQuotaBootState {
    fn is_boot_completed(&self) -> bool { self.0.is_boot_completed() }
}

/// JobStatus's post-clear-identity PackageManager lookup on the one Package authority.
pub struct SystemServerJobPackages(pub PackageSnapshotAuthority);

impl JobPackageUidSource for SystemServerJobPackages {
    fn package_uid(&self, package: &str, user: i32) -> Result<i32, StoreError> {
        self.0.job_source_package_uid(package, user).map_err(|error| {
            StoreError::Invalid(format!(
                "Package authority failed JobStatus source UID lookup: {error}"))
        })
    }
}

/// JobSchedulerStub's pre-clear-identity Context, Package, and UID Compat checks.
pub struct SystemServerJobCaller {
    context: NativeApplicationContext,
    packages: PackageSnapshotAuthority,
    compat: Arc<CompatAuthority>,
}

impl SystemServerJobCaller {
    pub fn new(context: NativeApplicationContext, packages: PackageSnapshotAuthority,
        compat: Arc<CompatAuthority>) -> Self {
        Self { context, packages, compat }
    }
}

impl JobSchedulerCallerSource for SystemServerJobCaller {
    fn job_service_info_for_caller(&self, package: &str, class: &str, calling_uid: u32)
        -> Result<Option<JobServiceInfoForCaller>, CallbackFailure> {
        self.packages.job_service_info_for_caller(package, class, calling_uid)
            .map(|result| result.map(|service| JobServiceInfoForCaller {
                uid: service.uid, permission: service.permission,
            })).map_err(|error| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Other, error)))
    }

    fn check_calling_or_self_permission(&self, permission: &str, uid: u32, pid: i32)
        -> Result<bool, CallbackFailure> {
        // ContextImpl.checkCallingOrSelfPermission delegates to checkPermission with the
        // incoming Binder UID/PID. The Stub captures both before clearing identity.
        self.check_permission(permission, uid, pid)
    }

    fn check_permission(&self, permission: &str, uid: u32, pid: i32)
        -> Result<bool, CallbackFailure> {
        let uid = uid as i32;
        self.context.check_permission(Some(permission), pid, uid)
            .map(|grant| grant == 0).map_err(
                native_framework::native_binder_death::failure::status_to_callback_failure)
    }

    fn compat_change_enabled(&self, change_id: i64, uid: u32) -> Result<bool, CallbackFailure> {
        let uid = uid as i32;
        self.compat.is_change_enabled_by_uid(change_id, uid)
            .map_err(|error| match error {
                crate::native_platform_compat_runtime::CompatError::Binder(status) =>
                    native_framework::native_binder_death::failure::status_to_callback_failure(*status),
                other => CallbackFailure::new(other),
            })
    }
}

/// JobServiceContext's existing system Context/ActivityThread binding, not a new
/// scheduler-local service dispatcher. LoadedApk retains the same callback identity.
pub struct SystemServerJobBindingSource {
    context: NativeApplicationContext,
    activity_thread: Arc<NativeSystemActivityThread>,
    callbacks: Mutex<HashMap<usize, Weak<JobConnectionCallbacks>>>,
}

impl SystemServerJobBindingSource {
    pub fn new(context: NativeApplicationContext,
        activity_thread: Arc<NativeSystemActivityThread>) -> Self {
        Self { context, activity_thread, callbacks: Mutex::new(HashMap::new()) }
    }
}

struct JobConnectionCallbacks(Arc<dyn JobServiceConnection>);

impl NativeServiceConnectionCallbacks for JobConnectionCallbacks {
    fn on_service_connected(&self, component: &ComponentName, endpoint: &SpIBinder)
        -> Result<(), String> {
        self.on_service_connected_typed(component, endpoint).map_err(|error| error.to_string())
    }

    fn on_service_disconnected(&self, component: &ComponentName) -> Result<(), String> {
        self.on_service_disconnected_typed(component).map_err(|error| error.to_string())
    }

    fn on_binding_died(&self, component: &ComponentName) -> Result<(), String> {
        self.on_binding_died_typed(component).map_err(|error| error.to_string())
    }

    fn on_null_binding(&self, component: &ComponentName) -> Result<(), String> {
        self.on_null_binding_typed(component).map_err(|error| error.to_string())
    }

    fn on_service_connected_typed(&self, component: &ComponentName, endpoint: &SpIBinder)
        -> Result<(), CallbackFailure> {
        self.0.connected(component.package_name(), component.class_name(), endpoint.clone())
    }

    fn on_service_disconnected_typed(&self, component: &ComponentName)
        -> Result<(), CallbackFailure> {
        self.0.disconnected(component.package_name(), component.class_name())
    }

    fn on_binding_died_typed(&self, component: &ComponentName)
        -> Result<(), CallbackFailure> {
        self.0.binding_died(component.package_name(), component.class_name())
    }

    fn on_null_binding_typed(&self, component: &ComponentName)
        -> Result<(), CallbackFailure> {
        self.0.null_binding(component.package_name(), component.class_name())
    }
}

struct JobBindingRegistration {
    context: NativeApplicationContext,
    activity_thread: Arc<NativeSystemActivityThread>,
    connection: NativeServiceConnection,
}

impl JobServiceBinding for JobBindingRegistration {
    fn unbind(&self) -> Result<(), CallbackFailure> {
        self.activity_thread.unbind_service_from_context(&self.context, &self.connection)
            .map_err(|error| error.into_callback_failure())
    }
}

impl JobServiceBindingSource for SystemServerJobBindingSource {
    fn bind_service_as_user(&self, request: &JobServiceBindRequest,
        connection: Arc<dyn JobServiceConnection>)
        -> Result<Option<Arc<dyn JobServiceBinding>>, JobBindError> {
        // JobServiceContext is itself the ServiceConnection across successive jobs. Keep one
        // wrapper identity while LoadedApk still holds its dispatcher, including a refused
        // bind that left the original entry registered. The map owns only weak references.
        let identity = Arc::as_ptr(&connection).cast::<()>() as usize;
        let callbacks = {
            let mut table = self.callbacks.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            table.retain(|_, value| value.strong_count() != 0);
            if let Some(existing) = table.get(&identity).and_then(Weak::upgrade) {
                existing
            } else {
                let value = Arc::new(JobConnectionCallbacks(connection));
                table.insert(identity, Arc::downgrade(&value));
                value
            }
        };
        let native_connection = self.activity_thread.service_connection(callbacks);
        let intent = Intent {
            component: Some(ComponentName::new(request.package.clone(), request.class_name.clone())),
            flags: JobServiceBindRequest::INTENT_FLAGS,
            ..Intent::default()
        };
        let native_request = BindServiceRequest { intent, user_id: request.user_id,
            flags: request.mode.flags(), instance_name: None };
        match self.activity_thread.bind_service_from_context(&self.context,
            &native_connection, native_request) {
            Ok(true) => Ok(Some(Arc::new(JobBindingRegistration {
                context: self.context.clone(), activity_thread: self.activity_thread.clone(),
                connection: native_connection,
            }))),
            // Context retains its original LoadedApk dispatcher even for a refused bind.
            Ok(false) => Ok(None),
            Err(error) if error.is_security() => {
                let message = match &error {
                    ContextBindError::Binder(status) => status.exception_message(),
                    _ => error.to_string(),
                };
                Err(JobBindError::Security(message))
            },
            Err(error) => Err(JobBindError::Other(error.into_callback_failure())),
        }
    }
}
