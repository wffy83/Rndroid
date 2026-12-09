// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: packages/apps/Settings/src/com/android/settings/overlay/FeatureFactory.java
// Copyright (C) 2016 The Android Open Source Project

//! The original APP FeatureFactory singleton and its reached lazy SearchFeatureProvider field.
//! Other feature providers are not constructed by this Application startup path.
use native_application_client::{Application, ApplicationContext};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex};

#[derive(Debug)]
struct Protocol(String);
impl std::fmt::Display for Protocol {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { out.write_str(&self.0) }
}
impl std::error::Error for Protocol {}
pub fn protocol_failure(message: String) -> CallbackFailure { CallbackFailure::new(Protocol(message)) }

struct FactoryState { factory: Option<Arc<FeatureFactory>>, app_context: Option<ApplicationContext> }
static FACTORY: Mutex<FactoryState> = Mutex::new(FactoryState { factory: None, app_context: None });
pub struct FeatureFactory { search: Mutex<Option<Arc<SearchFeatureProvider>>> }
pub fn get_factory(application: &Application) -> Result<Arc<FeatureFactory>, CallbackFailure> {
    let context_needed = {
        let state = FACTORY.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(factory) = &state.factory { return Ok(factory.clone()); }
        state.app_context.is_none()
    };
    // No storage guard crosses a real Context/Resources callback. As in the unsynchronized
    // Java lazy constructor, concurrent cold calls may both construct before publication.
    if context_needed {
        let context = application.application_context().map_err(protocol_failure)?;
        FACTORY.lock().unwrap_or_else(std::sync::PoisonError::into_inner).app_context = context;
    }
    let class = resource_string(application, native_settings_fallback_home_resources::FEATURE_FACTORY)?;
    if class.is_empty() {
        return Err(native_throwable_sdk::unsupported_operation_message(Some(
            &"No feature factory configured".encode_utf16().collect::<Vec<_>>())));
    }
    // Reflection is an implementation mechanism, not another runtime. Select this product's
    // actual translated class; other configured classes remain an explicit Native gap.
    if class != "com.android.settings.overlay.FeatureFactoryImpl".encode_utf16().collect::<Vec<_>>() {
        return Err(protocol_failure("NativeBoundary: configured Settings FeatureFactory class is not translated".into()));
    }
    let factory = Arc::new(FeatureFactory { search: Mutex::new(None) });
    FACTORY.lock().unwrap_or_else(std::sync::PoisonError::into_inner).factory = Some(factory.clone());
    Ok(factory)
}
impl FeatureFactory {
    pub fn search_provider(&self) -> Arc<SearchFeatureProvider> {
        self.search.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .get_or_insert_with(|| Arc::new(SearchFeatureProvider)).clone()
    }
}
pub fn resource_string(application: &Application, id: u32) -> Result<Vec<u16>, CallbackFailure> {
    application.resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
        .string(id).map(|value| value.encode_utf16().collect())
        .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)
}
pub struct SearchFeatureProvider;
/// Same original Intent and the pre-existing separate opaque extras retention.
/// intent: Framework Intent / member / search fields / final SearchIntent release.
/// _extras: Framework Bundle / member / existing referrer retention / final SearchIntent release.
/// P1: this existing path does not attach its Bundle to Intent; only getAction is consumed.
pub struct SearchIntent { intent: native_intent_sdk::Intent, _extras: native_bundle_object_client::Bundle }
impl SearchIntent {
    pub fn action(&self) -> Result<Option<Vec<u16>>, CallbackFailure> { self.intent.get_action() }
}
impl SearchFeatureProvider {
    pub fn build_search_intent(&self, application: &Application, context: &ApplicationContext, page: i32)
        -> Result<SearchIntent, CallbackFailure> {
        let intent = native_intent_sdk::Intent::new_action(Some(
            &"android.settings.APP_SEARCH_SETTINGS".encode_utf16().collect::<Vec<_>>()))?;
        // setPackage evaluates the real configured resource before buildReferrer.
        let package = resource_string(application, native_settings_fallback_home_resources::SETTINGS_INTELLIGENCE_PACKAGE)?;
        intent.set_package(Some(&package))?;
        let mut builder = native_uri_client::UriBuilder::new();
        builder.scheme(Some(&"android-app".encode_utf16().collect::<Vec<_>>()));
        let package = context.as_abi().package_name();
        builder.authority(Some(&package.encode_utf16().collect::<Vec<_>>()));
        builder.path(Some(&page.to_string().encode_utf16().collect::<Vec<_>>()));
        let referrer = builder.build();
        let extras = native_bundle_object_client::Bundle::new();
        extras.put_parcelable(Some("android.intent.extra.REFERRER"), Some(&referrer.as_parcelable()))?;
        Ok(SearchIntent { intent, _extras: extras })
    }
}
