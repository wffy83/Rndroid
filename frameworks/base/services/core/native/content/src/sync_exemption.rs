// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ContentService.getSyncExemptionForCaller. AMS supplies live LocalService facts;
//! the Content owner retains its policy and FrameworkStatsLog side effect.


#[cfg(native_services_image)]
use crate::native_activity_manager_service::ActivityManagerLocalServiceLease as ActivityManagerInternal;
#[cfg(not(native_services_image))]
use native_framework::native_activity_manager_internal_client::ActivityManagerInternal;
extern "C" {
    fn native_content_sync_exemption_stats(uid: i32, state: i32, active: bool, restriction: i32);
}

/// The notifyChange path supplies no virtual-exemption extras. Both UID queries occur before
/// either branch, under their separate original mProcLock acquisitions and current identity.
pub fn for_caller(uid: i32) -> i32 {
    let Some(activity_manager) = ActivityManagerInternal::get() else { return 0; };
    let state = activity_manager.uid_process_state(uid);
    let active = activity_manager.is_uid_active(uid);
    if state <= 2 || state == 3 {
        return 2;
    }
    if state <= 6 || active {
        // HOME is intentionally omitted by ContentService.getProcStateForStatsd in API 34.
        let stats_state = match state { 0..=13 | 15..=19 => state + 1, _ => 0 };
        let restriction = match activity_manager.restriction_level(uid) {
            10 => 1, 20 => 2, 30 => 3, 40 => 4, 50 => 5, 60 => 6, _ => 0,
        };
        unsafe { native_content_sync_exemption_stats(uid, stats_state, active, restriction) };
        return 1;
    }
    0
}
