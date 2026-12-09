// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original four StatsManager pullers, sharing the initialized NMS/Preferences/Zen owners.
use super::*;
use native_framework::native_stats_manager::{PullAtomWork, ScheduleOutcome, StatsPullAtomCallback,
    StatsPullExecutor, StatsEvent};

struct NmsPullCallback(Weak<NotificationManagerServiceProduction>);
impl StatsPullAtomCallback for NmsPullCallback {
    fn on_pull_atom(&self, atom: i32, events: &mut Vec<StatsEvent>) -> binder::Result<i32> {
        let owner = self.0.upgrade().ok_or_else(|| native_binder_failure_sdk::callback_failure_to_status(
            NotificationManagerServiceProduction::uninitialized_policy_owner("NMS pull callback")))?;
        owner.pull_notification_states(atom, events)
            .map_err(native_binder_failure_sdk::callback_failure_to_status)?;
        Ok(0)
    }
}

struct BackgroundPullExecutor(HandlerExecutor);
impl StatsPullExecutor for BackgroundPullExecutor {
    fn execute(&self, work: PullAtomWork) -> ScheduleOutcome {
        // One Runnable on the existing android.bg HandlerExecutor; no provider-owned thread.
        match self.0.execute_fallible_original(move || {
            let completion = work.run();
            if completion.is_normal() { Ok(()) }
            else { Err(unsafe { CallbackFailure::from_uncaught(completion.clone_failure()) }) }
        }) {
            Ok(()) => ScheduleOutcome::Accepted,
            Err(error) => match error.uncaught() {
                Some(original) => ScheduleOutcome::Thrown(original),
                None => ScheduleOutcome::Thrown(error.into_future_completion().clone_failure()),
            },
        }
    }
}

impl NotificationManagerServiceProduction {
    pub(super) fn register_notification_preferences_pullers(self: &Arc<Self>)
        -> Result<(), CallbackFailure> {
        let callback: Arc<dyn StatsPullAtomCallback> = Arc::new(NmsPullCallback(Arc::downgrade(self)));
        *lock(&self.pull_callback) = Some(callback.clone());
        let stats = self.stats_manager.get().ok_or_else(|| Self::uninitialized_policy_owner("NMS StatsManager"))?;
        stats.set_pull_atom_callback_direct(10071, None, callback.clone()).map_err(CallbackFailure::new)?;
        stats.set_pull_atom_callback_direct(10072, None, callback.clone()).map_err(CallbackFailure::new)?;
        stats.set_pull_atom_callback_direct(10073, None, callback.clone()).map_err(CallbackFailure::new)?;
        let background = native_framework::native_background_thread::BackgroundThread::process_shared()
            .map_err(native_framework::native_handler_runtime::callback_failure_from_io)?;
        stats.set_pull_atom_callback_queued(10084, None, Arc::new(BackgroundPullExecutor(
            background.executor())), callback).map_err(CallbackFailure::new)
    }

    fn pull_notification_states(&self, atom: i32, events: &mut Vec<StatsEvent>)
        -> Result<(), CallbackFailure> {
        match atom {
            10071 => {
                let users = self.user_manager.get().and_then(Option::as_ref)
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let permission = self.permission_helper.get()
                    .ok_or_else(|| Self::uninitialized_policy_owner("NMS PermissionHelper"))?;
                let mut permissions: Vec<((i32, String), (bool, bool))> = Vec::new();
                for user in users.users().map_err(native_framework::native_binder_death::failure::status_to_callback_failure)? {
                    for (key, value) in permission.notification_permission_values(user.id)? {
                        if let Some((_, existing)) = permissions.iter_mut().find(|(stored, _)| stored == &key) {
                            *existing = value;
                        } else {
                            let hash = key.0 ^ key.1.encode_utf16().fold(0_i32, |hash, unit|
                                hash.wrapping_mul(31).wrapping_add(i32::from(unit)));
                            let index = permissions.iter().position(|(existing, _)|
                                (existing.0 ^ existing.1.encode_utf16().fold(0_i32, |hash, unit|
                                    hash.wrapping_mul(31).wrapping_add(i32::from(unit)))) > hash)
                                .unwrap_or(permissions.len());
                            permissions.insert(index, (key, value));
                        }
                    }
                }
                self.preferences.get().ok_or_else(|| Self::uninitialized_policy_owner("NMS Preferences"))?
                    .pull_package_stats(events, &mut permissions);
                Ok(())
            }
            10072 => self.preferences.get().ok_or_else(|| Self::uninitialized_policy_owner("NMS Preferences"))?
                .pull_channel_stats(events),
            10073 => self.preferences.get().ok_or_else(|| Self::uninitialized_policy_owner("NMS Preferences"))?
                .pull_group_stats(events),
            10084 => self.zen_mode.get().ok_or_else(|| Self::uninitialized_policy_owner("NMS Zen"))?
                .pull_rules(events),
            _ => Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                format!("Unknown tagId={atom}")))),
        }
    }
}
