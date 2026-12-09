// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native Framework client for Android's Role owner.
//!
//! Java overloads and `RemoteCallback` bundles are folded into typed Rust values. Binder wire,
//! caller identity, listener object identity, lazy controller construction, callback executor
//! placement, and current-user/package context retain Android 14 behavior.

#![allow(missing_docs)]

#[cfg(native_framework_libcore)]
use crate::native_binder_process_owner as native_binder_process;
#[cfg(native_services_image)]
use native_framework::native_binder_process;

#[cfg(not(native_framework_libcore))]
extern crate self as native_role_client;
#[cfg(not(native_framework_libcore))]
extern crate native_role_controller_manager;

use binder::{
    BinderFeatures, ExceptionCode, Interface, Status, Strong,
};
use native_handler_runtime::Executor;
use native_binder_process::BinderCallingIdentity;
use native_handler_runtime::{CallbackFailure, Handler, HandlerExecutor};
use crate::native_role_controller_manager::{
    NativeRoleControllerComponentBindingFactory, NativeRoleControllerConnectorFactory,
    RoleControllerBindingFactory, RoleControllerComponentRoute, RoleControllerManager,
    RoleControllerManagerCallback,
};
use native_role_service_aidl::aidl::com::android::role::nativerole::INativeRole::INativeRole;
use native_role_service_aidl::aidl::com::android::role::nativerole::INativeRoleHoldersChangedListener::{
    BnNativeRoleHoldersChangedListener, INativeRoleHoldersChangedListener,
};
use native_role_service_aidl::aidl::com::android::role::nativerole::INativeRoleResultCallback::{
    BnNativeRoleResultCallback, INativeRoleResultCallback,
};
use native_role_service_aidl::aidl::com::android::role::nativerole::NativeRoleHolderMutation::NativeRoleHolderMutation;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};

pub const ROLE_SERVICE: &str = "role";
pub const ACTION_REQUEST_ROLE: &str = "android.app.role.action.REQUEST_ROLE";
pub const MANAGE_HOLDERS_FLAG_DONT_KILL_APP: i32 = 1;

pub const ROLE_ASSISTANT: &str = "android.app.role.ASSISTANT";
pub const ROLE_BROWSER: &str = "android.app.role.BROWSER";
pub const ROLE_DIALER: &str = "android.app.role.DIALER";
pub const ROLE_SMS: &str = "android.app.role.SMS";
pub const ROLE_EMERGENCY: &str = "android.app.role.EMERGENCY";
pub const ROLE_HOME: &str = "android.app.role.HOME";
pub const ROLE_CALL_REDIRECTION: &str = "android.app.role.CALL_REDIRECTION";
pub const ROLE_CALL_SCREENING: &str = "android.app.role.CALL_SCREENING";
pub const ROLE_NOTES: &str = "android.app.role.NOTES";
pub const ROLE_SYSTEM_WELLBEING: &str = "android.app.role.SYSTEM_WELLBEING";
pub const ROLE_SYSTEM_SUPERVISION: &str = "android.app.role.SYSTEM_SUPERVISION";
pub const ROLE_SYSTEM_ACTIVITY_RECOGNIZER: &str = "android.app.role.SYSTEM_ACTIVITY_RECOGNIZER";
pub const ROLE_DEVICE_POLICY_MANAGEMENT: &str = "android.app.role.DEVICE_POLICY_MANAGEMENT";
pub const ROLE_FINANCED_DEVICE_KIOSK: &str = "android.app.role.FINANCED_DEVICE_KIOSK";
pub const ROLE_SYSTEM_CALL_STREAMING: &str = "android.app.role.SYSTEM_CALL_STREAMING";

const OPERATION_ADD: i32 = 0;
const OPERATION_REMOVE: i32 = 1;
const OPERATION_CLEAR: i32 = 2;
const CONTROLLER_ADD: i32 = 0;
const CONTROLLER_REMOVE: i32 = 1;
const LEGACY_BROWSER: i32 = 0;
const LEGACY_SMS: i32 = 1;

