// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Independently loadable SettingsProvider system-process image.
//!
//! The generic ActivityThread image descriptor proves the exact package/ISA/artifact identity.
//! This owner-specific table then consumes one endpoint-scoped set of typed callbacks and builds
//! the real Settings provider host inside the DSO. No Settings state or Rust trait object crosses
//! the C ABI.

use native_binder_process::BinderCallingIdentity;
use native_handler_runtime::CallbackFailure;
use native_content_provider_image_abi as provider_image;
use native_content_types::{ContentAttribution, ContentCall, ContentQuery, ContentUri, ContentValue};
use native_settings_provider::{
    DeviceConfigSystemPackageAuthority, NativeSettingsProvider, SettingsIdentifierCryptoAuthority,
    SettingsNotificationScheduler, SettingsNotificationTask, SettingsTable,
    SettingsStateBootstrapAuthority, NativeSettingsStateBootstrap,
};
use native_settings_provider_service::{
    DeviceConfigWriteAllowlistAuthority, NativeSettingsContentDependencies,
    NativeSettingsProviderSystemProcessDependencies, NativeSettingsProviderSystemProcessHost,
    NativeSettingsServiceDependencies, SettingsIncomingUserAuthority,
    SettingsMutationEffect, SettingsMutationOperation, SettingsMutationPolicyAuthority,
    SettingsMutationPublicationAuthority, SettingsProviderPackageAuthority,
    SettingsProviderPermissionAuthority, SettingsPublicationTable,
    SettingsShellCurrentUserAuthority, SettingsShellUserAuthority,
    SettingsRegistryStartup, SettingsUserRestrictionsListener, SettingsStartupBroadcastListener,
};
use std::ffi::c_void;
use std::collections::BTreeSet;
use std::mem::size_of;
use std::ptr;
use std::slice;
use std::str;
use std::sync::{Arc, Mutex, MutexGuard};

mod settings_api_policy_data;
mod fallback_job;
use settings_api_policy_data::*;

const ABI_VERSION: u32 = 3;
const OK: i32 = 0;
const INVALID_ARGUMENT: i32 = 1;
const OWNER_FAILURE: i32 = 2;
const LIFECYCLE_FAILURE: i32 = 3;
const ERROR_CAPACITY: usize = 1024;
const PACKAGE: &str = "com.android.providers.settings";
const PROCESS: &str = "system";
const CLASS: &str = "com.android.providers.settings.SettingsProvider";
const AUTHORITY: &str = "settings";
const SYSTEM_UID: u32 = 1000;
const PER_USER_RANGE: u32 = 100_000;
const FIRST_APPLICATION_UID: u32 = 10_000;
const ROOT_APP_ID: u32 = 0;
const SYSTEM_APP_ID: u32 = 1_000;
const SHELL_APP_ID: u32 = 2_000;
const WRITE_SETTINGS: &str = "android.permission.WRITE_SETTINGS";
const READ_PRIVILEGED_PHONE_STATE: &str = "android.permission.READ_PRIVILEGED_PHONE_STATE";
const MULTI_SIM_DATA_CALL_SUBSCRIPTION: &str = "multi_sim_data_call";
const ENFORCE_READ_PERMISSION_FOR_MULTI_SIM_DATA_CALL: u64 = 172_670_679;
const DEVICE_PROVISIONED: &str = "device_provisioned";
const USER_SETUP_COMPLETE: &str = "user_setup_complete";

#[repr(C)]
#[derive(Clone, Copy)]
struct Utf8View {
    data: *const u8,
    size: usize,
}

impl Utf8View {
    const fn literal(value: &'static str) -> Self {
        Self {
            data: value.as_ptr(),
            size: value.len(),
        }
    }
}

#[repr(C)]
struct ErrorBuffer {
    data: *mut u8,
    capacity: usize,
    size: usize,
}

#[repr(C)]
struct ScheduledTask {
    context: *mut c_void,
    run: Option<unsafe extern "C" fn(*mut c_void) -> *mut c_void>,
    destroy: Option<unsafe extern "C" fn(*mut c_void)>,
}

