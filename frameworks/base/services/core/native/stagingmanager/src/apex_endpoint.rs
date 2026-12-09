// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Production `StagingManagerApexEndpoint` backed directly by API-34 apexd Binder.

use crate::native_package_installer::PackageInstallerApexEnvironmentSource;
use crate::native_staging_manager::{
    ApexSessionState, ApexSessionStatus, ApexSubmission, StagingManagerApexEndpoint,
};
use std::ffi::{c_char, c_void, CStr};

const UNKNOWN: u32 = 1 << 0;
const VERIFIED: u32 = 1 << 1;
const STAGED: u32 = 1 << 2;
const ACTIVATED: u32 = 1 << 3;
const REVERT_IN_PROGRESS: u32 = 1 << 4;
const ACTIVATION_FAILED: u32 = 1 << 5;
const SUCCESS: u32 = 1 << 6;
const REVERTED: u32 = 1 << 7;
const REVERT_FAILED: u32 = 1 << 8;

const ERROR_CAPACITY: usize = 1024;

/// Stateless Framework client of the mature apexd authority.
///
/// No Binder handle or session result is retained: every method reacquires `apexservice`, which
/// gives a later call the API-34 reconnect behavior after apexd death.
#[derive(Debug, Default)]
pub struct ApexdStagingEndpoint;

impl ApexdStagingEndpoint {
    /// Creates the stateless API-34 client of apexd's `apexservice` authority.
    ///
    /// The endpoint retains no Binder handle, so each operation reacquires the service and
    /// preserves the existing reconnect behavior after apexd death.
    pub fn new() -> Self {
        Self
    }

    fn apex_supported_by_apexd() -> bool {
        // This is the same `ApexProperties.updatable().orElse(false)` fact which chooses
        // ApexManagerImpl or ApexManagerFlattenedApex in API 34. Read it for every operation;
        // `ro.*` is immutable, but retaining a copy would still create a second authority.
        unsafe { native_staging_apex_is_supported() != 0 }
    }
}

/// PackageInstaller's narrow API-34 APEX support projection.
///
/// A flattened device must return the ordinary unsupported result without waiting for an
/// `apexservice` which it does not expose. When the APEX capability is enabled, readiness uses
/// this endpoint's existing per-call `ServiceManager.waitForService` client; its errors remain
/// errors rather than being converted into a supported or unsupported answer.
impl PackageInstallerApexEnvironmentSource for ApexdStagingEndpoint {
    fn ensure_ready(&self) -> Result<(), String> {
        if !Self::apex_supported_by_apexd() {
            return Ok(());
        }
        <Self as StagingManagerApexEndpoint>::ensure_ready(self)
    }

    fn apex_supported(&self) -> Result<bool, String> {
        Ok(Self::apex_supported_by_apexd())
    }
}

impl StagingManagerApexEndpoint for ApexdStagingEndpoint {
    fn ensure_ready(&self) -> Result<(), String> {
        call("wait for apexservice", |error, capacity| unsafe {
            native_staging_apex_ensure_ready(error, capacity)
        })
    }

    fn submit_staged_session(&self, submission: &ApexSubmission) -> Result<(), String> {
        let (children, child_count) = slice_parts(&submission.child_session_ids);
        call("submit staged APEX session", |error, capacity| unsafe {
            native_staging_apex_submit_session(
                submission.session_id,
                children,
                child_count,
                submission.rollback_id,
                u8::from(submission.is_rollback),
                u8::from(submission.has_rollback_enabled),
                error,
                capacity,
            )
        })
    }

    fn mark_staged_session_ready(&self, session_id: i32) -> Result<(), String> {
        call("mark staged APEX session ready", |error, capacity| unsafe {
            native_staging_apex_mark_session_ready(session_id, error, capacity)
        })
    }

    fn session(&self, session_id: i32) -> Result<Option<ApexSessionStatus>, String> {
        let mut collection = SessionCollection::default();
        call("query staged APEX session", |error, capacity| unsafe {
            native_staging_apex_get_session(
                session_id,
                (&mut collection as *mut SessionCollection).cast(),
                collect_session,
                error,
                capacity,
            )
        })?;
        if let Some(error) = collection.error {
            return Err(error);
        }
        if collection.sessions.len() != 1 {
            return Err(format!(
                "apexservice returned {} records for session {session_id}",
                collection.sessions.len()
            ));
        }
        let status = collection.sessions.pop().expect("length checked");
        Ok((status.state != ApexSessionState::Unknown).then_some(status))
    }

