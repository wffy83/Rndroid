// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/StrictMode.java
//   Copyright (C) 2010 The Android Open Source Project

//! Original StrictMode.AndroidCloseGuardReporter, installed in the one typed Core owner.

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(target_os = "android")]
use native_core_oj::native_core_libart;
use native_core_libart::native_close_guard::{
    self as guard, AllocationSite, ReportFailure, Reporter,
};
use std::{any::TypeId, ffi::c_void, sync::Arc};
struct ReporterFailure {
    _original: native_handler_runtime::CallbackFailure,
    diagnostic: String,
}
unsafe extern "C" fn destroy(error: *mut c_void) {
    drop(Box::from_raw(error.cast::<ReporterFailure>()));
}
unsafe extern "C" fn describe(error: *const c_void, output: *mut u8, capacity: usize) -> usize {
    let text = &(*error.cast::<ReporterFailure>()).diagnostic;
    if !output.is_null() {
        std::ptr::copy_nonoverlapping(text.as_ptr(), output, capacity.min(text.len()));
    }
    text.len()
}
struct AndroidCloseGuardReporter;
impl AndroidCloseGuardReporter {
    fn report_original(
        &self,
        message: &[u16],
        allocation: Option<&Arc<AllocationSite>>,
    ) -> Result<(), ReportFailure> {
        let result = (|| {
            let origin = allocation
                .map(|site| super::copy_native_stack(site.native_stack()))
                .transpose()
                .map_err(super::NativeStrictModeVmError::Diagnostic)?;
            super::vm::report_close_guard(
                message.to_vec(),
                allocation.map(|site| site.message()),
                origin,
            )
        })();
        match result {
            Ok(()) => Ok(()),
            Err(error) => {
                let diagnostic = error.to_string();
                let original = error.into_context_callback_failure();
                let callback_failure = original.borrowed_native_handle();
                // Same existing owning failure and canonical error; no recapture or class guess.
                unsafe {
                    ReportFailure::from_abi(guard::Failure {
                        payload: Box::into_raw(Box::new(ReporterFailure {
                            _original: original,
                            diagnostic,
                        }))
                        .cast(),
                        destroy: Some(destroy),
                        describe: Some(describe),
                        callback_failure,
                    })
                }
            }
        }
    }
}
impl Reporter for AndroidCloseGuardReporter {
    fn report(
        &self,
        message: &[u16],
        allocation: &Arc<AllocationSite>,
    ) -> Result<(), ReportFailure> {
        self.report_original(message, Some(allocation))
    }
    fn report_message(&self, message: &[u16]) -> Result<(), ReportFailure> {
        self.report_original(message, None)
    }
}
pub(super) fn set_enabled(enabled: bool) {
    if guard::get_reporter().as_ref().type_id() != TypeId::of::<AndroidCloseGuardReporter>() {
        guard::set_reporter(Some(Arc::new(AndroidCloseGuardReporter)))
            .expect("non-null original reporter");
    }
    guard::set_enabled(enabled);
}
