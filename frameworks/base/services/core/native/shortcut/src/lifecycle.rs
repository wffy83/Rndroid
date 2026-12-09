// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ShortcutService.Lifecycle constructor, onStart and boot/user callbacks.
//! The constructor uses real captured owners; optional later Shortcut capabilities are not
//! pre-initialized by an aggregate environment or used as publication prerequisites.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{boot::ShortcutBoot, NativeShortcutOwner, NativeShortcutSystemServerDependencies,
    NativeShortcutSystemServerComposition};
use binder::SpIBinder;
use native_framework::native_activity_thread_runtime::{self as activity_thread,
    BroadcastDelivery, BroadcastPendingResult, NativeApplicationContext, NativeBroadcastReceiver,
    NativeBroadcastReceiverObject, ReceiverCallbackError, ReceiverRegistrationSpec};
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::{native_binder_process::BinderCallingIdentity, native_intent::IntentFilter,
    native_log_output, native_throwable_sdk};
use crate::native_shortcut_state::{ShortcutAuthority, ShortcutError};
use crate::native_system_service::{SystemService, SystemServicePhaseFailure, TargetUser};
use std::sync::Arc;

fn original(error: ShortcutError) -> CallbackFailure { error.into_callback_failure() }
fn catch_exception(owner: &ShortcutAuthority, message: &str,
    result: Result<(), ShortcutError>) -> Result<(), ReceiverCallbackError> {
    match result {
        Ok(()) => Ok(()),
        Err(error) => {
            let cause = original(error);
            if native_throwable_sdk::is_exception(&cause) {
                owner.report_receiver_exception(message, cause).map_err(original)?;
                Ok(())
            } else { Err(cause.into()) }
        }
    }
}

pub struct ShortcutLifecycle {
    owner: NativeShortcutOwner,
    binder: SpIBinder,
    // These are original receiver/observer objects, not a service-private dispatcher. Context/
    // LoadedApk and AMS also retain their same outward references after partial registration.
    _receivers: Vec<NativeBroadcastReceiverObject>,
    _uid_observer: native_framework::native_activity_manager_framework_client::RawUidObserver,
}
impl ShortcutLifecycle {
    pub fn new(context: NativeApplicationContext,
        device_config: native_device_config_system_server::SystemServerDeviceConfig)
        -> Result<Self, CallbackFailure> {
        // Delegating constructor argument is evaluated before ShortcutService's body.
        let background = native_framework::native_background_thread::BackgroundThread::process_shared()
            .map_err(native_framework::native_handler_runtime::callback_failure_from_io)?;
        let boot = ShortcutBoot::new(context.clone());
        let NativeShortcutSystemServerComposition { owner, binders, .. } =
            NativeShortcutOwner::compose_for_system_server(NativeShortcutSystemServerDependencies {
                data_root: std::path::PathBuf::from("/data"), shortcut_environment: None,
                shortcut_boot: boot.clone(), app_search: None, bitmap_codec: None,
                file_integrity: None, background_thread: background,
            }).map_err(original)?;
        boot.capture_managers().map_err(original)?;
        let enabled = device_config.get_boolean_snapshot("systemui",
            "shortcut_appsearch_integration", true)
            .map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)?.value;
        let enabled = enabled && !native_framework::native_activity_manager_framework_client::
            is_low_ram_device_static_original()?;
        let authority = owner.authority();
        authority.set_app_search_feature(enabled);
        // Original fields are instantiated once. Actual Java anonymous-class metadata comes
        // from this tree's services classes: locale $5, package $6, shutdown $7.
        let locale = NativeBroadcastReceiverObject::new_with_class("com.android.server.pm.ShortcutService$5",
            Box::new(LocaleReceiver(authority.clone())));
        let package = NativeBroadcastReceiverObject::new_with_class("com.android.server.pm.ShortcutService$6",
            Box::new(PackageReceiver(authority.clone())));
        let shutdown = NativeBroadcastReceiverObject::new_with_class("com.android.server.pm.ShortcutService$7",
            Box::new(ShutdownReceiver(authority.clone())));
        let register = |receiver: &NativeBroadcastReceiverObject, filter: IntentFilter, user| {
            let registered = activity_thread::platform_receiver_in_context(&context, receiver,
                Some(&boot.handler()))?;
            let _ = registered.register_filter(ReceiverRegistrationSpec { filter,
                package_name: context.package_name(), feature_id: context.attribution_tag().map(str::to_owned),
                receiver_id: Some(format!("{}@{}", receiver.class_name().expect("original receiver class"),
                    receiver.identity_hash_code())), required_permission: None, user_id: user, flags: 0 })
                .map_err(|error| error.into_callback_failure())?;
            Ok::<(), CallbackFailure>(())
        };
        let mut filter = IntentFilter::default();
        for action in ["android.intent.action.PACKAGE_ADDED", "android.intent.action.PACKAGE_REMOVED",
            "android.intent.action.PACKAGE_CHANGED", "android.intent.action.PACKAGE_DATA_CLEARED"] {
            filter.add_action(action);
        }
        filter.add_data_scheme("package"); filter.priority = 1000;
        register(&package, filter, -1)?;
        let mut filter = IntentFilter::default();
        filter.add_action("android.intent.action.LOCALE_CHANGED"); filter.priority = 1000;
        register(&locale, filter, -1)?;
        let mut filter = IntentFilter::default();
        filter.add_action("android.intent.action.ACTION_SHUTDOWN"); filter.priority = 1000;
        register(&shutdown, filter, 0)?;
        let uid_observer = boot.register_uid_observer(authority.clone()).map_err(original)?;
        boot.register_role_listener(authority).map_err(original)?;
        Ok(Self { owner, binder: binders.shortcut.as_binder(),
            _receivers: vec![locale, package, shutdown], _uid_observer: uid_observer })
    }
}
impl SystemService for ShortcutLifecycle {
    fn name(&self) -> &'static str { "com.android.server.pm.ShortcutService$Lifecycle" }
    fn on_start(&self) -> Result<(), String> {
        self.on_start_typed().map_err(|failure| format!("{failure:?}"))
    }
    fn on_start_typed(&self) -> Result<(), SystemServicePhaseFailure> {
        native_framework::native_framework_service_manager::add_service_original(
            &"shortcut".to_utf16_vec(), &self.binder)
            .map_err(SystemServicePhaseFailure::Original)
    }
    fn on_boot_phase(&self, phase: i32) -> Result<(), String> {
        self.on_boot_phase_typed(phase).map_err(|failure| format!("{failure:?}"))
    }
    fn on_boot_phase_typed(&self, phase: i32) -> Result<(), SystemServicePhaseFailure> {
        let owner = self.owner.authority();
        match phase {
            480 => owner.on_lock_settings_ready(),
            1000 => { owner.on_boot_completed(); Ok(()) },
            _ => Ok(()),
        }.map_err(|error| SystemServicePhaseFailure::Original(original(error)))
    }
    fn on_user_unlocking_typed(&self, user: &TargetUser) -> Result<(), SystemServicePhaseFailure> {
        self.owner.authority().on_user_unlocked(user.user_id())
            .map_err(|error| SystemServicePhaseFailure::Original(original(error)))
    }
    fn on_user_stopping_typed(&self, user: &TargetUser) -> Result<(), SystemServicePhaseFailure> {
        self.owner.authority().on_user_stopped(user.user_id())
            .map_err(|error| SystemServicePhaseFailure::Original(original(error)))
    }
}

