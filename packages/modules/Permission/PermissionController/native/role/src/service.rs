// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 `RoleControllerService` Binder/worker scheduling boundary.
//!
//! Mutations are authorized and validated on the incoming Binder thread, then posted to the one
//! dedicated `HandlerThread`. Visibility queries retain AOSP's synchronous Binder-thread
//! execution. The concrete Role policy remains in the controller implementation.

use native_handler_runtime::{
    HandlerThread, MessageOptions, TypedEventDispatcher, TypedHandler, THREAD_PRIORITY_DEFAULT,
};
use std::fmt;
use std::io;
use std::sync::Arc;

/// Exact `RoleControllerService.class.getSimpleName()` worker name.
pub const WORKER_THREAD_NAME: &str = "RoleControllerService";
/// Android system UID allowed to request Role mutations.
pub const SYSTEM_UID: u32 = 1_000;
/// Permission enforced for synchronous Role visibility/qualification queries.
pub const MANAGE_ROLE_HOLDERS_PERMISSION: &str = "android.permission.MANAGE_ROLE_HOLDERS";

/// Concrete RoleController implementation invoked at the same thread positions as AOSP.
pub trait RoleControllerOperations: Send + Sync + 'static {
    fn grant_default_roles(&self) -> bool;
    fn add_role_holder(&self, role_name: &str, package_name: &str, flags: i32) -> bool;
    fn remove_role_holder(&self, role_name: &str, package_name: &str, flags: i32) -> bool;
    fn clear_role_holders(&self, role_name: &str, flags: i32) -> bool;
    fn is_application_qualified_for_role(&self, role_name: &str, package_name: &str) -> bool;
    fn is_application_visible_for_role(&self, role_name: &str, package_name: &str) -> bool;
    fn is_role_visible(&self, role_name: &str) -> bool;
}

/// Context/ActivityManager permission decision used by query transactions.
pub trait ManageRoleHoldersPermissionChecker: Send + Sync + 'static {
    fn has_manage_role_holders(&self, calling_uid: u32, calling_pid: i32) -> Result<bool, String>;
}

/// Result of the one permitted callback delivery attempt.
///
/// A dead or rejecting callback never rolls back a completed Role operation, matching
/// `RemoteCallback.sendResult()`: the manager-side timeout/death path owns that observation.
#[derive(Clone, Debug, Eq, PartialEq)]
#[must_use]
pub enum RoleControllerCallbackDelivery {
    Submitted,
    RecipientDeadOrRejected(String),
}

/// Single-use callback preserving RemoteCallback's successful/non-successful result distinction.
/// Consuming `Box<Self>` makes a second delivery impossible by construction.
pub trait RoleControllerResultCallback: Send + 'static {
    fn send_result(self: Box<Self>, successful: bool) -> RoleControllerCallbackDelivery;
}

impl<F> RoleControllerResultCallback for F
where
    F: FnOnce(bool) + Send + 'static,
{
    fn send_result(self: Box<Self>, successful: bool) -> RoleControllerCallbackDelivery {
        self(successful);
        RoleControllerCallbackDelivery::Submitted
    }
}

/// Rejection performed before Role policy is invoked.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RoleControllerServiceError {
    Security(String),
    InvalidArgument(String),
    PermissionCheck(String),
    Shutdown(String),
}

