// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ActivityThread.java
// Copyright (C) 2006 The Android Open Source Project

//! ActivityThread's real launch Context construction; the same main-H owns its Record.
#[cfg(native_framework_libcore)]
use crate::native_system_properties;
use super::activity_client_record::ActivityClientRecord;
use super::activity_client_record::LaunchedActivityReference;
use super::activity_main_dispatcher::MainActivityThreadDispatcher;
use native_handler_runtime::CallbackFailure;
use std::{rc::Rc, sync::{Arc, Mutex}};

fn unpaired(detail: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, detail))
}

impl MainActivityThreadDispatcher {
    /// Original performLaunchActivity, on the actual H and same launch record. Neither
    /// factory success nor callback success substitutes for attach/Record/super publication.
    pub(super) unsafe fn perform_launch_activity(&self, record: &Rc<ActivityClientRecord>,
        custom_intent: Option<Arc<Mutex<crate::native_intent::ParcelledIntent>>>)
        -> Result<Option<LaunchedActivityReference>, CallbackFailure> {
        let owner = self.owner();
        let info = record.activity_info().clone();
        // Record construction has obtained the actual code LoadedApk. A component-null
        // Intent still needs its original initial-Application PM resolve/setComponent.
        let mut component = {
            let intent = record.intent();
            let component = super::lock_unpoisoned(&intent).value.component.clone();
            component
        }.ok_or_else(|| unpaired("initial Application PM Intent.resolveActivity is not paired"))?;
        if let Some(target) = info.activity_target_activity.as_ref() {
            component = crate::native_intent::ComponentName::new(info.package_name.clone(), target.clone());
        }
        let context = Arc::new(self.create_base_context_for_activity(record)?);
        let instrumentation = owner.instrumentation()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut activity = None;
        let instantiate = (|| {
            activity = Some(self.instantiate_activity_for_launch(record, component.class_name())?);
            super::activity_transaction_executor::activity_window_diag("launch.instantiate.return",
                Some(record.ident()), format_args!("instance=0x{:x}",
                    activity.as_ref().expect("factory returned actual Activity").diagnostic_instance()), None);
            // ClassLoader assignment is VM implementation form. Native typed Parcelable
            // decoders remain bound to their allocating image, not a Java loader hierarchy.
            if crate::native_strictmode_runtime::NativeStrictMode::vm_detection_enabled(
                crate::native_strictmode_runtime::DETECT_VM_ACTIVITY_LEAKS).map_err(CallbackFailure::new)? {
                return Err(unpaired("StrictMode expected native Activity allocation count is not paired"));
            }
            self.prepare_launch_intent(record, &context)?;
            Ok(())
        })();
        if let Err(failure) = instantiate {
            if !super::startup_error::is_exception(&failure) { return Err(failure); }
            let reference = activity.as_ref().map(|activity| activity.callbacks().as_reference());
            if !instrumentation.on_exception(reference.as_ref(), &failure) {
                return Err(super::startup_error::wrap_exception(
                    format!("Unable to instantiate activity {component}: "), failure));
            }
        }

        let start = (|| {
            // Original same LoadedApk.mApplication cache is read before publishing r.
            // A cache miss must construct/attach its real Application; never substitute
            // mInitialApplication or this process' bound package for another LoadedApk.
            let application = super::application_publication::make(&owner.application_context,
                &record.package_info().facts().package_name, true, || Err(
                    super::ActivityThreadStartupError::from(
                        unpaired("launch LoadedApk Application cache-miss construction is not paired"))))
                .map_err(super::ActivityThreadStartupError::into_callback_failure)?;
            super::activity_transaction_executor::activity_window_diag("launch.application.return",
                Some(record.ident()), format_args!(""), None);
            self.publish_launched_record(record.clone());
            if let Some(activity) = activity.as_ref() {
                let manager = context.package_manager()
                    .map_err(native_binder_death::failure::status_to_callback_failure)?
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let title = manager.resolved_activity_label(&info)?;
                super::activity_transaction_executor::activity_window_diag("launch.label.return",
                    Some(record.ident()), format_args!(""), None);
                let configuration = super::lock_unpoisoned(&owner.configuration_controller)
                    .compat_configuration().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let configuration = crate::native_configuration::ConfigurationReference::copy_of(&configuration);
                if let Some(overridden) = record.override_configuration() {
                    configuration.update_from(&overridden.snapshot(), owner.system_thread)
                        .map_err(|message| super::ActivityThreadStartupError::from(message)
                            .into_callback_failure())?;
                }
                let preserved = if let Some(window) = record.pending_remove_window()
                    .filter(|_| record.preserve_window()) {
                    // Keep the original local Window while committing both null writes.
                    record.set_pending_remove_window(None);
                    record.set_pending_remove_window_manager(None);
                    Some(window.clone_on_owner().reference()?)
                } else { None };
                let application = application.activity_application();
                self.inherit_application_resource_loaders(&context, application.as_ref())?;
                super::activity_transaction_executor::activity_window_diag("launch.resources.return",
                    Some(record.ident()), format_args!(""), None);
                let base = activity.base_reference();
                let base_context: Arc<dyn crate::native_context_theme_wrapper::BaseContext> = context.clone();
                base.set_as_outer_context(activity.callbacks(), &base_context)?;
                let features = crate::native_window::DefaultFeatureResources {
                    options_panel: native_system_resources_client::styleables::
                        CONFIG_DEFAULTWINDOWFEATUREOPTIONSPANEL,
                    context_menu: native_system_resources_client::styleables::
                        CONFIG_DEFAULTWINDOWFEATURECONTEXTMENU,
                };
                super::activity_transaction_executor::activity_window_diag("launch.attach.enter",
                    Some(record.ident()), format_args!(""), None);
                base.attach(activity.callbacks(), crate::native_activity::ActivityAttachData {
                    context: base_context, main_thread: owner.main_thread_reference(),
                    instrumentation: instrumentation.clone(), token: Some(record.token().clone()),
                    ident: record.ident(), application, intent: record.intent(), info: info.clone(),
                    title: title.map(|title| title.as_ref().clone()),
                    parent: record.parent(), embedded_id: record.embedded_id(),
                    last_non_configuration_instances: record.last_non_configuration_instances(),
                    configuration: configuration.clone(), referrer: record.referrer(),
                    voice_interactor: record.voice_interactor(), preserved_window: preserved,
                    activity_config_callback: record.configuration_callback_binding(),
                    assist_token: record.assist_token(), shareable_activity_token: record.shareable_activity_token(),
                }, &features)?;
                super::activity_transaction_executor::activity_window_diag("launch.attach.return",
                    Some(record.ident()), format_args!(""), None);
                if let Some(intent) = custom_intent.as_ref() { base.set_launch_intent(intent.clone()); }
                record.clear_last_non_configuration_instances();
                self.check_and_block_for_network_access()?;
                super::activity_transaction_executor::activity_window_diag("launch.network.return",
                    Some(record.ident()), format_args!(""), None);
                base.clear_started_activity();
                let theme = info.theme_resource_id();
                if theme != 0 {
                    // Selected FallbackHome inherits this original setter. A custom APP
                    // setTheme override still needs its own actual virtual writer/reader.
                    base.set_theme(activity.callbacks(), theme)?;
                }
                super::activity_transaction_executor::activity_window_diag("launch.theme.return",
                    Some(record.ident()), format_args!(""), None);
                if let Some(options) = record.pending_options() {
                    base.set_pending_options(Some(options));
                    drop(record.take_pending_options());
                }
                base.set_launched_from_bubble(record.launched_from_bubble());
                base.clear_called();
                record.set_activity(activity.clone());
                let state = record.state();
                let persistent = if record.is_persistable() { record.persistent_state() } else { None };
                super::activity_transaction_executor::activity_window_diag("launch.onCreate.enter",
                    Some(record.ident()), format_args!(""), None);
                instrumentation.call_activity_on_create(&base, activity.callbacks(),
                    state.as_ref(), persistent.as_ref())?;
                super::activity_transaction_executor::activity_window_diag("launch.onCreate.return",
                    Some(record.ident()), format_args!(""), None);
                if !base.was_super_called() {
                    return Err(super::activity_configuration::super_not_called(&format!(
                        "Activity {} did not call through to super.onCreate()", record.component_short_string()?)));
                }
                record.set_last_reported_windowing_mode(configuration.snapshot().window.windowing_mode);
            }
            record.set_state(super::activity_client_record::ON_CREATE);
            Ok(())
        })();
        if let Err(failure) = start {
            if native_throwable_sdk::catch_membership(&failure)
                == Some(native_throwable_sdk::CatchMembership::SuperNotCalled)
                || !super::startup_error::is_exception(&failure) { return Err(failure); }
            let reference = activity.as_ref().map(|activity| activity.callbacks().as_reference());
            if !instrumentation.on_exception(reference.as_ref(), &failure) {
                return Err(super::startup_error::wrap_exception(
                    format!("Unable to start activity {component}: "), failure));
            }
        }
        Ok(activity)
    }

