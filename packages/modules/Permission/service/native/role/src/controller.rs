// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! System-server RoleControllerManager connector on Android's existing shared handlers.
//!
//! Jobs run on the Handler supplied by the constructing owner: Permission foreground in
//! system_server, or process main for the framework client. The outer 15-second AndroidFuture
//! timeout runs on that process' main Handler. No connector-owned thread or Looper is created.

#![allow(missing_docs)]

#[cfg(native_framework_libcore)]
use crate::native_binder_process_owner as native_binder_process;
#[cfg(native_services_image)]
use native_framework::native_binder_process;

#[cfg(not(native_framework_libcore))]
extern crate self as native_role_controller_manager;
#[cfg(not(native_framework_libcore))]
extern crate native_intent;

#[cfg(native_framework_image)]
use crate::native_service_connector;
#[cfg(all(target_os = "android", not(native_framework_image)))]
use native_framework::native_service_connector;
#[cfg(all(not(target_os = "android"), not(native_framework_image)))]
use native_service_connector_host::native_service_connector;

use native_handler_runtime::Executor;
use native_binder_process::BinderCallingIdentity;
use native_handler_runtime::{CallbackFailure, Handler, HandlerExecutor};
use native_service_connector::{
    ServiceBinding, ServiceConnector, ServiceConnectorConfig, ServicePromise,
};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

#[derive(Debug)]
struct ControllerDiagnostic(String);
impl std::fmt::Display for ControllerDiagnostic {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str(&self.0)
    }
}
impl std::error::Error for ControllerDiagnostic {}

pub use native_service_connector::ServiceUnbindError;

#[cfg(target_os = "android")]
#[path = "controller/binder.rs"]
pub mod binder;

#[cfg(target_os = "android")]
pub use self::binder::{
    NativeRoleControllerComponentBindingFactory, RoleControllerComponentConnection,
    RoleControllerComponentRoute, ROLE_CONTROLLER_SERVICE_INTERFACE,
};

pub const REQUEST_TIMEOUT_MILLIS: u64 = 15_000;

/// Android's `RoleControllerManager.sRemoteServices`: one connector per user and process.
///
/// The first manager for a user fixes the binding component and job Handler. Later managers
/// share its binding, serialized job queue, Binder-death recovery, and idle-unbind lifecycle.
/// Like the AOSP static `SparseArray`, entries live until their process exits.
static REMOTE_SERVICES: std::sync::LazyLock<Mutex<
    BTreeMap<u32, ServiceConnector<dyn RemoteRoleController>>,
>> = std::sync::LazyLock::new(|| Mutex::new(BTreeMap::new()));

pub trait RemoteRoleControllerCallback: Send + Sync + 'static {
    fn complete(&self, successful: bool);
}

pub trait RemoteRoleController: Send + Sync + 'static {
    fn grant_default_roles(
        &self,
        callback: Arc<dyn RemoteRoleControllerCallback>,
    ) -> Result<(), String>;

    fn add_role_holder(
        &self,
        role_name: &str,
        package_name: &str,
        flags: i32,
        callback: Arc<dyn RemoteRoleControllerCallback>,
    ) -> Result<(), String>;

    fn remove_role_holder(
        &self,
        role_name: &str,
        package_name: &str,
        flags: i32,
        callback: Arc<dyn RemoteRoleControllerCallback>,
    ) -> Result<(), String>;

    fn clear_role_holders(
        &self,
        role_name: &str,
        flags: i32,
        callback: Arc<dyn RemoteRoleControllerCallback>,
    ) -> Result<(), String>;

    fn is_application_visible_for_role(
        &self,
        role_name: &str,
        package_name: &str,
        callback: Arc<dyn RemoteRoleControllerCallback>,
    ) -> Result<(), String>;

    fn is_role_visible(
        &self,
        role_name: &str,
        callback: Arc<dyn RemoteRoleControllerCallback>,
    ) -> Result<(), String>;
}

pub trait RoleControllerManagerCallback: Send + 'static {
    fn complete(self: Box<Self>, successful: bool);
}

impl<F> RoleControllerManagerCallback for F
where
    F: FnOnce(bool) + Send + 'static,
{
    fn complete(self: Box<Self>, successful: bool) {
        self(successful)
    }
}

