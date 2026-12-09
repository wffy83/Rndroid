// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/StrictMode.java
//   Copyright (C) 2010 The Android Open Source Project

//! StrictMode's original ActivityManager/RuntimeInit report edge, shared by thread and VM paths.
use super::{NativeStrictModeError, NativeStrictModePenaltyReport, NativeStrictModePenaltySink};
use super::vm::{NativeStrictModeVmError, NativeStrictModeVmPenaltyReport, NativeStrictModeVmPenaltySink};
#[cfg(not(native_framework_libcore))]
use binder::unstable_api::new_spibinder;
use native_strictmode_callback_aidl::aidl::android::app::nativestrictmode::NativeViolationReport::NativeViolationReport;
use std::sync::Arc;
use native_strictmode_callback_aidl::aidl::android::app::nativestrictmode::NativeReportPart::NativeReportPart;

#[cfg(not(native_framework_libcore))]
extern "C" {
    // Returns an owned strong reference from RuntimeInit's original process-shared field.
    fn native_runtimeinit_application_object_acquire() -> *mut std::ffi::c_void;
}

/// Stateless AMS reporting client. Window flash and AMS dialog are not implemented by this edge.
pub struct NativeStrictModeActivityManagerPenaltySink;

impl NativeStrictModeActivityManagerPenaltySink {
    /// Build the existing AMS value/FD report without reading deferred symbols.
    pub fn prepare_thread_report(violation: &super::NativeStrictModeViolation)
        -> Result<NativeViolationReport, NativeStrictModeError> {
        let (prefix, details) = super::penalty_log::thread_heading(violation);
        let mut parts = vec![NativeReportPart { prefix: prefix.encode_utf16().collect(), stack: violation.stack.report_stack()? }];
        for stack in &violation.binder_stack {
            parts.push(NativeReportPart { prefix: "# via Binder call with stack:\n".encode_utf16().collect(),
                stack: stack.report_stack()? });
        }
        Ok(NativeViolationReport {
            stackFingerprint: super::violation_fingerprint(violation)? as i32,
            uptimeMillis: violation.violation_uptime_millis as i64,
            loopViolationNumber: violation.violation_num_this_loop as i32,
            animationsRunning: violation.num_animations_running.ok_or_else(||
                NativeStrictModeError::PenaltyDelivery("StrictMode animation owner fact is missing".into()))? as i32,
            broadcastAction: violation.broadcast_intent_action.clone(),
            durationMillis: violation.duration_millis,
            instanceCount: violation.num_instances.map_or(-1, |value| value as i64),
            tags: violation.tags.clone().unwrap_or_default(), parts,
            details: details.map(|text| text.encode_utf16().collect()),
        })
    }

    pub fn prepare_vm_report(violation: &super::NativeStrictModeVmViolation)
        -> Result<NativeViolationReport, NativeStrictModeVmError> {
        let (prefix, details) = super::penalty_log::vm_heading(violation)
            .map_err(NativeStrictModeVmError::Diagnostic)?;
        let mut parts = vec![NativeReportPart { prefix,
            stack: violation.stack.report_stack().map_err(NativeStrictModeVmError::Diagnostic)? }];
        if let Some(stack) = &violation.origin_stack {
            parts.push(NativeReportPart { prefix: super::penalty_log::vm_origin_heading(violation),
                stack: stack.report_stack().map_err(NativeStrictModeVmError::Diagnostic)? });
        }
        Ok(NativeViolationReport {
            stackFingerprint: super::vm::violation_fingerprint(violation)? as i32,
            uptimeMillis: violation.violation_uptime_millis as i64,
            loopViolationNumber: violation.violation_num_this_loop as i32,
            animationsRunning: violation.num_animations_running as i32,
            broadcastAction: violation.broadcast_intent_action.clone(),
            durationMillis: violation.duration_millis,
            instanceCount: violation.num_instances.map_or(-1, |value| value as i64),
            tags: violation.tags.clone().unwrap_or_default(), parts, details,
        })
    }
}

fn send(penalties: i32, info: &NativeViolationReport) -> binder::Result<()> {
    super::with_thread_policy_lax(|| {
        let report = || {
            if let Some(manager) = crate::native_activity_manager_framework_client::find_component_service()? {
                #[cfg(native_framework_libcore)]
                let app = crate::native_runtimeinit_crash_state::application_binder();
                #[cfg(not(native_framework_libcore))]
                let app = unsafe { new_spibinder(native_runtimeinit_application_object_acquire().cast()) };
                manager.handleApplicationStrictModeViolation(app.as_ref(), penalties, info)
            } else {
                crate::native_log_output::warning(crate::native_log_output::MAIN, "StrictMode",
                    "No activity manager; failed to Dropbox violation.");
                Ok(())
            }
        };
        match report() {
            Err(error) if native_binder_death::is_remote_aidl_exception_status(&error) => {
                if error.transaction_error() != binder::StatusCode::DEAD_OBJECT {
                    super::penalty_log::error(&format!("RemoteException handling StrictMode violation: {error}"));
                }
                Ok(())
            }
            result => result,
        }
    })
}

impl NativeStrictModePenaltySink for NativeStrictModeActivityManagerPenaltySink {
    fn report(&self, report: NativeStrictModePenaltyReport) -> Result<(), NativeStrictModeError> {
        let info = Self::prepare_thread_report(&report.violation)?;
        send(report.penalties, &info).map_err(|error| NativeStrictModeError::ActivityManagerReport(Arc::new(error)))
    }
}

impl NativeStrictModeVmPenaltySink for NativeStrictModeActivityManagerPenaltySink {
    fn report_dropbox(&self, report: NativeStrictModeVmPenaltyReport) -> Result<(), NativeStrictModeVmError> {
        let info = Self::prepare_vm_report(&report.violation)?;
        send(report.penalties, &info).map_err(|error| NativeStrictModeVmError::Diagnostic(
            NativeStrictModeError::ActivityManagerReport(Arc::new(error))))
    }
}
