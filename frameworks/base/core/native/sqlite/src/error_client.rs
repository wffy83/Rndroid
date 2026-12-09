// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Ownership of the original SQLite producer's error, not a client-local exception copy.
use super::DatabaseExceptionClass;
use std::{ffi::c_void, ptr::NonNull};
extern "C" {
    fn native_framework_sqlite_error_drop(raw: *mut c_void);
    fn native_framework_sqlite_error_exception_class(raw: *const c_void, original: *mut *mut c_void) -> i32;
    fn native_framework_sqlite_error_is_illegal_argument(raw: *const c_void) -> bool;
    fn native_framework_sqlite_error_is_corrupt(raw: *const c_void) -> bool;
    fn native_framework_sqlite_error_text(raw: *const c_void, context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u8, usize));
    fn native_framework_sqlite_error_other(text: *const u8, length: usize, original: *mut c_void) -> *mut c_void;
}
/// Unique SQLite owner error. SQL code/cause identity survives a callback handoff.
/// This does not yet supply the complete shared Throwable stack/formatting surface.
pub struct DatabaseError(NonNull<c_void>);
// Current producer variants are immutable owned Strings and an owned recursive cause.
unsafe impl Send for DatabaseError {}
unsafe impl Sync for DatabaseError {}
impl DatabaseError {
    /// # Safety
    /// Consumes one non-null owned error handle produced by this shared SQLite owner.
    pub unsafe fn from_owned(raw: *mut c_void) -> Self {
        Self(NonNull::new(raw).expect("failed SQLite operation must return its error"))
    }
    /// Transfers the same error and cause to an owner callback, without formatting or recapture.
    pub fn into_owned(self) -> *mut c_void {
        let raw = self.0.as_ptr();
        std::mem::forget(self);
        raw
    }
    /// Adapts an existing non-SQL Context error description without marking it as SQLException.
    pub fn other(message: &str) -> Self {
        unsafe { Self::from_owned(native_framework_sqlite_error_other(message.as_ptr(), message.len(), std::ptr::null_mut())) }
    }
    /// Preserves the Context's actual source through the existing OpenHelper error carrier.
    pub fn from_context(error: native_handler_runtime::CallbackFailure) -> Self {
        unsafe { Self::from_owned(native_framework_sqlite_error_other(std::ptr::null(), 0,
            error.into_owned_handle())) }
    }
    /// Retains an original non-SQL Context failure; ordinary SQLite errors remain in this owner.
    pub fn original_failure(&self) -> Option<native_handler_runtime::CallbackFailure> {
        let mut original = std::ptr::null_mut();
        unsafe { native_framework_sqlite_error_exception_class(self.0.as_ptr(), &mut original); }
        if original.is_null() { None } else { Some(unsafe {
            native_handler_runtime::CallbackFailure::from_owned_handle(original)
        }) }
    }
    /// Converts only at a real uncaught boundary, without replacing a Context Throwable.
    pub fn into_callback_failure(self) -> native_handler_runtime::CallbackFailure {
        self.original_failure().unwrap_or_else(|| native_handler_runtime::CallbackFailure::new(self))
    }
    /// Outer Java exception class retained by the SQLite owner. `Unknown` means
    /// the producer did not preserve enough metadata to classify the failure.
    pub fn exception_class(&self) -> DatabaseExceptionClass {
        DatabaseExceptionClass::from_abi(unsafe {
            native_framework_sqlite_error_exception_class(self.0.as_ptr(), std::ptr::null_mut())
        })
    }
    /// Original `catch (Exception)` membership when class metadata survived.
    /// `None` must not be treated as `true` for opaque producer failures.
    pub fn is_java_exception(&self) -> Option<bool> {
        if let Some(original) = self.original_failure().and_then(|failure| failure.uncaught()) {
            let readout = original.readout;
            let result = if readout.operations.java_error { Some(false) }
                else if readout.operations.runtime_exception { Some(true) } else { None };
            unsafe { original.error.destroy.expect("original error lease release")(original.error.payload); }
            result
        } else { self.exception_class().is_java_exception() }
    }
    /// Original DatabaseUtils exception code for a classified producer.
    /// The code is distinct from the SQLite result code and may coarsen a subclass.
    pub fn database_utils_parcel_code(&self) -> Option<i32> {
        self.exception_class().database_utils_parcel_code()
    }
    /// Original SQL exception catch category; never inferred from message text.
    pub fn is_sqlite(&self) -> bool { self.exception_class().is_sqlite_exception() }
    /// Original explicitly classified IllegalArgumentException, not a message heuristic.
    pub fn is_illegal_argument(&self) -> bool {
        unsafe { native_framework_sqlite_error_is_illegal_argument(self.0.as_ptr()) }
    }
    /// Original SQLiteDatabaseCorruptException.isCorruptException predicate, including causes.
    pub fn is_corrupt(&self) -> bool { unsafe { native_framework_sqlite_error_is_corrupt(self.0.as_ptr()) } }
    /// Complete message, with no fixed-size error-buffer truncation or NUL terminator contract.
    pub fn message(&self) -> String {
        let mut bytes = Vec::<u8>::new();
        unsafe extern "C" fn receive(raw: *mut c_void, value: *const u8, length: usize) {
            (*raw.cast::<Vec<u8>>()).extend_from_slice(std::slice::from_raw_parts(value, length));
        }
        unsafe { native_framework_sqlite_error_text(self.0.as_ptr(),
            (&mut bytes as *mut Vec<u8>).cast(), receive); }
        String::from_utf8(bytes).expect("SQLite error owner emits UTF-8")
    }
}
impl Drop for DatabaseError {
    fn drop(&mut self) { unsafe { native_framework_sqlite_error_drop(self.0.as_ptr()); } }
}
impl std::fmt::Display for DatabaseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(&self.message()) }
}
impl std::fmt::Debug for DatabaseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("DatabaseError").field(&self.message()).finish()
    }
}
impl std::error::Error for DatabaseError {}
