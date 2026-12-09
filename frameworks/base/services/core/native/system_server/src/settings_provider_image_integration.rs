// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! System-server glue for SettingsProvider's owner-specific system-process image table.
//!
//! This module owns no Settings state or policy. It translates the frozen primitive callback
//! table to existing Package, Permission, AMS, User, AppOps, PlatformCompat, Backup, crypto and
//! main-Handler owners, then maps the image's one endpoint back to ActivityThread's ordinary
//! ContentProvider lifecycle.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_activity_manager_runtime::user_controller::SettingsProviderActivityManagerProjection;
use native_framework::native_activity_thread_runtime::{
    ActivityThreadStartupError, BroadcastDelivery, BroadcastPendingResult, NativeBroadcastReceiver,
    NativeSystemActivityThread,
    ReceiverRegistrationSpec,
    NativeContentProvider, NativeContentProviderContext, NativeSettingsSystemProviderHostFactory,
    NativeSettingsProviderImage,
};
use crate::native_appops_service::NativeAppOpsSettingsProviderProjection;
use crate::native_backup::NativeBackupSettingsProviderProjection;
use native_framework::native_content_adapter::{
    ContentProviderPublicationInfo,
};
use native_framework::native_content_provider_image_abi as provider_image;
use native_framework::native_content_runtime::{ContentError, ContentProviderEndpoint,
    ContentObserverServiceEndpoint, ContentResolverNotifyChangeEffect};
use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerError, HandlerExecutor};
use native_framework::native_intent::IntentFilter;
use native_framework::native_package_monitor::{
    PackageCallbacks, PackageEvents, PackageMonitorContext, PackageMonitorRegistration,
};
use crate::native_package_service::{PackageSettingsProviderFactsSource, PackageResourceAssetFactsSource,
    PackageResourceAssetQuery};
use crate::native_permission_manager::system_server::PermissionSettingsProviderProjection;
use crate::native_platform_compat_runtime::SettingsProviderCompatFactsSource;
use crate::native_user_service::{NativeUserSettingsProviderProjection, UserRestrictionsListener};
use crate::native_user_client::UserRestrictionSet;
use std::ffi::{c_char, c_void, CStr};
use std::mem::size_of;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::ptr;
use std::slice;
use std::str;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

const ABI_VERSION: u32 = 3;
const CALLBACK_OK: i32 = 0;
const CALLBACK_ERROR: i32 = 1;
const IMAGE_OK: i32 = 0;
const ERROR_CAPACITY: usize = 1024;
const SYSTEM_UID: u32 = 1_000;
const PACKAGE: &str = "com.android.providers.settings";
const PROCESS: &str = "system";
const CLASS: &str = "com.android.providers.settings.SettingsProvider";
const AUTHORITY: &str = "settings";

#[repr(C)]
#[derive(Clone, Copy)]
struct Utf8View {
    data: *const u8,
    size: usize,
}

impl Utf8View {
    fn new(value: &str) -> Self {
        Self {
            data: value.as_ptr(),
            size: value.len(),
        }
    }
}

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
struct ErrorBuffer {
    data: *mut u8,
    capacity: usize,
    size: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct ScheduledTask {
    context: *mut c_void,
    run: Option<unsafe extern "C" fn(*mut c_void) -> *mut c_void>,
    destroy: Option<unsafe extern "C" fn(*mut c_void)>,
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
#[repr(C)]
struct NotificationResult {
    failure: *mut c_void,
    security_exception: u8,
    reserved: [u8; 7],
}
type Notify = unsafe extern "C" fn(*mut c_void, Utf8View, i32) -> NotificationResult;
type ReportNotificationSecurity =
    unsafe extern "C" fn(*mut c_void, Utf8View, *mut c_void) -> *mut c_void;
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

#[path = "settings_default_resources.rs"]
mod default_resources;
#[path = "settings_upgrade_effects.rs"]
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

extern "C" {
    fn native_system_server_settings_provider_image_open_v2(
        image_path: *const c_char,
        loaded_library: *mut c_void,
        loaded_entry_identity: usize,
        out_host: *mut *mut c_void,
        error_buffer: *mut u8,
        error_capacity: usize,
    ) -> i32;
    fn native_system_server_settings_provider_image_close_v2(host: *mut c_void);
    fn native_system_server_settings_provider_image_construct_v2(
        host: *mut c_void,
        request: *const ConstructRequest,
        out_instance: *mut *mut c_void,
        error: *mut ErrorBuffer,
    ) -> i32;
    fn native_system_server_settings_provider_image_attach_info_v2(
        host: *mut c_void,
        instance: *mut c_void,
        info: *const AttachInfo,
        error: *mut ErrorBuffer,
    ) -> i32;
    fn native_system_server_settings_provider_image_on_create_v2(
        host: *mut c_void,
        instance: *mut c_void,
    ) -> *mut c_void;
    fn native_system_server_settings_provider_image_acknowledge_v2(
        host: *mut c_void,
        instance: *mut c_void,
        endpoint_id: u64,
        error: *mut ErrorBuffer,
    ) -> i32;
    fn native_system_server_settings_provider_image_detach_v2(
        host: *mut c_void,
        instance: *mut c_void,
        endpoint_id: u64,
        error: *mut ErrorBuffer,
    ) -> i32;
    fn native_system_server_settings_provider_image_destroy_v2(
        host: *mut c_void,
        instance: *mut c_void,
    );
}

/// Existing raw owner projections retained for one SettingsProvider endpoint generation.
pub struct SettingsProviderImageDependencies {
    pub resource_assets: PackageResourceAssetFactsSource,
    pub main_handler: Handler,
    pub content_service: Arc<dyn ContentObserverServiceEndpoint>,
    pub activity_thread: Arc<NativeSystemActivityThread>,
    pub background_handler: Handler,
    pub permissions: PermissionSettingsProviderProjection,
    pub packages: PackageSettingsProviderFactsSource,
    pub activity_manager: SettingsProviderActivityManagerProjection,
    pub users: NativeUserSettingsProviderProjection,
    pub compat: Option<SettingsProviderCompatFactsSource>,
    pub app_ops: NativeAppOpsSettingsProviderProjection,
    pub backup: NativeBackupSettingsProviderProjection,
}

// The image owns this dependency payload. APP code is resident once its
// constructor enters; callbacks retain their own data, not a parallel image pin.
struct DependencyContext {
    sources: Arc<SettingsProviderImageDependencies>,
    provider_context: NativeContentProviderContext,
    settings_handler: Handler,
    notify_effect: ContentResolverNotifyChangeEffect,
}

struct ScheduledTaskState {
    task: Mutex<Option<ScheduledTask>>,
    accepted: AtomicBool,
}

unsafe impl Send for ScheduledTaskState {}
unsafe impl Sync for ScheduledTaskState {}

impl ScheduledTaskState {
    fn run(&self) -> Result<(), CallbackFailure> {
        let task = self
            .task
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take();
        if let Some(task) = task {
            if let Some(run) = task.run {
                let failure = unsafe { run(task.context) };
                if !failure.is_null() {
                    return Err(unsafe { CallbackFailure::from_owned_handle(failure) });
                }
            } else if let Some(destroy) = task.destroy {
                unsafe { destroy(task.context) };
            }
        }
        Ok(())
    }
}

impl Drop for ScheduledTaskState {
    fn drop(&mut self) {
        // The image retains ownership when Handler::post rejects and destroys the raw task after
        // this callback returns an error. Once accepted, this state owns queued cancellation and
        // must destroy a task that the Looper drops without dispatch during shutdown.
        if self.accepted.load(Ordering::Acquire) {
            let task = self
                .task
                .get_mut()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .take();
            let Some(task) = task else {
                return;
            };
            if let Some(destroy) = task.destroy {
                unsafe { destroy(task.context) };
            }
        }
    }
}

unsafe fn dependencies<'a>(
    context: *mut c_void,
) -> Result<&'a SettingsProviderImageDependencies, String> {
    Ok(&unsafe { dependency_context(context)? }.sources)
}

