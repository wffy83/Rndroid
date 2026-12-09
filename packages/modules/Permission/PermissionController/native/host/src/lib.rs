// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API-34 Native application image for `com.android.permissioncontroller`.
//!
//! The generated image object, linked with this crate, owns the immutable descriptor
//! `native_permission_controller_app_image_descriptor_v2`.  It supplies the Package-selected ISA
//! and build-produced nonzero image id; this source intentionally contains neither a path-derived
//! identity nor a test placeholder. The sibling package executable remains a distinct artifact;
//! it never embeds or loads this image.
//!
//! All manifest components use the default process.  This image owns the Application, two Native
//! D02 service paths, and all six final-APK bind-time Providers through their original owners.
//! Unreached Provider request behavior remains an explicit error, never empty success.

use binder::binder_impl::IBinderInternal;
use binder::unstable_api::{new_spibinder, AIBinder};
use binder::{FromIBinder, SpIBinder, Strong};
use native_service_lifecycle::ServiceLifecycle;
type ServiceStartArgs = native_service_lifecycle::ServiceStartArgs<ServiceIntentDelivery>;
use native_activity_manager_compat_aidl::aidl::android::app::IActivityManager::IActivityManager;
use native_appops_permission_controller_aidl::aidl::com::android::server::appop::nativeappops::INativeAppOpsPermissionController::INativeAppOpsPermissionController;
use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::INativePackagePermissionController::INativePackagePermissionController;
use native_permission_controller_backend_aidl::aidl::com::android::server::pm::nativepermission::INativePermissionControllerBackend::INativePermissionControllerBackend;
use native_permission_controller_backend_aidl::aidl::com::android::server::pm::nativepermission::INativePermissionManager::INativePermissionManager;
use native_permission_controller_one_time::binder_clients::{
    NativeRuntimePermissionBackupPackageClient, NativeRuntimePermissionBackupPermissionClient,
};
use native_permission_controller_one_time::app_policy::NativePermissionControllerAppPolicy;
use native_permission_controller_one_time::binder_service::{
    NativeOneTimeTimeoutDependencies, NativeOneTimePermissionControllerService,
    OneTimePermissionTimeoutAuthority, PermissionControllerPolicyAuthority,
};
use native_permission_controller_one_time::service::OneTimeSessionConfigReader;
use native_permission_controller_one_time::runtime_backup::{
    ApplicationPrivateRuntimePermissionStagedBackupStore, RuntimePermissionBackupAuthority,
};
use native_permission_controller_one_time::{LocationOwnerClient, OneTimeStatsSink};
use native_permission_controller_role::authority::{RoleContextQueries, RoleControllerAuthority, RolePolicyEnvironment};
mod role_policy;
use native_permission_controller_role::binder_clients::{
    NativeManageRoleHoldersPermissionChecker, NativeRoleAppOpsClient, NativeRoleManagerOwnerClient,
    NativeRolePackageClient, NativeRolePermissionClient,
};
use native_permission_controller_role::binder_service::NativeRoleControllerService;
use native_permission_controller_role::service::{
    RoleControllerOperations, RoleControllerServiceRuntime,
};
use native_permission_controller_role::RolePrivilegeExecutor;
use native_role_controller_model::RoleDefinitions;
use native_role_service_aidl::aidl::com::android::role::nativerole::INativeRole::INativeRole;
use native_handler_runtime::{CallbackFailure, Looper};
use std::collections::BTreeSet;
use std::ffi::{c_void, OsString};
use std::mem::size_of;
use std::os::unix::ffi::OsStringExt;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::ptr;
use std::slice;
use std::str;
use std::sync::{Arc, Mutex, MutexGuard, Weak};

mod service_lifecycle;
mod search_indexables_provider;
#[cfg(test)]
mod service_wire_tests;

mod car_ui_resource_ids {
    include!(concat!(env!("OUT_DIR"), "/permission_controller_car_ui_resource_ids.rs"));
}
mod androidx_startup_resource_ids {
    include!(concat!(env!("OUT_DIR"), "/permission_controller_androidx_startup_resource_ids.rs"));
}

const PERMISSION_CONTROLLER_PACKAGE: &str = "com.android.permissioncontroller";
const PERMISSION_CONTROLLER_PROCESS: &str = PERMISSION_CONTROLLER_PACKAGE;
const PERMISSION_CONTROLLER_SERVICE_CLASS: &str =
    "com.android.permissioncontroller.permission.service.PermissionControllerServiceImpl";
const ROLE_CONTROLLER_SERVICE_CLASS: &str =
    "com.android.permissioncontroller.role.service.RoleControllerServiceImpl";
const HIBERNATION_BROADCAST_RECEIVER_CLASS: &str =
    "com.android.permissioncontroller.hibernation.HibernationBroadcastReceiver";
const PERMISSION_STORAGE_TIME_CHANGE_RECEIVER_CLASS: &str =
    "com.android.permissioncontroller.permission.service.PermissionStorageTimeChangeReceiver";

const API_LEVEL: i32 = 34;
const PER_USER_RANGE: u32 = 100_000;
// Service.attach selects compatibility only below ECLAIR (5); this image validates target 34.
const START_STICKY: i32 = 1;
const IMAGE_ABI_VERSION: u32 = 2;
// ActivityThread's Application facts evolved independently of the image/component ABI.
// v5 adds the original Application/factory selection; Service/Receiver remain v2.
const APPLICATION_FACTS_VERSION: u32 = 5;
const MAX_DOMAIN_PAYLOAD_SIZE: usize = 1024 * 1024;

// This is the pre-existing public ActivityManager service.  It is deliberately not appended to
// NativeBindApplicationData: the five private capability Binders below are the frozen v1 carrier.
const ACTIVITY_SERVICE_NAME: &str = "activity";

// NativeAndroidPermissionControllerApplicationHostOperationV2.  These values are frozen in the
// ActivityThread V2 ABI and each consumes exactly one private Binder strong reference.
const HOST_PACKAGE: u32 = 1;
const HOST_PERMISSION_BACKEND: u32 = 2;
const HOST_PERMISSION_MANAGER: u32 = 3;
const HOST_APP_OPS: u32 = 4;
const HOST_ROLE: u32 = 5;
const HOST_DISPATCH_OK: i32 = 0;

const IMAGE_OK: i32 = 0;
const IMAGE_INVALID_ARGUMENT: i32 = 1;
const IMAGE_COMPONENT_NOT_FOUND: i32 = 2;
const IMAGE_CONSTRUCTION_FAILED: i32 = 3;
const LIFECYCLE_OK: i32 = 0;
const LIFECYCLE_ERROR: i32 = 1;
const LIFECYCLE_UNCAUGHT_CRASH: i32 = 2;
const PARCELABLE_CRASH_INFO_SCHEMA_V1: u32 = 1;

const APPLICATION_ABI: u32 = 7;
const APPLICATION_DOMAIN: u64 = 0x4150_504c_4943_4154;
const SERVICE_ABI: u32 = 4;
const SERVICE_DOMAIN: u64 = 0x5345_5256_4943_4520;
const RECEIVER_ABI: u32 = 2;
const RECEIVER_DOMAIN: u64 = 0x5245_4345_4956_4552;
const RECEIVER_ON_RECEIVE: u32 = 1;

const APPLICATION_ON_CREATE: u32 = 2;
const APPLICATION_ON_TERMINATE: u32 = 4;
// Operation 5 was an invalid Application package-cache callback; leave its number retired.
const APPLICATION_ON_LOW_MEMORY: u32 = 6;
const APPLICATION_ON_TRIM_MEMORY: u32 = 7;

const SERVICE_ON_CREATE: u32 = 1;
const SERVICE_ON_START_COMMAND: u32 = 2;
const SERVICE_ON_TASK_REMOVED: u32 = 3;
const SERVICE_ON_BIND: u32 = 4;
const SERVICE_ON_REBIND: u32 = 5;
const SERVICE_ON_UNBIND: u32 = 6;
const SERVICE_ON_DESTROY: u32 = 7;
const SERVICE_ON_TIMEOUT: u32 = 8;
const SERVICE_ON_LOW_MEMORY: u32 = 9;
const SERVICE_ON_TRIM_MEMORY: u32 = 10;
const SERVICE_OBJECT_TO_STRING: u32 = 11;
const SERVICE_IDENTITY_HASH_CODE: u32 = 12;

/// ApplicationInfo directory fields, not an installd preparation receipt.
/// Paths stay bytes because the ABI does not assume UTF-8 paths.
#[derive(Clone, Debug, Eq, PartialEq)]
struct PermissionControllerApplicationDataPaths {
    /// Package that owns every path in this projection.
    package_name: String,
    /// Full Android UID selected for this application process.
    uid: u32,
    /// Android user selected for this application process.
    user_id: u32,
    /// Package snapshot generation used to resolve these paths.
    package_generation: u64,
    /// Application data directory bytes.
    data_dir: Option<Vec<u8>>,
    /// Credential-protected application data directory bytes.
    credential_protected_data_dir: Option<Vec<u8>>,
    /// Device-protected application data directory bytes.
    device_protected_data_dir: Option<Vec<u8>>,
    /// Whether Context storage defaults to device-protected storage.
    default_to_device_protected_storage: bool,
}

/// Exact Application creation/attach facts retained by this one image instance.
#[derive(Clone, Debug, Eq, PartialEq)]
struct PermissionControllerApplicationFacts {
    /// Selected by ApplicationInfo for the actual hosting process, including default-class policy.
    application_class_name: String,
    /// Independent declared AppComponentFactory; never inferred from Application's class name.
    app_component_factory: Option<String>,
    /// Exact process name selected by Package.
    process_name: String,
    /// Exact package name selected by Package.
    package_name: String,
    /// Full Android UID selected for the process.
    uid: u32,
    /// Android user selected for the process.
    user_id: u32,
    /// Package target SDK used by compatibility gates.
    target_sdk_version: i32,
    /// Whether Package identifies this as a system application.
    is_system_app: bool,
    /// Package's FLAG_DEBUGGABLE, retained through factory -> Application.attach equality.
    is_debuggable: bool,
    /// Exact disabled PlatformCompat change IDs for this bind.
    disabled_compat_changes: Vec<i64>,
    /// Whether this is a persistent application process.
    persistent: bool,
    /// Whether this is an isolated application process.
    isolated: bool,
    /// Whether this is an SDK sandbox process.
    sdk_sandbox: bool,
    /// Whether ActivityManager bound the application for backup only.
    restricted_backup_mode: bool,
    /// This package's LoadedApk directories; filesystem operations retain their actual errors.
    data_paths: PermissionControllerApplicationDataPaths,
}

/// Complete API-34 `ParcelableCrashInfo(Throwable)` projection captured by the real component
/// exception owner after Instrumentation has declined to consume the exception.
///
/// Every field remains raw Java UTF-16. In particular, unpaired surrogate code units must not be
/// normalized through a Rust `String`. This carrier is image-private so a Binder/domain error,
/// lifecycle-state diagnostic, or Rust panic cannot be relabeled as a managed Throwable.
#[derive(Clone, Debug, Eq, PartialEq)]
struct PermissionControllerParcelableCrashInfo {
    exception_handler_class_name: Vec<u16>,
    exception_class_name: Vec<u16>,
    exception_message: Option<Vec<u16>>,
    throw_file_name: Option<Vec<u16>>,
    throw_class_name: Vec<u16>,
    throw_method_name: Vec<u16>,
    throw_line_number: i32,
    stack_trace: Vec<u16>,
    crash_tag: Option<Vec<u16>>,
}

/// Image-local component callback result. `ExactUncaughtCrash` is deliberately unavailable to
/// the generic NativeService/String and panic paths; only a real PermissionController component
/// exception owner may construct it from its source-equivalent escaping exception.
#[derive(Debug)]
enum PermissionControllerComponentDispatchError {
    Internal(String),
    #[allow(dead_code)]
    ExactUncaughtCrash(Box<PermissionControllerParcelableCrashInfo>),
}

impl From<String> for PermissionControllerComponentDispatchError {
    fn from(error: String) -> Self {
        Self::Internal(error)
    }
}

type PermissionControllerComponentResult<T> = Result<T, PermissionControllerComponentDispatchError>;

// Protocol/state diagnostics are Native failures, not reconstructed AOSP Throwables. The APP's
// existing typed dispatcher transports real callee CallbackFailures separately and unchanged.
fn application_callback_diagnostic(detail: String) -> CallbackFailure {
    CallbackFailure::new(AccessibilityCallbackError(
        PermissionControllerComponentDispatchError::Internal(detail)))
}

/// Application dependencies; Service policy is composed only for the selected Service.
///
/// The image must build this graph locally from verified Binder capabilities and app-owned
/// implementations. There is no launcher injection, global registry, Java fallback, external
/// Rust trait-object factory, or substitute owner state.
struct NativePermissionControllerImageDependencies {
    /// One-shot ActivityThread capabilities, not a readiness check for unrelated owners.
    owner_graph: Arc<PermissionControllerImageOwnerGraph>,
}

/// The five private owner Binders after the image has consumed ActivityThread's synchronous
/// constructor capability but before it has typed them.  This type is intentionally local to the
/// image: no global service cache, launcher injection, or Rust trait-object ABI is involved.
struct PermissionControllerPrivateBinderHandles {
    package_service: SpIBinder,
    permission_service: SpIBinder,
    permission_manager: SpIBinder,
    app_ops_service: SpIBinder,
    role_service: SpIBinder,
}

/// The complete typed Binder portion of one image-local PermissionController owner graph.
///
/// The public ActivityManager endpoint remains public AOSP service `activity`; the other five
/// endpoints are private per-bind capabilities and therefore are never looked up by name.
struct PermissionControllerImageOwnerGraph {
    activity_manager: Strong<dyn IActivityManager>,
    package_service: Strong<dyn INativePackagePermissionController>,
    permission_service: Strong<dyn INativePermissionControllerBackend>,
    permission_manager: Strong<dyn INativePermissionManager>,
    app_ops_service: Strong<dyn INativeAppOpsPermissionController>,
    role_service: Strong<dyn INativeRole>,
}

/// Timeout-request dependencies, not synchronous Service construction prerequisites.
struct OneTimeTimeoutLocalOwners {
    location: Arc<dyn LocationOwnerClient>,
    stats: Arc<dyn OneTimeStatsSink>,
}

/// Original ServiceImpl timeout override, retaining the real user/Context attribution and
/// original Binder graph. Construction performs no timeout work or unrelated owner lookup.
struct PermissionControllerOneTimeTimeout {
    graph: Arc<PermissionControllerImageOwnerGraph>,
    user_id: u32,
    application: native_application_client::Application,
    base_context: native_permission_controller_one_time::binder_clients::PermissionControllerBaseContext,
}
impl OneTimePermissionTimeoutAuthority for PermissionControllerOneTimeTimeout {
    fn on_one_time_permission_session_timeout(&self, package_name: &str) -> Result<(), String> {
        let local = OneTimeTimeoutLocalOwners::try_create().map_err(|error| error.to_string())?;
        let owner = NativeOneTimeTimeoutDependencies {
            user_id: self.user_id,
            package_service: self.graph.package_service.clone(),
            permission_service: self.graph.permission_service.clone(),
            app_ops_service: self.graph.app_ops_service.clone(),
            base_context: Arc::clone(&self.base_context),
            permission_manager: self.graph.permission_manager.clone(),
            location: local.location,
            stats: local.stats,
            session_config_reader: Arc::new(PermissionControllerSessionConfigReader {
                application: self.application.clone(), user_id: self.user_id,
            }),
            additional_platform_groups: native_permission_controller_one_time::permission_mapping::PermissionMapping::process_shared(),
        }.into_owner();
        owner.on_one_time_permission_session_timeout(package_name)
            .map(|_| ()).map_err(|error| error.to_string())
    }
}

/// Utils.getOneTimePermissionsTimeout/getOneTimePermissionsKilledDelay(false).
/// Retains only the real Context's attribution package, not DeviceConfig values or an owner.
struct PermissionControllerSessionConfigReader {
    application: native_application_client::Application,
    user_id: u32,
}

impl OneTimeSessionConfigReader for PermissionControllerSessionConfigReader {
    fn read_session_parameters(
        &self,
    ) -> Result<native_permission_controller_one_time::OneTimeSessionParameters, String> {
        // Lazy lookup happens inside AppPermissionGroup's original cleared-identity scope,
        // never while constructing Application/Service. Both reads remain live and ordered.
        let client = native_device_config_read::ApplicationDeviceConfig::new(
            self.application.clone(), self.user_id as i32);
        let get_long = |key, default| match client.get_long("permissions", key, default) {
            Ok(value) => Ok(value),
            Err(error) => Err(error.to_string()),
        };
        Ok(native_permission_controller_one_time::OneTimeSessionParameters {
            timeout_millis: get_long("one_time_permissions_timeout_millis", 60_000)?,
            killed_delay_millis: get_long("one_time_permissions_killed_delay_millis", 5_000)?,
        })
    }
}

/// Original owner attachment that this image may consume but must never synthesize.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PermissionControllerHostAttachment {
    LocationPolicy,
    OneTimePermissionStats,
}

/// Typed construction failure for the currently unattached image-local owner set.
#[derive(Debug)]
struct PermissionControllerHostAttachmentError {
    missing: Vec<PermissionControllerHostAttachment>,
}

impl std::fmt::Display for PermissionControllerHostAttachmentError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "PermissionController original-owner implementations are unavailable: {:?}",
            self.missing
        )
    }
}

impl std::error::Error for PermissionControllerHostAttachmentError {}

#[repr(C)]
#[derive(Clone, Copy)]
/// Borrowed UTF-8 string view used only by the image-local dependency ABI.
struct NativePermissionControllerImageUtf8ViewV1 {
    /// Borrowed UTF-8 bytes; may be null only when `size` is zero.
    data: *const u8,
    /// Number of bytes addressed by `data`.
    size: usize,
}

