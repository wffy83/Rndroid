// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original AppStateTracker listener methods on its owning Handler.
use native_handler_runtime::CallbackFailure;

/// The three Job-facing methods of `AppStateTrackerImpl.Listener`.
///
/// AppStateTracker calls these from its existing Handler after checking `mStarted`.
/// The Job consumer owns its own lock and restriction updates.
pub trait JobListener: Send + Sync {
    /// Re-evaluates all tracked jobs after a global restriction change.
    fn update_all_jobs(&self) -> Result<(), CallbackFailure>;
    /// Re-evaluates all jobs for one UID after its active state changes.
    fn update_jobs_for_uid(&self, uid: i32, is_active: bool) -> Result<(), CallbackFailure>;
    /// Delivers the original nullable AppOps package and updates its UID's jobs.
    fn update_jobs_for_uid_package(&self, uid: i32, package: Option<&str>, is_active: bool)
        -> Result<(), CallbackFailure>;
}

/// Original Alarm consumer methods of AppStateTracker.Listener. Job-only methods remain
/// inherited no-ops for this Alarm listener.
pub trait AlarmListener: Send + Sync {
    /// Re-evaluates every alarm's battery-saver policy.
    fn update_all_alarms(&self) -> Result<(), CallbackFailure>;
    /// Re-evaluates one UID's alarm policies.
    fn update_alarms_for_uid(&self, uid: i32) -> Result<(), CallbackFailure>;
    /// Delivers unrestricted alarms held for all UIDs.
    fn unblock_all_unrestricted_alarms(&self) -> Result<(), CallbackFailure>;
    /// Delivers unrestricted alarms held for one UID.
    fn unblock_alarms_for_uid(&self, uid: i32) -> Result<(), CallbackFailure>;
    /// Delivers unrestricted alarms held for the actual nullable package payload.
    fn unblock_alarms_for_uid_package(&self, uid: i32, package: Option<&str>)
        -> Result<(), CallbackFailure>;
    /// Removes alarms after the raw UID disabled callback.
    fn remove_alarms_for_uid(&self, uid: i32) -> Result<(), CallbackFailure>;
    /// Handles the unmodified raw UID cached-state callback.
    fn handle_uid_cached_changed(&self, uid: i32, cached: bool) -> Result<(), CallbackFailure>;
}

/// Native form of `AppStateTracker.BackgroundRestrictedAppListener`.
pub trait BackgroundRestrictedAppListener: Send + Sync {
    /// Receives one Handler-delivered background-restriction transition.
    fn update_background_restricted_for_uid_package(
        &self,
        uid: i32,
        package_name: Option<&str>,
        restricted: bool,
    ) -> Result<(), CallbackFailure>;
}