/// Context-owned values used by the Role facade without retaining a generic Context object.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RoleClientContext {
    pub current_user_id: i32,
}

/// Typed projection of the request-role Intent consumed by the Native component launcher.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RoleRequest {
    pub action: &'static str,
    pub package_name: String,
    pub role_name: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RoleHolderMutationOperation {
    Add,
    Remove,
    Clear,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RoleHolderMutation {
    pub operation: RoleHolderMutationOperation,
    pub role_name: String,
    pub package_name: Option<String>,
    pub flags: i32,
    pub user_id: i32,
}

pub trait RoleResultListener: Send + Sync + 'static {
    fn on_result(&self, successful: bool);
}

impl<F> RoleResultListener for F
where
    F: Fn(bool) + Send + Sync + 'static,
{
    fn on_result(&self, successful: bool) {
        self(successful)
    }
}

pub trait RoleHoldersChangedListener: Send + Sync + 'static {
    fn on_role_holders_changed(&self, role_name: &str, user_id: i32);

    /// Native unchecked-failure transport for a listener posted to a HandlerExecutor.
    fn try_on_role_holders_changed(&self, role_name: &str, user_id: i32)
        -> Result<(), CallbackFailure> {
        self.on_role_holders_changed(role_name, user_id);
        Ok(())
    }
}

impl<F> RoleHoldersChangedListener for F
where
    F: Fn(&str, i32) + Send + Sync + 'static,
{
    fn on_role_holders_changed(&self, role_name: &str, user_id: i32) {
        self(role_name, user_id)
    }
}

pub trait RoleControllerFactory: Send + Sync + 'static {
    fn create(&self) -> Result<RoleControllerManager, CallbackFailure>;
}

impl<F> RoleControllerFactory for F
where
    F: Fn() -> Result<RoleControllerManager, CallbackFailure> + Send + Sync + 'static,
{
    fn create(&self) -> Result<RoleControllerManager, CallbackFailure> {
        self()
    }
}

/// Framework-process RoleController construction using D03's real PermissionController
/// component route.
///
/// This mirrors `new RoleControllerManager(context)`: it resolves the declared component once,
/// creates one distinct ordinary Handler identity on the process main Looper for connector jobs,
/// and leaves Binder death/rebind and the 15-second request deadline in the shared
/// RoleControllerManager/ServiceConnector implementation.  It creates no Looper or thread.
pub struct NativeRoleClientControllerFactory {
    connector: NativeRoleControllerConnectorFactory,
    user_id: u32,
}

impl NativeRoleClientControllerFactory {
    /// Builds the public-framework manager from D03's real component route.
    ///
    /// This is the product construction path. The route resolves the installed
    /// PermissionController RoleController service and performs actual user-scoped component
    /// binding; it never falls back to a local Binder or ServiceManager endpoint.
    pub fn new_with_component_route(
        user_id: i32,
        route: Arc<dyn RoleControllerComponentRoute>,
        process_main_handler: &Handler,
    ) -> Result<Self, String> {
        let bindings: Arc<dyn RoleControllerBindingFactory> =
            Arc::new(NativeRoleControllerComponentBindingFactory::new(route));
        Self::new(user_id, bindings, process_main_handler)
    }

    pub fn new(
        user_id: i32,
        bindings: Arc<dyn RoleControllerBindingFactory>,
        process_main_handler: &Handler,
    ) -> Result<Self, String> {
        let user_id = u32::try_from(user_id)
            .map_err(|_| format!("invalid Android user ID {user_id} for RoleController"))?;
        // The public Java constructor uses `new Handler(Looper.getMainLooper())`, rather than
        // sharing a caller's Handler identity.  The native timeout path retains the process-main
        // Handler supplied by the real app/runtime owner.
        let job_handler = process_main_handler.create_handler(false, false);
        let connector = NativeRoleControllerConnectorFactory::new(
            bindings,
            Some(job_handler),
            process_main_handler.clone(),
        );
        connector.initialize_remote_service_component_name()?;
        Ok(Self { connector, user_id })
    }
}

