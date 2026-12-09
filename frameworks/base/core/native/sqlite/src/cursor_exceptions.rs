// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original SQLite exception constructors used by SQLiteCursor and DatabaseUtils' reader.
//! Description/capture/cause fields are the existing shared core-oj Throwable, not SQL state.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
use crate::native_database_cursor::contract::CursorFailure;
use native_sqlite_error_class::DatabaseExceptionClass as Class;
use native_throwable_print_abi::Cause;

pub(super) fn construct(class: Class, message: Option<Vec<u16>>, cause: Option<Cause>) -> CursorFailure {
    match unsafe { native_sqlite_error_class::exception_fields(class, message.as_deref(), cause,
        native_core_oj::native_throwable_text::platform_constructors::exception_fields) } {
        Ok(original) => CursorFailure { class, message, original },
        // Capture/message construction failure never gains the requested SQLite category.
        Err(original) => CursorFailure::original(original),
    }
}
pub(super) fn reader_exception(class: Class, message: Option<Vec<u16>>) -> CursorFailure {
    construct(class, message, None)
}
