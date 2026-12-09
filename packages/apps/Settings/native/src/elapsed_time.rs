// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Settings' process-static SetupWizard timestamp, reached from Application.onCreate.
//!
//! SharedPreferences remains ContextImpl's original package/file cache and its own
//! process-shared implementation. This module retains only ElapsedTimeUtils' Optional.

use native_shared_preferences_client::NativeSharedPreferences;
use std::sync::Mutex;

const PREFERENCES: &str = "elapsed_time_info";
const FINISHED_AT: &str = "suw_finished_time_ms";
const DEFAULT_SETUP_TIME: i64 = -1;

static SUW_FINISHED_TIME: Mutex<Option<i64>> = Mutex::new(None);

/// Error from the Context getter or from the original SharedPreferences operation.
/// The caller keeps the producer distinction when applying its Application.onCreate boundary.
#[derive(Debug)]
pub enum AssignError<E> {
    /// ContextImpl.getSharedPreferences failed at the first or second original call.
    Context(E),
    /// SharedPreferences.contains or getLong failed on that same cached owner.
    Preferences(native_handler_runtime::CallbackFailure),
}

/// `ElapsedTimeUtils.assignSuwFinishedTimeStamp` at SettingsApplication.onCreate.
///
/// The second Context getter is intentional: `getSuwFinishedTimestamp(context)` calls
/// `getSharedPrefs(context)` again after `contains` succeeds and the static Optional is empty.
/// Both calls must select the same ContextImpl package/file cache, not two databases.
pub fn assign_suw_finished_time_stamp<E>(
    mut get_shared_preferences: impl FnMut(&str) -> Result<NativeSharedPreferences, E>,
) -> Result<(), AssignError<E>> {
    let preferences = get_shared_preferences(PREFERENCES).map_err(AssignError::Context)?;
    if !preferences
        .contains(FINISHED_AT)
        .map_err(AssignError::Preferences)?
    {
        return Ok(());
    }
    if SUW_FINISHED_TIME
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .is_some()
    {
        return Ok(());
    }
    let timestamp = get_shared_preferences(PREFERENCES)
        .map_err(AssignError::Context)?
        .get_long(FINISHED_AT, DEFAULT_SETUP_TIME)
        .map_err(AssignError::Preferences)?;
    *SUW_FINISHED_TIME
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(timestamp);
    Ok(())
}