struct PendingOperation {
    completed: AtomicBool,
    callback: Mutex<Option<Box<dyn RoleControllerManagerCallback>>>,
    callback_executor: CallbackDispatch,
}

enum CallbackDispatch {
    Direct,
    Executor(Option<Arc<dyn Executor>>),
}

impl PendingOperation {
    fn finish(&self, successful: bool) {
        if self.completed.swap(true, Ordering::AcqRel) {
            return;
        }
        let Some(callback) = lock_unpoisoned(&self.callback).take() else {
            return;
        };
        let deliver = move || {
            let _identity = BinderCallingIdentity::clear();
            callback.complete(successful);
        };
        match &self.callback_executor {
            CallbackDispatch::Executor(Some(executor)) => { let _ = executor.execute(Box::new(deliver)); }
            CallbackDispatch::Direct => deliver(),
            CallbackDispatch::Executor(None) => {
                // Null is not DIRECT_EXECUTOR. Its dereference belongs to the original
                // AndroidFuture completion listener, not getExecutor/registration. That
                // listener's reinvoke/addSuppressed/Log.e contract is not provided by the
                // current shared ServiceFuture; this unselected branch remains explicit P1.
                eprintln!("Native core diagnostic: RoleControllerManager nullable Executor completion is not implemented");
            }
        }
    }
}

impl RemoteRoleControllerCallback for PendingOperation {
    fn complete(&self, successful: bool) {
        self.finish(successful)
    }
}

struct PromiseCallback {
    promise: ServicePromise<bool>,
}

impl RemoteRoleControllerCallback for PromiseCallback {
    fn complete(&self, successful: bool) {
        self.promise.complete(successful);
    }
}

#[derive(Clone)]
pub struct RoleControllerManager {
    remote_service: ServiceConnector<dyn RemoteRoleController>,
}

impl RoleControllerManager {
    pub fn new(
        user_id: u32,
        binding: Arc<dyn ServiceBinding<dyn RemoteRoleController>>,
        job_handler: Option<&Handler>,
        process_main_handler: &Handler,
    ) -> Result<Self, CallbackFailure> {
        let remote_service = {
            let mut services = lock_unpoisoned(&REMOTE_SERVICES);
            if let Some(service) = services.get(&user_id) { service.clone() } else {
                let service = Self::new_connector(binding, job_handler, process_main_handler)?;
                services.insert(user_id, service.clone());
                service
            }
        };
        Ok(Self { remote_service })
    }

    fn new_connector(
        binding: Arc<dyn ServiceBinding<dyn RemoteRoleController>>,
        job_handler: Option<&Handler>,
        process_main_handler: &Handler,
    ) -> Result<ServiceConnector<dyn RemoteRoleController>, CallbackFailure> {
        // binding_for_user already performed the original createContextAsUser. The
        // ServiceConnector constructor next obtains this overridden getJobHandler and
        // HandlerExecutor's checkNotNull throws here, not at ForegroundThread.getHandler.
        let job_handler = job_handler.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(ServiceConnector::new(binding, job_handler, process_main_handler,
            role_connector_config(REQUEST_TIMEOUT_MILLIS)))
    }

    #[cfg(test)]
    fn new_with_timeout(
        binding: Arc<dyn ServiceBinding<dyn RemoteRoleController>>,
        job_handler: &Handler,
        process_main_handler: &Handler,
        request_timeout_millis: u64,
    ) -> Self {
        let remote_service = ServiceConnector::new(
            binding,
            job_handler,
            process_main_handler,
            role_connector_config(request_timeout_millis),
        );
        Self { remote_service }
    }

    pub fn grant_default_roles(
        &self,
        callback_executor: Option<HandlerExecutor>,
        callback: Box<dyn RoleControllerManagerCallback>,
    ) {
        let operation = Arc::new(PendingOperation {
            completed: AtomicBool::new(false), callback: Mutex::new(Some(callback)),
            callback_executor: CallbackDispatch::Executor(callback_executor
                .map(|executor| Arc::new(executor) as Arc<dyn Executor>)),
        });
        self.enqueue(
            move |remote, remote_callback| remote.grant_default_roles(remote_callback),
            operation,
        );
    }