struct LocaleReceiver(Arc<ShortcutAuthority>);
impl NativeBroadcastReceiver for LocaleReceiver {
    fn on_receive(&mut self, delivery: &BroadcastDelivery, _: &mut BroadcastPendingResult)
        -> Result<(), ReceiverCallbackError> {
        if !self.0.is_boot_completed() { return Ok(()); }
        let result = if delivery.intent.action.as_deref() == Some("android.intent.action.LOCALE_CHANGED") {
            self.0.on_locale_changed()
        } else { Ok(()) };
        catch_exception(&self.0, "Exception in mReceiver.onReceive", result)
    }
}
struct PackageReceiver(Arc<ShortcutAuthority>);
impl NativeBroadcastReceiver for PackageReceiver {
    fn on_receive(&mut self, delivery: &BroadcastDelivery, _: &mut BroadcastPendingResult)
        -> Result<(), ReceiverCallbackError> {
        let intent = &delivery.intent;
        let user = intent.extra_user_handle.unwrap_or(-10000);
        if user == -10000 {
            native_log_output::warning_nullable(native_log_output::SYSTEM,
                Some(&"ShortcutService".to_utf16_vec()),
                Some(&format!("Intent broadcast does not contain user handle: {intent}")
                    .to_utf16_vec()))?;
            return Ok(());
        }
        let _identity = BinderCallingIdentity::clear();
        let result = (|| {
            if !self.0.is_receiver_user_unlocked(user as u32)? { return Ok(()); }
            let Some(package) = intent.matching_data().scheme_specific_part else {
                native_log_output::warning_nullable(native_log_output::SYSTEM,
                    Some(&"ShortcutService".to_utf16_vec()),
                    Some(&format!("Intent broadcast does not contain package name: {intent}")
                        .to_utf16_vec())).map_err(ShortcutError::Original)?;
                return Ok(());
            };
            let replacing = intent.extra_replacing.unwrap_or(false);
            match intent.action.as_deref().ok_or_else(|| ShortcutError::Original(
                native_throwable_sdk::null_pointer_failure()))? {
                "android.intent.action.PACKAGE_ADDED" =>
                    self.0.on_package_added_or_updated(user as u32, &package, replacing),
                "android.intent.action.PACKAGE_REMOVED" if !replacing =>
                    self.0.on_package_removed(user as u32, &package, false),
                "android.intent.action.PACKAGE_CHANGED" =>
                    self.0.on_package_added_or_updated(user as u32, &package, true),
                "android.intent.action.PACKAGE_DATA_CLEARED" =>
                    self.0.on_package_data_cleared(user as u32, &package),
                _ => Ok(()),
            }
        })();
        // The original catch is inside the identity try; restore also follows a throwing WTF.
        catch_exception(&self.0, "Exception in mPackageMonitor.onReceive", result)
    }
}
struct ShutdownReceiver(Arc<ShortcutAuthority>);
impl NativeBroadcastReceiver for ShutdownReceiver {
    fn on_receive(&mut self, _: &BroadcastDelivery, _: &mut BroadcastPendingResult)
        -> Result<(), ReceiverCallbackError> {
        self.0.shutdown_from_broadcast().map_err(original).map_err(Into::into)
    }
}
