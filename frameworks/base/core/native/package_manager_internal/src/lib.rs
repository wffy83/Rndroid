// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PackageManagerInternal's process-local query facade. No Package state or resource cache.

#[cfg(not(native_framework_libcore))]
extern crate self as native_package_manager_internal_client;
#[cfg(not(native_framework_libcore))]
extern crate native_intent;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_resources_read_abi::{ReadFailure, ResourceReadError};
use crate::native_intent::{Intent, Utf16ComponentName};
#[cfg(native_framework_libcore)]
use crate::native_local_services;
#[cfg(not(native_framework_libcore))]
use native_local_services_client as native_local_services;
use native_local_services::LocalService;
use native_handler_runtime::CallbackFailure;
pub use native_local_services::DuplicateService;
use std::ffi::c_void;
pub use native_context_abi::StatusRef;
pub use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
    NativeApplicationResources::NativeApplicationResources;

const NAME: &str = "android.content.pm.PackageManagerInternal";
/// Borrowed original ExternalSourcesPolicy reference; retains/releases run in its owner image.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ExternalSourcesPolicy {
    /// Original callback allocation, never a Package-owned copy of AppOps state.
    pub context: *const c_void,
    /// Retains one reference.
    pub retain: unsafe extern "C" fn(*const c_void),
    /// Releases one reference.
    pub release: unsafe extern "C" fn(*const c_void),
    /// Null package pointer means null String; all nonnull bytes are borrowed UTF-8.
    pub trusted: unsafe extern "C" fn(*const c_void, *const u8, usize, i32, UidResult, *mut c_void),
}
/// Strong reference to the same AppOps policy, captured by PMS and each snapped Computer.
pub struct ExternalSourcesPolicyRef(ExternalSourcesPolicy);
unsafe impl Send for ExternalSourcesPolicyRef {}
unsafe impl Sync for ExternalSourcesPolicyRef {}
impl ExternalSourcesPolicyRef {
    /// # Safety
    /// The paired callback must be Send + Sync and remain valid across its retain operation.
    pub unsafe fn retain(policy: ExternalSourcesPolicy) -> Self {
        (policy.retain)(policy.context);
        Self(policy)
    }
    /// Calls the original policy without changing Binder identity or substituting a default.
    pub fn trusted_to_install(&self, package: Option<&str>, uid: i32) -> binder::Result<i32> {
        unsafe extern "C" fn receive(output: *mut c_void, value: i32, status: StatusRef) {
            *output.cast::<Option<binder::Result<i32>>>() = Some(status.copy_result().map(|()| value));
        }
        let mut result: Option<binder::Result<i32>> = None;
        unsafe { (self.0.trusted)(self.0.context, package.map_or(std::ptr::null(), str::as_ptr),
            package.map_or(0, str::len), uid, receive, (&mut result as *mut Option<binder::Result<i32>>).cast()); }
        result.expect("paired ExternalSourcesPolicy callback")
    }
}
impl Clone for ExternalSourcesPolicyRef {
    fn clone(&self) -> Self { unsafe { Self::retain(self.0) } }
}
impl Drop for ExternalSourcesPolicyRef {
    fn drop(&mut self) { unsafe { (self.0.release)(self.0.context); } }
}
/// Synchronous error projection used by existing Native Package lifecycle callbacks.
pub type ObserverError = unsafe extern "C" fn(*mut c_void, *const u8, usize);
/// Consumer allocation transferred at entry to getPackageList(observer).
#[repr(C)]
pub struct PackageObserver {
    /// Allocation owned by the consumer image.
    pub context: *mut c_void,
    /// Added (0), changed (1), removed (2), on the original Package dispatch thread.
    pub notify: unsafe extern "C" fn(*mut c_void, u32, *const u8, usize, i32, ObserverError, *mut c_void) -> bool,
    /// Releases in the allocating image, including registration failure before retention.
    pub release: unsafe extern "C" fn(*mut c_void),
}
/// Synchronous nullable ComponentName result; all slices are borrowed for this call only.
pub type ComponentResult = unsafe extern "C" fn(*mut c_void, bool, *const u16, usize, *const u16, usize);
/// Synchronous UID projection, with the original retained exception carrier on failure.
pub type UidResult = unsafe extern "C" fn(*mut c_void, i32, StatusRef);
/// Borrowed nullable UTF-8 string from the Package parser; null differs from empty.
#[repr(C)]
pub struct AttributionString {
    /// Null only for an absent inherited tag.
    pub data: *const u8,
    /// Byte length, including zero for a present empty string.
    pub len: usize,
}
/// One borrowed ParsedAttribution, valid only during the result callback.
#[repr(C)]
pub struct AttributionView {
    /// Validated nonnull tag.
    pub tag: AttributionString,
    /// Original label resource ID.
    pub label: u32,
    /// Ordered nullable inherited tags.
    pub inherited: *const AttributionString,
    /// Number of inherited tags.
    pub inherited_len: usize,
}
/// Package presence is independent of an empty attribution list and query failure.
pub type AttributionsResult = unsafe extern "C" fn(*mut c_void, bool, *const AttributionView, usize, StatusRef);
/// Borrowed PackageList package name, valid during the synchronous result callback.
#[repr(C)]
pub struct PackageNameView {
    /// UTF-8 bytes from the original Package parser.
    pub data: *const u8,
    /// Number of bytes; empty names remain empty rather than null.
    pub len: usize,
}
/// Original Framework ActivityInfo.WindowLayout value. Package constructs this once;
/// ActivityInfo copies in this process retain the same object, while Parcel copies its fields.
#[derive(Clone, Debug)]
pub struct ActivityWindowLayout {
    /// Requested width in pixels, or the original unspecified value.
    pub width: i32,
    /// Requested width as a fraction of the available bounds.
    pub width_fraction: f32,
    /// Requested height in pixels, or the original unspecified value.
    pub height: i32,
    /// Requested height as a fraction of the available bounds.
    pub height_fraction: f32,
    /// Original layout gravity flags.
    pub gravity: i32,
    /// Minimum width in pixels.
    pub min_width: i32,
    /// Minimum height in pixels.
    pub min_height: i32,
    /// Nullable affinity shared by ActivityInfo copies in this process.
    pub window_layout_affinity: Option<String>,
}
impl PartialEq for ActivityWindowLayout {
    fn eq(&self, other: &Self) -> bool {
        self.width == other.width && self.width_fraction.to_bits() == other.width_fraction.to_bits()
            && self.height == other.height
            && self.height_fraction.to_bits() == other.height_fraction.to_bits()
            && self.gravity == other.gravity && self.min_width == other.min_width
            && self.min_height == other.min_height
            && self.window_layout_affinity == other.window_layout_affinity
    }
}
impl Eq for ActivityWindowLayout {}
/// Same WindowLayout allocation through ParsedActivity, aliases, query and ActivityRecord.
/// This is a same-platform Rust lease, never a C/APP view. Field guards never span a callee.
#[derive(Clone, Debug)]
pub struct ActivityWindowLayoutReference(std::sync::Arc<std::sync::Mutex<ActivityWindowLayout>>);
impl ActivityWindowLayoutReference {
    /// Retain the single WindowLayout allocation constructed by Package.
    pub fn new(value: ActivityWindowLayout) -> Self {
        Self(std::sync::Arc::new(std::sync::Mutex::new(value)))
    }
    /// Read fields of the same allocation, releasing its storage guard on return.
    /// The reader must only project fields or independent scalar/tuple values; it must
    /// not enter a callee or return a borrow tied to this private storage guard.
    pub fn values<R>(&self, read: impl FnOnce(&ActivityWindowLayout) -> R) -> R {
        read(&self.0.lock().expect("ActivityInfo WindowLayout field"))
    }
    /// Snapshot only when a consumer needs scalar values or at the original Parcel write.
    pub fn snapshot(&self) -> ActivityWindowLayout {
        self.0.lock().expect("ActivityInfo WindowLayout field").clone()
    }
    /// Read the current affinity from the same WindowLayout object.
    pub fn affinity(&self) -> Option<String> {
        self.0.lock().expect("ActivityInfo WindowLayout field").window_layout_affinity.clone()
    }
    /// Update affinity at the original ActivityRecord assignment point.
    pub fn set_affinity(&self, affinity: Option<String>) {
        self.0.lock().expect("ActivityInfo WindowLayout field").window_layout_affinity = affinity;
    }
}
impl PartialEq for ActivityWindowLayoutReference {
    fn eq(&self, other: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.0, &other.0) || self.snapshot() == other.snapshot()
    }
}
impl Eq for ActivityWindowLayoutReference {}
/// Owned narrow ActivityInfo projection selected by Package's live Computer.
#[derive(Clone)]
pub struct ResolvedActivity {
    /// The same ApplicationInfo created by Package, shallowly retained by ActivityRecord.
    pub application_info: std::sync::Arc<dyn std::any::Any + Send + Sync>,
    /// Component package.
    pub package_name: String,
    /// Fully qualified Activity class.
    pub class_name: String,
    /// Same generated ActivityInfo.splitName, including an actually null base split.
    pub activity_split_name: Option<String>,
    /// Same generated ActivityInfo.attributionTags in original order.
    pub activity_attribution_tags: Vec<String>,
    /// Manifest-inherited process name.
    pub process_name: String,
    /// Per-user ApplicationInfo UID.
    pub uid: i32,
    /// Parsed ActivityInfo flags.
    pub flags: u32,
    /// Selected ApplicationInfo flags from the same Package Computer.
    pub application_flags: u32,
    /// Selected ApplicationInfo private flags from the same Package Computer.
    pub application_private_flags: u32,
    /// Original ApplicationInfo's composed version, from the selected parsed package.
    pub application_long_version_code: i64,
    /// Original ApplicationInfo.compileSdkVersion, including the absent zero value.
    pub application_compile_sdk_version: i32,
    /// Original nullable compile SDK codename, not inferred from targetSdkVersion.
    pub application_compile_sdk_codename: Option<String>,
    /// Original supports-screens required width copied into ApplicationInfo.
    pub application_requires_smallest_width_dp: i32,
    /// Original installed PackageSetting's nullable primary native ABI.
    pub application_primary_cpu_abi: Option<String>,
    /// Original installed PackageSetting's independently nullable secondary ABI.
    pub application_secondary_cpu_abi: Option<String>,
    /// Named CPU_OVERRIDE extension flag, not a fabricated complete privateFlagsExt value.
    pub application_cpu_abi_override: bool,
    /// Same generated ApplicationInfo.scanSourceDir, read by getCodePath().
    pub application_code_path: Option<String>,
    /// ActivityInfo.launchToken; default null, then written by the actual Supervisor
    /// and cleared on this same ActivityInfo by ActivityMetricsLogger.
    pub activity_launch_token: Option<Vec<u16>>,
    /// Component label resource ID before ApplicationInfo fallback.
    pub activity_label_resource_id: u32,
    /// Nullable component nonlocalized label.
    pub activity_non_localized_label: Option<String>,
    /// Application label resource ID used when the component has no label.
    pub application_label_resource_id: u32,
    /// Nullable ApplicationInfo nonlocalized label.
    pub application_non_localized_label: Option<String>,
    /// Application icon resource ID used when the component has no icon.
    pub application_icon_resource_id: u32,
    /// Parsed ActivityInfo.theme; zero selects ApplicationInfo.theme.
    pub activity_theme_resource_id: u32,
    /// Parsed ApplicationInfo.theme; zero selects the Framework default.
    pub application_theme_resource_id: u32,
    /// Parsed ApplicationInfo.targetSdkVersion.
    pub target_sdk_version: i32,
    /// Parsed ActivityInfo.launchMode.
    pub activity_launch_mode: i32,
    /// Parsed ActivityInfo.softInputMode, including alias target inheritance.
    pub activity_soft_input_mode: i32,
    /// Raw ActivityInfo.configChanges from the original manifest parser.
    pub activity_config_changes: i32,
    /// Parsed ActivityInfo.colorMode; aliases do not copy their target's color mode.
    pub activity_color_mode: i32,
    /// Effective ActivityInfo.uiOptions after application or alias inheritance.
    pub activity_ui_options: i32,
    /// Original nullable display category, with alias target inheritance and no default.
    pub activity_required_display_category: Option<String>,
    /// Parsed ActivityInfo.documentLaunchMode.
    pub activity_document_launch_mode: i32,
    /// Parsed ActivityInfo.maxRecents.
    pub activity_max_recents: i32,
    /// Parsed ActivityInfo.persistableMode.
    pub activity_persistable_mode: i32,
    /// Parsed ActivityInfo.screenOrientation.
    pub activity_screen_orientation: i32,
    /// Parsed ActivityInfo.resizeMode.
    pub activity_resize_mode: i32,
    /// Parsed ActivityInfo.lockTaskLaunchMode.
    pub activity_lock_task_launch_mode: i32,
    /// Nullable requested VR component manifest name.
    pub activity_requested_vr_component: Option<String>,
    /// Nullable parsed ActivityInfo.taskAffinity after ApplicationInfo inheritance.
    pub activity_task_affinity: Option<String>,
    /// Nullable alias target activity class; null for an ordinary activity.
    pub activity_target_activity: Option<String>,
    /// Manifest rotation animation hint, or -1 when unspecified.
    pub activity_rotation_animation: i32,
    /// Parsed ActivityInfo.privateFlags.
    pub activity_private_flags: u32,
    /// Component icon resource ID before ApplicationInfo fallback.
    pub activity_icon_resource_id: u32,
    /// Same original nullable ActivityInfo.WindowLayout, including its mutable affinity.
    pub activity_window_layout: Option<ActivityWindowLayoutReference>,
    /// Effective maximum aspect ratio after Package's original metadata pass.
    pub activity_max_aspect_ratio: f32,
    /// Effective minimum aspect ratio after Package's original metadata pass.
    pub activity_min_aspect_ratio: f32,
    /// ParsedActivity's supportsSizeChanges after the original application metadata pass.
    pub activity_supports_size_changes: bool,
    /// Nullable fully qualified parent Activity class.
    pub activity_parent_activity_name: Option<String>,
    /// Nullable Activity permission.
    pub permission: Option<String>,
    /// Original ComponentInfo.exported from the same selected parsed component.
    pub exported: bool,
    /// Effective direct-Boot awareness.
    pub direct_boot_aware: bool,
    /// Same selected Computer generation, not a second AMS-owned Package snapshot.
    pub package_generation: u64,
    /// Original ApplicationInfo resource/path facts from this same Computer.
    pub application_resources: NativeApplicationResources,
}