impl RoleControllerFactory for NativeRoleClientControllerFactory {
    fn create(&self) -> Result<RoleControllerManager, CallbackFailure> {
        self.connector.manager_for_user(self.user_id)
    }
}

struct ResultCallbackDelegate {
    executor: Arc<dyn Executor>,
    callback: Arc<dyn RoleResultListener>,
}

impl Interface for ResultCallbackDelegate {}

impl INativeRoleResultCallback for ResultCallbackDelegate {
    fn r#onResult(&self, successful: bool) -> binder::Result<()> {
        let callback = Arc::clone(&self.callback);
        self.executor
            .execute(Box::new(move || {
                // RoleManager.createRemoteCallback clears inside the executor task.
                let _identity = BinderCallingIdentity::clear();
                callback.on_result(successful);
            }))
            .map_err(executor_status)
    }
}

enum HoldersExecutor {
    General(Arc<dyn Executor>),
    Handler(HandlerExecutor),
}

struct HoldersChangedDelegate {
    executor: HoldersExecutor,
    listener: Arc<dyn RoleHoldersChangedListener>,
}

impl Interface for HoldersChangedDelegate {}

impl INativeRoleHoldersChangedListener for HoldersChangedDelegate {
    fn r#onRoleHoldersChanged(&self, role_name: &str, user_id: i32) -> binder::Result<()> {
        let role_name = role_name.to_owned();
        let listener = Arc::clone(&self.listener);
        // RoleManager's delegate clears around Executor.execute, so a direct executor runs clean.
        let _identity = BinderCallingIdentity::clear();
        match &self.executor {
            HoldersExecutor::General(executor) => executor.execute(Box::new(move || {
                listener.on_role_holders_changed(&role_name, user_id)
            })).map_err(executor_status),
            HoldersExecutor::Handler(executor) => executor.execute_fallible(move || {
                listener.try_on_role_holders_changed(&role_name, user_id)
            }).map_err(|error| executor_status(
                native_handler_runtime::ExecutorError::rejected(error.to_string()))),
        }
    }
}

struct ListenerRegistration {
    listener: Arc<dyn RoleHoldersChangedListener>,
    delegate: Strong<dyn INativeRoleHoldersChangedListener>,
}

#[repr(transparent)]
struct ClientInner {
    storage: std::mem::ManuallyDrop<ClientInnerData>,
}

// Keep the original fields in one owner-local destructor. Arc consumers only
// retire this transparent holder; no extra allocation or lifetime edge is added.
#[doc(hidden)]
struct ClientInnerData {
    service: Strong<dyn INativeRole>,
    context: RoleClientContext,
    listeners: Mutex<BTreeMap<i32, Vec<ListenerRegistration>>>,
    controller: Mutex<Option<RoleControllerManager>>,
}

impl std::ops::Deref for ClientInner {
    type Target = ClientInnerData;
    #[inline(always)]
    fn deref(&self) -> &ClientInnerData { &self.storage }
}
impl std::ops::DerefMut for ClientInner {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut ClientInnerData { &mut self.storage }
}
impl Drop for ClientInner {
    #[inline(never)]
    fn drop(&mut self) {
        // Initialized once at construction and retired exactly once here.
        unsafe { std::mem::ManuallyDrop::drop(&mut self.storage) }
    }
}

/// Cloneable Native facade over the owner-specific Role Binder service.
#[derive(Clone)]
pub struct NativeRoleClient {
    inner: Arc<ClientInner>,
}

impl NativeRoleClient {
    /// Uses the shared Framework ServiceManager cache and returns genuine service absence
    /// separately from interface conversion errors. Context owns fetcher diagnostics/retry.
    pub fn find(context: RoleClientContext) -> binder::Result<Option<Self>> {
        #[cfg(native_framework_libcore)]
        use crate::native_framework_service_manager;
        #[cfg(not(native_framework_libcore))]
        use native_framework_service_manager_client as native_framework_service_manager;
        let Some(service) = native_framework_service_manager::get_service("role").ok().flatten()
            else { return Ok(None); };
        let service = binder::FromIBinder::try_from(service).map_err(Status::from)?;
        Ok(Some(Self::from_service(service, context)))
    }