type FfiDestroyInstance = unsafe extern "C" fn(*mut c_void);
type FfiLifecycleDispatch = unsafe extern "C" fn(
    *mut c_void,
    *const FfiLifecycleRequestV2,
    *mut FfiLifecycleResponseV2,
) -> i32;
type FfiLifecycleHostDispatch = unsafe extern "C" fn(
    *const c_void,
    *const FfiLifecycleRequestV2,
    *mut FfiLifecycleResponseV2,
) -> i32;

#[repr(C)]
struct FfiFactoryRequestV2 {
    struct_size: u32,
    reserved: u32,
    class_name: NativePermissionControllerImageUtf8ViewV1,
    payload: *const u8,
    payload_size: u64,
    host_context: *const c_void,
    host_dispatch: Option<FfiLifecycleHostDispatch>,
    original_failure: *mut *mut c_void,
}

#[repr(C)]
struct FfiBackupAgentRequestV1 {
    struct_size: u32,
    reserved: u32,
    declared_agent_name: NativePermissionControllerImageUtf8ViewV1,
}

use native_application_abi::image::Component as FfiComponentV2;

#[repr(C)]
struct FfiLifecycleRequestV2 {
    struct_size: u32,
    operation: u32,
    payload: *const u8,
    payload_size: u64,
    host_context: *const c_void,
    host_dispatch: Option<FfiLifecycleHostDispatch>,
    outer_application_reference: *const native_application_abi::Reference,
    receiver_context: *const native_application_abi::Context,
    source_binding: *const native_application_abi::SourceBinding,
}

#[repr(C)]
struct FfiLifecycleResponseV2 {
    struct_size: u32,
    reserved: u32,
    payload: *mut u8,
    payload_capacity: u64,
    payload_size: u64,
    error_buffer: *mut u8,
    error_capacity: u32,
    error_size: u32,
    binder: *mut AIBinder,
}

#[repr(C)]
struct FfiLifecycleOperationsV2 {
    struct_size: u32,
    reserved: u32,
    domain: u64,
    dispatch: Option<FfiLifecycleDispatch>,
}
#[repr(C)]
struct FfiServiceOperationsV3 {
    lifecycle: FfiLifecycleOperationsV2,
    dispatch_typed: Option<unsafe extern "C" fn(*mut c_void, *const FfiLifecycleRequestV2,
        *mut FfiLifecycleResponseV2, *mut i32) -> *mut c_void>,
}

#[repr(C)]
struct FfiApplicationOperationsV3 {
    struct_size: u32,
    reserved: u32,
    domain: u64,
    dispatch: Option<unsafe extern "C" fn(*mut c_void, *const FfiLifecycleRequestV2,
        *mut FfiLifecycleResponseV2, *mut i32) -> *mut c_void>,
}

use native_system_resources_client::ImageResourcesResult;
#[repr(C)]
struct FfiApplicationOperationsV7 {
    prefix: FfiApplicationOperationsV3,
    get_resources: unsafe extern "C" fn(*mut c_void, *mut ImageResourcesResult) -> *mut c_void,
    // Existing Application V5 nullable constructor table; this image declares none.
    create_declared_drawable: Option<unsafe extern "C" fn(*const u16, usize, *mut bool,
        *mut native_application_abi::Reference) -> *mut c_void>,
    create_declared_view: Option<unsafe extern "C" fn(*const u16, usize,
        *const c_void, *const c_void, *mut bool, *mut native_application_abi::Reference) -> *mut c_void>,
}


extern "C" {
    #[link_name = "AIBinder_incStrong"]
    fn aibinder_inc_strong(binder: *mut AIBinder);
    #[link_name = "AIBinder_decStrong"]
    fn aibinder_dec_strong(binder: *mut AIBinder);
}

/// Original image-local factory state, never exported as metadata.
#[repr(C)]
struct NativePermissionControllerImageContextV2 {
    application: Mutex<Option<Weak<PermissionControllerImageApplication>>>,
}

impl NativePermissionControllerImageContextV2 {
    const fn new() -> Self {
        Self {
            application: Mutex::new(None),
        }
    }

    fn install(
        &self,
        application: &Arc<PermissionControllerImageApplication>,
    ) -> Result<(), String> {
        let mut slot = lock_unpoisoned(&self.application);
        if slot.as_ref().and_then(Weak::upgrade).is_some() {
            return Err("PermissionController image already has a live Application".to_owned());
        }
        *slot = Some(Arc::downgrade(application));
        Ok(())
    }

    fn application(&self) -> Result<Arc<PermissionControllerImageApplication>, String> {
        let mut slot = lock_unpoisoned(&self.application);
        match slot.as_ref().and_then(Weak::upgrade) {
            Some(application) => Ok(application),
            None => {
                *slot = None;
                Err("PermissionController Service requested without a live Application".to_owned())
            }
        }
    }

    fn clear(&self, application: &Arc<PermissionControllerImageApplication>) {
        let mut slot = lock_unpoisoned(&self.application);
        if slot
            .as_ref()
            .and_then(Weak::upgrade)
            .map(|active| Arc::ptr_eq(&active, application))
            .unwrap_or(true)
        {
            *slot = None;
        }
    }
}

static PERMISSION_CONTROLLER_IMAGE_CONTEXT: NativePermissionControllerImageContextV2 =
    NativePermissionControllerImageContextV2::new();

static APPLICATION_OPERATIONS_V5: FfiApplicationOperationsV7 = FfiApplicationOperationsV7 {
    prefix: FfiApplicationOperationsV3 {
        struct_size: size_of::<FfiApplicationOperationsV7>() as u32,
        reserved: 0,
        domain: APPLICATION_DOMAIN,
        dispatch: Some(native_permission_controller_application_dispatch_v2),
    },
    get_resources: permission_controller_application_resources,
    create_declared_drawable: None,
    create_declared_view: None,
};

// API: M:android.content.ContextWrapper#getResources()
unsafe extern "C" fn permission_controller_application_resources(instance: *mut c_void,
    output: *mut ImageResourcesResult) -> *mut c_void {
    let Some(output) = output.as_mut() else {
        return CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidInput,
            "null PermissionController Application.getResources result")).into_owned_handle();
    };
    *output = ImageResourcesResult::new(None);
    let Some(application) = instance.cast::<Arc<PermissionControllerImageApplication>>().as_ref() else {
        return CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidInput,
            "null PermissionController Application.getResources instance")).into_owned_handle();
    };
    // The image instance roots this same Application/base across its inherited SDK getter.
    match application.base.resources_sdk_view() {
        Ok(view) => {
            *output = ImageResourcesResult::new(view);
            ptr::null_mut()
        }
        Err(failure) => failure.into_owned_handle(),
    }
}
static SERVICE_OPERATIONS_V3: FfiServiceOperationsV3 = FfiServiceOperationsV3 {
    lifecycle: FfiLifecycleOperationsV2 {
        struct_size: size_of::<FfiServiceOperationsV3>() as u32,
        reserved: 0, domain: SERVICE_DOMAIN,
        dispatch: Some(native_permission_controller_service_dispatch_v2),
    },
    dispatch_typed: Some(native_permission_controller_service_dispatch_typed),
};
unsafe extern "C" fn native_permission_controller_service_dispatch_typed(instance: *mut c_void,
    request: *const FfiLifecycleRequestV2, response: *mut FfiLifecycleResponseV2, status: *mut i32) -> *mut c_void {
    let Some(status) = status.as_mut() else {
        return service_callback_diagnostic("null Service status output".into()).into_owned_handle();
    };
    *status = LIFECYCLE_ERROR;
    let response = match initialize_lifecycle_response(response) {
        Ok(response) => response,
        Err(error) => return service_callback_diagnostic(error).into_owned_handle(),
    };
    let result = catch_unwind(AssertUnwindSafe(|| -> Result<i32, CallbackFailure> {
        let request_value = lifecycle_request(request).map_err(service_callback_diagnostic)?;
        if request_value.operation == SERVICE_ON_CREATE {
            let service = service_instance(instance).map_err(service_callback_diagnostic)?;
            service_on_create(service, request_value, response)?;
            Ok(LIFECYCLE_OK)
        } else if matches!(request_value.operation, SERVICE_ON_BIND | SERVICE_ON_REBIND
            | SERVICE_ON_UNBIND | SERVICE_ON_DESTROY | SERVICE_OBJECT_TO_STRING
            | SERVICE_IDENTITY_HASH_CODE | SERVICE_ON_TRIM_MEMORY | native_service_context_client::SERVICE_CONSTRUCTOR_FIELDS
            | native_service_context_client::SERVICE_CONFIGURATION_CHANGED) {
            let service = service_instance(instance).map_err(service_callback_diagnostic)?;
            service_binding_callback(service, request_value, response)?;
            Ok(LIFECYCLE_OK)
        } else {
            // The unchanged start/task/low-memory callbacks retain their current V2 contract.
            Ok(native_permission_controller_service_dispatch_v2(instance, request, response))
        }
    }));
    match result {
        Ok(Ok(result)) => { *status = result; ptr::null_mut() },
        Ok(Err(error)) => error.into_owned_handle(),
        Err(_) => service_callback_diagnostic("PermissionController Service callback panicked".into())
            .into_owned_handle(),
    }
}

fn service_callback_diagnostic(message: String) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message))
}

unsafe fn service_binding_callback(service: &mut PermissionControllerImageService,
    request: &FfiLifecycleRequestV2, response: &mut FfiLifecycleResponseV2)
    -> Result<(), CallbackFailure> {
    if request.host_context.is_null() || request.host_dispatch.is_none() {
        return Err(service_callback_diagnostic(
            "Service lifecycle lost its ActivityThread host capability".into()));
    }
    match request.operation {
        SERVICE_ON_TRIM_MEMORY => {
            let payload=lifecycle_payload(request).map_err(service_callback_diagnostic)?;
            let level=decode_one_i32(payload).map_err(service_callback_diagnostic)?;
            service.service.on_trim_memory(level)?;
            ensure_empty_response(response).map_err(service_callback_diagnostic)
        }
        native_service_context_client::SERVICE_CONFIGURATION_CHANGED => {
            use native_service_context_client::Configuration;
            if request.payload_size != size_of::<Configuration>() as u64 || request.payload.is_null() {
                return Err(service_callback_diagnostic("invalid Service Configuration reference".into()));
            }
            let configuration = &*request.payload.cast::<Configuration>();
            if !configuration.has_original_owner() {
                return Err(service_callback_diagnostic("invalid Service Configuration object".into()));
            }
            service.service.on_configuration_changed(configuration)
                .map_err(service_callback_diagnostic)?;
            ensure_empty_response(response).map_err(service_callback_diagnostic)
        }
        native_service_context_client::SERVICE_CONSTRUCTOR_FIELDS => {
            use native_service_context_client::{ServiceConstructorFields, ServiceConstructorRequest};
            if request.payload_size != size_of::<ServiceConstructorRequest>() as u64
                || request.payload.is_null() {
                return Err(service_callback_diagnostic("invalid Service constructor request".into()));
            }
            let query = &*request.payload.cast::<ServiceConstructorRequest>();
            let receive = query.receive.ok_or_else(||
                service_callback_diagnostic("Service constructor has no receiver".into()))?;
            let class = service.service.constructor_class_identity();
            let fields = ServiceConstructorFields {
                struct_size: size_of::<ServiceConstructorFields>() as u32,
                reserved: 0,
                class_name: class.name.as_ptr(), class_name_size: class.name.len(),
                simple_class_name: class.simple_name.as_ptr(), simple_class_name_size: class.simple_name.len(),
                // Both real PermissionController classes inherit ordinary Service,
                // not AbstractInputMethodService; no opaque reference is guessed.
                abstract_input_method_service: ptr::null(),
                wallpaper_service: ptr::null(),
                wallpaper_virtual: ptr::null(),
                identity_hash_code: service.service.identity_hash_code(),
            };
            receive(query.output, &fields);
            ensure_empty_response(response).map_err(service_callback_diagnostic)
        }
        SERVICE_IDENTITY_HASH_CODE => {
            require_empty_payload(request).map_err(service_callback_diagnostic)?;
            write_i32_response(response, service.service.identity_hash_code())
                .map_err(service_callback_diagnostic)
        }
        SERVICE_OBJECT_TO_STRING => {
            require_empty_payload(request).map_err(service_callback_diagnostic)?;
            let text = service.service.object_to_string_utf16()?;
            let length = u32::try_from(text.len()).map_err(|_| service_callback_diagnostic(
                "Service object text exceeds image payload size".into()))?;
            let mut payload = Vec::with_capacity(4 + text.len() * 2);
            payload.extend_from_slice(&length.to_le_bytes());
            for unit in text { payload.extend_from_slice(&unit.to_le_bytes()); }
            write_response_payload(response, &payload).map_err(service_callback_diagnostic)
        }
        SERVICE_ON_BIND => {
            let intent = decode_one_intent(lifecycle_payload(request)
                .map_err(service_callback_diagnostic)?).map_err(service_callback_diagnostic)?;
            let endpoint = service.service.on_bind(&intent)?;
            write_bind_response(response, endpoint.as_ref()).map_err(service_callback_diagnostic)
        }
        SERVICE_ON_REBIND => {
            let intent = decode_one_intent(lifecycle_payload(request)
                .map_err(service_callback_diagnostic)?).map_err(service_callback_diagnostic)?;
            service.service.on_rebind(&intent)?;
            ensure_empty_response(response).map_err(service_callback_diagnostic)
        }
        SERVICE_ON_UNBIND => {
            let intent = decode_one_intent(lifecycle_payload(request)
                .map_err(service_callback_diagnostic)?).map_err(service_callback_diagnostic)?;
            write_bool_response(response, service.service.on_unbind(&intent)?)
                .map_err(service_callback_diagnostic)
        }
        SERVICE_ON_DESTROY => {
            require_empty_payload(request).map_err(service_callback_diagnostic)?;
            service.service.on_destroy()?;
            ensure_empty_response(response).map_err(service_callback_diagnostic)
        }
        _ => unreachable!("selected Service binding lifecycle operation"),
    }
}

unsafe fn service_on_create(service: &mut PermissionControllerImageService,
    request: &FfiLifecycleRequestV2, response: &mut FfiLifecycleResponseV2)
    -> Result<(), CallbackFailure> {
    if request.host_context.is_null() || request.host_dispatch.is_none() {
        return Err(service_callback_diagnostic(
            "Service lifecycle lost its ActivityThread host capability".into()));
    }
    require_empty_payload(request).map_err(service_callback_diagnostic)?;
    let base = service_base_context(request).map_err(service_callback_diagnostic)?;
    *lock_unpoisoned(&service.base_context) = Some(base);
    service.service.on_create_typed()?;
    ensure_empty_response(response).map_err(service_callback_diagnostic)
}


#[no_mangle]
unsafe extern "C" fn native_permission_controller_instantiate_application_v2(
    request: *const FfiFactoryRequestV2,
    out_component: *mut FfiComponentV2,
) -> i32 {
    let image_context = ptr::addr_of!(PERMISSION_CONTROLLER_IMAGE_CONTEXT).cast_mut().cast();
    if !initialize_component(out_component) {
        native_log_output::error(4 /* LOG_ID_CRASH */, "PermissionController",
            "Application image constructor has no component output");
        return IMAGE_INVALID_ARGUMENT;
    }
    catch_unwind(AssertUnwindSafe(|| {
        instantiate_application_impl(image_context, request, out_component)
    }))
    .unwrap_or(IMAGE_CONSTRUCTION_FAILED)
}

fn invalid_application_factory(detail: &str) -> i32 {
    native_log_output::error(4 /* LOG_ID_CRASH */, "PermissionController",
        &format!("Application image constructor rejected bind facts: {detail}"));
    IMAGE_INVALID_ARGUMENT
}

unsafe fn instantiate_application_impl(
    image_context: *mut c_void,
    request: *const FfiFactoryRequestV2,
    out_component: *mut FfiComponentV2,
) -> i32 {
    let context = match image_context_from_raw(image_context) {
        Ok(context) => context,
        Err(error) => return invalid_application_factory(&error),
    };
    let request = match factory_request(request) {
        Ok(request) => request,
        Err(error) => return invalid_application_factory(&error),
    };
    if !utf8_view_equals(request.class_name, b"")
        || request.host_context.is_null() != request.host_dispatch.is_none()
    {
        return invalid_application_factory("Application class name or private host callback is invalid");
    }
    let payload = match factory_payload(request) {
        Ok(payload) => payload,
        Err(error) => return invalid_application_factory(&error),
    };
    let facts = match decode_application_facts(payload) {
        Ok(facts) => facts,
        Err(error) => return invalid_application_factory(&error),
    };
    if let Err(error) = validate_application_facts(&facts) {
        return invalid_application_factory(&error);
    }
    let dependencies = match take_dependencies(request) {
        Ok(dependencies) => dependencies,
        Err(_) => return IMAGE_CONSTRUCTION_FAILED,
    };
    let application = Arc::new(PermissionControllerImageApplication::new(
        dependencies,
        facts,
    ));
    if context.install(&application).is_err() {
        return IMAGE_CONSTRUCTION_FAILED;
    }
    let application_base = application.base.owner_reference().clone().into_image_transfer();
    write_component(
        out_component,
        Box::into_raw(Box::new(application)).cast(),
        APPLICATION_ABI,
        ptr::addr_of!(APPLICATION_OPERATIONS_V5).cast(),
        native_permission_controller_destroy_application_v2,
    );
    (*out_component).application_base = application_base;
    IMAGE_OK
}

#[no_mangle]
unsafe extern "C" fn native_permission_controller_instantiate_service_v2(
    request: *const FfiFactoryRequestV2,
    out_component: *mut FfiComponentV2,
) -> i32 {
    let image_context = ptr::addr_of!(PERMISSION_CONTROLLER_IMAGE_CONTEXT).cast_mut().cast();
    if !initialize_component(out_component) {
        return IMAGE_INVALID_ARGUMENT;
    }
    catch_unwind(AssertUnwindSafe(|| {
        instantiate_service_impl(image_context, request, out_component)
    }))
    .unwrap_or(IMAGE_CONSTRUCTION_FAILED)
}