impl ResolvedActivity {
    /// ActivityInfo.getRealConfigChanged preserves the pre-HONEYCOMB_MR2 compatibility bits.
    pub fn real_config_changes(&self) -> i32 {
        if self.target_sdk_version < 13 { self.activity_config_changes | 0x400 | 0x800 }
        else { self.activity_config_changes }
    }

    /// ActivityInfo.getThemeResource: activity override first, then ApplicationInfo.theme.
    pub fn theme_resource_id(&self) -> u32 {
        if self.activity_theme_resource_id != 0 { self.activity_theme_resource_id }
        else { self.application_theme_resource_id }
    }

    /// ComponentInfo.getIconResource, preserving the activity-first selection.
    pub fn icon_resource_id(&self) -> u32 {
        if self.activity_icon_resource_id != 0 { self.activity_icon_resource_id }
        else { self.application_icon_resource_id }
    }
}
/// Original PackageList.getPackageNames projection, with query failures kept distinct.
pub type PackageNamesResult = unsafe extern "C" fn(*mut c_void, *const PackageNameView, usize, StatusRef);
/// ApplicationInfo fields consumed by Storage's legacy-storage scan, in Package's order.
pub struct InstalledApplication {
    /// Original per-user ApplicationInfo UID; shared-UID rows are not deduplicated.
    pub uid: i32,
    /// Externally visible package name selected by Package generation.
    pub package_name: String,
}
/// Borrowed fields valid only for the synchronous Package result callback.
#[repr(C)]
pub struct InstalledApplicationView {
    /// Original application UID.
    pub uid: i32,
    /// Borrowed original external package name.
    pub package_name: PackageNameView,
}
/// An empty list and a query failure remain distinct; status retains its original cause.
pub type InstalledApplicationsResult = unsafe extern "C" fn(
    *mut c_void, *const InstalledApplicationView, usize, StatusRef);