    /// Constructor shared by the Framework lookup and owner-local tests.
    fn from_service(
        service: Strong<dyn INativeRole>,
        context: RoleClientContext,
    ) -> Self {
        Self {
            inner: Arc::new(ClientInner { storage: std::mem::ManuallyDrop::new(ClientInnerData {
                service,
                context,
                listeners: Mutex::new(BTreeMap::new()),
                controller: Mutex::new(None),
            }), }),
        }
    }

    // The Context wrapper supplies its real PackageManager query at this operation, not
    // when constructing RoleManager. Native dependency arguments fold the Context reference;
    // they do not move Package selection into Role or freeze its result.
    pub fn create_request_role(&self, role_name: &str,
        permission_controller_package: impl FnOnce() -> binder::Result<String>) -> binder::Result<RoleRequest> {
        require_nonempty(role_name, "roleName cannot be null or empty")?;
        Ok(RoleRequest {
            action: ACTION_REQUEST_ROLE,
            package_name: permission_controller_package()?,
            role_name: role_name.to_owned(),
        })
    }

    pub fn is_role_available(&self, role_name: &str) -> binder::Result<bool> {
        require_nonempty(role_name, "roleName cannot be null or empty")?;
        self.inner.service.r#isRoleAvailable(role_name)
    }

    pub fn is_role_held(&self, role_name: &str,
        context_package: impl FnOnce() -> binder::Result<String>) -> binder::Result<bool> {
        require_nonempty(role_name, "roleName cannot be null or empty")?;
        self.inner
            .service
            .r#isRoleHeld(role_name, &context_package()?)
    }

    pub fn role_holders(&self, role_name: &str) -> binder::Result<Vec<String>> {
        self.role_holders_as_user(role_name, self.inner.context.current_user_id)
    }

    pub fn role_holders_as_user(
        &self,
        role_name: &str,
        user_id: i32,
    ) -> binder::Result<Vec<String>> {
        require_nonempty(role_name, "roleName cannot be null or empty")?;
        self.inner.service.r#getRoleHolders(role_name, user_id)
    }

    pub fn mutate_role_holders(
        &self,
        mutation: RoleHolderMutation,
        executor: Arc<dyn Executor>,
        callback: Arc<dyn RoleResultListener>,
    ) -> binder::Result<()> {
        require_nonempty(&mutation.role_name, "roleName cannot be null or empty")?;
        let operation = match mutation.operation {
            RoleHolderMutationOperation::Add => OPERATION_ADD,
            RoleHolderMutationOperation::Remove => OPERATION_REMOVE,
            RoleHolderMutationOperation::Clear => OPERATION_CLEAR,
        };
        match mutation.operation {
            RoleHolderMutationOperation::Add | RoleHolderMutationOperation::Remove => {
                require_nonempty(
                    mutation.package_name.as_deref().unwrap_or_default(),
                    "packageName cannot be null or empty",
                )?;
            }
            RoleHolderMutationOperation::Clear => {}
        }
        let wire = NativeRoleHolderMutation {
            operation,
            r#roleName: mutation.role_name,
            r#packageName: mutation.package_name,
            r#flags: mutation.flags,
            r#userId: mutation.user_id,
        };
        let callback = BnNativeRoleResultCallback::new_binder(
            ResultCallbackDelegate { executor, callback },
            BinderFeatures::default(),
        );
        self.inner.service.r#mutateRoleHolders(&wire, &callback)
    }

    pub fn default_application(&self, role_name: &str) -> binder::Result<Option<String>> {
        require_nonempty(role_name, "roleName cannot be null or empty")?;
        self.inner
            .service
            .r#getDefaultApplication(role_name, self.inner.context.current_user_id)
    }

