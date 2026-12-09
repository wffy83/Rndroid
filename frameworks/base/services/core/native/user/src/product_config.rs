// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Product construction for the Android 14 User owner.
//!
//! This is a deliberately narrow translation of `UserTypeFactory` and the resource/property
//! inputs read by `UserManagerService`. Production borrows the original configured system
//! AssetManager through Resources.getSystem; explicit asset-backed constructors support fixtures.
//! Resource selection stays in `androidfw::AssetManager2`, and User retains its own facts.

#[cfg(native_services_image)]
use native_framework::native_core_oj::native_decimal_parse;

#[cfg(target_os = "android")]
use native_framework::android_binary_xml;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[cfg(target_os = "android")]
use super::system_package_installer::{
    UserSystemPackageInstaller, PACKAGE_WHITELIST_MODE_PROP,
    USER_TYPE_PACKAGE_WHITELIST_MODE_DEVICE_DEFAULT,
};
use super::types::{
    aosp_default_user_types, is_valid_restriction, new_oem_profile_type, normalized_user_limit,
    AospUserTypeBadgeResources, RestrictionSet, UserCreationPropertySource, UserProductConfig,
    UserTypeBadgeResources, UserTypeDetails, UserTypeUpgrade, FLAG_FULL, FLAG_INITIALIZED,
    FLAG_MAIN, FLAG_PRIMARY, FLAG_PROFILE, FLAG_QUIET_MODE, FLAG_SYSTEM, USER_TYPE_PROFILE_MANAGED,
};
use android_binary_xml::AttributeValue;
use native_framework::native_framework_resources::FrameworkAssets;
use std::collections::BTreeMap;
use std::ffi::{c_char, c_void, CStr};
use std::fmt;
use std::path::{Path, PathBuf};
use std::slice;
#[cfg(target_os = "android")]
use std::sync::Arc;

#[cfg(target_os = "android")]
mod resource_ids {
    include!(concat!(env!("OUT_DIR"), "/user_product_config_resource_ids.rs"));
}

#[cfg(target_os = "android")]
const FEATURE_MANAGED_USERS: &str = "android.software.managed_users";
#[cfg(target_os = "android")]
const CREATION_OVERRIDE_PROPERTY: &str = "debug.user.creation_override";
#[cfg(target_os = "android")]
const MANAGED_PROFILE_MAX_PER_PARENT_PROPERTY: &str = "persist.sys.max_profiles";
const TYPE_NULL: u32 = 0x00;
const TYPE_REFERENCE: u32 = 0x01;
const TYPE_ATTRIBUTE: u32 = 0x02;
const TYPE_STRING: u32 = 0x03;
const TYPE_FLOAT: u32 = 0x04;
const TYPE_DIMENSION: u32 = 0x05;
const TYPE_FRACTION: u32 = 0x06;
const TYPE_FIRST_INT: u32 = 0x10;
const TYPE_INT_HEX: u32 = 0x11;
const TYPE_LAST_INT: u32 = 0x1f;
const TYPE_INT_BOOLEAN: u32 = 0x12;
const TYPE_FIRST_COLOR_INT: u32 = 0x1c;
const TYPE_LAST_COLOR_INT: u32 = 0x1f;

const NATIVE_USER_FRAMEWORK_FACTS: i32 = 1;
const NATIVE_USER_XML_START_ELEMENT: i32 = 2;
const NATIVE_USER_XML_END_ELEMENT: i32 = 3;

#[repr(C)]
struct NativeUserNamedResourceId {
    name: *const c_char,
    resource_id: u32,
}

#[repr(C)]
struct NativeUserFrameworkFacts {
    multiuser_maximum_users: i32,
    user_type_package_whitelist_mode: i32,
    guest_user_ephemeral: bool,
    main_user_permanent_admin: bool,
    can_switch_to_headless_system_user: bool,
    default_first_user_restrictions: *const *const c_char,
    default_first_user_restriction_count: usize,
    built_in_resource_ids: *const NativeUserNamedResourceId,
    built_in_resource_id_count: usize,
}

#[repr(C)]
struct NativeUserXmlAttribute {
    name: *const c_char,
    string_value: *const c_char,
    data_type: u32,
    data: u32,
    resource_id: u32,
    was_reference: bool,
    namespaced: bool,
}

type NativeCallback = unsafe extern "C" fn(
    *mut c_void,
    i32,
    *const NativeUserFrameworkFacts,
    *const c_char,
    *const NativeUserXmlAttribute,
    usize,
) -> bool;

extern "C" {
    #[cfg(target_os = "android")]
    fn native_user_read_system_product_config(
        include_debug_user_type_resources: bool,
        callback: NativeCallback,
        context: *mut c_void,
        error_buffer: *mut c_char,
        error_buffer_size: usize,
        owned_failure: *mut *mut c_void,
    ) -> i32;
    fn native_user_read_product_config(
        framework_assets: *const c_void,
        include_debug_user_type_resources: bool,
        callback: NativeCallback,
        context: *mut c_void,
        error_buffer: *mut c_char,
        error_buffer_size: usize,
    ) -> i32;
}

/// Immutable construction facts plus explicit host-fixture values for UserManagerService's two
/// mutable debug creation properties. The Android system-server constructor obtains the former
/// from the property service and replaces the latter with its live device source.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UserProductRuntimeFacts {
    pub device_initial_sdk: i32,
    pub build_id: String,
    pub build_debuggable: bool,
    /// Parsed `fw.max_users`; an absent or malformed value has Java's resource fallback.
    pub fw_max_users: Option<i32>,
    /// `ro.fw.mu.headless_system_user`.
    pub headless_system_user_mode: bool,
    /// `persist.debug.user_mode_emulation`, retained even when it is empty or invalid.
    pub system_user_mode_emulation: Option<String>,
    /// Explicit source value for `debug.user.creation_override`. Android system_server does not
    /// snapshot this: its production constructor reads it at each matching UserManagerService
    /// query/creation check. This field keeps host fixtures injectable.
    pub creation_override: bool,
    /// Explicit source value for `persist.sys.max_profiles`; production reads it at each
    /// `getMaxUsersOfTypePerParent` equivalent invocation. An absent or malformed injected value
    /// leaves the XML/default maximum unchanged.
    pub managed_profile_max_per_parent: Option<i32>,
}

/// Framework-res/idmap, SystemConfig feature, or property construction failure.
#[derive(Clone, Debug)]
pub enum UserProductConfigLoadError {
    Bridge(String),
    /// Explicit-asset fixture open classification; never used as production getXml evidence.
    FixtureFileNotFound(String),
    Invalid(String),
    Property { name: String, message: String },
    /// Same Resources/XmlPullParser producer reference, retained through the User error chain.
    #[cfg(target_os = "android")]
    Resources(Arc<native_framework::native_resources_read_abi::ResourceReadError>),
    /// A failure of the original catch-block Slog operation, not a swallowed parser error.
    #[cfg(target_os = "android")]
    Log(Arc<native_framework::native_log_wtf::LogPrintFailure>),
    /// Original Integer.parseInt error and the attribute needed by UserTypeFactory's Slog.e.
    #[cfg(target_os = "android")]
    NumberFormat { attribute: String, value: Option<String>, original: Arc<native_framework::native_resources_read_abi::ResourceReadError> },
}

impl PartialEq for UserProductConfigLoadError {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Bridge(a), Self::Bridge(b)) | (Self::FixtureFileNotFound(a), Self::FixtureFileNotFound(b))
            | (Self::Invalid(a), Self::Invalid(b)) => a == b,
            (Self::Property { name: a, message: am }, Self::Property { name: b, message: bm }) => a == b && am == bm,
            #[cfg(target_os = "android")]
            (Self::Resources(a), Self::Resources(b)) => Arc::ptr_eq(a, b),
            #[cfg(target_os = "android")]
            (Self::Log(a), Self::Log(b)) => Arc::ptr_eq(a, b),
            #[cfg(target_os = "android")]
            (Self::NumberFormat { original: a, .. }, Self::NumberFormat { original: b, .. }) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}
impl Eq for UserProductConfigLoadError {}

#[cfg(target_os = "android")]
impl UserProductConfigLoadError {
    /// Same-process original exception. Cloning Status retains the producer's unchanged lease;
    /// dropping this error does not invalidate the returned exception/readout operations.
    pub fn original_status(&self) -> Option<binder::Status> {
        match self {
            Self::Resources(error) | Self::NumberFormat { original: error, .. } => error.original.as_ref().map(|original| {
                binder::Status::from(binder::StatusCode::UNKNOWN_TRANSACTION)
                    .with_local_exception(original.clone())
            }),
            _ => None,
        }
    }

    /// Borrow the original Log failure while this error's Arc lease remains alive.
    pub fn original_output(&self) -> Option<&native_throwable_print_abi::CallResult> {
        match self { Self::Log(error) => Some(error.result()), _ => None }
    }
}

#[cfg(target_os = "android")]
impl From<native_framework::native_resources_read_abi::ResourceReadError> for UserProductConfigLoadError {
    fn from(error: native_framework::native_resources_read_abi::ResourceReadError) -> Self {
        Self::Resources(Arc::new(error))
    }
}

impl fmt::Display for UserProductConfigLoadError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Bridge(message) => write!(formatter, "User framework resource bridge: {message}"),
            Self::FixtureFileNotFound(message) => write!(formatter, "User fixture XML file not found: {message}"),
            Self::Invalid(message) => {
                write!(formatter, "invalid User product configuration: {message}")
            }
            Self::Property { name, message } => {
                write!(
                    formatter,
                    "could not read system property {name}: {message}"
                )
            }
            #[cfg(target_os = "android")]
            Self::Resources(error) => error.fmt(formatter),
            #[cfg(target_os = "android")]
            Self::Log(error) => error.fmt(formatter),
            #[cfg(target_os = "android")]
            Self::NumberFormat { original, .. } => write!(formatter, "java.lang.NumberFormatException: {original}"),
        }
    }
}

