// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Launcher services selected by CoreComponentFactory.
use crate::quickstep::touch_interaction_service::{CLASS, TouchInteractionService};
use binder::SpIBinder;
use native_application_abi::image::{Component, FactoryRequest};
use native_application_client::ApplicationContext;
use native_handler_runtime::CallbackFailure;
use native_service_context_client::image::{self, ConfigurationChange, ServiceCall, ServiceComponent};
use std::sync::Arc;

struct LauncherService(Arc<TouchInteractionService>);

impl ServiceComponent for LauncherService {
    const PACKAGE: &'static str = "com.android.launcher3";
    const CLASSES: &'static [&'static str] = &[CLASS];
    const SCALAR_FAILURE: i32 = 3;
    const CONFIGURATION_CHANGED: Option<ConfigurationChange<Self>> = Some(|service, configuration| {
        // The image host delivers the original Service callbacks on ActivityThread's main Handler.
        unsafe { service.0.on_configuration_changed(configuration) }
    });

    fn class(&self) -> (&'static str, &'static str) {
        (CLASS, "TouchInteractionService")
    }

    fn on_create(&self, call: &ServiceCall<'_>) -> Result<(), CallbackFailure> {
        let base = call.base.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let source = call.source.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let application = ApplicationContext::from_context(base)
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.0.on_create(application.into_inward(source)?, native_context_sdk::Context::from_borrowed(base))
    }

    fn on_bind(&self, _call: &ServiceCall<'_>) -> Result<Option<SpIBinder>, CallbackFailure> {
        self.0.on_bind().map(Some)
    }

    fn on_destroy(&self) -> Result<(), CallbackFailure> {
        self.0.on_destroy()
    }
}

/// The merged manifest selects this Service through the original component factory.
///
/// # Safety
/// The verified LoadedApk owns the synchronous request, output and failure slots.
// API: M:android.app.AppComponentFactory#instantiateService(ClassLoader,String,android.content.Intent)
#[no_mangle]
pub unsafe extern "C" fn native_launcher3_instantiate_service_v2(
    request: *const FactoryRequest, output: *mut Component,
) -> i32 {
    unsafe { image::instantiate(request, output, |class| {
        if class != CLASS { return Err(crate::boundary("unpaired Service factory input")); }
        TouchInteractionService::new().map(LauncherService)
    }) }
}
