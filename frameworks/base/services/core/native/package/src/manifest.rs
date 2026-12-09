// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android package-manifest facts needed by Package visibility and component consumers.
//!
//! Compiled binary XML is decoded by the existing `androidfw` implementation through an
//! owner-local C ABI. Rust retains the Package semantics and immutable state; this is not a Java
//! PackageParser compatibility object graph.

#[cfg(target_os = "android")]
use native_framework::native_package_manager_internal_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::settings::PackageSettingsRegistry;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use base64::Engine as _;
use native_framework::native_intent::validate_advanced_glob;
pub use native_framework::native_intent::{ComponentKind, DataAuthority, DataPattern, IntentFilter, PatternKind};
use openssl::pkey::{Id as PublicKeyId, PKey};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::ffi::{c_char, c_void, CStr, CString};
use std::fmt;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::slice;
use std::sync::Arc;

const ANDROID_NAMESPACE: &str = "http://schemas.android.com/apk/res/android";
const TYPE_NULL: u32 = 0x00;
const TYPE_STRING: u32 = 0x03;
const TYPE_FLOAT: u32 = 0x04;
const TYPE_FIRST_INT: u32 = 0x10;
const TYPE_INT_BOOLEAN: u32 = 0x12;
const TYPE_LAST_INT: u32 = 0x1f;

/// The actual parsed Framework Property object on the device. Property has no Java
/// value-equality override; cloning a parsed package retains the same immutable object.
#[cfg(target_os = "android")]
#[derive(Clone, Debug)]
pub struct ManifestApplicationProperty(pub std::sync::Arc<
    native_framework::native_package_manager_property::Property>);
#[cfg(target_os = "android")]
impl PartialEq for ManifestApplicationProperty {
    fn eq(&self, other: &Self) -> bool { std::sync::Arc::ptr_eq(&self.0, &other.0) }
}
#[cfg(target_os = "android")]
impl Eq for ManifestApplicationProperty {}
/// Host parser samples retain their existing decoded-value projection; no host
/// Property object is published to a device consumer.
#[cfg(not(target_os = "android"))]
pub type ManifestApplicationProperty = ManifestMetaDataValue;

mod activity_input_indices {
    include!(concat!(env!("OUT_DIR"), "/package_activity_input_indices.rs"));
}

type DefaultAppRecentsLimit = fn() -> Result<i32, String>;

#[cfg(target_os = "android")]
fn platform_default_app_recents_limit() -> Result<i32, String> {
    native_framework::get_default_app_recents_limit_static()
}

#[cfg(not(target_os = "android"))]
fn platform_default_app_recents_limit() -> Result<i32, String> {
    Err("host manifest scan with an Activity requires an explicit recents-limit fixture".into())
}

#[repr(C)]
struct NativeAttribute {
    namespace_uri: *const c_char,
    name: *const c_char,
    string_value: *const c_char,
    data_type: u32,
    data: u32,
    reference_id: u32,
    resolved: bool,
    was_reference: bool,
    string_array_values: *const *const c_char,
    string_array_value_count: usize,
    string_array_resolved: bool,
    asset_cookie: i32,
    resolved_resource_id: u32,
}

type NativeCallback =
    unsafe extern "C" fn(*mut c_void, i32, *const c_char, *const NativeAttribute, usize) -> bool;

extern "C" {
    fn native_package_decode_manifest(
        framework_res_apk: *const c_char,
        system_apks: *const *const c_void,
        system_apk_count: usize,
        resources_sdk: i32,
        base_apk: *const c_char,
        manifest_apk: *const c_char,
        callback: NativeCallback,
        context: *mut c_void,
        error_buffer: *mut c_char,
        error_buffer_size: usize,
    ) -> i32;
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum AttributeValue {
    String(String),
    Integer(u32),
    Null,
    Unresolved,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Attribute {
    namespace_uri: String,
    name: String,
    value: AttributeValue,
    data_type: u32,
    data: u32,
    asset_cookie: i32,
    resolved_resource_id: u32,
    was_reference: bool,
    reference_id: u32,
    string_array: Option<Vec<String>>,
}

// Framework WindowLayout is a value object, not Package authority. ParsedActivity and
// its alias retain the same allocation through local ActivityInfo copies.
pub use native_package_manager_internal_client::{
    ActivityWindowLayout as ManifestWindowLayout,
    ActivityWindowLayoutReference as SharedManifestWindowLayout,
};

/// Presentation resources declared by a package item. Zero means no resource.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ManifestPresentationResources {
    pub round_icon: u32,
    pub banner: u32,
    pub logo: u32,
    pub description: u32,
}

/// Additional manifest values used by PackageInfoUtils to generate ApplicationInfo.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ManifestApplicationInfo {
    pub presentation: ManifestPresentationResources,
    pub manage_space_activity_name: Option<String>,
    pub class_loader_name: Option<String>,
    pub split_class_loader_names: BTreeMap<String, String>,
    pub target_sandbox_version: Option<i32>,
    pub zygote_preload_name: Option<String>,
    pub request_raw_external_storage_access: Option<bool>,
    pub locale_config_resource_id: u32,
    pub request_foreground_service_exemption: bool,
    pub attributions_user_visible: bool,
    pub known_activity_embedding_certs: Vec<String>,
}

/// One exported-capable package component.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ManifestComponent {
    /// Component class.
    pub kind: ComponentKind,
    /// Fully-qualified component class name after Android class-name expansion.
    pub class_name: String,
    /// Effective Android process name after application-default inheritance and `:` expansion.
    pub process_name: Arc<str>,
    /// Manifest component enabled value before per-user overrides.
    pub enabled: bool,
    /// Effective direct-Boot awareness after application-default inheritance.
    pub direct_boot_aware: bool,
    /// `ActivityInfo`/`ServiceInfo`/`ProviderInfo` flags consumed by component clients.
    pub flags: u32,
    /// Parsed ActivityInfo.theme; zero selects ApplicationInfo.theme or Framework fallback.
    pub activity_theme_resource_id: u32,
    /// Parsed ActivityInfo.launchMode; ActivityInfo.LAUNCH_MULTIPLE is zero.
    pub activity_launch_mode: i32,
    /// Parsed ActivityInfo.softInputMode; aliases retain their target's value.
    pub activity_soft_input_mode: i32,
    /// Parsed ActivityInfo.configChanges, including recreateOnConfigChanges compatibility.
    pub activity_config_changes: i32,
    /// Parsed ActivityInfo.colorMode; aliases retain COLOR_MODE_DEFAULT.
    pub activity_color_mode: i32,
    /// Parsed ActivityInfo.uiOptions after application inheritance or alias target copy.
    pub activity_ui_options: i32,
    /// Original nullable ActivityInfo.requiredDisplayCategory; aliases inherit the target.
    pub activity_required_display_category: Option<String>,
    /// Parsed ActivityInfo.documentLaunchMode; aliases retain their original zero default.
    pub activity_document_launch_mode: i32,
    /// Parsed ActivityInfo.maxRecents after the eager Framework static default getter.
    pub activity_max_recents: i32,
    /// Parsed ActivityInfo.persistableMode; aliases retain their original zero default.
    pub activity_persistable_mode: i32,
    /// Parsed ActivityInfo.screenOrientation; UNSPECIFIED is -1.
    pub activity_screen_orientation: i32,
    /// Parsed ActivityInfo.resizeMode, including the target-SDK and orientation fallback.
    pub activity_resize_mode: i32,
    /// Parsed ActivityInfo.lockTaskLaunchMode.
    pub activity_lock_task_launch_mode: i32,
    /// Nullable ActivityInfo.requestedVrComponent, still in manifest component-name form.
    pub activity_requested_vr_component: Option<String>,
    /// Parsed ActivityInfo.taskAffinity after ApplicationInfo inheritance; empty is null.
    pub activity_task_affinity: Option<String>,
    /// Alias target, or null for an ordinary activity.
    pub activity_target_activity: Option<String>,
    /// ActivityInfo.rotationAnimation, with the framework's unspecified value -1.
    pub activity_rotation_animation: i32,
    /// ActivityInfo.privateFlags consumed by the ActivityRecord constructor.
    pub activity_private_flags: u32,
    /// ActivityInfo.icon before ApplicationInfo fallback.
    pub activity_icon_resource_id: u32,
    /// Original nullable complete layout, not an affinity-only surrogate.
    pub activity_window_layout: Option<SharedManifestWindowLayout>,
    /// ParsedActivity's exact scalar aspect values after the original application suffix.
    pub activity_max_aspect_ratio_bits: u32,
    /// Parsed minimum aspect ratio stored without changing its IEEE-754 bits.
    pub activity_min_aspect_ratio_bits: u32,
    /// ParsedActivity supportsSizeChanges; only the original metadata suffix can set it.
    pub activity_supports_size_changes: bool,
    /// Nullable expanded parent class consumed by Activity.super.onCreate.
    pub activity_parent_activity_name: Option<String>,
    /// ServiceInfo foreground-service type bits parsed from `android:foregroundServiceType`.
    pub foreground_service_type: u32,
    /// Service declaration presentation; omitted when all four resource IDs are zero.
    pub service_presentation: Option<Box<ManifestPresentationResources>>,
    /// Component access permission after application-default inheritance.
    pub permission: Option<Arc<str>>,
    /// Typed component metadata after Android resource resolution. Duplicate names retain the
    /// last declaration, matching `Bundle.put*` in `ParsedComponentUtils.addMetaData`.
    pub meta_data: ManifestMetaData,
    /// `ParsedComponentImpl.labelRes`, retained until PackageItemInfo.loadLabel asks Resources.
    pub label_resource_id: u32,
    /// `ParsedComponentImpl.nonLocalizedLabel`; distinct from a missing resource label.
    pub non_localized_label: Option<String>,
    /// AOSP's post-parse exported value.
    pub exported: bool,
    /// Whether this component is explicitly exposed to instant applications.
    pub visible_to_instant_apps: bool,
    /// Non-empty provider authorities used only by AppsFilter's `StringTokenizer` semantics.
    /// Provider launch/publication must use `provider`, which also preserves empty segments.
    pub authorities: Box<[String]>,
    /// Provider-only manifest facts. `None` for every other component kind.
    // Provider-only fields must not occupy every Activity/Receiver/Service slot.
    // Parsed views share immutable metadata; an actual owner edit detaches via
    // Arc::make_mut. RegisteredProvider keeps its per-authority syncable state.
    pub provider: Option<Arc<ManifestProvider>>,
    /// Split containing this component, or `None` for the base APK.
    pub split_name: Option<Arc<str>>,
    /// Exact API-34 `android:attributionTags` split order, including leading/intermediate empty
    /// entries and excluding trailing empty entries.
    pub attribution_tags: Box<[String]>,
    /// Valid intent filters. Filters with no action are omitted as PackageParser does.
    pub intent_filters: Arc<[IntentFilter]>,
    /// ParsedIntentInfo's label values, in the exact same retained-filter order.
    pub intent_filter_presentation: Arc<[IntentFilterPresentation]>,
}

/// A value accepted by API-34 `<meta-data>` parsing.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ManifestMetaDataValue {
    /// A resolved string value.
    String(String),
    /// `TypedValue.TYPE_INT_BOOLEAN`.
    Boolean(bool),
    /// Any other `TYPE_FIRST_INT..=TYPE_LAST_INT` value, including colors.
    Integer(i32),
    /// Raw IEEE-754 bits from `TypedValue.TYPE_FLOAT`; bits retain exact equality semantics.
    FloatBits(u32),
    /// A nonzero `android:resource` identifier.
    Resource(u32),
}

/// Immutable metadata for a parsed component, in manifest-map key order.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ManifestMetaData(Option<Arc<[(String, ManifestMetaDataValue)]>>);

impl From<BTreeMap<String, ManifestMetaDataValue>> for ManifestMetaData {
    fn from(entries: BTreeMap<String, ManifestMetaDataValue>) -> Self {
        Self((!entries.is_empty()).then(|| entries.into_iter().collect()))
    }
}

impl ManifestMetaData {
    /// Whether this component declares any retained metadata.
    pub fn is_empty(&self) -> bool { self.0.is_none() }

    /// Looks up the last declaration of this key.
    pub fn get(&self, name: &str) -> Option<&ManifestMetaDataValue> {
        let entries = self.0.as_deref()?;
        let index = entries.binary_search_by(|(key, _)| key.as_str().cmp(name)).ok()?;
        Some(&entries[index].1)
    }

    /// Whether the key survived value parsing and replacement.
    pub fn contains_key(&self, name: &str) -> bool { self.get(name).is_some() }

    /// Iterates the immutable entries in the established lookup order.
    pub fn iter(&self) -> impl Iterator<Item = (&String, &ManifestMetaDataValue)> {
        self.0.as_deref().unwrap_or(&[]).iter().map(|(key, value)| (key, value))
    }
}

/// One provider path permission. Pattern matching delegates to the shared API-34
/// `PatternMatcher` port in `native_intent`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ManifestProviderPathPermission {
    /// API-34 `PathPermission` path matcher. The parser selects advanced-glob, simple-glob,
    /// prefix, suffix, then literal in framework priority order; matching uses Java UTF-16
    /// `PatternMatcher` semantics through the shared `DataPattern` implementation.
    pub pattern: DataPattern,
    /// Resolved path-specific read permission. `None` means neither `readPermission` nor the
    /// common `permission` was supplied; `Some("")` is a legal, observable manifest value and is
    /// deliberately not normalized like a provider-level read permission.
    pub read_permission: Option<String>,
    /// Resolved path-specific write permission. `None` means neither `writePermission` nor the
    /// common `permission` was supplied; `Some("")` remains legal and distinct from absence.
    pub write_permission: Option<String>,
}

impl ManifestProviderPathPermission {
    /// Matches Java UTF-16 code units with literal/prefix/simple-glob/advanced-glob/suffix rules.
    pub fn matches(&self, path: &str) -> bool {
        self.pattern.matches(path)
    }
}

/// Complete immutable `<provider>` declaration before ComponentResolver authority registration.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ManifestProvider {
    /// Exact non-empty manifest attribute. This is never reconstructed from a list.
    pub raw_authority: String,
    /// Exact `String.split(";")` result: leading/intermediate empty entries survive and all
    /// trailing empty entries are discarded. Duplicates remain in declaration order.
    pub authority_segments: Vec<String>,
    /// Provider-wide read permission after API-34 inheritance: explicit `readPermission`, then
    /// provider `permission`, then application permission, with fallback only when the preceding
    /// value is absent. A selected empty string suppresses later fallback and is finally
    /// normalized to `None` by `ParsedProviderImpl.setReadPermission` semantics.
    pub read_permission: Option<String>,
    /// Provider-wide write permission after explicit/provider/application inheritance. As in
    /// API 34, an explicitly selected empty value suppresses further fallback and becomes `None`.
    pub write_permission: Option<String>,
    /// Effective `grantUriPermissions`: the provider attribute, forced true when any valid
    /// `<grant-uri-permission>` child contributes a matcher.
    pub grant_uri_permissions: bool,
    /// API-34 `forceUriPermissions` declaration, independent of ordinary grant-pattern presence.
    pub force_uri_permissions: bool,
    /// Valid `<grant-uri-permission>` matchers in manifest order. Each matcher retains its exact
    /// literal/prefix/simple-glob/advanced-glob/suffix `PatternMatcher` kind and UTF-16 behavior.
    pub uri_permission_patterns: Vec<DataPattern>,
    /// Valid `<path-permission>` entries in manifest order, including independent read/write
    /// permissions and legal empty permission strings.
    pub path_permissions: Vec<ManifestProviderPathPermission>,
    /// API-34 deprecated `multiprocess` declaration copied to `ProviderInfo.multiprocess`.
    pub multiprocess: bool,
    /// `ProviderInfo.initOrder`; `queryContentProviders` applies a stable descending sort.
    pub init_order: i32,
    /// Manifest `syncable` value for the original provider. ComponentResolver uses that object
    /// for declared segment index zero, then creates a non-syncable clone before processing index
    /// one and every later segment, even when an earlier segment lost global first-wins.
    pub syncable: bool,
}

/// One activity intent-filter projection consumed by DomainVerification.
///
/// `IntentFilter` itself is shared framework state and does not retain its parsed
/// `android:autoVerify` declaration. Package preserves that declaration beside the immutable
/// filter so DomainVerification can apply API-34 collector rules without reparsing an APK or
/// inventing a second manifest model.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DomainVerificationManifestIntentFilter {
    /// Manifest `android:autoVerify`, equivalent to `IntentFilter.getAutoVerify()`.
    pub auto_verify: bool,
    /// The resolved activity filter, including action/category/scheme/authority order.
    pub filter: IntentFilter,
}

/// One valid API-34 manifest-root `<package-verifier>` declaration.
///
/// `ApkLiteParseUtils` retains only declarations with a non-empty package name and a Base64
/// X.509 SubjectPublicKeyInfo accepted as RSA, EC, or DSA. Package preserves the normalized DER
/// returned by that public-key parser so install verification can compare it with the installed
/// verifier package's sole signer without carrying a Java `PublicKey` object.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ManifestPackageVerifier {
    /// Verifier package name in manifest declaration order.
    pub package_name: String,
    /// Normalized X.509 SubjectPublicKeyInfo DER.
    pub public_key_der: Vec<u8>,
}

/// Permission declaration facts owned by one installed package.
///
/// These are the fields consumed by Android's Permission registry and PermissionController. They
/// deliberately omit labels and the Java `PermissionInfo` object shape.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ManifestPermissionDefinition {
    /// Fully-qualified permission name after Android's component-name expansion.
    pub name: String,
    /// Manifest permission group. Platform UI policy may replace this with its canonical mapping.
    pub group: Option<String>,
    /// Permission adding background access, accepted only from the platform package.
    pub background_permission: Option<String>,
    /// Complete fixed `PermissionInfo.protectionLevel` value.
    pub protection_level: u32,
    /// Manifest `PermissionInfo.flags` value; the installed bit is registry-derived.
    pub flags: u32,
    /// `android:knownCerts` values after Android resource resolution and parser normalization.
    /// The vector retains accepted declaration/resource-array order.
    pub known_certs: Vec<String>,
    /// Whether this is a normal `<permission>` declaration or a `<permission-tree>` authority.
    pub declaration_kind: ManifestPermissionDeclarationKind,
}

/// The Android manifest element that contributed one permission declaration.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ManifestPermissionDeclarationKind {
    /// A normal `<permission>` definition.
    Permission,
    /// A namespace-owning `<permission-tree>` declaration.
    PermissionTree,
}

/// Android 14 `<processes>/<process>` policy attached to one fully-qualified process name.
///
/// Only `INTERNET` may be denied by `ParsedProcessUtils`; the parser below preserves that
/// restriction instead of turning the manifest element into a general permission override.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ManifestProcessInfo {
    /// Fully-qualified process name after PackageParser's normal name expansion.
    pub name: String,
    /// ParsedProcess.appClassNamesByPackage entry for this manifest's package; null inherits.
    pub application_class_name: Option<String>,
    /// Process-local permissions denied before every normal UID/component permission shortcut.
    pub denied_permissions: BTreeSet<String>,
    /// `ApplicationInfo.GWP_ASAN_*`; `-1` means inherit the application/default policy.
    pub gwp_asan_mode: i32,
    /// `ApplicationInfo.MEMTAG_*`; `-1` means inherit the application/default policy.
    pub memtag_mode: i32,
    /// `ApplicationInfo.ZEROINIT_*`; `-1` means inherit the application/default policy.
    pub native_heap_zero_initialized: i32,
}

/// Package-owned ParsedAttribution data, in manifest declaration order.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ManifestAttribution {
    /// Validated attribution tag.
    pub tag: String,
    /// Original nonzero label resource ID.
    pub label: u32,
    /// Ordered inherited tags; absent android:tag remains null.
    pub inherit_from: Vec<Option<String>>,
}

/// A package's exact, deduplicated visibility query names.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ManifestQueryNames(Vec<Box<str>>);

impl ManifestQueryNames {
    pub(crate) fn insert(&mut self, name: String) {
        if let Err(index) = self.0.binary_search_by(|entry| entry.as_ref().cmp(&name)) {
            self.0.insert(index, name.into_boxed_str());
        }
    }

    pub(crate) fn contains(&self, name: &str) -> bool {
        self.0.binary_search_by(|entry| entry.as_ref().cmp(name)).is_ok()
    }

    pub(crate) fn is_empty(&self) -> bool { self.0.is_empty() }
}

/// Accepted uses-permission declarations in manifest order. Names and flags
/// have matching indices, including for permissions added by compatibility rules.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ManifestRequestedPermissions(Option<Arc<RequestedPermissionDeclarations>>);

#[derive(Clone, Debug, Default, Eq, PartialEq)]
struct RequestedPermissionDeclarations {
    names: Vec<String>,
    flags: Vec<i32>,
}

impl ManifestRequestedPermissions {
    pub fn names(&self) -> &[String] {
        self.0.as_deref().map_or(&[], |value| value.names.as_slice())
    }

    pub fn flags(&self) -> &[i32] {
        self.0.as_deref().map_or(&[], |value| value.flags.as_slice())
    }

    pub fn is_empty(&self) -> bool { self.names().is_empty() }

    pub fn contains(&self, name: &str) -> bool {
        self.names().iter().any(|entry| entry == name)
    }

    pub fn push(&mut self, name: String, flags: i32) {
        let value = Arc::make_mut(self.0.get_or_insert_with(Default::default));
        value.names.push(name);
        value.flags.push(flags);
    }

    fn shrink_to_fit(&mut self) {
        if let Some(value) = self.0.as_mut().and_then(Arc::get_mut) {
            value.names.shrink_to_fit();
            value.flags.shrink_to_fit();
        }
    }
}