    pub fn set_default_application(
        &self,
        role_name: &str,
        package_name: Option<&str>,
        flags: i32,
        executor: Arc<dyn Executor>,
        callback: Arc<dyn RoleResultListener>,
    ) -> binder::Result<()> {
        require_nonempty(role_name, "roleName cannot be null or empty")?;
        // Android 14's RoleManager implementation rejects null here despite its nullable docs.
        require_nonempty(
            package_name.unwrap_or_default(),
            "packageName cannot be null or empty",
        )?;
        let callback = BnNativeRoleResultCallback::new_binder(
            ResultCallbackDelegate { executor, callback },
            BinderFeatures::default(),
        );
        self.inner.service.r#setDefaultApplication(
            role_name,
            package_name,
            flags,
            self.inner.context.current_user_id,
            &callback,
        )
    }

    pub fn add_holders_changed_listener(
        &self,
        executor: Arc<dyn Executor>,
        listener: Arc<dyn RoleHoldersChangedListener>,
        user_id: i32,
    ) -> binder::Result<()> {
        self.add_holders_changed_listener_using(HoldersExecutor::General(executor), listener, user_id)
    }

    /// The same original registration with its concrete HandlerExecutor supplied by Context.
    /// This preserves listener failure on that Handler; it does not replace the caller's executor.
    pub fn add_holders_changed_listener_on_handler(&self, executor: HandlerExecutor,
        listener: Arc<dyn RoleHoldersChangedListener>, user_id: i32) -> binder::Result<()> {
        self.add_holders_changed_listener_using(HoldersExecutor::Handler(executor), listener, user_id)
    }

    fn add_holders_changed_listener_using(&self, executor: HoldersExecutor,
        listener: Arc<dyn RoleHoldersChangedListener>, user_id: i32) -> binder::Result<()> {
        let mut registry =
            lock_result(&self.inner.listeners, "Role client listener lock poisoned")?;
        let listeners = registry.entry(user_id).or_default();
        if listeners
            .iter()
            .any(|registration| same_listener(&registration.listener, &listener))
        {
            return Ok(());
        }
        let delegate = BnNativeRoleHoldersChangedListener::new_binder(
            HoldersChangedDelegate {
                executor,
                listener: Arc::clone(&listener),
            },
            BinderFeatures::default(),
        );
        self.inner
            .service
            .r#addRoleHoldersChangedListener(&delegate, user_id)?;
        listeners.push(ListenerRegistration { listener, delegate });
        Ok(())
    }

    pub fn remove_holders_changed_listener(
        &self,
        listener: &Arc<dyn RoleHoldersChangedListener>,
        user_id: i32,
    ) -> binder::Result<()> {
        let mut registry =
            lock_result(&self.inner.listeners, "Role client listener lock poisoned")?;
        let Some(listeners) = registry.get_mut(&user_id) else {
            return Ok(());
        };
        let Some(index) = listeners
            .iter()
            .position(|registration| same_listener(&registration.listener, listener))
        else {
            return Ok(());
        };
        self.inner
            .service
            .r#removeRoleHoldersChangedListener(&listeners[index].delegate, user_id)?;
        listeners.remove(index);
        if listeners.is_empty() {
            registry.remove(&user_id);
        }
        Ok(())
    }

    pub fn is_bypassing_role_qualification(&self) -> binder::Result<bool> {
        self.inner.service.r#isBypassingRoleQualification()
    }

    pub fn set_bypassing_role_qualification(&self, bypassing: bool) -> binder::Result<()> {
        self.inner
            .service
            .r#setBypassingRoleQualification(bypassing)
    }

    pub fn set_role_names_from_controller(&self, role_names: &[String]) -> binder::Result<()> {
        self.inner.service.r#setRoleNamesFromController(role_names)
    }

    pub fn add_role_holder_from_controller(
        &self,
        role_name: &str,
        package_name: &str,
    ) -> binder::Result<bool> {
        self.mutate_role_holder_from_controller(CONTROLLER_ADD, role_name, package_name)
    }

    pub fn remove_role_holder_from_controller(
        &self,
        role_name: &str,
        package_name: &str,
    ) -> binder::Result<bool> {
        self.mutate_role_holder_from_controller(CONTROLLER_REMOVE, role_name, package_name)
    }

    fn mutate_role_holder_from_controller(
        &self,
        operation: i32,
        role_name: &str,
        package_name: &str,
    ) -> binder::Result<bool> {
        require_nonempty(role_name, "roleName cannot be null or empty")?;
        require_nonempty(package_name, "packageName cannot be null or empty")?;
        self.inner
            .service
            .r#mutateRoleHolderFromController(operation, role_name, package_name)
    }

    pub fn held_roles_from_controller(&self, package_name: &str) -> binder::Result<Vec<String>> {
        require_nonempty(package_name, "packageName cannot be null or empty")?;
        self.inner
            .service
            .r#getHeldRolesFromController(package_name)
    }

    pub fn browser_role_holder(&self, user_id: i32) -> binder::Result<Option<String>> {
        self.inner
            .service
            .r#getLegacyRoleHolder(LEGACY_BROWSER, user_id)
    }

    pub fn set_browser_role_holder(
        &self,
        package_name: Option<&str>,
        user_id: i32,
    ) -> binder::Result<bool> {
        self.inner
            .service
            .r#setLegacyBrowserHolder(package_name, user_id)
    }

    pub fn sms_role_holder(&self, user_id: i32) -> binder::Result<Option<String>> {
        self.inner
            .service
            .r#getLegacyRoleHolder(LEGACY_SMS, user_id)
    }

    pub fn is_role_visible(
        &self,
        role_name: &str,
        controller_factory: &dyn RoleControllerFactory,
        executor: Arc<dyn Executor>,
        callback: Box<dyn RoleControllerManagerCallback>,
    ) -> binder::Result<()> {
        self.controller(controller_factory)?
            .is_role_visible(role_name, executor, callback);
        Ok(())
    }

    pub fn is_application_visible_for_role(
        &self,
        role_name: &str,
        package_name: &str,
        controller_factory: &dyn RoleControllerFactory,
        executor: Arc<dyn Executor>,
        callback: Box<dyn RoleControllerManagerCallback>,
    ) -> binder::Result<()> {
        self.controller(controller_factory)?.is_application_visible_for_role(
            role_name,
            package_name,
            executor,
            callback,
        );
        Ok(())
    }

    fn controller(&self, factory: &dyn RoleControllerFactory) -> binder::Result<RoleControllerManager> {
        let mut controller = lock_result(
            &self.inner.controller,
            "Role client controller lock poisoned",
        )?;
        if controller.is_none() {
            *controller = Some(
                factory.create()
                    .map_err(native_binder_failure_sdk::callback_failure_to_status)?,
            );
        }
        Ok(controller
            .as_ref()
            .expect("Role controller initialized under lock")
            .clone())
    }
}