    fn sessions(&self) -> Result<Vec<ApexSessionStatus>, String> {
        let mut collection = SessionCollection::default();
        call("query staged APEX sessions", |error, capacity| unsafe {
            native_staging_apex_get_sessions(
                (&mut collection as *mut SessionCollection).cast(),
                collect_session,
                error,
                capacity,
            )
        })?;
        match collection.error {
            Some(error) => Err(error),
            None => Ok(collection.sessions),
        }
    }

    fn abort_staged_session(&self, session_id: i32) -> Result<(), String> {
        call("abort staged APEX session", |error, capacity| unsafe {
            native_staging_apex_abort_session(session_id, error, capacity)
        })
    }

    fn revert_active_sessions(&self) -> Result<(), String> {
        call("revert active APEX sessions", |error, capacity| unsafe {
            native_staging_apex_revert_active_sessions(error, capacity)
        })
    }

    fn mark_staged_session_successful(&self, session_id: i32) -> Result<(), String> {
        call(
            "mark staged APEX session successful",
            |error, capacity| unsafe {
                native_staging_apex_mark_session_successful(session_id, error, capacity)
            },
        )
    }

    fn mark_boot_completed(&self) -> Result<(), String> {
        call("mark apexd boot completed", |error, capacity| unsafe {
            native_staging_apex_mark_boot_completed(error, capacity)
        })
    }
}

fn slice_parts(values: &[i32]) -> (*const i32, usize) {
    if values.is_empty() {
        (std::ptr::null(), 0)
    } else {
        (values.as_ptr(), values.len())
    }
}

fn call(operation: &str, invoke: impl FnOnce(*mut c_char, usize) -> i32) -> Result<(), String> {
    let mut error: [c_char; ERROR_CAPACITY] = [0; ERROR_CAPACITY];
    let result = invoke(error.as_mut_ptr(), error.len());
    if result == 0 {
        return Ok(());
    }
    // SAFETY: the bridge NUL-terminates every non-empty error buffer before returning failure.
    let detail = unsafe { CStr::from_ptr(error.as_ptr()) }.to_string_lossy();
    if detail.is_empty() {
        Err(format!("{operation} failed ({result})"))
    } else {
        Err(format!("{operation} failed ({result}): {detail}"))
    }
}

#[derive(Default)]
struct SessionCollection {
    sessions: Vec<ApexSessionStatus>,
    error: Option<String>,
}

unsafe extern "C" fn collect_session(
    context: *mut c_void,
    session_id: i32,
    state_flags: u32,
    crashing_native_process: *const c_char,
    error_message: *const c_char,
) {
    let Some(collection) = context.cast::<SessionCollection>().as_mut() else {
        return;
    };
    if collection.error.is_some() {
        return;
    }
    match decode_session(
        session_id,
        state_flags,
        crashing_native_process,
        error_message,
    ) {
        Ok(session) => collection.sessions.push(session),
        Err(error) => collection.error = Some(error),
    }
}

fn decode_session(
    session_id: i32,
    state_flags: u32,
    crashing_native_process: *const c_char,
    error_message: *const c_char,
) -> Result<ApexSessionStatus, String> {
    let state = match state_flags {
        UNKNOWN => ApexSessionState::Unknown,
        // The frozen NativeStagingManager endpoint groups apexd VERIFIED and STAGED into its one
        // pre-activation state. Both are non-final (and therefore abortable); seeing either at
        // boot fails restoration before any APK is installed.
        VERIFIED | STAGED => ApexSessionState::Staged,
        ACTIVATED => ApexSessionState::Activated,
        REVERT_IN_PROGRESS => ApexSessionState::RevertInProgress,
        ACTIVATION_FAILED => ApexSessionState::ActivationFailed,
        SUCCESS => ApexSessionState::Success,
        REVERTED => ApexSessionState::Reverted,
        REVERT_FAILED => ApexSessionState::RevertFailed,
        _ => {
            return Err(format!(
                "apexservice returned invalid state flags {state_flags:#x} for session {session_id}"
            ))
        }
    };
    Ok(ApexSessionStatus {
        session_id,
        state,
        error_message: decode_string(error_message, "errorMessage", session_id)?,
        crashing_native_process: decode_string(
            crashing_native_process,
            "crashingNativeProcess",
            session_id,
        )?,
    })
}