unsafe fn dependency_context<'a>(context: *mut c_void) -> Result<&'a DependencyContext, String> {
    unsafe { context.cast::<DependencyContext>().as_ref() }
        .ok_or_else(|| "SettingsProvider image dependency context is null".to_owned())
}

unsafe fn utf8<'a>(view: Utf8View, name: &str) -> Result<&'a str, String> {
    if view.size != 0 && view.data.is_null() {
        return Err(format!("SettingsProvider {name} view is null"));
    }
    let bytes = if view.size == 0 {
        &[]
    } else {
        unsafe { slice::from_raw_parts(view.data, view.size) }
    };
    if bytes.contains(&0) {
        return Err(format!("SettingsProvider {name} contains NUL"));
    }
    str::from_utf8(bytes).map_err(|_| format!("SettingsProvider {name} is not UTF-8"))
}

unsafe fn bytes<'a>(view: BytesView, name: &str) -> Result<&'a [u8], String> {
    if view.size != 0 && view.data.is_null() {
        Err(format!("SettingsProvider {name} bytes are null"))
    } else if view.size == 0 {
        Ok(&[])
    } else {
        Ok(unsafe { slice::from_raw_parts(view.data, view.size) })
    }
}

fn write_error(error: *mut ErrorBuffer, message: &str) {
    let Some(error) = (unsafe { error.as_mut() }) else {
        return;
    };
    error.size = 0;
    if error.data.is_null() || error.capacity == 0 {
        return;
    }
    let size = message.len().min(error.capacity);
    unsafe { ptr::copy_nonoverlapping(message.as_ptr(), error.data, size) };
    error.size = size;
}

fn callback(error: *mut ErrorBuffer, operation: impl FnOnce() -> Result<(), String>) -> i32 {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(operation)) {
        Ok(Ok(())) => CALLBACK_OK,
        Ok(Err(message)) => {
            write_error(error, &message);
            CALLBACK_ERROR
        }
        Err(_) => {
            write_error(error, "SettingsProvider Integration callback panicked");
            CALLBACK_ERROR
        }
    }
}

unsafe extern "C" fn release_context(context: *mut c_void) {
    if !context.is_null() {
        drop(unsafe { Arc::from_raw(context.cast::<DependencyContext>()) });
    }
}

unsafe extern "C" fn schedule_main_task(
    context: *mut c_void,
    task: ScheduledTask,
    error: *mut ErrorBuffer,
) -> i32 {
    callback(error, || {
        if task.context.is_null() || task.run.is_none() || task.destroy.is_none() {
            return Err("SettingsProvider supplied an incomplete main task".to_owned());
        }
        let state = Arc::new(ScheduledTaskState {
            task: Mutex::new(Some(task)),
            accepted: AtomicBool::new(false),
        });
        let queued = Arc::clone(&state);
        match HandlerExecutor::new(&unsafe { dependency_context(context)? }.settings_handler)
            .execute_fallible(move || queued.run()) {
            // Original MyHandler.sendMessage's false return is ignored. Consume the raw
            // task even when its queue is closed; State::drop performs exactly one destroy.
            Ok(()) | Err(HandlerError::QueueClosed) => {},
            Err(error) => return Err(format!("Settings MyHandler rejected task: {error}")),
        }
        state.accepted.store(true, Ordering::Release);
        Ok(())
    })
}

struct ImageBroadcastReceiver {
    callback: BroadcastCallback,
    _context: NativeContentProviderContext,
}

// ActivityThread serializes each receiver target on its fixed Handler. The image callback and
// destructor are immutable and stay loaded for this receiver's entire Context-owned lifetime.
unsafe impl Send for ImageBroadcastReceiver {}

impl NativeBroadcastReceiver for ImageBroadcastReceiver {
    fn on_receive(
        &mut self, delivery: &BroadcastDelivery, _pending: &mut BroadcastPendingResult,
    ) -> std::result::Result<(), native_framework::native_activity_thread_runtime::ReceiverCallbackError> {
        let action = delivery.intent.action.as_deref()
            .ok_or_else(|| "Settings registered receiver received no matching action".to_owned())?;
        self.deliver(action, delivery.intent.data_uri.as_deref(), &delivery.owner_payload,
            delivery.sending_user_id).map_err(Into::into)
    }
}

impl ImageBroadcastReceiver {
    fn deliver(&self, action: &str, uri: Option<&str>, payload: &[u8], user_id: i32)
        -> Result<(), String> {
        let mut bytes = [0_u8; ERROR_CAPACITY];
        let mut error = ErrorBuffer { data: bytes.as_mut_ptr(), capacity: bytes.len(), size: 0 };
        let status = unsafe { self.callback.on_receive.expect("validated broadcast target")(
            self.callback.context, Utf8View::new(action), Utf8View::new(uri.unwrap_or("")),
            uri.is_some().into(), BytesView { data: payload.as_ptr(), size: payload.len() },
            user_id, &mut error,
        ) };
        if status == IMAGE_OK { Ok(()) } else { Err(image_error(&error, &bytes, status)) }
    }
}

struct SettingsPackageMonitor {
    events: PackageEvents,
    receiver: ImageBroadcastReceiver,
}

impl NativeBroadcastReceiver for SettingsPackageMonitor {
    fn on_receive(
        &mut self, delivery: &BroadcastDelivery, _pending: &mut BroadcastPendingResult,
    ) -> Result<(), native_framework::native_activity_thread_runtime::ReceiverCallbackError> {
        let _ = self.events.receive(&delivery.intent, &self.receiver)?;
        Ok(())
    }
}

