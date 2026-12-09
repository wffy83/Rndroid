// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ServiceImplHelper for AppSearch's local initialize/schema/put
//! ingress. Identity, unlocked-user membership and callback catches remain in
//! this same service owner; Package/User/Context authority is called directly.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::executors::{ExecutorManager, Work};
use framework_permission_aidl::aidl::android::content::AttributionSourceState::AttributionSourceState;
use native_framework::{
    native_binder_process::{BinderCallingIdentity, BinderTransactionContext},
    native_context_impl::{NativeApplicationContext, NativeContextUserManager},
    native_monitor_client::Monitor,
};
use native_framework::native_app_search_manager::{
    model::AppSearchResult,
    service::{BatchReceiver, ResultReceiver, ResultValue},
    session::throwable_to_result,
};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex, MutexGuard};

type Result<T> = std::result::Result<T, CallbackFailure>;
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
fn text(value: impl AsRef<str>) -> Vec<u16> {
    value.as_ref().to_utf16_vec()
}
fn user_string(user: i32) -> String {
    format!("UserHandle{{{user}}}")
}
fn status(value: binder::Status) -> CallbackFailure {
    native_binder_failure_sdk::status_to_callback_failure(value)
}

/// Original helper allocation created at AppSearchManagerService.onStart,
/// after its Binder publication and PackageManager field assignment.
pub struct ServiceImplHelper {
    context: NativeApplicationContext,
    user_manager: Option<NativeContextUserManager>,
    executor_manager: Arc<ExecutorManager>,
    unlocked_monitor: Monitor,
    unlocked_users: Mutex<Vec<i32>>,
}
impl ServiceImplHelper {
    /// Original new operation on this owner's actual fields/objects.
    pub fn new(
        context: NativeApplicationContext,
        executor_manager: Arc<ExecutorManager>,
    ) -> Result<Arc<Self>> {
        // Java allows a null UserManager field at construction and throws only
        // when a missing manager is actually dereferenced by isUserLocked.
        let user_manager = context.user_manager().map_err(status)?;
        Ok(Arc::new(Self {
            context,
            user_manager,
            executor_manager,
            unlocked_monitor: Monitor::new(),
            unlocked_users: Mutex::new(Vec::new()),
        }))
    }
    /// Original synchronized membership update, independent of UserManager's
    /// live state cache and of the per-user executor/instance maps.
    pub fn set_user_is_locked(&self, user: i32, is_locked: bool) {
        let _monitor = self.unlocked_monitor.enter();
        let mut users = lock(&self.unlocked_users);
        if is_locked {
            users.retain(|value| *value != user);
        } else if !users.contains(&user) {
            users.push(user);
        }
    }
    /// Original is user locked operation on this owner's actual fields/objects.
    pub fn is_user_locked(&self, user: i32) -> Result<bool> {
        let _monitor = self.unlocked_monitor.enter();
        if lock(&self.unlocked_users).contains(&user) {
            return Ok(false);
        }
        // Keep the original logical monitor across this cache/Binder query;
        // release only the short Native field borrow before making it.
        let manager = self
            .user_manager
            .as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        manager
            .is_user_unlocking_or_unlocked(user)
            .map(|value| !value)
            .map_err(status)
    }
    /// Original verify user unlocked operation on this owner's actual fields/objects.
    pub fn verify_user_unlocked(&self, user: i32) -> Result<()> {
        if self.is_user_locked(user)? {
            return Err(native_throwable_sdk::illegal_state_message(Some(&text(
                format!("{} is locked or not running.", user_string(user)),
            ))));
        }
        Ok(())
    }
    /// Original capture-before-clear and finally restore. AttributionSource's
    /// enforceCallingUid deliberately observes the cleared identity here, while
    /// package equality/cross-user checks use the captured incoming UID/PID.
    pub fn verify_incoming_call(&self, caller: &AttributionSourceState, user: i32) -> Result<i32> {
        let transaction = BinderTransactionContext::capture();
        let pid = transaction.calling_pid();
        let uid = transaction.calling_uid() as i32;
        let _identity = BinderCallingIdentity::clear();
        self.verify_caller(uid, caller)?;
        let package = caller
            .r#packageName
            .as_deref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let target = self.handle_incoming_user(package, user, pid, uid)?;
        self.verify_user_unlocked(target)?;
        Ok(target)
    }
    fn verify_caller(&self, uid: i32, caller: &AttributionSourceState) -> Result<()> {
        native_framework::native_attribution_source_client::enforce_calling_uid(caller)?;
        let context = self.context.create_context_as_user(uid / 100_000, 0)?;
        let package = caller
            .r#packageName
            .as_deref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let manager = context
            .package_manager()
            .map_err(status)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let claimed_uid = manager.appsearch_package_uid(package)?.unwrap_or(-1);
        if claimed_uid != uid {
            return Err(native_throwable_sdk::security_message(Some(&text(
                format!(
                    "Specified calling package [{package}] does not match the calling uid {uid}"
                ),
            ))));
        }
        // Original verifyNotInstantApp obtains the Context manager again; its
        // same Context-local cache supplies the same APM allocation.
        let manager = context
            .package_manager()
            .map_err(status)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if manager.is_instant_app(package)? {
            return Err(native_throwable_sdk::security_message(Some(&text(format!(
                "Caller not allowed to create AppSearch session; userHandle={}, callingPackage={package}",
                user_string(context.registration_user_id()))))));
        }
        Ok(())
    }
    fn handle_incoming_user(&self, package: &str, target: i32, pid: i32, uid: i32) -> Result<i32> {
        if uid / 100_000 == target {
            return Ok(target);
        }
        if target < 0 {
            return Err(native_throwable_sdk::illegal_argument_message(Some(&text(
                format!("Call does not support special user {}", user_string(target)),
            ))));
        }
        const PERMISSION: &str = "android.permission.INTERACT_ACROSS_USERS_FULL";
        if self
            .context
            .check_permission(Some(PERMISSION), pid, uid)
            .map_err(status)?
            == 0
        {
            // The original package-context construction and its checked
            // NameNotFoundException are distinct from PackageUid/isInstantApp.
            match self
                .context
                .create_package_context_as_user(package, 0, target)
            {
                Ok(Some(_)) => return Ok(target),
                Err(error)
                    if !native_throwable_sdk::has_catch_membership(
                        &error,
                        native_throwable_sdk::CatchMembership::NameNotFound,
                    ) =>
                {
                    return Err(error)
                }
                Ok(None) | Err(_) => {
                    return Err(native_throwable_sdk::security_message(Some(&text(
                        format!("Package: {package} haven't installed for user {target}"),
                    ))))
                }
            }
        }
        Err(native_throwable_sdk::security_message(Some(&text(format!(
            "Permission denied while calling from uid {uid} with {}; Requires permission: {PERMISSION}",
            user_string(target))))))
    }
    /// Original verify with result operation on this owner's actual fields/objects.
    pub fn verify_with_result(
        &self,
        caller: &AttributionSourceState,
        user: i32,
        callback: &Arc<dyn ResultReceiver>,
    ) -> Result<Option<i32>> {
        match self.verify_incoming_call(caller, user) {
            Ok(user) => Ok(Some(user)),
            Err(error) => {
                invoke_result(callback, throwable_to_result(&error)?)?;
                Ok(None)
            }
        }
    }
    /// Original verify with batch operation on this owner's actual fields/objects.
    pub fn verify_with_batch<T>(
        &self,
        caller: &AttributionSourceState,
        user: i32,
        callback: &Arc<dyn BatchReceiver<T>>,
    ) -> Result<Option<i32>> {
        match self.verify_incoming_call(caller, user) {
            Ok(user) => Ok(Some(user)),
            Err(error) => {
                invoke_error(callback, throwable_to_result(&error)?)?;
                Ok(None)
            }
        }
    }
    /// Original executeLambdaForUserAsync non-rate-limited branch. The try
    /// covers executor acquisition and execute; a caught enqueue throw invokes
    /// the error callback but still returns true, as the original method does.
    pub fn execute_with_result(
        &self,
        user: i32,
        callback: &Arc<dyn ResultReceiver>,
        package: &str,
        kind: i32,
        work: Work,
    ) -> Result<bool> {
        match self
            .executor_manager
            .user_executor(user)
            .and_then(|executor| executor.execute_for_package(work, package, kind))
        {
            Ok(true) => (),
            Ok(false) => {
                invoke_result(
                    callback,
                    AppSearchResult::failed(10, Some(text("AppSearch rate limit reached."))),
                )?;
                return Ok(false);
            }
            Err(error) => invoke_result(callback, throwable_to_result(&error)?)?,
        }
        Ok(true)
    }
    /// Original execute with batch operation on this owner's actual fields/objects.
    pub fn execute_with_batch<T>(
        &self,
        user: i32,
        callback: &Arc<dyn BatchReceiver<T>>,
        package: &str,
        kind: i32,
        work: Work,
    ) -> Result<bool> {
        match self
            .executor_manager
            .user_executor(user)
            .and_then(|executor| executor.execute_for_package(work, package, kind))
        {
            Ok(true) => (),
            Ok(false) => {
                invoke_error(
                    callback,
                    AppSearchResult::failed(10, Some(text("AppSearch rate limit reached."))),
                )?;
                return Ok(false);
            }
            Err(error) => invoke_error(callback, throwable_to_result(&error)?)?,
        }
        Ok(true)
    }
}
fn log_remote(error: &CallbackFailure, message: &str) -> Result<()> {
    let readout = native_throwable_sdk::borrowed_readout(error).ok_or_else(|| error.clone())?;
    unsafe {
        native_log_output::write_exception_utf16(
            0,
            6,
            &text("AppSearchServiceUtil"),
            &text(message),
            readout,
        )
        .map(|_| ())
    }
}
fn remote_catch(result: Result<()>, message: &str) -> Result<()> {
    match result {
        Err(error) if native_binder_death::is_remote_callback_failure(&error) => {
            log_remote(&error, message)
        }
        other => other,
    }
}
/// Original invoke result operation on this owner's actual fields/objects.
pub(crate) fn invoke_result(
    callback: &Arc<dyn ResultReceiver>,
    result: AppSearchResult<ResultValue>,
) -> Result<()> {
    remote_catch(
        callback.on_result(result),
        "Unable to send result to the callback",
    )
}
/// Original invoke batch operation on this owner's actual fields/objects.
pub(crate) fn invoke_batch<T>(
    callback: &Arc<dyn BatchReceiver<T>>,
    result: native_framework::native_app_search_manager::model::BatchResult<T>,
) -> Result<()> {
    remote_catch(
        callback.on_result(result),
        "Unable to send result to the callback",
    )
}
/// Original invoke error operation on this owner's actual fields/objects.
pub(crate) fn invoke_error<T>(
    callback: &Arc<dyn BatchReceiver<T>>,
    result: AppSearchResult<()>,
) -> Result<()> {
    remote_catch(
        callback.on_system_error(result),
        "Unable to send error to the callback",
    )
}