/// Complete base-manifest visibility facts plus component facts merged from installed splits.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PackageManifest {
    /// Manifest package name.
    pub package_name: String,
    pub application_info: ManifestApplicationInfo,
    /// ParsedPackage's original false initial value, set only by the system scan policy
    /// after its compressed-artifact lookup. It is not recomputed by an enabled-state query.
    pub is_stub: bool,
    /// Parsed ApplicationInfo.theme, retained for ActivityInfo.getThemeResource.
    pub application_theme_resource_id: u32,
    /// Application uiOptions inherited by activities that omit their own declaration.
    pub application_ui_options: i32,
    /// Manifest application defaults before ParsedActivity's aspect compatibility suffix.
    pub application_max_aspect_ratio_bits: u32,
    /// Application minimum aspect ratio used by the original Activity metadata pass.
    pub application_min_aspect_ratio_bits: u32,
    /// Original ApplicationInfo.privateFlagsExt predictive-back bit producer.
    pub application_enable_on_back_invoked_callback: bool,
    /// Parsed ApplicationInfo label resource, before component fallback.
    pub application_label_resource_id: u32,
    /// Nullable ApplicationInfo nonlocalized label, including an explicit empty literal.
    pub application_non_localized_label: Option<String>,
    /// Parsed ApplicationInfo icon resource, before component fallback.
    pub application_icon_resource_id: u32,
    /// Parsed ApplicationInfo.taskAffinity, inherited by activities without an override.
    pub application_task_affinity: Option<String>,
    /// Manifest-root `coreApp`; Package prepares these system-user data roots synchronously.
    pub core_app: bool,
    /// Original manifest package name before static-library version synthesis.
    pub manifest_package_name: String,
    /// Composed Android long version code (`versionCodeMajor << 32 | versionCode`).
    pub version_code: i64,
    /// Base manifest's original compile SDK integer; absent is zero.
    pub compile_sdk_version: i32,
    /// Base manifest's original nullable compile SDK codename; empty remains present.
    pub compile_sdk_version_codename: Option<String>,
    /// Resolved base-manifest `android:versionName`; absence remains distinct from empty.
    pub version_name: Option<String>,
    /// Exact base manifest `android:installLocation`; `-1` is API-34's absent value.
    pub install_location: i32,
    /// Base APK revision code used to reject same-version content downgrades.
    pub base_revision_code: i32,
    /// Installed split revision codes keyed by exact split name.
    pub split_revision_codes: BTreeMap<String, i32>,
    /// API-34 base `ApkLite.getRequiredSplitTypes()` after comma separation and name validation.
    pub base_required_split_types: BTreeSet<String>,
    /// API-34 base `ApkLite.getSplitTypes()` after comma separation and name validation.
    pub base_split_types: BTreeSet<String>,
    /// Per-split required types keyed in the same exact split-name order as `split_code_paths`.
    pub required_split_types: BTreeMap<String, BTreeSet<String>>,
    /// Per-split provided types keyed in the same exact split-name order as `split_code_paths`.
    pub split_types: BTreeMap<String, BTreeSet<String>>,
    /// Effective `PackageLite.isSplitRequired()`: the base declaration or any required type.
    pub split_required: bool,
    /// Exact base APK selected from a monolithic or clustered code path.
    pub base_apk_path: PathBuf,
    /// Exact split APK paths keyed in PackageLite split-name order.
    pub split_code_paths: BTreeMap<String, PathBuf>,
    /// PackageLite split dependency declarations keyed by exact split name.
    ///
    /// PackageLite sorts split names before constructing its index graph. `is_feature_split`
    /// distinguishes feature splits from configuration splits; feature splits use
    /// `uses_split_name` as their parent (base when absent), while configuration splits use
    /// `config_for_split` as their target (base when absent). The Resources consumer reconstructs
    /// the shifted base-at-index-zero graph from these immutable declarations.
    pub(crate) split_dependency_declarations: Box<[(String, ManifestSplitDependencyDeclaration)]>,
    /// System-image `<restrict-update>` SHA-512 content digest, when declared.
    pub restrict_update_hash: Option<Vec<u8>>,
    /// Minimum platform SDK accepted by the package.
    pub min_sdk_version: i32,
    /// Target SDK used by install policy and compatibility behavior.
    pub target_sdk_version: i32,
    /// Effective application process name; an omitted declaration defaults to the package name.
    pub process_name: String,
    /// Application `<property>` values, distinct from `<meta-data>`. The parsed package
    /// retains the last declaration of each name, including declarations from splits.
    pub application_properties: BTreeMap<String, ManifestApplicationProperty>,
    /// Expanded application android:name, independent of the component factory declaration.
    pub application_class_name: Option<String>,
    /// Expanded application appComponentFactory; resource references are not accepted as names.
    pub app_component_factory: Option<String>,
    /// Deprecated manifest shared-user name, when explicitly requested.
    pub shared_user_id: Option<String>,
    /// SDK ceiling after which a new install leaves its declared shared UID; zero disables it.
    pub shared_user_max_sdk_version: i32,
    /// Whether the package requires `INSTALL_ALLOW_TEST` for a normal install.
    pub test_only: bool,
    /// Valid manifest-root package verifiers in declaration order.
    pub package_verifiers: Vec<ManifestPackageVerifier>,
    /// Whether the application is persistent and therefore not normally updateable.
    pub persistent: bool,
    /// Optional device feature which gates the requested persistent bit.
    pub persistent_when_feature_available: Option<String>,
    /// Manifest debuggable bit written to `packages.list`.
    pub debuggable: bool,
    /// Whether the base application declares executable code; defaults to true.
    pub has_code: bool,
    /// Whether Package/Backup may back up this application's data; defaults to true.
    pub allow_backup: bool,
    /// Whether Backup kills the application after agent restore; meaningful only with an agent.
    pub kill_after_restore: bool,
    /// Whether the backup agent accepts data from a newer application version.
    pub restore_any_version: bool,
    /// Whether an application with a backup agent still requests full-data-only backup.
    pub full_backup_only: bool,
    /// Whether Backup may run while this application is foreground-equivalent.
    pub backup_in_foreground: bool,
    /// Fully-qualified application backup-agent class, when backup is allowed and one is declared.
    pub backup_agent_name: Option<String>,
    /// Whether the application declared a backup agent.
    pub has_backup_agent: bool,
    /// `ApplicationInfo.fullBackupContent`: `-1` disables full backup, zero selects the default
    /// rules, and a positive value is the package resource ID of the declared rules document.
    pub full_backup_content: i32,
    /// Package resource ID of `android:dataExtractionRules`, or zero when it is not declared.
    pub data_extraction_rules_resource_id: u32,
    /// Application default for activity task reparenting.
    pub allow_task_reparenting: bool,
    /// Whether callers may clear this application's user data; defaults to true.
    pub allow_clear_user_data: bool,
    /// Whether failed restore may clear this application's user data; defaults to true.
    pub allow_clear_user_data_on_failed_restore: bool,
    /// Whether the application asks the VM to use safe mode.
    pub vm_safe_mode: bool,
    /// Manifest application enabled value; absence means Android's default `true`.
    pub application_enabled: Option<bool>,
    /// Original AndroidManifestApplication_appCategory, before Settings/fallback processing.
    pub application_category: Option<i32>,
    /// Default permission inherited by components that omit their own permission.
    pub application_permission: Option<String>,
    /// Original application's nullable restricted-account opt-in, not an account policy cache.
    pub restricted_account_type: Option<String>,
    /// Typed `<application><meta-data>` values. Only these supported Bundle scalar/resource
    /// shapes are retained; Package never copies a Java Parcel or Bundle object graph.
    pub application_meta_data: BTreeMap<String, ManifestMetaDataValue>,
    /// Whether the application requests a large heap.
    pub large_heap: bool,
    /// Whether the application supports right-to-left layouts.
    pub supports_rtl: bool,
    /// Whether the package must provide native code for every supported instruction set.
    pub multi_arch: bool,
    /// Whether the package requests its 32-bit ABI on a multi-arch device.
    pub use_32bit_abi: bool,
    /// Whether the installer extracts native libraries; defaults to true.
    pub extract_native_libs: bool,
    /// Deprecated application game declaration.
    pub game: bool,
    /// Explicit hardware-acceleration value; absence uses the target-SDK default.
    pub hardware_accelerated: Option<bool>,
    /// Explicit cleartext-traffic value; absence uses the target-SDK default.
    pub uses_cleartext_traffic: Option<bool>,
    /// ApplicationInfo.networkSecurityConfigRes; zero selects the manifest/default source.
    pub network_security_config_resource_id: u32,
    /// Explicit audio-playback-capture value; absence uses the target-SDK default.
    pub allow_audio_playback_capture: Option<bool>,
    /// Explicit legacy-external-storage request; absence uses the target-SDK default.
    pub request_legacy_external_storage: Option<bool>,
    /// Explicit legacy-storage preservation declaration; absence is semantically distinct from
    /// a false declaration until the consuming owner applies API-level defaults.
    pub preserve_legacy_external_storage: Option<bool>,
    /// Explicit small-screen support; absence uses the target-SDK default.
    pub supports_small_screens: Option<bool>,
    /// Explicit normal-screen support; absence defaults to true.
    pub supports_normal_screens: Option<bool>,
    /// Explicit large-screen support; absence uses the target-SDK default.
    pub supports_large_screens: Option<bool>,
    /// Explicit extra-large-screen support; absence uses the target-SDK default.
    pub supports_xlarge_screens: Option<bool>,
    /// Explicit screen-resize support; absence uses the target-SDK default.
    pub resizeable_for_screens: Option<bool>,
    /// Explicit density support; absence uses the target-SDK default.
    pub supports_screen_densities: Option<bool>,
    /// Original supports-screens required short dimension; absent TypedArray integer is zero.
    pub requires_smallest_width_dp: i32,
    /// Original supports-screens compatible width limit, without clamping at parse time.
    pub compatible_width_limit_dp: i32,
    /// Original supports-screens largest width limit, without clamping at parse time.
    pub largest_width_limit_dp: i32,
    /// Explicit application activity-resize default; absence is target-SDK gated.
    pub resizeable_activity: Option<bool>,
    /// Whether the application disables normal lifecycle state saving.
    pub cant_save_state: bool,
    /// `ApplicationInfo.crossProfile`, declared by `android:crossProfile` on the application.
    ///
    /// DevicePolicy owns the policy decision which consumes this fact; Package only preserves the
    /// parsed `AndroidPackage.isCrossProfile()` value used by that decision.
    pub cross_profile: bool,
    /// Whether application data defaults to device-protected storage.
    pub default_to_device_protected_storage: bool,
    /// Whether every component is direct-boot aware by application default.
    pub direct_boot_aware: bool,
    /// Whether at least one component explicitly declares direct-boot awareness.
    pub partially_direct_boot_aware: bool,
    /// Whether the root manifest requests isolated split loading.
    pub isolated_split_loading: bool,
    /// Whether an activity filter contains VIEW over HTTP or HTTPS.
    pub has_domain_urls: bool,
    /// Activity intent filters together with their parsed `android:autoVerify` declaration.
    /// This is Package manifest data only; verification state remains DomainVerification-owned.
    pub domain_verification_intent_filters: Vec<DomainVerificationManifestIntentFilter>,
    /// Whether the application requests embedded-dex execution.
    pub use_embedded_dex: bool,
    /// Whether this application requests access to non-SDK APIs.
    pub uses_non_sdk_api: bool,
    /// Application default `ApplicationInfo.GWP_ASAN_*` mode.
    pub gwp_asan_mode: i32,
    /// Application default `ApplicationInfo.MEMTAG_*` mode.
    pub memtag_mode: i32,
    /// Application default `ApplicationInfo.ZEROINIT_*` mode.
    pub native_heap_zero_initialized: i32,
    /// Whether application user data is declared fragile.
    pub has_fragile_user_data: bool,
    /// Whether native heap pointer tagging remains allowed; defaults to true.
    pub allow_native_heap_pointer_tagging: bool,
    /// Whether the platform may profile this package.
    pub profileable: bool,
    /// `ApplicationInfo.AUTO_REVOKE_*` policy parsed from `<application>`.
    pub auto_revoke_permissions: i32,
    /// Whether shell may profile this package.
    pub profileable_from_shell: bool,
    /// Whether the package opts out of Package-owned application data storage.
    pub no_app_data_storage: bool,
    /// Requested permissions with their original ParsedUsesPermission flags.
    pub requested_permissions: ManifestRequestedPermissions,
    /// Requests appended by Package parsing rather than declared explicitly by the app.
    pub implicit_permissions: Vec<String>,
    /// Permissions defined by this package.
    pub defined_permissions: BTreeSet<String>,
    /// Original ParsedPackage.getPermissions sequence, including interleaved permission trees
    /// and accepted duplicate declarations. Registry reconciliation and PackageInfo generation
    /// consume this same sequence; a name map cannot represent the original declaration array.
    pub permission_definitions: Vec<ManifestPermissionDefinition>,
    /// Fully-qualified permission groups defined by this package.
    pub defined_permission_groups: BTreeSet<String>,
    /// Permission groups in accepted manifest declaration order. The set above is only a lookup
    /// index and must not be used as a scan-order substitute.
    pub permission_group_order: Vec<String>,
    /// Exact package declarations in `<queries>`.
    pub queries_packages: ManifestQueryNames,
    /// Provider authorities declared in `<queries>`.
    pub queries_providers: ManifestQueryNames,
    /// Query intents after PackageParser validation.
    pub queries_intents: Vec<IntentFilter>,
    /// Protected broadcast actions defined by the package.
    pub protected_broadcasts: BTreeSet<String>,
    /// Dynamic shared-library names defined with `<library>`.
    pub library_names: BTreeSet<String>,
    /// Required dynamic libraries used by the package.
    pub uses_libraries: BTreeSet<String>,
    /// Required dynamic libraries in class-loader search order.
    pub uses_library_order: Vec<String>,
    /// Optional dynamic libraries used by the package.
    pub uses_optional_libraries: BTreeSet<String>,
    /// Optional dynamic libraries in class-loader search order.
    pub uses_optional_library_order: Vec<String>,
    /// Required public native libraries used by target-S+ packages.
    pub uses_native_libraries: BTreeSet<String>,
    /// Required public native libraries in declaration order.
    pub uses_native_library_order: Vec<String>,
    /// Optional public native libraries used by target-S+ packages.
    pub uses_optional_native_libraries: BTreeSet<String>,
    /// Optional public native libraries in declaration order.
    pub uses_optional_native_library_order: Vec<String>,
    /// SDK-library provider name, when this package defines one.
    pub sdk_library_name: Option<String>,
    /// Major version of the SDK library defined by this package.
    pub sdk_library_version_major: i64,
    /// Static shared-library provider name, when this package defines one.
    pub static_shared_library_name: Option<String>,
    /// Long static shared-library version used in the synthetic package name.
    pub static_shared_library_version: i64,
    /// Required SDK-library dependencies, in declaration order.
    pub uses_sdk_libraries: Vec<VersionedLibraryDependency>,
    /// Required static shared-library dependencies, in declaration order.
    pub uses_static_libraries: Vec<VersionedLibraryDependency>,
    /// Activities, receivers, services, and providers from base and split APKs.
    pub components: Vec<ManifestComponent>,
    /// Explicit process policy keyed by fully-qualified process name.
    pub processes: BTreeMap<String, ManifestProcessInfo>,
    /// Manifest force-queryable declaration.
    pub force_queryable: bool,
    /// Whether this APK declares a static shared library.
    pub static_shared_library: bool,
    /// Whether a permission group is declared, which static libraries forbid.
    pub defines_permission_group: bool,
    /// Exact manifest attribution tags after PackageParser combination validation.
    pub attribution_tags: BTreeSet<String>,
    /// Original parsed declarations, including inheritance used by AppOps package updates.
    pub attributions: Vec<ManifestAttribution>,
    /// Whether an attribution is declared, which static libraries forbid.
    pub declares_attribution: bool,
    /// Whether the manifest contains an original-package rename declaration.
    pub has_original_package: bool,
    /// Whether any application/component surface is visible to instant apps.
    pub visible_to_instant_apps: bool,
    /// Overlay target package, when this package is an RRO.
    pub overlay_target: Option<String>,
    /// Overlayable name selected by an RRO.
    pub overlay_target_name: Option<String>,
    /// Legacy category used by OverlayManager when selecting default overlays.
    pub overlay_category: Option<String>,
    /// Legacy static-overlay declaration used only when a partition has no OverlayConfig XML.
    /// `OverlayConfig` turns this into an enabled immutable overlay during its zygote bootstrap.
    pub overlay_is_static: bool,
    /// Legacy static-overlay priority used only when a partition has no OverlayConfig XML.
    pub overlay_priority: i32,
    /// Optional comma-separated required system-property names for this RRO.
    pub overlay_required_system_property_name: Option<String>,
    /// Optional comma-separated required system-property values for this RRO.
    pub overlay_required_system_property_value: Option<String>,
    /// Instrumentation targets; either side becomes mutually visible in AppsFilter.
    pub instrumentation_targets: BTreeSet<String>,
    /// Parsed instrumentation component name to target package, for Computer component visibility.
    pub instrumentation_components: BTreeMap<String, Option<String>>,
}

/// One API-34 PackageLite split dependency declaration.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ManifestSplitDependencyDeclaration {
    /// Whether this split declares `android:isFeatureSplit="true"`.
    pub is_feature_split: bool,
    /// First manifest-level `<uses-split android:name>` value; later declarations are ignored.
    pub uses_split_name: Option<String>,
    /// Manifest-root `configForSplit` target; absence means the base APK.
    pub config_for_split: Option<String>,
}

/// One `<uses-static-library>` or `<uses-sdk-library>` dependency declaration.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct VersionedLibraryDependency {
    /// Shared-library name.
    pub name: String,
    /// Exact static version or SDK major version.
    pub version: i64,
    /// Lowercase SHA-256 certificate digests after removing `:` delimiters.
    pub certificate_digests: Vec<String>,
}

/// Immutable manifest index keyed by PackageManager's active package settings.
#[derive(Clone, Debug, Default)]
pub struct PackageManifestRegistry {
    // Keep the index for unchanged generations and keep the original parsed
    // packages when a write changes just one index entry.
    packages: Arc<BTreeMap<Arc<str>, Arc<PackageManifest>>>,
}

impl PackageManifestRegistry {
    /// Scans every active Package setting and rejects code/manifest identity divergence.
    #[allow(clippy::result_large_err)] // Keep the same owned original LogPrintFailure.
    pub fn scan_settings(
        settings: &PackageSettingsRegistry,
        framework_res_apk: impl AsRef<Path>,
    ) -> Result<Self, ManifestError> {
        let framework_res_apk = framework_res_apk.as_ref();
        let mut registry = Self::default();
        for (name, setting) in settings.packages() {
            let manifest = PackageManifest::scan(setting.code_path(), framework_res_apk)?;
            if manifest.package_name != name {
                return Err(invalid(format!(
                    "settings package {name:?} points to manifest package {:?} at {}",
                    manifest.package_name,
                    setting.code_path()
                )));
            }
            Arc::make_mut(&mut registry.packages).insert(Arc::from(name), Arc::new(manifest));
        }
        Ok(registry)
    }

    /// Inserts one already validated package manifest, replacing no existing package.
    #[allow(clippy::result_large_err)] // Keep the same owned original LogPrintFailure.
    pub fn insert(&mut self, manifest: impl Into<Arc<PackageManifest>>) -> Result<(), ManifestError> {
        let manifest = manifest.into();
        if manifest.package_name.is_empty() {
            return Err(invalid("cannot index an empty manifest package name"));
        }
        let name: Arc<str> = Arc::from(manifest.package_name.as_str());
        if Arc::make_mut(&mut self.packages).insert(Arc::clone(&name), manifest).is_some() {
            return Err(invalid(format!("duplicate manifest package {name:?}")));
        }
        Ok(())
    }

    /// Replaces one active manifest in an unpublished Package install working copy.
    ///
    /// Callers must have completed scan/signing/reconciliation for the same Package setting.
    /// This method performs no persistence or live publication.
    #[allow(clippy::result_large_err)] // Keep the same owned original LogPrintFailure.
    pub fn upsert_reconciled(&mut self, manifest: impl Into<Arc<PackageManifest>>) -> Result<(), ManifestError> {
        let manifest = manifest.into();
        if manifest.package_name.is_empty() {
            return Err(invalid(
                "cannot index an empty reconciled manifest package name",
            ));
        }
        Arc::make_mut(&mut self.packages)
            .insert(Arc::from(manifest.package_name.as_str()), manifest);
        Ok(())
    }

    pub(crate) fn remove(&mut self, package_name: &str) -> Option<Arc<PackageManifest>> {
        if !self.packages.contains_key(package_name) { return None; }
        Arc::make_mut(&mut self.packages).remove(package_name)
    }

    /// Looks up one exact manifest package name.
    pub fn package(&self, name: &str) -> Option<&PackageManifest> {
        self.packages.get(name).map(Arc::as_ref)
    }

    /// Retain the same immutable parsed object in another Package-owned index.
    pub(crate) fn shared_package(&self, name: &str) -> Option<&Arc<PackageManifest>> {
        self.packages.get(name)
    }

    /// Iterates manifests in stable package-name order.
    pub fn packages(&self) -> impl Iterator<Item = (&str, &PackageManifest)> {
        self.packages
            .iter()
            .map(|(name, package)| (name.as_ref(), package.as_ref()))
    }

    /// Number of indexed active manifests.
    pub fn len(&self) -> usize {
        self.packages.len()
    }

    /// Whether no manifests were indexed.
    pub fn is_empty(&self) -> bool {
        self.packages.is_empty()
    }
}

/// Failure to decode or validate an installed package manifest.
#[derive(Debug)]
pub enum ManifestError {
    /// Package path enumeration or metadata failure.
    Io(std::io::Error),
    /// A mature native binary-XML decoder failure.
    Decode(String),
    /// Structurally decoded XML violates PackageParser invariants used by this owner.
    Invalid(String),
    /// Same original Bundle typeWarning output failure, not a parse-error string.
    Original(native_framework::native_log_wtf::LogPrintFailure),
    /// Same original TypedArray/StrictMode/parser failure at this synchronous boundary.
    OriginalCallback(native_framework::native_handler_runtime::CallbackFailure),
}

impl fmt::Display for ManifestError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(formatter, "package manifest I/O: {error}"),
            Self::Decode(message) => write!(formatter, "package manifest decode: {message}"),
            Self::Invalid(message) => write!(formatter, "invalid package manifest: {message}"),
            Self::Original(error) => fmt::Display::fmt(error, formatter),
            Self::OriginalCallback(error) => fmt::Display::fmt(error, formatter),
        }
    }
}

impl std::error::Error for ManifestError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::Original(error) => Some(error),
            Self::OriginalCallback(error) => Some(error),
            Self::Decode(_) | Self::Invalid(_) => None,
        }
    }
}

impl From<std::io::Error> for ManifestError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value)
    }
}

#[derive(Clone, Debug, Default)]
struct DecodedManifest {
    package: PackageManifest,
    split_name: Option<String>,
    split_dependency: ManifestSplitDependencyDeclaration,
}

fn share_component_name(names: &mut HashSet<Arc<str>>, value: &mut Arc<str>) {
    if let Some(retained) = names.get(value.as_ref()) {
        *value = Arc::clone(retained);
    } else {
        names.insert(Arc::clone(value));
    }
}

impl PackageManifest {
    /// Scans one monolithic APK or one installed cluster directory. Split manifests contribute
    /// only application components, matching `ParsingPackageUtils.parseSplitApk`.
    #[allow(clippy::result_large_err)] // Keep the same owned original LogPrintFailure.
    pub fn scan(
        code_path: impl AsRef<Path>,
        framework_res_apk: impl AsRef<Path>,
    ) -> Result<Self, ManifestError> {
        Self::scan_with_recents_limit_source(code_path, framework_res_apk,
            platform_default_app_recents_limit)
    }

    /// Host fixtures supply the original Framework static result explicitly. Production uses
    /// `scan`, which calls the same shared Framework owner once per parsed Activity at getInt's
    /// default-argument position, including when maxRecents is explicitly declared.
    #[allow(clippy::result_large_err)] // Keep the same owned original LogPrintFailure.
    pub fn scan_with_recents_limit_source(
        code_path: impl AsRef<Path>, framework_res_apk: impl AsRef<Path>,
        default_app_recents_limit: fn() -> Result<i32, String>,
    ) -> Result<Self, ManifestError> {
        let parser_metrics = default_manifest_parser_metrics();
        let code_path = code_path.as_ref();
        let framework_res_apk = framework_res_apk.as_ref();
        let metadata = fs::metadata(code_path)?;
        if metadata.is_file() {
            let mut decoded = decode_manifest(framework_res_apk, code_path, code_path,
                None, None, None, None, None, None, default_app_recents_limit, parser_metrics)?;
            if decoded.split_name.is_some() {
                return Err(invalid(format!(
                    "monolithic code path {} contains a split manifest",
                    code_path.display()
                )));
            }
            decoded.package.base_apk_path = code_path.to_owned();
            validate_split_dependency_declarations(&decoded.package)?;
            finalize_package_identity(&mut decoded.package);
            decoded.package.shrink_to_fit();
            return Ok(decoded.package);
        }
        if !metadata.is_dir() {
            return Err(invalid(format!(
                "code path {} is neither APK nor directory",
                code_path.display()
            )));
        }

        let mut apks = fs::read_dir(code_path)?
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .filter(|path| {
                path.extension()
                    .and_then(|extension| extension.to_str())
                    .map(|extension| extension.eq_ignore_ascii_case("apk"))
                    .unwrap_or(false)
            })
            .collect::<Vec<_>>();
        apks.sort();
        if apks.is_empty() {
            return Err(invalid(format!(
                "cluster {} contains no APK",
                code_path.display()
            )));
        }

        let conventional_base = find_conventional_base(code_path, &apks);
        let (base_path, mut base_decoded) = if let Some(base_path) = conventional_base {
            let decoded = decode_manifest(framework_res_apk, &base_path, &base_path,
                None, None, None, None, None, None, default_app_recents_limit, parser_metrics)?;
            if decoded.split_name.is_some() {
                return Err(invalid(format!(
                    "conventional base {} declares a split",
                    base_path.display()
                )));
            }
            (base_path, decoded)
        } else {
            let mut found = None;
            for candidate in &apks {
                let decoded = decode_manifest(framework_res_apk, candidate, candidate,
                    None, None, None, None, None, None, default_app_recents_limit, parser_metrics)?;
                if decoded.split_name.is_none() {
                    if found.is_some() {
                        return Err(invalid(format!(
                            "cluster {} has multiple base manifests",
                            code_path.display()
                        )));
                    }
                    found = Some((candidate.clone(), decoded));
                }
            }
            found.ok_or_else(|| {
                invalid(format!(
                    "cluster {} has no base manifest",
                    code_path.display()
                ))
            })?
        };

        let mut seen_splits = BTreeSet::new();
        let mut split_application_metadata = BTreeMap::new();
        let mut split_dependencies = Vec::with_capacity(apks.len().saturating_sub(1));
        base_decoded.package.base_apk_path = base_path.clone();
        for split_path in apks.iter().filter(|path| *path != &base_path) {
            let mut split = decode_manifest(
                framework_res_apk,
                &base_path,
                split_path,
                Some(base_decoded.package.target_sdk_version),
                Some(&base_decoded.package.process_name),
                Some(base_decoded.package.application_theme_resource_id),
                base_decoded.package.application_task_affinity.as_deref(),
                Some(base_decoded.package.application_ui_options),
                base_decoded.package.hardware_accelerated,
                default_app_recents_limit, parser_metrics,
            )?;
            if split.package.package_name != base_decoded.package.package_name {
                return Err(invalid(format!(
                    "split {} package {:?} does not match base {:?}",
                    split_path.display(),
                    split.package.package_name,
                    base_decoded.package.package_name
                )));
            }
            if split.package.version_code != base_decoded.package.version_code {
                return Err(invalid(format!(
                    "split {} version {} does not match base version {}",
                    split_path.display(),
                    split.package.version_code,
                    base_decoded.package.version_code
                )));
            }
            let split_name = split.split_name.ok_or_else(|| {
                invalid(format!(
                    "cluster {} has a second base manifest {}",
                    code_path.display(),
                    split_path.display()
                ))
            })?;
            if !seen_splits.insert(split_name.clone()) {
                return Err(invalid(format!("duplicate split name {split_name:?}")));
            }
            base_decoded
                .package
                .split_revision_codes
                .insert(split_name.clone(), split.package.base_revision_code);
            base_decoded.package.required_split_types.insert(
                split_name.clone(),
                split.package.base_required_split_types.clone(),
            );
            base_decoded
                .package
                .split_types
                .insert(split_name.clone(), split.package.base_split_types.clone());
            base_decoded.package.split_required |=
                !split.package.base_required_split_types.is_empty();
            if !split.package.application_meta_data.is_empty() {
                split_application_metadata.insert(split_name.clone(),
                    std::mem::take(&mut split.package.application_meta_data));
            }
            base_decoded
                .package
                .split_code_paths
                .insert(split_name.clone(), split_path.clone());
            if let Some(class_loader_name) = &split.package.application_info.class_loader_name {
                base_decoded.package.application_info.split_class_loader_names
                    .insert(split_name.clone(), class_loader_name.clone());
            }
            split_dependencies.push((split_name, split.split_dependency));
            merge_library_dependencies(&mut base_decoded.package, &split.package)?;
            base_decoded.package.application_properties.extend(split.package.application_properties);
            base_decoded
                .package
                .components
                .extend(split.package.components);
            base_decoded.package.visible_to_instant_apps |= split.package.visible_to_instant_apps;
            base_decoded.package.partially_direct_boot_aware |=
                split.package.partially_direct_boot_aware;
            base_decoded.package.has_domain_urls |= split.package.has_domain_urls;
            base_decoded
                .package
                .domain_verification_intent_filters
                .extend(split.package.domain_verification_intent_filters);
        }
        // PackageLite visits splits in split-name order. A later split's
        // parseMetaData updates the same application Bundle.
        for (_, metadata) in split_application_metadata {
            base_decoded.package.application_meta_data.extend(metadata);
        }
        // Duplicate names were rejected during parsing. Retain the former map's
        // String order, which determines the first reported invalid dependency.
        split_dependencies.sort_unstable_by(|(left, _), (right, _)| left.cmp(right));
        base_decoded.package.split_dependency_declarations = split_dependencies.into_boxed_slice();
        validate_split_dependency_declarations(&base_decoded.package)?;
        finalize_package_identity(&mut base_decoded.package);
        base_decoded.package.shrink_to_fit();
        Ok(base_decoded.package)
    }

    /// Visits the unique split names in Java String comparison order.
    pub(crate) fn split_code_paths_in_java_order(&self) -> Vec<(&String, &PathBuf)> {
        let mut splits: Vec<_> = self.split_code_paths.iter().collect();
        splits.sort_unstable_by(|(left, _), (right, _)| left.encode_utf16().cmp(right.encode_utf16()));
        splits
    }

    pub(crate) fn split_dependency(&self, name: &str) -> Option<&ManifestSplitDependencyDeclaration> {
        let dependencies = &self.split_dependency_declarations;
        dependencies.binary_search_by(|(key, _)| key.as_str().cmp(name))
            .ok().map(|index| &dependencies[index].1)
    }

    /// Releases array growth capacity once parsing and split merging are complete.
    /// PMS snapshots share this parsed value; publishing the parser's spare arrays would
    /// otherwise retain them for every reader's lifetime. No values, map keys, ordering or
    /// shared Framework objects are rebuilt, and later owner mutations remain supported.
    #[inline(never)]
    pub fn shrink_to_fit(&mut self) {
        // Share equal process, permission and split names across this package.
        // The temporary index belongs only to this compaction pass.
        let mut component_names = HashSet::new();
        for component in &mut self.components {
            share_component_name(&mut component_names, &mut component.process_name);
            if let Some(permission) = &mut component.permission {
                share_component_name(&mut component_names, permission);
            }
            if let Some(split_name) = &mut component.split_name {
                share_component_name(&mut component_names, split_name);
            }
            if let Some(provider) = &mut component.provider {
                // Avoid detaching an already compact immutable provider view.
                if provider.authority_segments.capacity() == provider.authority_segments.len()
                    && provider.uri_permission_patterns.capacity() == provider.uri_permission_patterns.len()
                    && provider.path_permissions.capacity() == provider.path_permissions.len() {
                    continue;
                }
                let provider = Arc::make_mut(provider);
                provider.authority_segments.shrink_to_fit();
                provider.uri_permission_patterns.shrink_to_fit();
                provider.path_permissions.shrink_to_fit();
            }
        }
        self.components.shrink_to_fit();
        for filter in &mut self.queries_intents { filter.shrink_to_fit(); }
        self.queries_intents.shrink_to_fit();
        for declaration in &mut self.domain_verification_intent_filters {
            declaration.filter.shrink_to_fit();
        }
        self.domain_verification_intent_filters.shrink_to_fit();
        for verifier in &mut self.package_verifiers { verifier.public_key_der.shrink_to_fit(); }
        self.package_verifiers.shrink_to_fit();
        if let Some(hash) = &mut self.restrict_update_hash { hash.shrink_to_fit(); }
        for permission in &mut self.permission_definitions { permission.known_certs.shrink_to_fit(); }
        self.permission_definitions.shrink_to_fit();
        for dependencies in [&mut self.uses_sdk_libraries, &mut self.uses_static_libraries] {
            for dependency in dependencies.iter_mut() { dependency.certificate_digests.shrink_to_fit(); }
            dependencies.shrink_to_fit();
        }
        for attribution in &mut self.attributions { attribution.inherit_from.shrink_to_fit(); }
        self.attributions.shrink_to_fit();
        self.requested_permissions.shrink_to_fit();
        for order in [
            &mut self.implicit_permissions,
            &mut self.permission_group_order, &mut self.uses_library_order,
            &mut self.uses_optional_library_order, &mut self.uses_native_library_order,
            &mut self.uses_optional_native_library_order,
        ] { order.shrink_to_fit(); }
    }
}

#[allow(clippy::result_large_err)] // Keep the same owned original LogPrintFailure.
fn validate_split_dependency_declarations(package: &PackageManifest) -> Result<(), ManifestError> {
    if package.split_code_paths.len() != package.split_dependency_declarations.len()
        || package.split_code_paths.len() != package.required_split_types.len()
        || package.split_code_paths.len() != package.split_types.len()
        || package.split_code_paths.keys().any(|name| {
            package.split_dependency(name).is_none()
                || !package.required_split_types.contains_key(name)
                || !package.split_types.contains_key(name)
        })
    {
        return Err(invalid(
            "split path, type, and dependency declarations are incomplete".to_owned(),
        ));
    }
    if !package.isolated_split_loading {
        return Ok(());
    }

    for (name, declaration) in package.split_dependency_declarations.iter() {
        if declaration.is_feature_split {
            if let Some(parent) = declaration.uses_split_name.as_deref() {
                if package.split_dependency(parent).is_none() {
                    return Err(invalid(format!(
                        "split {name:?} requires missing split {parent:?}"
                    )));
                }
            }
        } else if let Some(target) = declaration.config_for_split.as_deref() {
            let target = package
                .split_dependency(target)
                .ok_or_else(|| {
                    invalid(format!(
                        "configuration split {name:?} targets missing split {target:?}"
                    ))
                })?;
            if !target.is_feature_split {
                return Err(invalid(format!(
                    "configuration split {name:?} targets non-feature split"
                )));
            }
        }
    }

    for (name, _) in package.split_dependency_declarations.iter() {
        let mut current = Some(name.as_str());
        let mut seen = BTreeSet::new();
        while let Some(split_name) = current {
            if !seen.insert(split_name) {
                return Err(invalid("cycle detected in split dependencies".to_owned()));
            }
            current = package
                .split_dependency(split_name)
                .filter(|declaration| declaration.is_feature_split)
                .and_then(|declaration| declaration.uses_split_name.as_deref());
        }
    }
    Ok(())
}

pub(crate) fn finalize_package_identity(package: &mut PackageManifest) {
    if package.manifest_package_name.is_empty() {
        package.manifest_package_name = package.package_name.clone();
    }
    package.package_name = if package.static_shared_library_name.is_some() {
        format!(
            "{}_{}",
            package.manifest_package_name, package.static_shared_library_version
        )
    } else {
        package.manifest_package_name.clone()
    };
}

#[allow(clippy::result_large_err)] // Keep the same owned original LogPrintFailure.
fn merge_library_dependencies(
    base: &mut PackageManifest,
    split: &PackageManifest,
) -> Result<(), ManifestError> {
    merge_required_optional(
        &mut base.uses_libraries,
        &mut base.uses_library_order,
        &mut base.uses_optional_libraries,
        &mut base.uses_optional_library_order,
        &split.uses_library_order,
        &split.uses_optional_library_order,
    );
    merge_required_optional(
        &mut base.uses_native_libraries,
        &mut base.uses_native_library_order,
        &mut base.uses_optional_native_libraries,
        &mut base.uses_optional_native_library_order,
        &split.uses_native_library_order,
        &split.uses_optional_native_library_order,
    );
    merge_versioned_dependencies(
        &mut base.uses_static_libraries,
        &split.uses_static_libraries,
        "static",
    )?;
    merge_versioned_dependencies(
        &mut base.uses_sdk_libraries,
        &split.uses_sdk_libraries,
        "SDK",
    )?;
    Ok(())
}

fn merge_required_optional(
    required: &mut BTreeSet<String>,
    required_order: &mut Vec<String>,
    optional: &mut BTreeSet<String>,
    optional_order: &mut Vec<String>,
    split_required: &[String],
    split_optional: &[String],
) {
    for name in split_required {
        if required.insert(name.clone()) {
            required_order.push(name.clone());
        }
        optional.remove(name);
        optional_order.retain(|candidate| candidate != name);
    }
    for name in split_optional {
        if !required.contains(name) && optional.insert(name.clone()) {
            optional_order.push(name.clone());
        }
    }
}