impl PackageCallbacks for ImageBroadcastReceiver {
    fn removed(&self, state: &PackageEvents, package: &str, uid: i32) -> Result<(), CallbackFailure> {
        self.deliver_package_callback("android.intent.action.PACKAGE_REMOVED", state, uid, Some(package))
    }

    fn data_cleared(&self, state: &PackageEvents, package: &str, uid: i32) -> Result<(), CallbackFailure> {
        self.deliver_package_callback("android.intent.action.PACKAGE_DATA_CLEARED", state, uid, Some(package))
    }

    fn uid_removed(&self, state: &PackageEvents, uid: i32) -> Result<(), CallbackFailure> {
        self.deliver_package_callback("android.intent.action.UID_REMOVED", state, uid, None)
    }
}

impl ImageBroadcastReceiver {
    fn deliver_package_callback(&self, action: &str, state: &PackageEvents, uid: i32,
        package: Option<&str>) -> Result<(), CallbackFailure> {
        // The image consumes the selected callback's UID and PackageMonitor-decoded
        // package name. No opaque broadcast extras or unparsed Uri cross this path.
        let mut payload = uid.to_le_bytes().to_vec();
        if let Some(package) = package {
            payload.extend_from_slice(package.as_bytes());
        }
        self.deliver(action, None, &payload, state.changing_user())
            .map_err(|detail| CallbackFailure::new(std::io::Error::other(detail)))
    }
}

impl Drop for ImageBroadcastReceiver {
    fn drop(&mut self) {
        unsafe { self.callback.destroy.expect("validated broadcast destructor")(self.callback.context) };
    }
}

fn take_broadcast_receiver(
    deps: &DependencyContext, target: BroadcastCallback, taken: &mut u8,
) -> Result<ImageBroadcastReceiver, String> {
    if target.context.is_null() || target.on_receive.is_none() || target.destroy.is_none() {
        return Err("Settings supplied an incomplete broadcast target".to_owned());
    }
    let receiver = ImageBroadcastReceiver {
        callback: target, _context: deps.provider_context.clone(),
    };
    *taken = 1;
    Ok(receiver)
}

unsafe extern "C" fn register_user_receiver(
    context: *mut c_void, target: BroadcastCallback, actions: *const Utf8View, count: usize,
    taken: *mut u8, error: *mut ErrorBuffer,
) -> i32 {
    callback(error, || {
        let taken = unsafe { taken.as_mut() }.ok_or_else(|| "null receiver transfer output".to_owned())?;
        *taken = 0;
        if count > isize::MAX as usize / size_of::<Utf8View>() || (count != 0 && actions.is_null()) {
            return Err("invalid Settings receiver actions".to_owned());
        }
        let actions = if count == 0 { &[] } else { unsafe { slice::from_raw_parts(actions, count) } };
        let mut filter = IntentFilter::default();
        for action in actions { filter.add_action(unsafe { utf8(*action, "receiver action")? }); }
        let deps = unsafe { dependency_context(context)? };
        let ctx = &deps.provider_context;
        let user_id = i32::try_from(ctx.user_id).map_err(|_| "Context user exceeds signed range".to_owned())?;
        let receiver = take_broadcast_receiver(deps, target, taken)?;
        let receiver = deps.sources.activity_thread.broadcast_receiver(Box::new(receiver));
        let _ = receiver.register_filter(ReceiverRegistrationSpec {
            filter, package_name: ctx.package_name.clone(), feature_id: ctx.attribution_tag.clone(),
            receiver_id: None, required_permission: None, user_id, flags: 0,
        }).map_err(|error| error.to_string())?;
        // Original Context keeps the receiver; Settings does not retain or unregister this local
        // handle. A failed register likewise does not forget an already-created dispatcher.
        Ok(())
    })
}

unsafe extern "C" fn fail_registration(_context: *mut c_void, detail: Utf8View) -> ! {
    let message = unsafe { utf8(detail, "registration failure") }
        .unwrap_or("SettingsProvider returned an invalid registration failure diagnostic");
    native_framework::native_activity_thread_runtime::terminate_after_native_callback_failure(
        "SettingsProvider.registerBroadcastReceivers/startWatchingUserRestrictionChanges", message,
    )
}

unsafe extern "C" fn register_package_monitor(
    context: *mut c_void, target: BroadcastCallback, user_id: i32, external_storage: u8,
    taken: *mut u8, error: *mut ErrorBuffer,
) -> i32 {
    callback(error, || {
        let taken = unsafe { taken.as_mut() }.ok_or_else(|| "null monitor transfer output".to_owned())?;
        *taken = 0;
        if external_storage > 1 { return Err("invalid PackageMonitor external-storage flag".to_owned()); }
        let deps = unsafe { dependency_context(context)? };
        let ctx = &deps.provider_context;
        let context = PackageMonitorContext {
            application_context: ctx.application_context.clone(), package_name: ctx.package_name.clone(),
            feature_id: ctx.attribution_tag.clone(),
            user_id: i32::try_from(ctx.user_id).map_err(|_| "Context user exceeds signed range".to_owned())?,
        };
        let receiver = take_broadcast_receiver(deps, target, taken)?;
        extern "C" { fn getuid() -> u32; }
        let mut monitor = PackageMonitorRegistration::new(unsafe { getuid() });
        let handler = deps.sources.background_handler.create_handler(false, false);
        let monitor_receiver = Box::new(SettingsPackageMonitor { events: PackageEvents::new(), receiver });
        monitor.register(&deps.sources.activity_thread, &context, monitor_receiver, &handler,
            Some(user_id), external_storage != 0)
    })
}

// This is an ABI/lifetime adapter only. User owns registration and dispatch; Settings owns the
// diff and settings mutations. Do not clear identity, post to another queue or cache restrictions.
struct ImageRestrictionsListener {
    callback: RestrictionsCallback,
    accepted: AtomicBool,
}

// The callback is an immutable table to the image's Send + Sync listener, pinned until after its
// destroy call returns. The User registry provides a strong borrow during each invocation.
unsafe impl Send for ImageRestrictionsListener {}
unsafe impl Sync for ImageRestrictionsListener {}

impl UserRestrictionsListener for ImageRestrictionsListener {
    fn on_user_restrictions_changed(
        &self, user: i32, current: &UserRestrictionSet, previous: &UserRestrictionSet,
    ) -> Result<(), String> {
        let current: Vec<_> = current.iter().map(|key| Utf8View::new(key)).collect();
        let previous: Vec<_> = previous.iter().map(|key| Utf8View::new(key)).collect();
        let mut bytes = [0_u8; ERROR_CAPACITY];
        let mut error = ErrorBuffer { data: bytes.as_mut_ptr(), capacity: bytes.len(), size: 0 };
        let status = unsafe { self.callback.on_change.expect("validated restrictions callback")(
            self.callback.context, user, current.as_ptr(), current.len(),
            previous.as_ptr(), previous.len(), &mut error,
        ) };
        if status == IMAGE_OK { Ok(()) } else { Err(image_error(&error, &bytes, status)) }
    }
}