unsafe fn instantiate_service_impl(
    image_context: *mut c_void,
    request: *const FfiFactoryRequestV2,
    out_component: *mut FfiComponentV2,
) -> i32 {
    let context = match image_context_from_raw(image_context) {
        Ok(context) => context,
        Err(_) => return IMAGE_INVALID_ARGUMENT,
    };
    let request = match factory_request(request) {
        Ok(request) => request,
        Err(_) => return IMAGE_INVALID_ARGUMENT,
    };
    if request.host_context.is_null() || request.host_dispatch.is_none() {
        return IMAGE_INVALID_ARGUMENT;
    }
    let class_name = match utf8_view(request.class_name) {
        Ok(class_name) if !class_name.is_empty() => class_name,
        _ => return IMAGE_INVALID_ARGUMENT,
    };
    let payload = match factory_payload(request) {
        Ok(payload) => payload,
        Err(_) => return IMAGE_INVALID_ARGUMENT,
    };
    let facts = match decode_service_facts(payload) {
        Ok(facts)
            if facts.class_name == class_name && validate_common_service_facts(&facts).is_ok() =>
        {
            facts
        }
        _ => return IMAGE_INVALID_ARGUMENT,
    };
    let application = match context.application() {
        Ok(application) => application,
        Err(_) => return IMAGE_CONSTRUCTION_FAILED,
    };
    let base_context = Arc::new(Mutex::new(None));
    let service = match application.instantiate_service(&facts, Arc::clone(&base_context)) {
        Ok(service) => service,
        Err(_) if manifest_service_requires_external_domain(class_name) => {
            return IMAGE_CONSTRUCTION_FAILED;
        }
        Err(_) if known_manifest_service(class_name) => return IMAGE_CONSTRUCTION_FAILED,
        Err(_) => return IMAGE_COMPONENT_NOT_FOUND,
    };
    write_component(
        out_component,
        Box::into_raw(Box::new(PermissionControllerImageService { service, base_context })).cast(),
        SERVICE_ABI,
        ptr::addr_of!(SERVICE_OPERATIONS_V3).cast(),
        native_permission_controller_destroy_service_v2,
    );
    IMAGE_OK
}

#[no_mangle]
unsafe extern "C" fn native_permission_controller_instantiate_receiver_v2(
    request: *const FfiFactoryRequestV2,
    out_component: *mut FfiComponentV2,
) -> i32 {
    let image_context = ptr::addr_of!(PERMISSION_CONTROLLER_IMAGE_CONTEXT).cast_mut().cast();
    if !initialize_component(out_component) {
        return IMAGE_INVALID_ARGUMENT;
    }
    catch_unwind(AssertUnwindSafe(|| {
        instantiate_receiver_impl(image_context, request, out_component)
    }))
    .unwrap_or(IMAGE_CONSTRUCTION_FAILED)
}

static HIBERNATION_RECEIVER_OPERATIONS: FfiApplicationOperationsV3 = FfiApplicationOperationsV3 {
    struct_size: size_of::<FfiApplicationOperationsV3>() as u32,
    reserved: 0,
    domain: RECEIVER_DOMAIN,
    dispatch: Some(hibernation_receiver_on_receive),
};

static STORAGE_TIME_CHANGE_RECEIVER_OPERATIONS: FfiApplicationOperationsV3 =
    FfiApplicationOperationsV3 {
        struct_size: size_of::<FfiApplicationOperationsV3>() as u32,
        reserved: 0,
        domain: RECEIVER_DOMAIN,
        dispatch: Some(storage_time_change_receiver_on_receive),
    };

unsafe fn write_stateless_receiver(
    out_component: *mut FfiComponentV2,
    operations: *const FfiApplicationOperationsV3,
) {
    let Some(out_component) = out_component.as_mut() else {
        return;
    };
    ptr::write(
        out_component,
        FfiComponentV2 {
            struct_size: size_of::<FfiComponentV2>() as u32,
            interface_abi_version: RECEIVER_ABI,
            interface_struct_size: size_of::<FfiApplicationOperationsV3>() as u32,
            reserved: 0,
            instance: ptr::null_mut(),
            operations: operations.cast(),
            destroy_instance: None,
            application_base: native_application_abi::ReferenceTransfer::empty(),
        },
    );
}

fn decode_broadcast_action(payload: &[u8]) -> Result<Option<String>, String> {
    let mut decoder = WireDecoder::new(payload)?;
    require_schema(&mut decoder)?;
    let intent = decode_intent(&mut decoder)?;
    Ok(intent.action)
}

fn current_wall_time_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

fn log_receiver_error(tag: &str, message: &str) {
    let tag_u16: Vec<u16> = tag.encode_utf16().collect();
    let msg_u16: Vec<u16> = message.encode_utf16().collect();
    let _ = native_log_output::println(6, Some(&tag_u16), Some(&msg_u16));
}

unsafe fn receiver_default_shared_preferences(
    request: &FfiLifecycleRequestV2,
) -> Result<native_shared_preferences_client::NativeSharedPreferences, CallbackFailure> {
    let context = request
        .receiver_context
        .as_ref()
        .ok_or_else(|| application_callback_diagnostic("selected receiver Context is absent".into()))?;
    let package_name = context.package_name();
    let app_context = native_application_client::ApplicationContext::from_context(context)
        .ok_or_else(|| application_callback_diagnostic("invalid receiver Context".into()))?;
    let prefs_name = format!("{package_name}_preferences");
    app_context.get_shared_preferences_named(&prefs_name)
}

unsafe fn dispatch_receiver_callback(
    request: *const FfiLifecycleRequestV2,
    response: *mut FfiLifecycleResponseV2,
    status: *mut i32,
    handler: impl FnOnce(&FfiLifecycleRequestV2, Option<&str>) -> Result<(), CallbackFailure>,
) -> *mut c_void {
    let boundary = |detail: String| application_callback_diagnostic(detail).into_owned_handle();
    let Some(status) = status.as_mut() else {
        return boundary("null Receiver status output".into());
    };
    *status = LIFECYCLE_ERROR;
    if let Err(error) = initialize_lifecycle_response(response) {
        return boundary(error);
    }
    let result = catch_unwind(AssertUnwindSafe(|| -> Result<(), CallbackFailure> {
        let request = lifecycle_request(request).map_err(application_callback_diagnostic)?;
        if request.operation != RECEIVER_ON_RECEIVE {
            return Err(application_callback_diagnostic(
                "unsupported Receiver lifecycle operation".into(),
            ));
        }
        let payload = lifecycle_payload(request).map_err(application_callback_diagnostic)?;
        let action = decode_broadcast_action(payload).map_err(application_callback_diagnostic)?;
        handler(request, action.as_deref())?;
        *status = LIFECYCLE_OK;
        Ok(())
    }))
    .unwrap_or_else(|_| Err(application_callback_diagnostic("Receiver callback panicked".into())));
    result.err().map_or(ptr::null_mut(), CallbackFailure::into_owned_handle)
}

// API: M:android.content.BroadcastReceiver#onReceive(android.content.Context,android.content.Intent)
unsafe extern "C" fn hibernation_receiver_on_receive(
    _instance: *mut c_void,
    request: *const FfiLifecycleRequestV2,
    response: *mut FfiLifecycleResponseV2,
    status: *mut i32,
) -> *mut c_void {
    const LOG_TAG: &str = "HibernationPolicy";
    const KEY_START_TIME: &str = "first_boot_time";
    const KEY_BOOT_TIME_SNAPSHOT: &str = "ah_boot_time_snapshot";
    const KEY_ELAPSED_REALTIME_SNAPSHOT: &str = "ah_elapsed_realtime_snapshot";
    const SNAPSHOT_UNINITIALIZED: i64 = -1;

    dispatch_receiver_callback(request, response, status, |req, action| {
        match action {
            Some("android.intent.action.TIME_SET" | "android.intent.action.TIMEZONE_CHANGED") => {
                // Original HibernationPolicy.adjustStartTimeOfUnusedAppTracking(context.sharedPreferences).
                let prefs = receiver_default_shared_preferences(req)?;
                let boot_snapshot = prefs.get_long(KEY_BOOT_TIME_SNAPSHOT, SNAPSHOT_UNINITIALIZED)?;
                let (actual_sys, actual_rt, diff_sys) = if boot_snapshot == SNAPSHOT_UNINITIALIZED {
                    log_receiver_error(LOG_TAG, "PREF_KEY_BOOT_TIME_SNAPSHOT is not initialized");
                    (SNAPSHOT_UNINITIALIZED, SNAPSHOT_UNINITIALIZED, SNAPSHOT_UNINITIALIZED)
                } else {
                    let rt_snapshot =
                        prefs.get_long(KEY_ELAPSED_REALTIME_SNAPSHOT, SNAPSHOT_UNINITIALIZED)?;
                    if rt_snapshot == SNAPSHOT_UNINITIALIZED {
                        log_receiver_error(
                            LOG_TAG,
                            "PREF_KEY_ELAPSED_REALTIME_SNAPSHOT is not initialized",
                        );
                        (SNAPSHOT_UNINITIALIZED, SNAPSHOT_UNINITIALIZED, SNAPSHOT_UNINITIALIZED)
                    } else {
                        let actual_sys = current_wall_time_millis();
                        let actual_rt = native_system_clock_client::elapsed_realtime();
                        let expected_sys = actual_rt.wrapping_sub(rt_snapshot).wrapping_add(boot_snapshot);
                        (actual_sys, actual_rt, actual_sys.wrapping_sub(expected_sys))
                    }
                };
                let start_time = prefs.get_long(KEY_START_TIME, SNAPSHOT_UNINITIALIZED)?;
                if start_time == SNAPSHOT_UNINITIALIZED {
                    log_receiver_error(
                        LOG_TAG,
                        "PREF_KEY_START_TIME_OF_UNUSED_APP_TRACKING is not initialized",
                    );
                    return Ok(());
                }
                let adjusted = start_time.wrapping_add(diff_sys);
                prefs
                    .edit()?
                    .put_long(KEY_START_TIME, adjusted)?
                    .put_long(KEY_BOOT_TIME_SNAPSHOT, actual_sys)?
                    .put_long(KEY_ELAPSED_REALTIME_SNAPSHOT, actual_rt)?
                    .apply()?;
                Ok(())
            }
            Some(
                "android.intent.action.BOOT_COMPLETED"
                | "com.android.permissioncontroller.action.SET_UP_HIBERNATION",
            ) => Err(application_callback_diagnostic(
                "HibernationBroadcastReceiver JobScheduler setup is not ported".into(),
            )),
            _ => Ok(()),
        }
    })
}

// API: M:android.content.BroadcastReceiver#onReceive(android.content.Context,android.content.Intent)
unsafe extern "C" fn storage_time_change_receiver_on_receive(
    _instance: *mut c_void,
    request: *const FfiLifecycleRequestV2,
    response: *mut FfiLifecycleResponseV2,
    status: *mut i32,
) -> *mut c_void {
    const LOG_TAG: &str = "PermissionStorageTimeChangeReceiver";
    const KEY_SYSTEM_TIME_SNAPSHOT: &str = "system_time_snapshot";
    const KEY_ELAPSED_REALTIME_SNAPSHOT: &str = "elapsed_realtime_snapshot";
    const SNAPSHOT_UNINITIALIZED: i64 = -1;
    const TIME_CHANGE_THRESHOLD_MILLIS: i64 = 60 * 1000;

    dispatch_receiver_callback(request, response, status, |req, action| {
        match action {
            Some("android.intent.action.BOOT_COMPLETED") => {
                let prefs = receiver_default_shared_preferences(req)?;
                prefs
                    .edit()?
                    .put_long(KEY_SYSTEM_TIME_SNAPSHOT, current_wall_time_millis())?
                    .put_long(
                        KEY_ELAPSED_REALTIME_SNAPSHOT,
                        native_system_clock_client::elapsed_realtime(),
                    )?
                    .apply()?;
                Ok(())
            }
            Some("android.intent.action.TIME_SET") => {
                let prefs = receiver_default_shared_preferences(req)?;
                let sys_snapshot =
                    prefs.get_long(KEY_SYSTEM_TIME_SNAPSHOT, SNAPSHOT_UNINITIALIZED)?;
                let rt_snapshot =
                    prefs.get_long(KEY_ELAPSED_REALTIME_SNAPSHOT, SNAPSHOT_UNINITIALIZED)?;
                if rt_snapshot == SNAPSHOT_UNINITIALIZED || sys_snapshot == SNAPSHOT_UNINITIALIZED {
                    log_receiver_error(LOG_TAG, "Snapshots not initialized");
                    return Ok(());
                }
                let actual_sys = current_wall_time_millis();
                let actual_rt = native_system_clock_client::elapsed_realtime();
                let expected_sys = actual_rt.wrapping_sub(rt_snapshot).wrapping_add(sys_snapshot);
                let diff_sys = actual_sys.wrapping_sub(expected_sys);
                if diff_sys.abs() > TIME_CHANGE_THRESHOLD_MILLIS {
                    // PermissionEventStorageImpls SQLite tables are not yet ported; keep
                    // snapshot persistence consistent when wall-clock jumps > 60s.
                    prefs
                        .edit()?
                        .put_long(KEY_SYSTEM_TIME_SNAPSHOT, actual_sys)?
                        .put_long(KEY_ELAPSED_REALTIME_SNAPSHOT, actual_rt)?
                        .apply()?;
                }
                Ok(())
            }
            other => {
                log_receiver_error(LOG_TAG, &format!("Unexpected action {other:?}"));
                Ok(())
            }
        }
    })
}

unsafe fn instantiate_receiver_impl(
    image_context: *mut c_void,
    request: *const FfiFactoryRequestV2,
    out_component: *mut FfiComponentV2,
) -> i32 {
    let context = match image_context_from_raw(image_context) {
        Ok(context) => context,
        Err(_) => return IMAGE_INVALID_ARGUMENT,
    };
    let request = match factory_request(request) {
        Ok(request) => request,
        Err(_) => return IMAGE_INVALID_ARGUMENT,
    };
    if !request.host_context.is_null() || request.host_dispatch.is_some() {
        return IMAGE_INVALID_ARGUMENT;
    }
    let class_name = match utf8_view(request.class_name) {
        Ok(class_name) if !class_name.is_empty() => class_name,
        _ => return IMAGE_INVALID_ARGUMENT,
    };
    let payload = match factory_payload(request) {
        Ok(payload) => payload,
        Err(_) => return IMAGE_INVALID_ARGUMENT,
    };
    let facts = match decode_receiver_facts(payload) {
        Ok(facts)
            if facts.class_name == class_name && validate_common_receiver_facts(&facts).is_ok() =>
        {
            facts
        }
        _ => return IMAGE_INVALID_ARGUMENT,
    };
    let application = match context.application() {
        Ok(application) => application,
        Err(_) => return IMAGE_CONSTRUCTION_FAILED,
    };
    let app = match application.created_facts() {
        Ok(app) => app,
        Err(_) => return IMAGE_CONSTRUCTION_FAILED,
    };
    if validate_manifest_receiver_facts(&facts, &app).is_err() {
        return IMAGE_INVALID_ARGUMENT;
    }
    match class_name {
        HIBERNATION_BROADCAST_RECEIVER_CLASS => {
            write_stateless_receiver(out_component, ptr::addr_of!(HIBERNATION_RECEIVER_OPERATIONS));
            IMAGE_OK
        }
        PERMISSION_STORAGE_TIME_CHANGE_RECEIVER_CLASS => {
            write_stateless_receiver(
                out_component,
                ptr::addr_of!(STORAGE_TIME_CHANGE_RECEIVER_OPERATIONS),
            );
            IMAGE_OK
        }
        _ if manifest_receiver_requires_external_domain(class_name) => {
            // Existing receiver owners need D02/D03 payload schema, D04 UI, D05 storage, or D06
            // job/notification/time behavior.  A construction failure is the only truthful result.
            IMAGE_CONSTRUCTION_FAILED
        }
        _ => IMAGE_COMPONENT_NOT_FOUND,
    }
}

// API: M:android.app.AppComponentFactory#instantiateProvider(ClassLoader,String)
#[no_mangle]
unsafe extern "C" fn native_permission_controller_instantiate_provider_v2(
    request: *const native_content_provider_image_abi::FactoryRequest,
    out_component: *mut FfiComponentV2,
) -> i32 {
    let image_context = ptr::addr_of!(PERMISSION_CONTROLLER_IMAGE_CONTEXT).cast_mut().cast();
    if !initialize_component(out_component) {
        return IMAGE_INVALID_ARGUMENT;
    }
    let request = match provider_request(request) {
        Ok(request) => request,
        Err(_) => return IMAGE_INVALID_ARGUMENT,
    };
    *request.original_failure = ptr::null_mut();
    let result = catch_unwind(AssertUnwindSafe(|| -> Result<i32, CallbackFailure> {
        let context = image_context_from_raw(image_context)
            .map_err(service_callback_diagnostic)?;
        if request.split_name.len != 0 { return Ok(IMAGE_INVALID_ARGUMENT); }
        match native_content_provider_image_abi::string(request.class_name) {
            Ok(class_name) if manifest_provider_requires_d05(&class_name)
                || matches!(class_name.as_str(), "androidx.startup.InitializationProvider"
                    | "com.android.car.ui.core.CarUiInstaller"
                    | "com.android.car.ui.core.SearchResultsProvider") => {
                let application = context.application().map_err(service_callback_diagnostic)?;
                search_indexables_provider::instantiate(&class_name, application, out_component)
            },
            Ok(_) => Ok(IMAGE_COMPONENT_NOT_FOUND),
            Err(_) => Ok(IMAGE_INVALID_ARGUMENT),
        }
    }));
    match result {
        Ok(Ok(status)) => status,
        Ok(Err(original)) => {
            *request.original_failure = original.into_owned_handle();
            IMAGE_CONSTRUCTION_FAILED
        },
        Err(_) => {
            *request.original_failure = service_callback_diagnostic(
                "PermissionController Provider constructor panicked".to_owned()).into_owned_handle();
            IMAGE_CONSTRUCTION_FAILED
        },
    }
}

