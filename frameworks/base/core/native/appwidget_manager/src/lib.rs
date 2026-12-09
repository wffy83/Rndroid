// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/appwidget/AppWidgetManager.java
// Copyright (C) 2006 The Android Open Source Project

//! Native AppWidgetManager client. Widget authority, provider capability data,
//! persistence and broadcast selection stay in AppWidgetServiceImpl. The Java
//! Class/boot-loader inheritance observation task is retired.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
pub mod interface;
pub mod provider_info;
pub mod sdk;
pub mod display_metrics;
mod provider_info_parcel;
pub mod binder;
pub mod host_binder;
pub mod pending_host_update;
use interface::{AppWidgetService, CallFailure};
use provider_info::{DisplayMetrics, ProviderList};
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

/// Actual Context fields needed by this client. The real ContextImpl cache supplies
/// its inward same-field view; no Class-observation task retains an outward root.
pub trait AppWidgetContext: Send + Sync {
    /// Original getOpPackageName, evaluated before getResources/getDisplayMetrics.
    fn op_package_name(&self) -> Result<Vec<u16>, CallbackFailure>;
    /// Original getResources().getDisplayMetrics(), retaining its actual mutable object.
    fn display_metrics(&self) -> Result<Arc<dyn DisplayMetrics>, CallbackFailure>;
    /// Original Context.getUser; called at the later query, not constructor time.
    fn user(&self) -> Result<i32, CallbackFailure>;
}

struct Fields {
    context: Arc<dyn AppWidgetContext>,
    package_name: Vec<u16>,
    service: Option<Arc<dyn AppWidgetService>>,
    metrics: Arc<dyn DisplayMetrics>,
}
/// One Context-cached original class allocation.
#[derive(Clone)]
pub struct AppWidgetManager { fields: Arc<Fields> }

fn rethrow(failure: CallFailure) -> CallbackFailure {
    if failure.remote_exception {
        native_binder_failure_sdk::rethrow_callback_failure_from_system_server(failure.original)
    } else { failure.original }
}

impl AppWidgetManager {
    /// Retains the actual Context/service and evaluates the original package
    /// and display-metrics getters. No Java Class observation is scheduled.
    pub fn new(context: Arc<dyn AppWidgetContext>, service: Option<Arc<dyn AppWidgetService>>)
        -> Result<Self, CallbackFailure> {
        let package_name = context.op_package_name()?;
        let metrics = context.display_metrics()?;
        Ok(Self { fields: Arc::new(Fields { context, package_name, service, metrics }) })
    }

    /// Actual getInstalledProvidersForPackage: validate package before nullable service.
    pub fn installed_providers_for_package(&self, package: Option<&[u16]>, profile: Option<i32>)
        -> Result<ProviderList, CallbackFailure> {
        let package = package.ok_or_else(|| native_throwable_sdk::null_pointer_message(Some(
            &"A non-null package must be passed to this method. If you want all widgets regardless of package, see getInstalledProvidersForProfile(UserHandle)"
                .to_utf16_vec())))?;
        self.installed_providers_for_profile(1, profile, Some(package))
    }

    /// Same service query followed by every original updateDimensions, before filtering.
    pub fn installed_providers_for_profile(&self, category: i32, profile: Option<i32>,
        package: Option<&[u16]>) -> Result<ProviderList, CallbackFailure> {
        let Some(service) = &self.fields.service else { return Ok(Some(Vec::new())); };
        let profile = match profile { Some(profile) => profile, None => self.fields.context.user()? };
        let providers = service.installed_providers_for_profile(category, profile, package).map_err(rethrow)?;
        let Some(providers) = providers else { return Ok(Some(Vec::new())); };
        for info in &providers {
            // The original dereference happens BEFORE the later stream filter(nonNull).
            info.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .update_dimensions(self.fields.metrics.as_ref())?;
        }
        Ok(Some(providers))
    }
}
