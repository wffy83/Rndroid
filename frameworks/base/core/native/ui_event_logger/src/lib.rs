// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Reached UiEventLoggerImpl.log(event, uid, packageName) path.
//!
//! This stateless owner keeps the original positive-ID gate outside FrameworkStatsLog.

use crate::native_framework_stats_log_notification_client::ui_event_reported;
use native_application_abi::Reference;
use std::{ffi::c_void, sync::Arc};

/// The standard UiEventLoggerImpl, without a second state store or stats encoder.
pub struct UiEventLoggerImpl;

impl UiEventLoggerImpl {
    /// Original default constructor has no observable work.
    pub fn new() -> Self {
        Self
    }

    /// Logs the original event ID when positive; instanceId is zero for this overload.
    pub fn log(&self, event_id: i32, uid: i32, package_name: &str) {
        if event_id > 0 {
            ui_event_reported(event_id, uid, package_name, 0);
        }
    }

    /// Original log(event): uid zero and package null, not an empty APP String.
    pub fn log_id(&self, event_id: i32) {
        if event_id > 0 {
            crate::native_framework_stats_log_notification_client::ui_event_reported_nullable(event_id, 0, None, 0);
        }
    }

    /// Original logWithInstanceId; a null instance uses the ordinary log overload.
    /// The supplied value is the original InstanceId.getId result, not a new sequence value.
    pub fn log_with_instance_id(&self, event_id: i32, uid: i32, package_name: &str,
        instance_id: Option<i32>) {
        if event_id > 0 {
            match instance_id {
                Some(instance_id) => ui_event_reported(event_id, uid, package_name, instance_id),
                None => self.log(event_id, uid, package_name),
            }
        }
    }
}

impl Default for UiEventLoggerImpl {
    fn default() -> Self {
        Self::new()
    }
}

// API: C:com.android.internal.logging.UiEventLoggerImpl#<init>()
unsafe extern "C" fn retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<UiEventLoggerImpl>());
}
// API: C:com.android.internal.logging.UiEventLoggerImpl#<init>()
unsafe extern "C" fn release(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<UiEventLoggerImpl>()));
}
/// The original stateless class constructor, allocated by this Framework owner once per call.
/// # Safety
/// Output is aligned writable storage for one constructor-owned Reference.
// API: C:com.android.internal.logging.UiEventLoggerImpl#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_ui_event_logger_sdk_new(output: *mut Reference) {
    output.write(unsafe { Reference::from_raw_parts( Arc::into_raw(Arc::new(UiEventLoggerImpl::new())).cast(),
        retain, release ) });
}

/// Original UiEventLogger.log(UiEventEnum) on the same constructor-issued logger.
/// # Safety
/// The borrowed receiver is the live Reference returned by this owner's constructor.
// API: M:com.android.internal.logging.UiEventLogger#log(UiEventEnum)
#[no_mangle]
pub unsafe extern "C" fn native_ui_event_logger_sdk_log_id(logger: *const Reference, event_id: i32) {
    (*(*logger).as_ptr().cast::<UiEventLoggerImpl>()).log_id(event_id);
}
