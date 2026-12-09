// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android MetricsLogger SDK calls over the existing Framework owner.
use native_application_abi::{Reference, ReferenceClass};
use native_handler_runtime::CallbackFailure;
use crate::native_metrics_logger_client::{LogMaker, LogValue, MetricsLogger};
use std::{ffi::c_void, sync::Arc};

// API: C:com.android.internal.logging.MetricsLogger#<init>()
unsafe extern "C" fn retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<MetricsLogger>());
}
// API: C:com.android.internal.logging.MetricsLogger#<init>()
unsafe extern "C" fn release(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<MetricsLogger>()));
}

// API: C:com.android.internal.logging.MetricsLogger#<init>()
#[no_mangle]
unsafe extern "C" fn native_metrics_logger_sdk_new(output: *mut Reference) {
    output.write(unsafe { Reference::from_class_parts(
        Arc::into_raw(Arc::new(MetricsLogger::new())).cast(), retain, release,
        ReferenceClass::METRICS_LOGGER,
    ) });
}

// API: M:com.android.internal.logging.MetricsLogger#write(android.metrics.LogMaker)
#[no_mangle]
unsafe extern "C" fn native_metrics_logger_sdk_write_integer_tags(
    logger: *const Reference, category: i32, event_type: i32, subtype: i32,
    pairs: *const [i32; 2], length: usize,
) -> *mut c_void {
    let result = (|| {
        let logger = logger.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !logger.has_class(ReferenceClass::METRICS_LOGGER) {
            return Err(native_throwable_sdk::class_cast_message(None));
        }
        let mut event = LogMaker::new(category);
        event.set_type(event_type).set_subtype(subtype);
        if length != 0 {
            for &[tag, value] in std::slice::from_raw_parts(pairs, length) {
                event.add_tagged_data(tag, Some(LogValue::Int32(value)));
            }
        }
        (&*logger.as_ptr().cast::<MetricsLogger>()).write(&mut event)
            .map_err(|error| CallbackFailure::from_uncaught(crate::native_metrics_logger_client::into_uncaught(error)))
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