#[repr(C)]
struct NotificationResult {
    failure: *mut c_void,
    security_exception: u8,
    reserved: [u8; 7],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RestrictionsCallback {
    context: *mut c_void,
    on_change: Option<unsafe extern "C" fn(
        *mut c_void, i32, *const Utf8View, usize, *const Utf8View, usize, *mut ErrorBuffer,
    ) -> i32>,
    destroy: Option<unsafe extern "C" fn(*mut c_void)>,
}

type RegisterRestrictions = unsafe extern "C" fn(
    *mut c_void, RestrictionsCallback, *mut ErrorBuffer,
) -> i32;

#[repr(C)]
#[derive(Clone, Copy)]
struct BroadcastCallback {
    context: *mut c_void,
    on_receive: Option<unsafe extern "C" fn(
        *mut c_void, Utf8View, Utf8View, u8, BytesView, i32, *mut ErrorBuffer,
    ) -> i32>,
    destroy: Option<unsafe extern "C" fn(*mut c_void)>,
}

type RegisterUserReceiver = unsafe extern "C" fn(
    *mut c_void, BroadcastCallback, *const Utf8View, usize, *mut u8, *mut ErrorBuffer,
) -> i32;
type RegisterPackageMonitor = unsafe extern "C" fn(
    *mut c_void, BroadcastCallback, i32, u8, *mut u8, *mut ErrorBuffer,
) -> i32;


#[repr(C)]
struct MutableBytes {
    data: *mut u8,
    size: usize,
}

#[repr(C)]
struct MutableUserIds {
    data: *mut i32,
    capacity: u32,
}

#[repr(C)]
struct BytesView {
    data: *const u8,
    size: usize,
}

#[repr(C)]
#[derive(Default)]
struct PackageFacts {
    struct_size: u32,
    target_sdk_version: u32,
    uid: u32,
    is_system_app: u8,
    is_signed_with_platform_key: u8,
    is_test_only: u8,
    is_instant_app: u8,
    is_privileged_app: u8,
    is_persistent: u8,
    is_available: u8,
    reserved: [u8; 1],
}

type Schedule = unsafe extern "C" fn(*mut c_void, ScheduledTask, *mut ErrorBuffer) -> i32;
type FillRandom = unsafe extern "C" fn(*mut c_void, MutableBytes, *mut ErrorBuffer) -> i32;
type HmacSha256 =
    unsafe extern "C" fn(*mut c_void, BytesView, BytesView, MutableBytes, *mut ErrorBuffer) -> i32;
type CheckPermission =
    unsafe extern "C" fn(*mut c_void, Utf8View, i32, u32, *mut u8, *mut ErrorBuffer) -> i32;
type PackageBool =
    unsafe extern "C" fn(*mut c_void, Utf8View, u32, *mut u8, *mut ErrorBuffer) -> i32;
type GetPackageFacts =
    unsafe extern "C" fn(*mut c_void, Utf8View, i32, *mut PackageFacts, *mut ErrorBuffer) -> i32;
type VisitBootPackages = unsafe extern "C" fn(
    *mut c_void, Utf8View, *const BootPackage, usize, *mut ErrorBuffer,
) -> i32;
type GetBootPackages = unsafe extern "C" fn(
    *mut c_void, *mut c_void, VisitBootPackages, *mut ErrorBuffer,
) -> i32;
type VisitSsaidUids = unsafe extern "C" fn(*mut c_void, *const u32, usize, *mut ErrorBuffer) -> i32;
type GetSsaidUids = unsafe extern "C" fn(
    *mut c_void, i32, *mut c_void, VisitSsaidUids, *mut ErrorBuffer,
) -> i32;

#[repr(C)]
struct BootPackage {
    name: Utf8View,
    facts: PackageFacts,
}
type IncomingUser =
    unsafe extern "C" fn(*mut c_void, i32, u32, i32, *mut i32, *mut ErrorBuffer) -> i32;
type Restricted = unsafe extern "C" fn(
    *mut c_void,
    Utf8View,
    i32,
    Utf8View,
    u8,
    u32,
    *mut u8,
    *mut ErrorBuffer,
) -> i32;
type NoteWrite = unsafe extern "C" fn(
    *mut c_void,
    u32,
    Utf8View,
    Utf8View,
    u8,
    *mut i32,
    *mut ErrorBuffer,
) -> i32;
type Notify = unsafe extern "C" fn(*mut c_void, Utf8View, i32) -> NotificationResult;
type ReportNotificationSecurity = unsafe extern "C" fn(*mut c_void, Utf8View, *mut c_void) -> *mut c_void;
type StringEffect = unsafe extern "C" fn(*mut c_void, Utf8View, *mut ErrorBuffer) -> i32;
type CurrentUser = unsafe extern "C" fn(*mut c_void, *mut i32, *mut ErrorBuffer) -> i32;
type UserExists = unsafe extern "C" fn(*mut c_void, i32, *mut u8, *mut ErrorBuffer) -> i32;
type ProfileParent =
    unsafe extern "C" fn(*mut c_void, i32, *mut i32, *mut u8, *mut ErrorBuffer) -> i32;
type UserIds = unsafe extern "C" fn(*mut c_void, MutableUserIds, *mut u32, *mut ErrorBuffer) -> i32;
type I32Bool = unsafe extern "C" fn(*mut c_void, i32, *mut u8, *mut ErrorBuffer) -> i32;
type ProfileIds =
    unsafe extern "C" fn(*mut c_void, i32, MutableUserIds, *mut u32, *mut ErrorBuffer) -> i32;
type CompatBool = unsafe extern "C" fn(*mut c_void, u64, u32, *mut u8, *mut ErrorBuffer) -> i32;

#[repr(C)]
struct DependencyOperations {
    struct_size: u32,
    abi_version: u32,
    context: *mut c_void,
    release_context: Option<unsafe extern "C" fn(*mut c_void)>,
    schedule_main_task: Option<Schedule>,
    fill_secure_random: Option<FillRandom>,
    hmac_sha256: Option<HmacSha256>,
    check_permission: Option<CheckPermission>,
    package_belongs_to_uid: Option<PackageBool>,
    get_package_facts: Option<GetPackageFacts>,
    get_boot_packages: Option<GetBootPackages>,
    get_ssaid_package_uids: Option<GetSsaidUids>,
    handle_incoming_user: Option<IncomingUser>,
    current_user_id: Option<CurrentUser>,
    user_exists: Option<UserExists>,
    is_user_setting_restricted: Option<Restricted>,
    profile_parent: Option<ProfileParent>,
    get_alive_user_ids: Option<UserIds>,
    is_user_running: Option<I32Bool>,
    get_profile_ids_with_disabled: Option<ProfileIds>,
    is_compat_change_enabled: Option<CompatBool>,
    note_write_settings_app_op: Option<NoteWrite>,
    notify_content_change: Option<Notify>,
    report_notification_security: Option<ReportNotificationSecurity>,
    backup_data_changed: Option<StringEffect>,
    register_user_restrictions_listener: Option<RegisterRestrictions>,
    register_user_receiver: Option<RegisterUserReceiver>,
    register_package_monitor: Option<RegisterPackageMonitor>,
    fail_registration: Option<unsafe extern "C" fn(*mut c_void, Utf8View) -> !>,
    read_default_resource: Option<default_resources::ReadDefaultResource>,
    supported_modems: Option<default_resources::SupportedModems>,
    open_default_xml: Option<default_resources::OpenDefaultXml>,
    database_path: Option<default_resources::DatabasePath>,
    string_argument: Option<default_resources::StringArgument>,
    is_device_upgrading: Option<upgrade_effects::IsDeviceUpgrading>,
    legacy_ssaid_packages: Option<upgrade_effects::LegacySsaidPackages>,
    query_accessibility_services: Option<upgrade_effects::QueryAccessibilityServices>,
}

#[path = "image_default_resources.rs"]
mod default_resources;
#[path = "image_upgrade_effects.rs"]
mod upgrade_effects;

#[repr(C)]
struct ConstructRequest {
    struct_size: u32,
    reserved: u32,
    endpoint_id: u64,
    max_supported_users: u32,
    uid: u32,
    user_id: i32,
    reserved2: u32,
    package_generation: u64,
    package_name: Utf8View,
    process_name: Utf8View,
    class_name: Utf8View,
    authority: Utf8View,
    dependencies: *const DependencyOperations,
    provider_operations: *mut *const provider_image::OperationsV3,
    original_failure: *mut *mut c_void,
}

#[repr(C)]
struct AttachInfo {
    struct_size: u32,
    reserved: u32,
    endpoint_id: u64,
    uid: u32,
    user_id: i32,
    package_generation: u64,
    package_name: Utf8View,
    process_name: Utf8View,
    class_name: Utf8View,
    authority: Utf8View,
    direct_boot_aware: u8,
    single_user: u8,
    exported: u8,
    multiprocess: u8,
}

#[repr(C)]
/// Frozen SettingsProvider system-process host operation table.
pub struct ImageOperations {
    struct_size: u32,
    abi_version: u32,
    package_name: Utf8View,
    process_name: Utf8View,
    class_name: Utf8View,
    authority: Utf8View,
    construct: Option<
        unsafe extern "C" fn(*const ConstructRequest, *mut *mut c_void, *mut ErrorBuffer) -> i32,
    >,
    attach_info:
        Option<unsafe extern "C" fn(*mut c_void, *const AttachInfo, *mut ErrorBuffer) -> i32>,
    on_create: Option<unsafe extern "C" fn(*mut c_void) -> *mut c_void>,
    acknowledge_publication:
        Option<unsafe extern "C" fn(*mut c_void, u64, *mut ErrorBuffer) -> i32>,
    detach: Option<unsafe extern "C" fn(*mut c_void, u64, *mut ErrorBuffer) -> i32>,
    start_user: Option<unsafe extern "C" fn(*mut c_void, i32, *mut ErrorBuffer) -> i32>,
    stop_user: Option<unsafe extern "C" fn(*mut c_void, i32, *mut ErrorBuffer) -> i32>,
    remove_user: Option<unsafe extern "C" fn(*mut c_void, i32, *mut ErrorBuffer) -> i32>,
    destroy: Option<unsafe extern "C" fn(*mut c_void)>,
}

struct DependencyLease {
    system_packages: Mutex<BTreeSet<String>>,
    operations: DependencyOperations,
    max_supported_users: u32,
    // Same original Provider superclass. Weak inward metadata avoids a new ownership cycle;
    // an actual main-H task acquires its strong target before it is accepted by the queue.
    superclass: once_cell::sync::OnceCell<std::sync::Weak<native_content_provider_client::ContentProvider>>,
}

unsafe impl Send for DependencyLease {}
unsafe impl Sync for DependencyLease {}

impl Drop for DependencyLease {
    fn drop(&mut self) {
        if let Some(release) = self.operations.release_context {
            unsafe { release(self.operations.context) };
        }
    }
}

#[derive(Clone)]
struct Dependencies(Arc<DependencyLease>);

struct PackageSnapshot {
    uid: u32,
    target_sdk_version: u32,
    is_system_app: bool,
    is_signed_with_platform_key: bool,
    is_test_only: bool,
    is_privileged_app: bool,
    is_persistent: bool,
}

impl PackageSnapshot {
    fn is_settings_system_package(&self) -> bool {
        self.uid < FIRST_APPLICATION_UID
            || (self.is_persistent && self.is_system_app)
            || self.is_signed_with_platform_key
    }
}

type FallibleNotificationTask = Box<dyn FnOnce() -> Result<(), CallbackFailure> + Send>;
struct ScheduledTaskOwner(Option<FallibleNotificationTask>);

unsafe extern "C" fn run_scheduled_task(context: *mut c_void) -> *mut c_void {
    if context.is_null() {
        return ptr::null_mut();
    }
    let mut owner = unsafe { Box::from_raw(context.cast::<ScheduledTaskOwner>()) };
    if let Some(task) = owner.0.take() {
        return task().err().map_or(ptr::null_mut(), CallbackFailure::into_owned_handle);
    }
    ptr::null_mut()
}

unsafe extern "C" fn destroy_scheduled_task(context: *mut c_void) {
    if !context.is_null() {
        drop(unsafe { Box::from_raw(context.cast::<ScheduledTaskOwner>()) });
    }
}

impl SettingsNotificationScheduler for Dependencies {
    fn schedule(&self, task: SettingsNotificationTask) -> Result<(), String> {
        self.schedule_fallible(Box::new(move || { task(); Ok(()) }))
    }
}

impl Dependencies {
    fn schedule_fallible(&self, task: FallibleNotificationTask) -> Result<(), String> {
        let raw = Box::into_raw(Box::new(ScheduledTaskOwner(Some(task)))).cast();
        let scheduled = ScheduledTask {
            context: raw,
            run: Some(run_scheduled_task),
            destroy: Some(destroy_scheduled_task),
        };
        let result = self.call(|ops, error| unsafe {
            ops.schedule_main_task.expect("validated callback")(ops.context, scheduled, error)
        });
        if result.is_err() {
            unsafe { destroy_scheduled_task(raw) };
        }
        result
    }
}

impl SettingsProviderPermissionAuthority for Dependencies {
    fn check_permission(&self, permission: &str, pid: i32, uid: u32) -> Result<bool, String> {
        self.call_bool(|ops, out, error| unsafe {
            ops.check_permission.expect("validated callback")(
                ops.context,
                view(permission),
                pid,
                uid,
                out,
                error,
            )
        })
    }
}

impl DeviceConfigSystemPackageAuthority for Dependencies {
    fn is_system_package(&self, package: &str) -> Result<bool, String> {
        self.is_system_package_for_user(package, 0)
    }
}

impl SettingsProviderPackageAuthority for Dependencies {
    fn cache_system_packages(&self) -> Result<(), String> {
        let _identity = BinderCallingIdentity::clear();
        self.call(|ops, error| unsafe {
            ops.get_boot_packages.expect("validated callback")(
                ops.context, self as *const Self as *mut c_void, cache_boot_packages, error,
            )
        })
    }
    fn package_belongs_to_uid(&self, package: &str, uid: u32) -> Result<bool, String> {
        self.call_bool(|ops, out, error| unsafe {
            ops.package_belongs_to_uid.expect("validated callback")(
                ops.context,
                view(package),
                uid,
                out,
                error,
            )
        })
    }

    fn is_system_package_for_user(&self, package: &str, user: i32) -> Result<bool, String> {
        if matches!(package, "root" | "com.android.shell") { return Ok(false); }
        if lock(&self.0.system_packages).contains(package) { return Ok(true); }
        let _identity = BinderCallingIdentity::clear();
        Ok(self.find_package_facts(package, user)?.map_or(false, |facts| facts.is_settings_system_package()))
    }
}

impl SettingsRegistryStartup for Dependencies {
    fn fail_registration(&self, detail: &str) -> ! {
        unsafe { self.0.operations.fail_registration.expect("validated callback")(
            self.0.operations.context, view(detail),
        ) }
    }
    fn register_broadcast_receivers(
        &self, user: Arc<dyn SettingsStartupBroadcastListener>,
        package: Arc<dyn SettingsStartupBroadcastListener>,
    ) -> Result<(), String> {
        let actions = [view("android.intent.action.USER_REMOVED"), view("android.intent.action.USER_STOPPED")];
        self.register_broadcast_target(user, |ops, target, taken, error| unsafe {
            ops.register_user_receiver.expect("validated callback")(
                ops.context, target, actions.as_ptr(), actions.len(), taken, error,
            )
        })?;
        self.register_broadcast_target(package, |ops, target, taken, error| unsafe {
            ops.register_package_monitor.expect("validated callback")(
                ops.context, target, -1, 1, taken, error,
            )
        })
    }

    fn register_user_restrictions_listener(
        &self, listener: Arc<dyn SettingsUserRestrictionsListener>,
    ) -> Result<(), String> {
        let owner = Box::into_raw(Box::new(listener)).cast();
        let result = self.call(|ops, error| unsafe {
            ops.register_user_restrictions_listener.expect("validated callback")(
                ops.context, RestrictionsCallback {
                    context: owner, on_change: Some(restrictions_changed),
                    destroy: Some(destroy_restrictions_listener),
                }, error,
            )
        });
        // On failure the registering side still owns the callback, even if validation failed.
        // Success transfers it to User's permanent registry and its exact image-lifetime pin.
        if result.is_err() { unsafe { destroy_restrictions_listener(owner) }; }
        result
    }

    fn synchronize_ssaid(
        &self, authority: &NativeSettingsProvider, bootstrap: &dyn SettingsStateBootstrapAuthority,
    ) -> Result<(), CallbackFailure> {
        for user in self.alive_user_ids().map_err(native_settings_provider_service::settings_provider_startup_boundary)? {
            let mut uids = BTreeSet::<u32>::new();
            self.call(|ops, error| unsafe {
                ops.get_ssaid_package_uids.expect("validated callback")(
                    ops.context, user, &mut uids as *mut BTreeSet<u32> as *mut c_void,
                    collect_ssaid_uids, error,
                )
            }).map_err(native_settings_provider_service::settings_provider_startup_boundary)?;
            if !self.user_exists(user).map_err(native_settings_provider_service::settings_provider_startup_boundary)? {
                return Err(native_settings_provider_service::settings_provider_startup_boundary(format!(
                    "SettingsRegistry requested user {user} no longer exists")));
            }
            authority.initialize_settings_user_for_startup(user, bootstrap)
                .map_err(|error| error.into_callback_failure())?;
            authority.reconcile_ssaid_uids(user, &uids).map_err(|error| error.into_callback_failure())?;
        }
        Ok(())
    }