impl std::error::Error for UserProductConfigLoadError {}

impl UserProductConfig {
    pub(crate) fn current_user_type_version(&self) -> Result<i32, UserProductConfigLoadError> {
        #[cfg(target_os = "android")]
        if self.system_user_type_resources {
            return read_system_user_type_version();
        }
        Ok(self.user_type_version)
    }

    pub(crate) fn current_user_type_upgrades(
        &self,
    ) -> Result<Vec<UserTypeUpgrade>, UserProductConfigLoadError> {
        #[cfg(target_os = "android")]
        if self.system_user_type_resources {
            return read_system_user_type_upgrades(&self.user_types, self.build_debuggable);
        }
        Ok(self.user_type_upgrades.clone())
    }
    /// Explicit asset-backed construction, not the Android system-server entry. Idmaps must come from
    /// the Overlay owner for target package `android`, already in AssetManager precedence order.
    /// `managed_users_feature` is the matching process-shared SystemConfig feature result.
    /// Explicit-facts callers retain their supplied debug values; Android system_server must use
    /// its dedicated system-server constructor so the two mutable properties remain live.
    pub fn load_from_framework(
        framework_res_apk: impl AsRef<Path>,
        active_framework_idmaps: &[PathBuf],
        managed_users_feature: bool,
        runtime: UserProductRuntimeFacts,
    ) -> Result<Self, UserProductConfigLoadError> {
        let assets = FrameworkAssets::load_framework(framework_res_apk)
            .and_then(|assets| assets.with_overlays(active_framework_idmaps))
            .map_err(|error| UserProductConfigLoadError::Bridge(error.to_string()))?;
        Self::load_from_assets(&assets, managed_users_feature, runtime)
    }

    /// User's own facts and XML parser consume the retained common system ApkAssets.
    pub fn load_from_assets(
        assets: &FrameworkAssets,
        managed_users_feature: bool,
        runtime: UserProductRuntimeFacts,
    ) -> Result<Self, UserProductConfigLoadError> {
        let framework = read_framework_facts(assets, runtime.build_debuggable)?;
        Self::from_framework_facts(framework, managed_users_feature, runtime, false)
    }

    fn from_framework_facts(
        framework: FrameworkFacts,
        managed_users_feature: bool,
        runtime: UserProductRuntimeFacts,
        system_user_type_resources: bool,
    ) -> Result<Self, UserProductConfigLoadError> {
        let badges = aosp_badge_resources(&framework.resource_ids, runtime.build_debuggable)?;
        let mut user_types = framework.streamed_types.unwrap_or_else(|| aosp_default_user_types(
            framework.guest_user_ephemeral,
            runtime.build_debuggable,
            &badges,
        ));
        let (user_type_version, user_type_upgrades) = if system_user_type_resources {
            // Not production facts: getters below use Resources at the original call sites.
            (0, Vec::new())
        } else {
            apply_user_type_configuration(framework.document.as_ref().expect("fixture document"), &mut user_types)?
        };

        for details in user_types.values_mut() {
            validate_user_type_details(details)?;
        }

        let maximum = if runtime.build_id.starts_with("JVP") {
            1
        } else {
            runtime
                .fw_max_users
                .unwrap_or(framework.multiuser_maximum_users)
                .max(1) as usize
        };
        let default_first_user_restrictions = framework
            .default_first_user_restrictions
            .into_iter()
            .filter(|restriction| is_valid_restriction(restriction))
            .collect();

        Ok(Self {
            device_initial_sdk: runtime.device_initial_sdk,
            max_supported_users: maximum,
            package_whitelist_mode: framework.user_type_package_whitelist_mode,
            managed_users_feature,
            guest_users_ephemeral: framework.guest_user_ephemeral,
            main_user_permanent_admin: framework.main_user_permanent_admin,
            headless_system_user_mode: default_headless_system_user_mode(&runtime),
            can_switch_to_headless_system_user: framework.can_switch_to_headless_system_user,
            // This is mutable `UserManagerInternal` state, not a product property. It starts
            // false exactly as the Java field does.
            force_ephemeral_users: false,
            build_debuggable: runtime.build_debuggable,
            creation_property_source: UserCreationPropertySource::injected(
                runtime.creation_override,
                runtime.managed_profile_max_per_parent,
            ),
            default_first_user_restrictions,
            system_user_type_resources,
            user_type_version,
            user_type_upgrades,
            user_types,
        })
    }

    /// Production convenience for the real Native system_server. It consumes the one shared
    /// SystemConfig authority rather than recreating feature parsing inside User.
    #[cfg(target_os = "android")]
    pub fn load_for_system_server(
        system_config: &crate::native_system_config::SystemConfig,
    ) -> Result<Self, UserProductConfigLoadError> {
        let runtime = UserProductRuntimeFacts::from_device_properties()?;
        let mut framework = read_framework_facts_with(Some(runtime.build_debuggable), |callback, context, error, capacity| unsafe {
            let mut failure = std::ptr::null_mut();
            let result = native_user_read_system_product_config(
                runtime.build_debuggable,
                callback,
                context,
                error,
                capacity,
                &mut failure,
            );
            if failure.is_null() { Ok(result) } else {
                let failure = native_framework::native_handler_runtime::CallbackFailure::from_owned_handle(failure);
                Err(UserProductConfigLoadError::from(
                    native_framework::native_resources_read_abi::ResourceReadError {
                        not_found: false, message: String::new(), original: Some(
                            native_framework::native_binder_failure_sdk::callback_failure_local_exception(failure)),
                    }))
            }
        })?;
        // getDefaultBuilders precedes getXml in getUserTypes. Facts created the temporary
        // builders; no AssetManager borrow is held while Resources opens its shared XML block.
        let mut stream = UserTypeStream::new(framework.streamed_types.take()
            .expect("production facts created default User builders"), false);
        let mut parser = native_framework::native_system_resources_client::XmlResourceParser::system_classified(
            resource_ids::CONFIG_USER_TYPES).map_err(UserProductConfigLoadError::from)?;
        let result = consume_system_user_types(&mut parser, &mut stream);
        // XmlBlock.Parser.close is void and idempotent. Drop releases its unique owner handle
        // on success or any escaped runtime/resource/log failure; no invented close failure.
        parser.close();
        result?;
        framework.streamed_types = Some(stream.types);
        let mut config = Self::from_framework_facts(
            framework,
            system_config.features().has(FEATURE_MANAGED_USERS, 0),
            runtime,
            true,
        )?;
        let runtime_mode = property_i32(
            PACKAGE_WHITELIST_MODE_PROP,
            USER_TYPE_PACKAGE_WHITELIST_MODE_DEVICE_DEFAULT,
        )?;
        config.package_whitelist_mode = UserSystemPackageInstaller::resolve_whitelist_mode(
            runtime_mode,
            config.package_whitelist_mode,
        );
        config.creation_property_source = UserCreationPropertySource::Device;
        Ok(config)
    }

    /// Mechanical `UserManagerService.isCreationOverrideEnabled()`. The Android production
    /// source reads the mutable debug property for every query or creation check; fixture and
    /// explicit-facts callers use their injected fact instead.
    pub(crate) fn is_creation_override_enabled(&self) -> bool {
        if !self.build_debuggable {
            return false;
        }
        match &self.creation_property_source {
            UserCreationPropertySource::Injected {
                creation_override, ..
            } => *creation_override,
            #[cfg(target_os = "android")]
            UserCreationPropertySource::Device => device_creation_override_enabled(),
        }
    }

    /// Mechanical `UserManagerService.getMaxUsersOfTypePerParent(UserTypeDetails)`. Only the
    /// managed profile type consults the mutable debug property, after selecting the XML-derived
    /// default. All other user types retain their resource-derived maximum.
    pub(crate) fn max_users_of_type_per_parent(&self, details: &UserTypeDetails) -> Option<usize> {
        let maximum = if self.build_debuggable && details.name == USER_TYPE_PROFILE_MANAGED {
            match &self.creation_property_source {
                UserCreationPropertySource::Injected {
                    managed_profile_max_per_parent,
                    ..
                } => managed_profile_max_per_parent.unwrap_or(details.max_allowed_per_parent_raw),
                #[cfg(target_os = "android")]
                UserCreationPropertySource::Device => device_managed_profile_max_per_parent()
                    .unwrap_or(details.max_allowed_per_parent_raw),
            }
        } else {
            details.max_allowed_per_parent_raw
        };
        normalized_user_limit(maximum)
    }
}

#[cfg(target_os = "android")]
impl UserProductRuntimeFacts {
    /// Reads exactly the properties used by `Build`, `UserManager`, and `UserManagerService` for
    /// construction decisions represented by this owner state. The two mutable debug creation
    /// properties are intentionally not read here: their AOSP call sites consult them later.
    pub fn from_device_properties() -> Result<Self, UserProductConfigLoadError> {
        Ok(Self {
            device_initial_sdk: property_i32("ro.product.first_api_level", 0)?,
            build_id: property("ro.build.id")?.unwrap_or_default(),
            // Build.IS_DEBUGGABLE is `SystemProperties.getInt("ro.debuggable", 0) == 1`, not
            // the broader boolean parser used by several other product properties.
            build_debuggable: property_i32("ro.debuggable", 0)? == 1,
            fw_max_users: property_i32_optional("fw.max_users")?,
            headless_system_user_mode: property_bool("ro.fw.mu.headless_system_user", false)?,
            system_user_mode_emulation: property("persist.debug.user_mode_emulation")?,
            // Production switches this explicit source to `Device` after framework loading, so
            // these are never used by the system-server path. They remain available to the
            // explicit-facts constructor for host fixtures.
            creation_override: false,
            managed_profile_max_per_parent: None,
        })
    }
}