#[allow(clippy::result_large_err)] // Keep the same owned original LogPrintFailure.
fn merge_versioned_dependencies(
    base: &mut Vec<VersionedLibraryDependency>,
    split: &[VersionedLibraryDependency],
    kind: &str,
) -> Result<(), ManifestError> {
    for dependency in split {
        if base.iter().any(|existing| existing.name == dependency.name) {
            return Err(invalid(format!(
                "depending on multiple versions of {kind} library {:?}",
                dependency.name
            )));
        }
        base.push(dependency.clone());
    }
    Ok(())
}

fn find_conventional_base(code_path: &Path, apks: &[PathBuf]) -> Option<PathBuf> {
    if let Some(base) = apks.iter().find(|path| {
        path.file_name()
            .and_then(|name| name.to_str())
            .map(|name| name == "base.apk")
            .unwrap_or(false)
    }) {
        return Some(base.clone());
    }
    let directory_name = code_path.file_name()?.to_str()?;
    apks.iter()
        .find(|path| {
            path.file_stem()
                .and_then(|stem| stem.to_str())
                .map(|stem| stem == directory_name)
                .unwrap_or(false)
        })
        .cloned()
        .or_else(|| (apks.len() == 1).then(|| apks[0].clone()))
}

struct CallbackState {
    builder: ManifestBuilder,
    error: Option<String>,
}

unsafe extern "C" fn manifest_callback(
    context: *mut c_void,
    event_type: i32,
    element_name: *const c_char,
    native_attributes: *const NativeAttribute,
    attribute_count: usize,
) -> bool {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let state = &mut *(context as *mut CallbackState);
        let element_name = c_string(element_name, "element name")?;
        let native_attributes = if attribute_count == 0 {
            &[]
        } else {
            if native_attributes.is_null() {
                return Err("decoder returned null attribute array".to_owned());
            }
            slice::from_raw_parts(native_attributes, attribute_count)
        };
        let mut attributes = Vec::with_capacity(attribute_count);
        for attribute in native_attributes {
            let namespace_uri = c_string(attribute.namespace_uri, "attribute namespace")?;
            let name = c_string(attribute.name, "attribute name")?;
            let string_array = if attribute.string_array_resolved {
                if attribute.string_array_value_count != 0
                    && attribute.string_array_values.is_null()
                {
                    return Err(format!(
                        "string-array attribute {name:?} has null values with nonzero count"
                    ));
                }
                let values = if attribute.string_array_value_count == 0 {
                    &[]
                } else {
                    slice::from_raw_parts(
                        attribute.string_array_values,
                        attribute.string_array_value_count,
                    )
                };
                Some(
                    values
                        .iter()
                        .map(|value| c_string(*value, "string-array attribute value"))
                        .collect::<Result<Vec<_>, _>>()?,
                )
            } else {
                None
            };
            let value = if !attribute.resolved {
                AttributeValue::Unresolved
            } else if !attribute.string_value.is_null() {
                AttributeValue::String(c_string(attribute.string_value, "attribute value")?)
            } else if attribute.data_type == TYPE_NULL {
                AttributeValue::Null
            } else if (TYPE_FIRST_INT..=TYPE_LAST_INT).contains(&attribute.data_type) {
                AttributeValue::Integer(attribute.data)
            } else if attribute.data_type == TYPE_STRING {
                return Err(format!("string attribute {name:?} has no decoded string"));
            } else {
                AttributeValue::Integer(attribute.data)
            };
            attributes.push(Attribute {
                namespace_uri,
                name,
                value,
                data_type: attribute.data_type,
                data: attribute.data,
                asset_cookie: attribute.asset_cookie,
                resolved_resource_id: attribute.resolved_resource_id,
                was_reference: attribute.was_reference,
                reference_id: attribute.reference_id,
                string_array,
            });
        }
        match event_type {
            1 => state.builder.start(&element_name, &attributes),
            2 => state.builder.end(&element_name),
            value => Err(format!("unknown decoder event {value}")),
        }
    }));

    match result {
        Ok(Ok(())) => true,
        Ok(Err(error)) => {
            (*(context as *mut CallbackState)).error = Some(error);
            false
        }
        Err(_) => {
            (*(context as *mut CallbackState)).error =
                Some("manifest parser panicked across native callback".to_owned());
            false
        }
    }
}

fn c_string(value: *const c_char, label: &str) -> Result<String, String> {
    if value.is_null() {
        return Err(format!("decoder returned null {label}"));
    }
    // SAFETY: The C++ bridge guarantees NUL-terminated pointers for the callback duration.
    unsafe { CStr::from_ptr(value) }
        .to_str()
        .map(str::to_owned)
        .map_err(|_| format!("decoder returned non-UTF-8 {label}"))
}

#[allow(clippy::too_many_arguments)] // Original split inheritance plus one per-Activity Framework default source.
#[allow(clippy::result_large_err)] // Keep the same owned original LogPrintFailure.
fn decode_manifest(
    framework_res_apk: &Path,
    base_apk: &Path,
    manifest_apk: &Path,
    inherited_target_sdk: Option<i32>,
    inherited_process_name: Option<&str>,
    inherited_application_theme: Option<u32>,
    inherited_task_affinity: Option<&str>,
    inherited_application_ui_options: Option<i32>,
    inherited_hardware_accelerated: Option<bool>,
    default_app_recents_limit: DefaultAppRecentsLimit,
    parser_metrics: Option<(f32, f32, f32)>,
) -> Result<DecodedManifest, ManifestError> {
    let framework = path_c_string(framework_res_apk)?;
    let base = path_c_string(base_apk)?;
    let manifest = path_c_string(manifest_apk)?;
    let mut builder = ManifestBuilder::with_split_defaults(inherited_target_sdk,
        inherited_process_name, inherited_application_theme, inherited_task_affinity,
        inherited_application_ui_options, inherited_hardware_accelerated);
    builder.default_app_recents_limit = Some(default_app_recents_limit);
    builder.parser_metrics = parser_metrics;
    let mut state = CallbackState {
        builder,
        error: None,
    };
    let mut error_buffer = [0 as c_char; 512];
    // SAFETY: All pointers remain valid for the synchronous decoder call. The callback validates
    // every borrowed string before returning and does not retain native pointers.
    let mut decode = |system_apks: &[*const c_void], resources_sdk: i32| unsafe {
        native_package_decode_manifest(
            framework.as_ptr(),
            system_apks.as_ptr(), system_apks.len(), resources_sdk,
            base.as_ptr(),
            manifest.as_ptr(),
            manifest_callback,
            &mut state as *mut CallbackState as *mut c_void,
            error_buffer.as_mut_ptr(),
            error_buffer.len(),
        )
    };
    // DefaultSplitAssetLoader's new AssetManager borrows sSystemApkAssets;
    // Package owns the parsing manager/base/splits, not another framework APK.
    #[cfg(target_os = "android")]
    let result = {
        let system = native_framework::native_system_assets::framework_assets()
            .map_err(ManifestError::Decode)?;
        let sdk = native_framework::native_build_version::resources_sdk_int()
            .map_err(ManifestError::OriginalCallback)?;
        let peers = system.native_apk_assets();
        // The same graph lives through native AssetManager/XML destruction and
        // callbacks, including every decoder failure return. No system lock spans them.
        decode(&peers, sdk)
    };
    // Host parser fixtures supply their own framework APK; they have no device singleton.
    #[cfg(not(target_os = "android"))]
    let result = decode(&[], 0);
    if let Some(error) = state.builder.original_failure.take() {
        return Err(ManifestError::Original(error));
    }
    if let Some(error) = state.builder.original_callback.take() {
        return Err(ManifestError::OriginalCallback(error));
    }
    if let Some(error) = state.error {
        return Err(invalid(format!("{}: {error}", manifest_apk.display())));
    }
    if result != 0 {
        let diagnostic = c_string(error_buffer.as_ptr(), "decoder error")
            .unwrap_or_else(|_| "native decoder failed without diagnostic".to_owned());
        return Err(ManifestError::Decode(format!(
            "{}: {diagnostic}",
            manifest_apk.display()
        )));
    }
    state.builder.finish().map_err(ManifestError::Invalid)
}

#[allow(clippy::result_large_err)] // Keep the same owned original LogPrintFailure.
fn path_c_string(path: &Path) -> Result<CString, ManifestError> {
    CString::new(path.as_os_str().as_bytes())
        .map_err(|_| invalid(format!("path {} contains an embedded NUL", path.display())))
}

#[derive(Default)]
struct ManifestBuilder {
    decoded: DecodedManifest,
    seen_requested_permissions: BTreeSet<String>,
    stack: Vec<String>,
    application_seen: bool,
    current_component: Option<ComponentBuilder>,
    current_intent: Option<IntentBuilder>,
    current_attribution: Option<ManifestAttribution>,
    current_process: Option<ManifestProcessInfo>,
    process_default_denied_permissions: BTreeSet<String>,
    processes_seen: bool,
    attributions: Vec<ManifestAttribution>,
    root_seen: bool,
    split_manifest: bool,
    target_sdk_version: Option<i32>,
    uses_split_seen: bool,
    default_app_recents_limit: Option<DefaultAppRecentsLimit>,
    // Original PackageParser2(null metrics) owns one defaults capture for this parse,
    // including its split sequence. Tests/Host must supply metrics for dimension attributes.
    parser_metrics: Option<(f32, f32, f32)>,
    // Only the exceptional Bundle warning completion, retained at the synchronous
    // native decoder boundary. It is neither metadata state nor a substitute Throwable.
    original_failure: Option<native_framework::native_log_wtf::LogPrintFailure>,
    original_callback: Option<native_framework::native_handler_runtime::CallbackFailure>,
}

#[derive(Clone, Copy)]
enum IntentOwner {
    Query,
    Component,
}

struct IntentBuilder {
    owner: IntentOwner,
    filter: IntentFilter,
    auto_verify: bool,
    label_resource_id: u32,
    non_localized_label: Option<String>,
    icon: u32,
    round_icon: u32,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
/// Parsed label and icon attributes of the same manifest intent filter.
pub struct IntentFilterPresentation {
    /// Resource label when the manifest uses a resource reference.
    pub label_resource_id: u32,
    /// Literal manifest label when the manifest uses UTF-8 XML text.
    pub non_localized_label: Option<String>,
    /// Standard icon resource on that filter, or zero.
    pub icon: u32,
    /// Round variant on that filter, or zero.
    pub round_icon: u32,
}

struct ComponentBuilder {
    kind: ComponentKind,
    class_name: String,
    process_name: String,
    enabled: bool,
    direct_boot_aware: bool,
    flags: u32,
    activity_theme_resource_id: u32,
    activity_launch_mode: i32,
    activity_soft_input_mode: i32,
    activity_config_changes: i32,
    activity_color_mode: i32,
    activity_ui_options: i32,
    activity_required_display_category: Option<String>,
    activity_document_launch_mode: i32,
    activity_max_recents: i32,
    activity_persistable_mode: i32,
    activity_screen_orientation: i32,
    activity_resize_mode: i32,
    activity_lock_task_launch_mode: i32,
    activity_requested_vr_component: Option<String>,
    activity_task_affinity: Option<String>,
    activity_target_activity: Option<String>,
    activity_rotation_animation: i32,
    activity_private_flags: u32,
    activity_icon_resource_id: u32,
    activity_window_layout: Option<SharedManifestWindowLayout>,
    activity_max_aspect_ratio_bits: u32,
    activity_min_aspect_ratio_bits: u32,
    activity_supports_size_changes: bool,
    activity_parent_activity_name: Option<String>,
    foreground_service_type: u32,
    service_presentation: Option<Box<ManifestPresentationResources>>,
    permission: Option<String>,
    meta_data: BTreeMap<String, ManifestMetaDataValue>,
    label_resource_id: u32,
    non_localized_label: Option<String>,
    explicit_exported: Option<bool>,
    default_exported: bool,
    visible_to_instant_apps: bool,
    authorities: Vec<String>,
    split_name: Option<String>,
    attribution_tags: Vec<String>,
    provider: Option<ManifestProvider>,
    intent_filters: Vec<IntentFilter>,
    intent_filter_presentation: Vec<IntentFilterPresentation>,
}

fn presentation_resources(attributes: &[Attribute]) -> Result<ManifestPresentationResources, String> {
    Ok(ManifestPresentationResources {
        round_icon: optional_android_resource_id(attributes, "roundIcon")?.unwrap_or(0),
        banner: optional_android_resource_id(attributes, "banner")?.unwrap_or(0),
        logo: optional_android_resource_id(attributes, "logo")?.unwrap_or(0),
        description: optional_android_resource_id(attributes, "description")?.unwrap_or(0),
    })
}

// ParsedActivityUtils.getActivityResizeMode: an explicit activity declaration overrides
// the application declaration; only absence of both invokes the SDK/orientation fallback.
fn activity_resize_mode(activity: Option<bool>, application: Option<bool>,
    target_sdk: i32, orientation: i32) -> i32 {
    match activity.or(application) {
        Some(true) => 2, // RESIZE_MODE_RESIZEABLE
        Some(false) => 0, // RESIZE_MODE_UNRESIZEABLE
        None if target_sdk >= 24 => 1, // RESIZE_MODE_RESIZEABLE_VIA_SDK_VERSION
        None if matches!(orientation, 1 | 7 | 9 | 12) => 6,
        None if matches!(orientation, 0 | 6 | 8 | 11) => 5,
        None if orientation == 14 => 7,
        None => 4, // RESIZE_MODE_FORCE_RESIZEABLE
    }
}

impl ManifestBuilder {
    fn with_split_defaults(
        target_sdk_version: Option<i32>,
        default_process_name: Option<&str>,
        application_theme_resource_id: Option<u32>,
        application_task_affinity: Option<&str>,
        application_ui_options: Option<i32>,
        hardware_accelerated: Option<bool>,
    ) -> Self {
        let mut builder = Self::default();
        builder.decoded.package.hardware_accelerated = hardware_accelerated;
        builder.decoded.package.application_theme_resource_id =
            application_theme_resource_id.unwrap_or(0);
        builder.decoded.package.application_ui_options = application_ui_options.unwrap_or(0);
        builder.decoded.package.application_task_affinity =
            application_task_affinity.map(str::to_owned);
        if let Some(target_sdk_version) = target_sdk_version {
            builder.split_manifest = true;
            builder.target_sdk_version = Some(target_sdk_version);
            builder.decoded.package.target_sdk_version = target_sdk_version;
            builder.decoded.package.process_name = default_process_name.unwrap_or("").to_owned();
        }
        builder
    }

    fn application_float_bits(&mut self, attributes: &[Attribute], name: &str)
        -> Result<u32, String> {
        application_float_bits(attributes, name).map_err(|failure| {
            self.original_callback = Some(failure);
            "original TypedArray.getFloat failed".to_owned()
        })
    }