    fn user_exists_for_settings_registry(&self, user_id: i32) -> Result<bool, String> {
        self.user_exists(user_id)
    }
}

unsafe extern "C" fn destroy_restrictions_listener(context: *mut c_void) {
    if !context.is_null() {
        drop(unsafe { Box::from_raw(context.cast::<Arc<dyn SettingsUserRestrictionsListener>>()) });
    }
}

unsafe extern "C" fn destroy_broadcast_listener(context: *mut c_void) {
    if !context.is_null() {
        drop(unsafe { Box::from_raw(context.cast::<Arc<dyn SettingsStartupBroadcastListener>>()) });
    }
}

unsafe extern "C" fn startup_broadcast_received(
    context: *mut c_void, action: Utf8View, data_uri: Utf8View, has_data: u8,
    payload: BytesView, sending_user: i32, error: *mut ErrorBuffer,
) -> i32 {
    ffi_status(error, OWNER_FAILURE, || {
        let listener = unsafe { context.cast::<Arc<dyn SettingsStartupBroadcastListener>>().as_ref() }
            .ok_or_else(|| "null Settings broadcast listener".to_owned())?;
        if has_data > 1 || (has_data == 0 && data_uri.size != 0)
            || payload.size > isize::MAX as usize || (payload.size != 0 && payload.data.is_null()) {
            return Err("invalid Settings broadcast input".to_owned());
        }
        // Reuse the bounded UTF-8 view reader; it does not interpret producer payload bytes.
        let names = [action, data_uri];
        let names = unsafe { restriction_keys(names.as_ptr(), names.len())? };
        let payload = if payload.size == 0 { &[] } else { unsafe {
            slice::from_raw_parts(payload.data, payload.size)
        } };
        listener.on_broadcast(&names[0], (has_data != 0).then_some(names[1].as_str()), payload, sending_user)
    })
}

unsafe extern "C" fn restrictions_changed(
    context: *mut c_void, user: i32,
    current: *const Utf8View, current_count: usize,
    previous: *const Utf8View, previous_count: usize, error: *mut ErrorBuffer,
) -> i32 {
    ffi_status(error, OWNER_FAILURE, || {
        let listener = unsafe { context.cast::<Arc<dyn SettingsUserRestrictionsListener>>().as_ref() }
            .ok_or_else(|| "null Settings restrictions listener".to_owned())?;
        let current = unsafe { restriction_keys(current, current_count)? };
        let previous = unsafe { restriction_keys(previous, previous_count)? };
        listener.on_restrictions_changed(user, &current, &previous)
    })
}

unsafe fn restriction_keys(views: *const Utf8View, count: usize) -> Result<Vec<String>, String> {
    if count > isize::MAX as usize / size_of::<Utf8View>() || (count != 0 && views.is_null()) {
        return Err("invalid User restriction snapshot".to_owned());
    }
    let views = if count == 0 { &[] } else { unsafe { slice::from_raw_parts(views, count) } };
    views.iter().map(|view| {
        if view.size > isize::MAX as usize || (view.size != 0 && view.data.is_null()) {
            return Err("invalid User restriction name".to_owned());
        }
        let bytes = if view.size == 0 { &[] } else { unsafe { slice::from_raw_parts(view.data, view.size) } };
        str::from_utf8(bytes).map(str::to_owned)
            .map_err(|_| "User restriction name is not UTF-8".to_owned())
    }).collect()
}

unsafe extern "C" fn collect_ssaid_uids(
    context: *mut c_void, uids: *const u32, count: usize, error: *mut ErrorBuffer,
) -> i32 {
    ffi_status(error, OWNER_FAILURE, || {
        let target = unsafe { context.cast::<BTreeSet<u32>>().as_mut() }
            .ok_or_else(|| "null SSAID UID collector".to_owned())?;
        if count > isize::MAX as usize / size_of::<u32>() || (count != 0 && uids.is_null()) {
            return Err("invalid SSAID UID snapshot".to_owned());
        }
        let uids = if count == 0 { &[] } else { unsafe { slice::from_raw_parts(uids, count) } };
        if uids.iter().any(|uid| *uid > i32::MAX as u32) {
            return Err("SSAID UID exceeds Android signed range".to_owned());
        }
        target.extend(uids.iter().copied());
        Ok(())
    })
}

impl SettingsIncomingUserAuthority for Dependencies {
    fn handle_incoming_settings_user(
        &self,
        pid: i32,
        uid: u32,
        requested: i32,
    ) -> Result<i32, String> {
        self.call_i32(|ops, out, error| unsafe {
            ops.handle_incoming_user.expect("validated callback")(
                ops.context,
                pid,
                uid,
                requested,
                out,
                error,
            )
        })
    }
}

impl DeviceConfigWriteAllowlistAuthority for Dependencies {
    fn has_writable_namespace_prefix(&self, flag: &str) -> Result<bool, String> {
        Ok(DEVICE_CONFIG_WRITABLE_PREFIXES
            .iter()
            .any(|prefix| flag.starts_with(prefix)))
    }
    fn is_adb_writable_flag(&self, flag: &str) -> Result<bool, String> {
        Ok(DEVICE_CONFIG_ADB_WRITABLE_FLAGS
            .binary_search(&flag)
            .is_ok())
    }
}

impl SettingsMutationPolicyAuthority for Dependencies {
    fn moved_table_for_name(&self, name: &str) -> Result<Option<SettingsTable>, String> {
        // API-34 computeTableForSetting applies every moved-key set in this exact sequence,
        // regardless of the URI's starting table. Deliberately do not turn this into a
        // first-match expression: HTTP_PROXY occurs in both System moved sets and must finish in
        // Global after first passing through Secure.
        let mut resolved = None;
        if contains(SYSTEM_MOVED_TO_SECURE, name) {
            resolved = Some(SettingsTable::Secure);
        }
        if contains(SYSTEM_MOVED_TO_GLOBAL, name) {
            resolved = Some(SettingsTable::Global);
        }
        if contains(SECURE_MOVED_TO_GLOBAL, name) {
            resolved = Some(SettingsTable::Global);
        }
        if contains(GLOBAL_MOVED_TO_SECURE, name) {
            resolved = Some(SettingsTable::Secure);
        }
        if contains(GLOBAL_MOVED_TO_SYSTEM, name) {
            resolved = Some(SettingsTable::System);
        }
        Ok(resolved)
    }

    fn enforce_setting_readable(
        &self,
        table: SettingsTable,
        user: i32,
        name: &str,
        pid: i32,
        uid: u32,
        package: &str,
    ) -> Result<(), String> {
        let app_id = uid % PER_USER_RANGE;
        if app_id < FIRST_APPLICATION_UID {
            return Ok(());
        }
        let facts = self.package_facts(package, (uid / PER_USER_RANGE) as i32)?;
        if facts.is_system_app || facts.is_signed_with_platform_key {
            return Ok(());
        }
        if !facts.is_test_only {
            let (all, readable, max_sdk) = readable_policy(table)?;
            if contains(all, name) && !contains(readable, name) {
                return Err(format!("Settings key <{name}> is not readable"));
            }
            if let Some((_, maximum)) = max_sdk.iter().find(|(key, _)| *key == name) {
                if facts.target_sdk_version > *maximum {
                    return Err(format!(
                        "Settings key <{name}> is only readable through targetSdk {maximum}"
                    ));
                }
            }
        }
        if name == MULTI_SIM_DATA_CALL_SUBSCRIPTION
            && self.compat_change_enabled(ENFORCE_READ_PERMISSION_FOR_MULTI_SIM_DATA_CALL, uid)?
            && !self.check_permission(READ_PRIVILEGED_PHONE_STATE, pid, uid)?
        {
            return Err(format!(
                "access to {MULTI_SIM_DATA_CALL_SUBSCRIPTION} requires {READ_PRIVILEGED_PHONE_STATE}"
            ));
        }
        let _ = user;
        Ok(())
    }

    fn check_and_note_write_settings(
        &self,
        pid: i32,
        uid: u32,
        package: &str,
        attribution: Option<&str>,
    ) -> Result<bool, String> {
        let mode = self.call_i32(|ops, out, error| unsafe {
            ops.note_write_settings_app_op.expect("validated callback")(
                ops.context,
                uid,
                view(package),
                view(attribution.unwrap_or("")),
                attribution.is_some().into(),
                out,
                error,
            )
        })?;
        match mode {
            0 => Ok(true),
            3 => self.check_permission(WRITE_SETTINGS, pid, uid),
            1 | 2 | 4 => Ok(false),
            _ => Err(format!(
                "AppOps returned invalid WRITE_SETTINGS mode {mode}"
            )),
        }
    }

    fn is_setting_restricted_for_user(
        &self,
        name: &str,
        user: i32,
        value: Option<&str>,
        uid: u32,
    ) -> Result<bool, String> {
        let _identity = BinderCallingIdentity::clear();
        self.call_bool(|ops, out, error| unsafe {
            ops.is_user_setting_restricted.expect("validated callback")(
                ops.context,
                view(name),
                user,
                view(value.unwrap_or("")),
                value.is_some().into(),
                uid,
                out,
                error,
            )
        })
    }

    fn enforce_restricted_system_mutation(
        &self,
        operation: SettingsMutationOperation,
        name: &str,
        user: i32,
        uid: u32,
        package: &str,
    ) -> Result<(), String> {
        let app_id = uid % PER_USER_RANGE;
        if matches!(app_id, ROOT_APP_ID | SYSTEM_APP_ID | SHELL_APP_ID) {
            return Ok(());
        }
        match operation {
            SettingsMutationOperation::Insert | SettingsMutationOperation::Update
                if contains(SYSTEM_PUBLIC, name) =>
            {
                return Ok(())
            }
            SettingsMutationOperation::Delete
                if contains(SYSTEM_PUBLIC, name) || contains(SYSTEM_PRIVATE, name) =>
            {
                return Err("You cannot delete system defined secure settings.".to_owned())
            }
            _ => {}
        }
        let facts = self.package_facts(package, user)?;
        if facts.is_privileged_app || facts.target_sdk_version <= 22 {
            return Ok(());
        }
        if contains(SYSTEM_PRIVATE, name) {
            Err("You cannot change private secure settings.".to_owned())
        } else {
            Err("You cannot keep your settings in the secure settings.".to_owned())
        }
    }

    fn resolve_owning_user(
        &self,
        authority: &NativeSettingsProvider,
        table: SettingsTable,
        user: i32,
        name: &str,
    ) -> Result<i32, String> {
        if table == SettingsTable::Global || user == 0 {
            return Ok(if table == SettingsTable::Global {
                0
            } else {
                user
            });
        }
        let parent = self.profile_parent(user)?;
        if parent == user {
            return Ok(user);
        }
        if table == SettingsTable::System {
            if let Some((_, dependency)) = SYSTEM_CLONE_FROM_PARENT_ON_VALUE
                .iter()
                .find(|(setting, _)| *setting == name)
            {
                let enabled = {
                    let _identity = BinderCallingIdentity::clear();
                    authority
                        .settings_record(SettingsTable::Secure, user, dependency)
                        .map_err(|error| error.to_string())?
                        .and_then(|record| record.value)
                        .as_deref()
                        == Some("1")
                };
                if enabled {
                    return Ok(parent);
                }
            }
            if contains(SYSTEM_CLONE_TO_MANAGED, name) {
                return Ok(parent);
            }
        } else if table == SettingsTable::Secure && contains(SECURE_CLONE_TO_MANAGED, name) {
            return Ok(parent);
        }
        Ok(user)
    }