/// `SystemProperties.getBoolean(..., false)` has false-default behavior, including if a local
/// property-service read fails. The call happens only from the matching production query path.
#[cfg(target_os = "android")]
fn device_creation_override_enabled() -> bool {
    rustutils::system_properties::read_bool(CREATION_OVERRIDE_PROPERTY, false).unwrap_or(false)
}

/// `SystemProperties.getInt(..., defaultMax)` behavior for the managed-profile debug override.
/// An absent, malformed, or failed read falls through to the resource-derived default maximum.
#[cfg(target_os = "android")]
fn device_managed_profile_max_per_parent() -> Option<i32> {
    rustutils::system_properties::read(MANAGED_PROFILE_MAX_PER_PARENT_PROPERTY)
        .ok()
        .flatten()
        .and_then(|value| parse_android_property_i32(&value))
}

#[cfg(target_os = "android")]
fn property(name: &str) -> Result<Option<String>, UserProductConfigLoadError> {
    rustutils::system_properties::read(name).map_err(|error| UserProductConfigLoadError::Property {
        name: name.to_owned(),
        message: error.to_string(),
    })
}

#[cfg(target_os = "android")]
fn property_bool(name: &str, default: bool) -> Result<bool, UserProductConfigLoadError> {
    rustutils::system_properties::read_bool(name, default).map_err(|error| {
        UserProductConfigLoadError::Property {
            name: name.to_owned(),
            message: error.to_string(),
        }
    })
}

#[cfg(target_os = "android")]
fn property_i32(name: &str, default: i32) -> Result<i32, UserProductConfigLoadError> {
    Ok(property(name)?
        .and_then(|value| parse_android_property_i32(&value))
        .unwrap_or(default))
}

#[cfg(target_os = "android")]
fn property_i32_optional(name: &str) -> Result<Option<i32>, UserProductConfigLoadError> {
    Ok(property(name)?.and_then(|value| parse_android_property_i32(&value)))
}

/// Android's `SystemProperties.getInt` delegates to `android::base::ParseInt<jint>`: it accepts
/// leading ASCII whitespace and a positive `0x`/`0X` prefix, but no trailing characters. Keep
/// this parser local to User's property facts rather than introducing a shared property layer.
#[cfg(target_os = "android")]
fn parse_android_property_i32(value: &str) -> Option<i32> {
    let value = value.trim_start_matches(|character: char| character.is_ascii_whitespace());
    let parsed = if let Some(hexadecimal) = value
        .strip_prefix("0x")
        .or_else(|| value.strip_prefix("0X"))
    {
        // `strtoll` consumes an optional sign before (not after) its prefix. Since ParseInt
        // selected base 16 only for a leading `0x`, the suffix itself must be non-empty hex.
        if hexadecimal.is_empty() || !hexadecimal.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        i64::from_str_radix(hexadecimal, 16).ok()?
    } else {
        value.parse::<i64>().ok()?
    };
    i32::try_from(parsed).ok()
}

fn default_headless_system_user_mode(runtime: &UserProductRuntimeFacts) -> bool {
    if !runtime.build_debuggable {
        return runtime.headless_system_user_mode;
    }
    match runtime
        .system_user_mode_emulation
        .as_deref()
        .filter(|value| !value.is_empty())
    {
        Some("headless") => true,
        Some("full") => false,
        // Java logs an invalid non-empty value, then uses RoSystemProperties. User does not own a
        // second logging framework, so the retained product result is identical.
        Some("default") | Some(_) | None => runtime.headless_system_user_mode,
    }
}

#[derive(Debug)]
struct FrameworkFacts {
    multiuser_maximum_users: i32,
    user_type_package_whitelist_mode: i32,
    guest_user_ephemeral: bool,
    main_user_permanent_admin: bool,
    can_switch_to_headless_system_user: bool,
    default_first_user_restrictions: Vec<String>,
    resource_ids: BTreeMap<String, i32>,
    document: Option<XmlNode>,
    streamed_types: Option<BTreeMap<String, UserTypeDetails>>,
}

#[derive(Default)]
struct BridgeState {
    facts: Option<RawFrameworkFacts>,
    document: XmlDocumentBuilder,
    error: Option<String>,
    stream_debug: Option<bool>,
    stream: Option<UserTypeStream>,
}

#[derive(Debug)]
struct RawFrameworkFacts {
    multiuser_maximum_users: i32,
    user_type_package_whitelist_mode: i32,
    guest_user_ephemeral: bool,
    main_user_permanent_admin: bool,
    can_switch_to_headless_system_user: bool,
    default_first_user_restrictions: Vec<String>,
    resource_ids: BTreeMap<String, i32>,
}

fn read_framework_facts(
    assets: &FrameworkAssets,
    include_debug_user_type_resources: bool,
) -> Result<FrameworkFacts, UserProductConfigLoadError> {
    // SAFETY: Explicit graph fixtures retain the assets for the complete synchronous callback.
    read_framework_facts_with(None, |callback, context, error, capacity| unsafe {
        Ok(native_user_read_product_config(
            assets.as_native_handle(),
            include_debug_user_type_resources,
            callback,
            context,
            error,
            capacity,
        ))
    })
}

fn read_framework_facts_with(
    stream_debug: Option<bool>,
    reader: impl FnOnce(NativeCallback, *mut c_void, *mut c_char, usize)
        -> Result<i32, UserProductConfigLoadError>,
) -> Result<FrameworkFacts, UserProductConfigLoadError> {
    let mut state = BridgeState { stream_debug, ..BridgeState::default() };
    let mut error_buffer = [0 as c_char; 512];
    // SAFETY: Shared ApkAssets and callback state outlive the synchronous bridge and its local
    // AssetManager2. No asset pointer or callback output borrows storage past this call.
    let result = {
        reader(
            product_config_callback,
            &mut state as *mut BridgeState as *mut c_void,
            error_buffer.as_mut_ptr(),
            error_buffer.len(),
        )
    }?;
    if let Some(error) = state.error {
        return Err(UserProductConfigLoadError::Invalid(error));
    }
    if result == -3 {
        return Err(UserProductConfigLoadError::FixtureFileNotFound(c_error(
            error_buffer.as_ptr(), "fixture XML file open failed")));
    }
    if result != 0 && !(result == -2 && state.stream.is_some()) {
        return Err(UserProductConfigLoadError::Bridge(c_error(
            error_buffer.as_ptr(),
            "native User product bridge failed without a diagnostic",
        )));
    }
    let facts = state.facts.ok_or_else(|| {
        UserProductConfigLoadError::Invalid(
            "resource bridge returned no User framework facts".into(),
        )
    })?;
    let (document, streamed_types) = if let Some(mut stream) = state.stream {
        stream.finish(result == 0, error_buffer.as_ptr());
        (None, Some(stream.types))
    } else {
        (Some(state.document.finish().map_err(UserProductConfigLoadError::Invalid)?), None)
    };
    Ok(FrameworkFacts {
        multiuser_maximum_users: facts.multiuser_maximum_users,
        user_type_package_whitelist_mode: facts.user_type_package_whitelist_mode,
        guest_user_ephemeral: facts.guest_user_ephemeral,
        main_user_permanent_admin: facts.main_user_permanent_admin,
        can_switch_to_headless_system_user: facts.can_switch_to_headless_system_user,
        default_first_user_restrictions: facts.default_first_user_restrictions,
        resource_ids: facts.resource_ids,
        document,
        streamed_types,
    })
}

#[cfg(target_os = "android")]
fn read_system_user_type_upgrades(
    types: &BTreeMap<String, UserTypeDetails>,
    build_debuggable: bool,
) -> Result<Vec<UserTypeUpgrade>, UserProductConfigLoadError> {
    // Unlike getUserTypes, getUserTypeUpgrades opens BEFORE getDefaultBuilders. An open
    // failure escapes before its guest Boolean read; default-builder failures close the cursor.
    let mut parser = native_framework::native_system_resources_client::XmlResourceParser::system_classified(
        resource_ids::CONFIG_USER_TYPES).map_err(UserProductConfigLoadError::from)?;
    let result = (|| {
        native_framework::native_system_resources_client::system_boolean_classified(
            resource_ids::CONFIG_GUESTUSEREPHEMERAL).map_err(UserProductConfigLoadError::from)?;
        // parseUserUpgrades only reads each built-in builder's immutable name/baseType.
        // OEM types are NOT members of getDefaultBuilders. No badge or guest flag is observed.
        let mut builders = types.clone();
        builders.retain(|name, _| match name.as_str() {
            super::types::USER_TYPE_PROFILE_TEST => build_debuggable,
            super::types::USER_TYPE_FULL_SECONDARY | super::types::USER_TYPE_FULL_GUEST
            | super::types::USER_TYPE_FULL_DEMO | super::types::USER_TYPE_FULL_RESTRICTED
            | super::types::USER_TYPE_FULL_SYSTEM | super::types::USER_TYPE_SYSTEM_HEADLESS
            | super::types::USER_TYPE_PROFILE_MANAGED | super::types::USER_TYPE_PROFILE_CLONE => true,
            _ => false,
        });
        let mut stream = UserTypeStream::new(builders, true);
        consume_system_user_types(&mut parser, &mut stream)?;
        Ok(stream.upgrades)
    })();
    parser.close();
    result
}

