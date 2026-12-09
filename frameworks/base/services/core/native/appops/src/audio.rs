// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 AppOps audio-restriction authority.
//!
//! `AppOpsService` mutates this state synchronously on its Binder caller thread. Only the
//! resulting mode-watcher callbacks are posted to the ActivityManager foreground-priority owner
//! Handler. This module therefore owns no Looper, executor, or thread.

use super::{lock_unpoisoned, AppOpsModeWatcherError, AppOpsModeWatchers, UID_ANY};
use crate::native_appops_state::{MODE_ALLOWED, MODE_IGNORED};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

/// `AppOpsManager.OP_VIBRATE`.
pub const OP_VIBRATE: u32 = 3;
/// `AppOpsManager.OP_PLAY_AUDIO`.
pub const OP_PLAY_AUDIO: u32 = 28;

/// `CameraDevice.AUDIO_RESTRICTION_NONE`.
pub const CAMERA_AUDIO_RESTRICTION_NONE: i32 = 0;
/// `CameraDevice.AUDIO_RESTRICTION_VIBRATION`.
pub const CAMERA_AUDIO_RESTRICTION_VIBRATION: i32 = 1;
/// `CameraDevice.AUDIO_RESTRICTION_VIBRATION_SOUND`.
pub const CAMERA_AUDIO_RESTRICTION_VIBRATION_SOUND: i32 = 3;

// API-34 AudioAttributes usages whose suppression behavior is notification, call, or alarm.
const CAMERA_MUTED_USAGES: [i32; 7] = [4, 5, 6, 7, 8, 9, 10];

#[derive(Clone, Debug, Eq, PartialEq)]
struct Restriction {
    mode: i32,
    exception_packages: BTreeSet<String>,
}

#[derive(Default)]
struct AudioRestrictionState {
    // Preserve empty per-op maps. AudioRestrictionManager creates the SparseArray entry before it
    // removes an allowed usage, and `hasActiveRestrictions()` observes that outer-map entry.
    zen: BTreeMap<u32, BTreeMap<i32, Restriction>>,
    camera: i32,
    diagnostics: Vec<AppOpsAudioRestrictionDiagnostic>,
}

/// Retained post-mutation diagnostic. AOSP ignores Handler enqueue failure at this boundary; the
/// Native owner likewise keeps the accepted state and exposes the failure for diagnosis.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AppOpsAudioRestrictionDiagnostic {
    /// A watcher notification could not be prepared after state publication.
    ModeWatcher(AppOpsModeWatcherError),
}

/// AppOps-owned Zen/camera audio restriction state.
pub struct AppOpsAudioRestrictions {
    state: Mutex<AudioRestrictionState>,
    mode_watchers: Arc<AppOpsModeWatchers>,
}

impl AppOpsAudioRestrictions {
    /// Attaches audio state to AppOps' existing mode-watcher authority. No thread is created.
    pub fn new(mode_watchers: Arc<AppOpsModeWatchers>) -> Self {
        Self {
            state: Mutex::new(AudioRestrictionState::default()),
            mode_watchers,
        }
    }

    /// Implements `AudioRestrictionManager.checkAudioOperation`.
    ///
    /// `uid` is intentionally unused by the API-34 authority. The Binder owner consults this
    /// restriction state before it enters the ordinary package-verified AppOps check.
    pub fn check_audio_restriction(
        &self,
        code: u32,
        usage: i32,
        uid: u32,
        package_name: &str,
    ) -> i32 {
        self.check_audio_restriction_nullable(code, usage, uid, Some(package_name))
    }

    /// Nullable-package form used by `checkAudioOperation` before ordinary package resolution.
    /// Java's `ArraySet<String>.contains(null)` never matches because null exception entries are
    /// discarded when the Zen restriction is installed.
    pub fn check_audio_restriction_nullable(
        &self,
        code: u32,
        usage: i32,
        _uid: u32,
        package_name: Option<&str>,
    ) -> i32 {
        let state = lock_unpoisoned(&self.state);
        if state.camera != CAMERA_AUDIO_RESTRICTION_NONE
            && (code == OP_VIBRATE
                || (code == OP_PLAY_AUDIO
                    && state.camera == CAMERA_AUDIO_RESTRICTION_VIBRATION_SOUND))
            && CAMERA_MUTED_USAGES.contains(&usage)
        {
            return MODE_IGNORED;
        }

        state
            .zen
            .get(&code)
            .and_then(|usages| usages.get(&usage))
            .filter(|restriction| {
                !package_name.map_or(false, |package_name| {
                    restriction.exception_packages.contains(package_name)
                })
            })
            .map_or(MODE_ALLOWED, |restriction| restriction.mode)
    }