    fn is_critical_setting(&self, table: SettingsTable, name: &str) -> Result<bool, String> {
        Ok(matches!(
            (table, name),
            (SettingsTable::Global, DEVICE_PROVISIONED)
                | (SettingsTable::Secure, USER_SETUP_COMPLETE)
        ))
    }
}

impl SettingsMutationPublicationAuthority for Dependencies {
    fn publish_settings_mutation(
        &self,
        authority: &NativeSettingsProvider,
        effect: SettingsMutationEffect,
    ) -> Result<(), String> {
        self.publish_notification_targets(authority, &effect)?;
        let dependencies = self.clone();
        let authority = authority.clone();
        let superclass = self.0.superclass.get().and_then(std::sync::Weak::upgrade)
            .ok_or_else(|| "SettingsProvider superclass retired before MyHandler acceptance".to_owned())?;
        self.schedule_fallible(Box::new(move || {
            dependencies.call(|ops, error| unsafe {
                ops.backup_data_changed.expect("validated callback")(
                    ops.context,
                    view(PACKAGE),
                    error,
                )
            }).map_err(|error| CallbackFailure::from_boxed(error.into()))?;
            // Original MSG_NOTIFY_DATA_CHANGED suffix: BackupManager must succeed first.
            fallback_job::schedule(&superclass, &authority)
        }))
    }
}

impl SettingsShellCurrentUserAuthority for Dependencies {
    fn current_user_id(&self) -> Result<i32, String> {
        self.call_i32(|ops, out, error| unsafe {
            ops.current_user_id.expect("validated callback")(ops.context, out, error)
        })
    }
}

impl SettingsShellUserAuthority for Dependencies {
    fn user_exists(&self, user: i32) -> Result<bool, String> {
        self.call_bool(|ops, out, error| unsafe {
            ops.user_exists.expect("validated callback")(ops.context, user, out, error)
        })
    }
}

impl SettingsIdentifierCryptoAuthority for Dependencies {
    fn fill_secure_random(&self, destination: &mut [u8]) -> Result<(), String> {
        if destination.is_empty() {
            return Err("Settings secure-random request was empty".to_owned());
        }
        self.call(|ops, error| unsafe {
            ops.fill_secure_random.expect("validated callback")(
                ops.context,
                MutableBytes {
                    data: destination.as_mut_ptr(),
                    size: destination.len(),
                },
                error,
            )
        })
    }

    fn hmac_sha256(&self, key: &[u8], payload: &[u8]) -> Result<[u8; 32], String> {
        let mut output = [0; 32];
        self.call(|ops, error| unsafe {
            ops.hmac_sha256.expect("validated callback")(
                ops.context,
                BytesView {
                    data: key.as_ptr(),
                    size: key.len(),
                },
                BytesView {
                    data: payload.as_ptr(),
                    size: payload.len(),
                },
                MutableBytes {
                    data: output.as_mut_ptr(),
                    size: output.len(),
                },
                error,
            )
        })?;
        Ok(output)
    }
}

impl Dependencies {
    fn register_broadcast_target(
        &self, listener: Arc<dyn SettingsStartupBroadcastListener>,
        register: impl FnOnce(&DependencyOperations, BroadcastCallback, *mut u8, *mut ErrorBuffer) -> i32,
    ) -> Result<(), String> {
        let context = Box::into_raw(Box::new(listener)).cast();
        let mut taken = 0_u8;
        let result = self.call(|ops, error| register(ops, BroadcastCallback {
            context, on_receive: Some(startup_broadcast_received), destroy: Some(destroy_broadcast_listener),
        }, &mut taken, error));
        // Context keeps its dispatcher on a partial registration failure. The explicit transfer
        // bit prevents freeing a target which it already retained even when AMS returns an error.
        if taken == 0 { unsafe { destroy_broadcast_listener(context) }; }
        if taken > 1 || (result.is_ok() && taken != 1) {
            return Err("invalid Settings receiver ownership transfer".to_owned());
        }
        result
    }

    fn package_facts(&self, package: &str, user: i32) -> Result<PackageSnapshot, String> {
        self.find_package_facts(package, user)?
            .ok_or_else(|| format!("Settings package {package:?} is unavailable for user {user}"))
    }

    fn find_package_facts(&self, package: &str, user: i32) -> Result<Option<PackageSnapshot>, String> {
        let mut facts = PackageFacts {
            struct_size: size_of::<PackageFacts>() as u32,
            ..PackageFacts::default()
        };
        self.call(|ops, error| unsafe {
            ops.get_package_facts.expect("validated callback")(
                ops.context,
                view(package),
                user,
                &mut facts,
                error,
            )
        })?;
        decode_package_facts(&facts)
    }

    fn compat_change_enabled(&self, change: u64, uid: u32) -> Result<bool, String> {
        self.call_bool(|ops, out, error| unsafe {
            ops.is_compat_change_enabled.expect("validated callback")(
                ops.context,
                change,
                uid,
                out,
                error,
            )
        })
    }

    fn profile_parent(&self, user: i32) -> Result<i32, String> {
        let _identity = BinderCallingIdentity::clear();
        let mut parent = 0;
        let mut has_parent = 0;
        self.call(|ops, error| unsafe {
            ops.profile_parent.expect("validated callback")(
                ops.context,
                user,
                &mut parent,
                &mut has_parent,
                error,
            )
        })?;
        if ffi_bool(has_parent)? {
            if parent < 0 {
                return Err("User returned a negative profile-parent ID".to_owned());
            }
            Ok(parent)
        } else {
            Ok(user)
        }
    }

    fn alive_user_ids(&self) -> Result<Vec<i32>, String> {
        self.user_id_snapshot(|ops, output, count, error| unsafe {
            ops.get_alive_user_ids.expect("validated callback")(ops.context, output, count, error)
        })
    }

    fn profile_ids_with_disabled(&self, user: i32) -> Result<Vec<i32>, String> {
        self.user_id_snapshot(|ops, output, count, error| unsafe {
            ops.get_profile_ids_with_disabled
                .expect("validated callback")(ops.context, user, output, count, error)
        })
    }

    fn user_id_snapshot(
        &self,
        callback: impl FnOnce(&DependencyOperations, MutableUserIds, *mut u32, *mut ErrorBuffer) -> i32,
    ) -> Result<Vec<i32>, String> {
        let capacity = self.0.max_supported_users;
        let mut users = vec![0; capacity as usize];
        let mut count = 0;
        self.call(|ops, error| {
            callback(
                ops,
                MutableUserIds {
                    data: users.as_mut_ptr(),
                    capacity,
                },
                &mut count,
                error,
            )
        })?;
        if count > capacity {
            return Err(format!(
                "User returned {count} IDs into a Settings buffer of {capacity}"
            ));
        }
        users.truncate(count as usize);
        if users.iter().any(|user| *user < 0) {
            return Err("User returned a negative concrete user ID".to_owned());
        }
        let mut unique = users.clone();
        unique.sort_unstable();
        if unique.windows(2).any(|pair| pair[0] == pair[1]) {
            return Err("User returned duplicate IDs in one snapshot".to_owned());
        }
        Ok(users)
    }

