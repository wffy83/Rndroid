// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original stateless listener Status projection; no class policy or listener state here.
use super::listener_abi::{ErrorSink, View};
use binder::Status;
use std::ffi::c_void;
// Status fields and the original local Throwable lifetime cross C ABI; no Rust layout does.
/// Emits the original error fields, transferring its same local-exception reference.
/// # Safety
/// The synchronous error sink remains valid and consumes any transferred reference.
pub unsafe fn report(result: binder::Result<()>, sink: ErrorSink) -> bool {
    let Err(error) = result else { return true; };
    let (object, readout, retain, release) = match error.local_exception().cloned() {
        Some(exception) => {
            let (a, b, c, d) = exception.into_raw_parts();
            (a, b, Some(c), Some(d))
        }
        None => (std::ptr::null_mut(), std::ptr::null(), None, None),
    };
    let message = error.exception_message();
    (sink.set)(
        sink.context,
        error.exception_code() as i32,
        error.raw_transaction_error(),
        error.service_specific_error(),
        View::of(&message),
        error.transaction_request_size().unwrap_or(0),
        error.transaction_request_size().is_some(),
        object,
        readout,
        retain,
        release,
    );
    false
}
unsafe extern "C" fn receive_error(
    raw: *mut c_void,
    exception: i32,
    transaction: i32,
    specific: i32,
    message: View,
    size: i32,
    has_size: bool,
    object: *mut c_void,
    readout: *const c_void,
    retain: Option<unsafe extern "C" fn(*mut c_void)>,
    release: Option<unsafe extern "C" fn(*mut c_void)>,
) {
    let mut status = Status::from_ndk_fields(
        exception,
        transaction,
        specific,
        Some(message.text()),
        has_size.then_some(size),
    );
    if !object.is_null() {
        status = status.with_local_exception(binder::LocalException::from_owned(
            object,
            readout,
            retain.unwrap(),
            release.unwrap(),
        ));
    }
    *raw.cast::<Option<Status>>() = Some(status);
}
/// Receives the original operation Status and retains its original Throwable identity.
pub fn invoke(call: impl FnOnce(ErrorSink) -> bool) -> binder::Result<()> {
    let mut error: Option<Status> = None;
    if call(ErrorSink {
        context: (&mut error as *mut Option<Status>).cast(),
        set: receive_error,
    }) {
        Ok(())
    } else {
        Err(error.expect("DeviceConfig C ABI error producer"))
    }
}

