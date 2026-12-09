// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API-34 `LegacyPermissionManagerService` endpoint and default-grant policy subsets.

use crate::native_permission_manager::manager_service::PermissionCheckDelegateState;
use crate::native_permission_manager::owner::{PermissionCaller, PermissionManagerOwner, PermissionOwnerError, FIRST_APPLICATION_UID, ROOT_UID, SYSTEM_UID};
use crate::native_permission_manager::permission_policy::PermissionPolicyCarrierDefaultGrantAuthority;
use binder::{BinderFeatures, ExceptionCode, Interface, Status, Strong, ThreadState};
use native_framework::native_binder_process::{BinderCallingIdentity, BinderTransactionContext};
use native_framework::native_handler_runtime::{CallbackFailure, MessageOptions, TypedEventDispatcher, TypedHandler, THREAD_PRIORITY_BACKGROUND};
use crate::native_service_thread::ServiceThread;
use native_framework::AndroidUserStorageEnvironment;
use std::path::PathBuf;
use native_permission_controller_backend_aidl::aidl::com::android::server::pm::nativepermission::INativeLegacyPermissionManager::{
    BnNativeLegacyPermissionManager, INativeLegacyPermissionManager,
};
use crate::native_permission_state::state::{PERMISSION_GRANTED, PER_USER_RANGE};
use std::sync::{Arc, Mutex, Weak};

mod default_exceptions;
mod delaying_cache;
mod startup_grants;
mod providers;
pub use providers::{DefaultPermissionPackagesProvider, DefaultPermissionPackagesProviderKind,
    DefaultPermissionSyncAdapterProvider};
use default_exceptions::{DefaultGrantExceptions, DefaultPolicyState};

const READ_DEFAULT_PERMISSION_EXCEPTIONS: i32 = 1;

#[derive(Clone, Copy)]
enum DefaultPolicyEvent { ReadExceptions }

struct DefaultPolicyDispatcher { policy: Weak<NativeDefaultPermissionGrantPolicy> }

impl TypedEventDispatcher<DefaultPolicyEvent> for DefaultPolicyDispatcher {
    fn dispatch(&self, event: DefaultPolicyEvent) {
        // TypedHandler's runtime entry is try_dispatch, independent of panic strategy.
        self.try_dispatch(event).expect("Default permission dispatch failed");
    }

    fn try_dispatch(&self, _: DefaultPolicyEvent) -> Result<(), CallbackFailure> {
        if let Some(policy) = self.policy.upgrade() {
            // File/XML failures are caught per file by the original reader. Other authority
            // failures cannot be silently published as an initialized empty exception cache.
            policy.read_default_permission_exceptions().map_err(CallbackFailure::new)?;
        }
        Ok(())
    }
}

pub const LEGACY_PERMISSION_SERVICE_NAME: &str = "legacy_permission";
const PHONE_UID: u32 = 1_001;
const MODE_ALLOWED: i32 = 0;
const MODE_IGNORED: i32 = 1;

pub const POLICY_ENABLED_CARRIER_APPS: i32 = 0;
pub const POLICY_ENABLED_IMS_SERVICES: i32 = 1;
pub const POLICY_ENABLED_TELEPHONY_DATA_SERVICES: i32 = 2;
pub const POLICY_ACTIVE_LUI_APP: i32 = 3;
pub const POLICY_CARRIER_SERVICE_APP: i32 = 4;

const READ_PRIVILEGED_PHONE_STATE: &str = "android.permission.READ_PRIVILEGED_PHONE_STATE";
const READ_PHONE_STATE: &str = "android.permission.READ_PHONE_STATE";
const READ_PHONE_NUMBERS: &str = "android.permission.READ_PHONE_NUMBERS";
const READ_SMS: &str = "android.permission.READ_SMS";

const OP_READ_DEVICE_IDENTIFIERS: &str = "android:read_device_identifiers";
const OP_READ_PHONE_STATE: &str = "android:read_phone_state";
const OP_WRITE_SMS: &str = "android:write_sms";
const OP_READ_PHONE_NUMBERS: &str = "android:read_phone_numbers";
const OP_READ_SMS: &str = "android:read_sms";