impl Drop for ImageRestrictionsListener {
    fn drop(&mut self) {
        if self.accepted.load(Ordering::Acquire) {
            unsafe { self.callback.destroy.expect("validated restrictions destructor")(self.callback.context) };
        }
    }
}

unsafe extern "C" fn register_user_restrictions_listener(
    context: *mut c_void, listener: RestrictionsCallback, error: *mut ErrorBuffer,
) -> i32 {
    callback(error, || {
        if listener.context.is_null() || listener.on_change.is_none() || listener.destroy.is_none() {
            return Err("SettingsProvider supplied an incomplete restrictions listener".to_owned());
        }
        let deps = unsafe { dependency_context(context)? };
        let retained = Arc::new(ImageRestrictionsListener {
            callback: listener, accepted: AtomicBool::new(false),
        });
        deps.sources.users.add_settings_restrictions_listener(retained.clone())?;
        retained.accepted.store(true, Ordering::Release);
        Ok(())
    })
}

unsafe extern "C" fn fill_secure_random(
    _context: *mut c_void,
    output: MutableBytes,
    error: *mut ErrorBuffer,
) -> i32 {
    callback(error, || {
        if output.data.is_null() || output.size == 0 {
            return Err("SettingsProvider secure-random output is empty".to_owned());
        }
        native_settings_provider_crypto::fill_secure_random(unsafe {
            slice::from_raw_parts_mut(output.data, output.size)
        })
        .map_err(|error| error.to_string())
    })
}

unsafe extern "C" fn hmac_sha256(
    _context: *mut c_void,
    key: BytesView,
    payload: BytesView,
    output: MutableBytes,
    error: *mut ErrorBuffer,
) -> i32 {
    callback(error, || {
        if output.data.is_null() || output.size != 32 {
            return Err("SettingsProvider HMAC output is not 32 bytes".to_owned());
        }
        let digest = native_settings_provider_crypto::hmac_sha256(
            unsafe { bytes(key, "HMAC key")? },
            unsafe { bytes(payload, "HMAC payload")? },
        )
        .map_err(|error| error.to_string())?;
        unsafe { ptr::copy_nonoverlapping(digest.as_ptr(), output.data, digest.len()) };
        Ok(())
    })
}

unsafe extern "C" fn check_permission(
    context: *mut c_void,
    permission: Utf8View,
    pid: i32,
    uid: u32,
    output: *mut u8,
    error: *mut ErrorBuffer,
) -> i32 {
    callback(error, || {
        let output = unsafe { output.as_mut() }
            .ok_or_else(|| "SettingsProvider permission output is null".to_owned())?;
        *output = unsafe { dependencies(context)? }
            .permissions
            .check_permission(unsafe { utf8(permission, "permission")? }, pid, uid)?
            .into();
        Ok(())
    })
}

unsafe extern "C" fn package_belongs_to_uid(
    context: *mut c_void,
    package: Utf8View,
    uid: u32,
    output: *mut u8,
    error: *mut ErrorBuffer,
) -> i32 {
    callback(error, || {
        let deps = unsafe { dependencies(context)? };
        let projection = deps
            .packages
            .package_belongs_to_uid(unsafe { utf8(package, "package")? }, uid)?;
        if !deps.packages.uid_ownership_is_current(&projection)? {
            return Err("Package changed during SettingsProvider UID ownership query".to_owned());
        }
        *unsafe { output.as_mut() }
            .ok_or_else(|| "SettingsProvider Package UID output is null".to_owned())? =
            projection.belongs_to_uid().into();
        Ok(())
    })
}

unsafe extern "C" fn get_package_facts(
    context: *mut c_void,
    package: Utf8View,
    user_id: i32,
    output: *mut PackageFacts,
    error: *mut ErrorBuffer,
) -> i32 {
    callback(error, || {
        let user_id = u32::try_from(user_id)
            .map_err(|_| format!("negative SettingsProvider Package user {user_id}"))?;
        let deps = unsafe { dependencies(context)? };
        let projection = deps
            .packages
            .package_facts(unsafe { utf8(package, "package")? }, user_id)?;
        let output = unsafe { output.as_mut() }
            .ok_or_else(|| "SettingsProvider Package facts output is null".to_owned())?;
        if output.struct_size != size_of::<PackageFacts>() as u32 {
            return Err("SettingsProvider Package facts output has wrong size".to_owned());
        }
        *output = match projection {
            Some(projection) => {
                if !deps.packages.package_facts_are_current(&projection)? {
                    return Err("Package changed during SettingsProvider facts query".to_owned());
                }
                package_facts_ffi(&projection)
            }
            None => PackageFacts {
                struct_size: size_of::<PackageFacts>() as u32,
                ..PackageFacts::default()
            },
        };
        Ok(())
    })
}

fn package_facts_ffi(projection: &crate::native_package_service::PackageSettingsProviderPackageFacts) -> PackageFacts {
    PackageFacts {
            struct_size: size_of::<PackageFacts>() as u32,
            target_sdk_version: projection.target_sdk_version(),
            uid: projection.uid(),
            is_system_app: projection.is_system_app().into(),
            is_signed_with_platform_key: projection.is_signed_with_platform_key().into(),
            is_test_only: projection.is_test_only().into(),
            is_instant_app: projection.is_instant_app().into(),
            is_privileged_app: projection.is_privileged_app().into(),
            is_persistent: projection.is_persistent().into(),
            is_available: 1,
            reserved: [0; 1],
    }
}

unsafe extern "C" fn get_boot_packages(
    context: *mut c_void, visitor_context: *mut c_void,
    visitor: VisitBootPackages, error: *mut ErrorBuffer,
) -> i32 {
    let mut visitor_status = CALLBACK_OK;
    let status = callback(error, || {
        let deps = unsafe { dependencies(context)? };
        let (setup, packages) = deps.packages.boot_package_facts()?;
        let rows: Vec<_> = packages.iter().map(|package| BootPackage {
            name: Utf8View::new(package.package_name()), facts: package_facts_ffi(package),
        }).collect();
        visitor_status = unsafe { visitor(visitor_context,
            Utf8View::new(setup.as_deref().unwrap_or("")), rows.as_ptr(), rows.len(), error) };
        Ok(())
    });
    if status != CALLBACK_OK { status } else { visitor_status }
}

