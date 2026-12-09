// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original default InstantAppResolver selected by its resource override field.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_client::InwardApplicationContext;
use native_context_sdk::{ApplicationInfo, Context, PackageManager};
use native_handler_runtime::CallbackFailure;

pub enum InstantAppResolver {
    Default,
    // Original Quickstep subclass's mPM, fetched even though its two selected
    // overrides read the supplied Info/component rather than querying it.
    Quickstep { _package_manager: Option<PackageManager> },
}
impl InstantAppResolver {
    pub fn new_instance(context: &InwardApplicationContext) -> Result<Self, CallbackFailure> {
        let application = context.rooted()?;
        let class = Context::from(&application).context_resources()
            .map_err(|error| error.into_callback_failure())?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .text(crate::r::INSTANT_APP_RESOLVER_CLASS)
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
        if class.is_empty() { return Ok(Self::Default); }
        if class == "com.android.quickstep.InstantAppResolverImpl".to_utf16_vec() {
            let package_manager = Context::from(&application).package_manager()
                .map_err(native_context_sdk::Error::into_callback_failure)?;
            return Ok(Self::Quickstep { _package_manager: package_manager });
        }
        Err(CallbackFailure::new(UnpairedResolverOverride))
    }
    /// Original base implementation; this is not a guessed PackageManager result.
    pub fn is_instant_app(&self, info: &ApplicationInfo) -> bool {
        match self { Self::Default => false, Self::Quickstep { .. } => info.is_instant_app() }
    }
    pub fn is_instant_app_info(&self, info: &crate::model::data::app_info::AppInfo)
        -> Result<bool, CallbackFailure> {
        match self {
            Self::Default => Ok(false),
            Self::Quickstep { .. } => match &info.component_name {
                None => Ok(false),
                Some(component) => Ok(component.class_name()? == "@instantapp".to_utf16_vec()),
            },
        }
    }
}
#[derive(Debug)]
struct UnpairedResolverOverride;
impl std::fmt::Display for UnpairedResolverOverride {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("NativeBoundary: selected InstantAppResolver override constructor is unpaired")
    }
}
impl std::error::Error for UnpairedResolverOverride {}