#[cfg(target_os = "android")]
fn read_system_user_type_version() -> Result<i32, UserProductConfigLoadError> {
    let mut parser = native_framework::native_system_resources_client::XmlResourceParser::system_classified(
        resource_ids::CONFIG_USER_TYPES).map_err(UserProductConfigLoadError::from)?;
    let result = (|| match begin_system_user_types(&mut parser) {
        Ok(root) => user_type_version(&root),
        Err(error) if catch_user_xml(&error) => { log_user_xml_catch(&error)?; Ok(0) }
        Err(error) => Err(error),
    })();
    parser.close();
    result
}

#[cfg(target_os = "android")]
fn system_xml_node(parser: &native_framework::native_system_resources_client::XmlResourceParser, name: String, line: u32)
    -> Result<XmlNode, UserProductConfigLoadError> {
    let attributes = parser.attributes_classified().map_err(UserProductConfigLoadError::from)?
        .into_iter().map(|attribute| {
            (attribute.name.clone(), XmlAttribute { value: XmlValue::Null,
                resource_id: (attribute.data_type == TYPE_REFERENCE as u8).then_some(attribute.data as i32),
                namespaced: attribute.namespace.is_some(), source: Some(attribute) })
        }).collect();
    Ok(XmlNode { name, attributes, children: Vec::new(), line })
}

#[cfg(target_os = "android")]
fn begin_system_user_types(parser: &mut native_framework::native_system_resources_client::XmlResourceParser)
    -> Result<XmlNode, UserProductConfigLoadError> {
    loop {
        let event = parser.next_event_classified().map_err(UserProductConfigLoadError::from)?;
        if event.event_type == 1 {
            return Err(user_xml_exception("org.xmlpull.v1.XmlPullParserException", "No start tag found", false));
        }
        if event.event_type == 2 {
            let name = event.name.expect("Resources START_TAG has a name");
            if name != "user-types" {
                return Err(user_xml_exception("org.xmlpull.v1.XmlPullParserException",
                    &format!("Unexpected start tag: found {name}, expected user-types"), false));
            }
            return system_xml_node(parser, name, event.line);
        }
    }
}

#[cfg(target_os = "android")]
fn consume_system_user_types(parser: &mut native_framework::native_system_resources_client::XmlResourceParser,
    stream: &mut UserTypeStream) -> Result<(), UserProductConfigLoadError> {
    let result = (|| {
        stream.start(begin_system_user_types(parser)?)?;
        loop {
            let event = parser.next_event_classified().map_err(UserProductConfigLoadError::from)?;
            match event.event_type {
                1 => { stream.commit_array(); return Ok(()); }
                2 => {
                    if let Err(error) = stream.start(system_xml_node(parser,
                        event.name.expect("START_TAG name"), event.line)?) {
                        log_user_number_format(&error, event.line)?;
                        return Err(error);
                    }
                }
                3 => stream.end(),
                _ => {}
            }
            if let Some(warning) = stream.warning.take() { return Err(warning); }
        }
    })();
    stream.array = None;
    match result {
        Err(error) if catch_user_xml(&error) => { log_user_xml_catch(&error)?; Ok(()) }
        result => result,
    }
}

#[cfg(target_os = "android")]
fn user_xml_exception(class: &'static str, message: &str, runtime_exception: bool)
    -> UserProductConfigLoadError {
    user_exception(class, Some(message), runtime_exception)
}

#[cfg(target_os = "android")]
fn user_exception(class: &'static str, message: Option<&str>, runtime_exception: bool)
    -> UserProductConfigLoadError {
    use native_throwable_print_abi::{leaf, LocalExceptionReadout};
    extern "C" { fn native_stack_trace_capture() -> *mut c_void; }
    static CHECKED: LocalExceptionReadout = LocalExceptionReadout { print_no_args: None,
        describe: Some(leaf::native_throwable_leaf_describe_utf8),
        print_stack: Some(leaf::native_throwable_leaf_print), leaf_view: Some(leaf::native_throwable_leaf_view),
        root_view: None, get_cause: None, runtime_exception: false, java_error: false,
        unknown_host: false, dead_system: false, thread_death: false,
    };
    static RUNTIME: LocalExceptionReadout = LocalExceptionReadout { runtime_exception: true, ..CHECKED };
    static CHECKED_INCOMPLETE: LocalExceptionReadout = LocalExceptionReadout { describe: None, ..CHECKED };
    static RUNTIME_INCOMPLETE: LocalExceptionReadout = LocalExceptionReadout { describe: None, ..RUNTIME };
    // Throwable's constructor captures before initializing its message.
    let trace = unsafe { native_stack_trace_capture() };
    let description = native_throwable_text_abi::Description::utf8(class, message);
    let operations = match (runtime_exception, description.code() == 0) {
        (false, true) => &CHECKED, (true, true) => &RUNTIME,
        (false, false) => &CHECKED_INCOMPLETE, (true, false) => &RUNTIME_INCOMPLETE,
    };
    let original = unsafe { binder::LocalException::from_owned(
        leaf::native_throwable_leaf_create(description, trace),
        (operations as *const LocalExceptionReadout).cast(),
        leaf::native_throwable_leaf_retain, leaf::native_throwable_leaf_release) };
    native_framework::native_resources_read_abi::ResourceReadError {
        not_found: false, message: message.unwrap_or(class).to_owned(), original: Some(original),
    }.into()
}

#[cfg(target_os = "android")]
fn catch_user_xml(error: &UserProductConfigLoadError) -> bool {
    use native_throwable_print_abi::{BorrowedException, LocalExceptionReadout};
    let error = match error { UserProductConfigLoadError::Resources(error) => error, _ => return false };
    let original = match &error.original { Some(original) => original, None => return false };
    let operations = unsafe { original.readout().cast::<LocalExceptionReadout>().as_ref() };
    let Some(operations) = operations else { return false; };
    let borrowed = BorrowedException { context: original.object(), operations: *operations };
    // Read the original producer's resolved class, never formatted diagnostics or Status codes.
    let root = unsafe { borrowed.root() };
    let description = root.as_ref().and_then(|root| unsafe { root.description.as_ref() });
    matches!(description.and_then(|description| description.class_name()),
        Some("org.xmlpull.v1.XmlPullParserException" | "java.io.IOException"))
}

#[cfg(target_os = "android")]
fn original_user_exception(error: &UserProductConfigLoadError) -> Option<&binder::LocalException> {
    match error {
        UserProductConfigLoadError::Resources(error)
        | UserProductConfigLoadError::NumberFormat { original: error, .. } => error.original.as_ref(),
        _ => None,
    }
}

#[cfg(target_os = "android")]
fn catch_user_exception(error: &UserProductConfigLoadError) -> bool {
    let Some(original) = original_user_exception(error) else { return false; };
    let operations = unsafe { original.readout().cast::<native_throwable_print_abi::LocalExceptionReadout>().as_ref() };
    operations.map_or(false, |operations| !operations.java_error)
}

#[cfg(target_os = "android")]
fn property_integer_error(name: &str, error: UserProductConfigLoadError) -> UserProductConfigLoadError {
    // ForcedTypedXmlPullParser catches Exception, then concatenates that actual Throwable's
    // toString into a fresh XmlPullParserException with no cause. Retain the old lease through
    // that operation; an unavailable producer operation remains an explicit original failure.
    if !catch_user_exception(&error) { return error; }
    let original = original_user_exception(&error).expect("caught producer Exception");
    let operations = unsafe { &*original.readout().cast::<native_throwable_print_abi::LocalExceptionReadout>() };
    let Some(describe) = operations.describe else { return error; };
    // The existing shared Throwable collector invokes the producer's real toString and
    // owns/releases the resulting text. An empty class here does not synthesize a prefix:
    // we read only the collector's message, which is the complete virtual description.
    let description = unsafe {
        native_throwable_text_abi::Description::described("", original.object(), describe)
    };
    if description.code() != 0 { return error; }
    let Some(units) = description.message() else { return error; };
    let Ok(text) = String::from_utf16(units) else { return error; };
    user_xml_exception("org.xmlpull.v1.XmlPullParserException",
        &format!("Invalid attribute {name}: {text}"), false)
}

#[cfg(target_os = "android")]
fn log_user_xml_catch(error: &UserProductConfigLoadError) -> Result<(), UserProductConfigLoadError> {
    log_user_xml_exception(5, "Cannot read user type configuration file.", error)
}

#[cfg(target_os = "android")]
fn log_user_xml_exception(priority: i32, message: &str, error: &UserProductConfigLoadError)
    -> Result<(), UserProductConfigLoadError> {
    use native_throwable_print_abi::{BorrowedException, LocalExceptionReadout};
    let original = match error {
        UserProductConfigLoadError::Resources(error) | UserProductConfigLoadError::NumberFormat { original: error, .. } =>
            error.original.as_ref().expect("original XML Throwable"),
        _ => unreachable!("only original XML Throwables enter Slog Throwable overload"),
    };
    let operations = unsafe { &*original.readout().cast::<LocalExceptionReadout>() };
    unsafe { native_framework::native_log_output::write_exception_utf16(native_framework::native_log_output::SYSTEM, priority,
        &"UserTypeFactory".to_utf16_vec(), &message.to_utf16_vec(),
        BorrowedException { context: original.object(), operations: *operations }) }
        .map(|_| ()).map_err(|error| UserProductConfigLoadError::Log(Arc::new(error.into())))
}

#[cfg(target_os = "android")]
fn log_user_number_format(error: &UserProductConfigLoadError, line: u32)
    -> Result<(), UserProductConfigLoadError> {
    if let UserProductConfigLoadError::NumberFormat { attribute, value, .. } = error {
        let message = if attribute == "whenVersionLeq" {
            format!("Cannot parse value of whenVersionLeq in Binary XML file line #{}", line as i32)
        } else {
            format!("Cannot parse value of '{}' for {attribute} in Binary XML file line #{}",
                value.as_deref().unwrap_or("null"), line as i32)
        };
        log_user_xml_exception(6, &message, error)?;
    }
    Ok(())
}

fn warn_user_type_xml(message: &str) {
    #[cfg(target_os = "android")]
    {
        native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM, "UserTypeFactory", message);
    }
    #[cfg(not(target_os = "android"))]
    eprintln!("UserTypeFactory: {message}");
}

unsafe extern "C" fn product_config_callback(
    context: *mut c_void,
    event_type: i32,
    facts: *const NativeUserFrameworkFacts,
    element_name: *const c_char,
    attributes: *const NativeUserXmlAttribute,
    attribute_count: usize,
) -> bool {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if context.is_null() {
            return Err("resource bridge returned a null callback context".to_owned());
        }
        // SAFETY: The bridge calls synchronously with the state pointer supplied above.
        let state = unsafe { &mut *(context as *mut BridgeState) };
        match event_type {
            NATIVE_USER_FRAMEWORK_FACTS => {
                if state.facts.is_some() || facts.is_null() {
                    return Err("resource bridge emitted invalid duplicate framework facts".into());
                }
                // SAFETY: Facts and nested pointer arrays are valid for this callback invocation.
                let facts = unsafe { copy_framework_facts(&*facts) }?;
                if let Some(debug) = state.stream_debug {
                    let badges = aosp_badge_resources(&facts.resource_ids, debug)
                        .map_err(|error| error.to_string())?;
                    state.stream = Some(UserTypeStream::new(
                        aosp_default_user_types(facts.guest_user_ephemeral, debug, &badges), false));
                }
                state.facts = Some(facts);
            }
            NATIVE_USER_XML_START_ELEMENT => {
                if facts.is_null() {
                    let name = c_string(element_name, "config_user_types element")?;
                    // SAFETY: The bridge owns the attribute array for the callback duration.
                    let attributes = unsafe { copy_xml_attributes(attributes, attribute_count) }?;
                    if let Some(stream) = state.stream.as_mut() {
                        stream.start(XmlNode { name, attributes, children: Vec::new(), line: u32::MAX })
                            .map_err(|error| error.to_string())?;
                    } else {
                        state.document.start(name, attributes)?;
                    }
                } else {
                    return Err("XML event unexpectedly contained framework facts".into());
                }
            }
            NATIVE_USER_XML_END_ELEMENT => {
                if facts.is_null() {
                    let name = c_string(element_name, "config_user_types element")?;
                    if let Some(stream) = state.stream.as_mut() {
                        stream.end();
                    } else {
                        state.document.end(&name)?;
                    }
                } else {
                    return Err("XML event unexpectedly contained framework facts".into());
                }
            }
            value => {
                return Err(format!(
                    "resource bridge emitted unknown User event {value}"
                ))
            }
        }
        Ok(())
    }));
    match result {
        Ok(Ok(())) => {
            // A caught XmlPullParserException stops this UserTypeFactory pass without
            // discarding mutations already made. Ordinary argument failures use state.error.
            unsafe { (*(context as *mut BridgeState)).stream.as_ref()
                .map_or(true, |stream| stream.warning.is_none()) }
        },
        Ok(Err(error)) => {
            if !context.is_null() {
                // SAFETY: Same callback state lifetime as above.
                unsafe { (*(context as *mut BridgeState)).error = Some(error) };
            }
            false
        }
        Err(_) => {
            if !context.is_null() {
                // SAFETY: Same callback state lifetime as above.
                unsafe {
                    (*(context as *mut BridgeState)).error =
                        Some("User product resource callback panicked across C ABI".into())
                };
            }
            false
        }
    }
}

