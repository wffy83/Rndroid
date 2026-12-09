// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AppOps global and per-user restriction-token authority.
//!
//! This mechanically models Android 14's `AppOpsRestrictionsImpl` and the service's bypass loop.
//! Binder backends own permission enforcement, USER_ALL expansion, token death registration, and
//! suspended-package lookup. Changed restrictions reuse the real mode-watcher ActivityManager owner queue.

use super::{
    lock_unpoisoned, AppOpsActivityManagerQueueError,
    AppOpsActivityManagerQueueHandle, AppOpsModeWatcherError, AppOpsModeWatchers, UID_ANY,
};
use crate::native_appops_state::{AppOpCatalog, AppOpsStateError};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::{Arc, Mutex};

/// Package traits consulted for operation-specific user-restriction bypass.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct AppOpsRestrictionBypass {
    /// Package resolves to the system UID.
    pub system_uid: bool,
    /// Package is privileged.
    pub privileged: bool,
    /// Package is exempt from record-audio user restrictions.
    pub record_audio_restriction_except: bool,
}

/// Immutable package/attribution exclusion list. An empty tag set is a wildcard for that package.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct AppOpsPackageTags {
    packages: BTreeMap<String, BTreeSet<Option<String>>>,
}

impl AppOpsPackageTags {
    /// Creates an exclusion list from package names and exact optional attribution tags.
    pub fn new(packages: BTreeMap<String, BTreeSet<Option<String>>>) -> Self {
        Self { packages }
    }

    /// Creates a package wildcard matching every attribution tag.
    pub fn wildcard(package_name: impl Into<String>) -> Self {
        Self {
            packages: BTreeMap::from([(package_name.into(), BTreeSet::new())]),
        }
    }

    /// Whether no package is listed.
    pub fn is_empty(&self) -> bool {
        self.packages.is_empty()
    }

    /// Whether the package is listed, independent of attribution tag.
    pub fn includes(&self, package_name: &str) -> bool {
        self.packages.contains_key(package_name)
    }

    /// Whether the package/tag pair is exact-listed or covered by a package wildcard.
    pub fn contains(&self, package_name: &str, attribution_tag: Option<&str>) -> bool {
        let Some(tags) = self.packages.get(package_name) else {
            return false;
        };
        tags.is_empty() || tags.contains(&attribution_tag.map(str::to_owned))
    }
}

/// Invalid restriction operation or watcher integration.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AppOpsRestrictionError {
    /// API-34 catalog validation failed.
    State(AppOpsStateError),
}

impl fmt::Display for AppOpsRestrictionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::State(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for AppOpsRestrictionError {}

/// Retained non-fatal watcher diagnostic after a restriction state change.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AppOpsRestrictionDiagnostic {
    /// A watcher notification could not be prepared.
    ModeWatcher(AppOpsModeWatcherError),
    /// The ActivityManager owner queue rejected a started-op pause/resume event.
    StartedOperationQueue(AppOpsActivityManagerQueueError),
}

#[derive(Default)]
struct RestrictionState {
    global: BTreeMap<u64, BTreeSet<u32>>,
    user: BTreeMap<u64, BTreeMap<i32, BTreeSet<u32>>>,
    exclusions: BTreeMap<u64, BTreeMap<i32, AppOpsPackageTags>>,
    diagnostics: Vec<AppOpsRestrictionDiagnostic>,
}

/// AppOps restriction state keyed by stable Binder token IDs.
pub struct AppOpsRestrictionAuthority {
    state: Mutex<RestrictionState>,
    catalog: AppOpCatalog,
    mode_watchers: Option<Arc<AppOpsModeWatchers>>,
    started_operation_queue: Mutex<Option<AppOpsActivityManagerQueueHandle>>,
    transaction_gate: Mutex<Option<Arc<native_monitor_client::Monitor>>>,
}