    /// Implements `setAudioRestriction` after Binder permission, UID, and op verification.
    /// Null array elements are discarded and every non-null package is trimmed exactly once.
    pub fn set_zen_mode_audio_restriction(
        &self,
        code: u32,
        usage: i32,
        _verified_uid: u32,
        mode: i32,
        exception_packages: Option<&[Option<String>]>,
    ) {
        {
            let mut state = lock_unpoisoned(&self.state);
            let usages = state.zen.entry(code).or_default();
            usages.remove(&usage);
            if mode != MODE_ALLOWED {
                let exception_packages = exception_packages
                    .into_iter()
                    .flatten()
                    .filter_map(|package_name| package_name.as_ref())
                    // Java String.trim removes code units <= U+0020, not Unicode whitespace.
                    .map(|package_name| package_name.trim_matches(|c: char| c <= '\u{20}').to_owned())
                    .collect();
                usages.insert(
                    usage,
                    Restriction {
                        mode,
                        exception_packages,
                    },
                );
            }
        }
        self.notify_watchers(code);
    }

    /// Implements `setCameraAudioRestriction` after Binder permission enforcement.
    /// Java's source-retention annotation performs no runtime validation, so unknown values are
    /// retained just like AOSP.
    pub fn set_camera_audio_restriction(&self, mode: i32) {
        lock_unpoisoned(&self.state).camera = mode;
        // AppOpsService posts these as two distinct Handler messages in this exact order.
        self.notify_watchers(OP_PLAY_AUDIO);
        self.notify_watchers(OP_VIBRATE);
    }

    /// Mirrors `AudioRestrictionManager.hasActiveRestrictions`, including its observable empty
    /// per-op Zen map behavior.
    pub fn has_active_restrictions(&self) -> bool {
        let state = lock_unpoisoned(&self.state);
        !state.zen.is_empty() || state.camera != CAMERA_AUDIO_RESTRICTION_NONE
    }

    /// Drains post-publication watcher diagnostics.
    pub fn drain_diagnostics(&self) -> Vec<AppOpsAudioRestrictionDiagnostic> {
        std::mem::take(&mut lock_unpoisoned(&self.state).diagnostics)
    }