unsafe fn copy_framework_facts(
    facts: &NativeUserFrameworkFacts,
) -> Result<RawFrameworkFacts, String> {
    let restrictions = unsafe {
        copy_c_string_array(
            facts.default_first_user_restrictions,
            facts.default_first_user_restriction_count,
            "default first-user restriction",
        )
    }?;
    let resources = if facts.built_in_resource_id_count == 0 {
        &[]
    } else {
        if facts.built_in_resource_ids.is_null() {
            return Err("resource bridge returned a null built-in resource ID array".into());
        }
        // SAFETY: The bridge guarantees this array for the callback duration.
        unsafe {
            slice::from_raw_parts(
                facts.built_in_resource_ids,
                facts.built_in_resource_id_count,
            )
        }
    };
    let mut resource_ids = BTreeMap::new();
    for resource in resources {
        let name = c_string(resource.name, "built-in UserTypeFactory resource name")?;
        // Android resource IDs cross the Java boundary as signed `int`; preserve the bit pattern
        // instead of rejecting a package-ID range whose high bit happens to be set.
        let resource_id = resource.resource_id as i32;
        if resource_id == 0 || resource_ids.insert(name.clone(), resource_id).is_some() {
            return Err(format!(
                "invalid duplicate or null UserTypeFactory resource {name}"
            ));
        }
    }
    Ok(RawFrameworkFacts {
        multiuser_maximum_users: facts.multiuser_maximum_users,
        user_type_package_whitelist_mode: facts.user_type_package_whitelist_mode,
        guest_user_ephemeral: facts.guest_user_ephemeral,
        main_user_permanent_admin: facts.main_user_permanent_admin,
        can_switch_to_headless_system_user: facts.can_switch_to_headless_system_user,
        default_first_user_restrictions: restrictions,
        resource_ids,
    })
}

unsafe fn copy_c_string_array(
    values: *const *const c_char,
    count: usize,
    label: &str,
) -> Result<Vec<String>, String> {
    if count == 0 {
        return Ok(Vec::new());
    }
    if values.is_null() {
        return Err(format!("resource bridge returned a null {label} array"));
    }
    // SAFETY: Caller verified non-null and the bridge owns `count` entries for this callback.
    let values = unsafe { slice::from_raw_parts(values, count) };
    values.iter().map(|value| c_string(*value, label)).collect()
}

unsafe fn copy_xml_attributes(
    attributes: *const NativeUserXmlAttribute,
    count: usize,
) -> Result<Vec<(String, XmlAttribute)>, String> {
    if count == 0 {
        return Ok(Vec::new());
    }
    if attributes.is_null() {
        return Err("resource bridge returned a null XML attribute array".into());
    }
    // SAFETY: Caller verified non-null and the bridge owns `count` entries for this callback.
    let attributes = unsafe { slice::from_raw_parts(attributes, count) };
    let mut copied = Vec::with_capacity(count);
    for attribute in attributes {
        let name = c_string(attribute.name, "config_user_types attribute name")?;
        let value = xml_pull_parser_value(attribute, &name)?;
        let resource_id = attribute
            .was_reference
            .then_some(attribute.resource_id as i32);
        copied.push((name, XmlAttribute { value, resource_id, namespaced: attribute.namespaced,
            #[cfg(target_os = "android")]
            source: None }));
    }
    Ok(copied)
}

fn c_string(value: *const c_char, label: &str) -> Result<String, String> {
    if value.is_null() {
        return Err(format!("resource bridge returned null {label}"));
    }
    // SAFETY: The C bridge promises a NUL-terminated value for the callback duration.
    unsafe { CStr::from_ptr(value) }
        .to_str()
        .map(str::to_owned)
        .map_err(|_| format!("resource bridge returned non-UTF-8 {label}"))
}

fn c_error(value: *const c_char, default: &str) -> String {
    if value.is_null() {
        return default.to_owned();
    }
    // SAFETY: Error buffer is initialized to zero before the bridge call.
    unsafe { CStr::from_ptr(value) }
        .to_str()
        .ok()
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| default.to_owned())
}

#[derive(Clone, Debug)]
enum XmlValue {
    Null,
    Unresolved,
    String(String),
}

impl XmlValue {
    fn required_i32(&self, name: &str) -> Result<i32, UserProductConfigLoadError> {
        #[cfg(target_os = "android")]
        {
            let value = match self { Self::String(value) => Some(value.as_str()), _ => None };
            if let Some(number) = value.and_then(|value| native_decimal_parse::i32_from_utf16(
                &value.to_utf16_vec())) { return Ok(number); }
            let message = value.map_or_else(|| "s == null".to_owned(),
                |value| format!("For input string: \"{value}\""));
            let original = match user_xml_exception("java.lang.NumberFormatException", &message, true) {
                UserProductConfigLoadError::Resources(original) => original,
                _ => unreachable!("original NumberFormatException construction"),
            };
            Err(UserProductConfigLoadError::NumberFormat {
                attribute: name.to_owned(), value: value.map(str::to_owned), original })
        }
        #[cfg(not(target_os = "android"))]
        match self {
            Self::String(value) => value.parse::<i32>().map_err(|_| {
                UserProductConfigLoadError::Invalid(format!(
                    "config_user_types cannot parse {name}={value:?} as an integer"
                ))
            }),
            Self::Null | Self::Unresolved => Err(UserProductConfigLoadError::Invalid(format!(
                "config_user_types {name} has no integer value"
            ))),
        }
    }

    fn boolean_or_false(&self) -> bool {
        match self {
            Self::String(value) => value.eq_ignore_ascii_case("true"),
            Self::Null | Self::Unresolved => false,
        }
    }