impl AppOpsRestrictionAuthority {
    /// Creates a restriction authority; watcher notifications are omitted until a Native host
    /// supplies the owner-local mode watcher registry.
    pub fn new(catalog: AppOpCatalog) -> Self {
        Self {
            state: Mutex::new(RestrictionState::default()),
            catalog,
            mode_watchers: None,
            started_operation_queue: Mutex::new(None),
            transaction_gate: Mutex::new(None),
        }
    }

    /// Creates a restriction authority connected to the ActivityManager owner watcher path.
    pub fn new_with_mode_watchers(
        catalog: AppOpCatalog,
        mode_watchers: Arc<AppOpsModeWatchers>,
    ) -> Self {
        Self {
            state: Mutex::new(RestrictionState::default()),
            catalog,
            mode_watchers: Some(mode_watchers),
            started_operation_queue: Mutex::new(None),
            transaction_gate: Mutex::new(None),
        }
    }

    pub(crate) fn bind_started_operation_queue(
        &self,
        activity_manager_queue: AppOpsActivityManagerQueueHandle,
    ) -> Result<(), &'static str> {
        let mut slot = lock_unpoisoned(&self.started_operation_queue);
        if slot.is_some() {
            return Err("AppOps restriction started-operation queue is already bound");
        }
        *slot = Some(activity_manager_queue);
        Ok(())
    }

    pub(crate) fn bind_transaction_gate(
        &self,
        transaction_gate: Arc<native_monitor_client::Monitor>,
    ) -> Result<(), &'static str> {
        let mut slot = lock_unpoisoned(&self.transaction_gate);
        if slot.is_some() {
            return Err("AppOps restriction transaction gate is already bound");
        }
        if let Some(watchers) = &self.mode_watchers {
            watchers.bind_service_monitor(transaction_gate.clone());
        }
        *slot = Some(transaction_gate);
        Ok(())
    }

    /// Expands UserManager's enabled restriction keys through the exact API-34 AppOps catalog.
    /// The result is numeric-code ordered, matching `setUserRestrictions`' `_NUM_OP` loop.
    pub fn user_restriction_plan(
        &self,
        enabled_restrictions: &BTreeSet<String>,
    ) -> Vec<(u32, bool)> {
        self.catalog
            .user_restriction_operations()
            .iter()
            .map(|(code, restriction)| (*code, enabled_restrictions.contains(*restriction)))
            .collect()
    }

    /// Adds or removes one global restriction and posts an op-watcher notification on change.
    pub fn set_global_restriction(
        &self,
        token_id: u64,
        code: u32,
        restricted: bool,
    ) -> Result<bool, AppOpsRestrictionError> {
        // AppOpsManagerInternalImpl owns the outer monitor; the original restrictions
        // object's SparseBooleanArray accepts every int key, unlike public Binder APIs.
        let changed = {
            let mut state = lock_unpoisoned(&self.state);
            if restricted {
                state.global.entry(token_id).or_default().insert(code)
            } else {
                let Some(codes) = state.global.get_mut(&token_id) else {
                    return Ok(false);
                };
                let changed = codes.remove(&code);
                if codes.is_empty() {
                    state.global.remove(&token_id);
                }
                changed
            }
        };
        if changed {
            self.notify_watchers(code);
            self.notify_started_operations(code, restricted, -1);
        }
        Ok(changed)
    }

    /// Adds/removes one per-user restriction for each already-resolved user. The exclusions are
    /// token/user-wide, not per operation, matching `AppOpsRestrictionsImpl`.
    pub fn set_user_restriction(
        &self,
        token_id: u64,
        user_ids: &[i32],
        code: u32,
        restricted: bool,
        exclusions: Option<AppOpsPackageTags>,
    ) -> Result<bool, AppOpsRestrictionError> {
        let transaction_gate = lock_unpoisoned(&self.transaction_gate).clone();
        let _transaction = transaction_gate.as_ref().map(|gate| gate.enter());
        self.catalog
            .public_name(code)
            .map_err(AppOpsRestrictionError::State)?;
        let mut changed = false;
        {
            let mut state = lock_unpoisoned(&self.state);
            for user_id in user_ids {
                if restricted {
                    changed |= state
                        .user
                        .entry(token_id)
                        .or_default()
                        .entry(*user_id)
                        .or_default()
                        .insert(code);
                } else if let Some(users) = state.user.get_mut(&token_id) {
                    if let Some(codes) = users.get_mut(user_id) {
                        changed |= codes.remove(&code);
                        if codes.is_empty() {
                            users.remove(user_id);
                        }
                    }
                    if users.is_empty() {
                        state.user.remove(&token_id);
                    }
                }

                let adding_exclusions = exclusions
                    .as_ref()
                    .map_or(false, |exclusions| !exclusions.is_empty());
                if adding_exclusions {
                    state
                        .exclusions
                        .entry(token_id)
                        .or_default()
                        .insert(*user_id, exclusions.clone().unwrap());
                    // Java's `putUserRestrictionExclusions` reports true for every nonempty put,
                    // even when the immutable value is equal.
                    changed = true;
                } else if let Some(users) = state.exclusions.get_mut(&token_id) {
                    changed |= users.remove(user_id).is_some();
                    if users.is_empty() {
                        state.exclusions.remove(&token_id);
                    }
                }
            }
        }
        if changed {
            self.notify_watchers(code);
            for user_id in user_ids {
                self.notify_started_operations(code, restricted, *user_id);
            }
        }
        Ok(changed)
    }

    /// Clears one global token after Binder death. Android 14 does not emit a watcher callback on
    /// this particular death path.
    pub fn clear_global_token(&self, token_id: u64) -> bool {
        // Also called by ClientGlobalRestrictionState.binderDied without the service monitor.
        lock_unpoisoned(&self.state)
            .global
            .remove(&token_id)
            .is_some()
    }

    /// Whether one stable Binder identity owns any global restriction.
    pub fn has_global_restrictions(&self, token_id: u64) -> bool {
        lock_unpoisoned(&self.state)
            .global
            .get(&token_id)
            .map_or(false, |codes| !codes.is_empty())
    }

    /// Clears one user token and posts one notification per formerly restricted operation.
    pub fn clear_user_token(&self, token_id: u64) -> bool {
        let transaction_gate = lock_unpoisoned(&self.transaction_gate).clone();
        let _transaction = transaction_gate.as_ref().map(|gate| gate.enter());
        let (changed, codes) = {
            let mut state = lock_unpoisoned(&self.state);
            let codes = state
                .user
                .get(&token_id)
                .into_iter()
                .flat_map(BTreeMap::values)
                .flatten()
                .copied()
                .collect::<BTreeSet<_>>();
            let changed = state.user.remove(&token_id).is_some()
                | state.exclusions.remove(&token_id).is_some();
            (changed, codes)
        };
        for code in codes {
            self.notify_watchers(code);
        }
        changed
    }

    /// Clears one user from a token without a watcher callback, matching user removal.
    pub fn clear_user_for_token(&self, token_id: u64, user_id: i32) -> bool {
        let transaction_gate = lock_unpoisoned(&self.transaction_gate).clone();
        let _transaction = transaction_gate.as_ref().map(|gate| gate.enter());
        let mut state = lock_unpoisoned(&self.state);
        let mut changed = false;
        if let Some(users) = state.user.get_mut(&token_id) {
            changed |= users.remove(&user_id).is_some();
            if users.is_empty() {
                state.user.remove(&token_id);
            }
        }
        if let Some(users) = state.exclusions.get_mut(&token_id) {
            changed |= users.remove(&user_id).is_some();
            if users.is_empty() {
                state.exclusions.remove(&token_id);
            }
        }
        changed
    }

    /// Whether the token currently has any restricted operation. Exclusions deliberately do not
    /// count, matching `ClientUserRestrictionState.isDefault()` in Android 14.
    pub fn has_user_restrictions(&self, token_id: u64) -> bool {
        lock_unpoisoned(&self.state).user.contains_key(&token_id)
    }

    /// Whether either restrictions or exclusion storage still references this token. Android's
    /// exclusion map can outlive an unlinked default client state, so Binder identity must remain
    /// stable if that same token is used again.
    pub fn has_user_restriction_storage(&self, token_id: u64) -> bool {
        let state = lock_unpoisoned(&self.state);
        state.user.contains_key(&token_id) || state.exclusions.contains_key(&token_id)
    }

    /// Whether any token restricts this operation after package/tag exclusions and the exact
    /// API-34 package bypass metadata are applied. Global restrictions are never bypassed.
    pub fn is_restricted(
        &self,
        uid: u32,
        code: u32,
        package_name: &str,
        attribution_tag: Option<&str>,
        app_bypass: Option<AppOpsRestrictionBypass>,
        is_check_operation: bool,
    ) -> Result<bool, AppOpsRestrictionError> {
        let transaction_gate = lock_unpoisoned(&self.transaction_gate).clone();
        let _transaction = transaction_gate.as_ref().map(|gate| gate.enter());
        self.is_restricted_ungated(
            uid,
            code,
            package_name,
            attribution_tag,
            app_bypass,
            is_check_operation,
        )
    }

    pub(crate) fn is_restricted_ungated(
        &self,
        uid: u32,
        code: u32,
        package_name: &str,
        attribution_tag: Option<&str>,
        app_bypass: Option<AppOpsRestrictionBypass>,
        is_check_operation: bool,
    ) -> Result<bool, AppOpsRestrictionError> {
        let op_bypass = self
            .catalog
            .restriction_bypass(code)
            .map_err(AppOpsRestrictionError::State)?;
        let state = lock_unpoisoned(&self.state);
        if state.global.values().any(|codes| codes.contains(&code)) {
            return Ok(true);
        }
        let user_id = (uid / crate::native_appops_state::PER_USER_RANGE) as i32;
        for (token_id, users) in &state.user {
            let restricted = users
                .get(&user_id)
                .map_or(false, |codes| codes.contains(&code));
            if !restricted {
                continue;
            }
            let excluded = state
                .exclusions
                .get(token_id)
                .and_then(|users| users.get(&user_id))
                .map_or(false, |exclusions| {
                    if is_check_operation {
                        exclusions.includes(package_name)
                    } else {
                        exclusions.contains(package_name, attribution_tag)
                    }
                });
            if excluded {
                continue;
            }
            if let (Some(op_bypass), Some(app_bypass)) = (op_bypass, app_bypass) {
                if (op_bypass.system_uid && app_bypass.system_uid)
                    || (op_bypass.privileged && app_bypass.privileged)
                    || (op_bypass.record_audio_restriction_except
                        && app_bypass.record_audio_restriction_except)
                {
                    return Ok(false);
                }
            }
            return Ok(true);
        }
        Ok(false)
    }

    /// Number of matching user plus global restriction tokens, before package bypass.
    pub fn restriction_count(
        &self,
        user_id: u32,
        code: u32,
        package_name: &str,
        attribution_tag: Option<&str>,
    ) -> Result<usize, AppOpsRestrictionError> {
        let transaction_gate = lock_unpoisoned(&self.transaction_gate).clone();
        let _transaction = transaction_gate.as_ref().map(|gate| gate.enter());
        self.catalog
            .public_name(code)
            .map_err(AppOpsRestrictionError::State)?;
        let user_id = user_id as i32;
        let state = lock_unpoisoned(&self.state);
        let user_count = state
            .user
            .iter()
            .filter(|(token_id, users)| {
                users
                    .get(&user_id)
                    .map_or(false, |codes| codes.contains(&code))
                    && !state
                        .exclusions
                        .get(token_id)
                        .and_then(|users| users.get(&user_id))
                        .map_or(false, |exclusions| {
                            exclusions.contains(package_name, attribution_tag)
                        })
            })
            .count();
        let global_count = state
            .global
            .values()
            .filter(|codes| codes.contains(&code))
            .count();
        Ok(user_count + global_count)
    }

    /// Drains non-fatal watcher diagnostics.
    pub fn drain_diagnostics(&self) -> Vec<AppOpsRestrictionDiagnostic> {
        std::mem::take(&mut lock_unpoisoned(&self.state).diagnostics)
    }

    fn notify_watchers(&self, code: u32) {
        let Some(watchers) = &self.mode_watchers else {
            return;
        };
        if let Err(error) = watchers.notify_watchers_of_change(code, UID_ANY) {
            lock_unpoisoned(&self.state)
                .diagnostics
                .push(AppOpsRestrictionDiagnostic::ModeWatcher(error));
        }
    }

    fn notify_started_operations(&self, code: u32, restricted: bool, user_id: i32) {
        let queue = lock_unpoisoned(&self.started_operation_queue).clone();
        let Some(queue) = queue else {
            return;
        };
        if let Err(error) = queue.enqueue_started_op_mode_for_user(code, restricted, user_id) {
            lock_unpoisoned(&self.state)
                .diagnostics
                .push(AppOpsRestrictionDiagnostic::StartedOperationQueue(error));
        }
    }
}