const PHONE_PERMISSIONS: &[&str] = &[
    "android.permission.READ_PHONE_STATE",
    "android.permission.CALL_PHONE",
    "android.permission.READ_CALL_LOG",
    "android.permission.WRITE_CALL_LOG",
    "com.android.voicemail.permission.ADD_VOICEMAIL",
    "android.permission.USE_SIP",
    "android.permission.PROCESS_OUTGOING_CALLS",
];
const LOCATION_PERMISSIONS: &[&str] = &[
    "android.permission.ACCESS_FINE_LOCATION",
    "android.permission.ACCESS_COARSE_LOCATION",
    "android.permission.ACCESS_BACKGROUND_LOCATION",
];
const SMS_PERMISSIONS: &[&str] = &[
    "android.permission.SEND_SMS",
    "android.permission.RECEIVE_SMS",
    "android.permission.READ_SMS",
    "android.permission.RECEIVE_WAP_PUSH",
    "android.permission.RECEIVE_MMS",
    "android.permission.READ_CELL_BROADCASTS",
];
const MICROPHONE_PERMISSIONS: &[&str] = &["android.permission.RECORD_AUDIO"];
const CAMERA_PERMISSIONS: &[&str] = &["android.permission.CAMERA"];
const CONTACTS_PERMISSIONS: &[&str] = &[
    "android.permission.READ_CONTACTS",
    "android.permission.WRITE_CONTACTS",
    "android.permission.GET_ACCOUNTS",
];
const NOTIFICATION_PERMISSIONS: &[&str] = &["android.permission.POST_NOTIFICATIONS"];

/// System Context factory; returned owned C handles retain the original per-user Context.
pub type DefaultPermissionContextFactory = dyn Fn(u32)
    -> binder::Result<Option<native_framework::native_context_abi::PackageManagerRef>> + Send + Sync;

/// Original System Context PermissionManager query, evaluated at each grant group.
pub type DefaultPermissionSplitQuery = dyn Fn()
    -> binder::Result<Vec<(String, Vec<String>, i32)>> + Send + Sync;

/// Original System Context PackageManager's uncached installed-package list query.
pub type DefaultPermissionPackagesQuery = dyn Fn()
    -> binder::Result<Vec<native_framework::native_package_client::DefaultPermissionPackage>> + Send + Sync;

/// Policy's original uncached service candidates, preserving component order and duplicates.
pub type DefaultPermissionServicesQuery = dyn Fn(&str, bool, u32)
    -> binder::Result<Vec<String>> + Send + Sync;

/// Original Context resolveContentProviderAsUser input; null and Binder failure are distinct.
pub type DefaultPermissionProviderQuery = dyn Fn(&str, u32)
    -> binder::Result<Option<String>> + Send + Sync;

/// Original Context activity resolution; component identity remains available to the policy.
pub type DefaultPermissionActivityQuery = dyn Fn(&str, &[String], Option<&str>, Option<&str>,
    Option<&str>, u32) -> binder::Result<Option<String>> + Send + Sync;

pub type DefaultPermissionPackageQuery = dyn Fn(&str)
    -> binder::Result<Option<native_framework::native_package_client::DefaultPermissionPackage>> + Send + Sync;

/// Package's original DefaultAppProvider query, retaining nullable Role results and Binder errors.
pub type DefaultPermissionBrowserQuery = dyn Fn(u32)
    -> binder::Result<Option<String>> + Send + Sync;

/// Same Context/ApplicationPackageManager controller-name query, including its local cache.
pub type DefaultPermissionControllerQuery = dyn Fn() -> binder::Result<String> + Send + Sync;

/// Original System Context resource access; no resource values are cached by the policy.
pub type DefaultPermissionStringQuery = dyn Fn(u32) -> Result<String, String> + Send + Sync;
pub type DefaultPermissionBooleanQuery = dyn Fn(u32) -> Result<bool, String> + Send + Sync;
pub type DefaultPermissionFeatureQuery = dyn Fn(&str, i32) -> binder::Result<bool> + Send + Sync;

#[derive(Clone, Copy)]
pub enum DefaultPermissionConfiguredPackage { SearchSelector, CaptivePortalLogin, DockManager }