/// Synchronous PackageState iteration; a nonnull result transfers the original callback
/// failure handle and stops before visiting the next package.
pub type InstalledPackageVisit = unsafe extern "C" fn(*mut c_void, i32, bool) -> *mut c_void;
/// Package query failures use StatusRef; callback failures retain their producer's shared
/// Runtime lease instead of being reconstructed as a Package exception.
pub type InstalledPackageDone = unsafe extern "C" fn(*mut c_void, *mut c_void, StatusRef);
/// Nullable parsed package selected by `getPackage(uid)` from one snapped Computer.
pub type PackageForUidResult = unsafe extern "C" fn(*mut c_void, *const PackageNameView, StatusRef);
/// Borrowed GET_PERMISSIONS fields observed by AppOps. Generation still runs in Package.
#[repr(C)]
pub struct PackagePermissionsView {
    /// PackageInfo's external package name.
    pub name: PackageNameView,
    /// Borrowed requested permission names.
    pub requested: *const PackageNameView,
    /// Number of names.
    pub count: usize,
    /// Distinguishes the original null array from a present array.
    pub present: bool,
}
/// Null view means absent PackageInfo; status reports a query failure independently.
pub type PackagePermissionsResult = unsafe extern "C" fn(*mut c_void, *const PackagePermissionsView, StatusRef);
/// AppOps' consumed PackageInfo fields, without another Package metadata cache.
pub struct PackagePermissions {
    /// External name from the generated PackageInfo.
    pub package_name: String,
    /// Nullable requestedPermissions array.
    pub requested_permissions: Option<Vec<String>>,
}
/// Borrowed fields of one selected PackageStateInternal and its nullable AndroidPackage.
#[repr(C)]
pub struct PackageStateView {
    /// Original app ID, not a composed per-user UID.
    pub app_id: u32,
    /// PackageState.isPrivileged().
    pub privileged: bool,
    /// Selected user's original suspension state.
    pub suspended: bool,
    /// getAndroidPackage() may be null even when the setting exists.
    pub has_package: bool,
    /// Borrowed attribution tags; no second metadata authority or cache.
    pub tags: *const PackageNameView,
    /// Number of tags.
    pub count: usize,
}
/// Null view means missing PackageStateInternal; errors are distinct from absence.
pub type PackageStateResult = unsafe extern "C" fn(*mut c_void, *const PackageStateView, StatusRef);
/// Consumer-owned immutable field projection from one original Computer query.
pub struct PackageStateFields {
    /// Original app ID.
    pub app_id: u32,
    /// Original privileged flag.
    pub privileged: bool,
    /// Original requested-user suspension state.
    pub suspended: bool,
    /// Null means the selected PackageState's AndroidPackage is absent.
    pub attribution_tags: Option<Vec<String>>,
}
/// Immutable declaration data read from the original parsed Package, not another cache.
pub struct ParsedAttribution {
    /// Validated tag.
    pub tag: String,
    /// Original label resource ID.
    pub label: u32,
    /// Original nullable inherited tags, in declaration order.
    pub inherit_from: Vec<Option<String>>,
}
/// Canonical owner-specific interface, extended only as real consumers require operations.
#[repr(C)]
pub struct PackageManagerInternalTable {
    /// Original Computer.getDefaultHomeActivity, on this same PMI and explicit user.
    pub get_default_home_activity: unsafe fn(*mut c_void,i32)->binder::Result<Option<crate::native_intent::ComponentName>>,

