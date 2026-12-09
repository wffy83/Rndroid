// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! The original SystemUI AppComponentFactory and its selected Application.
use crate::{system_ui_app_component_factory::{InitializerImplementation, SystemUIAppComponentFactory},
    system_ui_application::SystemUIApplication};
use native_application_abi::SourceBinding;
use native_application_client::{image_factory::{self, ApplicationComponent, Component, FactoryRequest},
    Application};
use native_handler_runtime::CallbackFailure;
use native_view_client::{DeclaredViewConstructor, DeclaredViewFactory};
use std::sync::Arc;

struct SystemUiApplicationImage(Arc<SystemUIApplication>);

impl ApplicationComponent for SystemUiApplicationImage {
    const PACKAGE: &'static str = "com.android.systemui";
    const CLASS: &'static str = "com.android.systemui.SystemUIApplication";
    const FACTORY: &'static str = "com.android.systemui.SystemUIAppComponentFactory";
    const DECLARED_VIEW: Option<DeclaredViewConstructor> = Some(crate::declared_views::SystemUiViewFactory::CREATE);

    fn base(&self) -> &Application { self.0.base() }

    fn on_create(&self, source: Option<&SourceBinding>) -> Result<(), CallbackFailure> {
        let source = source.ok_or_else(|| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::InvalidData, "SystemUI Application publication binding is absent")))?;
        self.0.on_create(source)
    }
}

/// Calls the selected SystemUI factory with the original Application base.
///
/// # Safety
/// The live selected image host lends the request and writable result.
pub unsafe fn instantiate_application<I: InitializerImplementation>(
    factory: &Arc<SystemUIAppComponentFactory<I>>, request: *const FactoryRequest, output: *mut Component,
) -> i32 {
    unsafe {
        image_factory::instantiate(request, output,
            |base| factory.instantiate_application(base).map(SystemUiApplicationImage))
    }
}