    fn publish_notification_targets(
        &self,
        authority: &NativeSettingsProvider,
        effect: &SettingsMutationEffect,
    ) -> Result<(), String> {
        let uri = format!(
            "content://settings/{}/{}",
            publication_table_name(effect.table),
            effect.name
        );
        match effect.table {
            SettingsPublicationTable::Global | SettingsPublicationTable::Config => {
                let _identity = BinderCallingIdentity::clear();
                for user in self.alive_user_ids()? {
                    let running = self.call_bool(|ops, out, error| unsafe {
                        ops.is_user_running.expect("validated callback")(
                            ops.context,
                            user,
                            out,
                            error,
                        )
                    })?;
                    if running {
                        self.schedule_uri_notification(uri.clone(), user)?;
                    }
                }
            }
            SettingsPublicationTable::System | SettingsPublicationTable::Secure => {
                self.schedule_uri_notification(uri.clone(), effect.user_id)?;
                let cloned = match effect.table {
                    SettingsPublicationTable::System => {
                        contains(SYSTEM_CLONE_TO_MANAGED, &effect.name)
                            || SYSTEM_CLONE_FROM_PARENT_ON_VALUE
                                .iter()
                                .any(|(name, _)| *name == effect.name)
                    }
                    SettingsPublicationTable::Secure => {
                        contains(SECURE_CLONE_TO_MANAGED, &effect.name)
                    }
                    _ => false,
                };
                if cloned {
                    for profile in self.profile_ids_with_disabled(effect.user_id)? {
                        if profile != effect.user_id {
                            let table = match effect.table {
                                SettingsPublicationTable::System => SettingsTable::System,
                                SettingsPublicationTable::Secure => SettingsTable::Secure,
                                _ => unreachable!("only per-user tables enumerate profiles"),
                            };
                            authority
                                .advance_cloned_notification_generation(
                                    table,
                                    profile,
                                    &effect.name,
                                )
                                .map_err(|error| error.to_string())?;
                            self.schedule_uri_notification(uri.clone(), profile)?;
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn schedule_uri_notification(&self, uri: String, user: i32) -> Result<(), String> {
        let dependencies = self.clone();
        self.schedule_fallible(Box::new(move || {
            let ops = &dependencies.0.operations;
            let result = unsafe {
                ops.notify_content_change.expect("validated callback")(ops.context, view(&uri), user)
            };
            // Adopt every actual failure before validating metadata, so even a malformed
            // callback cannot leak its transferred shared Runtime reference.
            let failure = (!result.failure.is_null()).then(|| unsafe {
                CallbackFailure::from_owned_handle(result.failure)
            });
            if result.reserved != [0; 7] || result.security_exception > 1
                || failure.is_none() && result.security_exception != 0
            {
                return Err(CallbackFailure::from_boxed(
                    "invalid SettingsProvider notification result".into()));
            }
            let Some(failure) = failure else { return Ok(()); };
            if result.security_exception == 0 {
                return Err(failure);
            }
            // SettingsRegistry.MyHandler catches only SecurityException at this notify call.
            // The shared logger consumes the original reference; its own unchecked printing
            // failure is not caught by this handler and follows the same returned-failure path.
            let message = format!("Failed to notify for {user}: {uri}");
            let logging_failure = unsafe {
                ops.report_notification_security.expect("validated callback")(
                    ops.context, view(&message), failure.into_owned_handle())
            };
            if logging_failure.is_null() { Ok(()) } else {
                Err(unsafe { CallbackFailure::from_owned_handle(logging_failure) })
            }
        }))
    }

    fn call(
        &self,
        callback: impl FnOnce(&DependencyOperations, *mut ErrorBuffer) -> i32,
    ) -> Result<(), String> {
        let mut bytes = [0u8; ERROR_CAPACITY];
        let mut error = ErrorBuffer {
            data: bytes.as_mut_ptr(),
            capacity: bytes.len(),
            size: 0,
        };
        let status = callback(&self.0.operations, &mut error);
        if status == OK {
            Ok(())
        } else {
            Err(callback_error(status, &error, &bytes))
        }
    }

    fn call_bool(
        &self,
        callback: impl FnOnce(&DependencyOperations, *mut u8, *mut ErrorBuffer) -> i32,
    ) -> Result<bool, String> {
        let mut output = 0u8;
        self.call(|ops, error| callback(ops, &mut output, error))?;
        match output {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err("owner callback returned a non-boolean value".to_owned()),
        }
    }

    fn call_i32(
        &self,
        callback: impl FnOnce(&DependencyOperations, *mut i32, *mut ErrorBuffer) -> i32,
    ) -> Result<i32, String> {
        let mut output = 0;
        self.call(|ops, error| callback(ops, &mut output, error))?;
        Ok(output)
    }
}

fn ffi_bool(value: u8) -> Result<bool, String> {
    match value {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err("owner returned a non-boolean package fact".to_owned()),
    }
}

fn decode_package_facts(facts: &PackageFacts) -> Result<Option<PackageSnapshot>, String> {
    if facts.struct_size != size_of::<PackageFacts>() as u32 || facts.reserved != [0; 1] {
        return Err("Package returned malformed Settings package facts".to_owned());
    }
    if !ffi_bool(facts.is_available)? {
        if facts.uid != 0 || facts.target_sdk_version != 0
            || facts.is_system_app != 0 || facts.is_signed_with_platform_key != 0
            || facts.is_test_only != 0 || facts.is_instant_app != 0
            || facts.is_privileged_app != 0 || facts.is_persistent != 0 {
            return Err("absent Package result contains application facts".to_owned());
        }
        return Ok(None);
    }
    let _is_instant_app = ffi_bool(facts.is_instant_app)?;
    Ok(Some(PackageSnapshot {
        uid: facts.uid,
        target_sdk_version: facts.target_sdk_version,
        is_system_app: ffi_bool(facts.is_system_app)?,
        is_signed_with_platform_key: ffi_bool(facts.is_signed_with_platform_key)?,
        is_test_only: ffi_bool(facts.is_test_only)?,
        is_privileged_app: ffi_bool(facts.is_privileged_app)?,
        is_persistent: ffi_bool(facts.is_persistent)?,
    }))
}

unsafe extern "C" fn cache_boot_packages(
    context: *mut c_void, setup: Utf8View, rows: *const BootPackage,
    count: usize, error: *mut ErrorBuffer,
) -> i32 {
    ffi_status(error, OWNER_FAILURE, || {
        let dependencies = unsafe { context.cast::<Dependencies>().as_ref() }
            .ok_or_else(|| "null Settings boot package visitor".to_owned())?;
        if count > isize::MAX as usize / size_of::<BootPackage>()
            || (count != 0 && rows.is_null()) {
            return Err("invalid Settings boot package rows".to_owned());
        }
        let rows = if count == 0 { &[] } else { unsafe { slice::from_raw_parts(rows, count) } };
        let decode_name = |name: Utf8View| -> Result<String, String> {
            if name.size > isize::MAX as usize || (name.size != 0 && name.data.is_null()) {
                return Err("invalid Settings boot package name".to_owned());
            }
            let bytes = if name.size == 0 { &[] } else {
                unsafe { slice::from_raw_parts(name.data, name.size) }
            };
            let name = str::from_utf8(bytes).map_err(|error| error.to_string())?;
            if name.contains('\0') { return Err("nul in Settings boot package name".to_owned()); }
            Ok(name.to_owned())
        };
        let mut packages = lock(&dependencies.0.system_packages);
        packages.insert("android".to_owned());
        let setup = decode_name(setup)?;
        if !setup.is_empty() { packages.insert(setup); }
        for row in rows {
            let name = decode_name(row.name)?;
            let facts = decode_package_facts(&row.facts)?
                .ok_or_else(|| "installed Package boot row has no ApplicationInfo".to_owned())?;
            if name.is_empty() { return Err("empty installed package name".to_owned()); }
            if !matches!(name.as_str(), "root" | "com.android.shell")
                && facts.is_settings_system_package() {
                packages.insert(name);
            }
        }
        Ok(())
    })
}

fn contains(values: &[&str], value: &str) -> bool {
    values.binary_search(&value).is_ok()
}

type ReadablePolicy = (
    &'static [&'static str],
    &'static [&'static str],
    &'static [(&'static str, u32)],
);

fn readable_policy(table: SettingsTable) -> Result<ReadablePolicy, String> {
    match table {
        SettingsTable::System => Ok((SYSTEM_ALL, SYSTEM_READABLE, SYSTEM_READABLE_MAX_SDK)),
        SettingsTable::Global => Ok((GLOBAL_ALL, GLOBAL_READABLE, GLOBAL_READABLE_MAX_SDK)),
        SettingsTable::Secure => Ok((SECURE_ALL, SECURE_READABLE, SECURE_READABLE_MAX_SDK)),
        SettingsTable::Ssaid => Err("SSAID has no public readable-settings policy".to_owned()),
    }
}

fn publication_table_name(table: SettingsPublicationTable) -> &'static str {
    match table {
        SettingsPublicationTable::System => "system",
        SettingsPublicationTable::Global => "global",
        SettingsPublicationTable::Secure => "secure",
        SettingsPublicationTable::Config => "config",
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Lifecycle {
    Constructed,
    Attached,
    Created,
    Published,
    Detached,
}

struct ImageInstance {
    endpoint_id: u64,
    package_generation: u64,
    host: NativeSettingsProviderSystemProcessHost,
    // Original superclass constructor result. Its Transport and mutable state are
    // resident in Framework; this APP retains only the public SDK reference.
    superclass: Arc<native_content_provider_client::ContentProvider>,
    endpoint: Arc<native_settings_provider_service::NativeSettingsContentProvider>,
    lifecycle: Mutex<Lifecycle>,
}

fn validate_dependencies(ops: &DependencyOperations) -> Result<(), String> {
    let callbacks = [
        ops.schedule_main_task.is_some(),
        ops.fill_secure_random.is_some(),
        ops.hmac_sha256.is_some(),
        ops.check_permission.is_some(),
        ops.package_belongs_to_uid.is_some(),
        ops.get_package_facts.is_some(),
        ops.get_boot_packages.is_some(),
        ops.get_ssaid_package_uids.is_some(),
        ops.handle_incoming_user.is_some(),
        ops.current_user_id.is_some(),
        ops.user_exists.is_some(),
        ops.is_user_setting_restricted.is_some(),
        ops.profile_parent.is_some(),
        ops.get_alive_user_ids.is_some(),
        ops.is_user_running.is_some(),
        ops.get_profile_ids_with_disabled.is_some(),
        ops.is_compat_change_enabled.is_some(),
        ops.note_write_settings_app_op.is_some(),
        ops.notify_content_change.is_some(),
        ops.report_notification_security.is_some(),
        ops.backup_data_changed.is_some(),
        ops.register_user_restrictions_listener.is_some(),
        ops.register_user_receiver.is_some(),
        ops.register_package_monitor.is_some(),
        ops.fail_registration.is_some(),
        ops.read_default_resource.is_some(),
        ops.supported_modems.is_some(),
        ops.open_default_xml.is_some(),
        ops.database_path.is_some(),
        ops.string_argument.is_some(),
        ops.is_device_upgrading.is_some(),
        ops.legacy_ssaid_packages.is_some(),
        ops.query_accessibility_services.is_some(),
    ];
    if callbacks.iter().any(|present| !present) {
        return Err("SettingsProvider dependency operation table is incomplete".to_owned());
    }
    Ok(())
}

unsafe extern "C" fn construct(
    request: *const ConstructRequest,
    output: *mut *mut c_void,
    error: *mut ErrorBuffer,
) -> i32 {
    ffi_status(error, INVALID_ARGUMENT, || {
        if request.is_null() || output.is_null() {
            return Err("null SettingsProvider construct argument".to_owned());
        }
        unsafe { *output = ptr::null_mut() };
        let request = unsafe { &*request };
        if request.struct_size != size_of::<ConstructRequest>() as u32
            || request.dependencies.is_null() || request.provider_operations.is_null()
            || request.original_failure.is_null()
        {
            return Err("invalid SettingsProvider construct request header".to_owned());
        }
        *request.provider_operations = ptr::null();
        *request.original_failure = ptr::null_mut();
        let dependency_header = unsafe { &*request.dependencies };
        if dependency_header.struct_size != size_of::<DependencyOperations>() as u32
            || dependency_header.abi_version != ABI_VERSION
            || dependency_header.context.is_null()
            || dependency_header.release_context.is_none()
        {
            return Err("invalid SettingsProvider dependency operation table header".to_owned());
        }
        let operations = unsafe { ptr::read(request.dependencies) };
        // The incoming host context is already transferred. This existing lease is
        // its ownership guard before any fallible superclass/body construction;
        // moving it into Dependencies below does not create a second release owner.
        let lease = Arc::new(DependencyLease {
            system_packages: Mutex::new(BTreeSet::new()),
            operations,
            max_supported_users: request.max_supported_users,
            superclass: once_cell::sync::OnceCell::new(),
        });
        // Implicit ContentProvider construction still precedes the actual subclass
        // body. Its original failure also retires the guarded host context exactly once.
        let superclass = native_content_provider_client::ContentProvider::new().map_err(|failure| {
            let diagnostic = failure.to_string();
            *request.original_failure = failure.into_owned_handle();
            diagnostic
        })?;
        let superclass = Arc::new(superclass);
        let _ = lease.superclass.set(Arc::downgrade(&superclass));
        validate_dependencies(&lease.operations)?;
        if request.reserved != 0
            || request.reserved2 != 0
            || request.endpoint_id == 0
            || request.max_supported_users == 0
            || request.uid != SYSTEM_UID
            || request.user_id != 0
            || request.package_generation == 0
            || !view_equals(request.package_name, PACKAGE)
            || !view_equals(request.process_name, PROCESS)
            || !view_equals(request.class_name, CLASS)
            || !view_equals(request.authority, AUTHORITY)
        {
            return Err("SettingsProvider construct tuple does not match package/process/UID/user/authority".to_owned());
        }
        let deps = Dependencies(lease);
        let shared: Arc<Dependencies> = Arc::new(deps);
        let build_id = rustutils::system_properties::read("ro.build.id")
            .map_err(|error| format!("read SettingsProvider build ID: {error}"))?
            .filter(|value| !value.is_empty())
            .ok_or_else(|| "SettingsProvider build ID is absent".to_owned())?;
        let bootstrap = Arc::new(
            NativeSettingsStateBootstrap::new(build_id, shared.clone(), shared.clone(), shared.clone(),
                shared.clone(), shared.clone())
                .map_err(|error| format!("construct Settings-owned bootstrap: {error}"))?,
        );
        let content = NativeSettingsContentDependencies {
            permissions: shared.clone(),
            packages: shared.clone(),
            incoming_users: shared.clone(),
            mutation_policy: shared.clone(),
            publications: shared.clone(),
            write_allowlist: shared.clone(),
        };
        let settings_service = NativeSettingsServiceDependencies {
            current_user: shared.clone(),
            users: shared.clone(),
        };
        let host = NativeSettingsProviderSystemProcessHost::construct_for_provider_factory(
            NativeSettingsProviderSystemProcessDependencies {
                endpoint_id: request.endpoint_id,
                max_supported_users: request.max_supported_users,
                bootstrap,
                startup: shared.clone(),
                notification_scheduler: shared,
                content,
                settings_service,
            },
        )?;
        let endpoint = host.content_provider_for_activity_thread(request.endpoint_id)?;
        let instance = Box::new(ImageInstance {
            endpoint_id: request.endpoint_id,
            package_generation: request.package_generation,
            host,
            superclass,
            endpoint,
            lifecycle: Mutex::new(Lifecycle::Constructed),
        });
        unsafe { *output = Box::into_raw(instance).cast() };
        *request.provider_operations = &PROVIDER_OPERATIONS;
        Ok(())
    })
}

unsafe extern "C" fn attach_info(
    instance: *mut c_void,
    info: *const AttachInfo,
    error: *mut ErrorBuffer,
) -> i32 {
    ffi_status(error, INVALID_ARGUMENT, || {
        let instance = unsafe { image_instance(instance)? };
        if info.is_null() {
            return Err("null SettingsProvider attachInfo".to_owned());
        }
        let info = unsafe { &*info };
        if info.struct_size != size_of::<AttachInfo>() as u32
            || info.reserved != 0
            || info.endpoint_id != instance.endpoint_id
            || info.uid != SYSTEM_UID
            || info.user_id != 0
            || info.package_generation != instance.package_generation
            || !view_equals(info.package_name, PACKAGE)
            || !view_equals(info.process_name, PROCESS)
            || !view_equals(info.class_name, CLASS)
            || !view_equals(info.authority, AUTHORITY)
            || info.direct_boot_aware != 1
            || info.single_user != 1
            || info.exported != 1
            || info.multiprocess != 0
        {
            return Err(
                "SettingsProvider attachInfo differs from the frozen manifest tuple".to_owned(),
            );
        }
        let mut lifecycle = lock(&instance.lifecycle);
        if *lifecycle != Lifecycle::Constructed {
            return Err("SettingsProvider attachInfo is not exact-once".to_owned());
        }
        *lifecycle = Lifecycle::Attached;
        Ok(())
    })
}

unsafe extern "C" fn on_create(instance: *mut c_void) -> *mut c_void {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let boundary = native_settings_provider_service::settings_provider_startup_boundary;
        let instance = unsafe { image_instance(instance).map_err(boundary)? };
        let attached = *lock(&instance.lifecycle) == Lifecycle::Attached;
        if !attached {
            return Err(boundary("SettingsProvider onCreate arrived outside attached phase".to_owned()));
        }
        // SettingsProvider.java onCreate's first Android action, before Handler/cache/migration.
        // The original process-shared Settings flag remains in Framework, not this APP image.
        #[cfg(target_os = "android")]
        unsafe { native_settings_set_in_system_server() };
        instance
            .host
            .publish_raw_services_from_on_create(instance.endpoint_id)?;
        *lock(&instance.lifecycle) = Lifecycle::Created;
        Ok::<(), CallbackFailure>(())
    }));
    match result {
        Ok(Ok(())) => ptr::null_mut(),
        Ok(Err(error)) => error.into_owned_handle(),
        Err(_) => native_settings_provider_service::settings_provider_startup_boundary(
            "SettingsProvider native onCreate unwound".to_owned()).into_owned_handle(),
    }
}

unsafe extern "C" fn acknowledge(
    instance: *mut c_void,
    endpoint: u64,
    error: *mut ErrorBuffer,
) -> i32 {
    ffi_status(error, LIFECYCLE_FAILURE, || {
        let instance = unsafe { image_instance(instance)? };
        let mut lifecycle = lock(&instance.lifecycle);
        if endpoint != instance.endpoint_id || *lifecycle != Lifecycle::Created {
            return Err(
                "SettingsProvider publication acknowledgement is not for the created endpoint"
                    .to_owned(),
            );
        }
        instance
            .host
            .acknowledge_after_activity_thread_publication(endpoint)?;
        *lifecycle = Lifecycle::Published;
        Ok(())
    })
}

unsafe extern "C" fn detach(instance: *mut c_void, endpoint: u64, error: *mut ErrorBuffer) -> i32 {
    ffi_status(error, LIFECYCLE_FAILURE, || {
        let instance = unsafe { image_instance(instance)? };
        let mut lifecycle = lock(&instance.lifecycle);
        if endpoint != instance.endpoint_id || *lifecycle == Lifecycle::Detached {
            return Err(
                "SettingsProvider detach is duplicate or for a different endpoint".to_owned(),
            );
        }
        instance
            .host
            .detach_after_activity_thread_provider_death(endpoint)?;
        *lifecycle = Lifecycle::Detached;
        Ok(())
    })
}

unsafe extern "C" fn start_user(instance: *mut c_void, user: i32, error: *mut ErrorBuffer) -> i32 {
    user_operation(instance, user, error, |host, user| {
        host.start_user_from_user_lifecycle(user)
    })
}
unsafe extern "C" fn stop_user(instance: *mut c_void, user: i32, error: *mut ErrorBuffer) -> i32 {
    user_operation(instance, user, error, |host, user| {
        host.stop_user_from_user_lifecycle(user)
    })
}
unsafe extern "C" fn remove_user(instance: *mut c_void, user: i32, error: *mut ErrorBuffer) -> i32 {
    user_operation(instance, user, error, |host, user| {
        host.remove_user_from_user_lifecycle(user)
    })
}

fn user_operation(
    instance: *mut c_void,
    user: i32,
    error: *mut ErrorBuffer,
    operation: impl FnOnce(&NativeSettingsProviderSystemProcessHost, i32) -> Result<(), String>,
) -> i32 {
    ffi_status(error, LIFECYCLE_FAILURE, || {
        let instance = unsafe { image_instance(instance)? };
        if *lock(&instance.lifecycle) != Lifecycle::Published {
            return Err("SettingsProvider user lifecycle arrived before publication".to_owned());
        }
        operation(&instance.host, user)
    })
}

unsafe extern "C" fn destroy(instance: *mut c_void) {
    if !instance.is_null() {
        drop(unsafe { Box::from_raw(instance.cast::<ImageInstance>()) });
    }
}

#[no_mangle]
/// Returns the immutable SettingsProvider system-process host operation table.
pub extern "C" fn native_settings_provider_system_process_image_get_v3() -> *const ImageOperations {
    &IMAGE_OPERATIONS
}

static IMAGE_OPERATIONS: ImageOperations = ImageOperations {
    struct_size: size_of::<ImageOperations>() as u32,
    abi_version: ABI_VERSION,
    package_name: Utf8View::literal(PACKAGE),
    process_name: Utf8View::literal(PROCESS),
    class_name: Utf8View::literal(CLASS),
    authority: Utf8View::literal(AUTHORITY),
    construct: Some(construct),
    attach_info: Some(attach_info),
    on_create: Some(on_create),
    acknowledge_publication: Some(acknowledge),
    detach: Some(detach),
    start_user: Some(start_user),
    stop_user: Some(stop_user),
    remove_user: Some(remove_user),
    destroy: Some(destroy),
};

unsafe impl Sync for ImageOperations {}

static PROVIDER_OPERATIONS: provider_image::OperationsV3 = provider_image::OperationsV3 {
    legacy: provider_image::OperationsV1 { struct_size: size_of::<provider_image::OperationsV3>() as u32,
        reserved: 0, domain: provider_image::DOMAIN, dispatch: Some(provider_dispatch) },
    attach: provider_attach, provider_name, query: provider_query, get_type: provider_get_type,
    insert: provider_insert, delete: provider_delete, superclass: provider_superclass,
    call: provider_call, provider_simple_name,
};

fn provider_boundary(message: impl Into<String>) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidInput, message.into()))
}
unsafe fn provider_instance<'a>(instance: *mut c_void) -> Result<&'a ImageInstance, CallbackFailure> {
    image_instance(instance).map_err(provider_boundary)
}
fn provider_finish(result: Result<(), CallbackFailure>) -> provider_image::Failure {
    match result {
        Ok(()) => provider_image::Failure::success(),
        Err(failure) => native_database_cursor_client::dispatch_failure(failure),
    }
}

