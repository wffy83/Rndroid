// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original SystemUI Service selection and its class-specific callbacks.
use crate::{context_component_resolver::IMAGE_WALLPAPER_CLASS,
    doze_service::{DozeService, DOZE_SERVICE},
    keyguard_service::{KeyguardService, KEYGUARD_SERVICE},
    system_ui_app_component_factory::{InitializerImplementation, SystemUIAppComponentFactory},
    system_ui_service::{ServiceApplication, SystemUIService, AUXILIARY_DUMP_SERVICE,
        SYSTEM_UI_SERVICE, SECONDARY_USER_SERVICE},
    wallpapers::image_wallpaper::ImageWallpaper};
use binder::SpIBinder;
use native_application_abi::{image::{Component, FactoryRequest}, Reference};
use native_handler_runtime::CallbackFailure;
use native_service_context_client::image::{self, ServiceCall, ServiceComponent};
use native_wallpaper_service_sdk::ServiceVirtualReference;
use std::sync::{Arc, atomic::AtomicI32};

enum Service {
    Wallpaper {
        // Retire the weak virtual binding before the same strong object.
        virtuals: ServiceVirtualReference,
        service: Arc<ImageWallpaper>,
    },
    Primary { service: SystemUIService, application: ServiceApplication },
    Keyguard { service: KeyguardService, application: ServiceApplication },
    Doze { service: Arc<DozeService>, application: ServiceApplication },
    Secondary { application: ServiceApplication },
    AuxiliaryDump { _dump_handler: Arc<crate::dump_handler::DumpHandler> },
}

impl ServiceComponent for Service {
    const PACKAGE: &'static str = "com.android.systemui";
    const CLASSES: &'static [&'static str] = &[
        IMAGE_WALLPAPER_CLASS, SYSTEM_UI_SERVICE, KEYGUARD_SERVICE, SECONDARY_USER_SERVICE,
        AUXILIARY_DUMP_SERVICE, DOZE_SERVICE,
    ];

    fn class(&self) -> (&'static str, &'static str) {
        match self {
            Self::Wallpaper { .. } => (IMAGE_WALLPAPER_CLASS, "ImageWallpaper"),
            Self::Primary { .. } => (SYSTEM_UI_SERVICE, "SystemUIService"),
            Self::Keyguard { .. } => (KEYGUARD_SERVICE, "KeyguardService"),
            Self::Doze { .. } => (DOZE_SERVICE, "DozeService"),
            Self::Secondary { .. } => (SECONDARY_USER_SERVICE, "SystemUISecondaryUserService"),
            Self::AuxiliaryDump { .. } => (AUXILIARY_DUMP_SERVICE, "SystemUIAuxiliaryDumpService"),
        }
    }

    fn identity(&self, hash: &AtomicI32) -> i32 {
        match self {
            Self::Wallpaper { service, .. } => service.identity_hash_code(),
            _ => native_object_sdk::hash_code(hash),
        }
    }

    fn object_text(&self, hash: i32) -> Result<Vec<u16>, CallbackFailure> {
        Ok(format!("{}@{:x}", self.class().0, hash as u32).encode_utf16().collect())
    }

    fn wallpaper(&self) -> Option<(&Reference, &ServiceVirtualReference)> {
        match self {
            Self::Wallpaper { virtuals, service } => Some((service.superclass().as_reference(), virtuals)),
            _ => None,
        }
    }

    fn on_create(&self, call: &ServiceCall<'_>) -> Result<(), CallbackFailure> {
        match self {
            Self::Wallpaper { service, .. } => service.on_create(),
            Self::Primary { service, application } => {
                let (application, source) = application.get(call)?;
                let context = call.base.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                service.on_create(&application, &native_context_sdk::Context::from_borrowed(context), &source)
            }
            Self::Secondary { application } => {
                let (application, _source) = application.get(call)?;
                application.start_secondary_user_services_if_needed()
            }
            Self::Keyguard { service, application } => {
                let (application, _source) = application.get(call)?;
                service.on_create(&application)
            }
            Self::Doze { service, application } => {
                application.get(call)?;
                service.on_create()
            }
            Self::AuxiliaryDump { .. } => Ok(()), // Inherits Service.onCreate.
        }
    }

    fn on_bind(&self, call: &ServiceCall<'_>) -> Result<Option<SpIBinder>, CallbackFailure> {
        match self {
            Self::Wallpaper { service, .. } => service.on_bind().map(Some),
            Self::Keyguard { service, application } => {
                let (_application, source) = application.get(call)?;
                let context = call.base.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                service.on_bind(native_context_sdk::Context::from_borrowed(context), &source).map(Some)
            }
            Self::Doze { service, application } => {
                let (_application, source) = application.get(call)?;
                service.on_bind(&source).map(Some)
            }
            _ => Ok(None),
        }
    }

    fn on_destroy(&self) -> Result<(), CallbackFailure> {
        match self {
            Self::Wallpaper { service, .. } => service.on_destroy(),
            Self::Doze { service, .. } => service.on_destroy(),
            _ => Ok(()),
        }
    }
}

/// Calls the complete image's original provider or superclass factory.
///
/// # Safety
/// The selected loaded image host lends its verified request and writable result.
pub unsafe fn instantiate_service<I: InitializerImplementation>(
    factory: &SystemUIAppComponentFactory<I>, request: *const FactoryRequest,
    output: *mut Component) -> i32 {
    unsafe { image::instantiate(request, output, |class| {
        Ok(match class {
            IMAGE_WALLPAPER_CLASS => {
                let service = factory.instantiate_image_wallpaper()?;
                Service::Wallpaper { virtuals: service.virtual_reference(), service }
            }
            SYSTEM_UI_SERVICE => Service::Primary { service: factory.instantiate_system_ui_service()?,
                application: factory.service_application()? },
            KEYGUARD_SERVICE => Service::Keyguard { service: factory.instantiate_keyguard_service()?,
                application: factory.service_application()? },
            DOZE_SERVICE => Service::Doze { service: factory.instantiate_doze_service()?,
                application: factory.service_application()? },
            AUXILIARY_DUMP_SERVICE => Service::AuxiliaryDump {
                _dump_handler: factory.auxiliary_dump_handler()?,
            },
            _ => Service::Secondary { application: factory.service_application()? },
        })
    }) }
}
