// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/util/LatencyTracker.java
// Copyright (C) 2017 The Android Open Source Project

//! Same-owner Framework caller access to the existing LatencyTracker; no full Context edge.
use native_handler_runtime::{CallbackFailure, HandlerError};
use native_device_config_read::{ApplicationDeviceConfig, NativeDeviceConfigProperties};
use std::sync::Arc;
pub use crate::native_latency_tracker_owner::LatencyTrackerReference;
const READ_CONFIG: &str = "android.permission.READ_DEVICE_CONFIG";
const NAMESPACE: &str = "latency_tracker";

/// Original getInstance API, issuing only the existing static holder reference.
/// # Safety
/// Context/output are synchronously borrowed, output is writable for one owned
/// Reference; only success writes it, failure transfers one original owned CF.
// API: M:com.android.internal.util.LatencyTracker#getInstance(android.content.Context)
#[no_mangle]
pub unsafe extern "C" fn native_latency_tracker_sdk_get_instance(
    _context: *const native_application_abi::Context,
    output: *mut native_application_abi::Reference) -> *mut std::ffi::c_void {
    match get_instance() {
        Ok(tracker) => { output.write(tracker_reference(tracker)); std::ptr::null_mut() }
        Err(original) => original.into_owned_handle(),
    }
}

fn tracker_reference(tracker: LatencyTrackerReference) -> native_application_abi::Reference {
    // API: M:com.android.internal.util.LatencyTracker#getInstance(android.content.Context)
    unsafe extern "C" fn retain(data: *const std::ffi::c_void) {
        Arc::increment_strong_count(data.cast::<LatencyTrackerReference>());
    }
    // API: M:com.android.internal.util.LatencyTracker#getInstance(android.content.Context)
    unsafe extern "C" fn release(data: *const std::ffi::c_void) {
        drop(Arc::from_raw(data.cast::<LatencyTrackerReference>()));
    }
    unsafe { native_application_abi::Reference::from_raw_parts(Arc::into_raw(Arc::new(tracker)).cast(), retain, release) }
}

/// Original getInstance ignores the argument. Its first holder initializer separately reads
/// currentApplication and posts on the same original android.bg after the permission check.
pub fn get_instance() -> Result<LatencyTrackerReference, CallbackFailure> {
    let default_enabled = crate::native_build_time_owner::is_debuggable()?;
    crate::native_latency_tracker_owner::get_with_initializer(default_enabled, |tracker| {
        let Some(current) = crate::native_activity_thread_package_manager::current_application_lease()
            else { return Ok(()); };
        let object = current.application_object();
        let application = crate::native_application_activity_facet::activity_application_from_owner(object.owner())?;
        let context = native_context_sdk::Context::from_borrowed(&application.context_reference()?);
        if context.check_calling_or_self_permission(READ_CONFIG)
            .map_err(native_context_sdk::Error::into_callback_failure)? != 0 { return Ok(()); }
        let config = ApplicationDeviceConfig::new(application.application_reference(), context.registration_user_id());
        let background = crate::native_background_thread::BackgroundThread::process_shared()
            .map_err(native_handler_runtime::callback_failure_from_io)?;
        let executor = background.executor();
        let listener_executor = executor.clone();
        match executor.execute_fallible(move || {
            let result = (|| {
                let properties = config.read_properties(NAMESPACE, &[])
                    .map_err(|error| error.into_callback_failure())?;
                tracker.update_properties(&properties);
                let listener: Arc<native_device_config_read::HandlerListener> =
                    Arc::new(move |properties: NativeDeviceConfigProperties| {
                        tracker.update_properties(&properties); Ok(())
                    });
                let target = current.application_info_target_sdk()?
                    .ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?;
                config.register_executor_namespace_listener(NAMESPACE, target, listener_executor, listener)
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                Ok(())
            })();
            match result {
                Err(error) if native_throwable_sdk::has_catch_membership(&error,
                    native_throwable_sdk::CatchMembership::Security) => {
                    let permission = context.check_calling_or_self_permission(READ_CONFIG)
                        .map_err(native_context_sdk::Error::into_callback_failure)?;
                    crate::native_log_output::debug(crate::native_log_output::MAIN, "LatencyTracker",
                        &format!("Can't get properties: READ_DEVICE_CONFIG granted={permission}, package={}",
                            context.package_name()));
                    Ok(())
                }
                result => result,
            }
        }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    })
}