    fn start(&mut self, name: &str, attributes: &[Attribute]) -> Result<(), String> {
        let parent = self.stack.last().cloned();
        if self.stack.is_empty() {
            if self.root_seen || name != "manifest" {
                return Err(format!("expected one <manifest> root, found <{name}>"));
            }
            self.root_seen = true;
            self.decoded.package.package_name = required_string(attributes, "", "package")?;
            if !self.split_manifest {
                self.decoded.package.application_task_affinity =
                    Some(self.decoded.package.package_name.clone());
            }
            self.decoded.package.core_app =
                optional_bool(attributes, "", "coreApp")?.unwrap_or(false);
            self.decoded.package.manifest_package_name = self.decoded.package.package_name.clone();
            if self.decoded.package.process_name.is_empty() {
                self.decoded.package.process_name = self.decoded.package.package_name.clone();
            }
            self.decoded.split_name =
                optional_string(attributes, "", "split")?.filter(|name| !name.is_empty());
            self.decoded.split_dependency.is_feature_split =
                optional_android_bool(attributes, "isFeatureSplit")?.unwrap_or(false);
            self.decoded.split_dependency.config_for_split =
                optional_string(attributes, "", "configForSplit")?.filter(|name| !name.is_empty());
            validate_manifest_name(
                &self.decoded.package.package_name,
                self.decoded.package.package_name != "android",
                true,
            )
            .map_err(|error| format!("invalid manifest package: {error}"))?;
            if let Some(split_name) = self.decoded.split_name.as_deref() {
                validate_manifest_name(split_name, false, false)
                    .map_err(|error| format!("invalid manifest split: {error}"))?;
            }
            let version_code = optional_android_u32(attributes, "versionCode")?.unwrap_or(0);
            let version_code_major =
                optional_android_u32(attributes, "versionCodeMajor")?.unwrap_or(0);
            self.decoded.package.version_code =
                (((version_code_major as u64) << 32) | version_code as u64) as i64;
            self.decoded.package.compile_sdk_version =
                optional_android_i32(attributes, "compileSdkVersion")?.unwrap_or(0);
            self.decoded.package.compile_sdk_version_codename =
                optional_android_string(attributes, "compileSdkVersionCodename")?;
            // PackageParser reads this through Resources.obtainAttributes, so references are
            // resolved by the existing AssetManager2 decoder before reaching this parser.
            self.decoded.package.version_name = optional_android_string(attributes, "versionName")?;
            self.decoded.package.install_location = parse_install_location(attributes)?;
            if !self.split_manifest {
                self.decoded.package.application_info.target_sandbox_version =
                    optional_android_i32(attributes, "targetSandboxVersion")?;
            }
            self.decoded.package.base_revision_code =
                optional_android_u32(attributes, "revisionCode")?.unwrap_or(0) as i32;
            self.decoded.package.base_required_split_types = parse_split_types(
                optional_android_string(attributes, "requiredSplitTypes")?.as_deref(),
            )?;
            self.decoded.package.base_split_types =
                parse_split_types(optional_android_string(attributes, "splitTypes")?.as_deref())?;
            self.decoded.package.split_required =
                optional_android_bool(attributes, "isSplitRequired")?.unwrap_or(false)
                    || !self.decoded.package.base_required_split_types.is_empty();
            self.decoded.package.isolated_split_loading =
                optional_android_bool(attributes, "isolatedSplits")?.unwrap_or(false);
            self.decoded.package.shared_user_id =
                optional_android_string(attributes, "sharedUserId")?
                    .filter(|name| !name.is_empty());
            if self.decoded.package.package_name != "android" {
                if let Some(shared_user_id) = self.decoded.package.shared_user_id.as_deref() {
                    validate_manifest_name(shared_user_id, true, true)
                        .map_err(|error| format!("invalid sharedUserId: {error}"))?;
                }
            }
            self.decoded.package.shared_user_max_sdk_version =
                optional_android_sdk_version(attributes, "sharedUserMaxSdkVersion")?.unwrap_or(0);
            // `PackageImpl` represents this as the inverse DISALLOW_PROFILING bit.
            self.decoded.package.profileable = true;
            self.decoded.package.auto_revoke_permissions = 0;
            self.decoded.package.gwp_asan_mode = -1;
            self.decoded.package.memtag_mode = -1;
            self.decoded.package.native_heap_zero_initialized = -1;
            // ApkLiteParseUtils initializes this before looking for an optional <application>.
            self.decoded.package.extract_native_libs = true;
            self.stack.push(name.to_owned());
            return Ok(());
        }

        if self.current_attribution.is_some() {
            if name != "inherit-from" {
                return Err(format!("bad element under <attribution>: {name}"));
            }
            let inherit_from = optional_android_string(attributes, "tag")?;
            if let Some(attribution) = self.current_attribution.as_mut() {
                attribution.inherit_from.push(inherit_from);
            }
        }

        if parent.as_deref() == Some("manifest") {
            match name {
                "uses-permission" | "uses-permission-sdk-23" | "uses-permission-sdk-m" => {
                    let permission = required_android_string(attributes, "name")?;
                    let flags = optional_android_i32(attributes, "usesPermissionFlags")?.unwrap_or(0);
                    if self.seen_requested_permissions.insert(permission.clone()) {
                        self.decoded.package.requested_permissions.push(permission, flags);
                    }
                }
                "permission" => {
                    self.add_permission_definition(
                        attributes,
                        ManifestPermissionDeclarationKind::Permission,
                    )?;
                }
                "permission-tree" => {
                    self.add_permission_definition(
                        attributes,
                        ManifestPermissionDeclarationKind::PermissionTree,
                    )?;
                }
                "permission-group" => {
                    let declared_name = required_android_string(attributes, "name")?;
                    let group_name =
                        build_component_name(&self.decoded.package.package_name, &declared_name)
                            .ok_or_else(|| {
                                "<permission-group> has an empty android:name".to_owned()
                            })?;
                    if self
                        .decoded
                        .package
                        .defined_permission_groups
                        .insert(group_name.clone())
                    {
                        self.decoded.package.permission_group_order.push(group_name);
                    }
                    self.decoded.package.defines_permission_group = true;
                }
                "package-verifier" if !self.split_manifest => {
                    if let Some(verifier) = parse_package_verifier(attributes)? {
                        self.decoded.package.package_verifiers.push(verifier);
                    }
                }
                "attribution" if !self.split_manifest => {
                    if self.current_attribution.is_some() {
                        return Err("nested manifest attribution state".to_owned());
                    }
                    let tag = optional_android_string(attributes, "tag")?
                        .ok_or_else(|| "<attribution> does not specify android:tag".to_owned())?;
                    if tag.encode_utf16().count() > 50 {
                        return Err(
                            "android:tag is too long; maximum is 50 UTF-16 code units".to_owned()
                        );
                    }
                    let label = require_android_resource_reference(attributes, "label")?;
                    self.current_attribution = Some(ManifestAttribution {
                        tag,
                        label,
                        inherit_from: Vec::new(),
                    });
                }
                "original-package" => self.decoded.package.has_original_package = true,
                "uses-split" => {
                    if !self.uses_split_seen {
                        self.uses_split_seen = true;
                        self.decoded.split_dependency.uses_split_name =
                            Some(required_android_string(attributes, "name")?);
                    }
                }
                "uses-sdk" => {
                    let minimum =
                        optional_android_sdk_version(attributes, "minSdkVersion")?.unwrap_or(1);
                    let target = optional_android_sdk_version(attributes, "targetSdkVersion")?
                        .unwrap_or(minimum);
                    self.decoded.package.min_sdk_version = minimum;
                    self.decoded.package.target_sdk_version = target;
                    self.target_sdk_version = Some(target);
                }
                "supports-screens" => {
                    self.decoded.package.requires_smallest_width_dp =
                        optional_android_i32(attributes, "requiresSmallestWidthDp")?.unwrap_or(0);
                    self.decoded.package.compatible_width_limit_dp =
                        optional_android_i32(attributes, "compatibleWidthLimitDp")?.unwrap_or(0);
                    self.decoded.package.largest_width_limit_dp =
                        optional_android_i32(attributes, "largestWidthLimitDp")?.unwrap_or(0);
                    self.decoded.package.supports_small_screens =
                        optional_android_bool(attributes, "smallScreens")?;
                    self.decoded.package.supports_normal_screens =
                        optional_android_bool(attributes, "normalScreens")?;
                    self.decoded.package.supports_large_screens =
                        optional_android_bool(attributes, "largeScreens")?;
                    self.decoded.package.supports_xlarge_screens =
                        optional_android_bool(attributes, "xlargeScreens")?;
                    self.decoded.package.resizeable_for_screens =
                        optional_android_bool(attributes, "resizeable")?;
                    self.decoded.package.supports_screen_densities =
                        optional_android_bool(attributes, "anyDensity")?;
                }
                "protected-broadcast" => {
                    self.decoded
                        .package
                        .protected_broadcasts
                        .insert(required_android_string(attributes, "name")?);
                }
                "restrict-update" => {
                    self.decoded.package.restrict_update_hash =
                        optional_android_string(attributes, "hash")?
                            .map(|hash| decode_hex(&hash, "restrict-update hash"))
                            .transpose()?;
                }
                "application" => {
                    if self.application_seen {
                        return Err("manifest contains multiple <application> elements".to_owned());
                    }
                    self.application_seen = true;
                    let class_loader_name = optional_android_string(attributes, "classLoader")?;
                    if let Some(name) = &class_loader_name {
                        if !matches!(name.as_str(), "dalvik.system.PathClassLoader"
                            | "dalvik.system.DexClassLoader" | "dalvik.system.DelegateLastClassLoader") {
                            return Err(format!("Invalid class loader name: {name}"));
                        }
                    }
                    self.decoded.package.application_info.class_loader_name = class_loader_name;
                    if !self.split_manifest {
                        let manage_space = optional_android_string(attributes, "manageSpaceActivity")?;
                        let manage_space_activity_name = manage_space.as_deref().map(|name|
                            build_component_name(&self.decoded.package.package_name, name)
                                .ok_or_else(|| format!("Empty class name in package {}",
                                    self.decoded.package.package_name))).transpose()?;
                        let application_info = &mut self.decoded.package.application_info;
                        application_info.presentation = presentation_resources(attributes)?;
                        application_info.manage_space_activity_name = manage_space_activity_name;
                        application_info.zygote_preload_name =
                            optional_android_string(attributes, "zygotePreloadName")?;
                        application_info.request_raw_external_storage_access =
                            optional_android_bool(attributes, "requestRawExternalStorageAccess")?;
                        application_info.locale_config_resource_id =
                            optional_android_resource_id(attributes, "localeConfig")?.unwrap_or(0);
                        application_info.request_foreground_service_exemption =
                            optional_android_bool(attributes, "requestForegroundServiceExemption")?
                                .unwrap_or(false);
                        application_info.attributions_user_visible =
                            optional_android_bool(attributes, "attributionsAreUserVisible")?
                                .unwrap_or(false);
                        application_info.known_activity_embedding_certs =
                            known_activity_embedding_certs(attributes)?;
                        self.decoded.package.application_ui_options =
                            optional_android_i32(attributes, "uiOptions")?.unwrap_or(0);
                        self.decoded.package.application_max_aspect_ratio_bits =
                            self.application_float_bits(attributes, "maxAspectRatio")?;
                        self.decoded.package.application_min_aspect_ratio_bits =
                            self.application_float_bits(attributes, "minAspectRatio")?;
                        self.decoded.package.application_enable_on_back_invoked_callback =
                            optional_android_bool(attributes, "enableOnBackInvokedCallback")?
                                .unwrap_or(false);
                        self.decoded.package.application_category =
                            optional_android_i32(attributes, "appCategory")?;
                        let application_name = optional_android_string(attributes, "name")?;
                        self.decoded.package.application_class_name = application_name.as_deref()
                            .map(|name| build_component_name(&self.decoded.package.package_name, name)
                                .ok_or_else(|| "<application> has an empty class name".to_owned()))
                            .transpose()?;
                        if self.decoded.package.application_class_name.as_deref()
                            == Some("android.app.AppDetailsActivity") {
                            return Err("<application> invalid android:name".to_owned());
                        }
                        self.decoded.package.app_component_factory =
                            optional_android_non_resource_string(attributes, "appComponentFactory")?
                                .as_deref().map(|name|
                                    build_component_name(&self.decoded.package.package_name, name)
                                        .ok_or_else(|| "<application> has an empty appComponentFactory".to_owned()))
                                .transpose()?;
                        self.decoded.package.process_name = build_process_name(
                            &self.decoded.package.package_name,
                            Some(&self.decoded.package.package_name),
                            optional_android_string(attributes, "process")?.as_deref(),
                        )?;
                    }
                    self.decoded.package.force_queryable =
                        optional_android_bool(attributes, "forceQueryable")?.unwrap_or(false);
                    self.decoded.package.test_only =
                        optional_android_bool(attributes, "testOnly")?.unwrap_or(false);
                    self.decoded.package.persistent =
                        optional_android_bool(attributes, "persistent")?.unwrap_or(false);
                    self.decoded.package.application_enabled =
                        Some(optional_android_bool(attributes, "enabled")?.unwrap_or(true));
                    self.decoded.package.application_permission =
                        optional_android_string(attributes, "permission")?
                            .filter(|permission| !permission.is_empty());
                    self.decoded.package.restricted_account_type =
                        optional_android_string(attributes, "restrictedAccountType")?;
                    self.decoded.package.application_theme_resource_id =
                        optional_android_resource_id(attributes, "theme")?.unwrap_or(
                            self.decoded.package.application_theme_resource_id);
                    let (label, non_localized_label) =
                        optional_android_component_label(attributes)?;
                    self.decoded.package.application_label_resource_id = label;
                    self.decoded.package.application_non_localized_label = non_localized_label;
                    self.decoded.package.application_icon_resource_id =
                        optional_android_resource_id(attributes, "icon")?.unwrap_or(0);
                    self.decoded.package.application_task_affinity = build_task_affinity_name(
                        &self.decoded.package.package_name,
                        self.decoded.package.application_task_affinity.as_deref(),
                        optional_android_string(attributes, "taskAffinity")?.as_deref())?;
                    self.decoded.package.debuggable =
                        optional_android_bool(attributes, "debuggable")?.unwrap_or(false);
                    self.decoded.package.has_code =
                        optional_android_bool(attributes, "hasCode")?.unwrap_or(true);
                    self.decoded.package.allow_backup =
                        optional_android_bool(attributes, "allowBackup")?.unwrap_or(true);
                    self.decoded.package.allow_clear_user_data =
                        optional_android_bool(attributes, "allowClearUserData")?.unwrap_or(true);
                    self.decoded.package.allow_clear_user_data_on_failed_restore =
                        optional_android_bool(attributes, "allowClearUserDataOnFailedRestore")?
                            .unwrap_or(true);
                    self.decoded.package.allow_native_heap_pointer_tagging =
                        optional_android_bool(attributes, "allowNativeHeapPointerTagging")?
                            .unwrap_or(true);
                    self.decoded.package.extract_native_libs =
                        optional_android_bool(attributes, "extractNativeLibs")?.unwrap_or(true);
                    self.decoded.package.allow_task_reparenting =
                        optional_android_bool(attributes, "allowTaskReparenting")?.unwrap_or(false);
                    self.decoded.package.cant_save_state =
                        optional_android_bool(attributes, "cantSaveState")?.unwrap_or(false);
                    self.decoded.package.cross_profile =
                        optional_android_bool(attributes, "crossProfile")?.unwrap_or(false);
                    self.decoded.package.default_to_device_protected_storage =
                        optional_android_bool(attributes, "defaultToDeviceProtectedStorage")?
                            .unwrap_or(false);
                    self.decoded.package.direct_boot_aware =
                        optional_android_bool(attributes, "directBootAware")?.unwrap_or(false);
                    self.decoded.package.game =
                        optional_android_bool(attributes, "isGame")?.unwrap_or(false);
                    self.decoded.package.has_fragile_user_data =
                        optional_android_bool(attributes, "hasFragileUserData")?.unwrap_or(false);
                    self.decoded.package.large_heap =
                        optional_android_bool(attributes, "largeHeap")?.unwrap_or(false);
                    self.decoded.package.multi_arch =
                        optional_android_bool(attributes, "multiArch")?.unwrap_or(false);
                    self.decoded.package.use_32bit_abi =
                        optional_android_bool(attributes, "use32bitAbi")?.unwrap_or(false);
                    self.decoded.package.supports_rtl =
                        optional_android_bool(attributes, "supportsRtl")?.unwrap_or(false);
                    self.decoded.package.use_embedded_dex =
                        optional_android_bool(attributes, "useEmbeddedDex")?.unwrap_or(false);
                    self.decoded.package.uses_non_sdk_api =
                        optional_android_bool(attributes, "usesNonSdkApi")?.unwrap_or(false);
                    self.decoded.package.vm_safe_mode =
                        optional_android_bool(attributes, "vmSafeMode")?.unwrap_or(false);
                    self.decoded.package.auto_revoke_permissions =
                        optional_android_i32(attributes, "autoRevokePermissions")?.unwrap_or(0);
                    self.decoded.package.gwp_asan_mode =
                        optional_android_i32(attributes, "gwpAsanMode")?.unwrap_or(-1);
                    self.decoded.package.memtag_mode =
                        optional_android_i32(attributes, "memtagMode")?.unwrap_or(-1);
                    self.decoded.package.native_heap_zero_initialized =
                        optional_android_bool(attributes, "nativeHeapZeroInitialized")?
                            .map(i32::from)
                            .unwrap_or(-1);
                    validate_memory_safety_modes(
                        self.decoded.package.gwp_asan_mode,
                        self.decoded.package.memtag_mode,
                        self.decoded.package.native_heap_zero_initialized,
                        "<application>",
                    )?;
                    self.decoded.package.allow_audio_playback_capture =
                        optional_android_bool(attributes, "allowAudioPlaybackCapture")?;
                    self.decoded.package.hardware_accelerated =
                        optional_android_bool(attributes, "hardwareAccelerated")?;
                    self.decoded.package.request_legacy_external_storage =
                        optional_android_bool(attributes, "requestLegacyExternalStorage")?;
                    self.decoded.package.preserve_legacy_external_storage =
                        optional_android_bool(attributes, "preserveLegacyExternalStorage")?;
                    self.decoded.package.uses_cleartext_traffic =
                        optional_android_bool(attributes, "usesCleartextTraffic")?;
                    self.decoded.package.network_security_config_resource_id =
                        optional_android_resource_id(attributes, "networkSecurityConfig")?.unwrap_or(0);
                    self.decoded.package.resizeable_activity =
                        optional_android_bool(attributes, "resizeableActivity")?;
                    self.decoded.package.persistent_when_feature_available =
                        optional_android_string(attributes, "persistentWhenFeatureAvailable")?;

                    if self.decoded.package.allow_backup {
                        let backup_agent = optional_android_string(attributes, "backupAgent")?;
                        if backup_agent.as_deref() == Some("") {
                            return Err("<application> has an empty backupAgent".to_owned());
                        }
                        self.decoded.package.backup_agent_name = backup_agent
                            .as_deref()
                            .map(|name| {
                                build_component_name(&self.decoded.package.package_name, name)
                                    .ok_or_else(|| {
                                        "<application> has an empty backupAgent".to_owned()
                                    })
                            })
                            .transpose()?;
                        self.decoded.package.has_backup_agent =
                            self.decoded.package.backup_agent_name.is_some();
                        if self.decoded.package.has_backup_agent {
                            self.decoded.package.kill_after_restore =
                                optional_android_bool(attributes, "killAfterRestore")?
                                    .unwrap_or(true);
                            self.decoded.package.restore_any_version =
                                optional_android_bool(attributes, "restoreAnyVersion")?
                                    .unwrap_or(false);
                            self.decoded.package.full_backup_only =
                                optional_android_bool(attributes, "fullBackupOnly")?
                                    .unwrap_or(false);
                            self.decoded.package.backup_in_foreground =
                                optional_android_bool(attributes, "backupInForeground")?
                                    .unwrap_or(false);
                        }
                        self.decoded.package.full_backup_content =
                            optional_android_resource_or_bool(attributes, "fullBackupContent")?
                                .map(|value| match value {
                                    ResourceOrBool::Resource(resource_id) => resource_id as i32,
                                    ResourceOrBool::Bool(false) => -1,
                                    ResourceOrBool::Bool(true) => 0,
                                })
                                .unwrap_or(0);
                    }
                    self.decoded.package.data_extraction_rules_resource_id =
                        optional_android_resource_id(attributes, "dataExtractionRules")?
                            .unwrap_or(0);
                }
                "overlay" => {
                    self.decoded.package.overlay_target =
                        optional_android_string(attributes, "targetPackage")?;
                    self.decoded.package.overlay_target_name =
                        optional_android_string(attributes, "targetName")?;
                    self.decoded.package.overlay_category =
                        optional_android_string(attributes, "category")?;
                    self.decoded.package.overlay_is_static =
                        optional_android_bool(attributes, "isStatic")?.unwrap_or(false);
                    self.decoded.package.overlay_priority =
                        optional_android_i32(attributes, "priority")?.unwrap_or(0);
                    self.decoded.package.overlay_required_system_property_name =
                        optional_android_string(attributes, "requiredSystemPropertyName")?;
                    self.decoded.package.overlay_required_system_property_value =
                        optional_android_string(attributes, "requiredSystemPropertyValue")?;
                    if self.decoded.package.overlay_target.is_none() {
                        return Err("<overlay> has no targetPackage".to_owned());
                    }
                }
                "instrumentation" => {
                    let declared_name = required_android_string(attributes, "name")?;
                    let class_name = build_component_name(
                        &self.decoded.package.package_name, &declared_name,
                    ).ok_or_else(|| "<instrumentation> has an empty android:name".to_owned())?;
                    let target = optional_android_non_resource_string(attributes, "targetPackage")?;
                    if let Some(target) = &target {
                        self.decoded.package.instrumentation_targets.insert(target.clone());
                    }
                    self.decoded.package.instrumentation_components.insert(class_name, target);
                }
                _ => {}
            }
        }

        if parent.as_deref() == Some("queries") {
            match name {
                "package" => {
                    self.decoded
                        .package
                        .queries_packages
                        .insert(required_android_string(attributes, "name")?);
                }
                "provider" => {
                    let authorities = required_android_string(attributes, "authorities")?;
                    let parsed = split_authorities(&authorities);
                    if parsed.is_empty() {
                        return Err("<queries><provider> has no authority".to_owned());
                    }
                    for authority in parsed {
                        self.decoded.package.queries_providers.insert(authority);
                    }
                }
                "intent" => {
                    if self.current_intent.is_some() {
                        return Err("nested manifest intent state".to_owned());
                    }
                    self.current_intent = Some(IntentBuilder {
                        owner: IntentOwner::Query,
                        filter: IntentFilter::default(),
                        auto_verify: false,
                        label_resource_id: 0,
                        non_localized_label: None,
                        icon: 0,
                        round_icon: 0,
                    });
                }
                _ => {}
            }
        }

        if parent.as_deref() == Some("application") {
            match name {
                "processes" if !self.split_manifest => {
                    if self.processes_seen {
                        return Err("manifest contains multiple <processes> elements".to_owned());
                    }
                    self.processes_seen = true;
                    self.process_default_denied_permissions.clear();
                }
                "activity" | "activity-alias" | "receiver" | "service" | "provider" => {
                    if self.current_component.is_some() {
                        return Err("nested manifest component state".to_owned());
                    }
                    let kind = match name {
                        "activity" | "activity-alias" => ComponentKind::Activity,
                        "receiver" => ComponentKind::Receiver,
                        "service" => ComponentKind::Service,
                        "provider" => ComponentKind::Provider,
                        _ => unreachable!(),
                    };
                    let provider_authority = if kind == ComponentKind::Provider {
                        let value = optional_android_string(attributes, "authorities")?
                            .ok_or_else(|| {
                                "<provider> does not include authorities attribute".to_owned()
                            })?;
                        if value.is_empty() {
                            return Err("<provider> has empty authorities attribute".to_owned());
                        }
                        Some(value)
                    } else {
                        None
                    };
                    // AppsFilter uses StringTokenizer and therefore ignores empty tokens. The
                    // Provider registry below retains the distinct Java String.split result.
                    let authorities = provider_authority
                        .as_deref()
                        .map(split_authorities)
                        .unwrap_or_default();
                    let declared_name = required_android_string(attributes, "name")?;
                    let class_name =
                        build_component_name(&self.decoded.package.package_name, &declared_name)
                            .ok_or_else(|| format!("<{name}> has an empty android:name"))?;
                    let alias_target = if name == "activity-alias" {
                        let target = required_android_string(attributes, "targetActivity")?;
                        let target = build_component_name(
                            &self.decoded.package.package_name, &target)
                            .ok_or("activity-alias has an empty targetActivity")?;
                        let activity = self.decoded.package.components.iter()
                            .find(|component| component.kind == ComponentKind::Activity
                                && component.class_name == target)
                            .ok_or_else(|| format!(
                                "<activity-alias> target activity {target} not found in manifest"))?;
                        Some(activity.clone())
                    } else {
                        None
                    };
                    let component_direct_boot_aware =
                        optional_android_bool(attributes, "directBootAware")?;
                    let direct_boot_aware = if let Some(target) = alias_target.as_ref() {
                        target.direct_boot_aware
                    } else {
                        component_direct_boot_aware
                            .unwrap_or(self.decoded.package.direct_boot_aware)
                    };
                    // ParsedActivityImpl.makeAlias copies the target's flags;
                    // only actual Activity parsing reads its rendering override.
                    let mut flags = alias_target.as_ref().map_or(0, |target| target.flags);
                    if kind == ComponentKind::Activity && alias_target.is_none() {
                        if optional_android_bool(attributes, "hardwareAccelerated")?.unwrap_or(
                            self.decoded.package.hardware_accelerated
                                .unwrap_or(self.decoded.package.target_sdk_version >= 14)) {
                            flags |= 0x0200; // ActivityInfo.FLAG_HARDWARE_ACCELERATED
                        }
                        if optional_android_bool(attributes, "multiprocess")?.unwrap_or(false) {
                            flags |= 0x0001;
                        }
                        if optional_android_bool(attributes, "clearTaskOnLaunch")?.unwrap_or(false) {
                            flags |= 0x0004;
                        }
                        if optional_android_bool(attributes, "stateNotNeeded")?.unwrap_or(false) {
                            flags |= 0x0010;
                        }
                        if optional_android_bool(attributes, "excludeFromRecents")?.unwrap_or(false) {
                            flags |= 0x0020;
                        }
                        if optional_android_bool(attributes, "showForAllUsers")?.unwrap_or(false) {
                            flags |= 0x0400;
                        }
                        if optional_android_bool(attributes, "immersive")?.unwrap_or(false) {
                            flags |= 0x0800;
                        }
                        if optional_android_bool(attributes, "resumeWhilePausing")?.unwrap_or(false) {
                            flags |= 0x4000;
                        }
                        if optional_android_bool(attributes, "showWhenLocked")?.unwrap_or(false) {
                            flags |= 0x0080_0000;
                        }
                        if optional_android_bool(attributes, "turnScreenOn")?.unwrap_or(false) {
                            flags |= 0x0100_0000;
                        }
                    }
                    if matches!(kind, ComponentKind::Activity | ComponentKind::Receiver)
                        && optional_android_bool(attributes, "systemUserOnly")?.unwrap_or(false)
                    {
                        flags |= 0x2000_0000;
                    }
                    let declared_permission = optional_android_string(attributes, "permission")?;
                    let permission = declared_permission
                        .clone()
                        .filter(|permission| !permission.is_empty())
                        .or_else(|| self.decoded.package.application_permission.clone());
                    let process_name = if let Some(target) = alias_target.as_ref() {
                        target.process_name.to_string()
                    } else {
                        build_process_name(
                            &self.decoded.package.package_name,
                            Some(&self.decoded.package.process_name),
                            optional_android_string(attributes, "process")?.as_deref(),
                        )?
                    };
                    let visible_to_instant_apps =
                        optional_android_bool(attributes, "visibleToInstantApps")?.unwrap_or(false);
                    if visible_to_instant_apps {
                        flags |= 0x0010_0000;
                    }
                    if optional_android_bool(attributes, "singleUser")?.unwrap_or(false) {
                        flags |= 0x4000_0000;
                    }
                    if kind == ComponentKind::Service {
                        if optional_android_bool(attributes, "stopWithTask")?.unwrap_or(false) {
                            flags |= 0x0001;
                        }
                        if optional_android_bool(attributes, "isolatedProcess")?.unwrap_or(false) {
                            flags |= 0x0002;
                        }
                        if optional_android_bool(attributes, "externalService")?.unwrap_or(false) {
                            flags |= 0x0004;
                        }
                        if optional_android_bool(attributes, "useAppZygote")?.unwrap_or(false) {
                            flags |= 0x0008;
                        }
                        if optional_android_bool(attributes, "allowSharedIsolatedProcess")?
                            .unwrap_or(false)
                        {
                            flags |= 0x0010;
                        }
                    }
                    let foreground_service_type = if kind == ComponentKind::Service {
                        optional_android_u32(attributes, "foregroundServiceType")?.unwrap_or(0)
                    } else {
                        0
                    };
                    let split_name = optional_android_string(attributes, "splitName")?
                        .or_else(|| self.decoded.split_name.clone());
                    let attribution_tags = optional_android_string(attributes, "attributionTags")?
                        .map(|tags| java_split_drop_trailing(&tags, '|'))
                        .unwrap_or_default();
                    let provider = provider_authority
                        .map(|raw_authority| {
                            // An explicitly empty provider-level permission suppresses the
                            // application default. ParsedProviderImpl then normalizes that chosen
                            // empty read/write value to null.
                            let provider_permission = declared_permission.clone();
                            let read_permission =
                                match optional_android_string(attributes, "readPermission")? {
                                    Some(permission) => empty_to_none(permission),
                                    None => provider_permission
                                        .clone()
                                        .or_else(|| {
                                            self.decoded.package.application_permission.clone()
                                        })
                                        .and_then(empty_to_none),
                                };
                            let write_permission =
                                match optional_android_string(attributes, "writePermission")? {
                                    Some(permission) => empty_to_none(permission),
                                    None => provider_permission
                                        .or_else(|| {
                                            self.decoded.package.application_permission.clone()
                                        })
                                        .and_then(empty_to_none),
                                };
                            Ok::<ManifestProvider, String>(ManifestProvider {
                                authority_segments: java_split_drop_trailing(&raw_authority, ';'),
                                raw_authority,
                                read_permission,
                                write_permission,
                                grant_uri_permissions: optional_android_bool(
                                    attributes,
                                    "grantUriPermissions",
                                )?
                                .unwrap_or(false),
                                force_uri_permissions: optional_android_bool(
                                    attributes,
                                    "forceUriPermissions",
                                )?
                                .unwrap_or(false),
                                uri_permission_patterns: Vec::new(),
                                path_permissions: Vec::new(),
                                multiprocess: optional_android_bool(attributes, "multiprocess")?
                                    .unwrap_or(false),
                                init_order: optional_android_i32(attributes, "initOrder")?
                                    .unwrap_or(0),
                                syncable: optional_android_bool(attributes, "syncable")?
                                    .unwrap_or(false),
                            })
                        })
                        .transpose()?;
                    let (declared_label_res, declared_non_localized_label) =
                        optional_android_component_label(attributes)?;
                    let (label_resource_id, non_localized_label) =
                        if declared_label_res != 0 || declared_non_localized_label.is_some() {
                            (declared_label_res, declared_non_localized_label)
                        } else if let Some(target) = alias_target.as_ref() {
                            (target.label_resource_id, target.non_localized_label.clone())
                        } else {
                            (0, None)
                        };
                    let activity_screen_orientation = if let Some(target) = alias_target.as_ref() {
                        target.activity_screen_orientation
                    } else if kind == ComponentKind::Activity {
                        optional_android_u32(attributes, "screenOrientation")?
                            .unwrap_or(u32::MAX) as i32
                    } else { -1 };
                    let activity_launch_mode = if let Some(target) = alias_target.as_ref() {
                        target.activity_launch_mode
                    } else if kind == ComponentKind::Activity {
                        optional_android_u32(attributes, "launchMode")?.unwrap_or(0) as i32
                    } else { 0 };
                    let activity_document_launch_mode = if let Some(target) = alias_target.as_ref() {
                        target.activity_document_launch_mode
                    } else if kind == ComponentKind::Activity {
                        optional_android_u32(attributes, "documentLaunchMode")?.unwrap_or(0)
                            as i32
                    } else { 0 };
                    let activity_max_recents = if let Some(target) = alias_target.as_ref() {
                        target.activity_max_recents
                    } else if kind == ComponentKind::Activity {
                        // Java evaluates getDefaultAppRecentsLimitStatic as getInt's default
                        // argument even when this manifest explicitly supplies maxRecents.
                        let source = self.default_app_recents_limit.ok_or(
                            "Activity maxRecents requires the Framework static source")?;
                        let default = source()?;
                        optional_android_i32(attributes, "maxRecents")?.unwrap_or(default)
                    } else { 0 };
                    let activity_persistable_mode = if kind == ComponentKind::Activity
                        && alias_target.is_none() {
                        optional_android_u32(attributes, "persistableMode")?.unwrap_or(0) as i32
                    } else { 0 };
                    let activity_resize_mode = if let Some(target) = alias_target.as_ref() {
                        target.activity_resize_mode
                    } else if kind == ComponentKind::Activity {
                        activity_resize_mode(
                            optional_android_bool(attributes, "resizeableActivity")?,
                            self.decoded.package.resizeable_activity,
                            self.target_sdk_version.unwrap_or(0), activity_screen_orientation)
                    } else { 0 };
                    let activity_lock_task_launch_mode = if let Some(target) = alias_target.as_ref() {
                        target.activity_lock_task_launch_mode
                    } else if kind == ComponentKind::Activity {
                        optional_android_i32(attributes, "lockTaskMode")?.unwrap_or(0)
                    } else { 0 };
                    self.current_component = Some(ComponentBuilder {
                        kind,
                        class_name: class_name.clone(),
                        process_name,
                        enabled: optional_android_bool(attributes, "enabled")?.unwrap_or(true),
                        direct_boot_aware,
                        flags,
                        activity_theme_resource_id: if let Some(target) = alias_target.as_ref() {
                            target.activity_theme_resource_id
                        } else if kind == ComponentKind::Activity {
                            optional_android_resource_id(attributes, "theme")?.unwrap_or(0)
                        } else { 0 },
                        activity_launch_mode,
                        activity_soft_input_mode: if let Some(target) = alias_target.as_ref() {
                            target.activity_soft_input_mode
                        } else if kind == ComponentKind::Activity {
                            optional_android_i32(attributes, "windowSoftInputMode")?.unwrap_or(0)
                        } else { 0 },
                        activity_config_changes: if let Some(target) = alias_target.as_ref() {
                            target.activity_config_changes
                        } else if kind == ComponentKind::Activity {
                            optional_android_i32(attributes, "configChanges")?.unwrap_or(0)
                                | ((!optional_android_i32(attributes, "recreateOnConfigChanges")?
                                    .unwrap_or(0)) & 0x3)
                        } else { 0 },
                        activity_color_mode: if kind == ComponentKind::Activity
                            && alias_target.is_none() {
                            optional_android_i32(attributes, "colorMode")?.unwrap_or(0)
                        } else { 0 },
                        activity_ui_options: if let Some(target) = alias_target.as_ref() {
                            target.activity_ui_options
                        } else if matches!(kind, ComponentKind::Activity | ComponentKind::Receiver) {
                            optional_android_i32(attributes, "uiOptions")?
                                .unwrap_or(self.decoded.package.application_ui_options)
                        } else { 0 },
                        activity_required_display_category: if let Some(target) = alias_target.as_ref() {
                            target.activity_required_display_category.clone()
                        } else if matches!(kind, ComponentKind::Activity | ComponentKind::Receiver) {
                            let value = optional_android_string(attributes, "requiredDisplayCategory")?;
                            if let Some(value) = &value {
                                // FrameworkParsingPackageUtils.validateName(false,false) accepts
                                // null, empty, leading/repeated/trailing '.', but never a digit
                                // or '_' at the front of one segment. No filename checks run.
                                let mut front = true;
                                for character in value.chars() {
                                    if character.is_ascii_alphabetic() { front = false; }
                                    else if !front && (character.is_ascii_digit() || character == '_') {}
                                    else if character == '.' { front = true; }
                                    else { return Err("requiredDisplayCategory attribute can only consist of alphanumeric characters, '_', and '.'".to_owned()); }
                                }
                            }
                            value
                        } else { None },
                        activity_document_launch_mode,
                        activity_max_recents,
                        activity_persistable_mode,
                        activity_screen_orientation,
                        activity_task_affinity: if let Some(target) = alias_target.as_ref() {
                            target.activity_task_affinity.clone()
                        } else if kind == ComponentKind::Activity {
                            build_task_affinity_name(&self.decoded.package.package_name,
                                self.decoded.package.application_task_affinity.as_deref(),
                                optional_android_string(attributes, "taskAffinity")?.as_deref())?
                        } else { None },
                        activity_target_activity: alias_target.as_ref()
                            .map(|target| target.class_name.clone()),
                        activity_resize_mode,
                        activity_lock_task_launch_mode,
                        activity_requested_vr_component: if kind == ComponentKind::Activity {
                            match alias_target.as_ref() {
                                Some(target) => target.activity_requested_vr_component.clone(),
                                None => optional_android_string(attributes, "enableVrMode")?,
                            }
                        } else { None },
                        activity_rotation_animation: if kind == ComponentKind::Activity {
                            optional_android_i32(attributes, "rotationAnimation")?.unwrap_or(-1)
                        } else { -1 },
                        activity_private_flags: match alias_target.as_ref() {
                            Some(target) => target.activity_private_flags,
                            None if kind == ComponentKind::Activity => {
                                let mut flags = if optional_android_bool(attributes,
                                    "inheritShowWhenLocked")?.unwrap_or(false) { 1 } else { 0 };
                                if optional_android_bool(attributes, "playHomeTransitionSound")?
                                    .unwrap_or(true) { flags |= 2; }
                                if let Some(enabled) = optional_android_bool(attributes,
                                    "enableOnBackInvokedCallback")? {
                                    flags |= if enabled { 4 } else { 8 };
                                }
                                flags
                            },
                            None => 0,
                        },
                        activity_icon_resource_id: optional_android_resource_id(attributes, "icon")?
                            .filter(|&id| id != 0)
                            .or_else(|| alias_target.as_ref().map(|target| target.activity_icon_resource_id))
                            .unwrap_or(0),
                        activity_window_layout: alias_target.as_ref()
                            .and_then(|target| target.activity_window_layout.clone()),
                        activity_max_aspect_ratio_bits: match alias_target.as_ref() {
                            Some(target) => target.activity_max_aspect_ratio_bits,
                            None if kind == ComponentKind::Activity => parsed_aspect_ratio(
                                activity_resize_mode, optional_android_float_bits(
                                    attributes, "maxAspectRatio")?.unwrap_or((-1.0f32).to_bits()),
                                (-1.0f32).to_bits()),
                            None if kind == ComponentKind::Receiver => (-1.0f32).to_bits(),
                            None => 0,
                        },
                        activity_min_aspect_ratio_bits: match alias_target.as_ref() {
                            Some(target) => target.activity_min_aspect_ratio_bits,
                            None if kind == ComponentKind::Activity => parsed_aspect_ratio(
                                activity_resize_mode, optional_android_float_bits(
                                    attributes, "minAspectRatio")?.unwrap_or((-1.0f32).to_bits()),
                                (-1.0f32).to_bits()),
                            None if kind == ComponentKind::Receiver => (-1.0f32).to_bits(),
                            None => 0,
                        },
                        activity_parent_activity_name: parsed_parent_activity_name(
                            &self.decoded.package.package_name, &class_name,
                            optional_android_string(attributes, "parentActivityName")?,
                            alias_target.as_ref().and_then(|target|
                                target.activity_parent_activity_name.clone()))?,
                        foreground_service_type,
                        service_presentation: if kind == ComponentKind::Service {
                            let resources = presentation_resources(attributes)?;
                            (resources != ManifestPresentationResources::default())
                                .then(|| Box::new(resources))
                        } else { None },
                        activity_supports_size_changes: alias_target.as_ref()
                            .map_or(false, |target| target.activity_supports_size_changes),
                        permission,
                        meta_data: BTreeMap::new(),
                        label_resource_id,
                        non_localized_label,
                        explicit_exported: optional_android_bool(attributes, "exported")?,
                        default_exported: kind == ComponentKind::Provider
                            && self.target_sdk_version.unwrap_or(0) < 17,
                        visible_to_instant_apps,
                        authorities,
                        split_name,
                        attribution_tags,
                        provider,
                        intent_filters: Vec::new(),
                        intent_filter_presentation: Vec::new(),
                    });
                    self.decoded.package.partially_direct_boot_aware |=
                        component_direct_boot_aware.unwrap_or(false);
                }
                "library" => {
                    if let Some(name) = optional_android_string(attributes, "name")? {
                        self.decoded.package.library_names.insert(name);
                    }
                }
                "uses-library" => {
                    if let Some(name) = optional_android_string(attributes, "name")? {
                        let required =
                            optional_android_bool(attributes, "required")?.unwrap_or(true);
                        if required {
                            if self.decoded.package.uses_libraries.insert(name.clone()) {
                                self.decoded.package.uses_library_order.push(name.clone());
                            }
                            self.decoded.package.uses_optional_libraries.remove(&name);
                            self.decoded
                                .package
                                .uses_optional_library_order
                                .retain(|candidate| candidate != &name);
                        } else if !self.decoded.package.uses_libraries.contains(&name)
                            && self
                                .decoded
                                .package
                                .uses_optional_libraries
                                .insert(name.clone())
                        {
                            self.decoded.package.uses_optional_library_order.push(name);
                        }
                    }
                }
                "uses-native-library" => {
                    if let Some(name) = optional_android_string(attributes, "name")? {
                        let required =
                            optional_android_bool(attributes, "required")?.unwrap_or(true);
                        if required {
                            if self
                                .decoded
                                .package
                                .uses_native_libraries
                                .insert(name.clone())
                            {
                                self.decoded
                                    .package
                                    .uses_native_library_order
                                    .push(name.clone());
                            }
                            self.decoded
                                .package
                                .uses_optional_native_libraries
                                .remove(&name);
                            self.decoded
                                .package
                                .uses_optional_native_library_order
                                .retain(|candidate| candidate != &name);
                        } else if !self.decoded.package.uses_native_libraries.contains(&name)
                            && self
                                .decoded
                                .package
                                .uses_optional_native_libraries
                                .insert(name.clone())
                        {
                            self.decoded
                                .package
                                .uses_optional_native_library_order
                                .push(name);
                        }
                    }
                }
                "sdk-library" => {
                    let library_name = optional_android_string(attributes, "name")?
                        .ok_or_else(|| "bad sdk-library declaration without name".to_owned())?;
                    let version = optional_android_i32(attributes, "versionMajor")?.unwrap_or(-1);
                    if version < 0 {
                        return Err(format!(
                            "bad sdk-library declaration {library_name:?} version {version}"
                        ));
                    }
                    if self.decoded.package.shared_user_id.is_some() {
                        return Err("sharedUserId not allowed in SDK library".to_owned());
                    }
                    if self.decoded.package.sdk_library_name.is_some() {
                        return Err("multiple SDK libraries in one package".to_owned());
                    }
                    self.decoded.package.sdk_library_name = Some(library_name);
                    self.decoded.package.sdk_library_version_major = i64::from(version);
                }
                "static-library" => {
                    let library_name = optional_android_string(attributes, "name")?
                        .ok_or_else(|| "bad static-library declaration without name".to_owned())?;
                    let version = optional_android_i32(attributes, "version")?.unwrap_or(-1);
                    let version_major =
                        optional_android_i32(attributes, "versionMajor")?.unwrap_or(0);
                    if version < 0 {
                        return Err(format!(
                            "bad static-library declaration {library_name:?} version {version}"
                        ));
                    }
                    if self.decoded.package.shared_user_id.is_some() {
                        return Err("sharedUserId not allowed in static shared library".to_owned());
                    }
                    if self.decoded.package.static_shared_library_name.is_some() {
                        return Err("multiple static shared libraries in one package".to_owned());
                    }
                    self.decoded.package.static_shared_library = true;
                    self.decoded.package.static_shared_library_name = Some(library_name);
                    self.decoded.package.static_shared_library_version =
                        compose_long_version_code(version_major, version);
                }
                "uses-sdk-library" => {
                    let dependency = parse_versioned_library_dependency(
                        attributes,
                        "uses-sdk-library",
                        "versionMajor",
                    )?;
                    if self
                        .decoded
                        .package
                        .uses_sdk_libraries
                        .iter()
                        .any(|existing| existing.name == dependency.name)
                    {
                        return Err(format!(
                            "depending on multiple versions of SDK library {:?}",
                            dependency.name
                        ));
                    }
                    self.decoded.package.uses_sdk_libraries.push(dependency);
                }
                "uses-static-library" => {
                    let dependency = parse_versioned_library_dependency(
                        attributes,
                        "uses-static-library",
                        "version",
                    )?;
                    if self
                        .decoded
                        .package
                        .uses_static_libraries
                        .iter()
                        .any(|existing| existing.name == dependency.name)
                    {
                        return Err(format!(
                            "depending on multiple versions of static library {:?}",
                            dependency.name
                        ));
                    }
                    self.decoded.package.uses_static_libraries.push(dependency);
                }
                "profileable" => {
                    self.decoded.package.profileable_from_shell |=
                        optional_android_bool(attributes, "shell")?.unwrap_or(false);
                    self.decoded.package.profileable &=
                        optional_android_bool(attributes, "enabled")?.unwrap_or(true);
                }
                "property" => {
                    let property_name = required_android_string(attributes, "name")?;
                    let property_value = parse_meta_data_value(attributes)?.ok_or_else(||
                        "<property> requires an android:value or android:resource attribute"
                            .to_owned())?;
                    if property_name == "android.internal.PROPERTY_NO_APP_DATA_STORAGE" {
                        self.decoded.package.no_app_data_storage =
                            optional_android_bool(attributes, "value")?.unwrap_or(false);
                    }
                    let property_value = {
                            #[cfg(target_os = "android")]
                            {
                                use native_framework::native_package_manager_property::{Property, PropertyValue};
                                let value = match property_value {
                                    ManifestMetaDataValue::String(value) => PropertyValue::String(
                                        Some(value.to_utf16_vec())),
                                    ManifestMetaDataValue::Boolean(value) => PropertyValue::Boolean(value),
                                    ManifestMetaDataValue::Integer(value) => PropertyValue::Integer(value),
                                    ManifestMetaDataValue::FloatBits(value) => PropertyValue::Float(f32::from_bits(value)),
                                    ManifestMetaDataValue::Resource(value) => PropertyValue::Resource(value as i32),
                                };
                                ManifestApplicationProperty(std::sync::Arc::new(Property::from_declaration(
                                    property_name.to_utf16_vec(),
                                    value, self.decoded.package.manifest_package_name.to_utf16_vec(), None)))
                            }
                            #[cfg(not(target_os = "android"))]
                            { property_value }
                        };
                    self.decoded.package.application_properties.insert(property_name, property_value);
                }
                _ => {}
            }
        }

        if parent.as_deref() == Some("processes") {
            match name {
                "deny-permission" => update_process_internet_permission(
                    attributes,
                    &mut self.process_default_denied_permissions,
                    true,
                )?,
                "allow-permission" => update_process_internet_permission(
                    attributes,
                    &mut self.process_default_denied_permissions,
                    false,
                )?,
                "process" => {
                    if self.current_process.is_some() {
                        return Err("nested manifest process state".to_owned());
                    }
                    let process_name = build_process_name(
                        &self.decoded.package.package_name,
                        Some(&self.decoded.package.package_name),
                        optional_android_string(attributes, "process")?.as_deref(),
                    )?;
                    let process = ManifestProcessInfo {
                        name: process_name,
                        // ParsedProcessUtils allows null/empty here; ApplicationInfo falls back
                        // to the application-level class instead of treating it as an error.
                        application_class_name: optional_android_string(attributes, "name")?
                            .as_deref().and_then(|name|
                                build_component_name(&self.decoded.package.package_name, name)),
                        denied_permissions: self.process_default_denied_permissions.clone(),
                        gwp_asan_mode: optional_android_i32(attributes, "gwpAsanMode")?
                            .unwrap_or(-1),
                        memtag_mode: optional_android_i32(attributes, "memtagMode")?.unwrap_or(-1),
                        native_heap_zero_initialized: optional_android_bool(
                            attributes,
                            "nativeHeapZeroInitialized",
                        )?
                        .map(i32::from)
                        .unwrap_or(-1),
                    };
                    validate_memory_safety_modes(
                        process.gwp_asan_mode,
                        process.memtag_mode,
                        process.native_heap_zero_initialized,
                        "<process>",
                    )?;
                    self.current_process = Some(process);
                }
                _ => {}
            }
        } else if parent.as_deref() == Some("process") {
            match name {
                "deny-permission" => {
                    let process = self.current_process.as_mut().ok_or_else(|| {
                        "process deny-permission lost its process owner".to_owned()
                    })?;
                    update_process_internet_permission(
                        attributes,
                        &mut process.denied_permissions,
                        true,
                    )?;
                }
                "allow-permission" => {
                    let process = self.current_process.as_mut().ok_or_else(|| {
                        "process allow-permission lost its process owner".to_owned()
                    })?;
                    update_process_internet_permission(
                        attributes,
                        &mut process.denied_permissions,
                        false,
                    )?;
                }
                _ => {}
            }
        }

        if name == "additional-certificate"
            && matches!(
                parent.as_deref(),
                Some("uses-sdk-library") | Some("uses-static-library")
            )
        {
            if parent.as_deref() == Some("uses-static-library")
                && self.decoded.package.target_sdk_version < 27
            {
                self.stack.push(name.to_owned());
                return Ok(());
            }
            let digest = optional_android_string(attributes, "certDigest")?
                .filter(|digest| !digest.is_empty())
                .ok_or_else(|| {
                    "bad additional-certificate declaration with empty certDigest".to_owned()
                })?;
            let dependency = if parent.as_deref() == Some("uses-sdk-library") {
                self.decoded.package.uses_sdk_libraries.last_mut()
            } else {
                self.decoded.package.uses_static_libraries.last_mut()
            }
            .ok_or_else(|| "additional-certificate lost its library owner".to_owned())?;
            dependency
                .certificate_digests
                .push(normalize_certificate_digest(&digest));
        }

        if name == "intent-filter" && self.current_component.is_some() {
            if self.current_intent.is_some() {
                return Err("nested <intent-filter>".to_owned());
            }
            let (label_resource_id, non_localized_label) = optional_android_component_label(attributes)?;
            self.current_intent = Some(IntentBuilder {
                owner: IntentOwner::Component,
                filter: IntentFilter {
                    priority: optional_android_i32(attributes, "priority")?.unwrap_or(0),
                    ..IntentFilter::default()
                },
                auto_verify: optional_android_bool(attributes, "autoVerify")?.unwrap_or(false),
                label_resource_id,
                non_localized_label,
                icon: optional_android_resource_id(attributes, "icon")?.unwrap_or(0),
                round_icon: optional_android_resource_id(attributes, "roundIcon")?.unwrap_or(0),
            });
        } else if matches!(parent.as_deref(), Some("intent") | Some("intent-filter")) {
            if let Some(intent) = self.current_intent.as_mut() {
                match name {
                    "action" => {
                        intent
                            .filter
                            .actions
                            .insert(required_android_string(attributes, "name")?);
                    }
                    "category" => {
                        intent
                            .filter
                            .categories
                            .insert(required_android_string(attributes, "name")?);
                    }
                    "data" => parse_data(attributes, &mut intent.filter)?,
                    _ => {}
                }
            }
        }

        if parent.as_deref() == Some("provider") {
            match name {
                "grant-uri-permission" => {
                    if let Some(pattern) = parse_provider_path_pattern(attributes)? {
                        let provider = self
                            .current_component
                            .as_mut()
                            .and_then(|component| component.provider.as_mut())
                            .ok_or_else(|| {
                                "grant-uri-permission lost its provider owner".to_owned()
                            })?;
                        provider.uri_permission_patterns.push(pattern);
                        // AOSP turns this on even when the provider-level attribute was false.
                        provider.grant_uri_permissions = true;
                    }
                }
                "path-permission" => {
                    let common = optional_android_string(attributes, "permission")?;
                    let read_permission = optional_android_string(attributes, "readPermission")?
                        .or_else(|| common.clone());
                    let write_permission =
                        optional_android_string(attributes, "writePermission")?.or(common);
                    // Non-rigid API-34 parsing ignores declarations with no permission or path.
                    if read_permission.is_some() || write_permission.is_some() {
                        if let Some(pattern) = parse_provider_path_pattern(attributes)? {
                            let provider = self
                                .current_component
                                .as_mut()
                                .and_then(|component| component.provider.as_mut())
                                .ok_or_else(|| {
                                    "path-permission lost its provider owner".to_owned()
                                })?;
                            provider
                                .path_permissions
                                .push(ManifestProviderPathPermission {
                                    pattern,
                                    read_permission,
                                    write_permission,
                                });
                        }
                    }
                }
                _ => {}
            }
        }

        if name == "layout" && parent.as_deref() == Some("activity") {
            let layout = parse_activity_window_layout(attributes, self.parser_metrics,
                &mut self.original_callback)?;
            let component = self.current_component.as_mut()
                .ok_or("activity layout lost its component owner")?;
            component.activity_window_layout = Some(SharedManifestWindowLayout::new(layout));
        }

        if name == "meta-data"
            && matches!(
                parent.as_deref(),
                Some("application")
                    | Some("activity")
                    | Some("activity-alias")
                    | Some("receiver")
                    | Some("service")
                    | Some("provider")
            )
        {
            let meta_data_name = required_android_string(attributes, "name")?;
            let meta_data_value = parse_meta_data_value(attributes)?.ok_or_else(|| {
                "<meta-data> requires an android:value or android:resource attribute".to_owned()
            })?;
            if parent.as_deref() == Some("application") {
                self.decoded
                    .package
                    .application_meta_data
                    .insert(meta_data_name, meta_data_value);
            } else {
                let component = self
                    .current_component
                    .as_mut()
                    .ok_or_else(|| "component metadata lost its owner".to_owned())?;
                component.meta_data.insert(meta_data_name, meta_data_value);
            }
        }

        self.stack.push(name.to_owned());
        Ok(())
    }