    /// Original setter: null is a no-op; nonnull retains the callback before returning.
    pub set_external_sources_policy: unsafe extern "C" fn(*mut c_void, *const ExternalSourcesPolicy,
        unsafe extern "C" fn(*mut c_void, StatusRef), *mut c_void),
    /// Original getPackageList(observer), for a consumer that discards its return value.
    pub observe_packages: unsafe extern "C" fn(*mut c_void, PackageObserver,
        unsafe extern "C" fn(*mut c_void, StatusRef), *mut c_void),
    /// False reports the original resource error through its existing typed C carrier.
    pub system_ui_service_component: unsafe extern "C" fn(*mut c_void, ComponentResult, *mut c_void, *const ReadFailure) -> bool,
    /// Original internal UID query; deliberately omits the public Binder wrapper's checks.
    pub package_uid: unsafe extern "C" fn(*mut c_void, *const u16, usize, i64, i32, UidResult, *mut c_void),
    /// Original `getPackage(uid)`: system-identity shared-UID member selection, null if absent.
    pub package_for_uid: unsafe extern "C" fn(*mut c_void, i32, PackageForUidResult, *mut c_void),
    /// Original `isSameApp`: null name, SDK-sandbox owner and fresh Computer branches stay in PMS.
    pub is_same_app: unsafe extern "C" fn(*mut c_void, *const u16, usize, i32, i32,
        UidResult, *mut c_void),
    /// getPackage(name).getAttributions(), without changing Binder identity or filtering.
    pub package_attributions: unsafe extern "C" fn(*mut c_void, *const u16, usize, AttributionsResult, *mut c_void),
    /// getPackageList(null).getPackageNames(), retaining the selected Computer's order.
    pub package_names: unsafe extern "C" fn(*mut c_void, PackageNamesResult, *mut c_void),
    /// getPackageInfo(GET_PERMISSIONS), retaining explicit filter UID and target user.
    pub package_permissions: unsafe extern "C" fn(*mut c_void, *const u8, usize, i32, i32,
        PackagePermissionsResult, *mut c_void),
    /// getPackageStateInternal plus consumed immutable Package/user fields from that selection.
    pub package_state: unsafe extern "C" fn(*mut c_void, *const u8, usize, i32,
        PackageStateResult, *mut c_void),
    /// Original filterAppAccess(name, callingUid, userId), including filterUninstalled=true.
    pub filter_app_access: unsafe extern "C" fn(*mut c_void, *const u8, usize, i32, i32,
        UidResult, *mut c_void),
    /// PackageManagerInternalBase.isPackageEphemeral: selected PackageState user instant bit.
    pub is_package_ephemeral: unsafe extern "C" fn(*mut c_void, i32, *const u8, usize,
        UidResult, *mut c_void),
    /// Computer.getInstalledApplications on one snapshot, with explicit filter caller.
    pub installed_applications: unsafe extern "C" fn(*mut c_void, i64, i32, i32,
        InstalledApplicationsResult, *mut c_void),
    /// PackageManagerInternal.forEachInstalledPackage on one snapped Computer, in Settings
    /// ArrayMap valueAt order; the callback executes before the next entry is considered.
    pub for_each_installed_package: unsafe extern "C" fn(*mut c_void, i32, *mut c_void,
        InstalledPackageVisit, InstalledPackageDone, *mut c_void),
    /// Same-platform LocalServices callable, not an APP/C ABI. ActivityInfo retains its
    /// original WindowLayout allocation; the paired Package implementation owns the query.
    pub resolve_intent_exported: unsafe fn(*mut c_void, &Intent, Option<&str>,
        i64, i64, i32, bool, i32, i32) -> binder::Result<Option<ResolvedActivity>>,
    /// PackageManagerInternalBase.getPackageTargetSdkVersion on one unfiltered Computer.
    /// Missing PackageState or parsed AndroidPackage returns CUR_DEVELOPMENT (10000).
    pub package_target_sdk_version: unsafe extern "C" fn(*mut c_void, *const u8, usize,
        UidResult, *mut c_void),
    /// PackageManagerInternalBase delegates to PermissionManagerServiceInternal's live
    /// per-user review marker; a failed Permission query is not a false review result.
    pub is_permissions_review_required: unsafe extern "C" fn(*mut c_void, *const u8, usize,
        i32, UidResult, *mut c_void),
    /// Same-platform NMS/IMMS null-Intent grant on the original Package authority.
    /// The original failure remains a Rust-owned result through the synchronous call.
    /// Nonnull Intent is deliberately not represented by this current consumer contract.
    pub grant_implicit_access_null_intent: unsafe fn(*mut c_void, i32, i32, i32,
        bool, bool) -> Result<(), CallbackFailure>,
    /// Same-platform SuspendPackageHelper query on the original Package snapshot.
    /// This is not the public Binder isPackageSuspendedForUser permission wrapper.
    pub is_package_suspended: unsafe fn(*mut c_void, Option<&[u16]>, i32)
        -> Result<bool, CallbackFailure>,
    /// Original Computer.isUidPrivileged on the current Package snapshot.
    pub is_uid_privileged: unsafe fn(*mut c_void, i32) -> Result<bool, CallbackFailure>,
    /// Original PMS notifyPackageUse on the same owner, through the platform Rust lease.
    pub notify_package_use: unsafe fn(*mut c_void, &str, usize) -> Result<(), CallbackFailure>,
    /// Original Computer.canAccessComponent on a new snapshot, explicit caller/user.
    /// Same-platform Rust owner call; no new C API or visibility authority.
    pub can_access_component: unsafe fn(*mut c_void, i32, &crate::native_intent::ComponentName, i32)
        -> Result<bool, CallbackFailure>,
}
/// Registers the original Package owner in the one shared LocalServices registry.
/// # Safety
/// Context/table must remain paired and thread-safe. Its image must outlive registry leases;
/// release consumes the reference, including on duplicate rejection, without unwinding.
pub unsafe fn publish(context: *mut c_void, table: &'static PackageManagerInternalTable,
    release: unsafe extern "C" fn(*mut c_void)) -> Result<(), DuplicateService> {
    native_local_services::add_service(NAME, context,
        (table as *const PackageManagerInternalTable).cast(), release)
}
/// A retained reference to the original PackageManagerInternalImpl, not a separate authority.
#[derive(Clone)]
pub struct PackageManagerInternal(std::sync::Arc<LocalService>);
impl PackageManagerInternal {
    /// Original internal default Home query, preserving explicit user and caller identity.
    pub fn get_default_home_activity(&self,user:i32)->binder::Result<Option<crate::native_intent::ComponentName>>{
        unsafe{(self.0.table::<PackageManagerInternalTable>().get_default_home_activity)(self.0.context(),user)}
    }