/// DevicePolicy/AppOps/Package facts and Context calls outside Permission authority.
pub trait LegacyPermissionEnvironment: Send + Sync {
    fn default_permission_controller_package(&self) -> binder::Result<String>;
    fn default_permission_provider_package(&self, authority: &str, user: u32)
        -> binder::Result<Option<String>>;
    fn default_permission_activity_component(&self, action: &str, categories: &[String],
        data_uri: Option<&str>, mime_type: Option<&str>, package_name: Option<&str>, user: u32)
        -> binder::Result<Option<String>>;
    fn default_permission_service_packages(&self, action: &str, default_category: bool, user: u32)
        -> binder::Result<Vec<String>>;
    fn default_permission_configured_package(&self, kind: DefaultPermissionConfiguredPackage)
        -> Result<String, String>;
    fn default_permission_tracker_needs_permissions(&self) -> Result<bool, String>;
    fn default_permission_is_low_ram_device(&self) -> Result<bool, String>;
    /// PackageManagerInternal's live KnownPackages query. These identities are independent
    /// of user state; Browser keeps its separate user-specific DefaultAppProvider query.
    fn default_permission_known_packages(
        &self, kind: crate::native_package_service::PackageKnownPackage,
    ) -> Result<Vec<String>, String>;
    fn default_permission_browser_package(&self, user_id: u32) -> binder::Result<Option<String>>;
    fn default_permission_packages(&self)
        -> binder::Result<Vec<(String, crate::native_permission_client::DefaultPermissionPackageFacts)>>;
    fn default_permission_is_platform_signed(&self, package_name: &str) -> Result<bool, String>;
    fn default_permission_is_resolve_activity_component(&self, package_name: &str, class_name: &str)
        -> Result<bool, String>;
    fn default_permission_splits(&self) -> binder::Result<Vec<(String, Vec<String>, i32)>>;
    fn default_permission_user_package_manager(&self, user_id: u32)
        -> binder::Result<Option<native_framework::native_context_abi::PackageManagerRef>>;
    fn default_permission_disabled_system_package_name(&self, package_name: &str) -> Result<Option<String>, String>;
    fn default_permission_has_system_feature(&self, name: &str, version: i32) -> binder::Result<bool>;
    fn default_permission_package_facts(
        &self,
        package_name: &str,
    ) -> binder::Result<Option<(String, crate::native_permission_client::DefaultPermissionPackageFacts)>>;
    fn package_uid(&self, package_name: &str, user_id: u32) -> Result<Option<u32>, String>;
    fn package_target_sdk(&self, package_name: &str, user_id: u32) -> Result<Option<i32>, String>;
    fn note_op(
        &self,
        op_name: &str,
        uid: u32,
        package_name: &str,
        attribution_tag: Option<&str>,
        message: Option<&str>,
    ) -> Result<i32, String>;
    fn has_device_identifier_access(
        &self,
        package_name: &str,
        pid: i32,
        uid: u32,
    ) -> Result<bool, String>;
}

pub struct NativeLegacyPermissionManagerService {
    owner: Arc<PermissionManagerOwner>,
    environment: Arc<dyn LegacyPermissionEnvironment>,
    check_delegate: Arc<PermissionCheckDelegateState>,
    default_grants: Arc<NativeDefaultPermissionGrantPolicy>,
}

/// Process-local LegacyPermission default-grant policy consumed by PermissionPolicy.
///
/// The policy table stays with LegacyPermission while the actual grant/flags/persistence effects
/// remain in the same composed PermissionManagerOwner used by the public Binder service.
pub(in crate::native_permission_manager) struct NativeDefaultPermissionGrantPolicy {
    owner: Arc<PermissionManagerOwner>,
    environment: Arc<dyn LegacyPermissionEnvironment>,
    // Original constructor creates this process-lifetime ServiceThread and synchronous Handler.
    // Dynamic Binder/local grants run on their callers, not on this exception-preload Handler.
    handler: TypedHandler<DefaultPolicyEvent>,
    state: Mutex<DefaultPolicyState>,
    _thread: ServiceThread,
}

impl NativeDefaultPermissionGrantPolicy {
    pub(in crate::native_permission_manager) fn new(
        owner: Arc<PermissionManagerOwner>,
        environment: Arc<dyn LegacyPermissionEnvironment>,
    ) -> Result<Arc<Self>, String> {
        let thread = ServiceThread::start("DefaultPermGrantPolicy", THREAD_PRIORITY_BACKGROUND, true)
            .map_err(|error| format!("DefaultPermissionGrantPolicy ServiceThread start failed: {error}"))?;
        let handler = thread.create_handler(false);
        Ok(Arc::new_cyclic(|weak| Self { owner, environment,
            handler: handler.typed(Arc::new(DefaultPolicyDispatcher { policy: weak.clone() })),
            state: Mutex::new(DefaultPolicyState::default()), _thread: thread }))
    }