    fn add_permission_definition(
        &mut self,
        attributes: &[Attribute],
        declaration_kind: ManifestPermissionDeclarationKind,
    ) -> Result<(), String> {
        // AndroidManifestPermissionTree has its own styleable: permission group, flags,
        // protection and maxSdkVersion attributes do not apply to a tree declaration.
        if declaration_kind == ManifestPermissionDeclarationKind::PermissionTree {
            let declared_name = required_android_string(attributes, "name")?;
            let name = build_component_name(&self.decoded.package.package_name, &declared_name)
                .ok_or_else(|| "<permission-tree> has an empty android:name".to_owned())?;
            let second_dot = name.find('.').filter(|index| *index > 0)
                .and_then(|index| name[index + 1..].find('.'));
            if second_dot.is_none() {
                return Err(format!("<permission-tree> name has less than three segments: {name}"));
            }
            self.decoded.package.defined_permissions.insert(name.clone());
            self.decoded.package.permission_definitions.push(ManifestPermissionDefinition {
                name, group: None, background_permission: None, protection_level: 0,
                flags: 0, known_certs: Vec::new(), declaration_kind,
            });
            return Ok(());
        }
        // ParsedPermissionUtils drops declarations whose finite maxSdkVersion is below the
        // running platform SDK. This source tree is Android 14 / API 34 REL.
        let max_sdk_version = optional_android_i32(attributes, "maxSdkVersion")?.unwrap_or(-1);
        if max_sdk_version != -1 && max_sdk_version < 34 {
            return Ok(());
        }

        let declared_name = required_android_string(attributes, "name")?;
        let name = build_component_name(&self.decoded.package.package_name, &declared_name)
            .ok_or_else(|| "<permission> has an empty android:name".to_owned())?;
        let group = optional_android_non_resource_string(attributes, "permissionGroup")?;
        let background_permission = if self.decoded.package.package_name == "android" {
            optional_android_non_resource_string(attributes, "backgroundPermission")?
        } else {
            None
        };
        let mut protection_level =
            optional_android_u32(attributes, "protectionLevel")?.unwrap_or(0);
        // PermissionInfo.fixProtectionLevel(PROTECTION_SIGNATURE_OR_SYSTEM).
        if protection_level == 3 {
            protection_level = 2 | 0x10;
        }
        let mut flags = optional_android_u32(attributes, "permissionFlags")?.unwrap_or(0);
        let runtime = protection_level & 0x0f == 1;
        if !runtime || self.decoded.package.package_name != "android" {
            flags &= !(0x4 | 0x8);
        } else if flags & 0x4 != 0 && flags & 0x8 != 0 {
            return Err(format!(
                "permission {name:?} cannot be both hard and soft restricted"
            ));
        }

        // Dangerous permissions may carry only appop, instant, and runtimeOnly protection flags.
        // Other protection flags require a signature or internal base, exactly as
        // ParsedPermissionUtils validates after fixing the legacy base value.
        let other_protection_flags = protection_level & !0x0f & !(0x40 | 0x1000 | 0x2000);
        let base = protection_level & 0x0f;
        if other_protection_flags != 0 && base != 2 && base != 4 {
            return Err(format!(
                "permission {name:?} has protection flags requiring signature or internal base"
            ));
        }
        let known_certs = optional_android_known_certs(attributes)?;

        let definition = ManifestPermissionDefinition {
            name: name.clone(),
            group,
            background_permission,
            protection_level,
            flags,
            known_certs,
            declaration_kind,
        };
        if let Some(previous) = self.decoded.package.permission_definitions.iter().rev()
            .find(|previous| previous.name == name)
        {
            if previous.declaration_kind != ManifestPermissionDeclarationKind::PermissionTree
                && (previous.protection_level != definition.protection_level
                    || previous.group != definition.group)
            {
                return Err(format!(
                    "malformed duplicate permission declaration {name:?}"
                ));
            }
        }
        self.decoded.package.permission_definitions.push(definition);
        self.decoded.package.defined_permissions.insert(name);
        Ok(())
    }

    fn end(&mut self, name: &str) -> Result<(), String> {
        let current = self
            .stack
            .pop()
            .ok_or_else(|| format!("unexpected </{name}>"))?;
        if current != name {
            return Err(format!("mismatched </{name}> after <{current}>"));
        }

        if name == "intent" || name == "intent-filter" {
            if let Some(intent) = self.current_intent.take() {
                match intent.owner {
                    IntentOwner::Query => {
                        validate_query_intent(&intent.filter)?;
                        self.decoded.package.queries_intents.push(intent.filter);
                    }
                    IntentOwner::Component => {
                        if !intent.filter.actions.is_empty() {
                            let component = self
                                .current_component
                                .as_mut()
                                .ok_or_else(|| "component intent lost its owner".to_owned())?;
                            if component.kind == ComponentKind::Activity {
                                // ParsedActivityUtils.parseIntentFilter propagates implicit
                                // visibility only for activities, not receivers or services.
                                // It does not set AndroidPackage's explicit-exposure bit.
                                if !component.visible_to_instant_apps
                                    && (intent.filter.categories.contains("android.intent.category.BROWSABLE")
                                        || ["android.intent.action.SEND", "android.intent.action.SENDTO",
                                            "android.intent.action.SEND_MULTIPLE"].iter()
                                            .any(|action| intent.filter.actions.contains(*action)))
                                {
                                    component.flags |= 0x0030_0000;
                                }
                                self.decoded
                                    .package
                                    .domain_verification_intent_filters
                                    .push(DomainVerificationManifestIntentFilter {
                                        auto_verify: intent.auto_verify,
                                        filter: intent.filter.clone(),
                                    });
                            }
                            component.intent_filter_presentation.push(IntentFilterPresentation {
                                label_resource_id: intent.label_resource_id,
                                non_localized_label: intent.non_localized_label,
                                icon: intent.icon,
                                round_icon: intent.round_icon,
                            });
                            component.intent_filters.push(intent.filter);
                        }
                    }
                }
            }
        }

        if name == "attribution" {
            if let Some(attribution) = self.current_attribution.take() {
                self.attributions.push(attribution);
            }
        }

        if name == "process" && self.stack.last().map(String::as_str) == Some("processes") {
            let process = self
                .current_process
                .take()
                .ok_or_else(|| "closing <process> without process state".to_owned())?;
            let process_name = process.name.clone();
            if self
                .decoded
                .package
                .processes
                .insert(process_name.clone(), process)
                .is_some()
            {
                return Err(format!(
                    "<process> specified existing name {:?}",
                    process_name
                ));
            }
        }

        if name == "application" && !self.split_manifest {
            self.add_app_details_hidden_activity()?;
            self.apply_application_aspect_defaults()?;
        }

        let parent = self.stack.last().map(String::as_str);
        if parent == Some("application")
            && matches!(
                name,
                "activity" | "activity-alias" | "receiver" | "service" | "provider"
            )
        {
            let mut component = self
                .current_component
                .take()
                .ok_or_else(|| format!("closing <{name}> without component state"))?;
            if matches!(component.kind, ComponentKind::Activity | ComponentKind::Receiver)
                && component.activity_window_layout.as_ref().map_or(true, |layout|
                    layout.affinity().is_none())
            {
                if let Some(value) = component.meta_data
                    .get("android.activity_window_layout_affinity") {
                    let affinity = native_framework::native_bundle::projected_metadata_get_string(
                        Some("android.activity_window_layout_affinity"), metadata_projection(Some(value)))
                        .map_err(|failure| {
                            self.original_failure = Some(failure);
                            "original Bundle.getString warning failed".to_owned()
                        })?.map(str::to_owned);
                    if let Some(layout) = &component.activity_window_layout {
                        layout.set_affinity(affinity);
                    } else {
                        component.activity_window_layout = Some(SharedManifestWindowLayout::new(ManifestWindowLayout {
                            width: -1, width_fraction: -1f32,
                            height: -1, height_fraction: -1f32,
                            gravity: 0, min_width: -1, min_height: -1,
                            window_layout_affinity: affinity }));
                    }
                }
            }
            let exported = component.explicit_exported.unwrap_or(match component.kind {
                ComponentKind::Provider => component.default_exported,
                _ => !component.intent_filters.is_empty(),
            });
            if component.kind == ComponentKind::Activity
                && component.intent_filters.iter().any(|filter| {
                    filter.actions.contains("android.intent.action.VIEW")
                        && filter
                            .schemes
                            .iter()
                            .any(|scheme| scheme == "http" || scheme == "https")
                })
            {
                self.decoded.package.has_domain_urls = true;
            }
            self.decoded.package.visible_to_instant_apps |= component.visible_to_instant_apps;
            for filter in &mut component.intent_filters {
                filter.shrink_to_fit();
            }
            let intent_filters = if component.intent_filters.is_empty() {
                Arc::default()
            } else {
                component.intent_filters.into()
            };
            let intent_filter_presentation = if component.intent_filter_presentation.is_empty() {
                Arc::default()
            } else {
                component.intent_filter_presentation.into()
            };
            self.decoded.package.components.push(ManifestComponent {
                kind: component.kind,
                class_name: component.class_name,
                process_name: component.process_name.into(),
                enabled: component.enabled,
                direct_boot_aware: component.direct_boot_aware,
                flags: component.flags,
                activity_theme_resource_id: component.activity_theme_resource_id,
                activity_launch_mode: component.activity_launch_mode,
                activity_soft_input_mode: component.activity_soft_input_mode,
                activity_config_changes: component.activity_config_changes,
                activity_color_mode: component.activity_color_mode,
                activity_ui_options: component.activity_ui_options,
                activity_required_display_category: component.activity_required_display_category,
                activity_document_launch_mode: component.activity_document_launch_mode,
                activity_max_recents: component.activity_max_recents,
                activity_persistable_mode: component.activity_persistable_mode,
                activity_screen_orientation: component.activity_screen_orientation,
                activity_resize_mode: component.activity_resize_mode,
                activity_lock_task_launch_mode: component.activity_lock_task_launch_mode,
                activity_requested_vr_component: component.activity_requested_vr_component,
                activity_task_affinity: component.activity_task_affinity,
                activity_target_activity: component.activity_target_activity,
                activity_rotation_animation: component.activity_rotation_animation,
                activity_private_flags: component.activity_private_flags,
                activity_icon_resource_id: component.activity_icon_resource_id,
                activity_window_layout: component.activity_window_layout,
                activity_max_aspect_ratio_bits: component.activity_max_aspect_ratio_bits,
                activity_min_aspect_ratio_bits: component.activity_min_aspect_ratio_bits,
                activity_supports_size_changes: component.activity_supports_size_changes,
                activity_parent_activity_name: component.activity_parent_activity_name,
                foreground_service_type: component.foreground_service_type,
                service_presentation: component.service_presentation,
                permission: component.permission.map(Arc::from),
                meta_data: component.meta_data.into(),
                label_resource_id: component.label_resource_id,
                non_localized_label: component.non_localized_label,
                exported,
                visible_to_instant_apps: component.visible_to_instant_apps,
                authorities: component.authorities.into_boxed_slice(),
                provider: component.provider.map(Arc::new),
                split_name: component.split_name.map(Arc::from),
                attribution_tags: component.attribution_tags.into_boxed_slice(),
                intent_filters,
                intent_filter_presentation,
            });
        }
        Ok(())
    }

    fn finish(mut self) -> Result<DecodedManifest, String> {
        if !self.root_seen || !self.stack.is_empty() {
            return Err("incomplete AndroidManifest.xml document".to_owned());
        }
        if self.current_component.is_some()
            || self.current_intent.is_some()
            || self.current_attribution.is_some()
            || self.current_process.is_some()
        {
            return Err("unterminated component, intent, attribution, or process state".to_owned());
        }
        if self.decoded.package.package_name.is_empty() {
            return Err("manifest package name is empty".to_owned());
        }
        if self.target_sdk_version.is_none() {
            self.decoded.package.min_sdk_version = 1;
            self.decoded.package.target_sdk_version = 1;
        }
        if self.attributions.len() > 10_000 {
            return Err("more than 10000 manifest attributions".to_owned());
        }
        let mut attribution_tags = BTreeSet::new();
        for attribution in &self.attributions {
            if !attribution_tags.insert(attribution.tag.clone()) {
                return Err("combination of <attribution> tags is not valid".to_owned());
            }
        }
        let mut inherited_tags = BTreeSet::new();
        for attribution in &self.attributions {
            for inherited in &attribution.inherit_from {
                if inherited
                    .as_ref()
                    .map_or(false, |tag| attribution_tags.contains(tag))
                    || !inherited_tags.insert(inherited.clone())
                {
                    return Err("combination of <attribution> tags is not valid".to_owned());
                }
            }
        }
        self.decoded.package.declares_attribution = !attribution_tags.is_empty();
        self.decoded.package.attribution_tags = attribution_tags;
        self.decoded.package.attributions = self.attributions;
        // parseBaseApkTags performs compatibility conversion after attribution validation.
        // Split APK parsing only contributes application components, not another conversion.
        if self.decoded.split_name.is_none() {
            let package = &mut self.decoded.package;
            // CompatibilityPermissionInfo.COMPAT_PERMS is ordered by descending introduction SDK.
            for (permission, sdk) in [
                ("android.permission.POST_NOTIFICATIONS", 33),
                ("android.permission.WRITE_EXTERNAL_STORAGE", 4),
                ("android.permission.READ_PHONE_STATE", 4),
            ] {
                if package.target_sdk_version >= sdk { break; }
                if self.seen_requested_permissions.insert(permission.to_owned()) {
                    package.requested_permissions.push(permission.to_owned(), 0);
                    package.implicit_permissions.push(permission.to_owned());
                }
            }
        }
        Ok(self.decoded)
    }

    fn add_app_details_hidden_activity(&mut self) -> Result<(), String> {
        // ParsingPackageUtils.parseBaseApplication appends this ParsedActivity before its
        // aspect/metadata passes. It is a package declaration, not a LauncherApps substitute.
        let package = &self.decoded.package;
        if package.static_shared_library_name.as_deref().map_or(false, |name| !name.is_empty())
            || package.sdk_library_name.as_deref().map_or(false, |name| !name.is_empty()) {
            return Ok(());
        }
        let task_affinity = build_task_affinity_name(&package.package_name,
            Some(&package.package_name), Some(":app_details"))?;
        let max_recents = self.default_app_recents_limit.ok_or(
            "AppDetailsActivity maxRecents requires the Framework static source")?()?;
        let activity = ManifestComponent {
            kind: ComponentKind::Activity,
            class_name: "android.app.AppDetailsActivity".into(),
            process_name: Arc::from(package.process_name.as_str()),
            enabled: true,
            direct_boot_aware: false,
            flags: if package.hardware_accelerated.unwrap_or(package.target_sdk_version >= 14) {
                0x0200 // ActivityInfo.FLAG_HARDWARE_ACCELERATED
            } else { 0 },
            activity_theme_resource_id: activity_input_indices::THEME_NO_DISPLAY,
            activity_launch_mode: 0,
            activity_soft_input_mode: 0,
            activity_config_changes: 3, // getActivityConfigChanges(0, 0): MCC | MNC
            activity_color_mode: 0,
            activity_ui_options: package.application_ui_options,
            activity_required_display_category: None,
            activity_document_launch_mode: 0,
            activity_max_recents: max_recents,
            activity_persistable_mode: 1, // PERSIST_NEVER
            activity_screen_orientation: -1,
            activity_resize_mode: 4, // RESIZE_MODE_FORCE_RESIZEABLE
            activity_lock_task_launch_mode: 0,
            activity_requested_vr_component: None,
            activity_task_affinity: task_affinity,
            activity_target_activity: None,
            activity_rotation_animation: -1,
            activity_private_flags: 0,
            activity_icon_resource_id: 0,
            activity_window_layout: None,
            activity_max_aspect_ratio_bits: (-1f32).to_bits(),
            activity_min_aspect_ratio_bits: (-1f32).to_bits(),
            activity_supports_size_changes: false,
            activity_parent_activity_name: None,
            foreground_service_type: 0,
            service_presentation: None,
            permission: None,
            meta_data: ManifestMetaData::default(),
            label_resource_id: 0,
            non_localized_label: None,
            exported: true,
            visible_to_instant_apps: false,
            authorities: Box::default(),
            provider: None,
            split_name: None,
            attribution_tags: Box::default(),
            intent_filters: Arc::default(),
            intent_filter_presentation: Arc::default(),
        };
        self.decoded.package.components.push(activity);
        Ok(())
    }

    fn apply_application_aspect_defaults(&mut self) -> Result<(), String> {
        // Original parseBaseApplication suffix, before parseBaseApkTags validation and
        // compatibility-permission conversion. Splits do not run this suffix again.
        let package = &mut self.decoded.package;
        let original_failure = &mut self.original_failure;
        let mut max = if package.target_sdk_version < 26 { 1.86f32.to_bits() } else { 0 };
        if f32::from_bits(package.application_max_aspect_ratio_bits) != 0.0 {
            max = package.application_max_aspect_ratio_bits;
        } else {
            max = metadata_float_bits(package.application_meta_data.get("android.max_aspect"),
                "android.max_aspect", max)
                .map_err(|failure| retain_metadata_failure(original_failure, failure))?;
        }
        for activity in package.components.iter_mut()
            .filter(|component| component.kind == ComponentKind::Activity) {
            if f32::from_bits(activity.activity_max_aspect_ratio_bits) == -1.0 {
                activity.activity_max_aspect_ratio_bits = parsed_aspect_ratio(
                    activity.activity_resize_mode, metadata_float_bits(activity.meta_data.get("android.max_aspect"),
                        "android.max_aspect", max).map_err(|failure|
                            retain_metadata_failure(original_failure, failure))?,
                        activity.activity_max_aspect_ratio_bits);
            }
        }
        // setMinAspectRatio is a separate subsequent pass. A failing max-metadata
        // warning must not observe min values already changed on preceding activities.
        let min = package.application_min_aspect_ratio_bits;
        for activity in package.components.iter_mut()
            .filter(|component| component.kind == ComponentKind::Activity) {
            if f32::from_bits(activity.activity_min_aspect_ratio_bits) == -1.0 {
                activity.activity_min_aspect_ratio_bits = parsed_aspect_ratio(
                    activity.activity_resize_mode, min, activity.activity_min_aspect_ratio_bits);
            }
        }
        // setSupportsSizeChanges follows both aspect passes. Preserve the application
        // short circuit: a true app value must not inspect or warn on component values.
        const NAME: &str = "android.supports_size_changes";
        let supports = native_framework::native_bundle::projected_metadata_get_boolean(
            Some(NAME), metadata_projection(package.application_meta_data.get(NAME)), false)
            .map_err(|failure| retain_metadata_failure(original_failure, failure))?;
        for activity in package.components.iter_mut()
            .filter(|component| component.kind == ComponentKind::Activity) {
            if supports || native_framework::native_bundle::projected_metadata_get_boolean(
                Some(NAME), metadata_projection(activity.meta_data.get(NAME)), false)
                .map_err(|failure| retain_metadata_failure(original_failure, failure))? {
                activity.activity_supports_size_changes = true;
            }
        }
        Ok(())
    }
}

fn default_manifest_parser_metrics() -> Option<(f32, f32, f32)> {
    #[cfg(target_os = "android")]
    {
        let metrics = native_framework::native_display_metrics::DisplayMetrics::default();
        Some((metrics.density, metrics.scaled_density, metrics.xdpi))
    }
    #[cfg(not(target_os = "android"))]
    { None }
}

// TypedArray.getFloat defaults only for TYPE_NULL. ParsedActivity explicitly type-checks
// its own aspect attributes; non-float declarations there are ignored, not coerced.
fn attribute<'a>(attributes: &'a [Attribute], namespace: &str, name: &str)
    -> Option<&'a Attribute> {
    attributes.iter().find(|value| value.namespace_uri == namespace && value.name == name)
}
fn optional_android_float_bits(attributes: &[Attribute], name: &str)
    -> Result<Option<u32>, String> {
    match attribute(attributes, ANDROID_NAMESPACE, name) {
        None | Some(Attribute { value: AttributeValue::Null, .. }) => Ok(None),
        Some(Attribute { value: AttributeValue::Integer(bits), data_type: TYPE_FLOAT, .. }) =>
            Ok(Some(*bits)),
        Some(_) => Ok(None),
    }
}

