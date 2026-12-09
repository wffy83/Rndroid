// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Settings' own rules policy. Rule tracker/backend/OEM state remain with the original SDK owners.
use native_application_client::Application;
use native_androidx_window_embedding::{ActivityFilter, EmbeddingBackend, EmbeddingRule, PlaceholderIntent};
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

pub struct RulesController { application: Application, backend: Arc<EmbeddingBackend> }
impl RulesController {
    /// Original constructor obtains RuleController before initRules' condition is evaluated.
    pub fn new(application: Application) -> Result<Self, CallbackFailure> {
        let backend = native_androidx_window_embedding::get_instance(|| application.application_context()
            .map_err(crate::feature_factory::protocol_failure))?;
        Ok(Self { application, backend })
    }
    pub fn init_rules(&self) -> Result<(), CallbackFailure> {
        if !crate::activity_embedding::embedding_activity_enabled(&self.application)? {
            native_log_output::debug(0, "ActivityEmbeddingCtrl", "Not support this feature now");
            return Ok(());
        }
        self.backend.clear_rules()?;
        self.register_homepage_placeholder()?;
        self.register_always_expand()
    }
    fn register_homepage_placeholder(&self) -> Result<(), CallbackFailure> {
        let filters = vec![
            self.component("com.android.settings.homepage.SettingsHomepageActivity"),
            self.component("com.android.settings.Settings"),
        ];
        let intent = native_intent_sdk::Intent::new_context_class(Some(
            &"com.android.settings.Settings$NetworkDashboardActivity".encode_utf16().collect::<Vec<_>>()), || {
                let package = self.backend.application_context().as_abi().package_name();
                Ok(Some(package.encode_utf16().collect()))
            })?;
        let extras = native_bundle_object_client::Bundle::new();
        extras.put_boolean(Some(":settings:is_second_layer_page"), true)?;
        let placeholder = PlaceholderIntent::new(intent, Some(extras));
        let resources = self.application.resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let ratio = resources.float(native_settings_fallback_home_resources::ACTIVITY_EMBED_SPLIT_RATIO)
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
        let mut rule = EmbeddingRule::placeholder(filters, placeholder);
        rule.set_split_ratio(ratio)?;
        rule.min_width_dp = 720;
        rule.min_smallest_width_dp = 600;
        rule.max_aspect_ratio_portrait = 0.0; // EmbeddingAspectRatio.ALWAYS_ALLOW
        rule.finish_primary_with_placeholder = 2; // FinishBehavior.ADJACENT
        self.backend.add_rule(rule)
    }
    fn register_always_expand(&self) -> Result<(), CallbackFailure> {
        let mut filters = Vec::new();
        if crate::activity_embedding::global_flag(&self.application, "settings_search_always_expand",
            native_feature_flag_utils_client::settings_search_always_expand)? {
            let factory = crate::feature_factory::get_factory(&self.application)?;
            let intent = factory.search_provider().build_search_intent(&self.application,
                self.backend.application_context(), 1502)?; // SettingsEnums.SETTINGS_HOMEPAGE
            filters.push(ActivityFilter::action(intent.action()?.as_deref()));
        }
        for class in [
            "com.android.settings.biometrics2.ui.view.FingerprintEnrollmentActivity",
            "com.android.settings.biometrics.fingerprint.FingerprintEnrollIntroduction",
            "com.android.settings.biometrics.fingerprint.FingerprintEnrollIntroductionInternal",
            "com.android.settings.biometrics.fingerprint.FingerprintEnrollEnrolling",
            "com.android.settings.biometrics.face.FaceEnrollIntroductionInternal",
            "com.android.settings.biometrics.face.FaceEnrollIntroduction",
            "com.android.settingslib.users.AvatarPickerActivity",
            "com.android.settings.password.ChooseLockPattern",
        ] { filters.push(self.component(class)); }
        self.backend.add_rule(EmbeddingRule::activity(filters, true))
    }
    fn component(&self, class: &str) -> ActivityFilter {
        let package = self.backend.application_context().as_abi().package_name();
        ActivityFilter::component(&package, class)
    }
}