    fn notify_watchers(&self, code: u32) {
        if let Err(error) = self.mode_watchers.notify_watchers_of_change(code, UID_ANY) {
            lock_unpoisoned(&self.state)
                .diagnostics
                .push(AppOpsAudioRestrictionDiagnostic::ModeWatcher(error));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{
        AppOpsActivityManagerQueue, AppOpsModeWatcherCallback, AppOpsModeWatcherEnvironment,
        AppOpsModeWatcherRegistration, CALL_BACK_ON_SWITCHED_OP,
    };
    use crate::native_appops_state::{AppOpCatalog, MODE_DEFAULT, MODE_ERRORED};

    struct Environment;

    impl AppOpsModeWatcherEnvironment for Environment {
        fn packages_for_uid(&self, _uid: u32) -> Result<Vec<String>, String> {
            Ok(Vec::new())
        }

        fn may_read_restricted_op(&self, _calling_pid: i32, _calling_uid: u32) -> bool {
            true
        }
    }

    struct Runtime {
        queue: AppOpsActivityManagerQueue,
        restrictions: AppOpsAudioRestrictions,
        watchers: Arc<AppOpsModeWatchers>,
    }

    fn runtime() -> Runtime {
        let queue = AppOpsActivityManagerQueue::attach_current_thread(Arc::new(|| Ok(()))).unwrap();
        let catalog = AppOpCatalog::api34(MODE_DEFAULT).unwrap();
        let watchers =
            AppOpsModeWatchers::attach(queue.handle(), catalog, Arc::new(Environment)).unwrap();
        let restrictions = AppOpsAudioRestrictions::new(watchers.clone());
        Runtime {
            queue,
            restrictions,
            watchers,
        }
    }

    #[test]
    fn zen_replaces_usage_trims_exceptions_and_keeps_empty_outer_entry() {
        let runtime = runtime();
        runtime.restrictions.set_zen_mode_audio_restriction(
            OP_PLAY_AUDIO,
            5,
            10_001,
            MODE_ERRORED,
            Some(&[
                Some("  exempt.pkg \t".to_owned()),
                None,
                Some("".to_owned()),
            ]),
        );
        assert_eq!(
            runtime
                .restrictions
                .check_audio_restriction(OP_PLAY_AUDIO, 5, 10_001, "ordinary.pkg"),
            MODE_ERRORED
        );
        assert_eq!(
            runtime
                .restrictions
                .check_audio_restriction(OP_PLAY_AUDIO, 5, 10_001, "exempt.pkg"),
            MODE_ALLOWED
        );

        runtime.restrictions.set_zen_mode_audio_restriction(
            OP_PLAY_AUDIO,
            5,
            10_001,
            MODE_ALLOWED,
            None,
        );
        assert_eq!(
            runtime
                .restrictions
                .check_audio_restriction(OP_PLAY_AUDIO, 5, 10_001, "ordinary.pkg"),
            MODE_ALLOWED
        );
        assert!(runtime.restrictions.has_active_restrictions());
    }

    #[test]
    fn camera_precedes_zen_and_uses_exact_modes_and_sdk_usages() {
        let runtime = runtime();
        runtime.restrictions.set_zen_mode_audio_restriction(
            OP_VIBRATE,
            5,
            10_001,
            MODE_ERRORED,
            Some(&[Some("exempt.pkg".to_owned())]),
        );
        runtime
            .restrictions
            .set_camera_audio_restriction(CAMERA_AUDIO_RESTRICTION_VIBRATION);
        assert_eq!(
            runtime
                .restrictions
                .check_audio_restriction(OP_VIBRATE, 5, 10_001, "exempt.pkg"),
            MODE_IGNORED
        );
        assert_eq!(
            runtime
                .restrictions
                .check_audio_restriction(OP_PLAY_AUDIO, 5, 10_001, "ordinary.pkg"),
            MODE_ALLOWED
        );
        assert_eq!(
            runtime
                .restrictions
                .check_audio_restriction(OP_VIBRATE, 1, 10_001, "ordinary.pkg"),
            MODE_ALLOWED
        );

        runtime
            .restrictions
            .set_camera_audio_restriction(CAMERA_AUDIO_RESTRICTION_VIBRATION_SOUND);
        assert_eq!(
            runtime
                .restrictions
                .check_audio_restriction(OP_PLAY_AUDIO, 10, 10_001, "ordinary.pkg"),
            MODE_IGNORED
        );

        // Unknown non-zero values mute vibration but not sound in API 34.
        runtime.restrictions.set_camera_audio_restriction(2);
        assert_eq!(
            runtime
                .restrictions
                .check_audio_restriction(OP_VIBRATE, 4, 10_001, "ordinary.pkg"),
            MODE_IGNORED
        );
        assert_eq!(
            runtime
                .restrictions
                .check_audio_restriction(OP_PLAY_AUDIO, 4, 10_001, "ordinary.pkg"),
            MODE_ALLOWED
        );
    }

    #[test]
    fn mutations_post_uid_any_callbacks_on_activity_manager_owner_in_aosp_order() {
        let runtime = runtime();
        let observed = Arc::new(Mutex::new(Vec::new()));
        let sink = observed.clone();
        let callback: Arc<dyn AppOpsModeWatcherCallback> =
            Arc::new(move |op, uid, package_name: Option<&str>| {
                lock_unpoisoned(&sink).push((op, uid, package_name.map(str::to_owned)));
                Ok(())
            });
        runtime
            .watchers
            .start_watching(AppOpsModeWatcherRegistration {
                watcher_id: 1,
                requested_op: -1,
                package_name: None,
                may_watch_package: false,
                flags: CALL_BACK_ON_SWITCHED_OP,
                watched_uid: Some(10_001),
                calling_uid: 1_000,
                calling_pid: 10,
                callback: callback.clone(),
            })
            .unwrap();
        // OP_NONE does not add an op index. Register the same Binder callback for each audio op.
        for code in [OP_PLAY_AUDIO, OP_VIBRATE] {
            runtime
                .watchers
                .start_watching(AppOpsModeWatcherRegistration {
                    watcher_id: 1,
                    requested_op: code as i32,
                    package_name: None,
                    may_watch_package: false,
                    flags: CALL_BACK_ON_SWITCHED_OP,
                    watched_uid: Some(10_001),
                    calling_uid: 1_000,
                    calling_pid: 10,
                    callback: callback.clone(),
                })
                .unwrap();
        }

        runtime
            .restrictions
            .set_camera_audio_restriction(CAMERA_AUDIO_RESTRICTION_VIBRATION_SOUND);
        assert!(lock_unpoisoned(&observed).is_empty());
        runtime.queue.dispatch_ready().unwrap();
        assert_eq!(
            *lock_unpoisoned(&observed),
            vec![(OP_PLAY_AUDIO, UID_ANY, None), (OP_VIBRATE, UID_ANY, None),]
        );
    }
}