    pub(super) fn check_and_block_for_network_access(&self) -> Result<(), CallbackFailure> {
        let owner = self.owner();
        owner.network_policy.check_and_block(|_sequence| {
            // No successful reset to INVALID before the real owner wait has returned.
            Err(super::network_policy::WaitFailure::Unpaired(
                unpaired("AMS waitForNetworkStateUpdate receiver is not paired")))
        })
    }

    fn inherit_application_resource_loaders(&self,
        context: &crate::native_context_impl::NativeApplicationContext,
        application: &dyn crate::native_application::ActivityApplication)
        -> Result<(), CallbackFailure> {
        // Java evaluates appContext.getResources() first, then the Application virtual
        // getResources/getLoaders argument. A legal null receiver is dereferenced only
        // after those argument effects, not moved before the Application callback.
        let resources = crate::native_context_theme_wrapper::BaseContext::resources(context)?;
        let application_resources = application.application_resources()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let loaders = unsafe { crate::native_system_resources::reference_loaders(
            application_resources.borrowed_handle())? };
        let resources = resources.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        unsafe { crate::native_system_resources::reference_add_loaders(resources.borrowed_handle(), loaders) }
    }

    fn prepare_launch_intent(&self, record: &ActivityClientRecord,
        context: &crate::native_context_impl::NativeApplicationContext) -> Result<(), CallbackFailure> {
        // Preserve both argument reads before entering Intent's same-object body. The
        // original getter does not depend on whether this Intent carries Bluetooth data.
        let protected = self.is_protected_activity_component(record.activity_info())?;
        let source = context.attribution_source()?;
        let intent = record.intent();
        let result = intent.lock().unwrap_or_else(|error| error.into_inner())
            .prepare_to_enter_process(protected, &source);
        match result {
            Ok(()) => Ok(()),
            Err(crate::native_intent::ProcessEntryError::Parcel(status)) => Err(
                native_binder_death::failure::status_to_callback_failure(status.into())),
            Err(crate::native_intent::ProcessEntryError::Original(original)) => Err(original),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    fn is_protected_activity_component(&self, info: &crate::native_package_manager_internal_client::ResolvedActivity)
        -> Result<bool, CallbackFailure> {
        super::service_delivery::is_protected_component(info.exported, info.permission.as_deref())
    }

    fn instantiate_activity_for_launch(&self, record: &ActivityClientRecord,
        class_name: &str) -> Result<LaunchedActivityReference, CallbackFailure> {
        let owner = self.owner();
        let instrumentation = owner.instrumentation()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let intent = record.intent();
        let image_package = record.package_info().clone();
        // The application Context uses this LoadedApk's native code allocation, not
        // a fresh PackageManager result or a default system Context. getFactory may select
        // a different actual LoadedApk, so do not conflate that factory with the selected image.
        unsafe { instrumentation.new_activity(class_name, &intent, |factory, class_name, _intent| {
            let factory = factory.downcast::<super::loaded_package::ProcessLoadedPackage>()
                .map_err(|_| CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Unsupported,
                    "Instrumentation factory projection has a different allocating owner")))?;
            if !std::sync::Arc::ptr_eq(&factory, &image_package) {
                return Err(CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Unsupported,
                    "distinct AppComponentFactory/native image packages are not paired")));
            }
            // The image owns the selected factory, not mBoundApplication or a Framework
            // allowlist of factory names. The actual Settings writer only constructs
            // FallbackHome: CoreComponentFactory delegates to super then finds no
            // CompatWrapped on that original class. Both bodies leave Intent unread.
            // Other factories which read/mutate Intent still need their real SDK reader;
            // this selected constructor does not establish a generic factory capability.
            let component = super::app_image_components::NativeImageActivity::instantiate(
                factory, owner.loaded_packages.clone(), class_name, &[])
                .map_err(super::ActivityThreadStartupError::into_callback_failure)?;
            LaunchedActivityReference::from_factory_component(component)
        }) }
    }

    pub(super) fn create_base_context_for_activity(&self, record: &ActivityClientRecord)
        -> Result<crate::native_context_impl::NativeApplicationContext, CallbackFailure> {
        // Actual ActivityClient query precedes the resource factory, as in AT3865.
        let display_id = crate::native_activity_task_manager_framework::activity_client::ActivityClient::
            get_instance().get_display_id(Some(record.token()))?;
        let override_configuration = record.override_configuration().map(|value| value.snapshot());
        let context = record.package_info().create_activity_context(record.activity_info(),
            record.token(), display_id, override_configuration.as_ref())?;

        // This is the original Global.getInstance point, not a Context DisplayManager
        // lookup or an extra display query. Genuine null is dereferenced only below.
        let manager = crate::native_display_manager_global::global_instance()?;
        let package = native_system_properties::get("debug.second-display.pkg")
            .map_err(CallbackFailure::new)?;
        if !package.is_empty() && record.package_info().facts().package_name.contains(&package) {
            let manager = manager.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            for id in manager.display_ids()? {
                if id != 0 {
                    // This original debug-only suffix needs compatible Display and
                    // createDisplayContext; never substitute the normal app Context.
                    return Err(CallbackFailure::new(std::io::Error::new(
                        std::io::ErrorKind::Unsupported,
                        "second-display compatible Display/createDisplayContext are not paired")));
                }
            }
        }
        Ok(context)
    }
}