unsafe extern "C" fn handle_incoming_user(
    context: *mut c_void,
    pid: i32,
    uid: u32,
    requested: i32,
    output: *mut i32,
    error: *mut ErrorBuffer,
) -> i32 {
    callback(error, || {
        *unsafe { output.as_mut() }
            .ok_or_else(|| "SettingsProvider incoming-user output is null".to_owned())? =
            unsafe { dependencies(context)? }
                .activity_manager
                .handle_incoming_user(pid, uid, requested)
                .map_err(|error| error.to_string())?;
        Ok(())
    })
}

unsafe extern "C" fn get_ssaid_package_uids(
    context: *mut c_void, user: i32, visitor_context: *mut c_void,
    visitor: VisitSsaidUids, error: *mut ErrorBuffer,
) -> i32 {
    let mut visitor_status = CALLBACK_OK;
    let status = callback(error, || {
        let user = u32::try_from(user).map_err(|_| "negative SSAID Package user".to_owned())?;
        let uids = unsafe { dependencies(context)? }.packages.ssaid_package_uids(user)?;
        visitor_status = unsafe { visitor(visitor_context, uids.as_ptr(), uids.len(), error) };
        Ok(())
    });
    if status != CALLBACK_OK { status } else { visitor_status }
}

unsafe extern "C" fn current_user_id(
    context: *mut c_void,
    output: *mut i32,
    error: *mut ErrorBuffer,
) -> i32 {
    callback(error, || {
        *unsafe { output.as_mut() }
            .ok_or_else(|| "SettingsProvider current-user output is null".to_owned())? =
            unsafe { dependencies(context)? }
                .activity_manager
                .current_user_id()
                .map_err(|error| error.to_string())?;
        Ok(())
    })
}

unsafe extern "C" fn user_exists(
    context: *mut c_void,
    user_id: i32,
    output: *mut u8,
    error: *mut ErrorBuffer,
) -> i32 {
    callback(error, || {
        *unsafe { output.as_mut() }
            .ok_or_else(|| "SettingsProvider user-exists output is null".to_owned())? =
            unsafe { dependencies(context)? }
                .users
                .user_exists(user_id)?
                .into();
        Ok(())
    })
}

unsafe extern "C" fn is_user_setting_restricted(
    context: *mut c_void,
    setting: Utf8View,
    user_id: i32,
    value: Utf8View,
    has_value: u8,
    uid: u32,
    output: *mut u8,
    error: *mut ErrorBuffer,
) -> i32 {
    callback(error, || {
        let value = match has_value {
            0 => None,
            1 => Some(unsafe { utf8(value, "restricted value")? }),
            _ => return Err("SettingsProvider restriction value presence is invalid".to_owned()),
        };
        *unsafe { output.as_mut() }
            .ok_or_else(|| "SettingsProvider restriction output is null".to_owned())? =
            unsafe { dependencies(context)? }
                .users
                .is_user_setting_restricted(
                    unsafe { utf8(setting, "restricted setting")? },
                    user_id,
                    value,
                    uid,
                )?
                .into();
        Ok(())
    })
}

unsafe extern "C" fn profile_parent(
    context: *mut c_void,
    user_id: i32,
    parent: *mut i32,
    has_parent: *mut u8,
    error: *mut ErrorBuffer,
) -> i32 {
    callback(error, || {
        let parent_output = unsafe { parent.as_mut() }
            .ok_or_else(|| "SettingsProvider profile-parent output is null".to_owned())?;
        let present_output = unsafe { has_parent.as_mut() }
            .ok_or_else(|| "SettingsProvider profile-parent presence is null".to_owned())?;
        match unsafe { dependencies(context)? }
            .users
            .profile_parent(user_id)?
        {
            Some(parent) => {
                *parent_output = parent;
                *present_output = 1;
            }
            None => {
                *parent_output = 0;
                *present_output = 0;
            }
        }
        Ok(())
    })
}

fn copy_user_ids(ids: Vec<i32>, output: MutableUserIds, count: *mut u32) -> Result<(), String> {
    let count_output = unsafe { count.as_mut() }
        .ok_or_else(|| "SettingsProvider user-count output is null".to_owned())?;
    let capacity = usize::try_from(output.capacity)
        .map_err(|_| "SettingsProvider user buffer capacity overflow".to_owned())?;
    if ids.len() > capacity || (capacity != 0 && output.data.is_null()) {
        return Err(format!(
            "User returned {} SettingsProvider IDs into capacity {capacity}",
            ids.len()
        ));
    }
    if !ids.is_empty() {
        unsafe { ptr::copy_nonoverlapping(ids.as_ptr(), output.data, ids.len()) };
    }
    *count_output = u32::try_from(ids.len())
        .map_err(|_| "SettingsProvider user count exceeds u32".to_owned())?;
    Ok(())
}

unsafe extern "C" fn get_alive_user_ids(
    context: *mut c_void,
    output: MutableUserIds,
    count: *mut u32,
    error: *mut ErrorBuffer,
) -> i32 {
    callback(error, || {
        copy_user_ids(
            unsafe { dependencies(context)? }
                .users
                .get_alive_user_ids()?,
            output,
            count,
        )
    })
}

unsafe extern "C" fn is_user_running(
    context: *mut c_void,
    user_id: i32,
    output: *mut u8,
    error: *mut ErrorBuffer,
) -> i32 {
    callback(error, || {
        *unsafe { output.as_mut() }
            .ok_or_else(|| "SettingsProvider user-running output is null".to_owned())? =
            unsafe { dependencies(context)? }
                .users
                .is_user_running(user_id)?
                .into();
        Ok(())
    })
}

unsafe extern "C" fn get_profile_ids_with_disabled(
    context: *mut c_void,
    user_id: i32,
    output: MutableUserIds,
    count: *mut u32,
    error: *mut ErrorBuffer,
) -> i32 {
    callback(error, || {
        copy_user_ids(
            unsafe { dependencies(context)? }
                .users
                .get_profile_ids_with_disabled(user_id)?,
            output,
            count,
        )
    })
}

unsafe extern "C" fn is_compat_change_enabled(
    context: *mut c_void,
    change_id: u64,
    uid: u32,
    output: *mut u8,
    error: *mut ErrorBuffer,
) -> i32 {
    callback(error, || {
        let deps = unsafe { dependencies(context)? };
        let compat = deps.compat.as_ref().ok_or_else(|| {
            "PlatformCompat SettingsProvider projection is not attached for this call".to_owned()
        })?;
        let projection = compat.is_compat_change_enabled(change_id, uid)?;
        if !compat.projection_is_current(&projection)? {
            return Err("PlatformCompat changed during SettingsProvider query".to_owned());
        }
        *unsafe { output.as_mut() }
            .ok_or_else(|| "SettingsProvider compat output is null".to_owned())? =
            projection.enabled().into();
        Ok(())
    })
}

