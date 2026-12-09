// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original KeyguardService owner and its onCreate/onBind lifecycle.

use crate::{
    keyguard_lifecycles_dispatcher::KeyguardLifecyclesDispatcher,
    keyguard_service_screen_receiver::{KeyguardServiceBinder, KeyguardServiceMediator},
    screen_on_coordinator::ScreenOnCoordinator,
    system_ui_application::SystemUIApplication,
};
use binder::{BinderFeatures, SpIBinder, WpIBinder};
use native_application_abi::SourceBinding;
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use native_keyguard_client::BnKeyguardService;
use std::sync::{Arc, Mutex, PoisonError};

pub const KEYGUARD_SERVICE: &str = "com.android.systemui.keyguard.KeyguardService";

/// Original factory's constructor inputs for the Shell Keyguard graph.
pub struct KeyguardServiceDependencies {
    pub mediator: Arc<dyn KeyguardServiceMediator>,
    pub lifecycles: Arc<KeyguardLifecyclesDispatcher>,
    pub screen_on: Arc<ScreenOnCoordinator>,
}

pub type KeyguardServiceProvider = Arc<
    dyn Fn() -> Result<KeyguardServiceDependencies, CallbackFailure> + Send + Sync
>;

pub(crate) struct KeyguardService {
    dependencies: KeyguardServiceDependencies,
    // Binder hosts retain the APP source on behalf of attached remote observers.
    // The Service itself only retains the weak identity. AMS's current binding
    // keeps the first published Binder stable for its repeated bind clients.
    binder: Mutex<Option<WpIBinder>>,
}

impl KeyguardService {
    pub(crate) fn new(dependencies: KeyguardServiceDependencies) -> Self {
        Self { dependencies, binder: Mutex::new(None) }
    }

    pub(crate) fn on_create(&self, application: &SystemUIApplication) -> Result<(), CallbackFailure> {
        application.start_services_if_needed()
    }

    /// Called by ActivityThread's original app main-thread bind dispatch.
    pub(crate) fn on_bind(&self, base: Context, source: &SourceBinding)
        -> Result<SpIBinder, CallbackFailure> {
        if let Some(binder) = self.binder.lock().unwrap_or_else(PoisonError::into_inner)
            .as_ref().and_then(WpIBinder::promote) {
            return Ok(binder);
        }
        let app = source.rooted().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let dependencies = &self.dependencies;
        let receiver = KeyguardServiceBinder::from_attached_service(
            base, dependencies.mediator.clone(), dependencies.lifecycles.clone(),
            dependencies.screen_on.clone(), source.clone());
        let mut binder = BnKeyguardService::new_binder_rooted(
            receiver, BinderFeatures::default(), &app)?;
        let old = self.binder.lock().unwrap_or_else(PoisonError::into_inner)
            .replace(binder.downgrade());
        drop(old);
        Ok(binder)
    }
}
