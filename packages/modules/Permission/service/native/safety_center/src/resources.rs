// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SafetyCenterResourcesContext and SafetyCenterConfigReader's original XML-loading edge.

use super::{Config, ConfigError, StringResources, parse};
use native_framework::{native_binder_failure_sdk::status_to_callback_failure,
    native_context_impl::NativeApplicationContext, native_handler_runtime::CallbackFailure,
    native_log_output::{self as log, MAIN}, native_log_wtf,
    native_system_resources, native_system_resources_client::{AssetManager, ResourceReadError, Resources, Theme},
    native_throwable_sdk::{self, CatchMembership}};
use std::error::Error;

/// The original resource APK discovery action declared by SafetyCenterResources.
pub const RESOURCES_ACTION: &str = "com.android.safetycenter.intent.action.SAFETY_CENTER_RESOURCES_APK";
const PERMISSION_APEX: &str = "/apex/com.android.permission";
const TAG: &str = "SafetyCenterResContext";
const CONFIG_TAG: &str = "SafetyCenterConfigReade";

/// Reads the platform boolean through the original System and Context Resources.
pub fn device_supports_safety_center(context: &NativeApplicationContext) -> Result<bool, CallbackFailure> {
    let id = Resources::system().named_identifier("config_enableSafetyCenter", "bool", "android")
        .map_err(ResourceReadError::into_callback_failure)?;
    context.context_resources().map_err(ResourceReadError::into_callback_failure)?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?.boolean(id).map_err(ResourceReadError::into_callback_failure)
}

/// Holds the same resources discovered through PackageManager for one SafetyCenterService.
/// - context / member / original SystemServer Context / service lifetime.
/// - assets, resources, theme / member / real resource APK Context values / service lifetime.
pub struct SafetyCenterResources {
    context: NativeApplicationContext,
    package_name: Option<String>,
    assets: Option<AssetManager>,
    resources: Option<Resources>,
    theme: Option<Theme>,
}

impl SafetyCenterResources {
    /// Constructor only retains the base Context. Package lookup belongs to init/getters.
    pub fn new(context: NativeApplicationContext) -> Self {
        Self { context, package_name: None, assets: None, resources: None, theme: None }
    }

    /// Preloads the original AssetManager, Resources and Theme in startup order.
    pub fn init(&mut self) -> Result<(), CallbackFailure> {
        self.assets()?;
        self.resources()?;
        self.theme()?;
        Ok(())
    }

    /// Original getResourcesApkPkgName. A missing candidate is retried on the next call.
    pub fn package_name(&mut self) -> Result<Option<&str>, CallbackFailure> {
        if self.package_name.is_none() {
            let manager = self.context.package_manager().map_err(status_to_callback_failure)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let results = manager.system_resource_activities(RESOURCES_ACTION).map_err(status_to_callback_failure)?;
            if results.len() > 1 {
                log::warning(MAIN, TAG, "Found > 1 APK that can resolve Safety Center resources APK intent:");
                for result in &results {
                    log::warning(MAIN, TAG, &format!("- pkg:{} at:{}", result.packageName, result.sourceDir));
                }
            }
            match results.into_iter().find(|result| result.sourceDir.starts_with(PERMISSION_APEX)) {
                Some(result) => {
                    log::info(MAIN, TAG, &format!("Found Safety Center resources APK at: {}", result.packageName));
                    self.package_name = Some(result.packageName);
                }
                None => { log::error(MAIN, TAG, "Attempted to fetch resources before Safety Center resources APK is loaded!"); }
            }
        }
        Ok(self.package_name.as_deref())
    }

