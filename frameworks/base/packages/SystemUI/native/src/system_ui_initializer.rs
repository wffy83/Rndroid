// Copyright (C) 2022 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! The reference product's SystemUIInitializer, using the original root and components.
use crate::{core_startable::{Provider, Startable, VendorServices},
    initialization_checker::InitializationChecker,
    reference_component_providers::ReferenceGlobalProviders,
    reference_sys_ui_component::ReferenceSysUIComponent,
    reference_wm_component::{ReferenceWmComponent, WmClassFields},
    system_ui_app_component_factory::{InitializerImplementation, InitializerInitFailure,
        SystemUIAppComponentFactory}, system_ui_application::{SysUIComponent, SystemUIInitializer}};
use native_application_abi::Reference;
use native_application_client::{Application, InwardApplicationContext};
use native_context_sdk::Context;
use native_handler_runtime::{callback_failure_from_io, CallbackFailure, HandlerError, HandlerThread};
use std::sync::{Arc, Mutex, MutexGuard};

/// Original injected Dependency start contract.
pub trait Dependency: Send + Sync {
    /// Publishes the original lazy creators and same Dependency instance.
    fn start(self: Arc<Self>) -> Result<(), CallbackFailure>;
}

struct Fields {
    root: Option<Arc<ReferenceGlobalProviders>>,
    wm: Option<Arc<ReferenceWmComponent>>,
    sys_ui: Option<Arc<ReferenceSysUIComponent>>,
    checker: Option<Arc<InitializationChecker>>,
}

/// The reference product's initializer retains the same scoped providers and
/// commits each component at its original point during initialization.
pub struct SystemUIInitializerImpl {
    context: InwardApplicationContext,
    dependency_class_fields: Arc<crate::dependency::DependencyClassFields>,
    wm_class_fields: Arc<WmClassFields>,
    main_values: native_view_client::MainValueFactory,
    fields: Mutex<Fields>,
}

impl InitializerImplementation for SystemUIInitializerImpl {
    fn class_name() -> &'static str {
        "com.android.systemui.SystemUIInitializerImpl"
    }

    fn new(context: InwardApplicationContext,
        dependency_class_fields: Arc<crate::dependency::DependencyClassFields>,
        main_values: native_view_client::MainValueFactory)
        -> Result<Arc<Self>, CallbackFailure> {
        Ok(Arc::new(Self {
            context,
            dependency_class_fields,
            wm_class_fields: WmClassFields::new(),
            main_values,
            fields: Mutex::new(Fields { root: None, wm: None, sys_ui: None, checker: None }),
        }))
    }

    fn init(self: &Arc<Self>, from_test: bool) -> Result<(), InitializerInitFailure> {
        let source = self.context.rooted().map_err(InitializerInitFailure::Original)?;
        self.initialize(from_test, &source.application_reference())
            .map_err(InitializerInitFailure::Original)
    }

    fn inject_factory(&self, factory: &SystemUIAppComponentFactory<Self>)
        -> Result<(), CallbackFailure> {
        factory.set_component_helper(self.component()?.component_helper()?);
        Ok(())
    }
}

impl SystemUIInitializerImpl {
    fn initialize(self: &Arc<Self>, from_test: bool, source: &Reference)
        -> Result<(), CallbackFailure> {
        let root = ReferenceGlobalProviders::new_with_instrumentation(self.context.clone(), from_test);
        let retired = lock(&self.fields).root.replace(root.clone());
        drop(retired);
        let checker = root.initialization_checker();
        let retired = lock(&self.fields).checker.replace(checker.clone());
        drop(retired);
        let initialize_components = checker.initialize_components();
        let basic_ui_validation = native_system_properties_read_sdk::get_boolean(
            "ro.boot.native_core_diagnostic_ams_ready", false)?
            && native_system_properties_read_sdk::get_boolean("ro.boot.native_systemui_validation", false)?;

        self.setup_wm_component(root.clone(), &checker, basic_ui_validation, source)?;
        let wm = lock(&self.fields).wm.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let exports = if initialize_components {
            let values = wm.export_interfaces()?;
            values.shell.initialize()?;
            Some(values)
        } else {
            // Secondary-user SystemUIApplication only starts per-user services.
            // It does not run Shell or construct its main-process startables.
            None
        };
        let component = ReferenceSysUIComponent::new(
            root, exports, self.dependency_class_fields.clone(), self.main_values, basic_ui_validation)?;
        let retired = lock(&self.fields).sys_ui.replace(component.clone());
        drop(retired);
        if initialize_components { component.init()?; }
        component.start_dependency()
    }

