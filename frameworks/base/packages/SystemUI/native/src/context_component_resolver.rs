// Copyright (C) 2019 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original ContextComponentResolver service-provider edge. Provider.get runs
//! at instantiateService, not when the resolver map is injected.
use crate::{concurrency::executor_impl::ExecutorImpl, settings::user_tracker::UserTracker,
    doze_service::DozeService,
    dump_handler::DumpHandler,
    keyguard_service::{KeyguardService, KeyguardServiceProvider},
    system_ui_service::{SystemUIService, SystemUIServiceProvider},
    wallpapers::image_wallpaper::ImageWallpaper};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Weak};

pub const IMAGE_WALLPAPER_CLASS: &str = "com.android.systemui.wallpapers.ImageWallpaper";

/// Actual SysUI component's two constructor providers. Implemented only by its
/// concrete graph; the resolver never manufactures an executor/UserTracker.
pub trait ImageWallpaperDependencies: Send + Sync + 'static {
    fn long_running_executor(&self) -> Result<Arc<ExecutorImpl>, CallbackFailure>;
    fn user_tracker(&self) -> Result<Arc<dyn UserTracker>, CallbackFailure>;
}

/// The original javax.inject.Provider<Service> for DefaultServiceBinder's
/// ImageWallpaper class key. Its inverse component edge is inward weak.
pub trait ImageWallpaperProvider: Send + Sync {
    fn get(&self) -> Result<Arc<ImageWallpaper>, CallbackFailure>;
}
pub struct InjectedImageWallpaperProvider<C: ImageWallpaperDependencies> {
    component: Weak<C>,
}
impl<C: ImageWallpaperDependencies> InjectedImageWallpaperProvider<C> {
    pub fn new(component: &Arc<C>) -> Arc<Self> {
        Arc::new(Self { component: Arc::downgrade(component) })
    }
}
impl<C: ImageWallpaperDependencies> ImageWallpaperProvider for InjectedImageWallpaperProvider<C> {
    fn get(&self) -> Result<Arc<ImageWallpaper>, CallbackFailure> {
        let component = self.component.upgrade().ok_or_else(retired_component)?;
        // Dagger ImageWallpaper_Factory.get evaluates these original
        // constructor arguments left-to-right, with each component cache.
        let executor = component.long_running_executor()?;
        let tracker = component.user_tracker()?;
        ImageWallpaper::new(executor, tracker)
    }
}

pub(crate) type DumpHandlerProvider = Arc<dyn Fn() -> Result<Arc<DumpHandler>, CallbackFailure>
    + Send + Sync>;
pub(crate) type DozeServiceProvider = Arc<dyn Fn() -> Result<Arc<DozeService>, CallbackFailure>
    + Send + Sync>;

/// The component-scoped resolver injected into each AppComponentFactory.
/// Service providers are evaluated for each new instance.
pub struct ContextComponentResolver {
    image_wallpaper: Arc<dyn ImageWallpaperProvider>,
    system_ui_service: Option<SystemUIServiceProvider>,
    keyguard_service: Option<KeyguardServiceProvider>,
    doze_service: Option<DozeServiceProvider>,
    auxiliary_dump_handler: DumpHandlerProvider,
}
impl ContextComponentResolver {
    pub(crate) fn new(image_wallpaper: Arc<dyn ImageWallpaperProvider>,
        system_ui_service: Option<SystemUIServiceProvider>,
        keyguard_service: Option<KeyguardServiceProvider>,
        doze_service: Option<DozeServiceProvider>,
        auxiliary_dump_handler: DumpHandlerProvider) -> Arc<Self> {
        Arc::new(Self { image_wallpaper, system_ui_service, keyguard_service, doze_service,
            auxiliary_dump_handler })
    }
    pub fn resolve_image_wallpaper(&self) -> Result<Arc<ImageWallpaper>, CallbackFailure> {
        self.image_wallpaper.get()
    }
    pub(crate) fn resolve_system_ui_service(&self) -> Result<SystemUIService, CallbackFailure> {
        let provider = self.system_ui_service.as_ref()
            .ok_or_else(crate::system_ui_application::deferred_initialization)?;
        Ok(SystemUIService::new(provider()?))
    }
    pub(crate) fn resolve_keyguard_service(&self) -> Result<KeyguardService, CallbackFailure> {
        let provider = self.keyguard_service.as_ref()
            .ok_or_else(crate::system_ui_application::deferred_initialization)?;
        Ok(KeyguardService::new(provider()?))
    }
    pub(crate) fn resolve_auxiliary_dump_handler(&self) -> Result<Arc<DumpHandler>, CallbackFailure> {
        (self.auxiliary_dump_handler)()
    }

    pub(crate) fn resolve_doze_service(&self) -> Result<Arc<DozeService>, CallbackFailure> {
        let provider = self.doze_service.as_ref()
            .ok_or_else(crate::system_ui_application::deferred_initialization)?;
        provider()
    }
}
pub(crate) fn retired_component() -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::BrokenPipe,
        "NativeBoundary: SystemUI service provider lost its original component"))
}
