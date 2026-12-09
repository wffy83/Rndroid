// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/window/WindowProviderService.java
// Copyright (C) 2021 The Android Open Source Project

//! WindowProviderService's original per-Service superclass state in framework.jar.
//! The subclass supplies its real outer Context facets; this owner never turns the
//! attached ContextImpl into the Service or supplies a replacement Window authority.
use crate::native_bundle_object::BundleReference;
use crate::native_component_callbacks_controller::Controller;
use crate::native_configuration::ConfigurationReference as Configuration;
use crate::native_context_impl::NativeApplicationContext;
use native_handler_runtime::{CallbackFailure, Handler};
use crate::native_window_manager_impl::{WindowManagerContext, WindowManagerImpl};
use crate::native_window_token_client::{WeakContextReference, WindowContextController, WindowTokenClient};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

const IS_WINDOW_PROVIDER_SERVICE: &str = "android.windowContext.isWindowProviderService";

/// The same original WindowProviderService fields, embedded in its actual Service object.
/// APP code holds only its SDK object reference, not this Rust type or its layout.
pub struct WindowProviderService {
    options: BundleReference,
    window_token: Arc<WindowTokenClient>,
    controller: WindowContextController,
    window_manager: Mutex<Option<Arc<WindowManagerImpl>>>,
    initialized: AtomicBool,
    callbacks: Controller,
}
impl WindowProviderService {
    /// Original field initialization then constructor body, using ActivityThread's same mH.
    pub fn new(main_thread_handler: &Handler,
        main_thread: std::sync::Weak<dyn std::any::Any + Send + Sync>) -> Result<Self, CallbackFailure> {
        let window_token = WindowTokenClient::new(main_thread_handler, main_thread);
        let controller = WindowContextController::new(window_token.clone());
        let callbacks = Controller::default();
        let options = BundleReference::new();
        options.put_boolean(Some(IS_WINDOW_PROVIDER_SERVICE), true)?;
        Ok(Self { options, window_token, controller, window_manager: Mutex::new(None),
            initialized: AtomicBool::new(false), callbacks })
    }

    /// Original nullable getWindowContextOptions returns this same Bundle, not a value copy.
    pub fn window_context_options(&self) -> BundleReference { self.options.clone() }

    /// Super Service creates its base before the Context-cached DisplayManager and the
    /// subclass's virtual getInitialDisplayId. createTokenContext keeps legal null Display
    /// at the original IllegalArgumentException boundary and same LoadedApk/image roots.
    pub fn create_service_base_context(&self, loaded_package_context: &NativeApplicationContext,
        initial_display_id: impl FnOnce() -> Result<i32, CallbackFailure>)
        -> Result<NativeApplicationContext, CallbackFailure> {
        let base = loaded_package_context.create_application_context()?;
        let display = base.display_for_window_provider(initial_display_id)?;
        base.create_token_context(crate::native_context_impl::TokenContextBinder::WindowClient(
            self.window_token.clone()), display)
    }

    /// Original attachBaseContext suffix. The caller has committed the actual Service.mBase
    /// first. Both facets below are constructor-issued projections of that same whole Service
    /// allocation and retain its image through this operation; neither is the base ContextImpl.
    /// Getter closures preserve getWindowType -> getDisplayId -> getWindowContextOptions order.
    pub fn attach_base_context(&self, context: WeakContextReference,
        window_manager_context: Arc<dyn WindowManagerContext>,
        window_type: impl FnOnce() -> Result<i32, CallbackFailure>,
        display_id: impl FnOnce() -> Result<i32, CallbackFailure>,
        options: impl FnOnce() -> Result<Option<BundleReference>, CallbackFailure>)
        -> Result<(), CallbackFailure> {
        if self.initialized.load(Ordering::SeqCst) { return Ok(()); }
        self.window_token.attach_context(context)?;
        let window_type = window_type()?;
        let display_id = display_id()?;
        let options = options()?;
        self.controller.attach_to_display_area(window_type, display_id, options.as_ref())?;
        *self.window_manager.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(WindowManagerImpl::new(&window_manager_context, Some(self.window_token.binder())));
        self.initialized.store(true, Ordering::SeqCst);
        Ok(())
    }

    /// Original getSystemService(WINDOW_SERVICE), including null before initialization.
    pub fn window_manager(&self) -> Option<Arc<WindowManagerImpl>> {
        self.window_manager.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    /// Original public attachToWindowToken delegates to this same controller and token.
    pub fn attach_to_window_token(&self, token: Option<&binder::SpIBinder>)
        -> Result<(), CallbackFailure> { self.controller.attach_to_window_token(token) }

    /// Called only by WindowTokenClient on the same actual WindowProviderService.
    pub fn on_configuration_changed(&self, configuration: &Configuration)
        -> Result<(), CallbackFailure> { self.callbacks.dispatch_configuration_changed(configuration) }

    /// Original WindowProviderService low-memory override uses its own controller.
    pub fn on_low_memory(&self) -> Result<(), CallbackFailure> { self.callbacks.dispatch_low_memory() }

    /// Original ComponentCallbacks2 signed trim level, never an Application registration.
    pub fn on_trim_memory(&self, level: i32) -> Result<(), CallbackFailure> {
        self.callbacks.dispatch_trim_memory(level)
    }

    /// Super Service.onDestroy is empty. Detach precedes clear, and a failure retains the
    /// original partial state rather than clearing callbacks or resetting initialization.
    pub fn on_destroy(&self) -> Result<(), CallbackFailure> {
        self.controller.detach_if_needed()?;
        self.callbacks.clear_callbacks()?;
        Ok(())
    }
}