impl fmt::Display for RoleControllerServiceError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Security(message)
            | Self::InvalidArgument(message)
            | Self::PermissionCheck(message)
            | Self::Shutdown(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for RoleControllerServiceError {}

enum WorkerEvent {
    GrantDefaults(Box<dyn RoleControllerResultCallback>),
    Add {
        role_name: String,
        package_name: String,
        flags: i32,
        callback: Box<dyn RoleControllerResultCallback>,
    },
    Remove {
        role_name: String,
        package_name: String,
        flags: i32,
        callback: Box<dyn RoleControllerResultCallback>,
    },
    Clear {
        role_name: String,
        flags: i32,
        callback: Box<dyn RoleControllerResultCallback>,
    },
}

struct WorkerDispatcher {
    operations: Arc<dyn RoleControllerOperations>,
}

impl TypedEventDispatcher<WorkerEvent> for WorkerDispatcher {
    fn dispatch(&self, event: WorkerEvent) {
        match event {
            WorkerEvent::GrantDefaults(callback) => {
                let _ = callback.send_result(self.operations.grant_default_roles());
            }
            WorkerEvent::Add {
                role_name,
                package_name,
                flags,
                callback,
            } => {
                let _ = callback.send_result(self.operations.add_role_holder(
                    &role_name,
                    &package_name,
                    flags,
                ));
            }
            WorkerEvent::Remove {
                role_name,
                package_name,
                flags,
                callback,
            } => {
                let _ = callback.send_result(self.operations.remove_role_holder(
                    &role_name,
                    &package_name,
                    flags,
                ));
            }
            WorkerEvent::Clear {
                role_name,
                flags,
                callback,
            } => {
                let _ = callback.send_result(self.operations.clear_role_holders(&role_name, flags));
            }
        }
    }
}

/// Cloneable Binder-facing half of RoleControllerService.
#[derive(Clone)]
pub struct RoleControllerService {
    operations: Arc<dyn RoleControllerOperations>,
    permission_checker: Arc<dyn ManageRoleHoldersPermissionChecker>,
    worker: TypedHandler<WorkerEvent>,
}

impl RoleControllerService {
    pub fn grant_default_roles(
        &self,
        calling_uid: u32,
        callback: Box<dyn RoleControllerResultCallback>,
    ) -> Result<(), RoleControllerServiceError> {
        enforce_system_uid(calling_uid, "grantDefaultRoles")?;
        self.post(WorkerEvent::GrantDefaults(callback));
        Ok(())
    }

    pub fn add_role_holder(
        &self,
        calling_uid: u32,
        role_name: &str,
        package_name: &str,
        flags: i32,
        callback: Box<dyn RoleControllerResultCallback>,
    ) -> Result<(), RoleControllerServiceError> {
        enforce_system_uid(calling_uid, "onAddRoleHolder")?;
        require_non_empty(role_name, "roleName")?;
        require_non_empty(package_name, "packageName")?;
        self.post(WorkerEvent::Add {
            role_name: role_name.to_owned(),
            package_name: package_name.to_owned(),
            flags,
            callback,
        });
        Ok(())
    }

    pub fn remove_role_holder(
        &self,
        calling_uid: u32,
        role_name: &str,
        package_name: &str,
        flags: i32,
        callback: Box<dyn RoleControllerResultCallback>,
    ) -> Result<(), RoleControllerServiceError> {
        enforce_system_uid(calling_uid, "onRemoveRoleHolder")?;
        require_non_empty(role_name, "roleName")?;
        require_non_empty(package_name, "packageName")?;
        self.post(WorkerEvent::Remove {
            role_name: role_name.to_owned(),
            package_name: package_name.to_owned(),
            flags,
            callback,
        });
        Ok(())
    }

    pub fn clear_role_holders(
        &self,
        calling_uid: u32,
        role_name: &str,
        flags: i32,
        callback: Box<dyn RoleControllerResultCallback>,
    ) -> Result<(), RoleControllerServiceError> {
        enforce_system_uid(calling_uid, "onClearRoleHolders")?;
        require_non_empty(role_name, "roleName")?;
        self.post(WorkerEvent::Clear {
            role_name: role_name.to_owned(),
            flags,
            callback,
        });
        Ok(())
    }

    pub fn is_application_qualified_for_role(
        &self,
        calling_uid: u32,
        calling_pid: i32,
        role_name: &str,
        package_name: &str,
        callback: Box<dyn RoleControllerResultCallback>,
    ) -> Result<(), RoleControllerServiceError> {
        self.enforce_manage_role_holders(calling_uid, calling_pid)?;
        require_non_empty(role_name, "roleName")?;
        require_non_empty(package_name, "packageName")?;
        let _ = callback.send_result(
            self.operations
                .is_application_qualified_for_role(role_name, package_name),
        );
        Ok(())
    }

    pub fn is_application_visible_for_role(
        &self,
        calling_uid: u32,
        calling_pid: i32,
        role_name: &str,
        package_name: &str,
        callback: Box<dyn RoleControllerResultCallback>,
    ) -> Result<(), RoleControllerServiceError> {
        self.enforce_manage_role_holders(calling_uid, calling_pid)?;
        require_non_empty(role_name, "roleName")?;
        require_non_empty(package_name, "packageName")?;
        let _ = callback.send_result(
            self.operations
                .is_application_visible_for_role(role_name, package_name),
        );
        Ok(())
    }

    pub fn is_role_visible(
        &self,
        calling_uid: u32,
        calling_pid: i32,
        role_name: &str,
        callback: Box<dyn RoleControllerResultCallback>,
    ) -> Result<(), RoleControllerServiceError> {
        self.enforce_manage_role_holders(calling_uid, calling_pid)?;
        require_non_empty(role_name, "roleName")?;
        let _ = callback.send_result(self.operations.is_role_visible(role_name));
        Ok(())
    }

    fn enforce_manage_role_holders(
        &self,
        calling_uid: u32,
        calling_pid: i32,
    ) -> Result<(), RoleControllerServiceError> {
        let granted = self
            .permission_checker
            .has_manage_role_holders(calling_uid, calling_pid)
            .map_err(RoleControllerServiceError::PermissionCheck)?;
        if granted {
            Ok(())
        } else {
            Err(RoleControllerServiceError::Security(format!(
                "UID {calling_uid} does not hold {MANAGE_ROLE_HOLDERS_PERMISSION}"
            )))
        }
    }

    fn post(&self, event: WorkerEvent) {
        // Handler.post() returns false after quit, but RoleControllerService deliberately ignores
        // it. The oneway Binder call still succeeds and RoleControllerManager's outer 15-second
        // timeout produces the failed callback.
        let _ = self.worker.send(event, MessageOptions::default());
    }
}

/// Lifecycle owner corresponding to RoleControllerService.onCreate/onDestroy.
pub struct RoleControllerServiceRuntime {
    operations: Arc<dyn RoleControllerOperations>,
    permission_checker: Arc<dyn ManageRoleHoldersPermissionChecker>,
    thread: Option<HandlerThread>,
    service: Option<RoleControllerService>,
}

impl RoleControllerServiceRuntime {
    /// Constructs the Service fields without starting or constructing its worker Thread.
    pub fn new(
        operations: Arc<dyn RoleControllerOperations>,
        permission_checker: Arc<dyn ManageRoleHoldersPermissionChecker>,
    ) -> Self {
        Self { operations, permission_checker, thread: None, service: None }
    }

    /// Runs the original onCreate assignments, retaining every completed field on failure.
    pub fn on_create(&mut self) -> io::Result<()> {
        self.thread = Some(HandlerThread::construct(WORKER_THREAD_NAME, THREAD_PRIORITY_DEFAULT)?);
        let thread = self.thread.as_ref().expect("assigned RoleController worker Thread");
        thread.start_constructed()?;
        // Ordinary Handler(Looper), not createAsync: null fails at the original mQueue
        // dereference after start/getLooper, retaining that constructor's actual Throwable.
        let queue = thread.looper_queue().ok_or_else(|| io::Error::new(io::ErrorKind::Other,
            native_throwable_sdk::null_pointer_failure()))?;
        let handler = queue.create_handler(false, false);
        let worker = handler.typed(Arc::new(WorkerDispatcher {
            operations: Arc::clone(&self.operations),
        }));
        self.service = Some(RoleControllerService {
            operations: Arc::clone(&self.operations),
            permission_checker: Arc::clone(&self.permission_checker),
            worker,
        });
        Ok(())
    }

    /// Whether onCreate reached the original worker Handler field assignment.
    pub fn is_created(&self) -> bool { self.service.is_some() }

    pub fn service(&self) -> RoleControllerService {
        self.service.as_ref().expect("RoleController onCreate completed").clone()
    }

    pub fn worker_thread_id(&self) -> i32 {
        self.thread.as_ref().expect("RoleController worker Thread assigned").thread_id()
    }

    /// Mirrors onDestroy's non-blocking `quitSafely`; the Looper drains already-due callbacks
    /// asynchronously and the Java service does not join its HandlerThread.
    pub fn destroy(self) -> Result<(), RoleControllerServiceError> {
        self.thread
            .as_ref().expect("RoleController onCreate completed")
            .quit(true)
            .map(|_| ()) // Original onDestroy ignores quitSafely's boolean.
            .map_err(|error| RoleControllerServiceError::Shutdown(error.to_string()))
    }
}

fn enforce_system_uid(
    calling_uid: u32,
    method_name: &'static str,
) -> Result<(), RoleControllerServiceError> {
    if calling_uid == SYSTEM_UID {
        Ok(())
    } else {
        Err(RoleControllerServiceError::Security(format!(
            "Only the system process can call {method_name}()"
        )))
    }
}

fn require_non_empty(
    value: &str,
    argument: &'static str,
) -> Result<(), RoleControllerServiceError> {
    if value.is_empty() {
        Err(RoleControllerServiceError::InvalidArgument(format!(
            "{argument} cannot be null or empty"
        )))
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{mpsc, Mutex, MutexGuard};
    use std::thread::{self, ThreadId};
    use std::time::Duration;

    fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
        mutex
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    #[derive(Clone, Debug, Eq, PartialEq)]
    struct Call {
        operation: &'static str,
        role_name: String,
        package_name: String,
        flags: i32,
        thread_name: String,
        thread_id: ThreadId,
    }

    struct RecordingOperations {
        calls: Mutex<Vec<Call>>,
        callback_sender: Mutex<mpsc::Sender<Call>>,
    }

    impl RecordingOperations {
        fn record(&self, operation: &'static str, role_name: &str, package_name: &str, flags: i32) {
            let call = Call {
                operation,
                role_name: role_name.to_owned(),
                package_name: package_name.to_owned(),
                flags,
                thread_name: thread::current().name().unwrap_or("").to_owned(),
                thread_id: thread::current().id(),
            };
            lock_unpoisoned(&self.calls).push(call.clone());
            lock_unpoisoned(&self.callback_sender).send(call).unwrap();
        }
    }

    impl RoleControllerOperations for RecordingOperations {
        fn grant_default_roles(&self) -> bool {
            self.record("grant", "", "", 0);
            true
        }

        fn add_role_holder(&self, role_name: &str, package_name: &str, flags: i32) -> bool {
            self.record("add", role_name, package_name, flags);
            true
        }

        fn remove_role_holder(&self, role_name: &str, package_name: &str, flags: i32) -> bool {
            self.record("remove", role_name, package_name, flags);
            true
        }

        fn clear_role_holders(&self, role_name: &str, flags: i32) -> bool {
            self.record("clear", role_name, "", flags);
            true
        }

        fn is_application_qualified_for_role(&self, role_name: &str, package_name: &str) -> bool {
            self.record("qualified", role_name, package_name, 0);
            false
        }

        fn is_application_visible_for_role(&self, role_name: &str, package_name: &str) -> bool {
            self.record("app_visible", role_name, package_name, 0);
            true
        }

        fn is_role_visible(&self, role_name: &str) -> bool {
            self.record("role_visible", role_name, "", 0);
            true
        }
    }

    struct PermissionChecker {
        granted: bool,
        calls: AtomicUsize,
    }

    impl ManageRoleHoldersPermissionChecker for PermissionChecker {
        fn has_manage_role_holders(
            &self,
            _calling_uid: u32,
            _calling_pid: i32,
        ) -> Result<bool, String> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Ok(self.granted)
        }
    }

    fn runtime(
        permission_granted: bool,
    ) -> (
        RoleControllerServiceRuntime,
        Arc<RecordingOperations>,
        mpsc::Receiver<Call>,
        Arc<PermissionChecker>,
    ) {
        let (sender, receiver) = mpsc::channel();
        let operations = Arc::new(RecordingOperations {
            calls: Mutex::new(Vec::new()),
            callback_sender: Mutex::new(sender),
        });
        let checker = Arc::new(PermissionChecker {
            granted: permission_granted,
            calls: AtomicUsize::new(0),
        });
        let mut runtime = RoleControllerServiceRuntime::new(operations.clone(), checker.clone());
        runtime.on_create().unwrap();
        (runtime, operations, receiver, checker)
    }

    #[test]
    fn mutations_run_in_post_order_on_exact_worker_and_callbacks_follow_operations() {
        let (runtime, _, calls, _) = runtime(true);
        assert!(runtime.worker_thread_id() > 0);
        let service = runtime.service();
        let (results_sender, results) = mpsc::channel();
        for (operation, flags) in [("add", 1), ("remove", 2), ("clear", 3)] {
            let sender = results_sender.clone();
            match operation {
                "add" => service
                    .add_role_holder(
                        SYSTEM_UID,
                        "android.app.role.BROWSER",
                        "com.example",
                        flags,
                        Box::new(move |result| sender.send((operation, result)).unwrap()),
                    )
                    .unwrap(),
                "remove" => service
                    .remove_role_holder(
                        SYSTEM_UID,
                        "android.app.role.BROWSER",
                        "com.example",
                        flags,
                        Box::new(move |result| sender.send((operation, result)).unwrap()),
                    )
                    .unwrap(),
                "clear" => service
                    .clear_role_holders(
                        SYSTEM_UID,
                        "android.app.role.BROWSER",
                        flags,
                        Box::new(move |result| sender.send((operation, result)).unwrap()),
                    )
                    .unwrap(),
                _ => unreachable!(),
            }
        }
        for expected in ["add", "remove", "clear"] {
            let call = calls.recv_timeout(Duration::from_secs(1)).unwrap();
            assert_eq!(call.operation, expected);
            assert_eq!(call.thread_name, WORKER_THREAD_NAME);
            assert_eq!(
                results.recv_timeout(Duration::from_secs(1)).unwrap(),
                (expected, true)
            );
        }
        runtime.destroy().unwrap();
    }

    #[test]
    fn queries_enforce_permission_then_execute_and_callback_on_the_binder_thread() {
        let (runtime, _, calls, checker) = runtime(true);
        let service = runtime.service();
        let calling_thread = thread::current().id();
        let (sender, results) = mpsc::channel();
        service
            .is_application_visible_for_role(
                10_042,
                123,
                "android.app.role.BROWSER",
                "com.example",
                Box::new(move |result| sender.send((result, thread::current().id())).unwrap()),
            )
            .unwrap();
        assert_eq!(checker.calls.load(Ordering::SeqCst), 1);
        let call = calls.try_recv().unwrap();
        assert_eq!(call.operation, "app_visible");
        assert_eq!(call.thread_id, calling_thread);
        assert_eq!(results.try_recv().unwrap(), (true, calling_thread));
        runtime.destroy().unwrap();
    }

    #[test]
    fn authorization_precedes_argument_validation_and_rejected_calls_do_not_post() {
        let (runtime, operations, _, checker) = runtime(false);
        let service = runtime.service();
        let mutation_error = service
            .add_role_holder(10_042, "", "", 0, Box::new(|_| panic!("callback")))
            .unwrap_err();
        assert!(matches!(
            mutation_error,
            RoleControllerServiceError::Security(_)
        ));
        let query_error = service
            .is_role_visible(10_042, 123, "", Box::new(|_| panic!("callback")))
            .unwrap_err();
        assert!(matches!(
            query_error,
            RoleControllerServiceError::Security(_)
        ));
        assert_eq!(checker.calls.load(Ordering::SeqCst), 1);
        assert!(lock_unpoisoned(&operations.calls).is_empty());
        runtime.destroy().unwrap();
    }

    #[test]
    fn destroy_uses_nonblocking_quit_safely_and_rejects_late_work_silently() {
        let (runtime, _, calls, _) = runtime(true);
        let service = runtime.service();
        service
            .grant_default_roles(SYSTEM_UID, Box::new(|successful: bool| assert!(successful)))
            .unwrap();
        runtime.destroy().unwrap();
        assert_eq!(
            calls
                .recv_timeout(Duration::from_secs(1))
                .unwrap()
                .operation,
            "grant"
        );
        service
            .grant_default_roles(SYSTEM_UID, Box::new(|_: bool| panic!("callback")))
            .unwrap();
    }
}