    pub(in crate::native_permission_manager) fn schedule_read_default_permission_exceptions(&self) {
        // AOSP ignores sendEmptyMessage's return value, including queue rejection on quit.
        let _ = self.handler.send(DefaultPolicyEvent::ReadExceptions,
            MessageOptions { what: READ_DEFAULT_PERMISSION_EXCEPTIONS, ..MessageOptions::default() });
    }

    fn read_default_permission_exceptions(&self) -> Result<Arc<DefaultGrantExceptions>, DefaultPermissionPolicyError> {
        let mut state = self.state.lock().map_err(|_| DefaultPermissionPolicyError::Authority(
            "Default permission policy lock poisoned".to_owned()))?;
        if let Some(exceptions) = &state.exceptions { return Ok(exceptions.clone()); }
        let exceptions = Arc::new(self.load_default_permission_exceptions_with_cache(None)?);
        state.exceptions = Some(exceptions.clone());
        Ok(exceptions)
    }

    // Consumed by the exception-cache read, never by the constructor. Keep directory traversal
    // in policy order and retain readdir order; no SystemConfig permission list is substituted.
    pub(in crate::native_permission_manager) fn default_permission_files(&self) -> Result<Vec<PathBuf>, String> {
        use std::os::unix::ffi::OsStrExt;
        let mut files = Vec::new();
        let directories = AndroidUserStorageEnvironment::from_process_environment()?;
        let mut append_directory = |root: &std::path::Path| -> Result<(), String> {
            let directory = root.join("etc/default-permissions");
            let Ok(path) = std::ffi::CString::new(directory.as_os_str().as_bytes()) else { return Ok(()); };
            // SAFETY: the C path remains valid throughout access; R_OK is File.canRead's check.
            if !directory.is_dir() || unsafe { libc::access(path.as_ptr(), libc::R_OK) } != 0 {
                return Ok(());
            }
            let entries = std::fs::read_dir(&directory)
                .map_err(|error| format!("Default permission directory listing failed: {error}"))?;
            for entry in entries {
                files.push(entry.map_err(|error| format!("Default permission directory entry failed: {error}"))?.path());
            }
            Ok(())
        };
        for root in [directories.root_directory(), directories.vendor_directory(),
            directories.odm_directory(), directories.product_directory(),
            directories.system_ext_directory()] {
            append_directory(root)?;
        }
        // Original PackageManager feature query occurs after the first five directory scans.
        if self.environment.default_permission_has_system_feature("android.hardware.type.embedded", 0)
            .map_err(|error| error.to_string())? {
            append_directory(directories.oem_directory())?;
        }
        Ok(files)
    }

    fn apply_dynamic_permissions(
        &self,
        policy_kind: i32,
        package_names: &[String],
        user_id: u32,
        grant: bool,
    ) -> Result<(), DefaultPermissionPolicyError> {
        apply_default_permission_policy(&self.owner, self.environment.as_ref(), policy_kind, package_names, user_id, grant)
    }

    /// LegacyPermissionManagerInternal's synchronous local entry, not the Binder API.
    /// Unlike startup, NO_PM_CACHE applies each effect immediately. The original local
    /// service neither clears calling identity nor requires the selected app to be a system app.
    pub(in crate::native_permission_manager) fn grant_default_permissions_to_default_sim_call_manager(
        &self, package_name: Option<&str>, user_id: u32,
    ) -> Result<(), String> {
        self.grant_default_sim_call_manager(None, package_name, user_id)
            .map_err(|error| error.to_string())
    }

    fn grant_default_sim_call_manager(
        &self, cache: Option<&mut delaying_cache::DelayingPackageManagerCache<'_>>,
        package_name: Option<&str>, user_id: u32,
    ) -> Result<(), DefaultPermissionPolicyError> {
        let Some(package_name) = package_name else { return Ok(()); };
        log::info!("Granting permissions to sim call manager for user:{user_id}");
        if let Some(cache) = cache {
            return self.grant_handler_package(cache, Some(package_name), user_id, false,
                &[PHONE_PERMISSIONS, MICROPHONE_PERMISSIONS]);
        }
        apply_default_permission_packages(&self.owner, self.environment.as_ref(),
            &[package_name.to_owned()], user_id, true, &DefaultPermissionPackagePolicy {
                sets: &[PHONE_PERMISSIONS, MICROPHONE_PERMISSIONS],
                system_fixed: false, whitelist: true, require_system: false,
            })
    }
}