// Only the already existing V1 mutation/file projection. This is an ephemeral
// decoder, not ContentProvider/Parcel/Bundle state and not an APP transport owner.
struct ProviderLegacyInput<'a> { bytes: &'a [u8], position: usize }
impl<'a> ProviderLegacyInput<'a> {
    fn new(bytes: &'a [u8]) -> Result<Self, CallbackFailure> {
        if bytes.len() > 1024 * 1024 { return Err(provider_boundary("Provider payload exceeds its existing V1 bound")); }
        Ok(Self { bytes, position: 0 })
    }
    fn take(&mut self, count: usize) -> Result<&'a [u8], CallbackFailure> {
        let end = self.position.checked_add(count).ok_or_else(|| provider_boundary("Provider offset overflow"))?;
        let value = self.bytes.get(self.position..end).ok_or_else(|| provider_boundary("truncated Provider payload"))?;
        self.position = end; Ok(value)
    }
    fn word(&mut self) -> Result<u32, CallbackFailure> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().expect("word")))
    }
    fn long(&mut self) -> Result<u64, CallbackFailure> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().expect("long")))
    }
    fn boolean(&mut self) -> Result<bool, CallbackFailure> {
        match self.take(1)?[0] { 0 => Ok(false), 1 => Ok(true),
            _ => Err(provider_boundary("invalid Provider boolean")) }
    }
    fn count(&mut self) -> Result<usize, CallbackFailure> {
        let count = self.word()? as usize;
        if count > self.bytes.len() { return Err(provider_boundary("Provider count exceeds payload bound")); }
        Ok(count)
    }
    fn data(&mut self) -> Result<&'a [u8], CallbackFailure> {
        let count = self.word()? as usize; self.take(count)
    }
    fn string(&mut self) -> Result<String, CallbackFailure> {
        let value = self.data()?;
        if value.contains(&0) { return Err(provider_boundary("Provider String contains NUL")); }
        str::from_utf8(value).map(str::to_owned).map_err(|_| provider_boundary("Provider String is not UTF-8"))
    }
    fn nullable_string(&mut self) -> Result<Option<String>, CallbackFailure> {
        if self.boolean()? { Ok(Some(self.string()?)) } else { Ok(None) }
    }
    fn attribution(&mut self) -> Result<ContentAttribution, CallbackFailure> {
        Ok(ContentAttribution { calling_pid: self.word()? as i32, calling_uid: self.word()?,
            calling_package: self.string()?, attribution_tag: self.nullable_string()?,
            attribution_source: None })
    }
    fn value(&mut self) -> Result<ContentValue, CallbackFailure> {
        Ok(match self.word()? {
            0 => ContentValue::Null,
            1 => ContentValue::String(self.string()?),
            2 => ContentValue::Integer(self.long()? as i64),
            3 => ContentValue::Float(f64::from_bits(self.long()?)),
            4 => ContentValue::Boolean(self.boolean()?),
            5 => ContentValue::Blob(self.data()?.to_vec()),
            6 => {
                let count = self.count()?;
                let mut values = Vec::new();
                for _ in 0..count {
                    values.push(if self.boolean()? {
                        let bytes = self.data()?;
                        if bytes.len() % 2 != 0 { return Err(provider_boundary("odd String[] UTF-16 length")); }
                        Some(bytes.chunks_exact(2).map(|unit| u16::from_le_bytes([unit[0], unit[1]])).collect())
                    } else { None });
                }
                ContentValue::StringArray(values)
            },
            11 => {
                let mut values = Vec::new();
                for _ in 0..self.count()? { values.push(self.word()? as i32); }
                ContentValue::IntArray(values)
            },
            // MemoryIntArray never entered this old byte carrier. It uses the
            // original typed call result above, including local retain/remote FD.
            _ => return Err(provider_boundary("unsupported existing mutation value tag")),
        })
    }
    fn values(&mut self) -> Result<native_content_types::ContentValues, CallbackFailure> {
        let count = self.count()?;
        let mut values = std::collections::BTreeMap::new();
        for _ in 0..count {
            let key = self.string()?;
            if values.insert(key, self.value()?).is_some() { return Err(provider_boundary("duplicate mutation key")); }
        }
        Ok(values)
    }
    fn arguments(&mut self) -> Result<Option<native_content_types::ContentArguments>, CallbackFailure> {
        if self.boolean()? { Ok(Some(native_content_types::ContentArguments(self.values()?))) } else { Ok(None) }
    }
    fn finish(self) -> Result<(), CallbackFailure> {
        if self.position == self.bytes.len() { Ok(()) } else { Err(provider_boundary("trailing Provider bytes")) }
    }
}
fn provider_mutation_result(value: native_content_types::ContentMutationResult) -> Result<Vec<u8>, CallbackFailure> {
    let mut output = value.affected_rows.to_le_bytes().to_vec();
    output.push(u8::from(value.inserted_uri.is_some()));
    if let Some(uri) = value.inserted_uri {
        let bytes = uri.encoded().as_bytes();
        let count = u32::try_from(bytes.len()).map_err(|_| provider_boundary("mutation URI exceeds V1 length"))?;
        output.extend_from_slice(&count.to_le_bytes()); output.extend_from_slice(bytes);
    }
    output.extend_from_slice(&value.generation.to_le_bytes());
    if output.len() > 1024 * 1024 { return Err(provider_boundary("mutation result exceeds V1 bound")); }
    Ok(output)
}
unsafe fn provider_attribution(value: *const provider_image::Attribution)
    -> Result<ContentAttribution, CallbackFailure> {
    let value = value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    Ok(ContentAttribution { calling_pid: value.pid, calling_uid: value.uid,
        calling_package: provider_image::string(value.package).map_err(provider_boundary)?,
        attribution_tag: if value.has_tag {
            Some(provider_image::string(value.tag).map_err(provider_boundary)?)
        } else { None }, attribution_source: None })
}
unsafe fn provider_text<'a>(value: &native_content_resolver_abi::Utf16String) -> Option<&'a [u16]> {
    if value.is_null { None } else if value.len == 0 { Some(&[]) }
    else { Some(slice::from_raw_parts(value.data, value.len)) }
}
fn provider_string(value: &[u16]) -> Result<String, CallbackFailure> {
    String::from_utf16(value).map_err(|_| provider_boundary("owner-typed Settings String is not UTF-8 representable"))
}
unsafe fn provider_strings(values: *const native_content_resolver_abi::Utf16String,
    length: usize, present: bool) -> Option<Vec<Option<Vec<u16>>>> {
    if !present { return None; }
    let values = if length == 0 { &[] } else { slice::from_raw_parts(values, length) };
    Some(values.iter().map(|value| provider_text(value).map(<[u16]>::to_vec)).collect())
}
unsafe fn provider_uri(reference: *const provider_image::UriReference) -> Result<ContentUri, CallbackFailure> {
    let reference = reference.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let spelling = native_uri_client::Uri::from_reference(reference).spelling()?;
    ContentUri::parse(provider_string(&spelling)?).map_err(|error| error.into_callback_failure())
}