fn require_nonempty(value: &str, message: &str) -> binder::Result<()> {
    if value.is_empty() {
        Err(Status::new_exception_str(
            ExceptionCode::ILLEGAL_ARGUMENT,
            Some(message.to_owned()),
        ))
    } else {
        Ok(())
    }
}

fn same_listener(
    first: &Arc<dyn RoleHoldersChangedListener>,
    second: &Arc<dyn RoleHoldersChangedListener>,
) -> bool {
    let first_data = Arc::as_ptr(first) as *const ();
    let second_data = Arc::as_ptr(second) as *const ();
    std::ptr::eq(first_data, second_data)
}

fn executor_status(error: native_handler_runtime::ExecutorError) -> Status {
    illegal_state(&error.to_string())
}

fn illegal_state(message: &str) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(message.to_owned()))
}

fn lock_result<'a, T>(mutex: &'a Mutex<T>, message: &str) -> binder::Result<MutexGuard<'a, T>> {
    mutex.lock().map_err(|_| illegal_state(message))
}

#[cfg(test)]
mod tests {
    use super::*;
    use native_handler_runtime::{ExecutorError, ExecutorTask};
    use native_role_service_aidl::aidl::com::android::role::nativerole::INativeRole::BnNativeRole;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct DirectExecutor;

    impl Executor for DirectExecutor {
        fn execute(&self, task: ExecutorTask) -> Result<(), ExecutorError> {
            task();
            Ok(())
        }
    }