impl PermissionPolicyCarrierDefaultGrantAuthority for NativeDefaultPermissionGrantPolicy {
    fn grant_default_permissions_to_carrier_service_app(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<(), String> {
        // LegacyPermissionManagerService uses Binder.withCleanCallingIdentity around the
        // DefaultPermissionGrantPolicy effect. The process-local PermissionPolicy route retains
        // that same narrow boundary even when entered from a Telephony Binder callback.
        let _identity = BinderCallingIdentity::clear();
        self.apply_dynamic_permissions(
            POLICY_CARRIER_SERVICE_APP,
            &[package_name.to_owned()],
            user_id,
            true,
        )
        .map_err(|error| error.to_string())
    }
}

#[derive(Debug)]
enum DefaultPermissionPolicyError {
    InvalidArgument(String),
    Authority(String),
    Permission(PermissionOwnerError),
    Binder(Status),
}

impl std::fmt::Display for DefaultPermissionPolicyError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidArgument(message) | Self::Authority(message) => formatter.write_str(message),
            Self::Permission(error) => std::fmt::Display::fmt(error, formatter),
            Self::Binder(error) => std::fmt::Display::fmt(error, formatter),
        }
    }
}

impl std::error::Error for DefaultPermissionPolicyError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Permission(error) => Some(error),
            Self::Binder(error) => Some(error),
            _ => None,
        }
    }
}

// PackageInfo flags and PMS internal signing are different inputs in AOSP. Keep the original
// short circuits and consult the same delayed metadata cache only for startup callers.
fn is_sys_component_or_persistent_platform_priv_app(
    environment: &dyn LegacyPermissionEnvironment, name: &str,
    facts: &crate::native_permission_client::DefaultPermissionPackageFacts,
    cache: Option<&mut delaying_cache::DelayingPackageManagerCache<'_>>,
) -> Result<bool, DefaultPermissionPolicyError> {
    if facts.app_id < FIRST_APPLICATION_UID { return Ok(true); }
    if !facts.privileged { return Ok(false); }
    let disabled_name = environment.default_permission_disabled_system_package_name(name)
        .map_err(DefaultPermissionPolicyError::Authority)?;
    let disabled_persistent = match cache {
        Some(cache) => cache.system_package_info(disabled_name.as_deref())?
            .map(|package| package.borrow().facts.persistent),
        None => match disabled_name {
            Some(name) => environment.default_permission_package_facts(&name)
                .map_err(DefaultPermissionPolicyError::Binder)?
                .filter(|(_, package)| package.system).map(|(_, package)| package.persistent),
            None => None,
        },
    };
    if !disabled_persistent.unwrap_or(facts.persistent) { return Ok(false); }
    environment.default_permission_is_platform_signed(name)
        .map_err(DefaultPermissionPolicyError::Authority)
}

fn apply_default_permission_policy(
    owner: &PermissionManagerOwner,
    environment: &dyn LegacyPermissionEnvironment,
    policy_kind: i32,
    package_names: &[String],
    user_id: u32,
    grant: bool,
) -> Result<(), DefaultPermissionPolicyError> {
    let (sets, system_fixed, whitelist, require_system, grant_allowed, revoke_allowed): (
        &[&[&str]],
        bool,
        bool,
        bool,
        bool,
        bool,
    ) = match policy_kind {
        POLICY_ENABLED_CARRIER_APPS => (
            &[PHONE_PERMISSIONS, LOCATION_PERMISSIONS, SMS_PERMISSIONS],
            false,
            false,
            true,
            true,
            false,
        ),
        POLICY_ENABLED_IMS_SERVICES => (
            &[
                PHONE_PERMISSIONS,
                MICROPHONE_PERMISSIONS,
                LOCATION_PERMISSIONS,
                CAMERA_PERMISSIONS,
                CONTACTS_PERMISSIONS,
            ],
            false,
            false,
            true,
            true,
            false,
        ),
        POLICY_ENABLED_TELEPHONY_DATA_SERVICES => (
            &[PHONE_PERMISSIONS, LOCATION_PERMISSIONS],
            true,
            false,
            true,
            true,
            true,
        ),
        POLICY_ACTIVE_LUI_APP => (
            if grant {
                &[CAMERA_PERMISSIONS, NOTIFICATION_PERMISSIONS]
            } else {
                &[CAMERA_PERMISSIONS]
            },
            true,
            false,
            true,
            true,
            true,
        ),
        POLICY_CARRIER_SERVICE_APP => {
            (&[NOTIFICATION_PERMISSIONS], false, true, false, true, false)
        }
        _ => {
            return Err(DefaultPermissionPolicyError::InvalidArgument(
                format!("unknown policy kind {policy_kind}"),
            ))
        }
    };
    if (grant && !grant_allowed) || (!grant && !revoke_allowed) {
        return Err(DefaultPermissionPolicyError::InvalidArgument(
            format!("policy {policy_kind} does not support grant={grant}"),
        ));
    }
    apply_default_permission_packages(owner, environment, package_names, user_id, grant,
        &DefaultPermissionPackagePolicy { sets, system_fixed, whitelist, require_system })
}

