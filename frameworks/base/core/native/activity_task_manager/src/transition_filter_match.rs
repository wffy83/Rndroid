// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Matching the original TransitionFilter against the player's actual TransitionInfo.

use crate::native_activity_task_manager_framework::{task_organizer::RunningTaskInfo, transition_info::TransitionInfo};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use crate::native_intent::component_reference::ComponentReference;
use crate::native_remote_transition::{Requirement, TransitionFilter};
use std::ffi::c_void;
use std::sync::PoisonError;

type Result<T> = std::result::Result<T, CallbackFailure>;

/// Original flag and requirement checks in registration order.
pub fn matches(filter: &TransitionFilter, info: &TransitionInfo) -> Result<bool> {
    if filter.type_set.as_ref().is_some_and(|types| !types.contains(&info.transition_type())) {
        return Ok(false);
    }
    let flags = info.flags();
    if flags & filter.flags != filter.flags || flags & filter.not_flags != 0 {
        return Ok(false);
    }
    if let Some(requirements) = &filter.requirements {
        for requirement in requirements.iter() {
            let requirement = requirement.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .lock().unwrap_or_else(PoisonError::into_inner);
            if matches_requirement(&requirement, info)? == requirement.not {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

fn matches_requirement(requirement: &Requirement, info: &TransitionInfo) -> Result<bool> {
    let (count, _) = info.counts();
    for index in (0..count).rev() {
        let change = info.change_at(index)?;
        // The independent case dereferences the nullable list member before checking order.
        if requirement.must_be_independent {
            let change = change.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if !info.is_independent(change)? { continue; }
        }
        if requirement.order == 1 && index > 0 {
            continue;
        }
        let change = change.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let fields = change.fields().clone();
        if requirement.activity_type != 0 {
            let Some(task) = fields.task.as_ref() else { continue; };
            let activity_type = task.configuration.with_fields_mut(|value| value.window.activity_type);
            if activity_type != requirement.activity_type { continue; }
        }
        if !matches_top_activity(requirement, fields.task.as_deref()) {
            continue;
        }
        if requirement.modes.as_ref().is_some_and(|modes| !modes.contains(&fields.mode)) {
            continue;
        }
        if fields.flags & requirement.flags != requirement.flags {
            continue;
        }
        if requirement.must_be_task && fields.task.is_none() {
            continue;
        }
        return Ok(true);
    }
    Ok(false)
}

fn matches_top_activity(requirement: &Requirement, task: Option<&RunningTaskInfo>) -> bool {
    let Some(expected) = &requirement.top_activity else { return true; };
    task.and_then(|task| task.top_activity.as_ref()).is_some_and(|actual|
        expected.equals(&ComponentReference::from_component_name(actual)))
}

/// Evaluates the real resident filter and the original TransitionInfo.
/// # Safety
/// Both references come from the corresponding allocating Framework owner.
/// The output is writable for this synchronous call.
// API: M:android.window.TransitionFilter#matches(android.window.TransitionInfo)
#[no_mangle]
pub unsafe extern "C" fn native_transition_info_sdk_matches_filter(
    info: *const Reference, filter: *const Reference, output: *mut bool,
) -> *mut c_void {
    let result: Result<()> = (|| {
        let info = TransitionInfo::borrowed(info)?;
        let filter = crate::native_remote_transition::retain_transition_filter(filter)?;
        let filter = filter.lock().unwrap_or_else(PoisonError::into_inner);
        output.write(matches(&filter, &info)?);
        Ok(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