    #[derive(Default)]
    struct FakeState {
        calls: Mutex<Vec<String>>,
        listener: Mutex<Option<Strong<dyn INativeRoleHoldersChangedListener>>>,
    }

    struct FakeRoleService {
        state: Arc<FakeState>,
    }

    impl Interface for FakeRoleService {}

    impl INativeRole for FakeRoleService {
        fn r#isRoleAvailable(&self, role_name: &str) -> binder::Result<bool> {
            lock_result(&self.state.calls, "calls")?.push(format!("available:{role_name}"));
            Ok(true)
        }

        fn r#isRoleHeld(&self, role_name: &str, package_name: &str) -> binder::Result<bool> {
            lock_result(&self.state.calls, "calls")?
                .push(format!("held:{role_name}:{package_name}"));
            Ok(true)
        }

        fn r#getRoleHolders(&self, role_name: &str, user_id: i32) -> binder::Result<Vec<String>> {
            lock_result(&self.state.calls, "calls")?.push(format!("holders:{role_name}:{user_id}"));
            Ok(vec!["holder".to_owned()])
        }

        fn r#mutateRoleHolders(
            &self,
            mutation: &NativeRoleHolderMutation,
            callback: &Strong<dyn INativeRoleResultCallback>,
        ) -> binder::Result<()> {
            lock_result(&self.state.calls, "calls")?.push(format!(
                "mutate:{}:{}:{}",
                mutation.r#operation,
                mutation.r#packageName.as_deref().unwrap_or("<none>"),
                mutation.r#userId
            ));
            callback.r#onResult(true)
        }

        fn r#getDefaultApplication(
            &self,
            _role_name: &str,
            _user_id: i32,
        ) -> binder::Result<Option<String>> {
            Ok(Some("default".to_owned()))
        }

        fn r#setDefaultApplication(
            &self,
            _role_name: &str,
            _package_name: Option<&str>,
            _flags: i32,
            _user_id: i32,
            callback: &Strong<dyn INativeRoleResultCallback>,
        ) -> binder::Result<()> {
            lock_result(&self.state.calls, "calls")?.push("set-default".to_owned());
            callback.r#onResult(true)
        }

        fn r#addRoleHoldersChangedListener(
            &self,
            listener: &Strong<dyn INativeRoleHoldersChangedListener>,
            _user_id: i32,
        ) -> binder::Result<()> {
            lock_result(&self.state.calls, "calls")?.push("add-listener".to_owned());
            *lock_result(&self.state.listener, "listener")? = Some(listener.clone());
            Ok(())
        }

        fn r#removeRoleHoldersChangedListener(
            &self,
            _listener: &Strong<dyn INativeRoleHoldersChangedListener>,
            _user_id: i32,
        ) -> binder::Result<()> {
            lock_result(&self.state.calls, "calls")?.push("remove-listener".to_owned());
            *lock_result(&self.state.listener, "listener")? = None;
            Ok(())
        }

        fn r#isBypassingRoleQualification(&self) -> binder::Result<bool> {
            Ok(false)
        }

        fn r#setBypassingRoleQualification(&self, _bypassing: bool) -> binder::Result<()> {
            Ok(())
        }

        fn r#setRoleNamesFromController(&self, _role_names: &[String]) -> binder::Result<()> {
            Ok(())
        }

        fn r#mutateRoleHolderFromController(
            &self,
            _operation: i32,
            _role_name: &str,
            _package_name: &str,
        ) -> binder::Result<bool> {
            Ok(true)
        }

        fn r#getHeldRolesFromController(&self, _package_name: &str) -> binder::Result<Vec<String>> {
            Ok(Vec::new())
        }

        fn r#getLegacyRoleHolder(
            &self,
            query: i32,
            _user_id: i32,
        ) -> binder::Result<Option<String>> {
            Ok(Some(format!("legacy-{query}")))
        }

        fn r#setLegacyBrowserHolder(
            &self,
            _package_name: Option<&str>,
            _user_id: i32,
        ) -> binder::Result<bool> {
            Ok(true)
        }
    }

    fn client(state: Arc<FakeState>) -> NativeRoleClient {
        let service =
            BnNativeRole::new_binder(FakeRoleService { state }, BinderFeatures::default());
        NativeRoleClient::from_service(
            service,
            RoleClientContext {
                current_user_id: 10,
            },
        )
    }

    #[test]
    fn facade_validates_before_binder_and_preserves_context_and_callback_executor() {
        let state = Arc::new(FakeState::default());
        let client = client(Arc::clone(&state));
        assert!(client.create_request_role("", || panic!("invalid role must not query PackageManager")).is_err());
        let query_error = Status::new_exception_str(ExceptionCode::SECURITY, Some("package query"));
        assert_eq!(client.create_request_role(ROLE_BROWSER, || Err(query_error)).unwrap_err().exception_code(),
            ExceptionCode::SECURITY);
        assert_eq!(
            client.create_request_role(ROLE_BROWSER, || Ok("permission.controller".to_owned())).unwrap(),
            RoleRequest {
                action: ACTION_REQUEST_ROLE,
                package_name: "permission.controller".to_owned(),
                role_name: ROLE_BROWSER.to_owned(),
            }
        );
        assert!(client.is_role_held(ROLE_BROWSER, || Ok("caller.package".to_owned())).unwrap());
        assert_eq!(client.role_holders(ROLE_BROWSER).unwrap(), vec!["holder"]);
        assert!(client
            .set_default_application(
                ROLE_BROWSER,
                None,
                0,
                Arc::new(DirectExecutor),
                Arc::new(|_| {}),
            )
            .is_err());
        let completions = Arc::new(AtomicUsize::new(0));
        let callback_completions = Arc::clone(&completions);
        client
            .mutate_role_holders(
                RoleHolderMutation {
                    operation: RoleHolderMutationOperation::Add,
                    role_name: ROLE_BROWSER.to_owned(),
                    package_name: Some("holder.package".to_owned()),
                    flags: 3,
                    user_id: 10,
                },
                Arc::new(DirectExecutor),
                Arc::new(move |successful: bool| {
                    assert!(successful);
                    callback_completions.fetch_add(1, Ordering::Relaxed);
                }),
            )
            .unwrap();
        assert_eq!(completions.load(Ordering::Relaxed), 1);
        assert_eq!(
            *lock_result(&state.calls, "calls").unwrap(),
            vec![
                "held:android.app.role.BROWSER:caller.package",
                "holders:android.app.role.BROWSER:10",
                "mutate:0:holder.package:10",
            ]
        );
    }

    #[test]
    fn listener_identity_suppresses_duplicate_transport_and_removal_is_idempotent() {
        let state = Arc::new(FakeState::default());
        let client = client(Arc::clone(&state));
        let callbacks = Arc::new(AtomicUsize::new(0));
        let callback_count = Arc::clone(&callbacks);
        let listener: Arc<dyn RoleHoldersChangedListener> = Arc::new(move |role: &str, user| {
            assert_eq!(role, ROLE_BROWSER);
            assert_eq!(user, 10);
            callback_count.fetch_add(1, Ordering::Relaxed);
        });
        client
            .add_holders_changed_listener(Arc::new(DirectExecutor), Arc::clone(&listener), 10)
            .unwrap();
        client
            .add_holders_changed_listener(Arc::new(DirectExecutor), Arc::clone(&listener), 10)
            .unwrap();
        lock_result(&state.listener, "listener")
            .unwrap()
            .as_ref()
            .unwrap()
            .r#onRoleHoldersChanged(ROLE_BROWSER, 10)
            .unwrap();
        assert_eq!(callbacks.load(Ordering::Relaxed), 1);
        client
            .remove_holders_changed_listener(&listener, 10)
            .unwrap();
        client
            .remove_holders_changed_listener(&listener, 10)
            .unwrap();
        assert_eq!(
            *lock_result(&state.calls, "calls").unwrap(),
            vec!["add-listener", "remove-listener"]
        );
    }
}