// The original NO_PM_CACHE package helper, shared by Binder dynamic grants and the
// distinct LegacyPermissionManagerInternal SIM entry. No delayed state or caller policy here.
struct DefaultPermissionPackagePolicy<'a> {
    sets: &'a [&'a [&'a str]],
    system_fixed: bool,
    whitelist: bool,
    require_system: bool,
}

fn apply_default_permission_packages(
    owner: &PermissionManagerOwner,
    environment: &dyn LegacyPermissionEnvironment,
    package_names: &[String],
    user_id: u32,
    grant: bool,
    policy: &DefaultPermissionPackagePolicy<'_>,
) -> Result<(), DefaultPermissionPolicyError> {
    let DefaultPermissionPackagePolicy { sets, system_fixed, whitelist, require_system } = *policy;
    // AOSP handles each package completely before advancing to the next package. The same
    // original system-package classification is used for grants and the two revoke entry points.
    for package_name in package_names {
        let Some((canonical_name, mut package)) = environment.default_permission_package_facts(package_name)
            .map_err(DefaultPermissionPolicyError::Binder)? else {
                continue;
            };
        let package_name = &canonical_name;
        if require_system && (!package.system || is_sys_component_or_persistent_platform_priv_app(
            environment, package_name, &package, None)?) {
            continue;
        }
        if package.target_sdk_version < 23 { continue; }
        let had_requested_permissions = !package.requested_permissions.is_empty();
        for permissions in sets {
            let requested = if grant {
                default_grant_requested_permissions(environment, package_name, &mut package,
                    had_requested_permissions)?
            } else {
                package.requested_permissions.clone()
            };
            owner.apply_default_permission_set(
                PermissionCaller { uid: ThreadState::get_calling_uid(), pid: ThreadState::get_calling_pid() },
                std::slice::from_ref(package_name),
                user_id,
                permissions,
                grant,
                system_fixed,
                // Original system-package grant helpers allowlist restricted permissions.
                whitelist || (grant && require_system),
                require_system,
                &requested,
            )
            .map_err(DefaultPermissionPolicyError::Permission)?;
        }
    }
    Ok(())
}

// DefaultPermissionGrantPolicy.grantRuntimePermissions owns this selection. In particular,
// disabled-system name resolution is followed by a NORMAL system PackageInfo query; directly
// borrowing Role's factory-manifest permission list would change the original authority path.
fn default_grant_requested_permissions(
    environment: &dyn LegacyPermissionEnvironment,
    package_name: &str,
    package: &mut crate::native_permission_client::DefaultPermissionPackageFacts,
    had_requested_permissions: bool,
) -> Result<Vec<String>, DefaultPermissionPolicyError> {
    // Java's original array remains non-empty even after all entries were replaced by null.
    // Later groups still perform the normal PackageInfo query in that case.
    if !had_requested_permissions { return Ok(Vec::new()); }
    let (_, current) = environment.default_permission_package_facts(package_name)
        .map_err(DefaultPermissionPolicyError::Binder)?
        .ok_or_else(|| DefaultPermissionPolicyError::Binder(Status::new_exception_str(
            ExceptionCode::NULL_POINTER, Some(format!("Default grant PackageInfo disappeared: {package_name}")))))?;
    // Java mutates the supplied PackageInfo array before removing its null entries. Retaining
    // only survivors preserves that effect for the next permission group on the same package.
    package.requested_permissions.retain(|name| current.requested_permissions.contains(name));
    let requested = &package.requested_permissions;
    if package.updated_system_app {
        if let Some(disabled_name) = environment.default_permission_disabled_system_package_name(package_name)
            .map_err(DefaultPermissionPolicyError::Authority)? {
            if let Some((_, disabled)) = environment.default_permission_package_facts(&disabled_name)
                .map_err(DefaultPermissionPolicyError::Binder)?.filter(|(_, facts)| facts.system) {
                // Original disabled PackageInfo order determines the grant loop; the active
                // request set only filters it. Empty disabled requests grant nothing.
                return Ok(disabled.requested_permissions.into_iter()
                    .filter(|name| requested.contains(name)).collect());
            }
        }
    }
    Ok(requested.clone())
}

