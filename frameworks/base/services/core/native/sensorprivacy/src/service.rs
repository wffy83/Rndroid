// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SensorPrivacyService's own fields, permissions and query behavior.
//! Original construction/publication and user callbacks are in lifecycle.rs. Normal completion
//! still requires reminder/toggle operations and the preceding system-service authorities.
#![allow(missing_docs)]
mod listeners;
mod binder_service;
mod state_changes;
mod local_service;
mod lifecycle;
mod call_state;
mod camera_light;
#[cfg(native_services_image)]
use crate::native_activity_manager_service::ActivityManagerLocalServiceLease as ActivityManagerInternal;
#[cfg(not(native_services_image))]
use native_framework::native_activity_manager_internal_client::ActivityManagerInternal;
pub use lifecycle::SensorPrivacyLifecycle;
pub(crate) use local_service::{CallError, LocalService};
use binder::{ExceptionCode, Interface, Status};
use native_framework::native_context_impl::NativeApplicationContext;
use crate::native_package_service::PackageSnapshotAuthority;
use crate::native_sensor_privacy_state::{Key, SensorPrivacyStateController};
use native_throwable_print_abi::{leaf, LocalExceptionReadout};
use native_throwable_text_abi::Description;
use std::sync::{Arc, Mutex, Weak, atomic::{AtomicI32, Ordering}};

mod r { include!(concat!(env!("OUT_DIR"), "/sensor_privacy_resource_ids.rs")); }
const OBSERVE: &str = "android.permission.OBSERVE_SENSOR_PRIVACY";
const MANAGE: &str = "android.permission.MANAGE_SENSOR_PRIVACY";
const OBSERVE_MESSAGE: &str = "Observing sensor privacy changes requires the following permission: android.permission.OBSERVE_SENSOR_PRIVACY";
const MANAGE_MESSAGE: &str = "Changing sensor privacy requires the following permission: android.permission.MANAGE_SENSOR_PRIVACY";

pub type Failure = Box<dyn std::error::Error + Send + Sync>;
pub type Result<T> = std::result::Result<T, Failure>;

// Throwable instances are produced here, not reconstructed from a Parcel code by callers.
static LEAF: LocalExceptionReadout = LocalExceptionReadout { print_no_args: None,
    describe: Some(leaf::native_throwable_leaf_describe_utf8),
    print_stack: Some(leaf::native_throwable_leaf_print),
    leaf_view: Some(leaf::native_throwable_leaf_view), java_error: false, thread_death: false, runtime_exception: true,
    root_view: None, get_cause: None, unknown_host: false, dead_system: false,
};
static INCOMPLETE_LEAF: LocalExceptionReadout = LocalExceptionReadout {
    describe: None, ..LEAF
};
fn exception(code: ExceptionCode, class: &'static str, message: &str) -> Status {
    extern "C" { fn native_stack_trace_capture() -> *mut std::ffi::c_void; }
    let trace = unsafe { native_stack_trace_capture() };
    let description = Description::utf8(class, Some(message));
    let readout = if description.code() == 0 { &LEAF } else { &INCOMPLETE_LEAF };
    let original = unsafe { binder::LocalException::from_owned(
        leaf::native_throwable_leaf_create(description, trace),
        (readout as *const LocalExceptionReadout).cast(),
        leaf::native_throwable_leaf_retain, leaf::native_throwable_leaf_release) };
    Status::new_exception_str(code, Some(message)).with_local_exception(original)
}