    /// Original Searchables visibility read; does not clear caller identity.
    pub fn can_access_component(&self, calling_uid: i32, component: &crate::native_intent::ComponentName,
        user: i32) -> Result<bool, CallbackFailure> {
        unsafe { (self.0.table::<PackageManagerInternalTable>().can_access_component)(
            self.0.context(),calling_uid,component,user) }
    }
    /// Rust-only projection of the exact LocalServices reference selected by the original
    /// consumer. Only its Package publisher may interpret the context after table validation.
    pub fn original_local_service(&self) -> &LocalService { &self.0 }

    /// Records the original package-use reason without changing calling identity.
    pub fn notify_package_use(&self, package: &str, reason: usize)
        -> Result<(), CallbackFailure> {
        unsafe { (self.0.table::<PackageManagerInternalTable>().notify_package_use)(
            self.0.context(), package, reason) }
    }

    /// Original local query for this nullable UTF-16 package and user, on the retained PMS.
    pub fn is_package_suspended(&self, package: Option<&[u16]>, user: i32)
        -> Result<bool, CallbackFailure> {
        unsafe { (self.0.table::<PackageManagerInternalTable>().is_package_suspended)(
            self.0.context(), package, user) }
    }
    /// Package privilege of the exact UID. Preserves the instant-caller gate.
    pub fn is_uid_privileged(&self, uid: i32) -> Result<bool, CallbackFailure> {
        unsafe { (self.0.table::<PackageManagerInternalTable>().is_uid_privileged)(
            self.0.context(), uid) }
    }

    /// Grants the actual NMS/IMMS visibility through the original PMS local interface.
    /// The source call's Intent argument is null; direct/retention flags remain explicit and
    /// are not inferred from caller identity or substituted by a PackageManager query.
    pub fn grant_implicit_access_null_intent(&self, user_id: i32, recipient_app_id: i32,
        visible_uid: i32, direct: bool, retain_on_update: bool)
        -> Result<(), CallbackFailure> {
        unsafe { (self.0.table::<PackageManagerInternalTable>()
            .grant_implicit_access_null_intent)(self.0.context(), user_id, recipient_app_id,
            visible_uid, direct, retain_on_update) }
    }

