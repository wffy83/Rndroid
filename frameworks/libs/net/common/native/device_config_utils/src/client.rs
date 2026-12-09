// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 DeviceConfigUtils's required Connectivity resource and module-version queries.
//! Context/Package/DeviceConfig remain their original owners; only sModuleVersion is cached.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_context_sdk::Context as NativeApplicationContext;
use native_device_config_read::DeviceConfigInterface;
use native_throwable_print_abi::BorrowedException;

const TAG: &str = "DeviceConfigUtils";
/// Original DeviceConfigUtils.TETHERING_MODULE_NAME, also used by its storage consumer.
pub const TETHERING_MODULE: &str = "com.android.tethering";
const RESOURCES_DIRECTORY: &str = "/apex/com.android.tethering/";

/// Original checked failures remain distinct from Package/DeviceConfig runtime failures.
#[derive(Debug)]
pub enum Error {
    /// Original PackageManager or DeviceConfig exception, without a false-result fallback.
    Framework(native_context_sdk::Error),
    /// Original IllegalArgumentException for a non-tethering module.
    InvalidModule,
    /// Original IllegalStateException when no matching resource APK exists.
    NoResources,
    /// Original IllegalStateException when the selected name has no connectivity prefix.
    InvalidResourcesPackage(String),
    /// Original Log output/RuntimeInit failure, keeping its owned failure payload.
    Log(native_handler_runtime::CallbackFailure),
}
impl std::fmt::Display for Error {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Framework(error) => std::fmt::Display::fmt(error, out),
            Self::InvalidModule => out.write_str("This method is only usable by the tethering module"),
            Self::NoResources => out.write_str("No connectivity resource package found"),
            Self::InvalidResourcesPackage(name) => write!(out, "Invalid connectivity resources package: {name}"),
            Self::Log(error) => std::fmt::Display::fmt(error, out),
        }
    }
}
impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self { Self::Framework(error) => Some(error), Self::Log(error) => Some(error), _ => None }
    }
}
impl From<binder::Status> for Error {
    fn from(error: binder::Status) -> Self { Self::Framework(native_context_sdk::Error::Framework(error)) }
}
impl From<native_context_sdk::Error> for Error {
    fn from(error: native_context_sdk::Error) -> Self { Self::Framework(error) }
}

/// Fresh original action/MATCH_SYSTEM_ONLY PackageManager query. Does not borrow or populate
/// ConnectivityResources.mResourcesContext; that is a separate owner instance's cache.
pub fn get_connectivity_resources_package_name(context: &NativeApplicationContext)
    -> Result<String, Error> {
    let manager = context.package_manager()?.ok_or_else(|| binder::Status::new_exception_str(
        binder::ExceptionCode::NULL_POINTER, Some("PackageManager was null")))?;
    let mut packages = manager.connectivity_resource_activities()?;
    packages.retain(|package| package.sourceDir.starts_with(RESOURCES_DIRECTORY));
    if packages.len() > 1 {
        let message = format!("More than one connectivity resources package found: {packages:?}");
        unsafe { native_log_wtf::wtf_exception(native_log_output::MAIN, TAG, &message,
            native_throwable_print_abi::Cause { context: std::ptr::null_mut(), release: None,
                describe: None, print_stack: None, readout: BorrowedException::UNAVAILABLE }) }
            .map_err(|error| Error::Log(error.into_callback_failure()))?;
    }
    packages.first().map(|package| package.packageName.clone()).ok_or(Error::NoResources)
}

// The outer catch logs the exact second PackageManager failure and its original capture.
fn log_missing_module(missing: native_handler_runtime::CallbackFailure) -> Result<(), Error> {
    let Some(exception) = native_throwable_sdk::borrowed_readout(&missing) else {
        // Missing readout is not completed Log.e; preserve the declared original failure.
        return Err(Error::Framework(native_context_sdk::Error::NameNotFound(missing)));
    };
    unsafe { native_log_output::write_exception_utf16(native_log_output::MAIN, 6,
        &TAG.to_utf16_vec(),
        &"Could not find the module name".to_utf16_vec(), exception) }
        .map(|_| ()).map_err(Error::Log)
}

fn module_version(context: &NativeApplicationContext) -> Result<i64, Error> {
    // Original volatile accesses are separate: no extra lock/single-flight changes races.
    if native_net_device_config_utils::module_version() >= 0 {
        return Ok(native_net_device_config_utils::module_version());
    }
    let resources = get_connectivity_resources_package_name(context)?;
    let prefix_length = resources.find("connectivity")
        .ok_or_else(|| Error::InvalidResourcesPackage(resources.clone()))?;
    let prefix = &resources[..prefix_length];
    let manager = context.package_manager()?.ok_or_else(|| binder::Status::new_exception_str(
        binder::ExceptionCode::NULL_POINTER, Some("PackageManager was null")))?;
    let version = match manager.package_info_match_apex(&format!("{prefix}tethering")) {
        Ok(info) => info.versionCode,
        Err(native_context_sdk::Error::NameNotFound(missing)) => {
            native_log_output::debug_record(native_log_output::MAIN, TAG, "Device is using go modules");
            drop(missing);
            let name = format!("{prefix}go.tethering");
            manager.package_info_match_apex(&name)?.versionCode
        }
        Err(error) => return Err(error.into()),
    };
    native_net_device_config_utils::set_module_version(version);
    Ok(native_net_device_config_utils::module_version())
}

/// Original getDeviceConfigPropertyInt: malformed/missing values default silently;
/// provider and permission failures are not caught or logged as malformed input.
pub fn get_property_int(config: &dyn DeviceConfigInterface, namespace: &str, name: &str,
    default: i32) -> binder::Result<i32> {
    Ok(config.get_string(namespace, name)?
        .and_then(|value| native_decimal_parse::i32_from_utf16(&value.to_utf16_vec()))
        .unwrap_or(default))
}

/// Original Boolean.parseBoolean: only an absent value selects the supplied default.
pub fn get_property_boolean(config: &dyn DeviceConfigInterface, namespace: &str, name: &str,
    default: bool) -> binder::Result<bool> {
    Ok(config.get_string(namespace, name)?
        .map_or(default, |value| value.eq_ignore_ascii_case("true")))
}

/// Original module overload. Resolve the version before reading the property, including when
/// the property's default would disable the feature. Only NameNotFound selects false early.
pub fn is_feature_enabled(context: &NativeApplicationContext, config: &dyn DeviceConfigInterface,
    namespace: &str, name: &str, module: &str, default_enabled: bool) -> Result<bool, Error> {
    if module != TETHERING_MODULE { return Err(Error::InvalidModule); }
    let version = match module_version(context) {
        Ok(version) => version,
        Err(Error::Framework(native_context_sdk::Error::NameNotFound(missing))) => {
            log_missing_module(missing)?;
            return Ok(false);
        }
        Err(error) => return Err(error),
    };
    // DeviceConfigUtils catches NumberFormatException without DeviceConfig.getInt's logging.
    let property = get_property_int(config, namespace, name, 0)?;
    Ok((property == 0 && default_enabled) || (property != 0 && version >= i64::from(property)))
}