unsafe extern "C" fn note_write_settings_app_op(
    context: *mut c_void,
    uid: u32,
    package: Utf8View,
    attribution: Utf8View,
    has_attribution: u8,
    output: *mut i32,
    error: *mut ErrorBuffer,
) -> i32 {
    callback(error, || {
        let attribution = match has_attribution {
            0 => None,
            1 => Some(unsafe { utf8(attribution, "attribution")? }),
            _ => return Err("SettingsProvider attribution presence is invalid".to_owned()),
        };
        *unsafe { output.as_mut() }
            .ok_or_else(|| "SettingsProvider AppOps output is null".to_owned())? =
            unsafe { dependencies(context)? }
                .app_ops
                .note_write_settings_app_op(
                    uid,
                    unsafe { utf8(package, "AppOps package")? },
                    attribution,
                )?;
        Ok(())
    })
}

unsafe extern "C" fn notify_content_change(
    context: *mut c_void,
    uri: Utf8View,
    user_id: i32,
) -> NotificationResult {
    let result = (|| {
        let context = unsafe { dependency_context(context) }.map_err(ContentError::Operation)?;
        let uri = unsafe { utf8(uri, "notification URI") }.map_err(ContentError::Operation)?;
        context.notify_effect.notify_change(uri, user_id)
    })();
    match result {
        Ok(()) => NotificationResult { failure: ptr::null_mut(), security_exception: 0, reserved: [0; 7] },
        Err(error) => NotificationResult {
            security_exception: error.is_notification_security_exception().into(),
            failure: error.into_callback_failure().into_owned_handle(), reserved: [0; 7],
        },
    }
}

unsafe extern "C" fn report_notification_security(
    _context: *mut c_void,
    message: Utf8View,
    failure: *mut c_void,
) -> *mut c_void {
    if failure.is_null() {
        return CallbackFailure::from_boxed("Settings notification catch has no failure".into())
            .into_owned_handle();
    }
    // Adopt before inspecting arguments. Both this shared reference and the independent
    // readout lease are released on every return, without releasing the borrowed view.
    let failure = unsafe { CallbackFailure::from_owned_handle(failure) };
    let message = match unsafe { utf8(message, "notification warning") } {
        Ok(message) => message,
        Err(error) => return CallbackFailure::from_boxed(error.into()).into_owned_handle(),
    };
    struct ReadoutLease(native_thread_client::UncaughtFailure);
    impl Drop for ReadoutLease {
        fn drop(&mut self) {
            if !self.0.error.payload.is_null() {
                unsafe { self.0.error.destroy.expect("original notification failure owner")(
                    self.0.error.payload) };
            }
        }
    }
    let readout = failure.uncaught().map(ReadoutLease);
    let view = readout.as_ref().map_or(
        native_throwable_print_abi::BorrowedException::UNAVAILABLE, |lease| lease.0.readout);
    // Slog.w(tag, message, exception): SYSTEM buffer, WARN, original Throwable. Missing
    // producer readout stays an explicit unsupported-print error, never fabricated text.
    match unsafe { native_framework::native_log_output::write_exception_utf16(native_framework::native_log_output::SYSTEM, 5,
        &"SettingsProvider".to_utf16_vec(),
        &message.to_utf16_vec(), view) } {
        Ok(_) => ptr::null_mut(),
        Err(error) => CallbackFailure::new(native_framework::native_log_wtf::LogPrintFailure::from(error))
            .into_owned_handle(),
    }
}

unsafe extern "C" fn backup_data_changed(
    context: *mut c_void,
    package: Utf8View,
    error: *mut ErrorBuffer,
) -> i32 {
    callback(error, || {
        unsafe { dependencies(context)? }
            .backup
            .data_changed(unsafe { utf8(package, "Backup package")? })
    })
}

fn dependency_operations(
    dependencies: Arc<SettingsProviderImageDependencies>,
    provider_context: &NativeContentProviderContext,
) -> Result<DependencyOperations, String> {
    let notify_effect = ContentResolverNotifyChangeEffect::new(
        provider_context.application_context.content_resolver()?,
        Arc::clone(&dependencies.content_service),
        provider_context.application_context.application_target_sdk()?,
    ).map_err(|error| error.to_string())?;
    // SettingsProvider.SettingsRegistry.MyHandler is distinct from ActivityThread.H, but
    // synchronous on the same original main Looper. Never create a new thread or queue.
    let settings_handler = dependencies.main_handler.create_handler(false, false);
    Ok(DependencyOperations {
        struct_size: size_of::<DependencyOperations>() as u32,
        abi_version: ABI_VERSION,
        context: Arc::into_raw(Arc::new(DependencyContext {
            sources: dependencies,
            provider_context: provider_context.clone(),
            settings_handler, notify_effect,
        })) as *mut DependencyContext as *mut c_void,
        release_context: Some(release_context),
        schedule_main_task: Some(schedule_main_task),
        fill_secure_random: Some(fill_secure_random),
        hmac_sha256: Some(hmac_sha256),
        check_permission: Some(check_permission),
        package_belongs_to_uid: Some(package_belongs_to_uid),
        get_package_facts: Some(get_package_facts),
        get_boot_packages: Some(get_boot_packages),
        get_ssaid_package_uids: Some(get_ssaid_package_uids),
        handle_incoming_user: Some(handle_incoming_user),
        current_user_id: Some(current_user_id),
        user_exists: Some(user_exists),
        is_user_setting_restricted: Some(is_user_setting_restricted),
        profile_parent: Some(profile_parent),
        get_alive_user_ids: Some(get_alive_user_ids),
        is_user_running: Some(is_user_running),
        get_profile_ids_with_disabled: Some(get_profile_ids_with_disabled),
        is_compat_change_enabled: Some(is_compat_change_enabled),
        note_write_settings_app_op: Some(note_write_settings_app_op),
        notify_content_change: Some(notify_content_change),
        report_notification_security: Some(report_notification_security),
        backup_data_changed: Some(backup_data_changed),
        register_user_restrictions_listener: Some(register_user_restrictions_listener),
        register_user_receiver: Some(register_user_receiver),
        register_package_monitor: Some(register_package_monitor),
        fail_registration: Some(fail_registration),
        read_default_resource: Some(default_resources::read_default_resource),
        supported_modems: Some(default_resources::supported_modems),
        open_default_xml: Some(default_resources::open_default_xml),
        database_path: Some(default_resources::database_path),
        string_argument: Some(default_resources::string_argument),
        is_device_upgrading: Some(upgrade_effects::is_device_upgrading),
        legacy_ssaid_packages: Some(upgrade_effects::legacy_ssaid_packages),
        query_accessibility_services: Some(upgrade_effects::query_accessibility_services),
    })
}