    pub fn add_role_holder(
        &self,
        role_name: &str,
        package_name: &str,
        flags: i32,
        callback: Box<dyn RoleControllerManagerCallback>,
    ) {
        let operation = self.operation(None, callback);
        let role_name = role_name.to_owned();
        let package_name = package_name.to_owned();
        self.enqueue(
            move |remote, remote_callback| {
                remote.add_role_holder(&role_name, &package_name, flags, remote_callback)
            },
            operation,
        );
    }

    pub fn remove_role_holder(
        &self,
        role_name: &str,
        package_name: &str,
        flags: i32,
        callback: Box<dyn RoleControllerManagerCallback>,
    ) {
        let operation = self.operation(None, callback);
        let role_name = role_name.to_owned();
        let package_name = package_name.to_owned();
        self.enqueue(
            move |remote, remote_callback| {
                remote.remove_role_holder(&role_name, &package_name, flags, remote_callback)
            },
            operation,
        );
    }

    pub fn clear_role_holders(
        &self,
        role_name: &str,
        flags: i32,
        callback: Box<dyn RoleControllerManagerCallback>,
    ) {
        let operation = self.operation(None, callback);
        let role_name = role_name.to_owned();
        self.enqueue(
            move |remote, remote_callback| {
                remote.clear_role_holders(&role_name, flags, remote_callback)
            },
            operation,
        );
    }

    pub fn is_application_visible_for_role(
        &self,
        role_name: &str,
        package_name: &str,
        callback_executor: Arc<dyn Executor>,
        callback: Box<dyn RoleControllerManagerCallback>,
    ) {
        let operation = self.operation(Some(callback_executor), callback);
        let role_name = role_name.to_owned();
        let package_name = package_name.to_owned();
        self.enqueue(
            move |remote, remote_callback| {
                remote.is_application_visible_for_role(&role_name, &package_name, remote_callback)
            },
            operation,
        );
    }

    pub fn is_role_visible(
        &self,
        role_name: &str,
        callback_executor: Arc<dyn Executor>,
        callback: Box<dyn RoleControllerManagerCallback>,
    ) {
        let operation = self.operation(Some(callback_executor), callback);
        let role_name = role_name.to_owned();
        self.enqueue(
            move |remote, remote_callback| remote.is_role_visible(&role_name, remote_callback),
            operation,
        );
    }

    fn operation(
        &self,
        callback_executor: Option<Arc<dyn Executor>>,
        callback: Box<dyn RoleControllerManagerCallback>,
    ) -> Arc<PendingOperation> {
        Arc::new(PendingOperation {
            completed: AtomicBool::new(false),
            callback: Mutex::new(Some(callback)),
            callback_executor: match callback_executor {
                Some(executor) => CallbackDispatch::Executor(Some(executor)),
                None => CallbackDispatch::Direct,
            },
        })
    }

    fn enqueue<F>(&self, job: F, operation: Arc<PendingOperation>)
    where
        F: FnOnce(
                Arc<dyn RemoteRoleController>,
                Arc<dyn RemoteRoleControllerCallback>,
            ) -> Result<(), String>
            + Send
            + 'static,
    {
        let future = self.remote_service.post_async(move |remote, promise| {
            let callback: Arc<dyn RemoteRoleControllerCallback> =
                Arc::new(PromiseCallback { promise });
            job(remote, callback)
        });
        let completed_operation = Arc::clone(&operation);
        future.when_complete(None, move |result| {
            completed_operation.finish(result.unwrap_or(false));
        });
    }
}

/// D03's real component-service route to the PermissionController Role endpoint.
///
/// This is deliberately Role-specific rather than a generic service registry.  The first method
/// is the Native equivalent of `RoleControllerManager.initializeRemoteServiceComponentName()`:
/// it resolves the declared PermissionController component before Role service publication.
/// The second creates the real per-user `bindServiceAsUser()` transport used by the existing
/// `ServiceConnector`, including its Binder-death and rebind semantics.
pub trait RoleControllerBindingFactory: Send + Sync + 'static {
    /// Resolves and freezes the one explicit PermissionController component before a manager is
    /// created.  Production callers use [`NativeRoleControllerComponentBindingFactory`], whose
    /// route rejects a missing or changed component rather than inventing a local endpoint.
    fn initialize_remote_service_component_name(&self) -> Result<(), String>;

    /// Returns the actual user-scoped component binding. The binding must preserve one concrete
    /// Context/ActiveServices connection identity through unbind, temporary disconnect,
    /// binding-death, and later rebind; it may not replace this with a ServiceManager lookup.
    fn binding_for_user(
        &self,
        user_id: u32,
    ) -> Result<Arc<dyn ServiceBinding<dyn RemoteRoleController>>, String>;
}