impl NativeLegacyPermissionManagerService {
    pub(in crate::native_permission_manager) fn new(
        owner: Arc<PermissionManagerOwner>,
        environment: Arc<dyn LegacyPermissionEnvironment>,
        check_delegate: Arc<PermissionCheckDelegateState>,
        default_grants: Arc<NativeDefaultPermissionGrantPolicy>,
    ) -> Self {
        Self {
            owner,
            environment,
            check_delegate,
            default_grants,
        }
    }

    pub(in crate::native_permission_manager) fn into_binder(self) -> Strong<dyn INativeLegacyPermissionManager> {
        BnNativeLegacyPermissionManager::new_binder(self, BinderFeatures::default())
    }

    fn verify_caller(
        &self,
        package_name: Option<&str>,
        message: Option<&str>,
        pid: i32,
        uid: u32,
    ) -> binder::Result<()> {
        let calling_uid = ThreadState::get_calling_uid();
        let calling_pid = ThreadState::get_calling_pid();
        let mut mismatch = calling_uid % PER_USER_RANGE >= FIRST_APPLICATION_UID
            && (calling_uid != uid || calling_pid != pid);
        if let Some(package_name) = package_name {
            if uid % PER_USER_RANGE >= FIRST_APPLICATION_UID
                && self
                    .environment
                    .package_uid(package_name, uid / PER_USER_RANGE)
                    .map_err(illegal_state)?
                    != Some(uid)
            {
                mismatch = true;
            }
        }
        if mismatch {
            return Err(Status::new_exception_str(
                ExceptionCode::SECURITY,
                Some(format!(
                    "Calling uid {calling_uid}, pid {calling_pid} cannot check {package_name:?} uid={uid}, pid={pid}: {}",
                    message.unwrap_or("")
                )),
            ));
        }
        Ok(())
    }

    fn has_permission(&self, uid: u32, permission_name: &str) -> binder::Result<bool> {
        let (uid, delegated) = self
            .check_delegate
            .delegated_uid_with_identity_clear(uid, permission_name);
        let _identity = delegated.then(BinderCallingIdentity::clear);
        self.owner
            .check_uid_permission(uid, permission_name)
            .map(|result| result == PERMISSION_GRANTED)
            .map_err(|error| illegal_state(error.to_string()))
    }

    fn permission_and_op(
        &self,
        package_name: &str,
        permission: Option<&str>,
        op_name: &str,
        attribution_tag: Option<&str>,
        message: Option<&str>,
        uid: u32,
    ) -> binder::Result<i32> {
        if let Some(permission) = permission {
            if !self.has_permission(uid, permission)? {
                return Ok(crate::native_permission_state::state::PERMISSION_DENIED);
            }
        }
        let mode = self
            .environment
            .note_op(op_name, uid, package_name, attribution_tag, message)
            .map_err(illegal_state)?;
        Ok(if mode == MODE_ALLOWED {
            PERMISSION_GRANTED
        } else {
            MODE_IGNORED
        })
    }

    fn enforce_policy_caller(policy_kind: i32) -> binder::Result<()> {
        let calling_uid = ThreadState::get_calling_uid();
        let app_id = calling_uid % PER_USER_RANGE;
        let allowed = calling_uid == ROOT_UID
            || app_id == SYSTEM_UID
            || (policy_kind != POLICY_CARRIER_SERVICE_APP && app_id == PHONE_UID);
        if allowed {
            Ok(())
        } else {
            Err(Status::new_exception_str(
                ExceptionCode::SECURITY,
                Some(format!(
                    "uid {calling_uid} cannot apply default permission policy {policy_kind}"
                )),
            ))
        }
    }
}

impl Interface for NativeLegacyPermissionManagerService {}

