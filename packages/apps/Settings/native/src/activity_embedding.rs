// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original APP ActivityEmbeddingUtils gates. Window availability/rules remain AndroidX-owned.

use std::sync::{Arc, Mutex};
use native_application_client::{Application, ApplicationContext};
use native_androidx_window_embedding::{EmbeddingBackend, SplitSupportStatus};
use native_handler_runtime::CallbackFailure;

const LARGE_SCREEN_OPTIMIZATION_PROPERTY: &str = "persist.settings.large_screen_opt.enabled";

// Java's static final field is initialized once on first ActivityEmbeddingUtils use. The
// SystemProperties value is not re-read for later onCreate or observer callbacks.
static SHOULD_ENABLE_LARGE_SCREEN_OPTIMIZATION: Mutex<
    Option<Result<bool, CallbackFailure>>,
> = Mutex::new(None);

/// The property read precedes SplitController.getInstance/getSplitSupportStatus and a false
/// property short-circuits that owner entirely. The empty CVD property uses the original true
/// default, not false.
pub fn should_enable_large_screen_optimization(
) -> Result<bool, CallbackFailure> {
    let mut state = SHOULD_ENABLE_LARGE_SCREEN_OPTIMIZATION
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    state
        .get_or_insert_with(|| {
            native_system_properties_read_sdk::get_boolean(LARGE_SCREEN_OPTIMIZATION_PROPERTY, true)
        })
        .clone()
}

/// SettingsApplication's exact post-SPA short circuits. The backend is only passed
/// for its already-captured Application source; this does not add another Context getter.
pub fn initialize_after_spa(application: &Application) -> Result<(), CallbackFailure> {
    let Some(backend) = settings_split_backend(|| application.application_context()
        .map_err(crate::feature_factory::protocol_failure))? else { return Ok(()); };
    if !large_screen_flag(application)? { return Ok(()); }
    if user_setup_complete(application)? {
        crate::embedding_rules::RulesController::new(application.clone())?.init_rules()
    } else {
        crate::device_provisioned_observer::register(application.clone(), &backend.application_reference())
    }
}

fn settings_split_backend(application_context: impl FnOnce()
    -> Result<Option<ApplicationContext>, CallbackFailure>)
    -> Result<Option<Arc<EmbeddingBackend>>, CallbackFailure> {
    if !should_enable_large_screen_optimization()? {
        return Ok(None);
    }
    let backend = native_androidx_window_embedding::get_instance(application_context)?;
    Ok((backend.split_support_status()? == SplitSupportStatus::Available).then_some(backend))
}

/// SettingsInitialize's same isSettingsSplitEnabled(Context) call. Preserve the
/// ReceiverRestrictedContext's virtual Application getter and SDK's lazy evaluation.
pub fn settings_split_enabled(context: &native_application_abi::Context)
    -> Result<bool, CallbackFailure> {
    settings_split_backend(|| Ok(ApplicationContext::from_context(context)))
        .map(|backend| backend.is_some())
}

/// The original initRules recheck, including each original log and evaluation order.
pub fn embedding_activity_enabled(application: &Application) -> Result<bool, CallbackFailure> {
    if settings_split_backend(|| application.application_context()
        .map_err(crate::feature_factory::protocol_failure))?.is_none() {
        native_log_output::debug(0, "ActivityEmbeddingUtils", "isSettingsSplitSupported = false");
        return Ok(false);
    }
    if !large_screen_flag(application)? {
        native_log_output::debug(0, "ActivityEmbeddingUtils", "isFlagEnabled = false");
        return Ok(false);
    }
    if !user_setup_complete(application)? {
        native_log_output::debug(0, "ActivityEmbeddingUtils", "isUserSetupComplete = false");
        return Ok(false);
    }
    native_log_output::debug(0, "ActivityEmbeddingUtils", "isEmbeddingActivityEnabled = true");
    Ok(true)
}

pub fn global_flag(application: &Application, name: &str,
    decide: fn(Option<&str>) -> Result<bool, native_feature_flag_utils_client::PropertyError>)
    -> Result<bool, CallbackFailure> {
    let resolver = application.content_resolver()?;
    let user = application.user_id().map_err(crate::feature_factory::protocol_failure)?;
    let settings = native_settings_app_sdk::NativeAppContextSettingsClient::from_resolver_client(resolver, user)
        .map_err(native_content_error::ContentError::into_callback_failure)?;
    let value = settings.global_string(name).map_err(native_content_error::ContentError::into_callback_failure)?;
    decide(value.as_deref()).map_err(CallbackFailure::new)
}

fn large_screen_flag(application: &Application) -> Result<bool, CallbackFailure> {
    global_flag(application, "settings_support_large_screen",
        native_feature_flag_utils_client::settings_support_large_screen)
}

/// WizardManagerHelper API-34 branch: the actual resolver's Secure integer must equal 1.
pub fn user_setup_complete(application: &Application) -> Result<bool, CallbackFailure> {
    native_settings_app_sdk::secure_int(&application.content_resolver()?, "user_setup_complete", 0)
        .map(|value| value == 1)
}
