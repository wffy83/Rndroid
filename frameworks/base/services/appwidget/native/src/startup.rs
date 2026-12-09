// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AppWidgetServiceImpl.onStart in original assignment/registration order.
//! Main publishes the Binder/BackupBridge only after this actual method returns.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::appwidget_service::{service_impl::{AppWidgetServiceImpl, Result}, constructor_fields::{BackupRestoreController, SecurityPolicy}};
use native_framework::{native_binder_failure_sdk as failures, native_context_impl::{NativeAppOpsConstructionError},
    native_context_sdk::{NativeBroadcastReceiver, NativeBroadcastReceiverObject, BroadcastDelivery,
        BroadcastPendingResult, ReceiverCallbackError, IntentFilter, ReceiverRegistrationSpec},
    native_handler_runtime::CallbackFailure, native_throwable_sdk as throwable};
use crate::native_device_policy_internal_client::{DevicePolicyManagerInternal, CrossProfileWidgetProvidersChangeListener};
use std::{io, sync::{Arc, Weak}};

pub(in crate::appwidget_service) struct AppWidgetBroadcastReceiver { pub service: Weak<AppWidgetServiceImpl> }
impl NativeBroadcastReceiver for AppWidgetBroadcastReceiver {
    fn on_receive(&self, _: &NativeBroadcastReceiverObject, delivery: &BroadcastDelivery,
        pending: &mut BroadcastPendingResult, _: &native_framework::native_application_abi::Reference)
        -> std::result::Result<(), ReceiverCallbackError> {
        let service = self.service.upgrade().ok_or_else(|| ReceiverCallbackError::Original(
            CallbackFailure::new(io::Error::new(io::ErrorKind::InvalidData,
                "AppWidget registered receiver lost its actual SystemServiceManager owner"))))?;
        let action = delivery.intent.action.as_deref().ok_or_else(||
            ReceiverCallbackError::Original(throwable::null_pointer_failure()))?;
        match action {
            "android.intent.action.PACKAGE_CHANGED" => {
                let Some(package) = delivery.intent.data.scheme_specific_part.as_deref() else { return Ok(()); };
                service.on_package_changed(package, pending.sending_user_id())
                    .map_err(ReceiverCallbackError::Original)
            }
            _ => Err(ReceiverCallbackError::Diagnostic(format!("AppWidget {action} delivery body is not paired"))),
        }
    }
}
impl CrossProfileWidgetProvidersChangeListener for AppWidgetServiceImpl {
    fn on_cross_profile_widget_providers_changed(&self, _: i32, _: &[String]) -> Result<()> {
        Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
            "AppWidget future cross-profile providers change body is not paired")))
    }
}
impl AppWidgetServiceImpl {
    /// Initialize and register the original service in assignment order;
    /// failure retains fields and registrations already committed by onStart.
    pub fn on_start(self: &Arc<Self>, config: &native_device_config_system_server::SystemServerDeviceConfig) -> Result<()> {
        // Nullable original assignments are NOT getServiceOrThrow substitutions.
        let package = native_framework::native_package_client::NativePackageClient::connect()
            .map_err(failures::status_to_callback_failure)?;
        self.started.lock().package_manager = package;
        let alarm = self.context.alarm_manager().map_err(failures::status_to_callback_failure)?;
        self.started.lock().alarm = alarm.map(Arc::new);
        let users = self.context.user_manager().map_err(failures::status_to_callback_failure)?;
        self.started.lock().users = users.map(Arc::new);
        let appops = self.context.appops_manager().map_err(|original| match original {
            NativeAppOpsConstructionError::Framework(original) => failures::status_to_callback_failure(original),
            original => CallbackFailure::new(original),
        })?;
        self.started.lock().appops = appops.map(Arc::new);
        let keyguard = self.context.keyguard_manager().map_err(|original| match original {
            native_framework::native_keyguard_manager_client::Error::Binder(original) => failures::status_to_callback_failure(original),
            native_framework::native_keyguard_manager_client::Error::Original(original) => original,
            original => CallbackFailure::new(original),
        })?;
        self.started.lock().keyguard = keyguard.map(Arc::new);
        let policy = DevicePolicyManagerInternal::get_service().map(|local| local.widget_policy());
        self.started.lock().device_policy = policy;
        let package_internal = native_framework::native_package_manager_internal_client::PackageManagerInternal::get();
        self.started.lock().package_internal = package_internal;
        let background = native_framework::native_background_thread::BackgroundThread::process_shared().map_err(CallbackFailure::new)?;
        self.started.lock().save_handler = Some(background.handler());
        let thread = Arc::new(crate::native_service_thread::ServiceThread::start("AppWidgetServiceImpl", -2, false).map_err(CallbackFailure::new)?);
        let handler = unsafe { native_framework::native_handler_runtime::Handler::from_owned_native_handle(
            native_framework::native_handler_runtime_owner::new_rust_message_handler_on_owned_queue(
                thread.queue().into_owned_native_handle(), false, Arc::new(CallbackHandler { service: Arc::downgrade(self) }))) };
        self.started.lock().callback_thread = Some(thread);
        self.started.lock().callback_handler = Some(handler);
        self.started.lock().backup_restore_controller = Some(BackupRestoreController::default());
        self.started.lock().security_policy = Some(SecurityPolicy { service: Arc::downgrade(self) });
        let persisted = !native_framework::native_activity_manager_framework_client::is_low_ram_device_static_original()?
            && config.get_boolean_snapshot("systemui", "persists_widget_provider_info", true)
                .map_err(failures::status_to_callback_failure)?.value;
        self.started.lock().persist_provider_info = persisted;
        let combined = config.get_boolean_snapshot("systemui", "combined_broadcast_enabled", true)
            .map_err(failures::status_to_callback_failure)?.value;
        self.started.lock().combined_broadcast_enabled = combined;
        if !self.persist_provider_info() { self.log(3, "App widget provider info will not be persisted on this device")?; }
        let mut options = native_framework::native_broadcast_options::BroadcastOptions::make_basic();
        options.set_background_activity_starts_allowed(false);
        options.set_interactive(true);
        let options = options.snapshot().map_err(|_| throwable::illegal_state_message(Some(
            &"Extras merger cannot be empty when delivery group policy is 'MERGED'".to_utf16_vec())))?;
        self.started.lock().interactive_broadcast = Some(options);
        self.compute_maximum_bitmap_memory()?;
        self.register_broadcast_receiver()?;
        let policy = self.started.lock().device_policy.clone();
        if let Some(policy) = policy { policy.add_listener(self.clone())?; }
        self.publish_local_service()
    }
    fn compute_maximum_bitmap_memory(&self) -> Result<()> {
        let display = self.context.get_display_no_verify().map_err(|original|
            CallbackFailure::new(io::Error::new(io::ErrorKind::Other, original)))?
            .ok_or_else(throwable::null_pointer_failure)?;
        let mut size = (0, 0);
        native_framework::native_display_manager_global::display_real_size(&display, &mut size)?;
        self.started.lock().maximum_bitmap_memory = 6_i32.wrapping_mul(size.0).wrapping_mul(size.1);
        Ok(())
    }
    fn register_broadcast_receiver(&self) -> Result<()> {
        for (actions, schemes) in [
            (vec!["android.intent.action.PACKAGE_ADDED", "android.intent.action.PACKAGE_CHANGED", "android.intent.action.PACKAGE_REMOVED"], vec!["package"]),
            (vec!["android.intent.action.EXTERNAL_APPLICATIONS_AVAILABLE", "android.intent.action.EXTERNAL_APPLICATIONS_UNAVAILABLE"], Vec::new()),
            (vec!["android.intent.action.MANAGED_PROFILE_AVAILABLE", "android.intent.action.MANAGED_PROFILE_UNAVAILABLE"], Vec::new()),
            (vec!["android.intent.action.PACKAGES_SUSPENDED", "android.intent.action.PACKAGES_UNSUSPENDED"], Vec::new()),
        ] {
            let mut filter = IntentFilter::default();
            for action in actions { filter.add_action(action); }
            for scheme in schemes { filter.add_data_scheme(scheme); }
            let handler = self.started.lock().callback_handler.clone();
            // Reuse the SAME constructor receiver in all four original
            // registrations. Failure preserves previous registrations/fields.
            let _sticky = unsafe { self.context.register_receiver_for_all_users_sdk(self.broadcast_receiver.as_reference(),
                ReceiverRegistrationSpec { filter, required_permission: None, flags: 0 }, handler.as_ref()) }?;
        }
        Ok(())
    }
    pub(in crate::appwidget_service) fn provider_allowed(&self, package: &[u16], profile: i32) -> Result<bool> {
        let caller = native_framework::native_binder_process::calling_uid() as i32 / 100_000;
        if profile == caller { return Ok(true); }
        if self.profile_parent(profile)? != caller { return Ok(false); }
        let policy = self.started.lock().device_policy.clone();
        match policy { Some(policy) => policy.provider_allowed(profile, &crate::appwidget_service::service_impl::utf8(package)?), None => Ok(false) }
    }
}
// Original named inner Handler, on the ServiceThread's one Looper. Selected
// receiver deliveries are posted Runnables and follow Handler.dispatchMessage's
// callback branch. Pending widget notifications use the same Message queue.
struct CallbackHandler { service: Weak<AppWidgetServiceImpl> }
impl native_framework::native_handler_runtime_owner::RustMessageDispatcher for CallbackHandler {
    fn class_name(&self) -> &'static str {
        "com.android.server.appwidget.AppWidgetServiceImpl$CallbackHandler"
    }
    unsafe fn handle_message(&self, message: *const std::ffi::c_void)
        -> std::result::Result<(), native_framework::native_handler_runtime_owner::CallbackFailure> {
        let what = native_framework::native_message::native_message_scalars(message).what;
        match what {
            1..=3 | 5 => (|| -> Result<()> {
                let service = self.service.upgrade().ok_or_else(|| CallbackFailure::new(io::Error::new(
                    io::ErrorKind::InvalidData, "Queued AppWidget callback lost its original service source")))?;
                service.dispatch_host_message(what, message)
            })().map_err(|original| native_framework::native_handler_runtime_owner::CallbackFailure::from_owned_runtime_handle(
                original.into_owned_handle())),
            4 => Err(native_framework::native_handler_runtime_owner::CallbackFailure::new(
                io::Error::new(io::ErrorKind::Unsupported,
                    "AppWidget view-data callback message is not paired"))),
            _ => Ok(()),
        }
    }
}