struct ImageHost {
    raw: *mut c_void,
    // Drop the C++ verifier metadata first, then this same ActivityThread image loan. Every
    // ProviderInstance/escaped endpoint retains this host through destroy's RETURN.
    image: NativeSettingsProviderImage,
}

unsafe impl Send for ImageHost {}
// The C++ host contains only immutable validated image metadata and the operation table.
// Instance state remains protected by the image's lifecycle/authority locks; Arc owns close.
unsafe impl Sync for ImageHost {}

impl ImageHost {
    fn open(path: &Path, image: NativeSettingsProviderImage) -> Result<Self, String> {
        let path = std::ffi::CString::new(path.as_os_str().as_bytes())
            .map_err(|_| "SettingsProvider image path contains NUL".to_owned())?;
        let mut raw = ptr::null_mut();
        let mut error = [0_u8; ERROR_CAPACITY];
        let status = unsafe {
            native_system_server_settings_provider_image_open_v2(
                path.as_ptr(),
                image.library_handle(),
                image.entry_symbol_identity(),
                &mut raw,
                error.as_mut_ptr(),
                error.len(),
            )
        };
        if status != IMAGE_OK || raw.is_null() {
            return Err(c_string_error(&error, "open SettingsProvider image host"));
        }
        Ok(Self { raw, image })
    }

    fn call(
        &self,
        operation: impl FnOnce(*mut c_void, *mut ErrorBuffer) -> i32,
    ) -> Result<(), String> {
        let mut bytes = [0_u8; ERROR_CAPACITY];
        let mut error = ErrorBuffer {
            data: bytes.as_mut_ptr(),
            capacity: bytes.len(),
            size: 0,
        };
        let status = operation(self.raw, &mut error);
        if status == IMAGE_OK {
            Ok(())
        } else {
            Err(image_error(&error, &bytes, status))
        }
    }
}

impl Drop for ImageHost {
    fn drop(&mut self) {
        unsafe { native_system_server_settings_provider_image_close_v2(self.raw) };
    }
}

fn c_string_error(bytes: &[u8], fallback: &str) -> String {
    bytes
        .iter()
        .position(|byte| *byte == 0)
        .and_then(|end| CStr::from_bytes_with_nul(&bytes[..=end]).ok())
        .and_then(|value| value.to_str().ok())
        .filter(|value| !value.is_empty())
        .unwrap_or(fallback)
        .to_owned()
}