impl INativeLegacyPermissionManager for NativeLegacyPermissionManagerService {
    fn r#checkDeviceIdentifierAccess(
        &self,
        package_name: Option<&str>,
        message: Option<&str>,
        calling_feature_id: Option<&str>,
        pid: i32,
        uid: i32,
    ) -> binder::Result<i32> {
        let _transaction = BinderTransactionContext::capture();
        let uid = parse_uid(uid)?;
        self.verify_caller(package_name, message, pid, uid)?;
        let app_id = uid % PER_USER_RANGE;
        if app_id == ROOT_UID || app_id == SYSTEM_UID {
            return Ok(PERMISSION_GRANTED);
        }
        if self.has_permission(uid, READ_PRIVILEGED_PHONE_STATE)? {
            return Ok(PERMISSION_GRANTED);
        }
        let Some(package_name) = package_name else {
            return Ok(crate::native_permission_state::state::PERMISSION_DENIED);
        };
        let app_op_allowed = {
            // API-34 clears only the AppOps call here; the following DPM check retains the
            // original caller identity.
            let _identity = BinderCallingIdentity::clear();
            self.environment
                .note_op(
                    OP_READ_DEVICE_IDENTIFIERS,
                    uid,
                    package_name,
                    calling_feature_id,
                    message,
                )
                .map_err(illegal_state)?
                == MODE_ALLOWED
        };
        if app_op_allowed
            || self
                .environment
                .has_device_identifier_access(package_name, pid, uid)
                .map_err(illegal_state)?
        {
            Ok(PERMISSION_GRANTED)
        } else {
            Ok(crate::native_permission_state::state::PERMISSION_DENIED)
        }
    }

    fn r#checkPhoneNumberAccess(
        &self,
        package_name: Option<&str>,
        message: Option<&str>,
        calling_feature_id: Option<&str>,
        pid: i32,
        uid: i32,
    ) -> binder::Result<i32> {
        let _transaction = BinderTransactionContext::capture();
        let uid = parse_uid(uid)?;
        self.verify_caller(package_name, message, pid, uid)?;
        if self.has_permission(uid, READ_PRIVILEGED_PHONE_STATE)? {
            return Ok(PERMISSION_GRANTED);
        }
        let Some(package_name) = package_name else {
            return Ok(crate::native_permission_state::state::PERMISSION_DENIED);
        };
        let pre_r = self
            .environment
            .package_target_sdk(package_name, uid / PER_USER_RANGE)
            .map_err(illegal_state)?
            .map_or(false, |target_sdk| target_sdk <= 29);
        let mut legacy_result = crate::native_permission_state::state::PERMISSION_DENIED;
        if pre_r {
            legacy_result = self.permission_and_op(
                package_name,
                Some(READ_PHONE_STATE),
                OP_READ_PHONE_STATE,
                calling_feature_id,
                message,
                uid,
            )?;
            if legacy_result == PERMISSION_GRANTED {
                return Ok(PERMISSION_GRANTED);
            }
        }
        for (permission, op) in [
            (None, OP_WRITE_SMS),
            (Some(READ_PHONE_NUMBERS), OP_READ_PHONE_NUMBERS),
            (Some(READ_SMS), OP_READ_SMS),
        ] {
            if self.permission_and_op(
                package_name,
                permission,
                op,
                calling_feature_id,
                message,
                uid,
            )? == PERMISSION_GRANTED
            {
                return Ok(PERMISSION_GRANTED);
            }
        }
        Ok(legacy_result)
    }

    fn r#applyDefaultPermissionGrant(
        &self,
        policy_kind: i32,
        package_names: &[String],
        user_id: i32,
        grant: bool,
    ) -> binder::Result<()> {
        let _transaction = BinderTransactionContext::capture();
        Self::enforce_policy_caller(policy_kind)?;
        let user_id = parse_user(user_id)?;
        // Every API-34 dynamic default-grant Binder method enters policy under system_server
        // identity after enforcing the original caller above.
        let _identity = BinderCallingIdentity::clear();
        self.default_grants.apply_dynamic_permissions(policy_kind, package_names, user_id, grant)
            .map_err(|error| match error {
                DefaultPermissionPolicyError::InvalidArgument(message) => illegal_argument(message),
                DefaultPermissionPolicyError::Authority(message) => illegal_state(message),
                // Preserve the same exception category as the real PermissionManager call.
                DefaultPermissionPolicyError::Permission(error) => crate::native_permission_manager::manager_service::owner_status(error),
                DefaultPermissionPolicyError::Binder(error) => error,
            })
    }
}

fn parse_uid(uid: i32) -> binder::Result<u32> {
    u32::try_from(uid).map_err(|_| illegal_argument("negative Android UID"))
}

fn parse_user(user_id: i32) -> binder::Result<u32> {
    u32::try_from(user_id).map_err(|_| illegal_argument("negative Android user ID"))
}

fn illegal_argument(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_ARGUMENT, Some(message.into()))
}

fn illegal_state(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(message.into()))
}
