// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! UserManagerService.LifeCycle phase550 and the original StatsManager pull callbacks.
use super::*;
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_content_settings_client::NativeSettingsIntClient;
use native_framework::native_stats_manager::{PullAtomWork, ScheduleOutcome, StatsPullAtomCallback, StatsPullExecutor};
use native_framework::native_stats_event_types::{Builder, StatsEvent};
use native_framework::native_handler_runtime::{CallbackFailure, HandlerError};
use std::error::Error;
use std::ffi::c_void;

mod resources { include!(concat!(env!("OUT_DIR"), "/user_stats_resource_ids.rs")); }
type PullError = Box<dyn Error + Send + Sync>;
const USER_INFO: i32 = 10152;
const MULTI_USER_INFO: i32 = 10160;

impl NativeUserAuthority {
    /// The original LifeCycle phase550 order. `is_device_upgrading` reads the same PMS owner
    /// only after partial-user cleanup. No additional readiness or whole-owner preflight applies.
    pub fn activity_manager_ready(self: &Arc<Self>, context: &NativeApplicationContext,
        settings: NativeSettingsIntClient,
        is_device_upgrading: impl FnOnce() -> Result<bool, String>) -> Result<(), PullError> {
        self.cleanup_partial_users()?;
        if is_device_upgrading().map_err(|error| dependency("Package.isDeviceUpgrading", error))? {
            self.cleanup_pre_created_users()?;
        }
        let manager = context.stats_manager()?;
        let background = native_framework::native_background_thread::BackgroundThread::process_shared()?;
        manager.set_pull_atom_callback_queued(USER_INFO, None,
            Arc::new(PullExecutor(background.executor())),
            Arc::new(PullCallback { owner: Arc::clone(self), context: context.clone(),
                settings: settings.clone() }))?;
        // The first callback remains registered if this second registration throws.
        manager.set_pull_atom_callback_queued(MULTI_USER_INFO, None,
            Arc::new(PullExecutor(background.executor())),
            Arc::new(PullCallback { owner: Arc::clone(self), context: context.clone(), settings }))?;
        *lock_unpoisoned(&self.phase) = UserServicePhase::ActivityManagerReady;
        Ok(())
    }
}

struct PullCallback {
    owner: Arc<NativeUserAuthority>,
    context: NativeApplicationContext,
    settings: NativeSettingsIntClient,
}
impl PullCallback {
    fn pull(&self, atom: i32, events: &mut Vec<StatsEvent>) -> Result<i32, PullError> {
        match atom {
            USER_INFO => {
                // getUsersInternal(true,true,true) completes names under the original users
                // lock. Running-unlocked is a later live state read for each selected user.
                let users = {
                    let registry = read_unpoisoned(&self.owner.registry);
                    registry.get_users(true, true, true).into_iter()
                        .map(|user| self.owner.names.user_with_name(&user)
                            .map_err(super::super::service_status))
                        .collect::<Result<Vec<_>, _>>()?
                };
                if users.len() > 1 {
                    for user in users {
                        let standard = user_type_for_stats(&user.user_type);
                        let unlocked = matches!(read_unpoisoned(&self.owner.registry)
                            .unlocked_state(user.id), UserUnlockedState::Unlocked);
                        let mut event = Builder::new_builder();
        event.set_atom_id(USER_INFO);
                        event.write_int(user.id).write_int(standard)
                            .write_string((standard == 0).then_some(user.user_type.as_str()))
                            .write_int(user.flags as i32).write_long(user.creation_time_millis)
                            .write_long(user.last_logged_in_time_millis).write_boolean(unlocked);
                        events.push(event.build());
                    }
                }
            },
            MULTI_USER_INFO => {
                if native_framework::native_user_manager::max_supported_users()? > 1 {
                    // Java evaluates these three arguments left to right; do not reuse either
                    // max-users read or supportsMultipleUsers across the subsequent operations.
                    let maximum = native_framework::native_user_manager::max_supported_users()?;
                    let switcher_enabled = self.is_user_switcher_enabled()?;
                    let supports_adding = native_framework::native_user_manager::supports_multiple_users()?
                        && !self.has_user_restriction("no_add_user")?;
                    let mut event = Builder::new_builder();
        event.set_atom_id(MULTI_USER_INFO);
                    event.write_int(maximum).write_boolean(switcher_enabled)
                        .write_boolean(supports_adding);
                    events.push(event.build());
                }
            },
            _ => {
                native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "UserManagerService",
                    &format!("Unexpected atom tag: {atom}"));
                return Ok(1); // PULL_SKIP
            },
        }
        Ok(0) // PULL_SUCCESS, including the original single-user/no-multiuser empty results.
    }

    fn is_user_switcher_enabled(&self) -> Result<bool, PullError> {
        let _resolver = self.context.content_resolver()?;
        let default = native_framework::native_system_resources_client::system_boolean_classified(
            resources::CONFIG_SHOWUSERSWITCHERBYDEFAULT)?;
        let setting = self.settings.global("user_switcher_enabled", i32::from(default))? != 0;
        Ok(native_framework::native_user_manager::supports_multiple_users()?
            && !self.has_user_restriction("no_user_switch")?
            && !native_framework::native_user_manager::is_device_in_demo_mode(&self.settings)?
            && setting)
    }

    fn has_user_restriction(&self, restriction: &str) -> Result<bool, PullError> {
        let caller = native_framework::native_binder_process::BinderTransactionContext::capture();
        // USER_ALL is passed to the original UMS method, whose mUserIds existence check comes
        // before permission checks. Do not replace this with an aggregate across all users.
        Ok(self.owner.has_user_restriction_for_user(UserCaller {
            uid: caller.calling_uid(), pid: caller.calling_pid(),
        }, restriction, -1)?)
    }
}
impl StatsPullAtomCallback for PullCallback {
    fn on_pull_atom(&self, atom: i32, events: &mut Vec<StatsEvent>) -> binder::Result<i32> {
        self.pull(atom, events).map_err(pull_status)
    }
}

