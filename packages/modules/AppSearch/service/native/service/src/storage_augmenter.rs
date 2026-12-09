// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original AppSearchStorageStatsAugmenter. Each same PackageStats dataSize
//! field commits in place; catch never rolls back earlier package additions.
use crate::manager_service::{log_exception, AppSearchManagerService};
use native_framework::{
    native_context_impl::NativeContextPackageManager, native_package_stats::PackageStats,
};
use native_handler_runtime::CallbackFailure;
use native_storage_stats_local::StorageStatsAugmenter;
use std::sync::Arc;
type Result<T> = std::result::Result<T, CallbackFailure>;

/// Original AppSearchStorageStatsAugmenter owner/value for the selected AppSearch path.
pub(crate) struct AppSearchStorageStatsAugmenter(pub(crate) Arc<AppSearchManagerService>);
impl AppSearchManagerService {
    /// Original package manager operation on this owner's actual fields/objects.
    pub(crate) fn package_manager(&self) -> Result<NativeContextPackageManager> {
        self.original_package_manager()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
}
impl StorageStatsAugmenter for AppSearchStorageStatsAugmenter {
    fn augment_package(
        &self,
        stats: &mut PackageStats,
        package: &[u16],
        user: i32,
        _can_access_all: bool,
    ) -> Result<()> {
        // The reference contracts represent the original requireNonNull calls
        // before try. Real package names come from Android's PM, not a guessed
        // namespace or a cache synthesized from service absence.
        let package = native_framework::native_app_search_manager::model::proto_text(package);
        let body = (|| {
            self.0.helper()?.verify_user_unlocked(user)?;
            let instances = self.0.instances()?;
            let size = match instances.get_or_null(user) {
                None => {
                    let context = self.0.context.create_context_as_user(user, 0)?;
                    instances
                        .get_or_create_storage(context, user)?
                        .size_for_package(&package)
                }
                Some(instance) => instance
                    .backend
                    .storage_size_for_package(&package)
                    .map_err(|error| error.failure())?,
            };
            stats.data_size = stats.data_size.wrapping_add(size);
            Ok(())
        })();
        match body { Ok(()) => Ok(()), Err(error) => log_exception(6,
            &format!("Unable to augment storage stats for UserHandle{{{user}}} packageName {package}"), &error) }
    }
    fn augment_uid(&self, stats: &mut PackageStats, uid: i32, _can_access_all: bool) -> Result<()> {
        let user = uid / 100_000;
        let body = (|| {
            self.0.helper()?.verify_user_unlocked(user)?;
            let packages = self
                .0
                .package_manager()?
                .packages_for_uid(uid)
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            let Some(packages) = packages else { return Ok(()); };
            let instances = self.0.instances()?;
            match instances.get_or_null(user) {
                None => {
                    let context = self.0.context.create_context_as_user(user, 0)?;
                    let storage = instances.get_or_create_storage(context, user)?;
                    for package in packages {
                        stats.data_size = stats
                            .data_size
                            .wrapping_add(storage.size_for_package(&package));
                    }
                }
                Some(instance) => {
                    for package in packages {
                        let size = instance
                            .backend
                            .storage_size_for_package(&package)
                            .map_err(|error| error.failure())?;
                        stats.data_size = stats.data_size.wrapping_add(size);
                    }
                }
            }
            Ok(())
        })();
        match body {
            Ok(()) => Ok(()),
            Err(error) => log_exception(
                6,
                &format!("Unable to augment storage stats for uid {uid}"),
                &error,
            ),
        }
    }
    fn augment_user(&self, stats: &mut PackageStats, user: i32) -> Result<()> {
        let body = (|| {
            self.0.helper()?.verify_user_unlocked(user)?;
            let instances = self.0.instances()?;
            match instances.get_or_null(user) {
                None => {
                    let context = self.0.context.create_context_as_user(user, 0)?;
                    let size = instances.get_or_create_storage(context, user)?.total_size();
                    stats.data_size = stats.data_size.wrapping_add(size);
                }
                Some(instance) => {
                    let packages = self
                        .0
                        .package_manager()?
                        .installed_packages_as_user(0, user)
                        .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                    for package in packages {
                        let size = instance
                            .backend
                            .storage_size_for_package(&package.packageName)
                            .map_err(|error| error.failure())?;
                        stats.data_size = stats.data_size.wrapping_add(size);
                    }
                }
            }
            Ok(())
        })();
        match body {
            Ok(()) => Ok(()),
            Err(error) => log_exception(
                6,
                &format!("Unable to augment storage stats for UserHandle{{{user}}}"),
                &error,
            ),
        }
    }
}