#[no_mangle]
unsafe extern "C" fn native_permission_controller_instantiate_backup_agent_v1(
    request: *const FfiBackupAgentRequestV1,
    out_component: *mut FfiComponentV2,
) -> i32 {
    let image_context = ptr::addr_of!(PERMISSION_CONTROLLER_IMAGE_CONTEXT).cast_mut().cast();
    if !initialize_component(out_component) {
        return IMAGE_INVALID_ARGUMENT;
    }
    catch_unwind(AssertUnwindSafe(|| {
        if image_context_from_raw(image_context).is_err() || backup_agent_request(request).is_err()
        {
            IMAGE_INVALID_ARGUMENT
        } else {
            // Manifest has allowBackup=false and no backup agent; never fabricate one.
            IMAGE_COMPONENT_NOT_FOUND
        }
    }))
    .unwrap_or(IMAGE_CONSTRUCTION_FAILED)
}

#[no_mangle]
unsafe extern "C" fn native_permission_controller_destroy_application_v2(instance: *mut c_void) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if instance.is_null() {
            return;
        }
        let boxed = Box::from_raw(instance as *mut Arc<PermissionControllerImageApplication>);
        PERMISSION_CONTROLLER_IMAGE_CONTEXT.clear(&boxed);
        drop(boxed);
    }));
}

#[no_mangle]
unsafe extern "C" fn native_permission_controller_destroy_service_v2(instance: *mut c_void) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if !instance.is_null() {
            drop(Box::from_raw(
                instance as *mut PermissionControllerImageService,
            ));
        }
    }));
}

#[no_mangle]
unsafe extern "C" fn native_permission_controller_application_dispatch_v2(
    instance: *mut c_void,
    request: *const FfiLifecycleRequestV2,
    response: *mut FfiLifecycleResponseV2,
    status: *mut i32,
) -> *mut c_void {
    let boundary = |detail: String| application_callback_diagnostic(detail).into_owned_handle();
    let Some(status) = status.as_mut() else { return boundary("null Application status output".into()); };
    *status = LIFECYCLE_ERROR;
    let response = match initialize_lifecycle_response(response) {
        Ok(response) => response, Err(error) => return boundary(error),
    };
    let result = catch_unwind(AssertUnwindSafe(|| {
        let request = lifecycle_request(request).map_err(application_callback_diagnostic)?;
        let application = application_instance(instance).map_err(application_callback_diagnostic)?;
        if !request.host_context.is_null() || request.host_dispatch.is_some() {
            return Err(application_callback_diagnostic(
                "Application lifecycle received a host capability".to_owned(),
            ));
        }
        match request.operation {
            APPLICATION_ON_CREATE => {
                require_empty_payload(request).map_err(application_callback_diagnostic)?;
                application.on_create()
            }
            APPLICATION_ON_TERMINATE => {
                require_empty_payload(request).map_err(application_callback_diagnostic)?;
                application.on_terminate()
            }
            APPLICATION_ON_LOW_MEMORY => {
                require_empty_payload(request).map_err(application_callback_diagnostic)?;
                application.on_low_memory()
            }
            APPLICATION_ON_TRIM_MEMORY => {
                let payload = lifecycle_payload(request).map_err(application_callback_diagnostic)?;
                application.on_trim_memory(decode_one_i32(payload).map_err(application_callback_diagnostic)?)
            }
            _ => Err(application_callback_diagnostic(
                "unknown PermissionController Application lifecycle operation".to_owned(),
            )),
        }
        .and_then(|()| ensure_empty_response(response).map_err(application_callback_diagnostic))
    }));
    match result {
        Ok(Ok(())) => { *status = LIFECYCLE_OK; ptr::null_mut() },
        Ok(Err(original)) => original.into_owned_handle(),
        Err(_) => boundary("PermissionController Application callback panicked".into()),
    }
}

#[no_mangle]
unsafe extern "C" fn native_permission_controller_service_dispatch_v2(
    instance: *mut c_void,
    request: *const FfiLifecycleRequestV2,
    response: *mut FfiLifecycleResponseV2,
) -> i32 {
    dispatch_lifecycle(request, response, |request, response| {
        let service = service_instance(instance)?;
        if request.host_context.is_null() || request.host_dispatch.is_none() {
            return Err(PermissionControllerComponentDispatchError::Internal(
                "Service lifecycle lost its ActivityThread host capability".to_owned(),
            ));
        }
        match request.operation {
            SERVICE_ON_CREATE =>
                Err("Service.onCreate requires the image's existing typed V3 dispatcher".to_owned()),
            SERVICE_ON_START_COMMAND => {
                let args = decode_service_args(lifecycle_payload(request)?)?;
                write_i32_response(response, service.service.on_start_command(&args)?)
            }
            SERVICE_ON_TASK_REMOVED => {
                let args = decode_service_args(lifecycle_payload(request)?)?;
                service.service.on_task_removed(&args)?;
                ensure_empty_response(response)
            }
            SERVICE_ON_BIND | SERVICE_ON_REBIND | SERVICE_ON_UNBIND | SERVICE_ON_DESTROY =>
                Err("Service binding callbacks require the image's existing typed V3 dispatcher".to_owned()),
            SERVICE_ON_TIMEOUT => {
                service
                    .service
                    .on_timeout(decode_one_i32(lifecycle_payload(request)?)?)?;
                ensure_empty_response(response)
            }
            SERVICE_ON_LOW_MEMORY => {
                require_empty_payload(request)?;
                service.service.on_low_memory()?;
                ensure_empty_response(response)
            }
            SERVICE_ON_TRIM_MEMORY =>
                Err("Service trim requires the image's existing typed V3 dispatcher".to_owned()),
            _ => Err("unknown PermissionController Service lifecycle operation".to_owned()),
        }
        .map_err(Into::into)
    })
}

struct PermissionControllerImageApplication {
    base: native_application_client::Application,
    startup_class_fields: native_androidx_startup_runtime::ClassFields,
    process_class_fields: native_androidx_lifecycle_process::ClassFields,
    dependencies: NativePermissionControllerImageDependencies,
    state: Arc<Mutex<ApplicationState>>,
}

#[derive(Default)]
struct ApplicationState {
    bound: Option<PermissionControllerApplicationFacts>,
    creating: bool,
    created: bool,
    terminated: bool,
    roles: Option<Arc<RoleDefinitions>>,
    active_services: BTreeSet<ServiceKind>,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum ServiceKind {
    PermissionController,
    RoleController,
}

impl ServiceKind {
    fn for_class(class_name: &str) -> Option<Self> {
        match class_name {
            PERMISSION_CONTROLLER_SERVICE_CLASS => Some(Self::PermissionController),
            ROLE_CONTROLLER_SERVICE_CLASS => Some(Self::RoleController),
            _ => None,
        }
    }

    fn class_name(self) -> &'static str {
        match self {
            Self::PermissionController => PERMISSION_CONTROLLER_SERVICE_CLASS,
            Self::RoleController => ROLE_CONTROLLER_SERVICE_CLASS,
        }
    }
}

impl PermissionControllerImageApplication {
    fn new(
        dependencies: NativePermissionControllerImageDependencies,
        facts: PermissionControllerApplicationFacts,
    ) -> Self {
        Self {
            base: native_application_client::Application::new(),
            startup_class_fields: native_androidx_startup_runtime::ClassFields::new(),
            process_class_fields: native_androidx_lifecycle_process::ClassFields::new(),
            dependencies,
            state: Arc::new(Mutex::new(ApplicationState {
                bound: Some(facts),
                ..ApplicationState::default()
            })),
        }
    }

    fn created_facts(&self) -> Result<PermissionControllerApplicationFacts, String> {
        let state = lock_unpoisoned(&self.state);
        if state.terminated {
            return Err("PermissionController Application has terminated".to_owned());
        }
        if !state.created {
            return Err(
                "PermissionController component requested before Application.onCreate".to_owned(),
            );
        }
        state
            .bound
            .clone()
            .ok_or_else(|| "PermissionController Application lacks bind facts".to_owned())
    }

    fn on_create(&self) -> Result<(), CallbackFailure> {
        let facts = {
            let mut state = lock_unpoisoned(&self.state);
            if state.terminated || state.creating || state.created {
                return Err(application_callback_diagnostic(
                    "invalid PermissionController Application onCreate transition".to_owned(),
                ));
            }
            let facts = state
                .bound
                .clone()
                .ok_or_else(|| application_callback_diagnostic(
                    "PermissionController Application lacks bind facts".to_owned()))?;
            // ActivityThread treats an escaping Application.onCreate failure as terminal. Reserve
            // this transition before invoking owner callbacks so it can never be replayed after a
            // partially completed API-34 sequence.
            state.creating = true;
            facts
        };
        self.base.on_create();
        native_package_item_info_client::force_safe_labels();
        let roles = parse_application_role_definitions(&self.base)?;
        let mut has_visible_special_app_access = false;
        for role in roles.roles() {
            if !role.is_available(34, true, |_| application_role_behavior_available(
                &self.base, role, facts.user_id))?
                || !application_role_visibility(&self.base, role)? {
                continue;
            }
            if !role.exclusive {
                has_visible_special_app_access = true;
                break;
            }
        }
        self.base.set_component_enabled_setting(&facts.package_name,
            "com.android.permissioncontroller.role.ui.SpecialAppAccessListActivity",
            if has_visible_special_app_access { 0 } else { 2 }, 1)?;
        let accessibility = self.base.accessibility_manager()?
            .ok_or_else(|| native_throwable_sdk::null_pointer_message(Some(
                &"Could not resolve AccessibilityManager".encode_utf16().collect::<Vec<_>>())))?;
        let context = self.base.clone();
        let listener_facts = facts.clone();
        // LoadedApk publishes this actual Application into mAllApplications before onCreate.
        // That Framework root retains the PC image, callback/destructor and error payload code.
        let listener = unsafe {
            native_accessibility_manager_client::ServicesListener::for_published_application(move || {
                permission_controller_accessibility_event(&context, &listener_facts)
            })
        };
        accessibility.add_services_state_listener(&listener);
        // Utils.isHealthPermissionUiEnabled: API34, clear identity only around DeviceConfig.
        // Restore the caller before HealthConnectManager's actual Application Context queries.
        let health_enabled = {
            let _identity = native_binder_process::BinderCallingIdentity::clear();
            native_device_config_read::ApplicationDeviceConfig::new(
                self.base.clone(), facts.user_id as i32)
                .get_boolean("privacy", "health_permission_ui_enabled", true)
                .map_err(|error| error.into_callback_failure())?
        };
        if health_enabled {
            let permissions = self.base.health_permissions()?;
            native_permission_controller_one_time::permission_mapping::PermissionMapping::process_shared()
                .add_health_permissions(&permissions);
        }
        let mut state = lock_unpoisoned(&self.state);
        state.roles = Some(roles);
        state.created = true;
        state.creating = false;
        Ok(())
    }

    fn created_roles(&self) -> Result<Arc<RoleDefinitions>, String> {
        let state = lock_unpoisoned(&self.state);
        if state.terminated || !state.created {
            return Err(
                "PermissionController roles requested before Application.onCreate".to_owned(),
            );
        }
        state
            .roles
            .clone()
            .ok_or_else(|| "PermissionController Application lacks initialized roles".to_owned())
    }

    fn on_terminate(&self) -> Result<(), CallbackFailure> {
        self.created_facts().map_err(application_callback_diagnostic)?;
        // PermissionControllerApplication has no override; invoke the shared Framework base.
        self.base.on_terminate();
        lock_unpoisoned(&self.state).terminated = true;
        Ok(())
    }

    fn on_low_memory(&self) -> Result<(), CallbackFailure> {
        self.base.on_low_memory()
    }

    fn on_trim_memory(&self, level: i32) -> Result<(), CallbackFailure> {
        self.base.on_trim_memory(level)
    }

    fn instantiate_service(&self, facts: &ServiceFacts,
        base_context: native_permission_controller_one_time::binder_clients::PermissionControllerBaseContext,
    ) -> Result<Box<dyn ServiceLifecycle<ServiceIntentDelivery>>, String> {
        let app = self.created_facts()?;
        if facts.component_package != PERMISSION_CONTROLLER_PACKAGE
            || facts.package_name != PERMISSION_CONTROLLER_PACKAGE
            || facts.defining_uid != app.uid
            || facts.process_name != PERMISSION_CONTROLLER_PROCESS
            || facts.target_sdk_version != app.target_sdk_version
            || facts.persistent
        {
            return Err("Package returned invalid PermissionController Service facts".to_owned());
        }
        let kind = ServiceKind::for_class(&facts.class_name).ok_or_else(|| {
            format!(
                "PermissionController manifest Service {} belongs to another Native domain",
                facts.class_name
            )
        })?;
        if !facts.exported || facts.permission.is_some() {
            return Err(format!(
                "Package returned invalid manifest access facts for {}",
                facts.class_name
            ));
        }
        let lease = {
            let mut state = lock_unpoisoned(&self.state);
            if !state.active_services.insert(kind) {
                return Err(format!(
                    "PermissionController Service {} was instantiated more than once",
                    kind.class_name()
                ));
            }
            ServiceLease {
                kind,
                state: Arc::downgrade(&self.state),
            }
        };
        match kind {
            ServiceKind::PermissionController => self.one_time_service(app, lease, base_context),
            ServiceKind::RoleController => self.role_service(app, lease),
        }
    }

    fn one_time_service(
        &self,
        app: PermissionControllerApplicationFacts,
        lease: ServiceLease,
        base_context: native_permission_controller_one_time::binder_clients::PermissionControllerBaseContext,
    ) -> Result<Box<dyn ServiceLifecycle<ServiceIntentDelivery>>, String> {
        // PermissionControllerLifecycleService's field constructor precedes the subclass's
        // request policies; the same dispatcher is retained for this actual Service instance.
        let lifecycle = service_lifecycle::ServiceLifecycleDispatcher::new()?;
        let graph = &self.dependencies.owner_graph;
        let main_handler = Looper::main_handler()
            .ok_or_else(|| "PermissionControllerService requires the main Looper".to_owned())?;
        let permission_policy: Arc<dyn PermissionControllerPolicyAuthority> =
            Arc::new(NativePermissionControllerAppPolicy::new(
                app.user_id,
                graph.package_service.clone(),
                graph.permission_service.clone(),
                graph.permission_manager.clone(),
                &main_handler,
                native_permission_controller_one_time::permission_mapping::PermissionMapping::process_shared(),
            ));
        let runtime_permission_backup = compose_runtime_permission_backup_authority(graph, &app, Arc::clone(&base_context))?;
        let service = NativeOneTimePermissionControllerService::new(
            Arc::new(PermissionControllerOneTimeTimeout {
                graph: Arc::clone(graph),
                user_id: app.user_id,
                application: self.base.clone(),
                base_context,
            }),
            graph.activity_manager.clone(),
            runtime_permission_backup,
            permission_policy,
        );
        Ok(Box::new(OneTimePermissionControllerComponent {
            service: Some(service),
            lifecycle,
            created: false,
            destroyed: false,
            _lease: lease,
        }))
    }

    fn role_service(
        &self,
        app: PermissionControllerApplicationFacts,
        lease: ServiceLease,
    ) -> Result<Box<dyn ServiceLifecycle<ServiceIntentDelivery>>, String> {
        let roles = self.created_roles()?;
        let graph = &self.dependencies.owner_graph;
        let packages = Arc::new(NativeRolePackageClient::new(
            graph.package_service.clone(),
        ));
        let permissions = Arc::new(NativeRolePermissionClient::new(
            graph.permission_service.clone(),
        ));
        let app_ops = Arc::new(NativeRoleAppOpsClient::new(
            graph.app_ops_service.clone(),
        ));
        let privileges = Arc::new(RolePrivilegeExecutor::new(packages.clone(), permissions, app_ops));
        let role_manager = Arc::new(NativeRoleManagerOwnerClient::new(
            graph.role_service.clone(),
            app.user_id,
        )?);
        let role_policy: Arc<dyn RolePolicyEnvironment> = Arc::new(role_policy::RolePolicy::new(
            self.base.clone(), Arc::clone(&privileges), packages, role_manager.clone(),
        ));
        let application = self.base.clone();
        let availability_application = self.base.clone();
        let defaults_application = self.base.clone();
        let defaults_policy = Arc::clone(&role_policy);
        let user_id = app.user_id;
        let authority: Arc<dyn RoleControllerOperations> = Arc::new(RoleControllerAuthority::new(
            app.user_id,
            roles,
            role_manager,
            privileges,
            role_policy,
            RoleContextQueries {
            visibility: Arc::new(move |role| application_role_visibility(&application, role)
                .map_err(|failure| failure.to_string())),
            availability: Arc::new(move |role| application_role_behavior_available(
                &availability_application, role, user_id).map_err(|failure| failure.to_string())),
            default_holders: Arc::new(move |role| match application_role_default_holders(&defaults_application, role)
                .map_err(|failure| failure.to_string())? {
                Some(holders) => Ok(holders),
                None if role.behavior == Some(native_role_controller_model::RoleBehavior::DocumentManager) =>
                    defaults_policy.default_holders(role, user_id),
                None => Ok(Vec::new()), // All other API-34 behaviors inherit the empty default.
            }),
            },
        ));
        let permission_checker = Arc::new(NativeManageRoleHoldersPermissionChecker::new(
            graph.activity_manager.clone(),
        ));
        Ok(Box::new(RoleControllerComponent {
            authority: Some(authority),
            permission_checker,
            runtime: None,
            destroyed: false,
            _lease: lease,
        }))
    }
}

struct ServiceLease {
    kind: ServiceKind,
    state: Weak<Mutex<ApplicationState>>,
}