/// Reusable RoleControllerManager construction over one actual component binding route.
///
/// It owns no connection, thread, Looper, or Binder object.  The returned manager continues to
/// share `RoleControllerManager`'s process-static connector per Android user.
#[derive(Clone)]
pub struct NativeRoleControllerConnectorFactory {
    bindings: Arc<dyn RoleControllerBindingFactory>,
    job_handler: Option<Handler>,
    process_main_handler: Handler,
}

impl NativeRoleControllerConnectorFactory {
    pub fn new(
        bindings: Arc<dyn RoleControllerBindingFactory>,
        job_handler: Option<Handler>,
        process_main_handler: Handler,
    ) -> Self {
        Self {
            bindings,
            job_handler,
            process_main_handler,
        }
    }

    /// Resolves the single declared RoleController component before an owner releases Role
    /// Binder readiness.  Failure is a construction failure, never an empty controller route.
    pub fn initialize_remote_service_component_name(&self) -> Result<(), String> {
        self.bindings.initialize_remote_service_component_name()
    }

    /// Creates the manager for one Android user with the same Handler placement as AOSP.
    pub fn manager_for_user(&self, user_id: u32) -> Result<RoleControllerManager, CallbackFailure> {
        // The process-static per-user cache is checked before createContextAsUser and
        // before any nullable Handler dereference. A cache hit keeps the original endpoint.
        let mut services = lock_unpoisoned(&REMOTE_SERVICES);
        if let Some(remote_service) = services.get(&user_id) {
            return Ok(RoleControllerManager { remote_service: remote_service.clone() });
        }
        let binding = self.bindings.binding_for_user(user_id)
            .map_err(|error| CallbackFailure::new(ControllerDiagnostic(error)))?;
        let remote_service = RoleControllerManager::new_connector(binding,
            self.job_handler.as_ref(), &self.process_main_handler)?;
        services.insert(user_id, remote_service.clone());
        Ok(RoleControllerManager { remote_service })
    }
}