    fn setup_wm_component(self: &Arc<Self>, root: Arc<ReferenceGlobalProviders>,
        checker: &InitializationChecker, basic_ui_validation: bool, source: &Reference)
        -> Result<(), CallbackFailure> {
        let classes = self.wm_class_fields.clone();
        let threaded = if !checker.initialize_components() { false } else {
            let context = self.context.rooted()?;
            Context::from_borrowed(context.as_abi()).context_resources()
                .map_err(|error| error.into_callback_failure())?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .boolean(crate::application_resource_ids::CONFIG_ENABLESHELLMAINTHREAD)
                .map_err(|error| error.into_callback_failure())?
        };
        if !threaded {
            let component = ReferenceWmComponent::new(root, None, classes, basic_ui_validation);
            let retired = lock(&self.fields).wm.replace(component);
            drop(retired);
            return Ok(());
        }

        let shell_thread = Arc::new(HandlerThread::construct("wmshell.main", -4)
            .map_err(callback_failure_from_io)?);
        shell_thread.start_constructed().map_err(callback_failure_from_io)?;
        let queue = shell_thread.looper_queue().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let shell_handler = queue.create_handler(true, false);
        let initializer = self.clone();
        let callback_source = self.context.source_binding().clone();
        let built = shell_handler.run_with_scissors_with_source(move || {
            let _live = callback_source.rooted().ok_or_else(retired_source)?;
            let component = ReferenceWmComponent::new(
                root, Some(shell_thread), classes, basic_ui_validation);
            let retired = lock(&initializer.fields).wm.replace(component);
            drop(retired);
            Ok(())
        }, 5000, source).map_err(handler_failure)?;
        if !built {
            native_log_output::warning_nullable(native_log_output::MAIN,
                Some(&"SystemUIFactory".encode_utf16().collect::<Vec<_>>()),
                Some(&"Failed to initialize WMComponent".encode_utf16().collect::<Vec<_>>()))?;
            return Err(native_throwable_sdk::runtime_exception_message(None));
        }
        Ok(())
    }

    fn component(&self) -> Result<Arc<ReferenceSysUIComponent>, CallbackFailure> {
        lock(&self.fields).sys_ui.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
}

impl SystemUIInitializer for SystemUIInitializerImpl {
    fn sys_ui_component(&self) -> Result<Arc<dyn SysUIComponent>, CallbackFailure> {
        Ok(self.component()?)
    }
    fn vendor_component(&self, application: &Application)
        -> Result<Option<(String, Provider)>, CallbackFailure> {
        let name = application.resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .string(crate::application_resource_ids::CONFIG_SYSTEMUIVENDORSERVICECOMPONENT)
            .map_err(|original| original.into_callback_failure())?;
        // Original getVendorComponent is only getString. Empty is a real
        // String, not the original nullable vendorComponent absence sentinel.
        // Even an unsupported name is resolved only in startAdditionalStartable,
        // AFTER all ordinary startable constructors/start bodies have run.
        let selected = name.clone();
        let provider: Provider = Arc::new(move || {
            if selected != "com.android.systemui.VendorServices" {
                // No guessed ClassNotFoundException or empty success replaces
                // the unimplemented constructor; native failure is deferred to
                // the original actual provider evaluation point, including "".
                return Err(CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Unsupported,
                    format!("NativeBoundary: configured vendor startable {selected} is not implemented"))));
            }
            // The actual selected AOSP class has a genuinely empty constructor
            // and start body; this does not supply an empty startable table.
            Ok(Startable::from_object(Arc::new(VendorServices)))
        });
        Ok(Some((name, provider)))
    }
}
fn handler_failure(error: HandlerError) -> CallbackFailure {
    match error { HandlerError::CallbackFailed(original) => original,
        protocol => CallbackFailure::new(protocol) }
}
fn retired_source() -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::BrokenPipe,
        "NativeBoundary: accepted WMComponent build lost its original Application source"))
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