impl Drop for ServiceLease {
    fn drop(&mut self) {
        if let Some(state) = self.state.upgrade() {
            lock_unpoisoned(&state).active_services.remove(&self.kind);
        }
    }
}

struct OneTimePermissionControllerComponent {
    service: Option<NativeOneTimePermissionControllerService>,
    lifecycle: service_lifecycle::ServiceLifecycleDispatcher,
    created: bool,
    destroyed: bool,
    _lease: ServiceLease,
}

impl ServiceLifecycle<ServiceIntentDelivery> for OneTimePermissionControllerComponent {
    fn constructor_class_identity(&self) -> native_service_context_client::ServiceClassIdentity {
        native_service_context_client::ServiceClassIdentity {
            name: PERMISSION_CONTROLLER_SERVICE_CLASS.encode_utf16().collect(),
            simple_name: "PermissionControllerServiceImpl".encode_utf16().collect(),
        }
    }
    fn identity_hash_code(&self) -> i32 { self as *const Self as usize as u32 as i32 }
    fn object_to_string_utf16(&self) -> Result<Vec<u16>, CallbackFailure> {
        Ok(format!("{}@{:x}", PERMISSION_CONTROLLER_SERVICE_CLASS,
            self.identity_hash_code() as u32).encode_utf16().collect())
    }
    fn on_create(&mut self) -> Result<(), String> {
        self.on_create_typed().map_err(|failure| failure.to_string())
    }

    fn on_create_typed(&mut self) -> Result<(), CallbackFailure> {
        if self.created || self.destroyed {
            return Err(service_callback_diagnostic(
                "invalid PermissionControllerService onCreate transition".to_owned()));
        }
        self.lifecycle.create()?;
        self.created = true;
        Ok(())
    }

    fn on_start_command(&mut self, _args: &ServiceStartArgs) -> Result<i32, String> {
        self.require_live("onStartCommand")?;
        // Service.onStartCommand dispatches the overridden onStart before selecting its result.
        self.lifecycle.start().map_err(|error| error.to_string())?;
        Ok(START_STICKY)
    }

    fn on_task_removed(&mut self, _args: &ServiceStartArgs) -> Result<(), String> {
        self.require_live("onTaskRemoved")
    }

    fn on_bind(&mut self, _intent: &ServiceIntentDelivery) -> Result<Option<SpIBinder>, CallbackFailure> {
        self.require_live("onBind").map_err(service_callback_diagnostic)?;
        // PermissionControllerService.onBind returns a NEW Stub, not a cached Binder.
        // Its enclosing Service/timeout policy and executor remain the same allocation.
        Ok(Some(
            self.service
                .as_ref()
                .ok_or_else(|| service_callback_diagnostic("PermissionController Service was released".to_owned()))?
                .clone()
                .into_binder()
                .as_binder(),
        ))
    }

    fn on_rebind(&mut self, _intent: &ServiceIntentDelivery) -> Result<(), CallbackFailure> {
        self.require_live("onRebind").map_err(service_callback_diagnostic)?;
        self.lifecycle.rebind()
    }

    fn on_unbind(&mut self, _intent: &ServiceIntentDelivery) -> Result<bool, CallbackFailure> {
        self.require_live("onUnbind").map_err(service_callback_diagnostic)?;
        // The current ServiceModel has no admitted observer-producing requests. Its initially
        // empty removeObservers loop has no effects; future LiveData consumers must pair it.
        self.lifecycle.unbind()?;
        Ok(true)
    }

    fn on_destroy(&mut self) -> Result<(), CallbackFailure> {
        self.require_live("onDestroy").map_err(service_callback_diagnostic)?;
        self.lifecycle.destroy()?;
        self.destroyed = true;
        self.service = None;
        Ok(())
    }
}

impl OneTimePermissionControllerComponent {
    fn require_live(&self, callback: &str) -> Result<(), String> {
        if self.created && !self.destroyed {
            Ok(())
        } else {
            Err(format!(
                "PermissionControllerService received {callback} outside its live lifecycle"
            ))
        }
    }
}

struct RoleControllerComponent {
    authority: Option<Arc<dyn RoleControllerOperations>>,
    permission_checker: Arc<NativeManageRoleHoldersPermissionChecker>,
    runtime: Option<RoleControllerServiceRuntime>,
    destroyed: bool,
    _lease: ServiceLease,
}

impl ServiceLifecycle<ServiceIntentDelivery> for RoleControllerComponent {
    fn constructor_class_identity(&self) -> native_service_context_client::ServiceClassIdentity {
        native_service_context_client::ServiceClassIdentity {
            name: ROLE_CONTROLLER_SERVICE_CLASS.encode_utf16().collect(),
            simple_name: "RoleControllerServiceImpl".encode_utf16().collect(),
        }
    }
    fn identity_hash_code(&self) -> i32 { self as *const Self as usize as u32 as i32 }
    fn object_to_string_utf16(&self) -> Result<Vec<u16>, CallbackFailure> {
        Ok(format!("{}@{:x}", ROLE_CONTROLLER_SERVICE_CLASS,
            self.identity_hash_code() as u32).encode_utf16().collect())
    }
    fn on_create(&mut self) -> Result<(), String> {
        self.on_create_typed().map_err(|error| error.to_string())
    }

    fn on_create_typed(&mut self) -> Result<(), CallbackFailure> {
        if self.runtime.is_some() || self.destroyed {
            return Err(service_callback_diagnostic("invalid RoleControllerService onCreate transition".into()));
        }
        let authority = self
            .authority
            .take()
            .ok_or_else(|| service_callback_diagnostic("RoleController authority was already consumed".into()))?;
        self.runtime = Some(RoleControllerServiceRuntime::new(authority, self.permission_checker.clone()));
        self.runtime.as_mut().expect("assigned RoleController Service fields")
            .on_create().map_err(native_handler_runtime::callback_failure_from_io)
    }

    fn on_start_command(&mut self, _args: &ServiceStartArgs) -> Result<i32, String> {
        self.require_live("onStartCommand")?;
        Ok(START_STICKY)
    }

    fn on_task_removed(&mut self, _args: &ServiceStartArgs) -> Result<(), String> {
        self.require_live("onTaskRemoved")
    }

    fn on_bind(&mut self, _intent: &ServiceIntentDelivery) -> Result<Option<SpIBinder>, CallbackFailure> {
        self.require_live("onBind").map_err(service_callback_diagnostic)?;
        // RoleControllerService.onBind also creates a fresh Stub for each actual call.
        // Every Stub retains the same service authority and the one original worker Handler.
        let service = self.runtime.as_ref()
            .ok_or_else(|| service_callback_diagnostic("RoleController runtime is unavailable".to_owned()))?.service();
        Ok(Some(NativeRoleControllerService::new(service).into_binder().as_binder()))
    }

    fn on_rebind(&mut self, _intent: &ServiceIntentDelivery) -> Result<(), CallbackFailure> {
        self.require_live("onRebind").map_err(service_callback_diagnostic)
    }

    fn on_unbind(&mut self, _intent: &ServiceIntentDelivery) -> Result<bool, CallbackFailure> {
        self.require_live("onUnbind").map_err(service_callback_diagnostic)?;
        Ok(false)
    }

    fn on_destroy(&mut self) -> Result<(), CallbackFailure> {
        self.require_live("onDestroy").map_err(service_callback_diagnostic)?;
        self.destroyed = true;
        self.runtime
            .take()
            .ok_or_else(|| service_callback_diagnostic("RoleController runtime is unavailable".to_owned()))?
            .destroy()
            .map_err(CallbackFailure::new)
    }
}

impl RoleControllerComponent {
    fn require_live(&self, callback: &str) -> Result<(), String> {
        if self.runtime.as_ref().map_or(false, RoleControllerServiceRuntime::is_created) && !self.destroyed {
            Ok(())
        } else {
            Err(format!(
                "RoleControllerService received {callback} outside its live lifecycle"
            ))
        }
    }
}

struct PermissionControllerImageService {
    service: Box<dyn ServiceLifecycle<ServiceIntentDelivery>>,
    // The same attached Context field retained by this Service's request delegates. Reading
    // it releases the field lock before any Context/manager call; it is not a second cache.
    base_context: native_permission_controller_one_time::binder_clients::PermissionControllerBaseContext,
}

unsafe fn service_base_context(request: &FfiLifecycleRequestV2)
    -> Result<native_service_context_client::ServiceContext, String> {
    use native_service_context_client::{BaseContextRequest, ServiceContext, SERVICE_HOST_BASE_CONTEXT};
    unsafe extern "C" fn receive(output: *mut c_void, base: *const ServiceContext) {
        *output.cast::<Option<Option<ServiceContext>>>() = Some(base.as_ref().cloned());
    }
    let mut base: Option<Option<ServiceContext>> = None;
    let query = BaseContextRequest { output: (&mut base as *mut Option<Option<ServiceContext>>).cast(),
        receive: Some(receive) };
    let call = FfiLifecycleRequestV2 {
        struct_size: size_of::<FfiLifecycleRequestV2>() as u32,
        operation: SERVICE_HOST_BASE_CONTEXT,
        payload: (&query as *const BaseContextRequest).cast(),
        payload_size: size_of::<BaseContextRequest>() as u64,
        host_context: ptr::null(), host_dispatch: None,
        outer_application_reference: ptr::null(), receiver_context: ptr::null(),
        source_binding: ptr::null(),
    };
    // ActivityThread's shared lifecycle host validates both response buffers before dispatch,
    // even for this pointer-only Context handoff. Keep non-null capacity exactly as the other
    // Service host operations do; the operation itself must return no wire payload.
    let mut payload = [0u8; 1];
    let mut error = [0u8; 256];
    let mut reply = FfiLifecycleResponseV2 {
        struct_size: size_of::<FfiLifecycleResponseV2>() as u32, reserved: 0,
        payload: payload.as_mut_ptr(), payload_capacity: payload.len() as u64, payload_size: 0,
        error_buffer: error.as_mut_ptr(), error_capacity: error.len() as u32, error_size: 0,
        binder: ptr::null_mut(),
    };
    let dispatch = request.host_dispatch.ok_or("missing Service host dispatch")?;
    let status = dispatch(request.host_context, &call, &mut reply);
    if status != HOST_DISPATCH_OK || !reply.binder.is_null() || reply.payload_size != 0 {
        release_host_response_binder(&mut reply);
        return Err(format!("Service base Context transfer failed: {status}"));
    }
    base.flatten().ok_or_else(|| "Service base Context absent before onCreate".to_owned())
}

#[derive(Debug)]
struct ServiceFacts {
    component_package: String,
    class_name: String,
    package_name: String,
    defining_uid: u32,
    process_name: String,
    target_sdk_version: i32,
    service_flags: u32,
    foreground_service_type: u32,
    permission: Option<String>,
    exported: bool,
    instant_app: bool,
    persistent: bool,
}

#[derive(Debug)]
struct ReceiverFacts {
    component_package: String,
    class_name: String,
    package_name: String,
    defining_uid: u32,
    process_name: String,
    target_sdk_version: i32,
    permission: Option<String>,
    exported: bool,
    visible_to_instant_app: bool,
    instant_app: bool,
    priority: i32,
    persistent: bool,
}

fn validate_application_facts(facts: &PermissionControllerApplicationFacts) -> Result<(), String> {
    // The merged API-34 manifest gets AndroidX CoreComponentFactory from androidx.core. Its
    // instantiateApplication delegates to AppComponentFactory and only substitutes a non-null
    // CompatWrapped.getWrapper(). PermissionControllerApplication is final, extends Application,
    // and does not implement CompatWrapped, so this exact factory preserves the selected class.
    // Do not silently dispatch an unrelated custom factory to this concrete image.
    if facts.application_class_name != "com.android.permissioncontroller.PermissionControllerApplication"
        || facts.app_component_factory.as_deref().map_or(false, |factory|
            factory != "android.app.AppComponentFactory"
                && factory != "androidx.core.app.CoreComponentFactory") {
        return Err("PermissionController image does not implement the selected Application/factory".to_owned());
    }
    if facts.package_name != PERMISSION_CONTROLLER_PACKAGE
        || facts.process_name != PERMISSION_CONTROLLER_PROCESS
        || facts.target_sdk_version != API_LEVEL
        || !facts.is_system_app
        || facts.uid / PER_USER_RANGE != facts.user_id
        || facts.persistent
        || facts.isolated
        || facts.sdk_sandbox
        || facts.restricted_backup_mode
    {
        return Err("invalid API-34 PermissionController Application identity".to_owned());
    }
    let paths = &facts.data_paths;
    let paths_are_absolute_and_nul_free = [
        paths.data_dir.as_deref(),
        paths.credential_protected_data_dir.as_deref(),
        paths.device_protected_data_dir.as_deref(),
    ]
    .iter()
    .all(|path| path.map_or(false, |path| path.first() == Some(&b'/') && !path.contains(&0)));
    if paths.package_name != facts.package_name
        || paths.uid != facts.uid
        || paths.user_id != facts.user_id
        || paths.package_generation == 0
        || !paths.default_to_device_protected_storage
        || paths.data_dir != paths.device_protected_data_dir
        || !paths_are_absolute_and_nul_free
    {
        return Err("invalid PermissionController ApplicationInfo data paths".to_owned());
    }
    Ok(())
}

fn validate_common_service_facts(facts: &ServiceFacts) -> Result<(), String> {
    // The final merged APK marks PermissionControllerServiceImpl visible to instant apps.
    // PackageManager preserves that manifest declaration in ServiceInfo.flags; the Role
    // service declares no flags. Keep each original component's exact Package projection.
    let expected_service_flags = match ServiceKind::for_class(&facts.class_name) {
        Some(ServiceKind::PermissionController) => 0x0010_0000,
        Some(ServiceKind::RoleController) | None => 0,
    };
    if facts.component_package != PERMISSION_CONTROLLER_PACKAGE
        || facts.package_name != PERMISSION_CONTROLLER_PACKAGE
        || facts.process_name != PERMISSION_CONTROLLER_PROCESS
        || facts.target_sdk_version != API_LEVEL
        || facts.service_flags != expected_service_flags
        || facts.foreground_service_type != 0
        || facts.instant_app
        || facts.persistent
    {
        return Err("invalid PermissionController Service identity".to_owned());
    }
    Ok(())
}

fn validate_common_receiver_facts(facts: &ReceiverFacts) -> Result<(), String> {
    if facts.component_package != PERMISSION_CONTROLLER_PACKAGE
        || facts.package_name != PERMISSION_CONTROLLER_PACKAGE
        || facts.process_name != PERMISSION_CONTROLLER_PROCESS
        || facts.target_sdk_version != API_LEVEL
        || facts.persistent
    {
        return Err("invalid PermissionController BroadcastReceiver identity".to_owned());
    }
    Ok(())
}

fn validate_manifest_receiver_facts(
    facts: &ReceiverFacts,
    app: &PermissionControllerApplicationFacts,
) -> Result<(), String> {
    if facts.defining_uid != app.uid
        || facts.permission.is_some()
        || facts.exported != manifest_receiver_is_exported(&facts.class_name)
        || facts.visible_to_instant_app
        || facts.instant_app
        || facts.priority != 0
    {
        return Err(format!(
            "Package returned invalid manifest access facts for {}",
            facts.class_name
        ));
    }
    Ok(())
}

mod application_resource_ids {
    include!(concat!(env!("OUT_DIR"), "/permission_controller_resource_ids.rs"));
}
mod framework_resource_ids {
    include!(concat!(env!("OUT_DIR"), "/permission_controller_framework_resource_ids.rs"));
}

// Original RoleUiBehaviorUtils and VisibilityMixin. Both Application and RoleController use
// this same PC implementation and the attached Context's real, configuration-aware Resources.
fn application_role_visibility(application: &native_application_client::Application,
    role: &native_role_controller_model::RoleDefinition) -> Result<bool, CallbackFailure> {
    native_permission_controller_role::authority::role_ui_is_visible(role, || {
        use application_resource_ids::*;
        let resources = application.resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let framework_name = match role.ui_behavior_name.as_deref() {
            Some("BrowserRoleUiBehavior") => return resources.boolean(CONFIG_SHOWBROWSERROLE)
                .map_err(|error| error.into_callback_failure()),
            Some("DialerRoleUiBehavior") => return resources.boolean(CONFIG_SHOWDIALERROLE)
                .map_err(|error| error.into_callback_failure()),
            Some("SmsRoleUiBehavior") => return resources.boolean(CONFIG_SHOWSMSROLE)
                .map_err(|error| error.into_callback_failure()),
            Some("AssistantRoleUiBehavior") => "config_showDefaultAssistant",
            Some("HomeRoleUiBehavior") => "config_showDefaultHome",
            Some("EmergencyRoleUiBehavior") => "config_showDefaultEmergency",
            _ => unreachable!("RoleUiBehaviorUtils invokes only selected concrete behaviors"),
        };
        let id = resources.named_identifier(framework_name, "bool", "android")
            .map_err(|error| error.into_callback_failure())?;
        if id == 0 {
            native_log_output::warning(native_log_output::MAIN, "VisibilityMixin",
                &format!("Cannot find resource for visibility: {framework_name}"));
            return Ok(true);
        }
        match resources.boolean(id) {
            Ok(value) => Ok(value),
            Err(cause) if cause.not_found => {
                native_log_output::warning(native_log_output::MAIN, "VisibilityMixin",
                    &format!("Cannot get resource for visibility: {framework_name}\n{}", cause.message));
                Ok(true)
            }
            Err(cause) => Err(cause.into_callback_failure()),
        }
    })
}