fn application_float_bits(attributes: &[Attribute], name: &str)
    -> Result<u32, native_framework::native_handler_runtime::CallbackFailure> {
    let value = match attribute(attributes, ANDROID_NAMESPACE, name) {
        None => return Ok(0),
        Some(value) if value.data_type == TYPE_NULL => return Ok(0),
        Some(value) => value,
    };
    if value.data_type == TYPE_FLOAT { return Ok(value.data); }
    if (TYPE_FIRST_INT..=TYPE_LAST_INT).contains(&value.data_type) {
        return Ok((value.data as i32 as f32).to_bits());
    }
    let text = if value.data_type == TYPE_STRING {
        match &value.value {
            AttributeValue::String(text) => Some(text.clone()),
            _ => None,
        }
    } else {
        native_framework::native_framework_resources::typed_value::coerce_to_string(
            value.data_type as u8, value.data)
            .map_err(native_framework::native_handler_runtime::CallbackFailure::new)?
    };
    match text {
        Some(text) => {
            native_framework::native_strictmode_runtime::NativeStrictMode::note_resource_mismatch(
                value.typed_value_string()).map_err(|error| error.into_callback_failure())?;
            native_framework::native_floating_decimal::parse(&text).map(f32::to_bits).map_err(|error| {
                native_throwable_sdk::number_format_message(
                    Some(&error.0.to_utf16_vec()))
            })
        }
        None => Err(native_throwable_sdk::runtime_exception_message(
            Some(&format!("getFloat of bad type: 0x{:x}", value.data_type)
                .to_utf16_vec())))
    }
}

impl Attribute {
    fn typed_value_string(&self) -> String {
        let string = match &self.value {
            AttributeValue::String(value) => Some(value.as_str()),
            _ => None,
        };
        native_framework::native_framework_resources::typed_value::describe(
            self.data_type, self.data, string, self.asset_cookie, self.resolved_resource_id)
    }
}

fn parsed_aspect_ratio(resize: i32, bits: u32, unchanged: u32) -> u32 {
    let value = f32::from_bits(bits);
    if matches!(resize, 1 | 2) || (value < 1.0 && value != 0.0) { unchanged }
    else { bits }
}
#[allow(clippy::result_large_err)]
fn metadata_float_bits(value: Option<&ManifestMetaDataValue>, name: &str,
    fallback: u32) -> Result<u32, native_framework::native_log_wtf::LogPrintFailure> {
    native_framework::native_bundle::projected_metadata_get_float(Some(name),
        metadata_projection(value), f32::from_bits(fallback)).map(f32::to_bits)
}
fn metadata_projection(value: Option<&ManifestMetaDataValue>)
    -> native_framework::native_bundle::ProjectedMetadataValue<'_> {
    use native_framework::native_bundle::ProjectedMetadataValue as Value;
    match value {
        None => Value::Absent,
        Some(ManifestMetaDataValue::String(value)) => Value::String(value),
        Some(ManifestMetaDataValue::Boolean(value)) => Value::Boolean(*value),
        Some(ManifestMetaDataValue::Integer(value)) => Value::Integer(*value),
        Some(ManifestMetaDataValue::Resource(value)) => Value::Resource(*value),
        Some(ManifestMetaDataValue::FloatBits(value)) => Value::FloatBits(*value),
    }
}
fn retain_metadata_failure(target: &mut Option<native_framework::native_log_wtf::LogPrintFailure>,
    failure: native_framework::native_log_wtf::LogPrintFailure) -> String {
    *target = Some(failure);
    "original Bundle.getFloat warning failed".to_owned()
}
fn parsed_parent_activity_name(package: &str, activity: &str, declared: Option<String>,
    inherited: Option<String>) -> Result<Option<String>, String> {
    match declared {
        None => Ok(inherited),
        Some(name) => match build_component_name(package, &name) {
            Some(expanded) => Ok(Some(expanded)),
            None => {
                let _ = native_framework::native_log_output::error_record(native_framework::native_log_output::SYSTEM,
                    "PackageParsing", &format!(
                        "Activity {activity} specified invalid parentActivityName {name}"));
                Ok(inherited)
            }
        },
    }
}
fn parse_activity_window_layout(attributes: &[Attribute], metrics: Option<(f32, f32, f32)>,
    failure: &mut Option<native_framework::native_handler_runtime::CallbackFailure>)
    -> Result<ManifestWindowLayout, String> {
    let width_attribute = attribute(attributes, ANDROID_NAMESPACE, "defaultWidth");
    let height_attribute = attribute(attributes, ANDROID_NAMESPACE, "defaultHeight");
    let width = match width_attribute {
        Some(value) if value.data_type == 5 =>
            layout_dimension(attributes, "defaultWidth", metrics,
                activity_input_indices::ANDROIDMANIFESTLAYOUT_DEFAULTWIDTH)
                .map_err(|error| retain_typed_array_failure(failure, error))?,
        _ => -1,
    };
    let height = match height_attribute {
        Some(value) if value.data_type == 5 =>
            layout_dimension(attributes, "defaultHeight", metrics,
                activity_input_indices::ANDROIDMANIFESTLAYOUT_DEFAULTHEIGHT)
                .map_err(|error| retain_typed_array_failure(failure, error))?,
        _ => -1,
    };
    Ok(ManifestWindowLayout { width,
        width_fraction: layout_fraction(width_attribute)?, height,
        height_fraction: layout_fraction(height_attribute)?,
        gravity: optional_android_i32(attributes, "gravity")?.unwrap_or(0x11),
        min_width: layout_dimension(attributes, "minWidth", metrics,
            activity_input_indices::ANDROIDMANIFESTLAYOUT_MINWIDTH)
            .map_err(|error| retain_typed_array_failure(failure, error))?,
        min_height: layout_dimension(attributes, "minHeight", metrics,
            activity_input_indices::ANDROIDMANIFESTLAYOUT_MINHEIGHT)
            .map_err(|error| retain_typed_array_failure(failure, error))?,
        window_layout_affinity: optional_android_string(attributes, "windowLayoutAffinity")? })
}
fn layout_dimension(attributes: &[Attribute], name: &str,
    metrics: Option<(f32, f32, f32)>, index: usize)
    -> Result<i32, native_framework::native_handler_runtime::CallbackFailure> {
    let value = match attribute(attributes, ANDROID_NAMESPACE, name) {
        None | Some(Attribute { value: AttributeValue::Null, .. }) => return Ok(-1),
        Some(value) => value,
    };
    if value.data_type != 5 {
        let message = if value.data_type == 2 {
            format!("Failed to resolve attribute at index {index}: {}, theme=null",
                value.typed_value_string())
        } else {
            format!("Can't convert value at index {index} to dimension: type=0x{:x}, theme=null",
                value.data_type)
        };
        return Err(native_throwable_sdk::unsupported_operation_message(
            Some(&message.to_utf16_vec())));
    }
    let bits = value.data;
    let (density, scaled, xdpi) = metrics.ok_or_else(||
        native_framework::native_handler_runtime::CallbackFailure::new(
            ManifestParserMetricsUnpaired))?;
    #[cfg(target_os = "android")]
    {
        use native_framework::native_framework_resources::typed_value;
        let pixels = typed_value::apply_dimension_without_font_converter(bits & 0xf,
            typed_value::complex_to_float(bits), density, scaled, xdpi);
        Ok(typed_value::complex_to_dimension_pixel_size(bits, pixels))
    }
    #[cfg(not(target_os = "android"))]
    { let _ = (bits, density, scaled, xdpi);
      Err(native_framework::native_handler_runtime::CallbackFailure::new(
          ManifestParserMetricsUnpaired)) }
}
fn retain_typed_array_failure(
    target: &mut Option<native_framework::native_handler_runtime::CallbackFailure>,
    failure: native_framework::native_handler_runtime::CallbackFailure) -> String {
    *target = Some(failure);
    "original TypedArray dimension read failed".to_owned()
}
#[derive(Debug)]
struct ManifestParserMetricsUnpaired;
impl fmt::Display for ManifestParserMetricsUnpaired {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Host manifest dimension requires the original parser metrics owner")
    }
}
impl std::error::Error for ManifestParserMetricsUnpaired {}
fn layout_fraction(value: Option<&Attribute>) -> Result<f32, String> {
    let bits = match value {
        Some(Attribute { value: AttributeValue::Integer(bits), data_type: 6, .. }) => *bits,
        _ => return Ok(-1.0),
    };
    #[cfg(target_os = "android")]
    { Ok(native_framework::native_framework_resources::typed_value::complex_to_fraction(
        bits, 1.0, 1.0)) }
    #[cfg(not(target_os = "android"))]
    { let _ = bits; Err("Host WindowLayout fraction conversion is not paired".into()) }
}

fn parse_data(attributes: &[Attribute], filter: &mut IntentFilter) -> Result<(), String> {
    if let Some(value) = optional_android_string(attributes, "mimeType")? {
        validate_mime_type(&value)?;
        push_unique(&mut filter.mime_types, value);
    }
    if let Some(value) = optional_android_string(attributes, "scheme")? {
        push_unique(&mut filter.schemes, value);
    }
    if let Some(host) = optional_android_string(attributes, "host")? {
        let port = optional_android_string(attributes, "port")?
            .map(|value| {
                value
                    .parse::<i32>()
                    .map_err(|_| format!("invalid intent-filter port {value:?}"))
            })
            .transpose()?;
        filter.authorities.push(DataAuthority { host, port });
    }
    add_pattern(attributes, "path", PatternKind::Literal, &mut filter.paths)?;
    add_pattern(
        attributes,
        "pathPrefix",
        PatternKind::Prefix,
        &mut filter.paths,
    )?;
    add_pattern(
        attributes,
        "pathPattern",
        PatternKind::SimpleGlob,
        &mut filter.paths,
    )?;
    add_pattern(
        attributes,
        "pathAdvancedPattern",
        PatternKind::AdvancedGlob,
        &mut filter.paths,
    )?;
    add_pattern(
        attributes,
        "pathSuffix",
        PatternKind::Suffix,
        &mut filter.paths,
    )?;
    add_pattern(
        attributes,
        "ssp",
        PatternKind::Literal,
        &mut filter.scheme_specific_parts,
    )?;
    add_pattern(
        attributes,
        "sspPrefix",
        PatternKind::Prefix,
        &mut filter.scheme_specific_parts,
    )?;
    add_pattern(
        attributes,
        "sspPattern",
        PatternKind::SimpleGlob,
        &mut filter.scheme_specific_parts,
    )?;
    add_pattern(
        attributes,
        "sspAdvancedPattern",
        PatternKind::AdvancedGlob,
        &mut filter.scheme_specific_parts,
    )?;
    add_pattern(
        attributes,
        "sspSuffix",
        PatternKind::Suffix,
        &mut filter.scheme_specific_parts,
    )?;
    Ok(())
}

fn add_pattern(
    attributes: &[Attribute],
    name: &str,
    kind: PatternKind,
    output: &mut Vec<DataPattern>,
) -> Result<(), String> {
    if let Some(value) = optional_android_string(attributes, name)? {
        if kind == PatternKind::AdvancedGlob {
            validate_advanced_glob(&value)
                .map_err(|error| format!("invalid {name}={value:?}: {error}"))?;
        }
        output.push(DataPattern { kind, value });
    }
    Ok(())
}

fn validate_query_intent(filter: &IntentFilter) -> Result<(), String> {
    if filter.actions.is_empty() && filter.mime_types.is_empty() && filter.schemes.is_empty() {
        return Err("<queries><intent> must contain action, MIME type, or scheme".to_owned());
    }
    if filter.actions.len() > 1
        || filter.mime_types.len() > 1
        || filter.schemes.len() > 1
        || filter.authorities.len() > 1
    {
        return Err(
            "<queries><intent> exceeds one action/type/scheme/host PackageParser limit".to_owned(),
        );
    }
    Ok(())
}

fn validate_mime_type(value: &str) -> Result<(), String> {
    let Some(slash) = value.find('/') else {
        return Err(format!("malformed MIME type {value:?}"));
    };
    if slash == 0 || slash + 1 >= value.len() || value[slash + 1..].contains('/') {
        return Err(format!("malformed MIME type {value:?}"));
    }
    Ok(())
}

fn push_unique(values: &mut Vec<String>, value: String) {
    if !values.contains(&value) {
        values.push(value);
    }
}