pub struct SensorPrivacyService {
    context: NativeApplicationContext,
    packages: PackageSnapshotAuthority,
    state: Arc<SensorPrivacyStateController>,
    users: crate::native_user_client::UserSnapshotAuthority,
    app_ops: Option<native_framework::native_appops_manager_internal_client::AppOpsManagerInternal>,
    settings: native_framework::native_content_settings_client::NativeSensorPrivacySettingsClient,
    app_ops_restriction_token: binder::SpIBinder,
    app_ops_manager: native_framework::native_context_impl::NativeContextAppOpsManager,
    _activity_manager: native_framework::native_context_impl::NativeContextActivityManager,
    // Original nullable LocalServices reference, selected once by the outer constructor.
    // Do not replace absence with a Binder service or a second AM authority.
    _activity_manager_internal: Option<ActivityManagerInternal>,
    _activity_task_manager: native_framework::native_context_impl::NativeContextActivityTaskManager,
    telephony_manager: Option<native_framework::native_context_impl::NativeContextTelephonyManager>,
    local: Mutex<Weak<LocalService>>,
    // Original outer service mCurrentUser. USER_NULL remains until onUserStarting, never 0
    // inferred from system_server UID, Context user or the state file's first entry.
    current_user: AtomicI32,
    listeners: listeners::Listeners,
}
impl SensorPrivacyService {
    /// Unpublished original fields only; caller must finish constructor registrations before
    /// any future SystemService.onStart/Binder publication. Does not imply service readiness.
    pub fn unpublished(context: NativeApplicationContext, packages: PackageSnapshotAuthority,
        users: crate::native_user_client::UserSnapshotAuthority,
        settings: native_framework::native_content_settings_client::NativeSensorPrivacySettingsClient) -> Result<Arc<Self>> {
        // Original outer field initializer, before the inner service/Handler construction.
        let app_ops_restriction_token = binder::binder_impl::Binder::new(()).as_binder();
        let app_ops_manager = context.appops_manager().map_err(|error| -> Failure {
            match error {
                native_framework::native_context_impl::NativeAppOpsConstructionError::Framework(status) => status.into(),
                native_framework::native_context_impl::NativeAppOpsConstructionError::Pending(message) => message.into(),
            }
        })?.ok_or("SensorPrivacy Context AppOpsManager is null")?;
        // Original outer constructor order: AppOps / its Internal / User Internal,
        // ActivityManager, AM Internal, ActivityTaskManager, TelephonyManager, PM Internal.
        // AppOps is resolved here from the shared LocalServices registry, not injected by the
        // host. Remaining User/Package direct adapters are separate construction debt.
        let app_ops = native_framework::native_appops_manager_internal_client::AppOpsManagerInternal::get();
        let activity_manager = context.activity_manager()?;
        let activity_manager_internal = ActivityManagerInternal::get();
        let activity_task_manager = context.activity_task_manager()?;
        let telephony_manager = context.telephony_manager()?;
        // The original Handler exists BEFORE getInstance restores the state singleton.
        let listeners = listeners::Listeners::new()?;
        let state = SensorPrivacyStateController::get_instance(&|| {
            users.get_user_ids()?.into_iter().map(|user| i32::try_from(user)
                .map_err(|error| -> Failure { error.into() })).collect()
        })?;
        let owner = Arc::new(Self { context, packages, state, users, app_ops, settings,
            app_ops_restriction_token, app_ops_manager, local: Mutex::new(Weak::new()),
            _activity_manager: activity_manager, _activity_manager_internal: activity_manager_internal,
            _activity_task_manager: activity_task_manager, telephony_manager,
            current_user: AtomicI32::new(-10_000), listeners });
        owner.correct_state_if_needed()?;
        // AppOps watchers and both receivers must still be registered next, before the
        // User restrictions and state listeners. This remains an unpublished constructor.
        Ok(owner)
    }
    /// Creates the original Binder around this same owner, without publishing it. The future
    /// lifecycle must retain this one Binder identity and finish constructor registrations.
    pub fn into_unpublished_binder(self: Arc<Self>) -> binder::SpIBinder {
        binder_service::new(self)
    }
    /// Own synchronous Handler on the process FgThread Looper, not FgThread's shared Handler.
    /// State listeners must be registered on this object at the original constructor end.
    pub fn state_callback_handler(&self) -> native_framework::native_handler_runtime::Handler {
        self.listeners.handler()
    }
    /// Original onStart creates this object AFTER publishing the Binder, then publishes it
    /// through LocalServices. Returning a handle here does not perform either publication.
    pub fn unpublished_local_service(self: &Arc<Self>) -> Arc<LocalService> {
        let local = Arc::new(LocalService::new(self.clone()));
        *self.local.lock().unwrap_or_else(|error| error.into_inner()) = Arc::downgrade(&local);
        local
    }
    /// Original state callback/user-switch restriction fan-out. All operations use the same
    /// AppOpsManagerInternal authority and the one outer-service Binder token.
    pub fn set_global_restriction(&self, sensor: i32, enabled: bool) -> Result<()> {
        let restrict = |code, value| -> Result<()> {
            self.app_ops.as_ref().ok_or_else(|| binder::Status::new_exception_str(
                binder::ExceptionCode::NULL_POINTER, Some("AppOpsManagerInternal is null")))?
                .set_global_restriction(code, value, &self.app_ops_restriction_token)
                .map_err(|error| match error {
                    native_framework::native_appops_manager_internal_client::CallError::Android(status) =>
                        Box::new(status) as Failure,
                    native_framework::native_appops_manager_internal_client::CallError::Native(message) => message.into(),
                })
        };
        match sensor {
            1 => {
                restrict(27, enabled)?;
                restrict(100, enabled)?;
                restrict(120, enabled)?;
                // Do not short-circuit the live Settings read when enabled is false.
                let allowed = self.settings.explicit_user_interaction_audio_allowed()?;
                restrict(121, enabled && !allowed)?;
            },
            2 => { restrict(26, enabled)?; restrict(101, enabled)?; },
            _ => {},
        }
        Ok(())
    }
    pub fn set_sensor_privacy(&self, enabled: bool) -> Result<()> {
        self.enforce_manage_permission()?;
        self.state.set_all_sensor_state(enabled);
        Ok(())
    }
    pub fn add_sensor_privacy_listener(self: &Arc<Self>, listener: Option<binder::SpIBinder>, toggle: bool) -> Result<()> {
        self.enforce_observe_permission()?;
        let listener = listener.ok_or_else(|| listener_null(toggle))?;
        self.listeners.add(self, listener, toggle)
    }
    pub fn remove_sensor_privacy_listener(&self, listener: Option<&binder::SpIBinder>, toggle: bool) -> Result<()> {
        self.enforce_observe_permission()?;
        let listener = listener.ok_or_else(|| listener_null(toggle))?;
        self.listeners.remove(listener, toggle)
    }
    pub fn notify_all_sensor_privacy_listeners(&self, enabled: bool) -> Result<()> {
        self.listeners.notify_all(enabled)
    }
    /// Only the original broadcast portion; dispatch to LocalService/global restrictions and
    /// current-user filtering must precede this call, state-changed activity follows it.
    pub fn notify_toggle_sensor_privacy_listeners(&self, toggle_type: i32, sensor: i32, enabled: bool) -> Result<()> {
        self.listeners.notify_toggle(toggle_type, sensor, enabled)
    }
    fn enforce(&self, permission: &str, message: &str) -> Result<()> {
        if self.context.check_calling_or_self_permission(permission)? == 0 { return Ok(()); }
        Err(exception(ExceptionCode::SECURITY, "java.lang.SecurityException", message).into())
    }
    pub fn enforce_manage_permission(&self) -> Result<()> { self.enforce(MANAGE, MANAGE_MESSAGE) }
    pub fn enforce_observe_permission(&self) -> Result<()> {
        // Resource and internal Package lookup precede permission checking even for uid1000.
        let system_ui = self.context.context_string_classified(r::CONFIG_SYSTEMUI)?;
        let system_ui_uid = self.packages.internal_system_package_uid(&system_ui)?;
        // Rust's signed remainder matches Java UserHandle.getAppId, including INVALID_UID=-1.
        if (binder::ThreadState::get_calling_uid() as i32) % 100_000 == system_ui_uid % 100_000 {
            return Ok(());
        }
        self.enforce(OBSERVE, OBSERVE_MESSAGE)
    }
    pub fn is_sensor_privacy_enabled(&self) -> Result<bool> {
        self.enforce_observe_permission()?;
        Ok(self.state.get_all_sensor_state())
    }
    pub fn is_toggle_sensor_privacy_enabled(&self, toggle_type: i32, sensor: i32) -> Result<bool> {
        self.enforce_observe_permission()?;
        Ok(self.is_toggle_enabled_internal(self.current_user.load(Ordering::Relaxed), toggle_type, sensor))
    }
    pub fn is_combined_toggle_sensor_privacy_enabled(&self, sensor: i32) -> Result<bool> {
        // Preserve the original short circuit AND repeated permission evaluation if software
        // privacy is disabled; no combined cached answer or single permission check.
        Ok(self.is_toggle_sensor_privacy_enabled(1, sensor)?
            || self.is_toggle_sensor_privacy_enabled(2, sensor)?)
    }
    pub fn show_sensor_use_dialog(&self, sensor: i32) -> Result<()> {
        if binder::ThreadState::get_calling_uid() != 1000 {
            return Err(exception(ExceptionCode::SECURITY, "java.lang.SecurityException",
                "Can only be called by the system uid").into());
        }
        if !self.is_combined_toggle_sensor_privacy_enabled(sensor)? { return Ok(()); }
        // The authorized diagnostic may report this missing UI path, never fake its success.
        // Normal phase-500 admission remains closed until the original enqueue/reminder owner
        // is connected; a disabled sensor takes the genuine AOSP no-dialog branch above.
        Err("SensorPrivacy enqueueSensorUseReminderDialogAsync is not implemented".into())
    }
    pub fn is_toggle_enabled_internal(&self, user_id: i32, toggle_type: i32, sensor: i32) -> bool {
        self.state.get_state(Key { toggle_type, user_id, sensor }).enabled()
    }
    pub fn supports_sensor_toggle(&self, toggle_type: i32, sensor: i32) -> Result<bool> {
        // No observe/manage permission check in this original method; resources remain live.
        let id = match (toggle_type, sensor) {
            (1, 1) => r::CONFIG_SUPPORTSMICTOGGLE,
            (1, 2) => r::CONFIG_SUPPORTSCAMTOGGLE,
            (2, 1) => r::CONFIG_SUPPORTSHARDWAREMICTOGGLE,
            (2, 2) => r::CONFIG_SUPPORTSHARDWARECAMTOGGLE,
            _ => return Err(exception(ExceptionCode::ILLEGAL_ARGUMENT, "java.lang.IllegalArgumentException",
                &format!("Invalid arguments. toggleType={toggle_type} sensor={sensor}")).into()),
        };
        Ok(self.context.context_boolean_classified(id)?)
    }
}

fn listener_null(toggle: bool) -> Status {
    let (code, class) = if toggle { (ExceptionCode::ILLEGAL_ARGUMENT, "java.lang.IllegalArgumentException") }
        else { (ExceptionCode::NULL_POINTER, "java.lang.NullPointerException") };
    exception(code, class, "listener cannot be null")
}