// None means no resource was specified; the caller then applies the original behavior default.
fn application_role_default_holders(application: &native_application_client::Application,
    role: &native_role_controller_model::RoleDefinition) -> Result<Option<Vec<String>>, CallbackFailure> {
    let Some(name) = role.default_holders_resource_name.as_deref() else { return Ok(None); };
    let warn = |message: &str| { native_log_output::warning(native_log_output::MAIN, "Role", message); };
    let resources = application.resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let id = resources.named_identifier(name, "string", "android")
        .map_err(|error| error.into_callback_failure())?;
    if id == 0 {
        warn(&format!("Cannot find resource for default holder: {name}"));
        return Ok(Some(Vec::new()));
    }
    let value = match resources.string(id) {
        Ok(value) => value,
        Err(cause) if cause.not_found => {
            warn(&format!("Cannot get resource for default holder: {name}\n{}", cause.message));
            return Ok(Some(Vec::new()));
        }
        Err(cause) => return Err(cause.into_callback_failure()),
    };
    if value.is_empty() { return Ok(Some(Vec::new())); }
    let qualify = || -> Result<Option<String>, CallbackFailure> {
        if let Some((package, certificate)) = value.split_once(':') {
            match application.signing_certificate(package, certificate) {
                Ok(true) => Ok(Some(package.to_owned())),
                Ok(false) => {
                    warn(&format!("Default holder doesn't have required signing certificate: {value}"));
                    Ok(None)
                }
                Err(cause) if cause.invalid_signature => {
                    warn(&format!("Cannot parse signing certificate: {value}\n{}", cause.original));
                    Ok(None)
                }
                Err(cause) => Err(cause.into_callback_failure()),
            }
        } else {
            match application.application_info_system_app(&value)? {
                Some(true) => Ok(Some(value.clone())),
                Some(false) => {
                    warn(&format!("Default holder didn't specify a signing certificate and isn't a system app: {value}"));
                    Ok(None)
                }
                None => { warn(&format!("Cannot get ApplicationInfo for default holder: {value}")); Ok(None) }
            }
        }
    };
    let count = if role.exclusive { 1 } else {
        let trimmed = value.trim_end_matches(';');
        if trimmed.is_empty() { 0 } else { trimmed.split(';').count() }
    };
    let mut holders = Vec::new();
    for _ in 0..count {
        // Pinned Role.java464–465 qualifies the entire original string, not the loop element.
        if let Some(package) = qualify()? { holders.push(package); }
    }
    Ok(Some(holders))
}

// SDK/default dispatch remains in Role. All availability overrides use original Context owners.
fn application_role_behavior_available(application: &native_application_client::Application,
    role: &native_role_controller_model::RoleDefinition, user_id: u32) -> Result<bool, CallbackFailure> {
    use native_role_controller_model::RoleBehavior;
    match role.behavior {
        Some(RoleBehavior::Sms) => {
            if application.process_profile_type()?.as_deref() == Some("android.os.usertype.profile.CLONE") {
                return Ok(false);
            }
            if application.process_profile_type()?.as_deref() == Some("android.os.usertype.profile.MANAGED")
                && application.managed_subscriptions_policy()? != 1 {
                return Ok(false);
            }
            if application.is_restricted_profile(user_id as i32)? { return Ok(false); }
            if !application.telephony_sms_capable()?
                && application_role_default_holders(application, role)?.unwrap_or_default().is_empty() {
                return Ok(false);
            }
            Ok(true)
        }
        Some(RoleBehavior::Dialer) => application.telephony_voice_capable(),
        Some(RoleBehavior::Emergency) => {
            if !application.telephony_emergency_assistance_enabled()? { return Ok(false); }
            application.telephony_voice_capable()
        }
        Some(RoleBehavior::Automotive) => application.has_system_feature(Some("android.hardware.type.automotive"), 0),
        Some(RoleBehavior::SystemWearHealthService) => application.has_system_feature(Some("android.hardware.type.watch"), 0),
        Some(RoleBehavior::Television) => application.has_system_feature(Some("android.software.leanback"), 0),
        Some(RoleBehavior::Notes) => {
            use framework_resource_ids::*;
            let resources = application.resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if !resources.boolean(CONFIG_ENABLEDEFAULTNOTES).map_err(|error| error.into_callback_failure())? {
                return Ok(false);
            }
            if application.process_profile_type()?.as_deref() == Some("android.os.usertype.profile.CLONE") {
                return Ok(false);
            }
            if application.process_profile_type()?.as_deref() == Some("android.os.usertype.profile.MANAGED") {
                return resources.boolean(CONFIG_ENABLEDEFAULTNOTESFORWORKPROFILE)
                    .map_err(|error| error.into_callback_failure());
            }
            Ok(true)
        }
        Some(RoleBehavior::Assistant | RoleBehavior::Home) => {
            // UserUtils.isProfile: managed first, clone only when false, using the same
            // Context UserManager. Each query preserves its original process-user cache.
            if application.process_profile_type()?.as_deref() == Some("android.os.usertype.profile.MANAGED") {
                return Ok(false);
            }
            Ok(application.process_profile_type()?.as_deref() != Some("android.os.usertype.profile.CLONE"))
        }
        _ => Ok(true), // Original RoleBehavior default, normally short-circuited by Role.
    }
}

fn parse_application_role_definitions(
    application: &native_application_client::Application,
) -> Result<Arc<RoleDefinitions>, CallbackFailure> {
    // RoleParserInitializer selects R.xml.roles from this Application's actual Resources.
    // Open failures escape; parser syntax errors use original production diagnostics/empty map.
    let resources = application.resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let parser = resources.xml(application_resource_ids::ROLES)
        .map_err(|error| error.into_callback_failure())?;
    let definitions = RoleDefinitions::parse_resource(parser, false)
        .map_err(|error| match error {
            native_role_controller_model::RoleResourceParseError::Resource(original) =>
                original.into_callback_failure(),
            native_role_controller_model::RoleResourceParseError::Definition(error) =>
                CallbackFailure::new(error),
        })?;
    for message in definitions.diagnostics() {
        native_log_output::error(native_log_output::MAIN, "RoleParser", message);
    }
    Ok(Arc::new(definitions))
}

/// SafetyCenterAccessibilityListener's original Binder-notification callback, dispatched by
/// AccessibilityManager's default HandlerExecutor. DeviceConfig guards run here, not onCreate.
fn permission_controller_accessibility_event(
    context: &native_application_client::Application,
    facts: &PermissionControllerApplicationFacts,
) -> Result<(), native_handler_runtime::CallbackFailure> {
    let config = native_device_config_read::ApplicationDeviceConfig::new(
        context.clone(), facts.user_id as i32);
    let enabled = |name| config.get_boolean("privacy", name, true)
        .map_err(|error| error.into_callback_failure());
    // Unlike Utils.isHealthPermissionUiEnabled, these original helpers do not clear identity.
    if !enabled("sc_accessibility_listener_enabled")? {
        native_log_output::verbose(native_log_output::MAIN, "SafetyCenterAccessibilityListener",
            "accessibility event occurred, listener not enabled.");
        return Ok(());
    }
    if !enabled("sc_accessibility_source_enabled")? {
        native_log_output::verbose(native_log_output::MAIN, "SafetyCenterAccessibilityListener",
            "accessibility event occurred, safety center feature not enabled.");
        return Ok(());
    }
    // This is a real conditional callback dependency, not an Application constructor gate.
    // Keep it incomplete rather than fabricating SafetyCenter state or reporting handled work.
    Err(CallbackFailure::new(AccessibilityCallbackError(
        PermissionControllerComponentDispatchError::Internal(
            "SafetyCenterManager/profile/AccessibilitySourceService callback path is not implemented".to_owned()))))
}

// Preserve the existing structured failure instead of flattening it into a success/log-only
// callback. Complete Thread/RuntimeInit crash delivery remains its original shared-owner work.
#[derive(Debug)]
struct AccessibilityCallbackError(PermissionControllerComponentDispatchError);
impl std::fmt::Display for AccessibilityCallbackError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.0 {
            PermissionControllerComponentDispatchError::Internal(message) => formatter.write_str(message),
            PermissionControllerComponentDispatchError::ExactUncaughtCrash(cause) => write!(formatter, "{cause:?}"),
        }
    }
}
impl std::error::Error for AccessibilityCallbackError {}

fn take_dependencies(
    request: &FfiFactoryRequestV2,
) -> Result<NativePermissionControllerImageDependencies, String> {
    // V2 grants this capability only for this synchronous constructor call.  Consume every
    // frozen operation before considering local owner readiness so ActivityThread can prove that
    // no private Binder remains in its one-shot slots.  Nothing below stores `host_context` or
    // `host_dispatch` after this function returns.
    let graph = PermissionControllerImageOwnerGraph::consume_constructor_capability(request)?;
    Ok(NativePermissionControllerImageDependencies {
        owner_graph: Arc::new(graph),
    })
}

/// Composes PermissionController's own BackupHelper authority from exactly the three private
/// owner Binders and this user-scoped application's verified private files directory.
///
/// The resulting object contains no copied Package, Permission, or AppOps state. Every backup,
/// initial restore, and delayed restore operation performs the required live owner queries. It is
/// not an Application prerequisite. The remaining per-request BackupHelper construction and
/// cross-user Context selection must be paired with the real backup consumer before acceptance;
/// current service-scoped composition alone does not close that path.
fn compose_runtime_permission_backup_authority(
    graph: &PermissionControllerImageOwnerGraph,
    facts: &PermissionControllerApplicationFacts,
    base_context: native_permission_controller_one_time::binder_clients::PermissionControllerBaseContext,
) -> Result<Arc<RuntimePermissionBackupAuthority>, String> {
    // `data_dir` is ActivityThread's selected default Context directory. PermissionController's
    // manifest selects device-protected storage. ApplicationInfo identifies the directory;
    // it does not prove filesystem preparation or user-key state. The original store owns
    // actual I/O and its failures. Keep Android path bytes lossless.
    let application_data_dir = PathBuf::from(OsString::from_vec(facts.data_paths.data_dir.clone()
        .ok_or_else(|| "No data directory found for PermissionController".to_owned())?));
    let staged_store = ApplicationPrivateRuntimePermissionStagedBackupStore::new(
        facts.user_id,
        application_data_dir,
    )
    .map_err(|error| {
        format!(
            "PermissionController image is not ready: invalid runtime-permission staged-file attachment: {error}"
        )
    })?;
    Ok(Arc::new(RuntimePermissionBackupAuthority::new(
        Arc::new(NativeRuntimePermissionBackupPackageClient::new(
            graph.package_service.clone(),
        )),
        Arc::new(NativeRuntimePermissionBackupPermissionClient::new(
            graph.permission_service.clone(),
            graph.app_ops_service.clone(),
            base_context,
        )),
        Arc::new(staged_store),
    )))
}

impl PermissionControllerImageOwnerGraph {
    fn consume_constructor_capability(request: &FfiFactoryRequestV2) -> Result<Self, String> {
        let Some(host_dispatch) = request.host_dispatch else {
            return Err(
                "PermissionController Application requires its verified ActivityThread private-Binder capability"
                    .to_owned(),
            );
        };
        if request.host_context.is_null() {
            return Err(
                "PermissionController Application received a host dispatch without its private-Binder context"
                    .to_owned(),
            );
        }

        let handles = take_private_binder_handles(request.host_context, host_dispatch)?;
        let (
            package_service,
            permission_service,
            permission_manager,
            app_ops_service,
            role_service,
        ) = cast_private_binder_handles(handles)?;

        // ActivityManager is the real, pre-existing public Android authority.  It is not a sixth
        // private carrier field and is never substituted by a local default.
        let activity_manager = binder::get_interface::<dyn IActivityManager>(ACTIVITY_SERVICE_NAME)
            .map_err(|error| {
                format!(
                    "PermissionController image is not ready: public ActivityManager service {ACTIVITY_SERVICE_NAME:?} is unavailable: {error}"
                )
            })?;
        Ok(Self {
            activity_manager,
            package_service,
            permission_service,
            permission_manager,
            app_ops_service,
            role_service,
        })
    }
}

impl OneTimeTimeoutLocalOwners {
    fn try_create() -> Result<Self, PermissionControllerHostAttachmentError> {
        // Real one-time policy is still missing. Do not replace it with an empty Location
        // policy or no-op stats. DeviceConfig now has a live Utils reader. This is reached
        // only by an authorized timeout request, never by Application or Service construction.
        Err(PermissionControllerHostAttachmentError {
            missing: vec![
                PermissionControllerHostAttachment::LocationPolicy,
                PermissionControllerHostAttachment::OneTimePermissionStats,
            ],
        })
    }
}

fn take_private_binder_handles(
    host_context: *const c_void,
    host_dispatch: FfiLifecycleHostDispatch,
) -> Result<PermissionControllerPrivateBinderHandles, String> {
    // Deliberately issue all five calls even if one fails.  Each host slot is one-shot, and this
    // prevents a failed constructor from leaving a later private Binder retained by ActivityThread.
    let package = unsafe { take_host_binder(host_context, host_dispatch, HOST_PACKAGE, "Package") };
    let permission = unsafe {
        take_host_binder(
            host_context,
            host_dispatch,
            HOST_PERMISSION_BACKEND,
            "Permission backend",
        )
    };
    let permission_manager = unsafe {
        take_host_binder(
            host_context,
            host_dispatch,
            HOST_PERMISSION_MANAGER,
            "PermissionManager",
        )
    };
    let app_ops = unsafe { take_host_binder(host_context, host_dispatch, HOST_APP_OPS, "AppOps") };
    let role = unsafe { take_host_binder(host_context, host_dispatch, HOST_ROLE, "Role") };

    match (package, permission, permission_manager, app_ops, role) {
        (
            Ok(package_service),
            Ok(permission_service),
            Ok(permission_manager),
            Ok(app_ops_service),
            Ok(role_service),
        ) => Ok(PermissionControllerPrivateBinderHandles {
            package_service,
            permission_service,
            permission_manager,
            app_ops_service,
            role_service,
        }),
        (package, permission, permission_manager, app_ops, role) => {
            let mut failures = Vec::new();
            if let Err(error) = package {
                failures.push(error);
            }
            if let Err(error) = permission {
                failures.push(error);
            }
            if let Err(error) = permission_manager {
                failures.push(error);
            }
            if let Err(error) = app_ops {
                failures.push(error);
            }
            if let Err(error) = role {
                failures.push(error);
            }
            Err(format!(
                "PermissionController Application private-Binder capability failed after exact-once consumption: {}",
                failures.join("; ")
            ))
        }
    }
}

unsafe fn take_host_binder(
    host_context: *const c_void,
    host_dispatch: FfiLifecycleHostDispatch,
    operation: u32,
    owner: &'static str,
) -> Result<SpIBinder, String> {
    let request = FfiLifecycleRequestV2 {
        struct_size: size_of::<FfiLifecycleRequestV2>() as u32,
        operation,
        payload: ptr::null(),
        payload_size: 0,
        host_context: ptr::null(),
        host_dispatch: None,
        outer_application_reference: ptr::null(),
        receiver_context: ptr::null(),
        source_binding: ptr::null(),
    };
    let mut response = FfiLifecycleResponseV2 {
        struct_size: size_of::<FfiLifecycleResponseV2>() as u32,
        reserved: 0,
        payload: ptr::null_mut(),
        payload_capacity: 0,
        payload_size: 0,
        error_buffer: ptr::null_mut(),
        error_capacity: 0,
        error_size: 0,
        binder: ptr::null_mut(),
    };

    let status = unsafe { host_dispatch(host_context, &request, &mut response) };
    if status != HOST_DISPATCH_OK {
        unsafe { release_host_response_binder(&mut response) };
        return Err(format!(
            "{owner} host operation {operation} returned status {status}"
        ));
    }
    if response.struct_size != size_of::<FfiLifecycleResponseV2>() as u32
        || response.reserved != 0
        || response.payload_capacity != 0
        || response.payload_size != 0
        || !response.payload.is_null()
        || response.error_capacity != 0
        || response.error_size != 0
        || !response.error_buffer.is_null()
        || response.binder.is_null()
    {
        unsafe { release_host_response_binder(&mut response) };
        return Err(format!(
            "{owner} host operation {operation} returned an invalid Binder-only V2 response"
        ));
    }

    // The host already checks liveness immediately before it increments this reference.  Convert
    // that exact owned strong reference once, then recheck it immediately before the typed cast.
    let raw = std::mem::replace(&mut response.binder, ptr::null_mut());
    let Some(binder) = (unsafe { new_spibinder(raw) }) else {
        unsafe { aibinder_dec_strong(raw) };
        return Err(format!(
            "{owner} host operation {operation} returned an unretainable Binder"
        ));
    };
    if !binder.is_binder_alive() {
        return Err(format!(
            "{owner} Binder died immediately after host operation {operation}"
        ));
    }
    Ok(binder)
}

unsafe fn release_host_response_binder(response: &mut FfiLifecycleResponseV2) {
    let raw = std::mem::replace(&mut response.binder, ptr::null_mut());
    if !raw.is_null() {
        unsafe { aibinder_dec_strong(raw) };
    }
}

fn cast_private_binder_handles(
    handles: PermissionControllerPrivateBinderHandles,
) -> Result<
    (
        Strong<dyn INativePackagePermissionController>,
        Strong<dyn INativePermissionControllerBackend>,
        Strong<dyn INativePermissionManager>,
        Strong<dyn INativeAppOpsPermissionController>,
        Strong<dyn INativeRole>,
    ),
    String,
> {
    // All five type casts are attempted before returning an error.  This mirrors the exact-once
    // host consumption rule and releases every successfully cast Strong on any later failure.
    let package = cast_private_binder::<dyn INativePackagePermissionController>(
        handles.package_service,
        "Package",
    );
    let permission = cast_private_binder::<dyn INativePermissionControllerBackend>(
        handles.permission_service,
        "Permission backend",
    );
    let permission_manager = cast_private_binder::<dyn INativePermissionManager>(
        handles.permission_manager,
        "PermissionManager",
    );
    let app_ops = cast_private_binder::<dyn INativeAppOpsPermissionController>(
        handles.app_ops_service,
        "AppOps",
    );
    let role = cast_private_binder::<dyn INativeRole>(handles.role_service, "Role");

    match (package, permission, permission_manager, app_ops, role) {
        (
            Ok(package_service),
            Ok(permission_service),
            Ok(permission_manager),
            Ok(app_ops_service),
            Ok(role_service),
        ) => Ok((
            package_service,
            permission_service,
            permission_manager,
            app_ops_service,
            role_service,
        )),
        (package, permission, permission_manager, app_ops, role) => {
            let mut failures = Vec::new();
            if let Err(error) = package {
                failures.push(error);
            }
            if let Err(error) = permission {
                failures.push(error);
            }
            if let Err(error) = permission_manager {
                failures.push(error);
            }
            if let Err(error) = app_ops {
                failures.push(error);
            }
            if let Err(error) = role {
                failures.push(error);
            }
            Err(format!(
                "PermissionController Application private Binder type-cast failed: {}",
                failures.join("; ")
            ))
        }
    }
}