    /// ActivityStarter's review check after interception and abort handling.
    pub fn is_permissions_review_required(&self, package: &str, user_id: i32)
        -> Result<bool, CallbackFailure> {
        unsafe extern "C" fn receive(output: *mut c_void, value: i32, status: StatusRef) {
            *output.cast::<Option<Result<bool, CallbackFailure>>>() = Some(
                status.copy_result().map(|()| value != 0)
                    .map_err(native_binder_death::failure::status_to_callback_failure));
        }
        let mut result: Option<Result<bool, CallbackFailure>> = None;
        unsafe { (self.0.table::<PackageManagerInternalTable>()
            .is_permissions_review_required)(self.0.context(), package.as_ptr(),
            package.len(), user_id, receive,
            (&mut result as *mut Option<Result<bool, CallbackFailure>>).cast()); }
        result.expect("paired PackageManagerInternal permissions review reply")
    }
    /// Reads the notification constructor's original PackageManagerInternal LocalService,
    /// independent of Context PackageManager flags or target-user visibility.
    pub fn get_package_target_sdk_version(&self, package: &str) -> Result<i32, CallbackFailure> {
        unsafe extern "C" fn receive(output: *mut c_void, value: i32, status: StatusRef) {
            *output.cast::<Option<Result<i32, CallbackFailure>>>() = Some(
                status.copy_result().map(|()| value)
                    .map_err(native_binder_death::failure::status_to_callback_failure));
        }
        let mut result: Option<Result<i32, CallbackFailure>> = None;
        unsafe { (self.0.table::<PackageManagerInternalTable>().package_target_sdk_version)(
            self.0.context(), package.as_ptr(), package.len(), receive,
            (&mut result as *mut Option<Result<i32, CallbackFailure>>).cast()); }
        result.expect("paired PackageManagerInternal target SDK reply")
    }
    /// Same-platform original LocalServices call. Retains the selected WindowLayout rather
    /// than copying it through a C POD; only a real cross-process Parcel copies that object.
    #[allow(clippy::too_many_arguments)] // Original resolveIntentExported identity/flags.
    pub fn resolve_intent_exported(&self, intent: &Intent, resolved_type: Option<&str>, flags: i64,
        private_flags: i64, user_id: i32, resolve_for_start: bool, filter_calling_uid: i32,
        calling_pid: i32) -> binder::Result<Option<ResolvedActivity>> {
        unsafe { (self.0.table::<PackageManagerInternalTable>().resolve_intent_exported)(
            self.0.context(), intent, resolved_type, flags, private_flags, user_id, resolve_for_start,
            filter_calling_uid, calling_pid) }
    }
    /// Streams original parsed-package appIds and declared shared-user membership for one
    /// user. The selected Computer lives across callbacks without a Package mutation lock.
    pub fn for_each_installed_package<F>(
        &self,
        user_id: i32,
        mut action: F,
    ) -> Result<(), CallbackFailure>
    where
        F: FnMut(i32, bool) -> Result<(), CallbackFailure>,
    {
        unsafe extern "C" fn visit<F>(context: *mut c_void, app_id: i32, shared: bool) -> *mut c_void
        where
            F: FnMut(i32, bool) -> Result<(), CallbackFailure>,
        {
            match (*context.cast::<F>())(app_id, shared) {
                Ok(()) => std::ptr::null_mut(),
                Err(error) => error.into_owned_handle(),
            }
        }
        unsafe extern "C" fn done(
            output: *mut c_void,
            callback_failure: *mut c_void,
            status: StatusRef,
        ) {
            let result = if callback_failure.is_null() {
                status.copy_result().map_err(native_binder_death::failure::status_to_callback_failure)
            } else {
                Err(CallbackFailure::from_owned_handle(callback_failure))
            };
            *output.cast::<Option<Result<(), CallbackFailure>>>() = Some(result);
        }
        let mut result = None;
        unsafe {
            (self.0.table::<PackageManagerInternalTable>().for_each_installed_package)(
                self.0.context(),
                user_id,
                (&mut action as *mut F).cast(),
                visit::<F>,
                done,
                (&mut result as *mut Option<Result<(), CallbackFailure>>).cast(),
            );
        }
        result.expect("paired Package installed-package traversal completion")
    }

    /// Original local installed-applications query, retaining order and per-package rows.
    pub fn installed_applications(&self, flags: i64, user_id: i32, calling_uid: i32)
        -> binder::Result<Vec<InstalledApplication>> {
        type Slot = Option<binder::Result<Vec<InstalledApplication>>>;
        unsafe extern "C" fn receive(output: *mut c_void, rows: *const InstalledApplicationView,
            count: usize, status: StatusRef) {
            *output.cast::<Slot>() = Some(status.copy_result().map(|()| {
                let rows = if count == 0 { &[] } else { std::slice::from_raw_parts(rows, count) };
                rows.iter().map(|row| InstalledApplication {
                    uid: row.uid,
                    package_name: std::str::from_utf8(std::slice::from_raw_parts(
                        row.package_name.data, row.package_name.len))
                        .expect("Package parser UTF-8").to_owned(),
                }).collect()
            }));
        }
        let mut result: Slot = None;
        unsafe { (self.0.table::<PackageManagerInternalTable>().installed_applications)(
            self.0.context(), flags, user_id, calling_uid, receive,
            (&mut result as *mut Slot).cast()); }
        result.expect("paired PackageManagerInternal installed-applications reply")
    }

    /// Checks a claimed package against a calling UID using the original PMS LocalService.
    /// The SDK-sandbox branch reads PMS's constructor-selected final package name; ordinary
    /// callers use a fresh snapped Computer at flags=0 and Java `UserHandle.isSameApp`.
    pub fn is_same_app(&self, package: Option<&str>, calling_uid: i32, user: i32)
        -> binder::Result<bool> {
        let utf16 = package.map(|name| name.to_utf16_vec());
        self.is_same_app_utf16(utf16.as_deref(), calling_uid, user)
    }

