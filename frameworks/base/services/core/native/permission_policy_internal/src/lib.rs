// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/policy/PermissionPolicyInternal.java
// Copyright (C) 2019 The Android Open Source Project

//! Process-local PermissionPolicyInternal view of the one PermissionPolicyService.
//!
//! ActivityTaskManager lazily acquires this service at ActivityStarter.executeRequest, exactly
//! like its Java `getPermissionPolicyInternal`. The C table calls the allocating Permission owner;
//! neither this client nor ATMS caches policy data or constructs a replacement service.

#[cfg(not(native_services_image))]
extern crate self as native_permission_policy_internal_client;

use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_local_services::{add_service, DuplicateService, LocalService};
use std::{ffi::c_void, sync::Arc};

const NAME: &str = "com.android.server.policy.PermissionPolicyInternal";

/// Borrowed nullable UTF-8 field for one synchronous process-local policy call.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct TextView {
    /// Bytes are borrowed until the C callback returns.
    pub bytes: *const u8,
    /// Number of UTF-8 bytes, not Java UTF-16 code units.
    pub len: usize,
    /// Distinguishes a Java null String from an empty String.
    pub present: bool,
}
impl TextView {
    /// Constructs a borrowed nullable view without creating a policy-owned copy.
    pub fn optional(value: Option<&str>) -> Self {
        value.map_or(Self { bytes: std::ptr::null(), len: 0, present: false },
            |value| Self { bytes: value.as_ptr(), len: value.len(), present: true })
    }
    /// Constructs a required non-null borrowed view.
    pub fn required(value: &str) -> Self { Self::optional(Some(value)) }
}

/// TaskInfo and Intent fields actually read by PermissionPolicy's notification-dialog test.
/// ActivityTaskManager creates this from the live WMS Task under its original global monitor;
/// it is not a second task registry or a Java TaskInfo Parcel surrogate.
#[repr(C)]
pub struct NotificationDialogTaskView {
    /// Original Task.mTaskId.
    pub task_id: i32,
    /// Original TaskInfo.isFocused from DisplayContent.mFocusedApp.
    pub focused: bool,
    /// Original TaskInfo.isVisible from attached visible ActivityRecord children.
    pub visible: bool,
    /// Original TaskInfo.isRunning from TaskInfoHelper's top non-finishing record.
    pub running: bool,
    /// TaskInfo.numActivities, counting only non-finishing records.
    pub num_activities: usize,
    /// TaskInfo.baseActivity.packageName, nullable before a first ActivityRecord.
    pub base_activity_package: TextView,
    /// TaskInfo.topActivityInfo.name, nullable before a first ActivityRecord.
    pub top_activity_name: TextView,
    /// TaskInfo.baseIntent action; null baseIntent becomes Java new Intent() first.
    pub base_intent_action: TextView,
    /// Launcher, leanback-launcher and car-launcher category membership respectively.
    pub base_launcher_categories: u8,
    /// Pure shared Intent.filterEquals result, evaluated under the same global monitor.
    pub base_filter_equals_current: bool,
}

/// Outcome of `Internal.checkStartActivity`. The original method may also call
/// `intent.putExtra(Intent.EXTRA_CALLING_PACKAGE, callingPackage)` on the request Intent;
/// ActivityTaskManager owns that Intent and applies the extra when told to.
#[repr(u8)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StartActivityDecision {
    /// `checkStartActivity` returned false.
    Denied = 0,
    /// `checkStartActivity` returned true without touching the Intent.
    Allowed = 1,
    /// Returned true after putting EXTRA_CALLING_PACKAGE (the passed calling package).
    AllowedWithCallingPackageExtra = 2,
}

impl StartActivityDecision {
    /// The original boolean return value.
    pub fn allowed(self) -> bool { self != Self::Denied }
}