fn cast_private_binder<T>(binder: SpIBinder, owner: &'static str) -> Result<Strong<T>, String>
where
    T: FromIBinder + ?Sized,
{
    if !binder.is_binder_alive() {
        return Err(format!("{owner} Binder died before its typed cast"));
    }
    let typed = <T as FromIBinder>::try_from(binder)
        .map_err(|error| format!("{owner} Binder has the wrong typed interface: {error}"))?;
    if !typed.as_binder().is_binder_alive() {
        return Err(format!("{owner} Binder died during its typed cast"));
    }
    Ok(typed)
}

unsafe fn image_context_from_raw(
    image_context: *mut c_void,
) -> Result<&'static NativePermissionControllerImageContextV2, String> {
    let expected = ptr::addr_of!(PERMISSION_CONTROLLER_IMAGE_CONTEXT)
        .cast_mut()
        .cast();
    if image_context != expected {
        return Err("PermissionController image received a foreign image context".to_owned());
    }
    Ok(&PERMISSION_CONTROLLER_IMAGE_CONTEXT)
}

unsafe fn factory_request<'a>(
    request: *const FfiFactoryRequestV2,
) -> Result<&'a FfiFactoryRequestV2, String> {
    let request = request
        .as_ref()
        .ok_or_else(|| "missing Native image factory request".to_owned())?;
    if request.struct_size != size_of::<FfiFactoryRequestV2>() as u32 || request.reserved != 0
        || request.original_failure.is_null() {
        return Err("invalid Native image factory request ABI".to_owned());
    }
    *request.original_failure = ptr::null_mut();
    let _ = factory_payload(request)?;
    Ok(request)
}

unsafe fn provider_request<'a>(
    request: *const native_content_provider_image_abi::FactoryRequest,
) -> Result<&'a native_content_provider_image_abi::FactoryRequest, String> {
    let request = request
        .as_ref()
        .ok_or_else(|| "missing Native Provider factory request".to_owned())?;
    if request.struct_size != size_of::<native_content_provider_image_abi::FactoryRequest>() as u32
        || request.reserved != 0 || request.original_failure.is_null() {
        return Err("invalid Native Provider factory request ABI".to_owned());
    }
    let _ = native_content_provider_image_abi::string(request.class_name)?;
    let _ = native_content_provider_image_abi::string(request.split_name)?;
    Ok(request)
}

unsafe fn backup_agent_request<'a>(
    request: *const FfiBackupAgentRequestV1,
) -> Result<&'a FfiBackupAgentRequestV1, String> {
    let request = request
        .as_ref()
        .ok_or_else(|| "missing Native BackupAgent factory request".to_owned())?;
    if request.struct_size != size_of::<FfiBackupAgentRequestV1>() as u32 || request.reserved != 0 {
        return Err("invalid Native BackupAgent factory request ABI".to_owned());
    }
    let _ = utf8_view(request.declared_agent_name)?;
    Ok(request)
}

unsafe fn factory_payload<'a>(request: &FfiFactoryRequestV2) -> Result<&'a [u8], String> {
    bytes_from_raw(
        request.payload,
        request.payload_size,
        "Native image factory payload",
    )
}

unsafe fn lifecycle_payload<'a>(request: &FfiLifecycleRequestV2) -> Result<&'a [u8], String> {
    bytes_from_raw(
        request.payload,
        request.payload_size,
        "Native image lifecycle payload",
    )
}

unsafe fn bytes_from_raw<'a>(data: *const u8, size: u64, label: &str) -> Result<&'a [u8], String> {
    let size = usize::try_from(size).map_err(|_| format!("{label} length overflows usize"))?;
    if size > MAX_DOMAIN_PAYLOAD_SIZE {
        return Err(format!("{label} exceeds the 1 MiB ABI limit"));
    }
    if size == 0 {
        return Ok(&[]);
    }
    if data.is_null() {
        return Err(format!("{label} has a null data pointer"));
    }
    Ok(slice::from_raw_parts(data, size))
}

unsafe fn utf8_view<'a>(
    view: NativePermissionControllerImageUtf8ViewV1,
) -> Result<&'a str, String> {
    if view.size == 0 {
        return Ok("");
    }
    if view.size > MAX_DOMAIN_PAYLOAD_SIZE || view.data.is_null() {
        return Err("Native image UTF-8 view is invalid".to_owned());
    }
    let bytes = slice::from_raw_parts(view.data, view.size);
    if bytes.contains(&0) {
        return Err("Native image UTF-8 view contains NUL".to_owned());
    }
    str::from_utf8(bytes).map_err(|_| "Native image UTF-8 view is not UTF-8".to_owned())
}

unsafe fn utf8_view_equals(
    view: NativePermissionControllerImageUtf8ViewV1,
    expected: &[u8],
) -> bool {
    if view.size != expected.len() || (view.size != 0 && view.data.is_null()) {
        return false;
    }
    view.size == 0 || slice::from_raw_parts(view.data, view.size) == expected
}


unsafe fn initialize_component(out_component: *mut FfiComponentV2) -> bool {
    if let Some(out_component) = out_component.as_mut() {
        ptr::write(
            out_component,
            FfiComponentV2 {
                struct_size: 0,
                interface_abi_version: 0,
                interface_struct_size: 0,
                reserved: 0,
                instance: ptr::null_mut(),
                operations: ptr::null(),
                destroy_instance: None,
                application_base: native_application_abi::ReferenceTransfer::empty(),
            },
        );
        true
    } else {
        false
    }
}

unsafe fn write_component(
    out_component: *mut FfiComponentV2,
    instance: *mut c_void,
    interface_abi_version: u32,
    operations: *const c_void,
    destroy_instance: FfiDestroyInstance,
) {
    let Some(out_component) = out_component.as_mut() else {
        return;
    };
    ptr::write(
        out_component,
        FfiComponentV2 {
            struct_size: size_of::<FfiComponentV2>() as u32,
            interface_abi_version,
            interface_struct_size: (*operations.cast::<FfiLifecycleOperationsV2>()).struct_size,
            reserved: 0,
            instance,
            operations,
            destroy_instance: Some(destroy_instance),
            application_base: native_application_abi::ReferenceTransfer::empty(),
        },
    );
}

unsafe fn application_instance(
    instance: *mut c_void,
) -> Result<&'static Arc<PermissionControllerImageApplication>, String> {
    (instance as *mut Arc<PermissionControllerImageApplication>)
        .as_ref()
        .ok_or_else(|| "null PermissionController Application instance".to_owned())
}

unsafe fn service_instance(
    instance: *mut c_void,
) -> Result<&'static mut PermissionControllerImageService, String> {
    (instance as *mut PermissionControllerImageService)
        .as_mut()
        .ok_or_else(|| "null PermissionController Service instance".to_owned())
}

unsafe fn dispatch_lifecycle<F>(
    request: *const FfiLifecycleRequestV2,
    response: *mut FfiLifecycleResponseV2,
    callback: F,
) -> i32
where
    F: FnOnce(
        &FfiLifecycleRequestV2,
        &mut FfiLifecycleResponseV2,
    ) -> PermissionControllerComponentResult<()>,
{
    let response = match initialize_lifecycle_response(response) {
        Ok(response) => response,
        Err(_) => return LIFECYCLE_ERROR,
    };
    let result = catch_unwind(AssertUnwindSafe(|| {
        let request = lifecycle_request(request)?;
        callback(request, response)
    }));
    match result {
        Ok(Ok(())) => LIFECYCLE_OK,
        Ok(Err(PermissionControllerComponentDispatchError::Internal(error))) => {
            write_lifecycle_error(response, &error);
            LIFECYCLE_ERROR
        }
        Ok(Err(PermissionControllerComponentDispatchError::ExactUncaughtCrash(crash))) => {
            match write_exact_uncaught_crash(response, crash.as_ref()) {
                Ok(()) => LIFECYCLE_UNCAUGHT_CRASH,
                Err(error) => {
                    // A malformed/incomplete carrier is an image error, not a Throwable. Clear
                    // every partial byte and keep ActivityThread on its fatal fail-closed path.
                    write_lifecycle_error(response, &error);
                    LIFECYCLE_ERROR
                }
            }
        }
        Err(_) => {
            write_lifecycle_error(response, "PermissionController image callback panicked");
            LIFECYCLE_ERROR
        }
    }
}

unsafe fn lifecycle_request<'a>(
    request: *const FfiLifecycleRequestV2,
) -> Result<&'a FfiLifecycleRequestV2, String> {
    let request = request
        .as_ref()
        .ok_or_else(|| "missing Native lifecycle request".to_owned())?;
    if request.struct_size != size_of::<FfiLifecycleRequestV2>() as u32 {
        return Err("invalid Native lifecycle request ABI".to_owned());
    }
    let _ = lifecycle_payload(request)?;
    Ok(request)
}

unsafe fn initialize_lifecycle_response<'a>(
    response: *mut FfiLifecycleResponseV2,
) -> Result<&'a mut FfiLifecycleResponseV2, String> {
    let response = response
        .as_mut()
        .ok_or_else(|| "missing Native lifecycle response".to_owned())?;
    if response.struct_size != size_of::<FfiLifecycleResponseV2>() as u32 || response.reserved != 0
    {
        return Err("invalid Native lifecycle response ABI".to_owned());
    }
    response.payload_size = 0;
    response.error_size = 0;
    response.binder = ptr::null_mut();
    Ok(response)
}

fn require_empty_payload(request: &FfiLifecycleRequestV2) -> Result<(), String> {
    if unsafe { lifecycle_payload(request)? }.is_empty() {
        Ok(())
    } else {
        Err("Native lifecycle operation unexpectedly carried a payload".to_owned())
    }
}

fn ensure_empty_response(response: &mut FfiLifecycleResponseV2) -> Result<(), String> {
    if response.payload_size == 0 && response.binder.is_null() {
        Ok(())
    } else {
        Err("Native lifecycle operation produced an unexpected response".to_owned())
    }
}

fn write_lifecycle_error(response: &mut FfiLifecycleResponseV2, error: &str) {
    response.payload_size = 0;
    if !response.binder.is_null() {
        unsafe { aibinder_dec_strong(response.binder) };
    }
    response.binder = ptr::null_mut();
    let size = usize::try_from(response.error_capacity).unwrap_or(0);
    if size == 0 || response.error_buffer.is_null() {
        response.error_size = 0;
        return;
    }
    let bytes = error.as_bytes();
    let count = bytes.len().min(size);
    unsafe { ptr::copy_nonoverlapping(bytes.as_ptr(), response.error_buffer, count) };
    response.error_size = count as u32;
}

fn append_crash_bytes(payload: &mut Vec<u8>, bytes: &[u8]) -> Result<(), String> {
    let new_len = payload
        .len()
        .checked_add(bytes.len())
        .ok_or_else(|| "PermissionController exact crash payload size overflow".to_owned())?;
    if new_len > MAX_DOMAIN_PAYLOAD_SIZE {
        return Err("PermissionController exact crash payload exceeds its V2 bound".to_owned());
    }
    payload.extend_from_slice(bytes);
    Ok(())
}

fn append_optional_crash_utf16(payload: &mut Vec<u8>, value: Option<&[u16]>) -> Result<(), String> {
    let Some(value) = value else {
        return append_crash_bytes(payload, &[0]);
    };
    let count = u32::try_from(value.len())
        .map_err(|_| "PermissionController exact crash UTF-16 length exceeds u32".to_owned())?;
    append_crash_bytes(payload, &[1])?;
    append_crash_bytes(payload, &count.to_le_bytes())?;
    for code_unit in value {
        append_crash_bytes(payload, &code_unit.to_le_bytes())?;
    }
    Ok(())
}

fn encode_exact_uncaught_crash(
    crash: &PermissionControllerParcelableCrashInfo,
) -> Result<Vec<u8>, String> {
    if crash.exception_handler_class_name.is_empty()
        || crash.exception_class_name.is_empty()
        || crash.throw_class_name.is_empty()
        || crash.throw_method_name.is_empty()
        || crash.stack_trace.is_empty()
        || crash.crash_tag.is_some()
    {
        return Err(
            "PermissionController exact crash violates API-34 ParcelableCrashInfo invariants"
                .to_owned(),
        );
    }
    let mut payload = Vec::new();
    append_crash_bytes(&mut payload, &PARCELABLE_CRASH_INFO_SCHEMA_V1.to_le_bytes())?;
    append_optional_crash_utf16(&mut payload, Some(&crash.exception_handler_class_name))?;
    append_optional_crash_utf16(&mut payload, Some(&crash.exception_class_name))?;
    append_optional_crash_utf16(&mut payload, crash.exception_message.as_deref())?;
    append_optional_crash_utf16(&mut payload, crash.throw_file_name.as_deref())?;
    append_optional_crash_utf16(&mut payload, Some(&crash.throw_class_name))?;
    append_optional_crash_utf16(&mut payload, Some(&crash.throw_method_name))?;
    append_crash_bytes(&mut payload, &crash.throw_line_number.to_le_bytes())?;
    append_optional_crash_utf16(&mut payload, Some(&crash.stack_trace))?;
    // API-34 ParcelableCrashInfo(Throwable) has a null crashTag at construction.
    append_optional_crash_utf16(&mut payload, crash.crash_tag.as_deref())?;
    Ok(payload)
}

fn write_exact_uncaught_crash(
    response: &mut FfiLifecycleResponseV2,
    crash: &PermissionControllerParcelableCrashInfo,
) -> Result<(), String> {
    if response.payload_size != 0 || response.error_size != 0 || !response.binder.is_null() {
        return Err("PermissionController exact crash response was not initially empty".to_owned());
    }
    let payload = encode_exact_uncaught_crash(crash)?;
    write_response_payload(response, &payload)
}

fn write_response_payload(
    response: &mut FfiLifecycleResponseV2,
    payload: &[u8],
) -> Result<(), String> {
    let capacity = usize::try_from(response.payload_capacity)
        .map_err(|_| "Native lifecycle response capacity overflows usize".to_owned())?;
    if payload.len() > capacity || (!payload.is_empty() && response.payload.is_null()) {
        return Err("Native lifecycle response payload buffer is too small".to_owned());
    }
    if !payload.is_empty() {
        unsafe { ptr::copy_nonoverlapping(payload.as_ptr(), response.payload, payload.len()) };
    }
    response.payload_size = payload.len() as u64;
    Ok(())
}

fn write_i32_response(response: &mut FfiLifecycleResponseV2, value: i32) -> Result<(), String> {
    write_response_payload(response, &value.to_le_bytes())
}

fn write_bool_response(response: &mut FfiLifecycleResponseV2, value: bool) -> Result<(), String> {
    write_response_payload(response, &[u8::from(value)])
}

fn write_bind_response(
    response: &mut FfiLifecycleResponseV2,
    endpoint: Option<&SpIBinder>,
) -> Result<(), String> {
    ensure_empty_response(response)?;
    if let Some(endpoint) = endpoint {
        let raw = unsafe { endpoint.as_raw() };
        if raw.is_null() {
            return Err("PermissionController Service returned a null Binder".to_owned());
        }
        unsafe { aibinder_inc_strong(raw) };
        response.binder = raw;
    }
    Ok(())
}

struct WireDecoder<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl<'a> WireDecoder<'a> {
    fn new(bytes: &'a [u8]) -> Result<Self, String> {
        if bytes.len() > MAX_DOMAIN_PAYLOAD_SIZE {
            return Err("Native image domain payload exceeds 1 MiB".to_owned());
        }
        Ok(Self { bytes, offset: 0 })
    }

    fn take(&mut self, size: usize) -> Result<&'a [u8], String> {
        let end = self
            .offset
            .checked_add(size)
            .ok_or_else(|| "Native image domain payload offset overflow".to_owned())?;
        let value = self
            .bytes
            .get(self.offset..end)
            .ok_or_else(|| "Native image domain payload is truncated".to_owned())?;
        self.offset = end;
        Ok(value)
    }

    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }

    fn bool(&mut self) -> Result<bool, String> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err("Native image domain payload has an invalid boolean".to_owned()),
        }
    }

    fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(
            self.take(4)?.try_into().expect("four-byte slice"),
        ))
    }

    fn i32(&mut self) -> Result<i32, String> {
        Ok(i32::from_le_bytes(
            self.take(4)?.try_into().expect("four-byte slice"),
        ))
    }

    fn u64(&mut self) -> Result<u64, String> {
        Ok(u64::from_le_bytes(
            self.take(8)?.try_into().expect("eight-byte slice"),
        ))
    }

    fn i64(&mut self) -> Result<i64, String> {
        Ok(i64::from_le_bytes(
            self.take(8)?.try_into().expect("eight-byte slice"),
        ))
    }

    fn bytes(&mut self) -> Result<Vec<u8>, String> {
        let size = usize::try_from(self.u32()?)
            .map_err(|_| "Native image byte length overflows usize".to_owned())?;
        Ok(self.take(size)?.to_vec())
    }

    fn string(&mut self) -> Result<String, String> {
        let value = self.bytes()?;
        if value.contains(&0) {
            return Err("Native image string contains NUL".to_owned());
        }
        String::from_utf8(value).map_err(|_| "Native image string is not UTF-8".to_owned())
    }

    fn optional_string(&mut self) -> Result<Option<String>, String> {
        if self.bool()? {
            Ok(Some(self.string()?))
        } else {
            Ok(None)
        }
    }

    fn count(&mut self) -> Result<usize, String> {
        let count = usize::try_from(self.u32()?)
            .map_err(|_| "Native image collection count overflows usize".to_owned())?;
        if count > self.bytes.len() {
            return Err("Native image collection count exceeds payload bound".to_owned());
        }
        Ok(count)
    }

    fn finish(self) -> Result<(), String> {
        if self.offset == self.bytes.len() {
            Ok(())
        } else {
            Err("Native image domain payload has trailing bytes".to_owned())
        }
    }
}