    fn required_boolean(&self, name: &str) -> Result<bool, UserProductConfigLoadError> {
        match self {
            Self::String(value) if value.eq_ignore_ascii_case("true") => Ok(true),
            Self::String(value) if value.eq_ignore_ascii_case("false") => Ok(false),
            Self::String(value) => Err(UserProductConfigLoadError::Invalid(format!(
                "config_user_types cannot parse {name}={value:?} as a boolean"
            ))),
            Self::Null | Self::Unresolved => Err(UserProductConfigLoadError::Invalid(format!(
                "config_user_types {name} has no boolean value"
            ))),
        }
    }
}

/// The subset of `TypedValue.coerceToString()` reached by UserTypeFactory. Keeping this at the
/// C-ABI boundary prevents accidental `Resources`-style reference resolution for XML attributes:
/// `setIntAttribute()` and `UserProperties.updateFromXml()` consume XmlPullParser strings.
fn xml_pull_parser_value(
    attribute: &NativeUserXmlAttribute,
    name: &str,
) -> Result<XmlValue, String> {
    // XmlBlock.Parser checks rawValue before coercing any typed payload, including integers
    // and references. The bridge also supplies the typed string when aapt omitted rawValue.
    if !attribute.string_value.is_null() {
        return Ok(XmlValue::String(c_string(
            attribute.string_value,
            "config_user_types attribute value",
        )?));
    }
    let value = match attribute.data_type {
        TYPE_NULL => XmlValue::Null,
        TYPE_STRING => {
            if attribute.string_value.is_null() {
                return Err(format!(
                    "string config attribute {name} has no decoded value"
                ));
            }
            XmlValue::String(c_string(
                attribute.string_value,
                "config_user_types attribute value",
            )?)
        }
        TYPE_REFERENCE => XmlValue::String(format!("@{}", attribute.data as i32)),
        TYPE_ATTRIBUTE => XmlValue::String(format!("?{}", attribute.data as i32)),
        TYPE_FLOAT => XmlValue::String(f32::from_bits(attribute.data).to_string()),
        TYPE_INT_HEX => XmlValue::String(format!("0x{:x}", attribute.data)),
        TYPE_INT_BOOLEAN => XmlValue::String(if attribute.data == 0 {
            "false".into()
        } else {
            "true".into()
        }),
        TYPE_DIMENSION | TYPE_FRACTION => XmlValue::Unresolved,
        TYPE_FIRST_COLOR_INT..=TYPE_LAST_COLOR_INT => {
            XmlValue::String(format!("#{:x}", attribute.data))
        }
        TYPE_FIRST_INT..=TYPE_LAST_INT => XmlValue::String((attribute.data as i32).to_string()),
        _ => XmlValue::Unresolved,
    };
    Ok(value)
}

#[derive(Debug)]
struct XmlAttribute {
    value: XmlValue,
    resource_id: Option<i32>,
    namespaced: bool,
    #[cfg(target_os = "android")]
    source: Option<native_framework::native_system_resources_client::XmlResourceAttribute>,
}

impl XmlAttribute {
    fn value(&self) -> Result<XmlValue, UserProductConfigLoadError> {
        #[cfg(target_os = "android")]
        if let Some(source) = &self.source {
            return source.value_classified().map(|value|
                value.map_or(XmlValue::Null, XmlValue::String))
                .map_err(UserProductConfigLoadError::from);
        }
        Ok(self.value.clone())
    }

    fn string_value(&self) -> Result<Option<String>, UserProductConfigLoadError> {
        Ok(match self.value()? {
            XmlValue::String(value) => Some(value),
            XmlValue::Null | XmlValue::Unresolved => None,
        })
    }
}

#[derive(Debug)]
struct XmlNode {
    name: String,
    attributes: Vec<(String, XmlAttribute)>,
    children: Vec<XmlNode>,
    #[allow(dead_code)] // Fixture cursors do not expose position; production Slog.e uses it.
    line: u32,
}

impl XmlNode {
    fn attribute(&self, name: &str) -> Option<&XmlAttribute> {
        self.attributes.iter().find(|(key, value)| key == name && !value.namespaced)
            .map(|(_, value)| value)
    }

    fn required_i32(&self, name: &str) -> Result<i32, UserProductConfigLoadError> {
        #[cfg(target_os = "android")]
        if self.attribute(name).is_none() { return XmlValue::Null.required_i32(name); }
        self.attribute(name)
            .ok_or_else(|| {
                UserProductConfigLoadError::Invalid(format!(
                    "config_user_types {} lacks required {name} attribute",
                    self.name
                ))
            })?
            .value()?
            .required_i32(name)
    }

    fn string_attribute(&self, name: &str) -> Result<Option<String>, UserProductConfigLoadError> {
        match self.attribute(name) {
            Some(attribute) => attribute.string_value(),
            None => Ok(None),
        }
    }
}

// UserTypeFactory's three parser loops share no persistent state. This state lives only for
// one synchronous read; Core retains the XML block and owns the independent parser cursor.
struct UserTypeStream {
    types: BTreeMap<String, UserTypeDetails>,
    upgrades: Vec<UserTypeUpgrade>,
    upgrades_only: bool,
    depth: usize,
    saw_root: bool,
    skip_depth: Option<usize>,
    active_type: Option<(usize, String, bool)>,
    array: Option<(usize, String, Vec<i32>)>,
    warning: Option<UserProductConfigLoadError>,
}

impl UserTypeStream {
    fn new(types: BTreeMap<String, UserTypeDetails>, upgrades_only: bool) -> Self {
        Self { types, upgrades: Vec::new(), upgrades_only, depth: 0, saw_root: false,
            skip_depth: None, active_type: None, array: None, warning: None }
    }

    fn start(&mut self, node: XmlNode) -> Result<(), UserProductConfigLoadError> {
        self.depth += 1;
        if self.skip_depth.is_some() { return Ok(()); }
        if !self.saw_root {
            self.saw_root = true;
            if let Err(error) = require_user_types_root(&node) {
                self.warning = Some(error);
            }
            return Ok(());
        }
        if self.upgrades_only {
            if node.name == "change-user-type" {
                // parseUserUpgrades appends at START_TAG, before the next parser.next().
                self.upgrades.push(parse_user_type_upgrade(&node, &self.types)?);
            } else {
                self.skip_depth = Some(self.depth);
            }
            return Ok(());
        }
        if let Some((depth, _, values)) = self.array.as_mut() {
            if self.depth == *depth + 1 {
                if node.name == "item" {
                    if let Some(id) = node.attribute("res").and_then(|value| value.resource_id) {
                        // Resources.ID_NULL (0) is valid here; only the -1 default is skipped.
                        if id != -1 { values.push(id); }
                    }
                } else {
                    warn_user_type_xml(&format!("Skipping unknown child element {} in Binary XML file line #{}",
                        node.name, node.line as i32));
                    self.skip_depth = Some(self.depth);
                }
            }
            return Ok(());
        }
        if let Some((depth, name, is_profile)) = self.active_type.as_ref() {
            if self.depth != *depth + 1 { return Ok(()); }
            let details = self.types.get_mut(name).expect("active UserTypeFactory builder");
            match node.name.as_str() {
                "default-restrictions" => {
                    details.default_restrictions = parse_default_restrictions(&node)?;
                }
                "user-properties" => {
                    // TypedXmlPullParser conversion failures are caught by customizeBuilders;
                    // prior property setters (in XML order) and other builders survive.
                    if let Err(error) = update_default_user_properties(&node, details) {
                        self.warning = Some(error);
                    }
                }
                "badge-labels" | "badge-colors" | "badge-colors-dark" if *is_profile => {
                    self.array = Some((self.depth, node.name, Vec::new()));
                }
                _ => warn_user_type_xml(&format!("Unrecognized tag {} in Binary XML file line #{}",
                    node.name, node.line as i32)),
            }
            return Ok(());
        }
        match node.name.as_str() {
            "profile-type" | "full-type" => {
                let is_profile = node.name == "profile-type";
                let name = node.string_attribute("name")?;
                if let Some(name) = name.filter(|name| !name.is_empty()) {
                    // Only the header is present: applies the original immediate attributes,
                    // not final createUserTypeDetails validation or child-array assignment.
                    customize_named_user_type(&node, is_profile, &mut self.types, name.clone())?;
                    self.active_type = Some((self.depth, name, is_profile));
                } else {
                    warn_user_type_xml(&format!("Skipping user type with no name in Binary XML file line #{}", node.line as i32));
                    self.skip_depth = Some(self.depth);
                }
            }
            "change-user-type" => self.skip_depth = Some(self.depth),
            _ => {
                warn_user_type_xml(&format!("Skipping unknown element {} in Binary XML file line #{}", node.name, node.line as i32));
                self.skip_depth = Some(self.depth);
            }
        }
        Ok(())
    }

    fn commit_array(&mut self) {
        if let Some((_, kind, values)) = self.array.take() {
            let (_, name, _) = self.active_type.as_ref().expect("array's UserTypeFactory builder");
            let details = self.types.get_mut(name).expect("array's retained builder");
            match kind.as_str() {
                "badge-labels" => details.badge_resources.badge_labels_res_ids = values,
                "badge-colors" => details.badge_resources.badge_colors_res_ids = values,
                "badge-colors-dark" => details.badge_resources.dark_theme_badge_colors_res_ids = values,
                _ => unreachable!("UserTypeFactory array kind"),
            }
        }
    }