/// Only the Intent action is read by checkStartActivity; the extra is applied by ATMS.
#[repr(C)]
pub struct Table {
    /// PermissionPolicyService.Internal.checkStartActivity, with owner-supplied typed failure.
    pub check_start_activity: unsafe extern "C" fn(*mut c_void, bool, *const u8, usize,
        i32, bool, *const u8, usize, *mut StartActivityDecision) -> *mut c_void,
    /// Internal.isIntentToPermissionDialog, evaluated before UID/package matching.
    pub is_intent_to_permission_dialog: unsafe extern "C" fn(*mut c_void,
        TextView, TextView, *mut bool) -> *mut c_void,
    /// Internal.shouldShowNotificationDialogForTask with options=null/startedActivity=false.
    pub should_show_notification_dialog_for_task: unsafe extern "C" fn(*mut c_void,
        *const NotificationDialogTaskView, TextView, TextView, TextView, u8, TextView,
        *mut bool) -> *mut c_void,
}

/// Publish the service at PermissionPolicyService construction, before onStart.
/// # Safety
/// The table and context must belong to the same resident Permission owner image. The registry
/// consumes `context` on success or duplicate rejection, and callbacks may not unwind.
pub unsafe fn publish(context: *mut c_void, table: &'static Table,
    release: unsafe extern "C" fn(*mut c_void)) -> Result<(), DuplicateService> {
    add_service(NAME, context, (table as *const Table).cast(), release)
}

/// Retained reference to the one original PermissionPolicyInternal LocalService.
#[derive(Clone)]
pub struct PermissionPolicyInternal(Arc<LocalService>);

impl PermissionPolicyInternal {
    /// Retains the original PackageManager.getPermissionControllerPackageName call even when
    /// the action is not a permission request; the policy owner performs that evaluation.
    pub fn is_intent_to_permission_dialog(&self, action: Option<&str>, package: Option<&str>)
        -> Result<bool, CallbackFailure> {
        let mut result = false;
        let failure = unsafe { (self.0.table::<Table>().is_intent_to_permission_dialog)(
            self.0.context(), TextView::optional(action), TextView::optional(package),
            &mut result) };
        if failure.is_null() { Ok(result) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }

    /// Policy's normal non-started-activity path, with TaskInfo read from the same live Task.
    /// `current_categories` is the three relevant Intent category membership bits.
    pub fn should_show_notification_dialog_for_task(&self,
        task: &NotificationDialogTaskView, current_package: &str,
        calling_package: Option<&str>, current_action: Option<&str>,
        current_categories: u8, activity_name: &str) -> Result<bool, CallbackFailure> {
        let mut result = false;
        let failure = unsafe { (self.0.table::<Table>().should_show_notification_dialog_for_task)(
            self.0.context(), task, TextView::required(current_package),
            TextView::optional(calling_package), TextView::optional(current_action),
            current_categories, TextView::required(activity_name), &mut result) };
        if failure.is_null() { Ok(result) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }

    /// Nullable lookup at ATMS's original lazy-getter call site; absence is not a true policy.
    pub fn get() -> Option<Self> {
        LocalService::get(NAME).map(|service| Self(Arc::new(service)))
    }

    /// Synchronous original policy decision. The caller must pass the request's calling UID and
    /// nullable package; no system UID substitution or local allow shortcut occurs here.
    pub fn check_start_activity(&self, action: Option<&str>, calling_uid: i32,
        calling_package: Option<&str>) -> Result<StartActivityDecision, CallbackFailure> {
        let mut allowed = StartActivityDecision::Denied;
        let (action_present, action_ptr, action_len) = action.map_or(
            (false, std::ptr::null(), 0), |value| (true, value.as_ptr(), value.len()));
        let (package_present, package_ptr, package_len) = calling_package.map_or(
            (false, std::ptr::null(), 0), |value| (true, value.as_ptr(), value.len()));
        let failure = unsafe { (self.0.table::<Table>().check_start_activity)(
            self.0.context(), action_present, action_ptr, action_len, calling_uid,
            package_present, package_ptr, package_len, &mut allowed) };
        if failure.is_null() { Ok(allowed) } else {
            Err(unsafe { CallbackFailure::from_owned_handle(failure) })
        }
    }
}