fn require_schema(decoder: &mut WireDecoder<'_>) -> Result<(), String> {
    if decoder.u32()? == IMAGE_ABI_VERSION {
        Ok(())
    } else {
        Err("Native image payload has an incompatible schema".to_owned())
    }
}

fn decode_application_facts(
    payload: &[u8],
) -> Result<PermissionControllerApplicationFacts, String> {
    let mut decoder = WireDecoder::new(payload)?;
    if decoder.u32()? != APPLICATION_FACTS_VERSION {
        return Err("Native Application facts have an incompatible schema".to_owned());
    }
    let process_name = decoder.string()?;
    let package_name = decoder.string()?;
    let uid = decoder.u32()?;
    let user_id = decoder.u32()?;
    let target_sdk_version = decoder.i32()?;
    let is_system_app = decoder.bool()?;
    let is_debuggable = decoder.bool()?;
    let persistent = decoder.bool()?;
    let isolated = decoder.bool()?;
    let sdk_sandbox = decoder.bool()?;
    let restricted_backup_mode = decoder.bool()?;
    let disabled_count = decoder.count()?;
    let mut disabled_compat_changes = Vec::with_capacity(disabled_count);
    for _ in 0..disabled_count {
        disabled_compat_changes.push(decoder.i64()?);
    }
    let data_paths = PermissionControllerApplicationDataPaths {
        package_name: decoder.string()?,
        uid: decoder.u32()?,
        user_id: decoder.u32()?,
        package_generation: decoder.u64()?,
        data_dir: if decoder.bool()? { Some(decoder.bytes()?) } else { None },
        credential_protected_data_dir: if decoder.bool()? { Some(decoder.bytes()?) } else { None },
        device_protected_data_dir: if decoder.bool()? { Some(decoder.bytes()?) } else { None },
        default_to_device_protected_storage: decoder.bool()?,
    };
    let application_class_name = decoder.string()?;
    let app_component_factory = decoder.optional_string()?;
    decoder.finish()?;
    Ok(PermissionControllerApplicationFacts {
        application_class_name,
        app_component_factory,
        process_name,
        package_name,
        uid,
        user_id,
        target_sdk_version,
        is_system_app,
        is_debuggable,
        disabled_compat_changes,
        persistent,
        isolated,
        sdk_sandbox,
        restricted_backup_mode,
        data_paths,
    })
}

fn decode_service_facts(payload: &[u8]) -> Result<ServiceFacts, String> {
    let mut decoder = WireDecoder::new(payload)?;
    require_schema(&mut decoder)?;
    let facts = ServiceFacts {
        component_package: decoder.string()?,
        class_name: decoder.string()?,
        package_name: decoder.string()?,
        defining_uid: decoder.u32()?,
        process_name: decoder.string()?,
        target_sdk_version: decoder.i32()?,
        service_flags: decoder.u32()?,
        foreground_service_type: decoder.u32()?,
        permission: decoder.optional_string()?,
        exported: decoder.bool()?,
        instant_app: decoder.bool()?,
        persistent: decoder.bool()?,
    };
    decoder.finish()?;
    Ok(facts)
}

fn decode_receiver_facts(payload: &[u8]) -> Result<ReceiverFacts, String> {
    let mut decoder = WireDecoder::new(payload)?;
    require_schema(&mut decoder)?;
    let facts = ReceiverFacts {
        component_package: decoder.string()?,
        class_name: decoder.string()?,
        package_name: decoder.string()?,
        defining_uid: decoder.u32()?,
        process_name: decoder.string()?,
        target_sdk_version: decoder.i32()?,
        permission: decoder.optional_string()?,
        exported: decoder.bool()?,
        visible_to_instant_app: decoder.bool()?,
        instant_app: decoder.bool()?,
        priority: decoder.i32()?,
        persistent: decoder.bool()?,
    };
    decoder.finish()?;
    Ok(facts)
}

/// Complete existing image-wire delivery, kept until the actual callback returns.
/// The two PermissionController Service classes do not inspect Intent/start fields;
/// retain their real decoded input without embedding Framework's Intent/Bundle engine.
/// This private transport value is not an Android Intent or a replacement owner.
/// - action / owned nullable String / original action / delivery drop.
/// - data_uri / owned nullable String / original URI text / delivery drop.
/// - mime_type / owned nullable String / original type / delivery drop.
/// - identifier / owned nullable String / original identifier / delivery drop.
/// - package_name / owned nullable String / original package / delivery drop.
/// - component / owned nullable package/class pair / original component / delivery drop.
/// - categories / owned wire-order Strings / original category values / delivery drop.
/// - data / owned URI facts / same input schema / delivery drop.
/// - extra_automatic_zen_rule_id / owned nullable String / original extra / delivery drop.
/// - extra_input_method_id / owned nullable String / original extra / delivery drop.
/// - extra_changed_component_name / owned present/null String / original extra / delivery drop.
/// - extra_changed_component_name_list / owned same list values / original extra / delivery drop.
/// - extra_reason / owned present/null String / original extra / delivery drop.
#[allow(dead_code)] // These actual Service overrides deliberately do not read delivery fields.
#[derive(Clone, Debug)]
struct ServiceIntentDelivery {
    action: Option<String>, data_uri: Option<String>, mime_type: Option<String>,
    identifier: Option<String>, package_name: Option<String>, component: Option<(String, String)>,
    categories: Vec<String>, flags: u32, data: ServiceIntentData,
    extra_automatic_zen_rule_id: Option<String>, extra_automatic_zen_rule_status: Option<i32>,
    extra_input_method_id: Option<String>, extra_uid: Option<i32>, extra_user_handle: Option<i32>,
    extra_changed_component_name: Option<Option<String>>,
    extra_changed_component_name_list: Option<Option<Arc<Vec<Option<String>>>>>,
    extra_dont_kill_app: Option<bool>, extra_reason: Option<Option<String>>,
}
/// Same original schema's URI projection; no URI parser or shared Intent state.
/// - mime_type / owned nullable String / original type projection / delivery drop.
/// - scheme / owned nullable String / original URI scheme / delivery drop.
/// - host / owned nullable String / original URI host / delivery drop.
/// - path / owned nullable String / original URI path / delivery drop.
/// - scheme_specific_part / owned nullable String / original URI part / delivery drop.
#[allow(dead_code)]
#[derive(Clone, Debug)]
struct ServiceIntentData {
    mime_type: Option<String>, scheme: Option<String>, host: Option<String>, port: Option<i32>,
    path: Option<String>, scheme_specific_part: Option<String>, has_uri: bool,
}

fn decode_service_args(payload: &[u8]) -> Result<ServiceStartArgs, String> {
    let mut decoder = WireDecoder::new(payload)?;
    require_schema(&mut decoder)?;
    let task_removed = decoder.bool()?;
    let start_id = decoder.i32()?;
    let flags = decoder.u32()?;
    let intent = if decoder.bool()? {
        Some(decode_intent(&mut decoder)?)
    } else {
        None
    };
    let owner_payload = decoder.bytes()?;
    decoder.finish()?;
    Ok(ServiceStartArgs {
        task_removed,
        start_id,
        flags,
        intent,
        owner_payload,
    })
}

fn decode_one_intent(payload: &[u8]) -> Result<ServiceIntentDelivery, String> {
    let mut decoder = WireDecoder::new(payload)?;
    require_schema(&mut decoder)?;
    let intent = decode_intent(&mut decoder)?;
    decoder.finish()?;
    Ok(intent)
}

fn decode_intent(decoder: &mut WireDecoder<'_>) -> Result<ServiceIntentDelivery, String> {
    let action = decoder.optional_string()?;
    let data_uri = decoder.optional_string()?;
    let mime_type = decoder.optional_string()?;
    let identifier = decoder.optional_string()?;
    let package_name = decoder.optional_string()?;
    let component = if decoder.bool()? {
        Some((decoder.string()?, decoder.string()?))
    } else {
        None
    };
    let category_count = decoder.count()?;
    let mut categories = Vec::with_capacity(category_count);
    for _ in 0..category_count {
        categories.push(decoder.string()?);
    }
    let flags = decoder.u32()?;
    let data = ServiceIntentData {
        mime_type: mime_type.clone(),
        scheme: decoder.optional_string()?,
        host: decoder.optional_string()?,
        port: if decoder.bool()? {
            Some(decoder.i32()?)
        } else {
            None
        },
        path: decoder.optional_string()?,
        scheme_specific_part: decoder.optional_string()?,
        has_uri: decoder.bool()?,
    };
    let extra_automatic_zen_rule_id = decoder.optional_string()?;
    let extra_automatic_zen_rule_status = if decoder.bool()? {
        Some(decoder.i32()?)
    } else {
        None
    };
    let extra_input_method_id = decoder.optional_string()?;
    let extra_uid = if decoder.bool()? { Some(decoder.i32()?) } else { None };
    let extra_user_handle = if decoder.bool()? { Some(decoder.i32()?) } else { None };
    let extra_changed_component_name = if decoder.bool()? {
        Some(decoder.optional_string()?)
    } else { None };
    let extra_changed_component_name_list = if decoder.bool()? {
        Some(if decoder.bool()? {
            let count = decoder.count()?;
            let mut values = Vec::with_capacity(count);
            for _ in 0..count { values.push(decoder.optional_string()?); }
            Some(Arc::new(values))
        } else { None })
    } else { None };
    let extra_dont_kill_app = if decoder.bool()? { Some(decoder.bool()?) } else { None };
    let extra_reason = if decoder.bool()? { Some(decoder.optional_string()?) } else { None };
    Ok(ServiceIntentDelivery {
        action,
        data_uri,
        mime_type,
        identifier,
        package_name,
        component,
        categories,
        flags,
        data,
        extra_automatic_zen_rule_id,
        extra_automatic_zen_rule_status,
        extra_input_method_id,
        extra_uid,
        extra_user_handle,
        extra_changed_component_name,
        extra_changed_component_name_list,
        extra_dont_kill_app,
        extra_reason,
    })
}

fn decode_one_i32(payload: &[u8]) -> Result<i32, String> {
    let mut decoder = WireDecoder::new(payload)?;
    let value = decoder.i32()?;
    decoder.finish()?;
    Ok(value)
}

fn known_manifest_service(class_name: &str) -> bool {
    matches!(
        class_name,
        PERMISSION_CONTROLLER_SERVICE_CLASS
            | ROLE_CONTROLLER_SERVICE_CLASS
            | "com.android.permissioncontroller.permission.service.LocationAccessCheck$LocationAccessCheckJobService"
            | "com.android.permissioncontroller.privacysources.NotificationListenerCheckJobService"
            | "com.android.permissioncontroller.hibernation.HibernationJobService"
            | "com.android.permissioncontroller.permission.service.PermissionEventCleanupJobService"
            | "com.android.permissioncontroller.safetycenter.service.SafetyCenterBackgroundRefreshJobService"
            | "com.android.permissioncontroller.permission.service.v34.SafetyLabelChangesJobService"
            | "com.android.permissioncontroller.privacysources.AccessibilityJobService"
            | "com.android.permissioncontroller.permission.service.RuntimePermissionPresenterServiceLegacyImpl"
            | "com.android.permissioncontroller.permission.service.v33.SafetyCenterQsTileService"
            | "com.android.permissioncontroller.auto.DrivingDecisionReminderService"
    )
}

fn manifest_service_requires_external_domain(class_name: &str) -> bool {
    matches!(
        class_name,
        // D06 JobService/notification/time owners; several consume D05 persisted state too.
        "com.android.permissioncontroller.permission.service.LocationAccessCheck$LocationAccessCheckJobService"
            | "com.android.permissioncontroller.privacysources.NotificationListenerCheckJobService"
            | "com.android.permissioncontroller.hibernation.HibernationJobService"
            | "com.android.permissioncontroller.permission.service.PermissionEventCleanupJobService"
            | "com.android.permissioncontroller.safetycenter.service.SafetyCenterBackgroundRefreshJobService"
            | "com.android.permissioncontroller.permission.service.v34.SafetyLabelChangesJobService"
            | "com.android.permissioncontroller.privacysources.AccessibilityJobService"
            | "com.android.permissioncontroller.permission.service.v33.SafetyCenterQsTileService"
            | "com.android.permissioncontroller.auto.DrivingDecisionReminderService"
            // D04 RuntimePermissionPresenter UI service.
            | "com.android.permissioncontroller.permission.service.RuntimePermissionPresenterServiceLegacyImpl"
    )
}

fn manifest_receiver_requires_external_domain(class_name: &str) -> bool {
    matches!(
        class_name,
        // D06 job, notification, hibernation, safety and time consumers; several also need D04.
        "com.android.permissioncontroller.permission.service.LocationAccessCheck$SetupPeriodicBackgroundLocationAccessCheck"
            | "com.android.permissioncontroller.privacysources.SetupPeriodicNotificationListenerCheck"
            | "com.android.permissioncontroller.hibernation.HibernationBroadcastReceiver"
            | "com.android.permissioncontroller.hibernation.DismissHandler"
            | "com.android.permissioncontroller.permission.service.LocationAccessCheck$NotificationDeleteHandler"
            | "com.android.permissioncontroller.permission.service.LocationAccessCheck$NotificationClickHandler"
            | "com.android.permissioncontroller.permission.service.LocationAccessCheck$SafetyCenterPrimaryActionHandler"
            | "com.android.permissioncontroller.permission.service.LocationAccessCheck$WarningCardDismissalHandler"
            | "com.android.permissioncontroller.permission.service.LocationAccessCheck$PackageResetHandler"
            | "com.android.permissioncontroller.privacysources.NotificationListenerCheckNotificationDeleteHandler"
            | "com.android.permissioncontroller.privacysources.DisableNotificationListenerComponentHandler"
            | "com.android.permissioncontroller.privacysources.NotificationListenerActionCardDismissalReceiver"
            | "com.android.permissioncontroller.privacysources.NotificationListenerPackageResetHandler"
            | "com.android.permissioncontroller.privacysources.SafetyCenterReceiver"
            | "com.android.permissioncontroller.safetycenter.service.SafetyCenterBackgroundRefreshJobService$SetupSafetyCenterBackgroundRefreshReceiver"
            | "com.android.permissioncontroller.permission.service.v34.SafetyLabelChangesJobService$Receiver"
            | "com.android.permissioncontroller.permission.service.v34.SafetyLabelChangesJobService$NotificationDeleteHandler"
            | "com.android.permissioncontroller.privacysources.AccessibilityOnBootReceiver"
            | "com.android.permissioncontroller.privacysources.AccessibilityWarningCardDismissalReceiver"
            | "com.android.permissioncontroller.privacysources.AccessibilityRemoveAccessHandler"
            | "com.android.permissioncontroller.privacysources.AccessibilityNotificationDeleteHandler"
            | "com.android.permissioncontroller.privacysources.AccessibilityPackageResetHandler"
            | "com.android.permissioncontroller.safetylabel.SafetyLabelChangedBroadcastReceiver"
            // D05 persistent stores, with D06 time for PermissionStorageTimeChangeReceiver.
            | "com.android.permissioncontroller.role.service.ClearUserDeniedReceiver"
            | "com.android.permissioncontroller.permission.service.PersistedStoragePackageUninstalledReceiver"
            | "com.android.permissioncontroller.permission.service.PermissionStorageTimeChangeReceiver"
            // D04 incident UI / notification action behavior.
            | "com.android.permissioncontroller.incident.ConfirmationReceiver"
            | "com.android.permissioncontroller.incident.ApprovalReceiver"
            // D02 mutation awaits the true D03 action-owner extras schema.
            | "com.android.permissioncontroller.permission.service.ExemptRestrictedPermission"
    )
}

fn manifest_receiver_is_exported(class_name: &str) -> bool {
    matches!(
        class_name,
        "com.android.permissioncontroller.permission.service.LocationAccessCheck$SetupPeriodicBackgroundLocationAccessCheck"
            | "com.android.permissioncontroller.privacysources.SetupPeriodicNotificationListenerCheck"
            | "com.android.permissioncontroller.hibernation.HibernationBroadcastReceiver"
            | "com.android.permissioncontroller.permission.service.LocationAccessCheck$PackageResetHandler"
            | "com.android.permissioncontroller.privacysources.NotificationListenerPackageResetHandler"
            | "com.android.permissioncontroller.privacysources.SafetyCenterReceiver"
            | "com.android.permissioncontroller.permission.service.v34.SafetyLabelChangesJobService$Receiver"
            | "com.android.permissioncontroller.privacysources.AccessibilityOnBootReceiver"
            | "com.android.permissioncontroller.privacysources.AccessibilityPackageResetHandler"
            | "com.android.permissioncontroller.safetylabel.SafetyLabelChangedBroadcastReceiver"
            | "com.android.permissioncontroller.role.service.ClearUserDeniedReceiver"
            | "com.android.permissioncontroller.permission.service.PersistedStoragePackageUninstalledReceiver"
            | "com.android.permissioncontroller.incident.ConfirmationReceiver"
    )
}

fn manifest_provider_requires_d05(class_name: &str) -> bool {
    matches!(
        class_name,
        "com.android.permissioncontroller.permission.service.PermissionSearchIndexablesProvider"
            | "com.android.permissioncontroller.role.service.RoleSearchIndexablesProvider"
            | "com.android.permissioncontroller.safetycenter.service.SafetyCenterSearchIndexablesProvider"
    )
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}