    fn package_context(&mut self) -> Result<Option<NativeApplicationContext>, CallbackFailure> {
        let Some(name) = self.package_name()?.map(str::to_owned) else { return Ok(None); };
        let user = self.context.registration_user_id();
        match self.context.create_package_context_resource_only(&name, user) {
            Ok(Some(context)) => Ok(Some(context)),
            Ok(None) => {
                report_missing_context(&name)?;
                Ok(None)
            }
            Err(error) if native_throwable_sdk::has_catch_membership(&error, CatchMembership::NameNotFound) => {
                report_missing_context(&error.to_string())?;
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }

    /// Original cached assets; resource Context creation still belongs to ActivityThread.
    pub fn assets(&mut self) -> Result<Option<&AssetManager>, CallbackFailure> {
        if self.assets.is_none() {
            if let Some(context) = self.package_context()? {
                let resources = context.context_resources().map_err(ResourceReadError::into_callback_failure)?
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                self.assets = Some(resources.assets()?);
            }
        }
        Ok(self.assets.as_ref())
    }

    /// Original cached resources, preserving a genuinely missing package/context value.
    pub fn resources(&mut self) -> Result<Option<&Resources>, CallbackFailure> {
        if self.resources.is_none() {
            if let Some(context) = self.package_context()? {
                self.resources = context.context_resources().map_err(ResourceReadError::into_callback_failure)?;
            }
        }
        Ok(self.resources.as_ref())
    }

    /// Original cached theme and its Context's theme application.
    pub fn theme(&mut self) -> Result<Option<&Theme>, CallbackFailure> {
        if self.theme.is_none() {
            if let Some(context) = self.package_context()? {
                self.theme = Some(context.get_theme_classified()?);
            }
        }
        Ok(self.theme.as_ref())
    }

    /// Resolves and parses the actual RRO-selected raw config. Missing data or a ParseException
    /// returns None, the original ConfigReader disabling result. Resource failures propagate.
    pub fn read_config(&mut self) -> Result<Option<Config>, CallbackFailure> {
        let Some(package) = self.package_name()?.map(str::to_owned) else {
            log::error(MAIN, CONFIG_TAG, "Cannot get safety center config file, safety center will be disabled.");
            return Ok(None);
        };
        let Some(resources) = self.resources()? else {
            log::error(MAIN, CONFIG_TAG, "Cannot get safety center config file, safety center will be disabled.");
            return Ok(None);
        };
        let id = resources.named_identifier("safety_center_config", "raw", &package)
            .map_err(ResourceReadError::into_callback_failure)?;
        if id == 0 {
            log::error(MAIN, CONFIG_TAG, "Cannot get safety center config file, safety center will be disabled.");
            return Ok(None);
        }
        let raw = resources.open_raw_resource(id)?;
        // This local lease closes the original asset when parsing finishes. Java retained
        // the unclosed stream until its AssetInputStream cleanup; the config retains no stream.
        let stream = unsafe { native_system_resources::borrowed_asset_input_stream(raw.as_reference()) }?;
        let mut buffer = [0u8; 4096];
        let mut input = Vec::new();
        loop {
            match stream.read(Some(&mut buffer)) {
                Ok(-1) => break,
                Ok(count) => input.extend_from_slice(&buffer[..count as usize]),
                Err(error) if native_throwable_sdk::has_catch_membership(&error, CatchMembership::IOException) => {
                    log::error(MAIN, CONFIG_TAG, &format!("Cannot read SafetyCenterConfig, safety center will be disabled: {error}"));
                    return Ok(None);
                }
                Err(error) => return Err(error),
            }
        }
        match parse(input.as_slice(), resources) {
            Ok(config) => {
                log::info(MAIN, CONFIG_TAG, "SafetyCenterConfig read successfully");
                Ok(Some(config))
            }
            Err(ConfigError::Parse(error)) => {
                let message = error.source().map_or_else(|| error.to_string(), |cause| format!("{error}: {cause}"));
                log::error(MAIN, CONFIG_TAG, &format!("Cannot read SafetyCenterConfig, safety center will be disabled: {message}"));
                Ok(None)
            }
            Err(ConfigError::Resource(error)) => Err(error),
        }
    }
}

impl StringResources for Resources {
    fn string_identifier(&self, package: &str, entry: &str) -> Result<u32, CallbackFailure> {
        self.named_identifier(entry, "string", package).map_err(ResourceReadError::into_callback_failure)
    }

    fn string(&self, id: u32) -> Result<String, CallbackFailure> {
        Resources::string(self, id).map_err(ResourceReadError::into_callback_failure)
    }
}

fn report_missing_context(cause: &str) -> Result<(), CallbackFailure> {
    native_log_wtf::wtf_message(MAIN, TAG, &format!("Failed to load resources: {cause}"))
        .map(|_| ()).map_err(native_log_wtf::LogPrintFailure::into_callback_failure)
}