    /// Original nullable String units, including non-scalar UTF-16, to the same PMS table.
    pub fn is_same_app_utf16(&self, package: Option<&[u16]>, calling_uid: i32, user: i32)
        -> binder::Result<bool> {
        unsafe extern "C" fn receive(output: *mut c_void, value: i32, status: StatusRef) {
            *output.cast::<Option<binder::Result<bool>>>() =
                Some(status.copy_result().map(|()| value != 0));
        }
        let (name, length) = package.map_or((std::ptr::null(), 0),
            |name| (name.as_ptr(), name.len()));
        let mut result = None;
        unsafe { (self.0.table::<PackageManagerInternalTable>().is_same_app)(
            self.0.context(), name, length, calling_uid, user, receive,
            (&mut result as *mut Option<binder::Result<bool>>).cast(),
        ); }
        result.expect("paired PackageManagerInternal isSameApp reply")
    }
    /// Reads the original per-user PackageState instant bit, including uninstalled user state.
    pub fn is_package_ephemeral(&self, user: i32, name: &str) -> binder::Result<bool> {
        unsafe extern "C" fn receive(output: *mut c_void, value: i32, status: StatusRef) {
            *output.cast::<Option<binder::Result<bool>>>() =
                Some(status.copy_result().map(|()| value != 0));
        }
        let mut result = None;
        unsafe { (self.0.table::<PackageManagerInternalTable>().is_package_ephemeral)(
            self.0.context(), user, name.as_ptr(), name.len(), receive,
            (&mut result as *mut Option<binder::Result<bool>>).cast()); }
        result.expect("paired PackageManagerInternal ephemeral reply")
    }
    /// Runs the original Computer visibility policy with explicit caller and target user.
    pub fn filter_app_access(&self, name: &str, caller: i32, user: i32) -> binder::Result<bool> {
        unsafe extern "C" fn receive(output: *mut c_void, value: i32, status: StatusRef) {
            *output.cast::<Option<binder::Result<bool>>>() = Some(status.copy_result().map(|()| value != 0));
        }
        let mut result: Option<binder::Result<bool>> = None;
        unsafe { (self.0.table::<PackageManagerInternalTable>().filter_app_access)(self.0.context(),
            name.as_ptr(), name.len(), caller, user, receive, (&mut result as *mut Option<binder::Result<bool>>).cast()); }
        result.expect("paired PackageManagerInternal visibility reply")
    }
    /// Selects the original PackageStateInternal at call time, without caller filtering or cache.
    pub fn package_state(&self, name: &str, user: i32) -> binder::Result<Option<PackageStateFields>> {
        type Slot = Option<binder::Result<Option<PackageStateFields>>>;
        unsafe extern "C" fn receive(output: *mut c_void, view: *const PackageStateView, status: StatusRef) {
            *output.cast::<Slot>() = Some(status.copy_result().map(|()| view.as_ref().map(|view| {
                let tags = if view.count == 0 { &[] } else { std::slice::from_raw_parts(view.tags, view.count) };
                PackageStateFields { app_id: view.app_id, privileged: view.privileged,
                    suspended: view.suspended, attribution_tags: view.has_package.then(|| tags.iter().map(|tag|
                        std::str::from_utf8(std::slice::from_raw_parts(tag.data, tag.len))
                            .expect("Package parser UTF-8").to_owned()).collect()) }
            })));
        }
        let mut result: Slot = None;
        unsafe { (self.0.table::<PackageManagerInternalTable>().package_state)(self.0.context(),
            name.as_ptr(), name.len(), user, receive, (&mut result as *mut Slot).cast()); }
        result.expect("paired PackageManagerInternal state reply")
    }
    /// Installs AppOps' original external-source callback; no eager policy query is performed.
    pub fn set_external_sources_policy<F>(&self, callback: F) -> binder::Result<()>
        where F: Fn(Option<&str>, i32) -> binder::Result<i32> + Send + Sync + 'static {
        unsafe extern "C" fn retain<F>(context: *const c_void) { std::sync::Arc::increment_strong_count(context.cast::<F>()); }
        unsafe extern "C" fn release<F>(context: *const c_void) { drop(std::sync::Arc::from_raw(context.cast::<F>())); }
        unsafe extern "C" fn trusted<F: Fn(Option<&str>, i32) -> binder::Result<i32>>(
            context: *const c_void, name: *const u8, len: usize, uid: i32, receive: UidResult, output: *mut c_void) {
            let name = if name.is_null() { None } else {
                Some(std::str::from_utf8(std::slice::from_raw_parts(name, len)).expect("paired policy UTF-8"))
            };
            match (*context.cast::<F>())(name, uid) {
                Ok(value) => receive(output, value, StatusRef::OK),
                Err(error) => receive(output, 0, StatusRef::borrow(&error)),
            }
        }
        unsafe extern "C" fn receive(output: *mut c_void, status: StatusRef) {
            *output.cast::<Option<binder::Result<()>>>() = Some(status.copy_result());
        }
        let callback = std::sync::Arc::new(callback);
        let policy = ExternalSourcesPolicy { context: std::sync::Arc::as_ptr(&callback).cast(),
            retain: retain::<F>, release: release::<F>, trusted: trusted::<F> };
        let mut result: Option<binder::Result<()>> = None;
        unsafe { (self.0.table::<PackageManagerInternalTable>().set_external_sources_policy)(self.0.context(),
            &policy, receive, (&mut result as *mut Option<binder::Result<()>>).cast()); }
        result.expect("paired ExternalSourcesPolicy setter")
    }
    /// Registers a PackageList wrapper in PMS. Discarding the return does not close it.
    pub fn observe_packages<F>(&self, observer: F) -> binder::Result<()>
        where F: Fn(u32, &str, i32) -> Result<(), String> + Send + Sync + 'static {
        unsafe extern "C" fn notify<F: Fn(u32, &str, i32) -> Result<(), String>>(
            context: *mut c_void, event: u32, name: *const u8, len: usize, uid: i32,
            report: ObserverError, output: *mut c_void) -> bool {
            let bytes = if len == 0 { &[] } else { std::slice::from_raw_parts(name, len) };
            let name = std::str::from_utf8(bytes).expect("paired Package name UTF-8");
            match (*context.cast::<F>())(event, name, uid) {
                Ok(()) => true,
                Err(error) => { report(output, error.as_ptr(), error.len()); false }
            }
        }
        unsafe extern "C" fn release<F>(context: *mut c_void) { drop(Box::from_raw(context.cast::<F>())); }
        unsafe extern "C" fn receive(output: *mut c_void, status: StatusRef) {
            *output.cast::<Option<binder::Result<()>>>() = Some(status.copy_result());
        }
        let observer = PackageObserver { context: Box::into_raw(Box::new(observer)).cast(),
            notify: notify::<F>, release: release::<F> };
        let mut result: Option<binder::Result<()>> = None;
        unsafe { (self.0.table::<PackageManagerInternalTable>().observe_packages)(self.0.context(),
            observer, receive, (&mut result as *mut Option<binder::Result<()>>).cast()); }
        result.expect("paired Package observer registration callback")
    }
    /// Original nullable LocalServices lookup; no Binder lookup or readiness gate.
    pub fn get() -> Option<Self> { LocalService::get(NAME).map(|service| Self(std::sync::Arc::new(service))) }
    /// Original GET_PERMISSIONS query for PackageList names; does not clear Binder identity.
    pub fn package_permissions(&self, name: &str, filter_uid: i32, user: i32)
        -> binder::Result<Option<PackagePermissions>> {
        type Slot = Option<binder::Result<Option<PackagePermissions>>>;
        unsafe extern "C" fn receive(output: *mut c_void, view: *const PackagePermissionsView, status: StatusRef) {
            unsafe fn copy(name: &PackageNameView) -> String {
                let bytes = if name.len == 0 { &[] } else { std::slice::from_raw_parts(name.data, name.len) };
                std::str::from_utf8(bytes).expect("paired Package name UTF-8").to_owned()
            }
            *output.cast::<Slot>() = Some(status.copy_result().map(|()| {
                if view.is_null() { return None; }
                let view = &*view;
                let requested = if view.count == 0 { &[] } else {
                    std::slice::from_raw_parts(view.requested, view.count)
                };
                Some(PackagePermissions { package_name: copy(&view.name),
                    requested_permissions: view.present.then(|| requested.iter().map(|name| copy(name)).collect()) })
            }));
        }
        let mut result: Slot = None;
        unsafe { (self.0.table::<PackageManagerInternalTable>().package_permissions)(self.0.context(),
            name.as_ptr(), name.len(), filter_uid, user, receive, (&mut result as *mut Slot).cast()); }
        result.expect("paired PackageManagerInternal PackageInfo callback")
    }
    /// Original no-observer PackageList query. This is not installed-package metadata enumeration.
    pub fn package_names(&self) -> binder::Result<Vec<String>> {
        unsafe extern "C" fn receive(output: *mut c_void, names: *const PackageNameView,
            count: usize, status: StatusRef) {
            let result = status.copy_result().map(|()| {
                let names = if count == 0 { &[] } else { std::slice::from_raw_parts(names, count) };
                names.iter().map(|name| {
                    let bytes = if name.len == 0 { &[] } else {
                        std::slice::from_raw_parts(name.data, name.len)
                    };
                    std::str::from_utf8(bytes).expect("paired Package name UTF-8").to_owned()
                }).collect()
            });
            *output.cast::<Option<binder::Result<Vec<String>>>>() = Some(result);
        }
        let mut result: Option<binder::Result<Vec<String>>> = None;
        unsafe { (self.0.table::<PackageManagerInternalTable>().package_names)(self.0.context(),
            receive, (&mut result as *mut Option<binder::Result<Vec<String>>>).cast()); }
        result.expect("paired PackageManagerInternal PackageList callback")
    }
    /// Reads declarations from the same Computer selected by getPackage, preserving null package.
    pub fn package_attributions(&self, package: &[u16]) -> binder::Result<Option<Vec<ParsedAttribution>>> {
        type ResultSlot = Option<binder::Result<Option<Vec<ParsedAttribution>>>>;
        unsafe extern "C" fn receive(output: *mut c_void, present: bool,
            values: *const AttributionView, count: usize, status: StatusRef) {
            unsafe fn string(value: &AttributionString) -> String {
                let bytes = if value.len == 0 { &[] } else {
                    std::slice::from_raw_parts(value.data, value.len)
                };
                std::str::from_utf8(bytes).expect("paired Package parser UTF-8").to_owned()
            }
            let result = status.copy_result().map(|()| {
                if !present { return None; }
                let values = if count == 0 { &[] } else { std::slice::from_raw_parts(values, count) };
                Some(values.iter().map(|value| {
                    let inherited = if value.inherited_len == 0 { &[] } else {
                        std::slice::from_raw_parts(value.inherited, value.inherited_len)
                    };
                    ParsedAttribution { tag: string(&value.tag), label: value.label,
                        inherit_from: inherited.iter().map(|tag| {
                            if tag.data.is_null() { None } else { Some(string(tag)) }
                        }).collect() }
                }).collect())
            });
            *output.cast::<ResultSlot>() = Some(result);
        }
        let mut result: ResultSlot = None;
        unsafe { (self.0.table::<PackageManagerInternalTable>().package_attributions)(
            self.0.context(), package.as_ptr(), package.len(), receive,
            (&mut result as *mut ResultSlot).cast()); }
        result.expect("paired PackageManagerInternal attribution callback")
    }
    /// Original internal SYSTEM_UID filtering, not Binder's current calling UID.
    pub fn package_uid(&self, package: &[u16], flags: i64, user: i32) -> binder::Result<i32> {
        unsafe extern "C" fn receive(context: *mut c_void, uid: i32, status: StatusRef) {
            *context.cast::<Option<binder::Result<i32>>>() = Some(status.copy_result().map(|()| uid));
        }
        let mut result: Option<binder::Result<i32>> = None;
        unsafe { (self.0.table::<PackageManagerInternalTable>().package_uid)(
            self.0.context(), package.as_ptr(), package.len(), flags, user, receive,
            (&mut result as *mut Option<binder::Result<i32>>).cast()); }
        result.expect("paired PackageManagerInternal UID callback")
    }
    /// Returns the nullable first parsed package chosen by `getPackage(uid)` on one Computer.
    pub fn package_for_uid(&self, uid: i32) -> binder::Result<Option<String>> {
        type Slot = Option<binder::Result<Option<String>>>;
        unsafe extern "C" fn receive(output: *mut c_void, name: *const PackageNameView,
            status: StatusRef) {
            *output.cast::<Slot>() = Some(status.copy_result().map(|()| {
                name.as_ref().map(|name| {
                    let bytes = if name.len == 0 { &[] } else {
                        std::slice::from_raw_parts(name.data, name.len)
                    };
                    std::str::from_utf8(bytes).expect("paired Package name UTF-8").to_owned()
                })
            }));
        }
        let mut result: Slot = None;
        unsafe { (self.0.table::<PackageManagerInternalTable>().package_for_uid)(
            self.0.context(), uid, receive, (&mut result as *mut Slot).cast()); }
        result.expect("paired PackageManagerInternal getPackage(uid) callback")
    }
    /// Original nullable ComponentName result; malformed flattened resources remain null.
    pub fn system_ui_service_component(&self) -> Result<Option<Utf16ComponentName>, ResourceReadError> {
        unsafe extern "C" fn receive(output: *mut c_void, present: bool,
            package: *const u16, package_len: usize, class: *const u16, class_len: usize) {
            unsafe fn copy(data: *const u16, count: usize) -> Vec<u16> {
                if count == 0 { Vec::new() } else { std::slice::from_raw_parts(data, count).to_vec() }
            }
            *output.cast::<Option<Option<Utf16ComponentName>>>() = Some(if present {
                Some(Utf16ComponentName::from_utf16(copy(package, package_len), copy(class, class_len)))
            } else { None });
        }
        let mut result: Option<Option<Utf16ComponentName>> = None;
        let mut failure = None;
        let success = unsafe { (self.0.table::<PackageManagerInternalTable>().system_ui_service_component)(
            self.0.context(), receive, (&mut result as *mut Option<Option<Utf16ComponentName>>).cast(),
            &ReadFailure::receiver(&mut failure)) };
        if success { Ok(result.expect("paired PackageManagerInternal result callback")) }
        else { Err(failure.expect("paired PackageManagerInternal resource failure")) }
    }
}