fn decode_string(pointer: *const c_char, field: &str, session_id: i32) -> Result<String, String> {
    if pointer.is_null() {
        return Err(format!(
            "apexservice returned null {field} for session {session_id}"
        ));
    }
    // SAFETY: the callback is synchronous and the bridge supplies a live std::string::c_str().
    unsafe { CStr::from_ptr(pointer) }
        .to_str()
        .map(str::to_owned)
        .map_err(|_| format!("apexservice returned non-UTF-8 {field} for session {session_id}"))
}

extern "C" {
    fn native_staging_apex_is_supported() -> u8;
    fn native_staging_apex_ensure_ready(
        error_message: *mut c_char,
        error_message_size: usize,
    ) -> i32;
    fn native_staging_apex_submit_session(
        session_id: i32,
        child_session_ids: *const i32,
        child_session_count: usize,
        rollback_id: i32,
        is_rollback: u8,
        has_rollback_enabled: u8,
        error_message: *mut c_char,
        error_message_size: usize,
    ) -> i32;
    fn native_staging_apex_mark_session_ready(
        session_id: i32,
        error_message: *mut c_char,
        error_message_size: usize,
    ) -> i32;
    fn native_staging_apex_get_session(
        session_id: i32,
        context: *mut c_void,
        callback: unsafe extern "C" fn(*mut c_void, i32, u32, *const c_char, *const c_char),
        error_message: *mut c_char,
        error_message_size: usize,
    ) -> i32;
    fn native_staging_apex_get_sessions(
        context: *mut c_void,
        callback: unsafe extern "C" fn(*mut c_void, i32, u32, *const c_char, *const c_char),
        error_message: *mut c_char,
        error_message_size: usize,
    ) -> i32;
    fn native_staging_apex_abort_session(
        session_id: i32,
        error_message: *mut c_char,
        error_message_size: usize,
    ) -> i32;
    fn native_staging_apex_revert_active_sessions(
        error_message: *mut c_char,
        error_message_size: usize,
    ) -> i32;
    fn native_staging_apex_mark_session_successful(
        session_id: i32,
        error_message: *mut c_char,
        error_message_size: usize,
    ) -> i32;
    fn native_staging_apex_mark_boot_completed(
        error_message: *mut c_char,
        error_message_size: usize,
    ) -> i32;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CString;

    fn decode(flags: u32) -> Result<ApexSessionStatus, String> {
        let crash = CString::new("native-crash").unwrap();
        let error = CString::new("apex-error").unwrap();
        decode_session(42, flags, crash.as_ptr(), error.as_ptr())
    }

    #[test]
    fn maps_every_apexd_state_without_changing_diagnostics() {
        let cases = [
            (UNKNOWN, ApexSessionState::Unknown),
            (VERIFIED, ApexSessionState::Staged),
            (STAGED, ApexSessionState::Staged),
            (ACTIVATED, ApexSessionState::Activated),
            (REVERT_IN_PROGRESS, ApexSessionState::RevertInProgress),
            (ACTIVATION_FAILED, ApexSessionState::ActivationFailed),
            (SUCCESS, ApexSessionState::Success),
            (REVERTED, ApexSessionState::Reverted),
            (REVERT_FAILED, ApexSessionState::RevertFailed),
        ];
        for (flags, expected) in cases {
            let status = decode(flags).unwrap();
            assert_eq!(status.session_id, 42);
            assert_eq!(status.state, expected);
            assert_eq!(status.crashing_native_process, "native-crash");
            assert_eq!(status.error_message, "apex-error");
        }
    }

    #[test]
    fn malformed_or_ambiguous_state_fails_closed() {
        assert!(decode(0).is_err());
        assert!(decode(STAGED | ACTIVATED).is_err());
        assert!(decode(1 << 31).is_err());
    }

    #[test]
    fn null_diagnostic_strings_fail_closed() {
        let valid = CString::new("valid").unwrap();
        assert!(decode_session(42, STAGED, std::ptr::null(), valid.as_ptr()).is_err());
        assert!(decode_session(42, STAGED, valid.as_ptr(), std::ptr::null()).is_err());
    }
}
