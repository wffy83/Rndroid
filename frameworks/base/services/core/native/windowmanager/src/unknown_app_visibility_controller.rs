// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original per-display UnknownAppVisibilityController and relayout completion.
use crate::window_manager::{activity_record::ActivityRecord, display_content::DisplayContent,
    wms_instance::WindowManagerService};
use native_framework::native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex, Weak};

pub(in crate::window_manager) struct UnknownAppVisibilityController {
    unknown_apps: Mutex<Vec<(Arc<ActivityRecord>, i32)>>,
    service: Weak<WindowManagerService>,
    display_content: Weak<DisplayContent>,
}
impl UnknownAppVisibilityController {
    pub(in crate::window_manager) fn new(service: &Arc<WindowManagerService>, display_content: &Arc<DisplayContent>) -> Arc<Self> {
        Arc::new(Self { unknown_apps: Mutex::new(Vec::new()), service: Arc::downgrade(service),
            display_content: Arc::downgrade(display_content) })
    }
    pub(in crate::window_manager) fn all_resolved(&self) -> bool {
        self.unknown_apps.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_empty()
    }
    pub(in crate::window_manager) fn is_visibility_unknown(&self, activity: &ActivityRecord) -> bool {
        self.unknown_apps.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter().any(|(owner, _)| std::ptr::eq(owner.as_ref(), activity))
    }
    pub(in crate::window_manager) fn clear(&self) {
        let retired = std::mem::take(&mut *self.unknown_apps.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner));
        drop(retired);
    }
    pub(in crate::window_manager) fn app_removed_or_hidden(&self, activity: &Arc<ActivityRecord>) {
        let removed = {
            let mut rows = self.unknown_apps.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            rows.iter().position(|(record, _)| Arc::ptr_eq(record, activity)).map(|index| rows.remove(index))
        };
        drop(removed);
    }
    pub(in crate::window_manager) fn notify_launched(&self, activity: Arc<ActivityRecord>) {
        let state = if activity.launch_task_behind() { 2 } else { 1 };
        let mut rows = self.unknown_apps.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((_, current)) = rows.iter_mut().find(|(record, _)| Arc::ptr_eq(record, &activity)) {
            *current = state;
        } else { rows.push((activity, state)); }
    }
    pub(in crate::window_manager) fn notify_app_resumed_finished(&self, activity: &Arc<ActivityRecord>) {
        let mut rows = self.unknown_apps.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((_, state)) = rows.iter_mut().find(|(record, _)| Arc::ptr_eq(record, activity)) {
            if *state == 1 { *state = 2; }
        }
    }
    pub(in crate::window_manager) fn notify_relayouted(&self, activity: &Arc<ActivityRecord>) -> Result<(), CallbackFailure> {
        let state = self.unknown_apps.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter().find(|(record, _)| Arc::ptr_eq(record, activity)).map(|(_, state)| *state);
        let Some(state) = state else { return Ok(()); };
        if state == 2 || activity.starting_window_for_relayout().is_some() {
            {
                let mut rows = self.unknown_apps.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if let Some((_, state)) = rows.iter_mut().find(|(record, _)| Arc::ptr_eq(record, activity)) {
                    *state = 3;
                } else { rows.push((activity.clone(), 3)); }
            }
            self.display_content.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .notify_keyguard_flags_changed_for_window()?;
            let count = self.unknown_apps.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
            let mut changed = false;
            for index in (0..count).rev() {
                let retired = {
                    let mut rows = self.unknown_apps.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    if rows.get(index).ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?.1 == 3 {
                        Some(rows.remove(index))
                    } else { None }
                };
                changed |= retired.is_some();
                drop(retired);
            }
            if changed {
                self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .perform_surface_placement_for_relayout(false)?;
            }
        }
        Ok(())
    }
}