fn user_type_for_stats(name: &str) -> i32 {
    match name {
        "android.os.usertype.full.SYSTEM" => 1,
        "android.os.usertype.full.SECONDARY" => 2,
        "android.os.usertype.full.GUEST" => 3,
        "android.os.usertype.full.DEMO" => 4,
        "android.os.usertype.full.RESTRICTED" => 5,
        "android.os.usertype.profile.MANAGED" => 6,
        "android.os.usertype.system.HEADLESS" => 7,
        "android.os.usertype.profile.CLONE" => 8,
        _ => 0,
    }
}

fn pull_status(error: PullError) -> binder::Status {
    let error = match error.downcast::<binder::Status>() {
        Ok(status) => return *status,
        Err(error) => error,
    };
    let error = match error.downcast::<CallbackFailure>() {
        Ok(failure) => return native_framework::native_binder_death::failure::callback_failure_to_status(*failure),
        Err(error) => error,
    };
    let error: PullError = match error.downcast::<native_framework::native_system_resources_client::ResourceReadError>() {
        Ok(mut resource) => {
            if let Some(original) = resource.original.take() {
                return binder::Status::new_service_specific_error_str(0, Some(&resource.message))
                    .with_local_exception(original);
            }
            resource
        },
        Err(error) => error,
    };
    // Unknown producers remain failures with their concrete cause and original description.
    // No exception class/stack is inferred; known Settings/Resources operations above retain
    // their original Throwable readout instead of hiding it in an untyped LocalException.
    native_framework::native_binder_death::failure::callback_failure_to_status(CallbackFailure::from_boxed(error))
}

struct PullExecutor(HandlerExecutor);
impl StatsPullExecutor for PullExecutor {
    fn execute(&self, work: PullAtomWork) -> ScheduleOutcome {
        // BackgroundThread.getHandler constructs an android.os.Handler (not a subclass).
        match self.0.execute_fallible_classified("android.os.Handler", move || {
            let result = work.run();
            if result.is_normal() { Ok(()) }
            else { Err(unsafe { CallbackFailure::from_uncaught(result.clone_failure()) }) }
        }) {
            Ok(()) => ScheduleOutcome::Accepted,
            Err(error) => ScheduleOutcome::Thrown(scheduler_failure(error)),
        }
    }
}
struct SchedulerFailure { _cause: HandlerError, description: String }
fn scheduler_failure(error: HandlerError) -> native_thread_client::UncaughtFailure {
    if let HandlerError::CallbackFailed(failure) = &error {
        if let Some(original) = failure.uncaught() { return original; }
    }
    unsafe extern "C" fn describe(pointer: *const c_void, output: *mut c_void,
        emit: unsafe extern "C" fn(*mut c_void, *const u8, usize)) {
        let text = &(*pointer.cast::<SchedulerFailure>()).description;
        emit(output, text.as_ptr(), text.len());
    }
    unsafe extern "C" fn release(pointer: *mut c_void) {
        drop(Box::from_raw(pointer.cast::<SchedulerFailure>()));
    }
    let description = error.to_string();
    let mut result = native_thread_client::UncaughtFailure::success();
    result.error = native_thread_client::Failure {
        payload: Box::into_raw(Box::new(SchedulerFailure { _cause: error, description })).cast(),
        destroy: Some(release), describe: Some(describe),
    };
    result
}
