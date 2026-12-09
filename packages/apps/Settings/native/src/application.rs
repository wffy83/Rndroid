// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SettingsApplication's original onCreate order, including embedding rules/observer setup.
//!
//! This source is not an image factory. A selected Application must still be constructed and
//! attached by ActivityThread before `on_create`; no incomplete factory is published from here.

use native_application_client::Application;
use native_content_error::ContentError;
use native_settings_app_sdk::NativeAppContextSettingsClient;
use native_feature_flag_utils_client::PropertyError;

use crate::{activity_embedding, elapsed_time, spa_environment};

const SPA_METRICS: &str = "settings_enable_spa_metrics";

/// Preserves the producer that failed during SettingsApplication.onCreate.
#[derive(Debug)]
pub enum OnCreateError {
    /// Attached Application Context/ContentResolver lookup failed at its original position.
    Context(String),
    /// Original producer-issued failure from the actual typed Context getter.
    Original(native_handler_runtime::CallbackFailure),
    /// ElapsedTimeUtils' same-Context SharedPreferences operation failed.
    Elapsed(elapsed_time::AssignError<ElapsedContextError>),
    /// Original Settings.Global read failed through the shared NameValueCache.
    Settings(ContentError),
    /// Original FeatureFlagUtils property read failed after the Settings read.
    FeatureProperty(PropertyError),
}

impl std::fmt::Display for OnCreateError {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(output, "NativeBoundary: SettingsApplication startup {self:?}")
    }
}
impl std::error::Error for OnCreateError {}
impl OnCreateError {
    /// Keep true Context/preferences/provider failures at their original onCreate catch point.
    pub fn into_callback_failure(self) -> native_handler_runtime::CallbackFailure {
        use elapsed_time::AssignError;
        match self {
            Self::Original(original) => original,
            Self::Elapsed(AssignError::Preferences(original)) |
            Self::Elapsed(AssignError::Context(ElapsedContextError::Preferences(original))) => original,
            Self::Elapsed(AssignError::Context(ElapsedContextError::NullApplicationContext)) =>
                native_initialize_sdk_client::null_instance_failure(),
            Self::Settings(original) => original.into_callback_failure(),
            boundary => native_handler_runtime::CallbackFailure::new(boundary),
        }
    }
}

/// Failure at one of ElapsedTimeUtils' own `getSharedPrefs(context)` calls. The nested
/// `getApplicationContext()` is evaluated anew at each call, even when the passed Context is
/// already an Application Context.
#[derive(Debug)]
pub enum ElapsedContextError {
    /// The original Context operation failed before SharedPreferences was returned.
    Lookup(String),
    /// Original SharedPreferences Context failure, including its unchanged Throwable lease.
    Preferences(native_handler_runtime::CallbackFailure),
    /// Dereferencing a null Application Context corresponds to the original Java NPE site.
    NullApplicationContext,
}

/// The actual Settings Application object and its Framework base. The current constructor has
/// no APP-specific side effect; `mHomeActivity` is an initially null WeakReference whose first
/// consumer belongs to the unentered Settings homepage, not FallbackHome.
pub struct SettingsApplication {
    base: Application,
}

impl SettingsApplication {
    /// Construct after ActivityThread's AppComponentFactory selected this exact manifest class.
    pub fn new(base: Application) -> Self {
        Self { base }
    }

    fn settings_at_current_call(&self) -> Result<NativeAppContextSettingsClient, OnCreateError> {
        // FeatureFlagUtils calls Context.getContentResolver before Settings.Global.getString.
        // Both are the attached Application's actual Context operations; only shared Settings
        // owner holds NameValueCache. No APP-side map or provider snapshot is created.
        let resolver = self
            .base
            .content_resolver()
            .map_err(OnCreateError::Original)?;
        let user = self.base.user_id().map_err(OnCreateError::Context)?;
        NativeAppContextSettingsClient::from_resolver_client(resolver, user)
            .map_err(OnCreateError::Settings)
    }

    /// Original elapsed-time/SPA prefix followed by the real Window SDK and APP policy.
    pub fn on_create(&self) -> Result<(), OnCreateError> {
        self.base.on_create();

        // SettingsApplication evaluates getApplicationContext once for the guard and again
        // for the argument. ElapsedTimeUtils.getSharedPrefs then repeats that Context lookup
        // at each of its two possible call sites; none of these lookups is replaced by `self`.
        if self
            .base
            .application_context()
            .map_err(OnCreateError::Context)?
            .is_some()
        {
            let context = self
                .base
                .application_context()
                .map_err(OnCreateError::Context)?;
            elapsed_time::assign_suw_finished_time_stamp(|name| {
                context
                    .as_ref()
                    .ok_or(ElapsedContextError::NullApplicationContext)?
                    .application_context()
                    .map_err(ElapsedContextError::Lookup)?
                    .ok_or(ElapsedContextError::NullApplicationContext)?
                    .get_shared_preferences_named(name)
                    .map_err(ElapsedContextError::Preferences)
            })
            .map_err(OnCreateError::Elapsed)?;
        }

        // SpaEnvironment's base constructor first reads context.applicationContext and retains
        // that published object, falling back to the constructor argument only when null.
        // SettingsSpaEnvironment's eager logger flag is then read before the factory reset.
        // Page/entry/slice lazy properties are not constructed at this onCreate edge.
        let spa_app_context = self
            .base
            .application_context()
            .map_err(OnCreateError::Context)?;
        let metrics_setting = self
            .settings_at_current_call()?
            .global_string(SPA_METRICS)
            .map_err(OnCreateError::Settings)?;
        let metrics_enabled = native_feature_flag_utils_client::settings_enable_spa_metrics(
            metrics_setting.as_deref(),
        )
        .map_err(OnCreateError::FeatureProperty)?;
        spa_environment::reset(&self.base, spa_app_context, metrics_enabled);

        activity_embedding::initialize_after_spa(&self.base).map_err(OnCreateError::Original)
    }
}


impl native_application_client::image_factory::ApplicationComponent for SettingsApplication {
    const PACKAGE: &'static str = "com.android.settings";
    const CLASS: &'static str = "com.android.settings.SettingsApplication";
    const FACTORY: &'static str = "androidx.core.app.CoreComponentFactory";

    fn base(&self) -> &Application { &self.base }

    fn on_create(&self, _source: Option<&native_application_abi::SourceBinding>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        SettingsApplication::on_create(self).map_err(OnCreateError::into_callback_failure)
    }
}