    fn end(&mut self) {
        if self.skip_depth == Some(self.depth) { self.skip_depth = None; }
        if self.array.as_ref().map(|(depth, _, _)| *depth) == Some(self.depth) {
            self.commit_array();
        }
        if self.active_type.as_ref().map(|(depth, _, _)| *depth) == Some(self.depth) {
            self.active_type = None;
        }
        self.depth = self.depth.saturating_sub(1);
    }

    fn finish(&mut self, end_document: bool, error: *const c_char) {
        if end_document {
            // nextElementWithin returns false on END_DOCUMENT as well as the closing tag.
            self.commit_array();
        } else if self.warning.is_none() {
            self.warning = Some(UserProductConfigLoadError::Bridge(c_error(
                error, "Cannot read user type configuration file")));
        }
        if let Some(warning) = &self.warning { warn_user_type_xml(&warning.to_string()); }
        // A failed next() does not reach setResAttributeArray's final setter. Drop only its
        // temporary list; all immediate header/restriction/property/rule effects stay applied.
        self.array = None;
    }
}

#[derive(Default)]
struct XmlDocumentBuilder {
    stack: Vec<XmlNode>,
    root: Option<XmlNode>,
}

impl XmlDocumentBuilder {
    fn start(
        &mut self,
        name: String,
        attributes: Vec<(String, XmlAttribute)>,
    ) -> Result<(), String> {
        if self.stack.is_empty() && self.root.is_some() {
            return Err("config_user_types has more than one document root".into());
        }
        self.stack.push(XmlNode {
            name,
            attributes,
            children: Vec::new(),
            line: u32::MAX,
        });
        Ok(())
    }

    fn end(&mut self, name: &str) -> Result<(), String> {
        let node = self
            .stack
            .pop()
            .ok_or_else(|| "config_user_types closes an unopened element".to_owned())?;
        if node.name != name {
            return Err(format!(
                "config_user_types closes {name:?} while {:?} is open",
                node.name
            ));
        }
        if let Some(parent) = self.stack.last_mut() {
            parent.children.push(node);
        } else if self.root.replace(node).is_some() {
            return Err("config_user_types has more than one document root".into());
        }
        Ok(())
    }

    fn finish(self) -> Result<XmlNode, String> {
        if !self.stack.is_empty() {
            return Err("config_user_types ended with unclosed XML elements".into());
        }
        self.root
            .ok_or_else(|| "config_user_types has no document root".to_owned())
    }
}

fn aosp_badge_resources(
    resource_ids: &BTreeMap<String, i32>,
    include_debug_user_type_resources: bool,
) -> Result<AospUserTypeBadgeResources, UserProductConfigLoadError> {
    let id = |name: &str| {
        resource_ids.get(name).copied().ok_or_else(|| {
            UserProductConfigLoadError::Invalid(format!(
                "framework bridge did not return required UserTypeFactory resource {name}"
            ))
        })
    };
    let managed = UserTypeBadgeResources {
        icon_badge_res_id: id("drawable/ic_corp_icon_badge_case")?,
        badge_plain_res_id: id("drawable/ic_corp_badge_case")?,
        badge_no_background_res_id: id("drawable/ic_corp_badge_no_background")?,
        badge_labels_res_ids: vec![
            id("string/managed_profile_label_badge")?,
            id("string/managed_profile_label_badge_2")?,
            id("string/managed_profile_label_badge_3")?,
        ],
        badge_colors_res_ids: vec![
            id("color/profile_badge_1")?,
            id("color/profile_badge_2")?,
            id("color/profile_badge_3")?,
        ],
        dark_theme_badge_colors_res_ids: vec![
            id("color/profile_badge_1_dark")?,
            id("color/profile_badge_2_dark")?,
            id("color/profile_badge_3_dark")?,
        ],
    };
    let clone_profile = UserTypeBadgeResources {
        icon_badge_res_id: id("drawable/ic_clone_icon_badge")?,
        badge_plain_res_id: id("drawable/ic_clone_badge")?,
        badge_no_background_res_id: id("drawable/ic_clone_badge")?,
        badge_labels_res_ids: vec![id("string/clone_profile_label_badge")?],
        badge_colors_res_ids: vec![id("color/system_neutral2_800")?],
        dark_theme_badge_colors_res_ids: vec![id("color/system_neutral2_900")?],
    };
    let test = if include_debug_user_type_resources {
        UserTypeBadgeResources {
            icon_badge_res_id: id("drawable/ic_test_icon_badge_experiment")?,
            badge_plain_res_id: id("drawable/ic_test_badge_experiment")?,
            badge_no_background_res_id: id("drawable/ic_test_badge_no_background")?,
            badge_labels_res_ids: managed.badge_labels_res_ids.clone(),
            badge_colors_res_ids: managed.badge_colors_res_ids.clone(),
            dark_theme_badge_colors_res_ids: managed.dark_theme_badge_colors_res_ids.clone(),
        }
    } else {
        UserTypeBadgeResources::default()
    };
    Ok(AospUserTypeBadgeResources {
        managed,
        clone_profile,
        test,
    })
}

fn apply_user_type_configuration(
    root: &XmlNode,
    user_types: &mut BTreeMap<String, UserTypeDetails>,
) -> Result<(i32, Vec<UserTypeUpgrade>), UserProductConfigLoadError> {
    let version = user_type_version(root)?;
    customize_user_types(root, user_types)?;
    Ok((version, user_type_upgrades(root, user_types)?))
}

fn require_user_types_root(root: &XmlNode) -> Result<(), UserProductConfigLoadError> {
    if root.name != "user-types" {
        return Err(UserProductConfigLoadError::Invalid(format!(
            "expected config_user_types root user-types, found {}",
            root.name
        )));
    }
    Ok(())
}

fn user_type_version(root: &XmlNode) -> Result<i32, UserProductConfigLoadError> {
    if let Err(error) = require_user_types_root(root) {
        warn_user_type_xml(&error.to_string());
        return Ok(0);
    }
    Ok(match root.string_attribute("version")? {
        Some(value) => {
            match XmlValue::String(value).required_i32("version") {
                Ok(version) => version,
                Err(error) => {
                    #[cfg(target_os = "android")]
                    log_user_number_format(&error, root.line)?;
                    return Err(error);
                }
            }
        }
        None => 0,
    })
}

fn customize_user_types(
    root: &XmlNode,
    user_types: &mut BTreeMap<String, UserTypeDetails>,
) -> Result<(), UserProductConfigLoadError> {
    if let Err(error) = require_user_types_root(root) {
        warn_user_type_xml(&error.to_string());
        return Ok(());
    }
    for child in &root.children {
        match child.name.as_str() {
            "profile-type" => customize_user_type(child, true, user_types)?,
            "full-type" => customize_user_type(child, false, user_types)?,
            // UserTypeFactory parses these in a distinct pass with fresh default builders.
            "change-user-type" => {}
            // AOSP logs and skips unknown top-level tags.
            _ => {}
        }
    }
    Ok(())
}

fn user_type_upgrades(
    root: &XmlNode,
    user_types: &BTreeMap<String, UserTypeDetails>,
) -> Result<Vec<UserTypeUpgrade>, UserProductConfigLoadError> {
    if let Err(error) = require_user_types_root(root) {
        warn_user_type_xml(&error.to_string());
        return Ok(Vec::new());
    }
    root
        .children
        .iter()
        .filter(|child| child.name == "change-user-type")
        .map(|child| parse_user_type_upgrade(child, user_types))
        .collect()
}

fn customize_user_type(
    node: &XmlNode,
    is_profile: bool,
    user_types: &mut BTreeMap<String, UserTypeDetails>,
) -> Result<(), UserProductConfigLoadError> {
    let Some(type_name) = node.string_attribute("name")? else {
        // `UserTypeFactory` logs and skips a no-name element.
        return Ok(());
    };
    if type_name.is_empty() {
        return Ok(());
    }
    customize_named_user_type(node, is_profile, user_types, type_name)
}