fn image_error(error: &ErrorBuffer, bytes: &[u8], status: i32) -> String {
    if error.size <= error.capacity && error.size <= bytes.len() {
        if let Ok(message) = str::from_utf8(&bytes[..error.size]) {
            if !message.is_empty() {
                return message.to_owned();
            }
        }
    }
    format!("SettingsProvider image operation failed with status {status}")
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Lifecycle {
    Constructed,
    Attached,
    Created,
    Published,
    Detached,
}

struct ProviderInstance {
    host: Arc<ImageHost>,
    raw: *mut c_void,
}
unsafe impl Send for ProviderInstance {}
unsafe impl Sync for ProviderInstance {}
impl Drop for ProviderInstance {
    fn drop(&mut self) {
        unsafe { native_system_server_settings_provider_image_destroy_v2(self.host.raw, self.raw) };
    }
}
struct SettingsProviderImageComponent {
    host: Arc<ImageHost>,
    instance: Arc<ProviderInstance>,
    operations: provider_image::OperationsV3,
    endpoint_id: u64,
    transport: Arc<dyn ContentProviderEndpoint>,
    lifecycle: Lifecycle,
}

unsafe impl Send for SettingsProviderImageComponent {}

impl NativeContentProvider for SettingsProviderImageComponent {
    fn transport(&self) -> Arc<dyn ContentProviderEndpoint> {
        Arc::clone(&self.transport)
    }

    fn attach_info(
        &mut self,
        context: &NativeContentProviderContext,
        info: &ContentProviderPublicationInfo,
    ) -> Result<(), CallbackFailure> {
        if self.lifecycle != Lifecycle::Constructed {
            return Err(CallbackFailure::from_boxed(
                "SettingsProvider attachInfo is not exact-once".into()));
        }
        // Original superclass attachInfo uses the same Context cache/AppOps and
        // constructor allocation whose one Framework Transport will be published.
        if !unsafe { context.attach_image_provider_superclass(self.instance.raw, &self.operations, info) }? {
            // Original once-only mContext block does not run onCreate again, even
            // when a first attachment failed after its partial field commits.
            return Ok(());
        }
        let attach = AttachInfo {
            struct_size: size_of::<AttachInfo>() as u32,
            reserved: 0,
            endpoint_id: self.endpoint_id,
            uid: info.uid,
            user_id: info.user_id,
            package_generation: info.package_generation,
            package_name: Utf8View::new(&info.package_name),
            process_name: Utf8View::new(&info.process_name),
            class_name: Utf8View::new(&info.class_name),
            authority: Utf8View::new(&info.declared_raw_authority),
            direct_boot_aware: info.direct_boot_aware.into(),
            single_user: info.single_user.into(),
            exported: info.exported.into(),
            multiprocess: info.multiprocess.into(),
        };
        self.host.call(|host, error| unsafe {
            native_system_server_settings_provider_image_attach_info_v2(
                host,
                self.instance.raw,
                &attach,
                error,
            )
        }).map_err(|error| CallbackFailure::from_boxed(error.into()))?;
        self.lifecycle = Lifecycle::Attached;
        // ContentProvider.attachInfo invokes the original virtual onCreate before returning;
        // ActivityThread does not own a second callback or inspect its boolean result.
        let failure = unsafe {
            native_system_server_settings_provider_image_on_create_v2(self.host.raw, self.instance.raw)
        };
        if !failure.is_null() {
            return Err(unsafe { CallbackFailure::from_owned_handle(failure) });
        }
        self.lifecycle = Lifecycle::Created;
        Ok(())
    }

    fn acknowledge_activity_thread_publication(&mut self, endpoint_id: u64) -> Result<(), String> {
        if self.lifecycle != Lifecycle::Created || endpoint_id != self.endpoint_id {
            return Err("SettingsProvider publication acknowledgement is stale".to_owned());
        }
        self.host.call(|host, error| unsafe {
            native_system_server_settings_provider_image_acknowledge_v2(
                host,
                self.instance.raw,
                endpoint_id,
                error,
            )
        })?;
        self.lifecycle = Lifecycle::Published;
        Ok(())
    }

    fn detach_from_activity_thread(&mut self, endpoint_id: u64) -> Result<(), String> {
        if self.lifecycle == Lifecycle::Detached || endpoint_id != self.endpoint_id {
            return Err("SettingsProvider detach is duplicate or stale".to_owned());
        }
        self.host.call(|host, error| unsafe {
            native_system_server_settings_provider_image_detach_v2(
                host,
                self.instance.raw,
                endpoint_id,
                error,
            )
        })?;
        self.lifecycle = Lifecycle::Detached;
        Ok(())
    }
}

impl Drop for SettingsProviderImageComponent {
    fn drop(&mut self) {
        if self.lifecycle != Lifecycle::Detached {
            let endpoint_id = self.endpoint_id;
            if let Err(error) = self.host.call(|host, output| unsafe {
                native_system_server_settings_provider_image_detach_v2(
                    host,
                    self.instance.raw,
                    endpoint_id,
                    output,
                )
            }) {
                log::error!("abnormal SettingsProvider image detach failed: {error}");
            }
            self.lifecycle = Lifecycle::Detached;
        }
        // Every escaped endpoint retains this SAME instance root. Its data
        // destructor still runs; the loader independently keeps code resident.
    }
}

/// Exact factory retained only by ActivityThread's pre-registered SettingsProvider component.
pub struct SettingsProviderImageHostFactory {
    image_path: PathBuf,
    max_supported_users: u32,
    package_generation: u64,
    dependencies: Arc<SettingsProviderImageDependencies>,
}

impl SettingsProviderImageHostFactory {
    pub fn new(
        image_path: PathBuf,
        max_supported_users: u32,
        package_generation: u64,
        dependencies: SettingsProviderImageDependencies,
    ) -> Result<Self, String> {
        if !image_path.is_absolute() || max_supported_users == 0 || package_generation == 0 {
            return Err("invalid SettingsProvider image factory identity".to_owned());
        }
        Ok(Self {
            image_path,
            max_supported_users,
            package_generation,
            dependencies: Arc::new(dependencies),
        })
    }
}

impl NativeSettingsSystemProviderHostFactory for SettingsProviderImageHostFactory {
    fn instantiate_settings_provider(
        &self,
        endpoint_id: u64,
        context: &NativeContentProviderContext,
        info: &ContentProviderPublicationInfo,
        image: NativeSettingsProviderImage,
    ) -> Result<Box<dyn NativeContentProvider>, ActivityThreadStartupError> {
        if endpoint_id == 0
            || context.package_name != info.package_name
            || context.process_name != info.process_name
            || context.uid != info.uid
            || i64::from(context.user_id) != i64::from(info.user_id)
            || context.package_generation != info.package_generation
            || info.package_name != PACKAGE
            || info.process_name != PROCESS
            || info.class_name != CLASS
            || info.uid != SYSTEM_UID
            || info.user_id != 0
            || info.package_generation != self.package_generation
            || info.declared_raw_authority != AUTHORITY
            || info.registered_authority.as_deref() != Some(AUTHORITY)
            || !info.direct_boot_aware
            || !info.single_user
            || !info.exported
            || info.multiprocess
        {
            return Err(
                "SettingsProvider factory received a mismatched Package/AMS tuple".into(),
            );
        }
        if !context.application_context.resources_are_bound() {
            let query = PackageResourceAssetQuery::new(&info.package_name, context.user_id,
                SYSTEM_UID as i32, Some(info.package_generation))?;
            let projection = self.dependencies.resource_assets.resource_assets(&query)?;
            if projection.uid() != info.uid {
                return Err("SettingsProvider resource ApplicationInfo UID differs from ProviderInfo".into());
            }
            // ApplicationInfo.overlayPaths already includes APK resourceDirs, in original
            // combinedOverlayPaths order. No direct OMS query or synthetic idmap path.
            let overlays = projection.overlay_paths().map_or_else(Vec::new, |paths|
                paths.overlay_paths().iter().map(PathBuf::from).collect());
            let facts = native_framework::native_framework_resources::PackageResourcesAssetFacts::new(
                projection.package_name().to_owned(), projection.user_id(),
                projection.package_generation(), Some(PathBuf::from(projection.base_resource_path())),
                projection.splits().iter().map(|split| PathBuf::from(split.resource_path())).collect(),
                projection.shared_library_resource_paths().iter().map(PathBuf::from).collect(),
                overlays).map_err(|e| e.to_string())?;
            let base_splits = if projection.isolated_split_loading() && !projection.splits().is_empty() {
                Some(projection.split_dependencies().iter().find(|node| node.asset_index() == 0)
                    .ok_or("Package omitted the base split dependency node")?
                    .configuration_asset_indices())
            } else { None };
            self.dependencies.activity_thread.bind_system_provider_resources(
                info.uid, &facts, base_splits)?;
        }
        let host = Arc::new(ImageHost::open(&self.image_path, image)?);
        let operations = dependency_operations(Arc::clone(&self.dependencies), context)?;
        let mut provider_operations = ptr::null();
        let mut original_failure = ptr::null_mut();
        let request = ConstructRequest {
            struct_size: size_of::<ConstructRequest>() as u32,
            reserved: 0,
            endpoint_id,
            max_supported_users: self.max_supported_users,
            uid: SYSTEM_UID,
            user_id: 0,
            reserved2: 0,
            package_generation: self.package_generation,
            package_name: Utf8View::new(PACKAGE),
            process_name: Utf8View::new(PROCESS),
            class_name: Utf8View::new(CLASS),
            authority: Utf8View::new(AUTHORITY),
            dependencies: &operations,
            provider_operations: &mut provider_operations,
            original_failure: &mut original_failure,
        };
        let mut instance = ptr::null_mut();
        // Owner table validation is complete. A failing constructor may already publish code
        // through callbacks or an original Throwable, so mark the original loader before entry.
        host.image.mark_code_entered();
        let result = host.call(|raw, error| unsafe {
            native_system_server_settings_provider_image_construct_v2(
                raw,
                &request,
                &mut instance,
                error,
            )
        });
        if !original_failure.is_null() {
            return Err(ActivityThreadStartupError::Original(unsafe {
                CallbackFailure::from_owned_handle(original_failure)
            }));
        }
        result?;
        if instance.is_null() {
            return Err("SettingsProvider image returned a null instance".into());
        }
        let instance = Arc::new(ProviderInstance { host: host.clone(), raw: instance });
        let operations = unsafe { *provider_operations.as_ref()
            .ok_or("SettingsProvider constructor omitted its validated public overrides")? };
        let transport = unsafe { context.image_provider_transport(instance.raw,
            operations, instance.clone())? };
        Ok(Box::new(SettingsProviderImageComponent {
            host,
            instance,
            operations,
            endpoint_id,
            transport,
            lifecycle: Lifecycle::Constructed,
        }))
    }
}