fn split_authorities(value: &str) -> Vec<String> {
    value
        .split(';')
        .filter(|authority| !authority.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Java `String.split(String)` with a one-character literal delimiter and limit zero.
/// Java returns the original empty string as one element, but otherwise removes every trailing
/// empty element. Leading and intermediate empties are observable by ComponentResolver.
fn java_split_drop_trailing(value: &str, delimiter: char) -> Vec<String> {
    if value.is_empty() {
        return vec![String::new()];
    }
    let mut parts = value
        .split(delimiter)
        .map(str::to_owned)
        .collect::<Vec<_>>();
    while parts.last().map(String::is_empty).unwrap_or(false) {
        parts.pop();
    }
    parts
}

fn empty_to_none(value: String) -> Option<String> {
    (!value.is_empty()).then_some(value)
}

/// ParsedProviderUtils chooses the first present path form in this exact priority order.
fn parse_provider_path_pattern(attributes: &[Attribute]) -> Result<Option<DataPattern>, String> {
    for (name, kind) in [
        ("pathAdvancedPattern", PatternKind::AdvancedGlob),
        ("pathPattern", PatternKind::SimpleGlob),
        ("pathPrefix", PatternKind::Prefix),
        ("pathSuffix", PatternKind::Suffix),
        ("path", PatternKind::Literal),
    ] {
        if let Some(value) = optional_android_string(attributes, name)? {
            if kind == PatternKind::AdvancedGlob {
                validate_advanced_glob(&value)
                    .map_err(|error| format!("invalid {name}={value:?}: {error}"))?;
            }
            return Ok(Some(DataPattern { kind, value }));
        }
    }
    Ok(None)
}

fn parse_meta_data_value(
    attributes: &[Attribute],
) -> Result<Option<ManifestMetaDataValue>, String> {
    if let Some(resource) = attributes.iter().find(|attribute| {
        attribute.namespace_uri == ANDROID_NAMESPACE && attribute.name == "resource"
    }) {
        // ParsingPackageUtils.parseMetaData uses TypedValue.resourceId before inspecting the
        // resolved value. Complex resources such as @array need no scalar resolution here;
        // their original ID is the metadata value consumed by the component and its clients.
        if resource.was_reference && resource.reference_id != 0 {
            return Ok(Some(ManifestMetaDataValue::Resource(resource.reference_id)));
        }
        if matches!(&resource.value, AttributeValue::Unresolved) {
            return Err("metadata resource has unresolved resource".to_owned());
        }
    }

    let Some(value) = attributes.iter().find(|attribute| {
        attribute.namespace_uri == ANDROID_NAMESPACE && attribute.name == "value"
    }) else {
        return Ok(None);
    };
    match &value.value {
        AttributeValue::String(value) => Ok(Some(ManifestMetaDataValue::String(value.clone()))),
        AttributeValue::Integer(bits) if value.data_type == TYPE_INT_BOOLEAN => {
            Ok(Some(ManifestMetaDataValue::Boolean(*bits != 0)))
        }
        AttributeValue::Integer(bits) if value.data_type == TYPE_FLOAT => {
            Ok(Some(ManifestMetaDataValue::FloatBits(*bits)))
        }
        AttributeValue::Integer(bits)
            if (TYPE_FIRST_INT..=TYPE_LAST_INT).contains(&value.data_type) =>
        {
            Ok(Some(ManifestMetaDataValue::Integer(*bits as i32)))
        }
        AttributeValue::Null => Ok(None),
        AttributeValue::Unresolved => Err("metadata value has unresolved resource".to_owned()),
        // API-34's non-rigid parser ignores unsupported TypedValue kinds.
        AttributeValue::Integer(_) => Ok(None),
    }
}

fn decode_hex(value: &str, label: &str) -> Result<Vec<u8>, String> {
    if value.len() % 2 != 0 {
        return Err(format!("{label} has odd hexadecimal length"));
    }
    value
        .as_bytes()
        .chunks_exact(2)
        .map(|pair| {
            let high = hex_nibble(pair[0])
                .ok_or_else(|| format!("{label} contains non-hexadecimal input"))?;
            let low = hex_nibble(pair[1])
                .ok_or_else(|| format!("{label} contains non-hexadecimal input"))?;
            Ok((high << 4) | low)
        })
        .collect()
}

fn hex_nibble(value: u8) -> Option<u8> {
    match value {
        b'0'..=b'9' => Some(value - b'0'),
        b'a'..=b'f' => Some(value - b'a' + 10),
        b'A'..=b'F' => Some(value - b'A' + 10),
        _ => None,
    }
}

fn parse_package_verifier(
    attributes: &[Attribute],
) -> Result<Option<ManifestPackageVerifier>, String> {
    let Some(package_name) = optional_android_string(attributes, "name")? else {
        return Ok(None);
    };
    if package_name.is_empty() {
        return Ok(None);
    }
    let Some(encoded_public_key) = optional_android_string(attributes, "publicKey")? else {
        return Ok(None);
    };

    // `android.util.Base64.DEFAULT` accepts ASCII formatting whitespace. The Rust engine's
    // STANDARD profile is otherwise the same padded alphabet, so remove exactly that formatting
    // before decoding and preserve every non-whitespace invalid byte as a parse rejection.
    let compact_public_key = encoded_public_key
        .bytes()
        .filter(|byte| !matches!(byte, b' ' | b'\t' | b'\r' | b'\n'))
        .collect::<Vec<_>>();
    let Ok(public_key_der) = BASE64_STANDARD.decode(compact_public_key) else {
        return Ok(None);
    };
    let Ok(public_key) = PKey::public_key_from_der(&public_key_der) else {
        return Ok(None);
    };
    if !matches!(
        public_key.id(),
        PublicKeyId::RSA | PublicKeyId::EC | PublicKeyId::DSA
    ) {
        return Ok(None);
    }
    let Ok(public_key_der) = public_key.public_key_to_der() else {
        return Ok(None);
    };
    Ok(Some(ManifestPackageVerifier {
        package_name,
        public_key_der,
    }))
}

fn validate_manifest_name(
    name: &str,
    require_separator: bool,
    require_filename: bool,
) -> Result<(), String> {
    if name.is_empty() {
        return Err("name is empty".to_owned());
    }
    let mut has_separator = false;
    let mut at_segment_start = true;
    for character in name.chars() {
        if character.is_ascii_alphabetic() {
            at_segment_start = false;
        } else if !at_segment_start && (character.is_ascii_digit() || character == '_') {
        } else if character == '.' {
            has_separator = true;
            at_segment_start = true;
        } else {
            return Err(format!("bad character {character:?}"));
        }
    }
    if at_segment_start {
        return Err("name ends with an empty segment".to_owned());
    }
    if require_filename && name.len() > 223 {
        return Err("name exceeds Android's 223-byte filename limit".to_owned());
    }
    if require_separator && !has_separator {
        return Err("name must have at least one '.' separator".to_owned());
    }
    Ok(())
}

/// API-34 `ApkLiteParseUtils.separateAndValidateSplitTypes` without retaining the Java nullable
/// collection shape. An absent or empty attribute becomes an empty set; a present whitespace-only
/// value remains invalid, and Java's zero-limit split semantics discard trailing empty entries.
fn parse_split_types(value: Option<&str>) -> Result<BTreeSet<String>, String> {
    let Some(value) = value.filter(|value| !value.is_empty()) else {
        return Ok(BTreeSet::new());
    };
    let value = value.trim();
    let mut values = value.split(',').collect::<Vec<_>>();
    if !value.is_empty() {
        while values.last() == Some(&"") {
            values.pop();
        }
    }
    let mut result = BTreeSet::new();
    for value in values {
        let split_type = value.trim();
        validate_manifest_name(split_type, false, true)
            .map_err(|error| format!("invalid manifest split types: {error}"))?;
        result.insert(split_type.to_owned());
    }
    Ok(result)
}

/// Validates an Android package name with the same root-manifest rules used by Package parsing.
/// `android` is the sole platform-package exception to the separator requirement.
pub fn validate_android_package_name(name: &str) -> Result<(), String> {
    validate_manifest_name(name, name != "android", true)
}

fn required_android_string(attributes: &[Attribute], name: &str) -> Result<String, String> {
    required_string(attributes, ANDROID_NAMESPACE, name)
}

fn optional_android_string(attributes: &[Attribute], name: &str) -> Result<Option<String>, String> {
    optional_string(attributes, ANDROID_NAMESPACE, name)
}

fn require_android_resource_reference(attributes: &[Attribute], name: &str) -> Result<u32, String> {
    let attribute = attributes
        .iter()
        .find(|attribute| attribute.namespace_uri == ANDROID_NAMESPACE && attribute.name == name)
        .ok_or_else(|| format!("missing resource attribute {name:?}"))?;
    if !attribute.was_reference || attribute.reference_id == 0 {
        return Err(format!(
            "attribute {name:?} is not a non-null resource reference"
        ));
    }
    Ok(attribute.reference_id)
}

fn optional_android_non_resource_string(
    attributes: &[Attribute],
    name: &str,
) -> Result<Option<String>, String> {
    let Some(attribute) = attributes.iter().find(|attribute| {
        attribute.namespace_uri == ANDROID_NAMESPACE && attribute.name == name
    }) else {
        return Ok(None);
    };
    if attribute.was_reference {
        return Ok(None);
    }
    match &attribute.value {
        AttributeValue::String(value) => Ok(Some(value.clone())),
        AttributeValue::Null => Ok(None),
        AttributeValue::Unresolved => Err(format!("attribute {name:?} has unresolved resource")),
        AttributeValue::Integer(value) => {
            Err(format!("attribute {name:?} is integer {value}, not string"))
        }
    }
}

/// Resolves `android:knownCerts` exactly as `ParsedPermissionUtils`: an inline or string
/// resource contributes one certificate, while a string-array resource contributes each item in
/// resource order. The parser normalizes digest spelling with Java's US-uppercase behavior and
/// suppresses duplicates without sorting them.
fn optional_android_known_certs(attributes: &[Attribute]) -> Result<Vec<String>, String> {
    let Some(attribute) = attributes.iter().find(|attribute| {
        attribute.namespace_uri == ANDROID_NAMESPACE && attribute.name == "knownCerts"
    }) else {
        return Ok(Vec::new());
    };

    let values: Vec<String> = if let Some(values) = &attribute.string_array {
        values.clone()
    } else {
        match &attribute.value {
            AttributeValue::String(value) => vec![value.clone()],
            AttributeValue::Null => Vec::new(),
            AttributeValue::Unresolved => {
                return Err("attribute \"knownCerts\" has unresolved resource".to_owned())
            }
            AttributeValue::Integer(value) if attribute.was_reference => {
                return Err(format!(
                    "knownCerts resource {:#x} did not resolve to a string or string-array",
                    attribute.reference_id.max(*value)
                ))
            }
            AttributeValue::Integer(value) => {
                return Err(format!(
                    "attribute \"knownCerts\" is integer {value}, not string"
                ))
            }
        }
    };

    let mut normalized = Vec::with_capacity(values.len());
    for value in values {
        // `ParsedPermissionImpl` uses `toUpperCase(Locale.US)`. Certificate digests are ASCII,
        // so this is the same normalization without accepting locale-dependent process state.
        let value = value.to_ascii_uppercase();
        if !normalized.contains(&value) {
            normalized.push(value);
        }
    }
    Ok(normalized)
}

fn known_activity_embedding_certs(attributes: &[Attribute]) -> Result<Vec<String>, String> {
    let Some(attribute) = attributes.iter().find(|attribute| {
        attribute.namespace_uri == ANDROID_NAMESPACE && attribute.name == "knownActivityEmbeddingCerts"
    }) else { return Ok(Vec::new()); };

    if let Some(certs) = &attribute.string_array {
        if certs.is_empty() {
            return Err("Defined a knownActivityEmbeddingCerts attribute but the provided resource is null".to_owned());
        }
        let mut unique = BTreeSet::new();
        for cert in certs {
            if !unique.insert(cert) {
                return Err(format!("duplicate element: {cert}"));
            }
        }
        return Ok(certs.clone());
    }

    match &attribute.value {
        AttributeValue::Null => Ok(Vec::new()),
        AttributeValue::String(cert) if attribute.was_reference || !cert.is_empty() => {
            Ok(vec![cert.clone()])
        }
        _ => Err(if attribute.was_reference {
            "Defined a knownActivityEmbeddingCerts attribute but the provided resource is null"
        } else {
            "Defined a knownActivityEmbeddingCerts attribute but the provided string is empty"
        }.to_owned()),
    }
}

fn build_component_name(package_name: &str, declared_name: &str) -> Option<String> {
    let first = declared_name.chars().next()?;
    if first == '.' {
        Some(format!("{package_name}{declared_name}"))
    } else if declared_name.contains('.') {
        Some(declared_name.to_owned())
    } else {
        Some(format!("{package_name}.{declared_name}"))
    }
}

fn build_process_name(
    package_name: &str,
    default_process_name: Option<&str>,
    declared_name: Option<&str>,
) -> Result<String, String> {
    let Some(declared_name) = declared_name.filter(|name| !name.is_empty()) else {
        return Ok(default_process_name.unwrap_or(package_name).to_owned());
    };
    if let Some(private_name) = declared_name.strip_prefix(':') {
        if private_name.is_empty() {
            return Err(format!(
                "bad process name {declared_name:?} in package {package_name:?}: must be at least two characters"
            ));
        }
        validate_manifest_name(private_name, false, false).map_err(|error| {
            format!("invalid process name {declared_name:?} in package {package_name:?}: {error}")
        })?;
        return Ok(format!("{package_name}{declared_name}"));
    }
    if declared_name != "system" {
        validate_manifest_name(declared_name, true, false).map_err(|error| {
            format!("invalid process name {declared_name:?} in package {package_name:?}: {error}")
        })?;
    }
    Ok(declared_name.to_owned())
}

/// ComponentParseUtils.buildTaskAffinityName: absent inherits, explicit empty is Java null,
/// private names are package-prefixed, and nonempty absolute names retain parser validation.
fn build_task_affinity_name(package_name: &str, default_affinity: Option<&str>,
    declared_name: Option<&str>) -> Result<Option<String>, String> {
    let Some(declared_name) = declared_name else {
        return Ok(default_affinity.map(str::to_owned));
    };
    if declared_name.is_empty() { return Ok(None); }
    if let Some(private_name) = declared_name.strip_prefix(':') {
        if private_name.is_empty() {
            return Err(format!("bad taskAffinity name {declared_name:?} in package \
                {package_name:?}: must be at least two characters"));
        }
        validate_manifest_name(private_name, false, false).map_err(|error| format!(
            "invalid taskAffinity name {declared_name:?} in package {package_name:?}: {error}"))?;
        return Ok(Some(format!("{package_name}{declared_name}")));
    }
    if declared_name != "system" {
        validate_manifest_name(declared_name, true, false).map_err(|error| format!(
            "invalid taskAffinity name {declared_name:?} in package {package_name:?}: {error}"))?;
    }
    Ok(Some(declared_name.to_owned()))
}

fn required_string(
    attributes: &[Attribute],
    namespace: &str,
    name: &str,
) -> Result<String, String> {
    optional_string(attributes, namespace, name)?
        .filter(|value| !value.is_empty())
        .ok_or_else(|| format!("missing non-empty attribute {name:?}"))
}

fn optional_string(
    attributes: &[Attribute],
    namespace: &str,
    name: &str,
) -> Result<Option<String>, String> {
    let Some(attribute) = attributes
        .iter()
        .find(|attribute| attribute.namespace_uri == namespace && attribute.name == name)
    else {
        return Ok(None);
    };
    match &attribute.value {
        AttributeValue::String(value) => Ok(Some(value.clone())),
        AttributeValue::Null => Ok(None),
        AttributeValue::Unresolved => Err(format!("attribute {name:?} has unresolved resource")),
        AttributeValue::Integer(value) => {
            Err(format!("attribute {name:?} is integer {value}, not string"))
        }
    }
}

fn optional_android_bool(attributes: &[Attribute], name: &str) -> Result<Option<bool>, String> {
    optional_bool(attributes, ANDROID_NAMESPACE, name)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ResourceOrBool {
    Resource(u32),
    Bool(bool),
}

fn optional_android_resource_or_bool(
    attributes: &[Attribute],
    name: &str,
) -> Result<Option<ResourceOrBool>, String> {
    let Some(attribute) = attributes.iter().find(|attribute| {
        attribute.namespace_uri == ANDROID_NAMESPACE && attribute.name == name
    }) else {
        return Ok(None);
    };
    if attribute.was_reference {
        if attribute.reference_id == 0 {
            return Err(format!("resource attribute {name:?} is null"));
        }
        return Ok(Some(ResourceOrBool::Resource(attribute.reference_id)));
    }
    match &attribute.value {
        AttributeValue::Integer(value) => Ok(Some(ResourceOrBool::Bool(*value != 0))),
        AttributeValue::String(value) if value == "true" => Ok(Some(ResourceOrBool::Bool(true))),
        AttributeValue::String(value) if value == "false" => Ok(Some(ResourceOrBool::Bool(false))),
        AttributeValue::Null => Ok(None),
        AttributeValue::Unresolved => Err(format!("attribute {name:?} has unresolved resource")),
        AttributeValue::String(value) => {
            Err(format!("invalid resource-or-boolean {name:?}={value:?}"))
        }
    }
}

fn optional_android_resource_id(
    attributes: &[Attribute],
    name: &str,
) -> Result<Option<u32>, String> {
    let Some(attribute) = attributes.iter().find(|attribute| {
        attribute.namespace_uri == ANDROID_NAMESPACE && attribute.name == name
    }) else {
        return Ok(None);
    };
    if attribute.was_reference && attribute.reference_id != 0 {
        return Ok(Some(attribute.reference_id));
    }
    match &attribute.value {
        AttributeValue::Null => Ok(None),
        AttributeValue::Unresolved => Err(format!("attribute {name:?} has unresolved resource")),
        _ => Err(format!(
            "attribute {name:?} is not a non-null resource reference"
        )),
    }
}

// ParsedComponentUtils.parseComponent uses TypedArray.peekValue for android:label. A resource
// reference remains a resource ID until PackageItemInfo.loadLabel, while a literal becomes its
// nonLocalizedLabel. Do not resolve the label during Package scan: the later PM/Resources call is
// observable and may use a different configuration.
fn optional_android_component_label(
    attributes: &[Attribute],
) -> Result<(u32, Option<String>), String> {
    let Some(attribute) = attributes.iter().find(|attribute| {
        attribute.namespace_uri == ANDROID_NAMESPACE && attribute.name == "label"
    }) else {
        return Ok((0, None));
    };
    if attribute.was_reference && attribute.reference_id != 0 {
        return Ok((attribute.reference_id, None));
    }
    match &attribute.value {
        AttributeValue::String(value) => Ok((0, Some(value.clone()))),
        AttributeValue::Integer(value) => Ok((0, Some(value.to_string()))),
        AttributeValue::Null => Ok((0, None)),
        AttributeValue::Unresolved => {
            Err("android:label has an unresolved resource".to_owned())
        }
    }
}

fn optional_bool(
    attributes: &[Attribute],
    namespace: &str,
    name: &str,
) -> Result<Option<bool>, String> {
    let Some(attribute) = attributes.iter().find(|attribute| {
        attribute.namespace_uri == namespace && attribute.name == name
    }) else {
        return Ok(None);
    };
    match &attribute.value {
        AttributeValue::Integer(value) => Ok(Some(*value != 0)),
        AttributeValue::String(value) if value == "true" => Ok(Some(true)),
        AttributeValue::String(value) if value == "false" => Ok(Some(false)),
        AttributeValue::Null => Ok(None),
        AttributeValue::Unresolved => Err(format!("boolean {name:?} has unresolved resource")),
        AttributeValue::String(value) => Err(format!("invalid boolean {name:?}={value:?}")),
    }
}

fn optional_android_i32(attributes: &[Attribute], name: &str) -> Result<Option<i32>, String> {
    let Some(attribute) = attributes.iter().find(|attribute| {
        attribute.namespace_uri == ANDROID_NAMESPACE && attribute.name == name
    }) else {
        return Ok(None);
    };
    match &attribute.value {
        AttributeValue::Integer(value) => Ok(Some(*value as i32)),
        AttributeValue::String(value) => value
            .parse::<i32>()
            .map(Some)
            .map_err(|_| format!("invalid signed integer {name:?}={value:?}")),
        AttributeValue::Null => Ok(None),
        AttributeValue::Unresolved => {
            Err(format!("signed integer {name:?} has unresolved resource"))
        }
    }
}

fn parse_install_location(attributes: &[Attribute]) -> Result<i32, String> {
    const INSTALL_LOCATION_UNSPECIFIED: i32 = -1;
    let Some(value) = optional_android_i32(attributes, "installLocation")? else {
        return Ok(INSTALL_LOCATION_UNSPECIFIED);
    };
    if !(0..=2).contains(&value) {
        return Err(format!(
            "invalid android:installLocation={value}; expected auto(0), internalOnly(1), or preferExternal(2)"
        ));
    }
    Ok(value)
}

fn validate_memory_safety_modes(
    gwp_asan_mode: i32,
    memtag_mode: i32,
    native_heap_zero_initialized: i32,
    owner: &str,
) -> Result<(), String> {
    if !(-1..=1).contains(&gwp_asan_mode) {
        return Err(format!(
            "{owner} has invalid android:gwpAsanMode={gwp_asan_mode}"
        ));
    }
    if !(-1..=2).contains(&memtag_mode) {
        return Err(format!(
            "{owner} has invalid android:memtagMode={memtag_mode}"
        ));
    }
    if !(-1..=1).contains(&native_heap_zero_initialized) {
        return Err(format!(
            "{owner} has invalid android:nativeHeapZeroInitialized={native_heap_zero_initialized}"
        ));
    }
    Ok(())
}

fn update_process_internet_permission(
    attributes: &[Attribute],
    denied_permissions: &mut BTreeSet<String>,
    deny: bool,
) -> Result<(), String> {
    const INTERNET: &str = "android.permission.INTERNET";
    // ParsedProcessUtils intentionally ignores every other permission name here.
    if optional_android_string(attributes, "name")?.as_deref() == Some(INTERNET) {
        if deny {
            denied_permissions.insert(INTERNET.to_owned());
        } else {
            denied_permissions.remove(INTERNET);
        }
    }
    Ok(())
}

fn parse_versioned_library_dependency(
    attributes: &[Attribute],
    tag: &str,
    version_attribute: &str,
) -> Result<VersionedLibraryDependency, String> {
    let name = optional_android_string(attributes, "name")?
        .ok_or_else(|| format!("bad {tag} declaration without name"))?;
    let version = optional_android_i32(attributes, version_attribute)?.unwrap_or(-1);
    let digest = optional_android_string(attributes, "certDigest")?
        .ok_or_else(|| format!("bad {tag} declaration without certDigest"))?;
    if version < 0 {
        return Err(format!("bad {tag} declaration {name:?} version {version}"));
    }
    Ok(VersionedLibraryDependency {
        name,
        version: i64::from(version),
        certificate_digests: vec![normalize_certificate_digest(&digest)],
    })
}

fn normalize_certificate_digest(digest: &str) -> String {
    digest
        .chars()
        .filter(|character| *character != ':')
        .flat_map(char::to_lowercase)
        .collect()
}

fn compose_long_version_code(major: i32, minor: i32) -> i64 {
    (i64::from(major) << 32) | i64::from(minor as u32)
}

fn optional_android_u32(attributes: &[Attribute], name: &str) -> Result<Option<u32>, String> {
    let Some(attribute) = attributes.iter().find(|attribute| {
        attribute.namespace_uri == ANDROID_NAMESPACE && attribute.name == name
    }) else {
        return Ok(None);
    };
    match &attribute.value {
        AttributeValue::Integer(value) => Ok(Some(*value)),
        AttributeValue::String(value) => value
            .parse::<u32>()
            .map(Some)
            .map_err(|_| format!("invalid unsigned integer {name:?}={value:?}")),
        AttributeValue::Null => Ok(None),
        AttributeValue::Unresolved => {
            Err(format!("unsigned integer {name:?} has unresolved resource"))
        }
    }
}

fn optional_android_sdk_version(
    attributes: &[Attribute],
    name: &str,
) -> Result<Option<i32>, String> {
    let Some(attribute) = attributes.iter().find(|attribute| {
        attribute.namespace_uri == ANDROID_NAMESPACE && attribute.name == name
    }) else {
        return Ok(None);
    };
    match &attribute.value {
        AttributeValue::Integer(value) => i32::try_from(*value)
            .map(Some)
            .map_err(|_| format!("SDK version {name:?} exceeds signed Android range")),
        AttributeValue::String(value) if value.is_empty() => {
            Err(format!("SDK version {name:?} is empty"))
        }
        AttributeValue::String(value) => value.parse::<i32>().map(Some).map_err(|_| {
            format!("SDK version {name:?} uses unsupported codename {value:?} on Android 14 REL")
        }),
        AttributeValue::Null => Ok(None),
        AttributeValue::Unresolved => Err(format!("SDK version {name:?} has unresolved resource")),
    }
}

#[cold]
#[inline(never)]
fn invalid(message: impl Into<String>) -> ManifestError {
    ManifestError::Invalid(message.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture_default_app_recents_limit() -> Result<i32, String> { Ok(8) }

    fn activity_manifest_builder() -> ManifestBuilder {
        ManifestBuilder { default_app_recents_limit:
            Some(fixture_default_app_recents_limit), ..ManifestBuilder::default() }
    }

    #[test]
    fn base_application_appends_original_app_details_declaration_before_metadata_suffix() {
        let mut builder = activity_manifest_builder();
        builder.start("manifest", &[string("", "package", "com.example.hidden")]).unwrap();
        builder.start("uses-sdk", &[integer("targetSdkVersion", 34)]).unwrap();
        builder.end("uses-sdk").unwrap();
        builder.start("application", &[
            string(ANDROID_NAMESPACE, "process", ":worker"),
            boolean("directBootAware", true), integer("uiOptions", 1),
        ]).unwrap();
        builder.end("application").unwrap();
        builder.end("manifest").unwrap();
        let package = builder.finish().unwrap().package;
        let activity = &package.components[0];
        assert_eq!(package.components.len(), 1);
        assert_eq!(activity.class_name, "android.app.AppDetailsActivity");
        assert_eq!(activity.process_name.as_ref(), "com.example.hidden:worker");
        assert!(activity.enabled && activity.exported);
        assert!(!activity.direct_boot_aware);
        assert_eq!(activity.flags, 0x0200);
        assert_eq!(activity.activity_theme_resource_id, activity_input_indices::THEME_NO_DISPLAY);
        assert_eq!(activity.activity_ui_options, 1);
        assert_eq!(activity.activity_config_changes, 3);
        assert_eq!(activity.activity_max_recents, 8);
        assert_eq!(activity.activity_persistable_mode, 1);
        assert_eq!(activity.activity_resize_mode, 4);
        assert_eq!(activity.activity_task_affinity.as_deref(), Some("com.example.hidden:app_details"));
        assert!(activity.intent_filters.is_empty());
        assert!(activity.meta_data.is_empty());
        assert_eq!((activity.label_resource_id, activity.activity_icon_resource_id), (0, 0));
    }

    #[test]
    fn app_details_declaration_is_not_added_to_static_sdk_libraries_or_splits() {
        for kind in 0..3 {
            let mut builder = activity_manifest_builder();
            builder.start("manifest", &[string("", "package", "com.example.library")]).unwrap();
            builder.start("application", &[]).unwrap();
            match kind {
                0 => builder.decoded.package.static_shared_library_name = Some("library".into()),
                1 => builder.decoded.package.sdk_library_name = Some("library".into()),
                _ => builder.split_manifest = true,
            }
            builder.end("application").unwrap();
            builder.end("manifest").unwrap();
            assert!(builder.finish().unwrap().package.components.is_empty());
        }
    }

    #[test]
    fn activity_explicit_max_recents_still_evaluates_framework_default_argument() {
        fn failed_default() -> Result<i32, String> {
            Err("Framework recents limit source failed".into())
        }
        let mut builder = ManifestBuilder { default_app_recents_limit: Some(failed_default),
            ..ManifestBuilder::default() };
        builder.start("manifest", &[string("", "package", "com.example.home")]).unwrap();
        builder.start("application", &[]).unwrap();
        let result = builder.start("activity", &[
            string(ANDROID_NAMESPACE, "name", ".Home"),
            integer("maxRecents", 13),
        ]);
        assert_eq!(result.unwrap_err(), "Framework recents limit source failed");
    }

    #[test]
    fn fallback_home_activity_keeps_empty_label_and_application_icon_fallback() {
        let mut builder = activity_manifest_builder();
        builder.start("manifest", &[string("", "package", "com.android.settings")]).unwrap();
        builder.start("uses-sdk", &[integer("targetSdkVersion", 34)]).unwrap();
        builder.end("uses-sdk").unwrap();
        builder.start("application", &[
            string(ANDROID_NAMESPACE, "label", "Settings"),
            referenced_string(ANDROID_NAMESPACE, "icon", "@drawable/ic_settings"),
        ]).unwrap();
        builder.start("activity", &[
            string(ANDROID_NAMESPACE, "name", ".FallbackHome"),
            string(ANDROID_NAMESPACE, "label", ""),
            string(ANDROID_NAMESPACE, "taskAffinity", "com.android.settings.FallbackHome"),
            referenced_string(ANDROID_NAMESPACE, "theme", "@style/FallbackHome"),
            boolean("excludeFromRecents", true),
            boolean("exported", true),
        ]).unwrap();
        builder.end("activity").unwrap();
        builder.end("application").unwrap();
        builder.end("manifest").unwrap();
        let manifest = builder.finish().unwrap().package;
        let activity = &manifest.components[0];
        assert_eq!(activity.class_name, "com.android.settings.FallbackHome");
        assert_eq!(activity.non_localized_label.as_deref(), Some(""));
        assert_eq!(activity.label_resource_id, 0);
        assert_eq!(activity.activity_icon_resource_id, 0);
        assert_eq!(manifest.application_icon_resource_id, 0x7f01_0001);
        assert_eq!(activity.activity_task_affinity.as_deref(),
            Some("com.android.settings.FallbackHome"));
        assert_eq!(activity.flags & 0x0020, 0x0020);
        assert_eq!(activity.activity_resize_mode, 1); // targetSdk 34, no explicit resize value
        assert_eq!(activity.activity_lock_task_launch_mode, 0);
        assert_eq!(activity.activity_requested_vr_component, None);
        assert_eq!(activity.activity_max_recents, 8);
        assert_eq!(activity.activity_document_launch_mode, 0);
        assert_eq!(activity.activity_persistable_mode, 0);
    }

    #[test]
    fn activity_resize_fallback_and_alias_copy_follow_parsed_activity_utils() {
        assert_eq!(activity_resize_mode(None, None, 23, 1), 6);
        assert_eq!(activity_resize_mode(None, None, 23, 0), 5);
        assert_eq!(activity_resize_mode(None, None, 23, 14), 7);
        assert_eq!(activity_resize_mode(None, None, 23, -1), 4);
        assert_eq!(activity_resize_mode(None, None, 24, -1), 1);
        assert_eq!(activity_resize_mode(Some(false), Some(true), 34, -1), 0);

        let mut builder = activity_manifest_builder();
        builder.start("manifest", &[string("", "package", "com.example.home")]).unwrap();
        builder.start("uses-sdk", &[integer("targetSdkVersion", 34)]).unwrap();
        builder.end("uses-sdk").unwrap();
        builder.start("application", &[]).unwrap();
        builder.start("activity", &[
            string(ANDROID_NAMESPACE, "name", ".Home"),
            boolean("resizeableActivity", false),
            integer("lockTaskMode", 2),
            integer("maxRecents", 13),
            integer("documentLaunchMode", 2),
            integer("persistableMode", 2),
            string(ANDROID_NAMESPACE, "enableVrMode", "com.example.vr/.Listener"),
        ]).unwrap();
        builder.end("activity").unwrap();
        builder.start("activity-alias", &[
            string(ANDROID_NAMESPACE, "name", ".Alias"),
            string(ANDROID_NAMESPACE, "targetActivity", ".Home"),
        ]).unwrap();
        builder.end("activity-alias").unwrap();
        builder.end("application").unwrap();
        builder.end("manifest").unwrap();
        let components = builder.finish().unwrap().package.components;
        assert_eq!(components.len(), 3);
        for component in &components[..2] {
            assert_eq!(component.flags & 0x0200, 0x0200);
            assert_eq!(component.activity_resize_mode, 0);
            assert_eq!(component.activity_lock_task_launch_mode, 2);
            assert_eq!(component.activity_max_recents, 13);
            assert_eq!(component.activity_requested_vr_component.as_deref(),
                Some("com.example.vr/.Listener"));
        }
        assert_eq!(components[0].activity_document_launch_mode, 2);
        assert_eq!(components[0].activity_persistable_mode, 2);
        assert_eq!(components[1].activity_document_launch_mode, 2);
        assert_eq!(components[1].activity_persistable_mode, 0);
    }

    #[test]
    fn activity_rendering_request_defaults_overrides_aliases_and_splits() {
        for (sdk, application, activity, expected) in [
            (13, None, None, false), (14, None, None, true),
            (34, Some(false), None, false), (13, Some(true), None, true),
            (34, Some(true), Some(false), false), (34, Some(false), Some(true), true),
        ] {
            for split in [false, true] {
                let mut builder = if split {
                    ManifestBuilder::with_split_defaults(Some(sdk), Some("com.example.render"),
                        None, None, None, application)
                } else { ManifestBuilder::default() };
                builder.default_app_recents_limit = Some(fixture_default_app_recents_limit);
                builder.start("manifest", &[string("", "package", "com.example.render")]).unwrap();
                if !split {
                    builder.start("uses-sdk", &[integer("targetSdkVersion", sdk as u32)]).unwrap();
                    builder.end("uses-sdk").unwrap();
                }
                let attrs = if split { Vec::new() } else {
                    application.map(|value| vec![boolean("hardwareAccelerated", value)]).unwrap_or_default()
                };
                builder.start("application", &attrs).unwrap();
                let mut attrs = vec![string(ANDROID_NAMESPACE, "name", ".Home")];
                if let Some(value) = activity { attrs.push(boolean("hardwareAccelerated", value)); }
                builder.start("activity", &attrs).unwrap(); builder.end("activity").unwrap();
                builder.start("activity-alias", &[
                    string(ANDROID_NAMESPACE, "name", ".Alias"),
                    string(ANDROID_NAMESPACE, "targetActivity", ".Home"),
                ]).unwrap(); builder.end("activity-alias").unwrap();
                builder.start("receiver", &[string(ANDROID_NAMESPACE, "name", ".Receiver")]).unwrap();
                builder.end("receiver").unwrap(); builder.end("application").unwrap(); builder.end("manifest").unwrap();
                let components = builder.finish().unwrap().package.components;
                for component in &components[..2] {
                    assert_eq!(component.flags & 0x0200 != 0, expected, "{} sdk={sdk} split={split}", component.class_name);
                }
                assert_eq!(components[2].flags & 0x0200, 0);
            }
        }
    }

    fn string(namespace: &str, name: &str, value: &str) -> Attribute {
        Attribute {
            namespace_uri: namespace.to_owned(),
            name: name.to_owned(),
            value: AttributeValue::String(value.to_owned()),
            data_type: TYPE_STRING,
            data: 0,
            asset_cookie: -1,
            resolved_resource_id: 0,
            was_reference: false,
            reference_id: 0,
            string_array: None,
        }
    }

    fn referenced_string(namespace: &str, name: &str, value: &str) -> Attribute {
        Attribute {
            namespace_uri: namespace.to_owned(),
            name: name.to_owned(),
            value: AttributeValue::String(value.to_owned()),
            data_type: TYPE_STRING,
            data: 0,
            asset_cookie: 1,
            resolved_resource_id: 0x7f01_0001,
            was_reference: true,
            reference_id: 0x7f01_0001,
            string_array: None,
        }
    }

    fn boolean(name: &str, value: bool) -> Attribute {
        Attribute {
            namespace_uri: ANDROID_NAMESPACE.to_owned(),
            name: name.to_owned(),
            value: AttributeValue::Integer(if value { 1 } else { 0 }),
            data_type: 0x12,
            data: if value { 1 } else { 0 },
            asset_cookie: -1,
            resolved_resource_id: 0,
            was_reference: false,
            reference_id: 0,
            string_array: None,
        }
    }

    fn integer(name: &str, value: u32) -> Attribute {
        Attribute {
            namespace_uri: ANDROID_NAMESPACE.to_owned(),
            name: name.to_owned(),
            value: AttributeValue::Integer(value),
            data_type: TYPE_FIRST_INT,
            data: value,
            asset_cookie: -1,
            resolved_resource_id: 0,
            was_reference: false,
            reference_id: 0,
            string_array: None,
        }
    }

    fn start_test_manifest() -> ManifestBuilder {
        let mut builder = activity_manifest_builder();
        builder
            .start(
                "manifest",
                &[string("", "package", "com.example.attribution")],
            )
            .unwrap();
        builder
    }

    fn add_attribution(builder: &mut ManifestBuilder, tag: &str, inherited: &[&str]) {
        builder
            .start(
                "attribution",
                &[
                    string(ANDROID_NAMESPACE, "tag", tag),
                    referenced_string(ANDROID_NAMESPACE, "label", "Camera use"),
                ],
            )
            .unwrap();
        for inherited in inherited {
            builder
                .start(
                    "inherit-from",
                    &[string(ANDROID_NAMESPACE, "tag", inherited)],
                )
                .unwrap();
            builder.end("inherit-from").unwrap();
        }
        builder.end("attribution").unwrap();
    }

    #[test]
    fn parses_root_attribution_tags_with_aosp_combination_validation() {
        let mut builder = start_test_manifest();
        add_attribution(&mut builder, "microphone", &[]);
        add_attribution(&mut builder, "camera", &["legacy-camera"]);
        builder.end("manifest").unwrap();
        let package = builder.finish().unwrap().package;
        assert!(package.declares_attribution);
        assert_eq!(package.attributions, vec![
            ManifestAttribution {
                tag: "microphone".to_owned(), label: 0x7f01_0001, inherit_from: vec![],
            },
            ManifestAttribution {
                tag: "camera".to_owned(), label: 0x7f01_0001,
                inherit_from: vec![Some("legacy-camera".to_owned())],
            },
        ]);
        assert_eq!(
            package.attribution_tags,
            BTreeSet::from(["camera".to_owned(), "microphone".to_owned()])
        );

        let mut duplicate = start_test_manifest();
        add_attribution(&mut duplicate, "camera", &[]);
        add_attribution(&mut duplicate, "camera", &[]);
        duplicate.end("manifest").unwrap();
        assert!(duplicate.finish().is_err());

        let mut inherited_current = start_test_manifest();
        add_attribution(&mut inherited_current, "camera", &["microphone"]);
        add_attribution(&mut inherited_current, "microphone", &[]);
        inherited_current.end("manifest").unwrap();
        assert!(inherited_current.finish().is_err());

        let mut nullable = start_test_manifest();
        nullable.start("attribution", &[
            string(ANDROID_NAMESPACE, "tag", "camera"),
            referenced_string(ANDROID_NAMESPACE, "label", "Camera use"),
        ]).unwrap();
        nullable.start("inherit-from", &[]).unwrap();
        nullable.end("inherit-from").unwrap();
        nullable.end("attribution").unwrap();
        nullable.end("manifest").unwrap();
        assert_eq!(nullable.finish().unwrap().package.attributions[0].inherit_from, vec![None]);
    }

    #[test]
    fn attribution_requires_resource_label_and_counts_utf16_tag_units() {
        let mut inline_label = start_test_manifest();
        assert!(inline_label
            .start(
                "attribution",
                &[
                    string(ANDROID_NAMESPACE, "tag", "camera"),
                    string(ANDROID_NAMESPACE, "label", "inline"),
                ],
            )
            .is_err());

        let mut too_long = start_test_manifest();
        let tag = "😀".repeat(26);
        assert!(too_long
            .start(
                "attribution",
                &[
                    string(ANDROID_NAMESPACE, "tag", &tag),
                    referenced_string(ANDROID_NAMESPACE, "label", "label"),
                ],
            )
            .is_err());
    }

    #[test]
    fn parses_visibility_manifest_events_without_java_object_graph() {
        let mut builder = activity_manifest_builder();
        builder
            .start(
                "manifest",
                &[
                    string("", "package", "com.example.source"),
                    integer("versionCode", 7),
                    integer("versionCodeMajor", 2),
                    integer("revisionCode", 11),
                    string(ANDROID_NAMESPACE, "sharedUserId", "com.example.shared"),
                    integer("sharedUserMaxSdkVersion", 33),
                ],
            )
            .unwrap();
        builder
            .start(
                "uses-sdk",
                &[
                    integer("minSdkVersion", 23),
                    integer("targetSdkVersion", 34),
                ],
            )
            .unwrap();
        builder.end("uses-sdk").unwrap();
        builder
            .start(
                "restrict-update",
                &[string(ANDROID_NAMESPACE, "hash", "00aF")],
            )
            .unwrap();
        builder.end("restrict-update").unwrap();
        builder
            .start(
                "uses-permission",
                &[string(
                    ANDROID_NAMESPACE,
                    "name",
                    "android.permission.QUERY_ALL_PACKAGES",
                )],
            )
            .unwrap();
        builder.end("uses-permission").unwrap();
        builder.start("queries", &[]).unwrap();
        builder
            .start(
                "provider",
                &[string(
                    ANDROID_NAMESPACE,
                    "authorities",
                    "query.one;query.two",
                )],
            )
            .unwrap();
        builder.end("provider").unwrap();
        builder.start("intent", &[]).unwrap();
        builder
            .start(
                "action",
                &[string(
                    ANDROID_NAMESPACE,
                    "name",
                    "android.intent.action.VIEW",
                )],
            )
            .unwrap();
        builder.end("action").unwrap();
        builder
            .start(
                "data",
                &[
                    string(ANDROID_NAMESPACE, "scheme", "https"),
                    string(ANDROID_NAMESPACE, "host", "example.test"),
                ],
            )
            .unwrap();
        builder.end("data").unwrap();
        builder.end("intent").unwrap();
        builder.end("queries").unwrap();
        builder.start("instrumentation", &[
            string(ANDROID_NAMESPACE, "name", ".Runner"),
            string(ANDROID_NAMESPACE, "targetPackage", "com.example.target"),
        ]).unwrap();
        builder.end("instrumentation").unwrap();
        builder.start("instrumentation", &[
            string(ANDROID_NAMESPACE, "name", ".ResourceRunner"),
            referenced_string(ANDROID_NAMESPACE, "targetPackage", "com.example.ignored"),
        ]).unwrap();
        builder.end("instrumentation").unwrap();
        builder
            .start(
                "application",
                &[
                    boolean("forceQueryable", true),
                    // AOSP has no application-level visibleToInstantApps declaration.
                    boolean("visibleToInstantApps", true),
                    boolean("testOnly", true),
                    boolean("persistent", true),
                    boolean("enabled", false),
                    string(
                        ANDROID_NAMESPACE,
                        "permission",
                        "android.permission.DEFAULT_COMPONENT",
                    ),
                    boolean("debuggable", true),
                ],
            )
            .unwrap();
        builder
            .start(
                "profileable",
                &[boolean("shell", true), boolean("enabled", true)],
            )
            .unwrap();
        builder.end("profileable").unwrap();
        builder
            .start(
                "property",
                &[
                    string(
                        ANDROID_NAMESPACE,
                        "name",
                        "android.internal.PROPERTY_NO_APP_DATA_STORAGE",
                    ),
                    boolean("value", true),
                ],
            )
            .unwrap();
        builder.end("property").unwrap();
        builder
            .start(
                "provider",
                &[
                    string(ANDROID_NAMESPACE, "name", ".Provider"),
                    boolean("exported", true),
                    string(ANDROID_NAMESPACE, "authorities", "one;two"),
                ],
            )
            .unwrap();
        builder.end("provider").unwrap();
        for (tag, name, explicit, action, expected_flags) in [
            ("activity", ".Implicit", false, "android.intent.action.SEND", 0x0030_0000),
            ("activity", ".Explicit", true, "android.intent.action.SEND", 0x0010_0000),
            ("receiver", ".Receiver", false, "android.intent.action.SEND", 0),
            ("service", ".Service", false, "android.intent.action.SEND", 0),
        ] {
            builder.start(tag, &[
                string(ANDROID_NAMESPACE, "name", name), boolean("exported", true),
                boolean("visibleToInstantApps", explicit),
            ]).unwrap();
            builder.start("intent-filter", &[]).unwrap();
            builder.start("action", &[string(ANDROID_NAMESPACE, "name", action)]).unwrap();
            builder.end("action").unwrap();
            builder.end("intent-filter").unwrap();
            builder.end(tag).unwrap();
            assert_eq!(builder.decoded.package.components.last().unwrap().flags & 0x0030_0000,
                expected_flags);
            if name == ".Implicit" {
                assert!(!builder.decoded.package.visible_to_instant_apps);
            }
        }
        builder.end("application").unwrap();
        builder.end("manifest").unwrap();

        let decoded = builder.finish().unwrap();
        assert_eq!(decoded.package.package_name, "com.example.source");
        assert_eq!(decoded.package.version_code, (2_i64 << 32) | 7);
        assert_eq!(decoded.package.base_revision_code, 11);
        assert_eq!(decoded.package.restrict_update_hash, Some(vec![0x00, 0xaf]));
        assert_eq!(decoded.package.min_sdk_version, 23);
        assert_eq!(decoded.package.target_sdk_version, 34);
        assert_eq!(
            decoded.package.shared_user_id.as_deref(),
            Some("com.example.shared")
        );
        assert_eq!(decoded.package.shared_user_max_sdk_version, 33);
        assert!(decoded.package.test_only);
        assert!(decoded.package.persistent);
        assert!(decoded.package.debuggable);
        assert!(decoded.package.has_code);
        assert!(decoded.package.profileable);
        assert!(decoded.package.profileable_from_shell);
        assert!(decoded.package.no_app_data_storage);
        assert!(decoded.package.force_queryable);
        assert!(decoded
            .package
            .requested_permissions
            .contains("android.permission.QUERY_ALL_PACKAGES"));
        assert_eq!(decoded.package.queries_intents.len(), 1);
        assert_eq!(
            decoded.package.queries_providers.0.iter().map(Box::as_ref).collect::<Vec<_>>(),
            ["query.one", "query.two"]
        );
        assert_eq!(decoded.package.queries_intents[0].schemes, ["https"]);
        assert_eq!(decoded.package.components[0].authorities, ["one", "two"]);
        assert_eq!(decoded.package.instrumentation_components.get("com.example.source.Runner"),
            Some(&Some("com.example.target".to_owned())));
        assert_eq!(decoded.package.instrumentation_components.get("com.example.source.ResourceRunner"),
            Some(&None));
        assert_eq!(decoded.package.instrumentation_targets,
            BTreeSet::from(["com.example.target".to_owned()]));
    }

    #[test]
    fn parses_application_flag_inputs_and_derived_domain_direct_boot_facts() {
        let mut builder = activity_manifest_builder();
        builder
            .start(
                "manifest",
                &[
                    string("", "package", "com.example.flags"),
                    boolean("isolatedSplits", true),
                ],
            )
            .unwrap();
        builder
            .start("uses-sdk", &[integer("targetSdkVersion", 28)])
            .unwrap();
        builder.end("uses-sdk").unwrap();
        builder
            .start(
                "supports-screens",
                &[
                    boolean("smallScreens", false),
                    boolean("xlargeScreens", true),
                    boolean("anyDensity", false),
                ],
            )
            .unwrap();
        builder.end("supports-screens").unwrap();
        builder
            .start(
                "application",
                &[
                    string(ANDROID_NAMESPACE, "backupAgent", ".Backup"),
                    string(ANDROID_NAMESPACE, "name", "App"),
                    string(ANDROID_NAMESPACE, "appComponentFactory", ".Factory"),
                    referenced_string(ANDROID_NAMESPACE, "networkSecurityConfig", "ignored-resolved-value"),
                    boolean("killAfterRestore", false),
                    boolean("restoreAnyVersion", true),
                    boolean("fullBackupOnly", true),
                    boolean("backupInForeground", true),
                    boolean("fullBackupContent", false),
                    referenced_string(
                        ANDROID_NAMESPACE,
                        "dataExtractionRules",
                        "ignored-resolved-value",
                    ),
                    boolean("allowClearUserData", false),
                    boolean("allowClearUserDataOnFailedRestore", false),
                    boolean("allowNativeHeapPointerTagging", false),
                    boolean("extractNativeLibs", false),
                    boolean("directBootAware", true),
                    boolean("resizeableActivity", false),
                    boolean("usesCleartextTraffic", true),
                    boolean("persistent", true),
                    boolean("enabled", false),
                    string(
                        ANDROID_NAMESPACE,
                        "permission",
                        "android.permission.DEFAULT_COMPONENT",
                    ),
                    string(
                        ANDROID_NAMESPACE,
                        "persistentWhenFeatureAvailable",
                        "android.hardware.example",
                    ),
                ],
            )
            .unwrap();
        builder.start("processes", &[]).unwrap();
        builder.start("process", &[
            string(ANDROID_NAMESPACE, "process", ":remote"),
            string(ANDROID_NAMESPACE, "name", ".RemoteApp"),
        ]).unwrap();
        builder.end("process").unwrap();
        builder.start("process", &[string(ANDROID_NAMESPACE, "name", "")]).unwrap();
        builder.end("process").unwrap();
        builder.end("processes").unwrap();
        builder
            .start(
                "activity",
                &[
                    string(ANDROID_NAMESPACE, "name", ".MainActivity"),
                    boolean("directBootAware", true),
                    boolean("showWhenLocked", true),
                    boolean("turnScreenOn", true),
                ],
            )
            .unwrap();
        builder
            .start(
                "meta-data",
                &[
                    string(ANDROID_NAMESPACE, "name", "example.boolean"),
                    boolean("value", true),
                ],
            )
            .unwrap();
        builder.end("meta-data").unwrap();
        builder.start("intent-filter", &[]).unwrap();
        builder
            .start(
                "action",
                &[string(
                    ANDROID_NAMESPACE,
                    "name",
                    "android.intent.action.VIEW",
                )],
            )
            .unwrap();
        builder.end("action").unwrap();
        builder
            .start("data", &[string(ANDROID_NAMESPACE, "scheme", "https")])
            .unwrap();
        builder.end("data").unwrap();
        builder.end("intent-filter").unwrap();
        builder.end("activity").unwrap();
        builder.end("application").unwrap();
        builder.end("manifest").unwrap();

        let package = builder.finish().unwrap().package;
        assert!(package.isolated_split_loading);
        assert!(package.has_backup_agent);
        assert_eq!(
            package.backup_agent_name.as_deref(),
            Some("com.example.flags.Backup")
        );
        assert_eq!(package.process_name, "com.example.flags");
        assert_eq!(package.application_class_name.as_deref(), Some("com.example.flags.App"));
        assert_eq!(package.app_component_factory.as_deref(), Some("com.example.flags.Factory"));
        assert_eq!(package.processes["com.example.flags:remote"].application_class_name.as_deref(),
            Some("com.example.flags.RemoteApp"));
        assert_eq!(package.processes["com.example.flags"].application_class_name, None);
        assert_eq!(package.full_backup_content, -1);
        assert_eq!(package.data_extraction_rules_resource_id, 0x7f01_0001);
        assert!(!package.kill_after_restore);
        assert!(package.restore_any_version);
        assert!(package.full_backup_only);
        assert!(package.backup_in_foreground);
        assert!(!package.allow_clear_user_data);
        assert!(!package.allow_clear_user_data_on_failed_restore);
        assert!(!package.allow_native_heap_pointer_tagging);
        assert!(!package.extract_native_libs);
        assert!(package.direct_boot_aware);
        assert!(package.partially_direct_boot_aware);
        assert_eq!(package.application_enabled, Some(false));
        assert_eq!(
            package.application_permission.as_deref(),
            Some("android.permission.DEFAULT_COMPONENT")
        );
        let component = &package.components[0];
        assert_eq!(component.class_name, "com.example.flags.MainActivity");
        assert!(component.enabled);
        assert!(component.direct_boot_aware);
        assert_eq!(component.flags, 0x0180_0000);
        assert_eq!(
            component.permission.as_deref(),
            Some("android.permission.DEFAULT_COMPONENT")
        );
        assert_eq!(
            component.meta_data.get("example.boolean"),
            Some(&ManifestMetaDataValue::Boolean(true))
        );
        assert!(package.has_domain_urls);
        assert_eq!(package.resizeable_activity, Some(false));
        assert_eq!(package.uses_cleartext_traffic, Some(true));
        assert_eq!(package.network_security_config_resource_id, 0x7f01_0001);
        assert_eq!(package.supports_small_screens, Some(false));
        assert_eq!(package.supports_normal_screens, None);
        assert_eq!(package.supports_xlarge_screens, Some(true));
        assert_eq!(package.supports_screen_densities, Some(false));
        assert_eq!(
            package.persistent_when_feature_available.as_deref(),
            Some("android.hardware.example")
        );
    }

    #[test]
    fn parses_permission_authority_fields_and_android_parser_gates() {
        let mut platform = ManifestBuilder::default();
        platform
            .start("manifest", &[string("", "package", "android")])
            .unwrap();
        platform
            .start(
                "permission-group",
                &[string(ANDROID_NAMESPACE, "name", ".permission-group.LOCAL")],
            )
            .unwrap();
        platform.end("permission-group").unwrap();
        platform
            .start(
                "permission",
                &[
                    string(ANDROID_NAMESPACE, "name", "android.permission.FOREGROUND"),
                    string(
                        ANDROID_NAMESPACE,
                        "permissionGroup",
                        "android.permission-group.UNDEFINED",
                    ),
                    string(
                        ANDROID_NAMESPACE,
                        "backgroundPermission",
                        "android.permission.BACKGROUND",
                    ),
                    integer("protectionLevel", 1 | 0x1000),
                    integer("permissionFlags", 0x4),
                ],
            )
            .unwrap();
        platform.end("permission").unwrap();
        platform.start("permission-tree", &[
            string(ANDROID_NAMESPACE, "name", "android.permission.TREE"),
            string(ANDROID_NAMESPACE, "permissionGroup", "ignored.tree.group"),
            integer("maxSdkVersion", 1),
            integer("protectionLevel", 2),
            integer("permissionFlags", 16),
        ]).unwrap();
        platform.end("permission-tree").unwrap();
        // Compatible duplicate declarations remain separate ParsedPermission entries.
        platform.start("permission", &[
            string(ANDROID_NAMESPACE, "name", "android.permission.FOREGROUND"),
            string(ANDROID_NAMESPACE, "permissionGroup", "android.permission-group.UNDEFINED"),
            integer("protectionLevel", 1 | 0x1000),
            integer("permissionFlags", 0x8),
        ]).unwrap();
        platform.end("permission").unwrap();
        platform
            .start(
                "permission",
                &[
                    string(ANDROID_NAMESPACE, "name", "legacy"),
                    integer("maxSdkVersion", 33),
                ],
            )
            .unwrap();
        platform.end("permission").unwrap();
        platform.end("manifest").unwrap();
        let package = platform.finish().unwrap().package;
        let foreground = &package.permission_definitions[0];
        assert_eq!(
            foreground.group.as_deref(),
            Some("android.permission-group.UNDEFINED")
        );
        assert_eq!(
            foreground.background_permission.as_deref(),
            Some("android.permission.BACKGROUND")
        );
        assert_eq!(foreground.protection_level, 1 | 0x1000);
        assert_eq!(foreground.flags, 0x4);
        assert_eq!(package.permission_definitions.len(), 3);
        let tree = &package.permission_definitions[1];
        assert_eq!(tree.name, "android.permission.TREE");
        assert_eq!(tree.declaration_kind, ManifestPermissionDeclarationKind::PermissionTree);
        assert_eq!((tree.group.as_deref(), tree.protection_level, tree.flags), (None, 0, 0));
        let duplicate = &package.permission_definitions[2];
        assert_eq!(duplicate.name, foreground.name);
        assert_eq!(duplicate.flags, 0x8);
        assert!(!package.defined_permissions.contains("android.legacy"));
        assert!(package
            .defined_permission_groups
            .contains("android.permission-group.LOCAL"));
        assert!(package.defines_permission_group);

        let mut third_party = ManifestBuilder::default();
        third_party
            .start("manifest", &[string("", "package", "com.example.owner")])
            .unwrap();
        third_party
            .start(
                "permission",
                &[
                    string(ANDROID_NAMESPACE, "name", ".LOCAL"),
                    referenced_string(ANDROID_NAMESPACE, "permissionGroup", "com.example.resolved"),
                    string(
                        ANDROID_NAMESPACE,
                        "backgroundPermission",
                        "com.example.BACKGROUND",
                    ),
                    integer("protectionLevel", 1),
                    integer("permissionFlags", 0x4 | 0x8),
                ],
            )
            .unwrap();
        third_party.end("permission").unwrap();
        third_party.end("manifest").unwrap();
        let local = third_party.finish().unwrap().package.permission_definitions
            [0]
            .clone();
        assert_eq!(local.group, None);
        assert_eq!(local.background_permission, None);
        assert_eq!(local.flags, 0);
    }

    #[test]
    fn requested_permission_order_keeps_first_declaration_and_suppresses_duplicates() {
        let mut builder = ManifestBuilder::default();
        builder
            .start("manifest", &[string("", "package", "com.example.requests")])
            .unwrap();
        for (name, flags) in [("permission.two", 0x10000), ("permission.one", 0x10000), ("permission.two", 0)] {
            builder
                .start(
                    "uses-permission",
                    &[string(ANDROID_NAMESPACE, "name", name), integer("usesPermissionFlags", flags)],
                )
                .unwrap();
            builder.end("uses-permission").unwrap();
        }
        builder.end("manifest").unwrap();
        let package = builder.finish().unwrap().package;
        assert_eq!(
            package.requested_permissions.names(),
            ["permission.two", "permission.one", "android.permission.POST_NOTIFICATIONS",
                "android.permission.WRITE_EXTERNAL_STORAGE", "android.permission.READ_PHONE_STATE"]
        );
        assert_eq!(package.requested_permissions.flags(), [0x10000, 0x10000, 0, 0, 0]);
        assert_eq!(package.implicit_permissions, ["android.permission.POST_NOTIFICATIONS",
            "android.permission.WRITE_EXTERNAL_STORAGE", "android.permission.READ_PHONE_STATE"]);
    }

    #[test]
    fn parses_ordered_and_versioned_shared_library_facts() {
        let mut builder = activity_manifest_builder();
        builder
            .start("manifest", &[string("", "package", "com.example.consumer")])
            .unwrap();
        builder
            .start("uses-sdk", &[integer("targetSdkVersion", 34)])
            .unwrap();
        builder.end("uses-sdk").unwrap();
        builder.start("application", &[]).unwrap();
        builder
            .start(
                "uses-library",
                &[
                    string(ANDROID_NAMESPACE, "name", "optional.then.required"),
                    boolean("required", false),
                ],
            )
            .unwrap();
        builder.end("uses-library").unwrap();
        builder
            .start(
                "uses-library",
                &[string(ANDROID_NAMESPACE, "name", "optional.then.required")],
            )
            .unwrap();
        builder.end("uses-library").unwrap();
        builder
            .start(
                "uses-library",
                &[
                    string(ANDROID_NAMESPACE, "name", "optional.only"),
                    boolean("required", false),
                ],
            )
            .unwrap();
        builder.end("uses-library").unwrap();
        builder
            .start(
                "uses-native-library",
                &[string(ANDROID_NAMESPACE, "name", "librequired.so")],
            )
            .unwrap();
        builder.end("uses-native-library").unwrap();
        builder
            .start(
                "uses-sdk-library",
                &[
                    string(ANDROID_NAMESPACE, "name", "com.example.sdk"),
                    integer("versionMajor", 3),
                    string(ANDROID_NAMESPACE, "certDigest", "AA:bb"),
                ],
            )
            .unwrap();
        builder
            .start(
                "additional-certificate",
                &[string(ANDROID_NAMESPACE, "certDigest", "CC:dd")],
            )
            .unwrap();
        builder.end("additional-certificate").unwrap();
        builder.end("uses-sdk-library").unwrap();
        builder
            .start(
                "uses-static-library",
                &[
                    string(ANDROID_NAMESPACE, "name", "com.example.static"),
                    integer("version", 9),
                    string(ANDROID_NAMESPACE, "certDigest", "11:22"),
                ],
            )
            .unwrap();
        builder.end("uses-static-library").unwrap();
        builder.end("application").unwrap();
        builder.end("manifest").unwrap();

        let package = builder.finish().unwrap().package;
        assert_eq!(package.uses_library_order, ["optional.then.required"]);
        assert_eq!(package.uses_optional_library_order, ["optional.only"]);
        assert_eq!(package.uses_native_library_order, ["librequired.so"]);
        assert_eq!(
            package.uses_sdk_libraries,
            [VersionedLibraryDependency {
                name: "com.example.sdk".to_owned(),
                version: 3,
                certificate_digests: vec!["aabb".to_owned(), "ccdd".to_owned()],
            }]
        );
        assert_eq!(
            package.uses_static_libraries,
            [VersionedLibraryDependency {
                name: "com.example.static".to_owned(),
                version: 9,
                certificate_digests: vec!["1122".to_owned()],
            }]
        );
    }

    #[test]
    fn synthesizes_static_library_identity_and_merges_split_dependencies() {
        let mut package = PackageManifest {
            package_name: "com.example.provider".to_owned(),
            manifest_package_name: "com.example.provider".to_owned(),
            static_shared_library: true,
            static_shared_library_name: Some("com.example.library".to_owned()),
            static_shared_library_version: compose_long_version_code(2, 7),
            ..PackageManifest::default()
        };
        finalize_package_identity(&mut package);
        assert_eq!(
            package.package_name,
            format!("com.example.provider_{}", compose_long_version_code(2, 7))
        );

        let mut split = PackageManifest::default();
        split.uses_libraries.insert("required".to_owned());
        split.uses_library_order.push("required".to_owned());
        split.uses_optional_libraries.insert("optional".to_owned());
        split
            .uses_optional_library_order
            .push("optional".to_owned());
        split
            .uses_static_libraries
            .push(VersionedLibraryDependency {
                name: "versioned".to_owned(),
                version: 1,
                certificate_digests: vec!["00".to_owned()],
            });
        merge_library_dependencies(&mut package, &split).unwrap();
        assert_eq!(package.uses_library_order, ["required"]);
        assert_eq!(package.uses_optional_library_order, ["optional"]);
        assert_eq!(package.uses_static_libraries, split.uses_static_libraries);
        assert!(merge_library_dependencies(&mut package, &split).is_err());
    }

    #[test]
    fn rejects_query_intent_outside_package_parser_limits() {
        let mut filter = IntentFilter::default();
        filter.actions.insert("one".to_owned());
        filter.actions.insert("two".to_owned());
        assert!(validate_query_intent(&filter).is_err());
    }

    #[test]
    fn provider_exported_default_changes_at_api_17_even_with_intent_filter() {
        fn exported(target_sdk: u32) -> bool {
            let mut builder = activity_manifest_builder();
            builder
                .start("manifest", &[string("", "package", "provider.default")])
                .unwrap();
            builder
                .start("uses-sdk", &[integer("targetSdkVersion", target_sdk)])
                .unwrap();
            builder.end("uses-sdk").unwrap();
            builder.start("application", &[]).unwrap();
            builder
                .start(
                    "provider",
                    &[
                        string(ANDROID_NAMESPACE, "name", ".Provider"),
                        string(ANDROID_NAMESPACE, "authorities", "provider.default"),
                    ],
                )
                .unwrap();
            builder.start("intent-filter", &[]).unwrap();
            builder
                .start(
                    "action",
                    &[string(ANDROID_NAMESPACE, "name", "provider.ACTION")],
                )
                .unwrap();
            builder.end("action").unwrap();
            builder.end("intent-filter").unwrap();
            builder.end("provider").unwrap();
            builder.end("application").unwrap();
            builder.end("manifest").unwrap();
            builder.finish().unwrap().package.components[0].exported
        }

        assert!(exported(16));
        assert!(!exported(17));
    }

    #[test]
    fn component_compaction_shares_permission_and_split_text() {
        let mut builder = activity_manifest_builder();
        builder.start("manifest", &[string("", "package", "com.example.shared")]).unwrap();
        builder.start("application", &[string(ANDROID_NAMESPACE, "permission", "common.permission")]).unwrap();
        for name in [".First", ".Second"] {
            builder.start("service", &[
                string(ANDROID_NAMESPACE, "name", name),
                string(ANDROID_NAMESPACE, "splitName", "feature"),
            ]).unwrap();
            builder.end("service").unwrap();
        }
        builder.end("application").unwrap();
        builder.end("manifest").unwrap();
        let mut package = builder.finish().unwrap().package;
        package.shrink_to_fit();

        let first = &package.components[0];
        let second = &package.components[1];
        assert_eq!(first.permission.as_deref(), Some("common.permission"));
        assert_eq!(first.split_name.as_deref(), Some("feature"));
        assert!(Arc::ptr_eq(first.permission.as_ref().unwrap(), second.permission.as_ref().unwrap()));
        assert!(Arc::ptr_eq(first.split_name.as_ref().unwrap(), second.split_name.as_ref().unwrap()));
    }

    #[test]
    fn provider_declaration_preserves_api34_authority_permissions_and_patterns() {
        let mut builder = activity_manifest_builder();
        builder
            .start("manifest", &[string("", "package", "provider.facts")])
            .unwrap();
        builder
            .start("uses-sdk", &[integer("targetSdkVersion", 34)])
            .unwrap();
        builder.end("uses-sdk").unwrap();
        builder.start("application", &[]).unwrap();
        builder
            .start(
                "provider",
                &[
                    string(ANDROID_NAMESPACE, "name", ".FactsProvider"),
                    string(ANDROID_NAMESPACE, "authorities", ";alpha;;alpha;beta;;"),
                    string(ANDROID_NAMESPACE, "permission", "provider.permission"),
                    string(ANDROID_NAMESPACE, "readPermission", ""),
                    string(ANDROID_NAMESPACE, "process", ":remote"),
                    string(ANDROID_NAMESPACE, "splitName", "feature"),
                    string(ANDROID_NAMESPACE, "attributionTags", "first||second|"),
                    boolean("multiprocess", true),
                    boolean("syncable", true),
                    boolean("forceUriPermissions", true),
                    integer("initOrder", 17),
                ],
            )
            .unwrap();
        builder
            .start(
                "grant-uri-permission",
                &[
                    string(ANDROID_NAMESPACE, "path", "/ignored"),
                    string(ANDROID_NAMESPACE, "pathPrefix", "/items"),
                ],
            )
            .unwrap();
        builder.end("grant-uri-permission").unwrap();
        builder
            .start(
                "path-permission",
                &[
                    string(ANDROID_NAMESPACE, "permission", ""),
                    string(ANDROID_NAMESPACE, "pathSuffix", ".json"),
                ],
            )
            .unwrap();
        builder.end("path-permission").unwrap();
        builder
            .start(
                "meta-data",
                &[
                    string(ANDROID_NAMESPACE, "name", "provider.boolean"),
                    boolean("value", true),
                ],
            )
            .unwrap();
        builder.end("meta-data").unwrap();
        builder.end("provider").unwrap();
        builder.end("application").unwrap();
        builder.end("manifest").unwrap();

        let package = builder.finish().unwrap().package;
        let component = &package.components[0];
        let provider = component.provider.as_deref().unwrap();
        assert_eq!(provider.raw_authority, ";alpha;;alpha;beta;;");
        assert_eq!(
            provider.authority_segments,
            vec!["", "alpha", "", "alpha", "beta"]
        );
        assert_eq!(component.authorities.as_ref(), ["alpha", "alpha", "beta"]);
        assert_eq!(provider.read_permission, None);
        assert_eq!(
            provider.write_permission.as_deref(),
            Some("provider.permission")
        );
        assert!(provider.grant_uri_permissions);
        assert!(provider.force_uri_permissions);
        assert!(provider.multiprocess);
        assert!(provider.syncable);
        assert_eq!(provider.init_order, 17);
        assert_eq!(component.split_name.as_deref(), Some("feature"));
        assert_eq!(component.attribution_tags.as_ref(), ["first", "", "second"]);
        assert_eq!(
            provider.uri_permission_patterns[0].kind,
            PatternKind::Prefix
        );
        assert!(provider.uri_permission_patterns[0].matches("/items/1"));
        assert_eq!(
            provider.path_permissions[0].pattern.kind,
            PatternKind::Suffix
        );
        assert!(provider.path_permissions[0].matches("/items/1.json"));
        assert_eq!(
            provider.path_permissions[0].read_permission.as_deref(),
            Some("")
        );
        assert_eq!(
            provider.path_permissions[0].write_permission.as_deref(),
            Some("")
        );
        assert_eq!(
            component.meta_data.get("provider.boolean"),
            Some(&ManifestMetaDataValue::Boolean(true))
        );
    }

    #[test]
    fn java_provider_split_keeps_empty_and_duplicate_segments_without_tail_empties() {
        assert_eq!(java_split_drop_trailing("", ';'), vec![""]);
        assert!(java_split_drop_trailing(";", ';').is_empty());
        assert_eq!(java_split_drop_trailing(";a", ';'), vec!["", "a"]);
        assert_eq!(java_split_drop_trailing("a;;b", ';'), vec!["a", "", "b"]);
        assert_eq!(java_split_drop_trailing("a;;", ';'), vec!["a"]);
        assert_eq!(java_split_drop_trailing("a;a", ';'), vec!["a", "a"]);
    }

    #[test]
    fn provider_path_parser_covers_every_pattern_matcher_type() {
        for (name, value, kind, matching) in [
            ("path", "/literal", PatternKind::Literal, "/literal"),
            (
                "pathPrefix",
                "/prefix",
                PatternKind::Prefix,
                "/prefix/child",
            ),
            (
                "pathPattern",
                "/simple/.*",
                PatternKind::SimpleGlob,
                "/simple/value",
            ),
            (
                "pathAdvancedPattern",
                "/advanced/[0-9]+",
                PatternKind::AdvancedGlob,
                "/advanced/42",
            ),
            ("pathSuffix", ".json", PatternKind::Suffix, "/value.json"),
        ] {
            let pattern = parse_provider_path_pattern(&[string(ANDROID_NAMESPACE, name, value)])
                .unwrap()
                .unwrap();
            assert_eq!(pattern.kind, kind);
            assert!(pattern.matches(matching), "{name} did not match {matching}");
        }
    }

    #[test]
    fn application_properties_remain_distinct_from_meta_data() {
        let mut builder = start_test_manifest();
        builder.start("application", &[]).unwrap();
        builder.start("property", &[
            string(ANDROID_NAMESPACE, "name", "android.window.PROPERTY_COMPAT_ENABLE_FAKE_FOCUS"),
            boolean("value", true),
        ]).unwrap();
        builder.end("property").unwrap();
        builder.start("property", &[
            string(ANDROID_NAMESPACE, "name", "android.window.PROPERTY_COMPAT_ALLOW_REFRESH"),
            integer("value", 1),
        ]).unwrap();
        builder.end("property").unwrap();
        builder.end("application").unwrap();
        builder.end("manifest").unwrap();
        let package = builder.finish().unwrap().package;
        #[cfg(not(target_os = "android"))]
        {
            assert_eq!(package.application_properties.get(
                "android.window.PROPERTY_COMPAT_ENABLE_FAKE_FOCUS"),
                Some(&ManifestMetaDataValue::Boolean(true)));
            assert_eq!(package.application_properties.get(
                "android.window.PROPERTY_COMPAT_ALLOW_REFRESH"),
                Some(&ManifestMetaDataValue::Integer(1)));
        }
        #[cfg(target_os = "android")]
        {
            assert!(package.application_properties[
                "android.window.PROPERTY_COMPAT_ENABLE_FAKE_FOCUS"].0.boolean());
            assert_eq!(package.application_properties[
                "android.window.PROPERTY_COMPAT_ALLOW_REFRESH"].0.integer(), 1);
        }
        assert!(package.application_meta_data.is_empty());
    }

    #[test]
    fn metadata_projection_retains_every_bundle_scalar_shape() {
        assert_eq!(
            parse_meta_data_value(&[string(ANDROID_NAMESPACE, "value", "text")]).unwrap(),
            Some(ManifestMetaDataValue::String("text".to_owned()))
        );
        assert_eq!(
            parse_meta_data_value(&[boolean("value", true)]).unwrap(),
            Some(ManifestMetaDataValue::Boolean(true))
        );
        assert_eq!(
            parse_meta_data_value(&[integer("value", u32::MAX)]).unwrap(),
            Some(ManifestMetaDataValue::Integer(-1))
        );
        let float = Attribute {
            namespace_uri: ANDROID_NAMESPACE.to_owned(),
            name: "value".to_owned(),
            value: AttributeValue::Integer(1.5f32.to_bits()),
            data_type: TYPE_FLOAT,
            data: 1.5f32.to_bits(),
            asset_cookie: -1,
            resolved_resource_id: 0,
            was_reference: false,
            reference_id: 0,
            string_array: None,
        };
        assert_eq!(
            parse_meta_data_value(&[float]).unwrap(),
            Some(ManifestMetaDataValue::FloatBits(1.5f32.to_bits()))
        );
        let resource = referenced_string(ANDROID_NAMESPACE, "resource", "ignored resolution");
        assert_eq!(
            parse_meta_data_value(&[resource]).unwrap(),
            Some(ManifestMetaDataValue::Resource(0x7f01_0001))
        );
    }

    #[test]
    fn conventional_cluster_base_selection_matches_installed_layouts() {
        let paths = vec![
            PathBuf::from("/data/app/id/base.apk"),
            PathBuf::from("/data/app/id/split_config.apk"),
        ];
        assert_eq!(
            find_conventional_base(Path::new("/data/app/id"), &paths),
            Some(paths[0].clone())
        );
        let system = vec![PathBuf::from("/system/priv-app/Settings/Settings.apk")];
        assert_eq!(
            find_conventional_base(Path::new("/system/priv-app/Settings"), &system),
            Some(system[0].clone())
        );
    }

    #[cfg(target_os = "android")]
    #[test]
    fn scans_live_android14_compiled_base_manifests() {
        let framework = Path::new("/system/framework/framework-res.apk");
        let module =
            PackageManifest::scan("/product/app/ModuleMetadata/ModuleMetadata.apk", framework)
                .unwrap();
        assert_eq!(module.package_name, "com.android.modulemetadata");

        let settings = PackageManifest::scan("/system_ext/priv-app/Settings", framework).unwrap();
        assert_eq!(settings.package_name, "com.android.settings");
        assert!(settings.components.len() > 100);
        assert!(settings
            .components
            .iter()
            .any(|component| component.exported));
    }

    #[cfg(target_os = "android")]
    #[test]
    fn scans_every_live_active_package_setting() {
        let settings = PackageSettingsRegistry::load("/data/system/packages.xml").unwrap();
        let manifests = PackageManifestRegistry::scan_settings(
            &settings,
            "/system/framework/framework-res.apk",
        )
        .unwrap();
        assert_eq!(manifests.len(), settings.len());
        assert!(manifests.len() > 100);
        let android = manifests.package("android").unwrap();
        let camera = android.permission_definitions.iter()
            .find(|permission| permission.name == "android.permission.CAMERA").unwrap();
        assert_eq!(camera.protection_level, 1 | 0x1000);
        assert_eq!(
            camera.background_permission.as_deref(),
            Some("android.permission.BACKGROUND_CAMERA")
        );
        let background_location = android.permission_definitions.iter()
            .find(|permission| permission.name == "android.permission.ACCESS_BACKGROUND_LOCATION")
            .unwrap();
        assert_eq!(background_location.flags & 0x4, 0x4);
    }
}
