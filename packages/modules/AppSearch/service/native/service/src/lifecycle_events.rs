// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Service receivers and user unlocking/stopping. Context's actual
//! LoadedApk/AMS dispatcher owns registrations; there is no local event bus.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::{
    environment::{appsearch_directory, operation_error},
    manager_service::{log_exception, AppSearchManagerService},
    storage_augmenter::AppSearchStorageStatsAugmenter,
};
use native_framework::{
    native_activity_thread_runtime::{
        platform_receiver_in_context, BroadcastDelivery, BroadcastPendingResult,
        NativeBroadcastReceiver, NativeBroadcastReceiverObject, ReceiverCallbackError,
        ReceiverRegistrationSpec,
    },
    native_array_set::StringSet,
    native_intent::IntentFilter,
};
use native_handler_runtime::CallbackFailure;
use native_storage_stats_local::StorageStatsManagerLocal;
use std::sync::Arc;
type Result<T> = std::result::Result<T, CallbackFailure>;
/// Original StorageStatsLookup owner/value for the selected AppSearch path.
pub type StorageStatsLookup =
    Arc<dyn Fn() -> Option<Arc<dyn StorageStatsManagerLocal>> + Send + Sync>;
const TAG: &str = "AppSearchManagerService";
const USER_REMOVED: &str = "android.intent.action.USER_REMOVED";
const PACKAGE_REMOVED: &str = "android.intent.action.PACKAGE_FULLY_REMOVED";
const DATA_CLEARED: &str = "android.intent.action.PACKAGE_DATA_CLEARED";
fn log(priority: i32, message: &str) -> Result<()> {
    crate::config::log(priority, TAG, message)
}
impl AppSearchManagerService {
    /// Original on start operation on this owner's actual fields/objects.
    pub fn on_start(self: &Arc<Self>, storage_stats: &StorageStatsLookup) -> Result<()> {
        self.publish_and_initialize_fields()?;
        let mut user = IntentFilter::default();
        user.add_action(USER_REMOVED);
        self.register_receiver(
            "com.android.server.appsearch.AppSearchManagerService$UserActionReceiver",
            Box::new(UserActionReceiver(self.clone())),
            user,
        )?;
        let mut package = IntentFilter::default();
        package.add_action(PACKAGE_REMOVED);
        package.add_action(DATA_CLEARED);
        package.add_data_scheme("package");
        package.priority = 1000;
        self.register_receiver(
            "com.android.server.appsearch.AppSearchManagerService$PackageChangedReceiver",
            Box::new(PackageChangedReceiver(self.clone())),
            package,
        )?;
        // Original getManager is evaluated HERE, after both registrations.
        // Null lookup throws at this dereference, without undoing publication,
        // PM/helper/instance assignments or already escaped receiver roots.
        storage_stats()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .register_storage_stats_augmenter(
                Arc::new(AppSearchStorageStatsAugmenter(self.clone())),
                Some(TAG.to_utf16_vec()),
            )
    }
    fn register_receiver(
        &self,
        class: &str,
        callback: Box<dyn NativeBroadcastReceiver>,
        filter: IntentFilter,
    ) -> Result<()> {
        let object = NativeBroadcastReceiverObject::new_with_class(class, callback);
        let receiver = platform_receiver_in_context(&self.context, &object, None)?;
        receiver
            .register_filter(ReceiverRegistrationSpec {
                filter,
                package_name: self.context.package_name(),
                feature_id: self.context.attribution_tag().map(str::to_owned),
                receiver_id: Some(format!("{class}@{}", object.identity_hash_code())),
                required_permission: None,
                user_id: -1,
                flags: 0,
            })
            .map_err(|error| error.into_callback_failure())?;
        // Context/LoadedApk and AMS own the committed dispatcher. No handle
        // Drop unregisters it, invents readiness or forgets a partial commit.
        Ok(())
    }
    /// Original on user unlocking operation on this owner's actual fields/objects.
    pub fn on_user_unlocking(self: &Arc<Self>, user: i32, target_text: String) -> Result<()> {
        self.helper()?.set_user_is_locked(user, false);
        let service = self.clone();
        self.executors
            .user_executor(user)?
            .execute(Box::new(move || {
                let body = (|| {
                    if appsearch_directory(user)?
                        .exists()
                        .map_err(|error| operation_error(error.into()))?
                    {
                        let context = service.context.create_context_as_user(user, 0)?;
                        let instance = service.instances()?.get_or_create(
                            context.clone(),
                            user,
                            service.config.clone(),
                        )?;
                        let manager = context
                            .package_manager()
                            .map_err(native_binder_failure_sdk::status_to_callback_failure)?
                            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                        let packages = manager
                            .installed_packages_as_user(0, user)
                            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                        let mut keep = StringSet::new();
                        for package in packages {
                            keep.add(package.packageName);
                        }
                        keep.add("VS#Pkg".to_owned());
                        instance
                            .backend
                            .prune_package_data(&keep)
                            .map_err(|error| error.failure())?;
                    }
                    Ok(())
                })();
                match body {
                    Ok(()) => Ok(()),
                    Err(error) => log_exception(
                        6,
                        &format!("Unable to prune packages for {target_text}"),
                        &error,
                    ),
                }
            }))
    }
    /// Original on user stopping operation on this owner's actual fields/objects.
    pub fn on_user_stopping(&self, user: i32) -> Result<()> {
        log(
            4,
            &format!("Shutting down AppSearch for user UserHandle{{{user}}}"),
        )?;
        let body = (|| {
            self.helper()?.set_user_is_locked(user, true);
            self.executors.remove_user(user)?;
            self.instances()?.close_and_remove(user)?;
            log(
                4,
                &format!("Removed AppSearchImpl instance for: UserHandle{{{user}}}"),
            )
        })();
        match body {
            Ok(()) => Ok(()),
            Err(error) => log_exception(
                6,
                &format!("Unable to remove data for: UserHandle{{{user}}}"),
                &error,
            ),
        }
    }
    fn handle_package_removed(self: &Arc<Self>, package: String, uid: i32) -> Result<()> {
        let user = uid / 100_000;
        if self.helper()?.is_user_locked(user)? {
            return Ok(());
        }
        if appsearch_directory(user)?
            .exists()
            .map_err(|error| operation_error(error.into()))?
        {
            let service = self.clone();
            self.executors
                .user_executor(user)?
                .execute(Box::new(move || {
                    let body = (|| {
                        let context = service.context.create_context_as_user(user, 0)?;
                        let instance = service.instances()?.get_or_create(
                            context,
                            user,
                            service.config.clone(),
                        )?;
                        instance
                            .backend
                            .clear_package_data(&package)
                            .map_err(|error| error.failure())?;
                        instance
                            .backend
                            .dispatch_change_notifications()
                            .map_err(|error| error.failure())?;
                        instance.logger.remove_cached_uid(&package);
                        Ok(())
                    })();
                    match body {
                        Ok(()) => Ok(()),
                        Err(error) => log_exception(
                            6,
                            &format!("Unable to remove data for package: {package}"),
                            &error,
                        ),
                    }
                }))?;
        }
        Ok(())
    }
}
struct UserActionReceiver(Arc<AppSearchManagerService>);
impl NativeBroadcastReceiver for UserActionReceiver {
    fn on_receive(
        &mut self,
        delivery: &BroadcastDelivery,
        _pending: &mut BroadcastPendingResult,
    ) -> std::result::Result<(), ReceiverCallbackError> {
        let intent = &delivery.intent;
        let result = if intent.action.as_deref() == Some(USER_REMOVED) {
            match intent.extra_user.flatten() {
                Some(user) => self.0.on_user_stopping(user),
                None => log(
                    6,
                    &format!("Extra android.intent.extra.USER is missing in the intent: {intent}"),
                ),
            }
        } else {
            log(6, &format!("Received unknown intent: {intent}"))
        };
        result.map_err(ReceiverCallbackError::from)
    }
}
struct PackageChangedReceiver(Arc<AppSearchManagerService>);
impl NativeBroadcastReceiver for PackageChangedReceiver {
    fn on_receive(
        &mut self,
        delivery: &BroadcastDelivery,
        _pending: &mut BroadcastPendingResult,
    ) -> std::result::Result<(), ReceiverCallbackError> {
        let intent = &delivery.intent;
        let result = (|| {
            let Some(action) = intent.action.as_deref() else { return Ok(()); };
            if action != PACKAGE_REMOVED && action != DATA_CLEARED {
                return log(6, &format!("Received unknown intent: {intent}"));
            }
            if intent.data_uri.is_none() && !intent.data.has_uri {
                return log(6, &format!("Data is missing in the intent: {intent}"));
            }
            let Some(package) = intent.matching_data().scheme_specific_part else {
                return log(6, &format!("Package name is missing in the intent: {intent}"));
            };
            let uid = intent.extra_uid.unwrap_or(-1);
            if uid == -1 {
                return log(6, &format!("uid is missing in the intent: {intent}"));
            }
            self.0.handle_package_removed(package, uid)
        })();
        result.map_err(ReceiverCallbackError::from)
    }
}