// API: C:android.content.ContentProvider#<init>()
unsafe extern "C" fn provider_superclass(instance: *mut c_void) -> native_content_provider_abi::Reference {
    (*instance.cast::<ImageInstance>()).superclass.as_reference()
}
// This table's lifecycle reader already committed the exact APP attachInfo fields.
// The same original body, never a success stub, is reached from either typed reader.
// API: M:android.content.ContentProvider#onCreate()
unsafe extern "C" fn provider_attach(instance: *mut c_void, _input: *const provider_image::Attachment)
    -> provider_image::Failure {
    let failure = on_create(instance);
    if failure.is_null() { provider_image::Failure::success() }
    else { native_database_cursor_client::dispatch_failure(CallbackFailure::from_owned_handle(failure)) }
}
// API: M:android.content.ContentProvider#query(android.net.Uri,String[],String,String[],String)
unsafe extern "C" fn provider_name(instance: *mut c_void, output: *mut c_void,
    receive: provider_image::TextReceiver) -> provider_image::Failure {
    provider_finish((|| {
        provider_instance(instance)?;
        let name: Vec<u16> = CLASS.encode_utf16().collect();
        receive(output, native_database_cursor_client::Text { data: name.as_ptr(), length: name.len() });
        Ok(())
    })())
}
// API: M:android.content.ContentProvider#attachInfo(android.content.Context,android.content.pm.ProviderInfo)
unsafe extern "C" fn provider_simple_name(instance: *mut c_void, output: *mut c_void,
    receive: provider_image::TextReceiver) -> provider_image::Failure {
    provider_finish((|| {
        provider_instance(instance)?;
        let name: Vec<u16> = "SettingsProvider".encode_utf16().collect();
        receive(output, provider_image::Text { data: name.as_ptr(), length: name.len() });
        Ok(())
    })())
}
// API: M:android.content.ContentProvider#call(String,String,String,android.os.Bundle), M:android.content.ContentProvider#call(String,String,android.os.Bundle)
unsafe extern "C" fn provider_call(instance: *mut c_void, attribution: *const provider_image::Attribution,
    input: *const provider_image::Call, output: *mut c_void, receive: provider_image::CallReceiver)
    -> provider_image::Failure {
    provider_finish((|| {
        let instance = provider_instance(instance)?;
        let input = input.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let attribution = provider_attribution(attribution)?;
        let call = ContentCall {
            authority: provider_image::string(input.authority).map_err(provider_boundary)?,
            method: provider_image::string(input.method).map_err(provider_boundary)?,
            argument: if input.has_argument { Some(provider_image::string(input.argument).map_err(provider_boundary)?) }
                else { None },
            extras: provider_image::arguments(input.extras, input.extras_len, input.has_extras)
                .map_err(provider_boundary)?,
        };
        let result = instance.endpoint.call(&attribution, &call).map_err(|error| error.into_callback_failure())?;
        if let Some(result) = result {
            let values = provider_image::BundleView::new(result.values.as_ref());
            let (values, values_len, has_values) = values.entries();
            receive(output, &provider_image::CallResult { values, values_len, has_values,
                generation: result.generation });
        } else { receive(output, ptr::null()); }
        Ok(())
    })())
}
// API: M:android.content.ContentProvider#query(android.net.Uri,String[],String,String[],String)
unsafe extern "C" fn provider_query(instance: *mut c_void, attribution: *const provider_image::Attribution,
    input: *const provider_image::CursorQuery, output: *mut c_void, receive: provider_image::CursorReceiver)
    -> provider_image::Failure {
    provider_finish((|| {
        let instance = provider_instance(instance)?;
        let input = input.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let attribution = provider_attribution(attribution)?;
        let projection = provider_strings(input.projection, input.projection_len, input.has_projection);
        let selection = provider_text(&input.selection).map(provider_string).transpose()?;
        let arguments = provider_strings(input.selection_args, input.selection_args_len, input.has_selection_args);
        let order = provider_text(&input.sort_order).map(provider_string).transpose()?;
        let query = ContentQuery { uri: provider_uri(input.uri)?, projection: None,
            arguments: native_content_types::ContentArguments::sql_query(selection.as_deref(),
                arguments.as_deref(), order.as_deref()) };
        let result = instance.endpoint.query_image(&attribution, &query, projection.as_deref())
            .map_err(|error| error.into_callback_failure())?;
        let Some(result) = result else { receive(output, ptr::null(), ptr::null()); return Ok(()); };
        let columns: Vec<Vec<u16>> = result.columns.iter().map(|column| column.encode_utf16().collect()).collect();
        let columns: Vec<Option<&[u16]>> = columns.iter().map(|column| Some(column.as_slice())).collect();
        let cursor = native_database_cursor_client::Cursor::new_matrix_cursor(Some(&columns),
            i32::try_from(result.rows.len()).map_err(|error| provider_boundary(error.to_string()))?)
            .map_err(|error| error.into_callback_failure())?;
        for row in result.rows {
            let row = row.into_iter().map(|value| match value {
                ContentValue::Null => Ok(None),
                ContentValue::String(value) => Ok(Some(value.encode_utf16().collect::<Vec<_>>())),
                _ => Err(provider_boundary("Settings query returned a non-String object cell")),
            }).collect::<Result<Vec<_>, _>>()?;
            let values: Vec<Option<&[u16]>> = row.iter().map(Option::as_deref).collect();
            cursor.add_matrix_row(Some(&values)).map_err(|error| error.into_callback_failure())?;
        }
        let reference = cursor.as_c_reference();
        receive(output, &reference, &result.generation);
        // Framework retained this exact MatrixCursor before its APP SDK lease retires.
        Ok(())
    })())
}
// API: M:android.content.ContentProvider#getType(android.net.Uri)
unsafe extern "C" fn provider_get_type(instance: *mut c_void, _attribution: *const provider_image::Attribution,
    uri: *const provider_image::UriReference, output: *mut c_void, receive: provider_image::TextReceiver)
    -> provider_image::Failure {
    provider_finish((|| {
        let reference = uri.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let uri = native_uri_client::Uri::from_reference(reference);
        let segments = uri.path_segments()?;
        if !(segments.len() == 1 || segments.len() == 2) {
            // Arguments' original diagnostic precedes building/throwing the IAE.
            // Arrays.toString((String[]) null) is the String "null", not a null item.
            let safe = uri.to_safe_string()?;
            let _ = native_event_log_client::write_event_array(52100, Some(&[
                native_event_log_client::EventItem::StringUtf16(&safe),
                native_event_log_client::EventItem::Null,
                native_event_log_client::EventItem::String("null"),
            ]));
        }
        let value = provider_instance(instance)?.endpoint.get_type(&uri.spelling()?, &segments)
            .map_err(|error| error.into_callback_failure())?;
        receive(output, native_database_cursor_client::Text { data: value.as_ptr(), length: value.len() });
        Ok(())
    })())
}
// API: M:android.content.ContentProvider#insert(android.net.Uri,android.content.ContentValues)
unsafe extern "C" fn provider_insert(instance: *mut c_void, attribution: *const provider_image::Attribution,
    uri: *const provider_image::UriReference, values: *const native_content_values_abi::Reference,
    output: *mut c_void, receive: provider_image::UriReceiver) -> provider_image::Failure {
    provider_finish((|| {
        let values = values.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        (values.retain)(values.data);
        let values = native_content_values_client::ContentValues::from_owned(*values);
        let mut data = std::collections::BTreeMap::new();
        for key in ["name", "value"] {
            let name: Vec<u16> = key.encode_utf16().collect();
            let value = values.get_as_string(Some(&name))?.map(|text| provider_string(&text)).transpose()?;
            data.insert(key.to_owned(), value.map_or(ContentValue::Null, ContentValue::String));
        }
        let result = provider_instance(instance)?.endpoint.mutate(&provider_attribution(attribution)?,
            &native_content_types::ContentMutation { kind: native_content_types::MutationKind::Insert,
                uri: provider_uri(uri)?, values: data, arguments: None })
            .map_err(|error| error.into_callback_failure())?;
        let uri = result.inserted_uri.map(|uri| native_uri_client::Uri::parse(Some(
            &uri.encoded().encode_utf16().collect::<Vec<_>>()))).transpose()?;
        receive(output, uri.as_ref().map_or(ptr::null(), |uri| uri.as_reference()));
        Ok(())
    })())
}
// API: M:android.content.ContentProvider#delete(android.net.Uri,String,String[])
unsafe extern "C" fn provider_delete(instance: *mut c_void, attribution: *const provider_image::Attribution,
    input: *const provider_image::Delete, output: *mut i32) -> provider_image::Failure {
    provider_finish((|| {
        let input = input.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let selection = provider_text(&input.selection).map(provider_string).transpose()?;
        let arguments = provider_strings(input.selection_args, input.selection_args_len, input.has_selection_args);
        let result = provider_instance(instance)?.endpoint.mutate(&provider_attribution(attribution)?,
            &native_content_types::ContentMutation { kind: native_content_types::MutationKind::Delete,
                uri: provider_uri(input.uri)?, values: std::collections::BTreeMap::new(),
                arguments: native_content_types::ContentArguments::sql_query(selection.as_deref(),
                    arguments.as_deref(), None) }).map_err(|error| error.into_callback_failure())?;
        *output = result.affected_rows;
        Ok(())
    })())
}

