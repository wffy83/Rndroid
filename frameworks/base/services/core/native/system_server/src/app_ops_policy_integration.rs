// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SystemServer's Context-side inputs for the API-34 AppOpsPolicy constructor.
//!
//! Package and Role are reached through this exact System Context's cached manager facades;
//! broadcasts are delivered by its existing ActivityThread/AMS receiver dispatcher. Location
//! and Voice are supplied by their own process-local service owners, never synthesized here.

#[cfg(target_os = "android")]
use native_framework::native_role_client;

use native_framework::native_activity_thread_runtime::{
    BroadcastDelivery, BroadcastPendingResult, NativeBroadcastReceiver,
    NativeContextPackageManager, NativeContextRoleManager, NativeRegisteredReceiver,
    NativeSystemActivityThread, ReceiverCallbackError, ReceiverRegistrationSpec,
};
use crate::native_appops_service::{
    AppOpsPolicyActivityRecognizerService,
    AppOpsPolicyBroadcastSource, AppOpsPolicyLocationSource, AppOpsPolicyPackageSource,
    AppOpsPolicyProductConfigurationSource, AppOpsPolicyRoleSource, AppOpsPolicySystemFeature,
    AppOpsPolicyVoiceSource, NativeAppOpsPolicyDependencies,
};
use native_framework::native_handler_runtime::{CallbackFailure, HandlerExecutor};
use native_role_client::RoleHoldersChangedListener;
use std::sync::{Arc, Mutex};

const ROLE_SYSTEM_ACTIVITY_RECOGNIZER: &str = "android.app.role.SYSTEM_ACTIVITY_RECOGNIZER";
const ACTION_PACKAGE_ADDED: &str = "android.intent.action.PACKAGE_ADDED";
const ACTION_PACKAGE_CHANGED: &str = "android.intent.action.PACKAGE_CHANGED";

/// Creates only the real Context/Package/Role/Broadcast edges at SystemServer's original
/// `new AppOpsPolicy(mSystemContext)` point. The caller must supply the actual, already-started
/// LocationManagerInternal and VoiceInteractionManagerInternal owners at that same point.
pub(crate) fn context_dependencies(
    activity_thread: Arc<NativeSystemActivityThread>,
    location: Option<Arc<dyn AppOpsPolicyLocationSource>>,
    voice: Option<Arc<dyn AppOpsPolicyVoiceSource>>,
) -> Result<NativeAppOpsPolicyDependencies, String> {
    let context = activity_thread.application_context();
    // AppOpsPolicy obtains its RoleManager before looking up the PackageManager used by feature
    // and recognizer queries. Both facades retain this same Context's existing service cache.
    let role = Arc::new(context.role_manager().map_err(|error| format!(
        "AppOpsPolicy Context RoleManager lookup failed: {error:?}"))?
        .ok_or_else(|| "AppOpsPolicy Context RoleManager is null".to_owned())?);
    let package = Arc::new(context.package_manager().map_err(|error| format!(
        "AppOpsPolicy Context PackageManager lookup failed: {error:?}"))?
        .ok_or_else(|| "AppOpsPolicy Context PackageManager is null".to_owned())?);
    Ok(NativeAppOpsPolicyDependencies {
        product_configuration: Arc::new(ContextProductConfiguration(Arc::clone(&package))),
        voice,
        location,
        role: Arc::new(ContextRoleSource {
            manager: role,
            main_executor: activity_thread.main_executor(),
        }),
        package: Arc::new(ContextPackageSource(package)),
        broadcasts: Arc::new(ContextPackageBroadcastSource {
            activity_thread,
            receiver: Mutex::new(None),
        }),
    })
}

struct ContextProductConfiguration(Arc<NativeContextPackageManager>);

impl AppOpsPolicyProductConfigurationSource for ContextProductConfiguration {
    fn has_system_feature(&self, feature: AppOpsPolicySystemFeature) -> Result<bool, String> {
        let name = match feature {
            AppOpsPolicySystemFeature::Automotive => "android.hardware.type.automotive",
            AppOpsPolicySystemFeature::Leanback => "android.software.leanback",
            AppOpsPolicySystemFeature::Telephony => "android.hardware.telephony",
            AppOpsPolicySystemFeature::Microphone => "android.hardware.microphone",
            AppOpsPolicySystemFeature::Telecom => "android.software.telecom",
        };
        self.0.has_system_feature(Some(name), 0).map_err(|error| format!(
            "AppOpsPolicy PackageManager.hasSystemFeature({name}) failed: {error:?}"))
    }

}