/// Whether a suspended package is denied for the API-34 suspend-sensitive operations.
pub fn is_restricted_due_to_suspend(code: u32, package_suspended: bool) -> bool {
    package_suspended && matches!(code, 3 | 26 | 27 | 28)
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{
        AppOpsActivityManagerQueue, AppOpsModeWatcherCallback, AppOpsModeWatcherEnvironment,
        AppOpsModeWatcherRegistration,
    };
    use crate::native_appops_state::MODE_DEFAULT;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn catalog() -> AppOpCatalog {
        AppOpCatalog::api34(MODE_DEFAULT).unwrap()
    }

    #[test]
    fn global_and_user_tokens_preserve_independent_reference_counts() {
        let authority = AppOpsRestrictionAuthority::new(catalog());
        assert!(authority.set_global_restriction(1, 26, true).unwrap());
        assert!(authority.set_global_restriction(2, 26, true).unwrap());
        assert!(!authority.set_global_restriction(1, 26, true).unwrap());
        assert_eq!(authority.restriction_count(0, 26, "pkg", None).unwrap(), 2);
        assert!(authority.clear_global_token(1));
        assert!(authority
            .is_restricted(10_001, 26, "pkg", None, None, true)
            .unwrap());
        assert!(authority.set_global_restriction(2, 26, false).unwrap());
        assert!(!authority
            .is_restricted(10_001, 26, "pkg", None, None, true)
            .unwrap());
    }

    #[test]
    fn check_uses_package_exclusion_while_note_uses_exact_or_wildcard_tag() {
        let authority = AppOpsRestrictionAuthority::new(catalog());
        let exclusions = AppOpsPackageTags::new(BTreeMap::from([(
            "com.example".to_owned(),
            BTreeSet::from([Some("camera".to_owned())]),
        )]));
        authority
            .set_user_restriction(1, &[0], 26, true, Some(exclusions))
            .unwrap();
        assert!(!authority
            .is_restricted(10_001, 26, "com.example", Some("other"), None, true)
            .unwrap());
        assert!(authority
            .is_restricted(10_001, 26, "com.example", Some("other"), None, false)
            .unwrap());
        assert!(!authority
            .is_restricted(10_001, 26, "com.example", Some("camera"), None, false)
            .unwrap());

        authority
            .set_user_restriction(
                1,
                &[0],
                26,
                true,
                Some(AppOpsPackageTags::wildcard("com.example")),
            )
            .unwrap();
        assert!(!authority
            .is_restricted(10_001, 26, "com.example", None, None, false)
            .unwrap());
    }

    #[test]
    fn api34_system_privileged_and_record_audio_bypasses_are_exact() {
        let authority = AppOpsRestrictionAuthority::new(catalog());
        for code in [0, 10, 27, 26] {
            authority
                .set_user_restriction(1, &[0], code, true, None)
                .unwrap();
        }
        assert!(!authority
            .is_restricted(
                10_001,
                0,
                "pkg",
                None,
                Some(AppOpsRestrictionBypass {
                    system_uid: true,
                    ..AppOpsRestrictionBypass::default()
                }),
                true,
            )
            .unwrap());
        assert!(!authority
            .is_restricted(
                10_001,
                10,
                "pkg",
                None,
                Some(AppOpsRestrictionBypass {
                    privileged: true,
                    ..AppOpsRestrictionBypass::default()
                }),
                true,
            )
            .unwrap());
        assert!(!authority
            .is_restricted(
                10_001,
                27,
                "pkg",
                None,
                Some(AppOpsRestrictionBypass {
                    record_audio_restriction_except: true,
                    ..AppOpsRestrictionBypass::default()
                }),
                true,
            )
            .unwrap());
        assert!(authority
            .is_restricted(
                10_001,
                26,
                "pkg",
                None,
                Some(AppOpsRestrictionBypass {
                    system_uid: true,
                    privileged: true,
                    record_audio_restriction_except: true,
                }),
                true,
            )
            .unwrap());
    }

    #[test]
    fn clear_user_token_notifies_each_distinct_op_and_releases_exclusions() {
        struct Environment;
        impl AppOpsModeWatcherEnvironment for Environment {
            fn packages_for_uid(&self, _uid: u32) -> Result<Vec<String>, String> {
                Ok(Vec::new())
            }
            fn may_read_restricted_op(&self, _calling_pid: i32, _calling_uid: u32) -> bool {
                true
            }
        }
        let queue = AppOpsActivityManagerQueue::attach_current_thread(Arc::new(|| Ok(()))).unwrap();
        let watchers =
            AppOpsModeWatchers::attach(queue.handle(), catalog(), Arc::new(Environment)).unwrap();
        let calls = Arc::new(AtomicUsize::new(0));
        for (id, code) in [(1, 0), (2, 1)] {
            let calls = calls.clone();
            let callback: Arc<dyn AppOpsModeWatcherCallback> =
                Arc::new(move |_op, _uid, _package: Option<&str>| {
                    calls.fetch_add(1, Ordering::SeqCst);
                    Ok(())
                });
            watchers
                .start_watching(AppOpsModeWatcherRegistration {
                    watcher_id: id,
                    requested_op: code,
                    package_name: None,
                    may_watch_package: false,
                    flags: 0,
                    watched_uid: None,
                    calling_uid: 1_000,
                    calling_pid: 20,
                    callback,
                })
                .unwrap();
        }
        let authority = AppOpsRestrictionAuthority::new_with_mode_watchers(catalog(), watchers);
        authority
            .set_user_restriction(7, &[0], 0, true, None)
            .unwrap();
        authority
            .set_user_restriction(7, &[0], 1, true, None)
            .unwrap();
        queue.dispatch_ready().unwrap();
        let before_clear = calls.load(Ordering::SeqCst);
        assert!(authority.clear_user_token(7));
        queue.dispatch_ready().unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), before_clear + 2);
    }

    #[test]
    fn suspend_restriction_is_limited_to_four_api34_ops() {
        for code in [3, 26, 27, 28] {
            assert!(is_restricted_due_to_suspend(code, true));
        }
        assert!(!is_restricted_due_to_suspend(0, true));
        assert!(!is_restricted_due_to_suspend(26, false));
    }
}
