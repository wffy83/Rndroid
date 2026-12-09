// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! The reference product's SysUI component and original scoped startable maps.

use crate::{
    application_startables::ConfigurationController,
    boot_complete_cache::BootCompleteCacheImpl,
    core_startable::{put_provider, NamedProvider, Provider, Startable},
    dependency::DependencyClassFields,
    dump_handler::StartableProviders,
    dump_manager::DumpManager,
    init_controller::InitController,
    notification_channels::NotificationChannels,
    reference_component_providers::{ReferenceGlobalProviders, ReferenceSysUIProviders},
    reference_wm_component::WmInterfaces,
    system_ui_application::SysUIComponent,
};
use native_handler_runtime::CallbackFailure;
use parking_lot::ReentrantMutex;
use std::{cell::RefCell, sync::Arc};

/// The two maps and all WM interfaces belong to this one initialized component.
pub struct ReferenceSysUIComponent {
    root: Arc<ReferenceGlobalProviders>,
    providers: Arc<ReferenceSysUIProviders>,
    startables: StartableProviders,
    per_user_startables: Vec<NamedProvider>,
    dependency_class_fields: Arc<DependencyClassFields>,
    wm: Option<WmInterfaces>,
}

impl ReferenceSysUIComponent {
    pub(crate) fn new(
        root: Arc<ReferenceGlobalProviders>,
        wm: Option<WmInterfaces>,
        dependency_class_fields: Arc<DependencyClassFields>,
        main_values: native_view_client::MainValueFactory,
        basic_ui_validation: bool,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let startables = Arc::new(ReentrantMutex::new(RefCell::new(Vec::new())));
        let providers = ReferenceSysUIProviders::new(root.clone(), startables.clone(), main_values, basic_ui_validation);
        let application = root.inward_context();
        let notification_channels: Provider = Arc::new(move || {
            Ok(Startable::from_object(Arc::new(NotificationChannels::new(application.clone()))))
        });
        let per_user_startables = vec![
            ("com.android.systemui.util.NotificationChannels", notification_channels),
        ];

        let component = Arc::downgrade(&providers);
        let background: Provider = Arc::new(move || {
            let component = component.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            Ok(Startable::from_object(component.letterbox_background_provider()?))
        });
        put_provider(&mut startables.lock().borrow_mut(),
            crate::letterbox_background_provider::STARTABLE_CLASS_NAME, background);
        if basic_ui_validation {
            if let Some(wm) = &wm {
                let handler = root.main_handler()?;
                if !handler.is_current_thread() {
                    return Err(native_throwable_sdk::illegal_state_message(Some(
                        &"Reference SystemUI construction requires MAIN".encode_utf16().collect::<Vec<_>>())));
                }
                unsafe { providers.bind_primary_ui(wm)?; }
            }
        }
        Ok(Arc::new(Self { root, providers, startables, per_user_startables,
            dependency_class_fields, wm }))
    }

    /// Original injection into the same AppComponentFactory.
    pub(crate) fn component_helper(&self)
        -> Result<Arc<crate::context_component_resolver::ContextComponentResolver>, CallbackFailure> {
        self.providers.component_resolver()
    }

    pub(crate) fn init(&self) -> Result<(), CallbackFailure> { self.providers.init() }

    pub(crate) fn start_dependency(&self) -> Result<(), CallbackFailure> {
        use crate::system_ui_initializer::Dependency;
        self.providers.create_dependency(&self.dependency_class_fields)?.start()
    }
}

impl SysUIComponent for ReferenceSysUIComponent {
    fn boot_cache(&self) -> Result<Arc<BootCompleteCacheImpl>, CallbackFailure> {
        self.providers.boot_cache()
    }

    fn startables(&self) -> Result<Vec<NamedProvider>, CallbackFailure> {
        let startables = self.startables.lock();
        let startables = startables.borrow();
        let has_provider = |name| startables.iter().any(|(key, _)| *key == name);
        if self.wm.is_some() && (!has_provider(crate::central_surfaces_status_bar::STARTABLE_NAME)
            || !has_provider(crate::keyguard_view_mediator::STARTABLE_NAME)) {
            // SystemUIApplication must not publish mServicesStarted until the
            // required primary-user UI owners are present.
            return Err(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported, "Reference SystemUI requires CentralSurfaces and Keyguard startables")));
        }
        Ok(startables.clone())
    }

    fn per_user_startables(&self) -> Result<Vec<NamedProvider>, CallbackFailure> {
        Ok(self.per_user_startables.clone())
    }

    fn dump_manager(&self) -> Result<Arc<DumpManager>, CallbackFailure> { self.root.dump_manager() }

    fn init_controller(&self) -> Result<Arc<InitController>, CallbackFailure> {
        self.providers.init_controller()
    }

    fn configuration_controller(&self) -> Result<Arc<dyn ConfigurationController>, CallbackFailure> {
        Ok(self.providers.configuration_controller()?)
    }
}