struct ContextPackageSource(Arc<NativeContextPackageManager>);

impl AppOpsPolicyPackageSource for ContextPackageSource {
    fn resolve_activity_recognizer_service(&self, package_name: &str)
        -> Result<Option<AppOpsPolicyActivityRecognizerService>, String> {
        self.0.resolve_appops_activity_recognizer_service(package_name)
            .map(|resolved| resolved.map(|service| AppOpsPolicyActivityRecognizerService {
                app_id: service.appId,
                package_name: service.packageName,
                allow_listed_tags_metadata: service.allowListedTagsMetadata,
            }))
            .map_err(|error| format!(
                "AppOpsPolicy PackageManager.resolveServiceAsUser failed: {error:?}"))
    }
}

struct ContextRoleSource {
    manager: Arc<NativeContextRoleManager>,
    main_executor: HandlerExecutor,
}

struct AppOpsRoleListener(Arc<dyn Fn(&str) -> Result<(), String> + Send + Sync>);

impl RoleHoldersChangedListener for AppOpsRoleListener {
    fn on_role_holders_changed(&self, role_name: &str, _user_id: i32) {
        if let Err(error) = (self.0)(role_name) {
            native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "AppOpsPolicy", &error);
        }
    }

    fn try_on_role_holders_changed(&self, role_name: &str, _user_id: i32)
        -> Result<(), CallbackFailure> {
        (self.0)(role_name).map_err(|error| CallbackFailure::from_boxed(error.into()))
    }
}

impl AppOpsPolicyRoleSource for ContextRoleSource {
    fn system_activity_recognizer_holders(&self) -> Result<Vec<String>, String> {
        self.manager.role_holders_as_user(ROLE_SYSTEM_ACTIVITY_RECOGNIZER, 0)
            .map_err(|error| format!("AppOpsPolicy RoleManager.getRoleHolders failed: {error:?}"))
    }

    fn add_system_role_holders_changed_listener(&self,
        listener: Arc<dyn Fn(&str) -> Result<(), String> + Send + Sync>) -> Result<(), String> {
        self.manager.add_holders_changed_listener_on_handler(
            self.main_executor.clone(), Arc::new(AppOpsRoleListener(listener)), 0,
        ).map_err(|error| format!(
            "AppOpsPolicy RoleManager listener registration failed: {error:?}"))
    }
}

struct ContextPackageBroadcastSource {
    activity_thread: Arc<NativeSystemActivityThread>,
    // Context/LoadedApk retains the registered receiver for the policy's process lifetime.
    receiver: Mutex<Option<NativeRegisteredReceiver>>,
}

struct AppOpsPackageReceiver(Arc<dyn Fn(&str) -> Result<(), String> + Send + Sync>);

impl NativeBroadcastReceiver for AppOpsPackageReceiver {
    fn on_receive(&mut self, delivery: &BroadcastDelivery,
        _pending_result: &mut BroadcastPendingResult) -> Result<(), ReceiverCallbackError> {
        // Intent.data is the decoded Uri.getSchemeSpecificPart projection. A null/empty value
        // returns before RoleManager, exactly as AppOpsPolicy's BroadcastReceiver does.
        let Some(package_name) = delivery.intent.data.scheme_specific_part.as_deref()
            .filter(|value| !value.is_empty()) else { return Ok(()); };
        (self.0)(package_name).map_err(ReceiverCallbackError::Diagnostic)
    }
}

impl AppOpsPolicyBroadcastSource for ContextPackageBroadcastSource {
    fn register_package_change_receiver(&self,
        receiver: Arc<dyn Fn(&str) -> Result<(), String> + Send + Sync>) -> Result<(), String> {
        let mut filter = native_framework::native_intent::IntentFilter::default();
        filter.add_action(ACTION_PACKAGE_ADDED);
        filter.add_action(ACTION_PACKAGE_CHANGED);
        filter.add_data_scheme("package");
        let (registered, _sticky) = self.activity_thread.register_receiver(
            Some(Box::new(AppOpsPackageReceiver(receiver))), ReceiverRegistrationSpec {
                filter,
                package_name: "android".to_owned(),
                feature_id: None,
                receiver_id: None,
                required_permission: None,
                user_id: 0,
                flags: 0,
            },
        ).map_err(|error| format!(
            "AppOpsPolicy Context.registerReceiverAsUser failed: {error}"))?;
        let registered = registered.ok_or_else(||
            "AppOpsPolicy Context omitted its registered receiver".to_owned())?;
        *self.receiver.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(registered);
        Ok(())
    }
}