fn role_connector_config(request_timeout_millis: u64) -> ServiceConnectorConfig {
    ServiceConnectorConfig {
        // RoleControllerManager's 15-second `orTimeout()` completes the same AndroidFuture that
        // ServiceConnector tracks. Applying that effective deadline to the Native connector's
        // own future preserves queued late execution, unfinished-job release, and idle unbind.
        request_timeout_millis: Some(request_timeout_millis),
        ..ServiceConnectorConfig::default()
    }
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use native_handler_runtime::{HandlerThread, THREAD_PRIORITY_DEFAULT};
    use native_permission_foreground_thread::{PermissionForegroundThread, THREAD_NAME};
    use native_service_connector::{
        BinderDeathRecipient, BinderDeathRegistration, ConnectedService, ServiceBinder,
        ServiceConnection,
    };
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    struct TestRemote {
        calls: Mutex<Vec<(&'static str, String)>>,
        call_sender: Mutex<mpsc::Sender<(&'static str, String)>>,
        complete: bool,
        result: bool,
    }

    impl TestRemote {
        fn call(
            &self,
            name: &'static str,
            callback: Arc<dyn RemoteRoleControllerCallback>,
        ) -> Result<(), String> {
            let thread_name = thread::current().name().unwrap_or("").to_owned();
            lock_unpoisoned(&self.calls).push((name, thread_name.clone()));
            lock_unpoisoned(&self.call_sender)
                .send((name, thread_name))
                .unwrap();
            if self.complete {
                let result = self.result;
                thread::Builder::new()
                    .name("binder-callback".to_owned())
                    .spawn(move || callback.complete(result))
                    .unwrap()
                    .join()
                    .unwrap();
            }
            Ok(())
        }
    }

    impl RemoteRoleController for TestRemote {
        fn grant_default_roles(
            &self,
            callback: Arc<dyn RemoteRoleControllerCallback>,
        ) -> Result<(), String> {
            self.call("grant", callback)
        }

        fn add_role_holder(
            &self,
            _role_name: &str,
            _package_name: &str,
            _flags: i32,
            callback: Arc<dyn RemoteRoleControllerCallback>,
        ) -> Result<(), String> {
            self.call("add", callback)
        }

        fn remove_role_holder(
            &self,
            _role_name: &str,
            _package_name: &str,
            _flags: i32,
            callback: Arc<dyn RemoteRoleControllerCallback>,
        ) -> Result<(), String> {
            self.call("remove", callback)
        }

        fn clear_role_holders(
            &self,
            _role_name: &str,
            _flags: i32,
            callback: Arc<dyn RemoteRoleControllerCallback>,
        ) -> Result<(), String> {
            self.call("clear", callback)
        }

        fn is_application_visible_for_role(
            &self,
            _role_name: &str,
            _package_name: &str,
            callback: Arc<dyn RemoteRoleControllerCallback>,
        ) -> Result<(), String> {
            self.call("application-visible", callback)
        }

        fn is_role_visible(
            &self,
            _role_name: &str,
            callback: Arc<dyn RemoteRoleControllerCallback>,
        ) -> Result<(), String> {
            self.call("role-visible", callback)
        }
    }

    struct TestBinder;

    impl ServiceBinder for TestBinder {
        fn link_to_death(
            &self,
            _recipient: Arc<dyn BinderDeathRecipient>,
        ) -> Result<Option<Box<dyn BinderDeathRegistration>>, String> {
            Ok(None)
        }
    }

    struct TestBinding {
        remote: Arc<TestRemote>,
    }

    impl ServiceBinding<dyn RemoteRoleController> for TestBinding {
        fn bind(
            &self,
            _binding_flags: u32,
            callback_executor: Arc<dyn Executor>,
            connection: Arc<dyn ServiceConnection<dyn RemoteRoleController>>,
        ) -> Result<bool, native_handler_runtime::CallbackFailure> {
            let interface: Arc<dyn RemoteRoleController> = self.remote.clone();
            callback_executor
                .execute(Box::new(move || {
                    connection.on_service_connected(ConnectedService {
                        interface,
                        binder: Arc::new(TestBinder),
                    });
                }))
                .map_err(native_handler_runtime::CallbackFailure::new)?;
            Ok(true)
        }

        fn unbind(&self) -> Result<(), native_service_connector::ServiceUnbindError> {
            Ok(())
        }
    }

    fn binding(remote: Arc<TestRemote>) -> Arc<dyn ServiceBinding<dyn RemoteRoleController>> {
        Arc::new(TestBinding { remote })
    }

    fn remote(
        complete: bool,
        result: bool,
    ) -> (Arc<TestRemote>, mpsc::Receiver<(&'static str, String)>) {
        let (sender, receiver) = mpsc::channel();
        (
            Arc::new(TestRemote {
                calls: Mutex::new(Vec::new()),
                call_sender: Mutex::new(sender),
                complete,
                result,
            }),
            receiver,
        )
    }

    #[test]
    fn jobs_are_fifo_on_permission_foreground_and_direct_callbacks_keep_binder_thread() {
        let foreground = PermissionForegroundThread::start_isolated().unwrap();
        let main =
            HandlerThread::start("system-server-main-test", THREAD_PRIORITY_DEFAULT).unwrap();
        let (remote, calls) = remote(true, true);
        let manager = RoleControllerManager::new_with_timeout(
            binding(remote),
            &foreground.isolated_handler(),
            &main.create_handler(false, false),
            1_000,
        );
        let (sender, results) = mpsc::channel();
        for (name, flags) in [("add", 1), ("remove", 2), ("clear", 3)] {
            let sender = sender.clone();
            let callback = Box::new(move |successful: bool| {
                sender
                    .send((
                        name,
                        successful,
                        thread::current().name().unwrap().to_owned(),
                    ))
                    .unwrap()
            });
            match name {
                "add" => manager.add_role_holder("role", "package", flags, callback),
                "remove" => manager.remove_role_holder("role", "package", flags, callback),
                "clear" => manager.clear_role_holders("role", flags, callback),
                _ => unreachable!(),
            }
        }
        for expected in ["add", "remove", "clear"] {
            assert_eq!(
                calls.recv_timeout(Duration::from_secs(1)).unwrap(),
                (expected, THREAD_NAME.to_owned())
            );
            assert_eq!(
                results.recv_timeout(Duration::from_secs(1)).unwrap(),
                (expected, true, "binder-callback".to_owned())
            );
        }
        foreground.shutdown_isolated(true).unwrap();
        main.quit(true).unwrap();
        main.join().unwrap().unwrap();
    }

    #[test]
    fn grant_callback_uses_the_foreground_executor() {
        let foreground = PermissionForegroundThread::start_isolated().unwrap();
        let main =
            HandlerThread::start("system-server-main-test", THREAD_PRIORITY_DEFAULT).unwrap();
        let (remote, _calls) = remote(true, true);
        let manager = RoleControllerManager::new_with_timeout(
            binding(remote),
            &foreground.isolated_handler(),
            &main.create_handler(false, false),
            1_000,
        );
        let (sender, result) = mpsc::channel();
        manager.grant_default_roles(
            Some(foreground.isolated_executor()),
            Box::new(move |successful: bool| {
                sender
                    .send((successful, thread::current().name().unwrap().to_owned()))
                    .unwrap()
            }),
        );
        assert_eq!(
            result.recv_timeout(Duration::from_secs(1)).unwrap(),
            (true, THREAD_NAME.to_owned())
        );
        foreground.shutdown_isolated(true).unwrap();
        main.quit(true).unwrap();
        main.join().unwrap().unwrap();
    }

    #[test]
    fn visibility_callbacks_use_the_caller_selected_executor() {
        let foreground = PermissionForegroundThread::start_isolated().unwrap();
        let main =
            HandlerThread::start("system-server-main-test", THREAD_PRIORITY_DEFAULT).unwrap();
        let client = HandlerThread::start("role-client-executor", THREAD_PRIORITY_DEFAULT).unwrap();
        let (remote, calls) = remote(true, true);
        let manager = RoleControllerManager::new_with_timeout(
            binding(remote),
            &foreground.isolated_handler(),
            &main.create_handler(false, false),
            1_000,
        );
        let executor: Arc<dyn Executor> = Arc::new(HandlerExecutor::new(&client.thread_handler().unwrap()));
        let (sender, results) = mpsc::channel();
        let application_sender = sender.clone();
        manager.is_application_visible_for_role(
            "role",
            "package",
            Arc::clone(&executor),
            Box::new(move |successful: bool| {
                application_sender
                    .send((
                        "application-visible",
                        successful,
                        thread::current().name().unwrap().to_owned(),
                    ))
                    .unwrap()
            }),
        );
        manager.is_role_visible(
            "role",
            executor,
            Box::new(move |successful: bool| {
                sender
                    .send((
                        "role-visible",
                        successful,
                        thread::current().name().unwrap().to_owned(),
                    ))
                    .unwrap()
            }),
        );
        for expected in ["application-visible", "role-visible"] {
            assert_eq!(
                calls.recv_timeout(Duration::from_secs(1)).unwrap(),
                (expected, THREAD_NAME.to_owned())
            );
            assert_eq!(
                results.recv_timeout(Duration::from_secs(1)).unwrap(),
                (expected, true, "role-client-executor".to_owned())
            );
        }
        foreground.shutdown_isolated(true).unwrap();
        main.quit(true).unwrap();
        main.join().unwrap().unwrap();
        client.quit(true).unwrap();
        client.join().unwrap().unwrap();
    }

    #[test]
    fn outer_timeout_runs_on_system_server_main_and_late_result_is_ignored() {
        let foreground = PermissionForegroundThread::start_isolated().unwrap();
        let main =
            HandlerThread::start("system-server-main-test", THREAD_PRIORITY_DEFAULT).unwrap();
        let (remote, calls) = remote(false, true);
        let manager = RoleControllerManager::new_with_timeout(
            binding(remote),
            &foreground.isolated_handler(),
            &main.create_handler(false, false),
            20,
        );
        let (sender, result) = mpsc::channel();
        manager.add_role_holder(
            "role",
            "package",
            0,
            Box::new(move |successful: bool| {
                sender
                    .send((successful, thread::current().name().unwrap().to_owned()))
                    .unwrap()
            }),
        );
        assert_eq!(calls.recv_timeout(Duration::from_secs(1)).unwrap().0, "add");
        assert_eq!(
            result.recv_timeout(Duration::from_secs(1)).unwrap(),
            (false, "system-server-main-test".to_owned())
        );
        foreground.shutdown_isolated(true).unwrap();
        main.quit(true).unwrap();
        main.join().unwrap().unwrap();
    }
}
