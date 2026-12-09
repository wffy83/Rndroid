// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Activity's reference to the original Application object, including its derived image.
use native_handler_runtime::CallbackFailure;
use std::{any::Any, sync::Arc};

/// Activity.mMainThread is the original attached ActivityThread, not a new Handler or
/// an APP callback port. Its LoadedApk projections retain the allocating owner's same
/// object; only that owner interprets the projection when invoking its image factory.
pub trait ActivityMainThread {
    /// Borrow the already-created mAppThread Binder of this original ActivityThread.
    fn application_thread(&self) -> binder::SpIBinder;

    /// Original peekPackageInfo(package, true), without creating a LoadedApk, querying
    /// PackageManager, or substituting the bound package when the cache entry is absent.
    fn peek_code_package(&self, package: &str)
        -> Result<Option<Arc<dyn Any + Send + Sync>>, CallbackFailure>;

    /// Original getSystemContext().mPackageInfo for Instrumentation's cache-miss path.
    /// This is the real framework package, not a normal application Context fallback.
    fn system_code_package(&self) -> Result<Arc<dyn Any + Send + Sync>, CallbackFailure>;

    /// Original ActivityThread.getActivity reads its same main-owned mActivities record.
    /// Returned references retain that record's actual component/code, not just its base.
    fn activity(&self, token: Option<&binder::SpIBinder>)
        -> Option<native_application_abi::Reference>;

    /// Original ActivityClientRecord.mTaskFragmentToken, without creating a record.
    fn activity_task_fragment_token(&self, token: Option<&binder::SpIBinder>)
        -> Option<binder::SpIBinder>;

    /// Original ActivityThread.scheduleRelaunchActivity on the same main H.
    fn schedule_relaunch_activity(&self, token: Option<&binder::SpIBinder>)
        -> Result<(), CallbackFailure>;
}