// Existing V1 public overrides, not another private export-transport callback.
// API: M:android.content.ContentProvider#onLowMemory(), M:android.content.ContentProvider#onTrimMemory(int), M:android.content.ContentProvider#insert(android.net.Uri,android.content.ContentValues), M:android.content.ContentProvider#update(android.net.Uri,android.content.ContentValues,String,String[]), M:android.content.ContentProvider#delete(android.net.Uri,String,String[]), M:android.content.ContentProvider#openFile(android.net.Uri,String)
unsafe extern "C" fn provider_dispatch(instance: *mut c_void, input: *const provider_image::DomainRequest,
    output: *mut provider_image::DomainResponse, status: *mut i32) -> *mut c_void {
    *status = 1;
    let result = (|| {
        let instance = provider_instance(instance)?;
        let input = input.as_ref().ok_or_else(|| provider_boundary("missing Provider request"))?;
        let output = output.as_mut().ok_or_else(|| provider_boundary("missing Provider response"))?;
        if input.struct_size != size_of::<provider_image::DomainRequest>() as u32 || input.reserved != 0
            || input.handle_count != 0 || output.struct_size != size_of::<provider_image::DomainResponse>() as u32
            || output.reserved != 0 { return Err(provider_boundary("invalid Provider lifecycle carrier")); }
        output.payload_size = 0; output.handle_count = 0; output.error_size = 0;
        let bytes = match input.operation {
            3 if input.payload_size == 0 => Vec::new(),
            4 if input.payload_size == 4 && !input.payload.is_null() => Vec::new(),
            5 if input.payload_size == 0 => instance.endpoint_id.to_le_bytes().to_vec(),
            6 if input.payload_size == 0 => vec![u8::from(instance.endpoint.is_alive())],
            9 | 10 => {
                let count = usize::try_from(input.payload_size).map_err(|_| provider_boundary("Provider input size overflow"))?;
                if count != 0 && input.payload.is_null() { return Err(provider_boundary("null Provider input")); }
                let bytes = if count == 0 { &[] } else { slice::from_raw_parts(input.payload, count) };
                let mut decoder = ProviderLegacyInput::new(bytes)?;
                let attribution = decoder.attribution()?;
                if input.operation == 9 {
                    let kind = match decoder.word()? {
                        0 => native_content_types::MutationKind::Insert,
                        1 => native_content_types::MutationKind::Update,
                        2 => native_content_types::MutationKind::Delete,
                        _ => return Err(provider_boundary("invalid mutation kind")),
                    };
                    let mutation = native_content_types::ContentMutation {
                        kind, uri: ContentUri::parse(decoder.string()?).map_err(|error| error.into_callback_failure())?,
                        values: decoder.values()?, arguments: decoder.arguments()?,
                    };
                    decoder.finish()?;
                    provider_mutation_result(instance.endpoint.mutate(&attribution, &mutation)
                        .map_err(|error| error.into_callback_failure())?)?
                } else {
                    let uri = ContentUri::parse(decoder.string()?).map_err(|error| error.into_callback_failure())?;
                    let mode = decoder.string()?;
                    decoder.finish()?;
                    let file = instance.endpoint.open_file(&attribution, &uri, &mode)
                        .map_err(|error| error.into_callback_failure())?;
                    if let Some(file) = file {
                        if output.handle_capacity < 1 || output.handles.is_null() {
                            return Err(provider_boundary("Provider descriptor output is too small"));
                        }
                        // Duplicate the borrowed actual descriptor before the provider's
                        // local lease retires. Failure owns no duplicate; success transfers
                        // exactly one CLOEXEC FD to Framework's existing response owner.
                        let duplicate = libc::fcntl(file.raw_fd(), libc::F_DUPFD_CLOEXEC, 0);
                        if duplicate < 0 { return Err(CallbackFailure::new(std::io::Error::last_os_error())); }
                        *output.handles = duplicate;
                        output.handle_count = 1;
                    }
                    Vec::new()
                }
            },
            _ => return Err(provider_boundary("Settings legacy operation is not paired")),
        };
        if bytes.len() as u64 > output.payload_capacity || (!bytes.is_empty() && output.payload.is_null()) {
            return Err(provider_boundary("Provider lifecycle output is too small"));
        }
        if !bytes.is_empty() { ptr::copy_nonoverlapping(bytes.as_ptr(), output.payload, bytes.len()); }
        output.payload_size = bytes.len() as u64;
        Ok(())
    })();
    match result { Ok(()) => { *status = 0; ptr::null_mut() }, Err(error) => error.into_owned_handle() }
}

extern "C" {
    #[cfg(target_os = "android")]
    fn native_settings_set_in_system_server();
}

fn view(value: &str) -> Utf8View {
    Utf8View {
        data: value.as_ptr(),
        size: value.len(),
    }
}

fn view_equals(value: Utf8View, expected: &str) -> bool {
    if value.size != expected.len() || (value.size != 0 && value.data.is_null()) {
        return false;
    }
    value.size == 0
        || unsafe { slice::from_raw_parts(value.data, value.size) } == expected.as_bytes()
}

fn callback_error(status: i32, error: &ErrorBuffer, bytes: &[u8]) -> String {
    if error.size <= error.capacity && error.size <= bytes.len() {
        if let Ok(message) = str::from_utf8(&bytes[..error.size]) {
            if !message.is_empty() {
                return message.to_owned();
            }
        }
    }
    format!("SettingsProvider owner callback failed with status {status}")
}

fn write_error(target: *mut ErrorBuffer, message: &str) {
    if target.is_null() {
        return;
    }
    let target = unsafe { &mut *target };
    target.size = 0;
    if target.data.is_null() || target.capacity == 0 {
        return;
    }
    let length = message.len().min(target.capacity);
    unsafe { ptr::copy_nonoverlapping(message.as_ptr(), target.data, length) };
    target.size = length;
}

fn ffi_status(
    error: *mut ErrorBuffer,
    failure: i32,
    operation: impl FnOnce() -> Result<(), String>,
) -> i32 {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(operation)) {
        Ok(Ok(())) => OK,
        Ok(Err(message)) => {
            write_error(error, &message);
            failure
        }
        Err(_) => {
            write_error(error, "SettingsProvider image callback panicked");
            OWNER_FAILURE
        }
    }
}

unsafe fn image_instance<'a>(instance: *mut c_void) -> Result<&'a ImageInstance, String> {
    unsafe { instance.cast::<ImageInstance>().as_ref() }
        .ok_or_else(|| "null SettingsProvider image instance".to_owned())
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

// Generic image ABI callbacks. SettingsProvider is constructed only through the verified
// system-process host table above because Provider V1 cannot carry its typed owner dependencies.
#[repr(C)]
/// Opaque generic ActivityThread component output used by the frozen image ABI.
pub struct GenericComponent {
    _private: [u8; 0],
}
#[no_mangle]
/// Reports that this image does not contain an application component.
///
/// # Safety
///
/// The raw ABI arguments are not dereferenced by this implementation and may be null.
pub unsafe extern "C" fn native_settings_provider_instantiate_application_v2(
    _: *const c_void,
    _: *mut GenericComponent,
) -> i32 {
    2
}
#[no_mangle]
/// Constructs this APP's original WriteFallbackSettingsFilesJobService.
///
/// # Safety
///
/// Arguments obey the existing ActivityThread Service V4 image boundary.
pub unsafe extern "C" fn native_settings_provider_instantiate_service_v2(
    request: *const c_void,
    output: *mut GenericComponent,
) -> i32 {
    fallback_job::instantiate(request, output.cast())
}
#[no_mangle]
/// Reports that this image does not contain a receiver component.
///
/// # Safety
///
/// The raw ABI arguments are not dereferenced by this implementation and may be null.
pub unsafe extern "C" fn native_settings_provider_instantiate_receiver_v2(
    _: *const c_void,
    _: *mut GenericComponent,
) -> i32 {
    2
}
#[no_mangle]
/// Rejects generic provider construction in favor of the typed system-process host table.
///
/// # Safety
///
/// The raw ABI arguments are not dereferenced by this implementation and may be null.
pub unsafe extern "C" fn native_settings_provider_instantiate_provider_v1(
    _: *const c_void,
    _: *mut GenericComponent,
) -> i32 {
    3
}
#[no_mangle]
/// Reports that this image does not contain a backup-agent component.
///
/// # Safety
///
/// The raw ABI arguments are not dereferenced by this implementation and may be null.
pub unsafe extern "C" fn native_settings_provider_instantiate_backup_agent_v1(
    _: *const c_void,
    _: *mut GenericComponent,
) -> i32 {
    2
}