fn customize_named_user_type(node: &XmlNode, is_profile: bool,
    user_types: &mut BTreeMap<String, UserTypeDetails>, type_name: String)
    -> Result<(), UserProductConfigLoadError> {
    if type_name.starts_with("android.") {
        #[cfg(target_os = "android")]
        native_framework::native_log_output::info_record(native_framework::native_log_output::SYSTEM, "UserTypeFactory", &format!("Customizing user type {type_name}"));
        let details = user_types.get(&type_name).ok_or_else(|| {
            user_argument_error(format!("Illegal custom user type name {type_name}: Non-AOSP user types cannot start with 'android.'"))
        })?;
        let valid_base = (is_profile && details.base_flags == FLAG_PROFILE)
            || (!is_profile && details.base_flags == FLAG_FULL);
        if !valid_base {
            let base = match details.base_flags {
                FLAG_FULL => "FULL", FLAG_SYSTEM => "SYSTEM", FLAG_PROFILE => "PROFILE",
                value if value == FLAG_FULL | FLAG_SYSTEM => "FULL|SYSTEM",
                _ => unreachable!("built-in UserTypeFactory base classification"),
            };
            return Err(user_argument_error(format!("Wrong base type to customize user type ({type_name}), which is type {base}")));
        }
    } else if is_profile {
        #[cfg(target_os = "android")]
        native_framework::native_log_output::info_record(native_framework::native_log_output::SYSTEM, "UserTypeFactory", &format!("Creating custom user type {type_name}"));
        // Java allocates and inserts a fresh Builder for every OEM profile declaration. A later
        // declaration therefore replaces the former one instead of incrementally modifying it.
        user_types.insert(type_name.clone(), new_oem_profile_type(type_name.clone()));
    } else {
        return Err(user_argument_error(format!("Creation of non-profile user type ({type_name}) is not currently supported.")));
    }

    let details = user_types
        .get_mut(&type_name)
        .expect("validated UserTypeFactory entry");
    if is_profile {
        if let Some(value) = node.string_attribute("max-allowed-per-parent")? {
            details.set_max_allowed_per_parent_from_aosp(
                XmlValue::String(value).required_i32("max-allowed-per-parent")?,
            );
        }
        set_badge_resource(
            node,
            "icon-badge",
            &mut details.badge_resources.icon_badge_res_id,
        )?;
        set_badge_resource(
            node,
            "badge-plain",
            &mut details.badge_resources.badge_plain_res_id,
        )?;
        set_badge_resource(
            node,
            "badge-no-background",
            &mut details.badge_resources.badge_no_background_res_id,
        )?;
    }
    if let Some(value) = node.string_attribute("enabled")? {
        details.enabled = XmlValue::String(value).required_i32("enabled")? != 0;
    }
    if let Some(value) = node.string_attribute("max-allowed")? {
        details.set_max_allowed_from_aosp(XmlValue::String(value).required_i32("max-allowed")?);
    }
    for child in &node.children {
        match child.name.as_str() {
            "default-restrictions" => {
                details.default_restrictions = parse_default_restrictions(child)?;
            }
            "badge-labels" if is_profile => {
                details.badge_resources.badge_labels_res_ids = parse_resource_array(child);
            }
            "badge-colors" if is_profile => {
                details.badge_resources.badge_colors_res_ids = parse_resource_array(child);
            }
            "badge-colors-dark" if is_profile => {
                details.badge_resources.dark_theme_badge_colors_res_ids =
                    parse_resource_array(child);
            }
            "user-properties" => update_default_user_properties(child, details)?,
            // Android 14 intentionally does not parse custom settings or cross-profile filters
            // here (UserTypeFactory TODO b/176973369). Built-in values remain in the initial
            // builder; custom XML children are logged and ignored by Java.
            _ => {}
        }
    }
    details.refresh_badge_count();
    Ok(())
}

fn set_badge_resource(node: &XmlNode, name: &str, output: &mut i32) -> Result<(), UserProductConfigLoadError> {
    if node.string_attribute(name)?.is_some() {
        let attribute = node.attribute(name).expect("a non-null value has an attribute");
        // `getAttributeResourceValue(..., Resources.ID_NULL)` returns zero for @null/invalid
        // references and must overwrite an existing built-in value when the attribute is present.
        *output = attribute.resource_id.unwrap_or(0);
    }
    Ok(())
}

fn parse_default_restrictions(node: &XmlNode) -> Result<RestrictionSet, UserProductConfigLoadError> {
    let mut restrictions = RestrictionSet::new();
    for (name, attribute) in &node.attributes {
        if attribute.namespaced || !is_valid_restriction(name) { continue; }
        let value = match attribute.value() {
            Ok(value) => value.boolean_or_false(),
            // TypedXmlPullParser.getAttributeBoolean(namespace,name,default) catches Exception,
            // including XmlBlock's TYPE_NULL IndexOutOfBoundsException, and returns false.
            #[cfg(target_os = "android")]
            Err(error) if catch_user_exception(&error) => false,
            Err(error) => return Err(error),
        };
        if value { restrictions.insert(name.clone()); }
    }
    Ok(restrictions)
}

fn parse_resource_array(node: &XmlNode) -> Vec<i32> {
    node.children
        .iter()
        .filter(|child| child.name == "item")
        .filter_map(|child| {
            child
                .attribute("res")
                .and_then(|attribute| attribute.resource_id)
        })
        .collect()
}

fn update_default_user_properties(
    node: &XmlNode,
    details: &mut UserTypeDetails,
) -> Result<(), UserProductConfigLoadError> {
    for (name, attribute) in &node.attributes {
        let value = match name.as_str() {
            "showInLauncher"
            | "showInSettings"
            | "inheritDevicePolicy"
            | "crossProfileIntentFilterAccessControl"
            | "crossProfileIntentResolutionStrategy" => {
                let result = attribute.value().and_then(|value| value.required_i32(name));
                #[cfg(target_os = "android")]
                let result = result.map_err(|error| property_integer_error(name, error));
                AttributeValue::Int(result?)
            }
            "startWithParent"
            | "useParentsContacts"
            | "updateCrossProfileIntentFiltersOnOTA"
            | "mediaSharedWithParent"
            | "credentialShareableWithParent"
            | "deleteAppWithParent" => {
                // The forced boolean overload does not catch the underlying String getter.
                // Only a successfully read but invalid boolean becomes a checked XML error.
                let raw = attribute.value()?;
                let result = raw.required_boolean(name);
                #[cfg(target_os = "android")]
                let result = result.map_err(|_| {
                    let value = match &raw { XmlValue::String(value) => value.as_str(), _ => "null" };
                    user_xml_exception("org.xmlpull.v1.XmlPullParserException",
                        &format!("Invalid attribute {name}: {value}"), false)
                });
                AttributeValue::Boolean(result?)
            }
            // UserProperties logs and ignores unknown attributes.
            _ => {
                #[cfg(target_os = "android")]
                native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM, "UserProperties",
                    &format!("Skipping unknown property {name}"));
                #[cfg(not(target_os = "android"))]
                eprintln!("UserProperties: Skipping unknown property {name}");
                continue;
            }
        };
        details.default_user_properties.insert(name.clone(), value);
    }
    Ok(())
}

fn parse_user_type_upgrade(
    node: &XmlNode,
    user_types: &BTreeMap<String, UserTypeDetails>,
) -> Result<UserTypeUpgrade, UserProductConfigLoadError> {
    let from_type = node.string_attribute("from")?;
    let to_type = node.string_attribute("to")?;
    if let Some(from_type) = &from_type { validate_upgrade_type_is_profile(from_type, user_types)?; }
    if let Some(to_type) = &to_type { validate_upgrade_type_is_profile(to_type, user_types)?; }
    Ok(UserTypeUpgrade {
        from_type,
        to_type,
        when_version_leq: node.required_i32("whenVersionLeq")?,
    })
}

fn validate_upgrade_type_is_profile(
    user_type: &str,
    user_types: &BTreeMap<String, UserTypeDetails>,
) -> Result<(), UserProductConfigLoadError> {
    if let Some(details) = user_types.get(user_type) {
        if !details.is_profile() {
            return Err(user_argument_error(format!("Illegal upgrade of user type {user_type} : Can only upgrade profiles user types")));
        }
    }
    Ok(())
}

fn user_argument_error(message: String) -> UserProductConfigLoadError {
    #[cfg(target_os = "android")]
    { user_xml_exception("java.lang.IllegalArgumentException", &message, true) }
    #[cfg(not(target_os = "android"))]
    { UserProductConfigLoadError::Invalid(message) }
}

pub(crate) fn upgrade_consumer_error(class: &'static str, message: Option<&str>)
    -> UserProductConfigLoadError {
    #[cfg(target_os = "android")]
    { user_exception(class, message, true) }
    #[cfg(not(target_os = "android"))]
    { UserProductConfigLoadError::Invalid(message.unwrap_or(class).to_owned()) }
}

fn validate_user_type_details(
    details: &mut UserTypeDetails,
) -> Result<(), UserProductConfigLoadError> {
    let valid_base = details.base_flags == FLAG_FULL
        || details.base_flags == FLAG_PROFILE
        || details.base_flags == FLAG_SYSTEM
        || details.base_flags == (FLAG_FULL | FLAG_SYSTEM);
    if !valid_base {
        return Err(user_argument_error(format!(
            "UserTypeDetails {} has invalid baseType: {}",
            details.name, details.base_flags
        )));
    }
    let forbidden = FLAG_INITIALIZED | FLAG_QUIET_MODE | FLAG_FULL | FLAG_SYSTEM | FLAG_PROFILE;
    if details.default_property_flags & forbidden != 0 {
        return Err(user_argument_error(format!(
            "UserTypeDetails {} has invalid flags: {:x}",
            details.name, details.default_property_flags
        )));
    }
    let has_system = details.base_flags & FLAG_SYSTEM != 0;
    let has_primary = details.default_property_flags & FLAG_PRIMARY != 0;
    if has_system != has_primary {
        return Err(user_argument_error(format!(
            "UserTypeDetails {} cannot be SYSTEM xor PRIMARY.",
            details.name
        )));
    }
    if details.default_property_flags & FLAG_MAIN != 0 && details.max_allowed_raw != 1 {
        return Err(user_argument_error(format!(
            "UserTypeDetails {} must not sanction more than one MainUser.",
            details.name
        )));
    }
    if details.has_badge() {
        if details.badge_resources.badge_labels_res_ids.is_empty() {
            return Err(user_argument_error(format!(
                "UserTypeDetails {} has badge but no badgeLabels.",
                details.name
            )));
        }
        if details.badge_resources.badge_colors_res_ids.is_empty() {
            return Err(user_argument_error(format!(
                "UserTypeDetails {} has badge but no badgeColors.", details.name)));
        }
        if details
            .badge_resources
            .dark_theme_badge_colors_res_ids
            .is_empty()
        {
            details.badge_resources.dark_theme_badge_colors_res_ids =
                details.badge_resources.badge_colors_res_ids.clone();
        }
    }
    if !details.is_profile() && !details.default_cross_profile_intent_filters.is_empty() {
        return Err(user_argument_error(format!(
            "UserTypeDetails {} has a non empty defaultCrossProfileIntentFilters",
            details.name
        )));
    }
    details.refresh_badge_count();
    Ok(())
}
