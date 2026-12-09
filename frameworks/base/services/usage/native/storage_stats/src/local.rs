// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original services.jar StorageStatsManagerLocal typed contract. No state,
//! registry, new C table, or installed artifact is supplied by this facet crate.
use native_framework::native_package_stats::PackageStats;
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;
/// Same registered augmenter object; all three mutations use the caller's
/// actual PackageStats, not copied/erased fields or a package-size-only DTO.
pub trait StorageStatsAugmenter: Send + Sync {
    /// Original per-package/per-user augmentation and permission argument.
    fn augment_package(&self, stats: &mut PackageStats, package: &[u16], user: i32,
        can_access_all: bool) -> Result<(), CallbackFailure>;
    /// Original per-UID augmentation and permission argument.
    fn augment_uid(&self, stats: &mut PackageStats, uid: i32, can_access_all: bool)
        -> Result<(), CallbackFailure>;
    /// Original per-user augmentation.
    fn augment_user(&self, stats: &mut PackageStats, user: i32) -> Result<(), CallbackFailure>;
}
/// Original LocalService method at the actual AppSearch onStart lookup point.
pub trait StorageStatsManagerLocal: Send + Sync {
    /// Append the actual Pair(tag,augmenter), retaining its object identity.
    /// @NonNull annotations did not perform a runtime tag check; null is preserved.
    fn register_storage_stats_augmenter(&self, augmenter: Arc<dyn StorageStatsAugmenter>,
        tag: Option<Vec<u16>>) -> Result<(), CallbackFailure>;
}
