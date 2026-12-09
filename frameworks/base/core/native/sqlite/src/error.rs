// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SQLite-owned failure classification retained until the original catch boundary.
//! This is not a replacement for the still-unfinished shared Throwable/stack transport.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_sqlite_error_class::DatabaseExceptionClass;

#[derive(Debug)]
pub(super) enum Error {
    Sqlite { code: i32, message: String },
    SqliteCause { message: String, cause: Box<Error> },
    Policy(String),
    IllegalArgument(String),
    Invalid(String),
    Other(String),
    Original(native_handler_runtime::CallbackFailure),
    DeclaredOriginal {
        class: DatabaseExceptionClass,
        original: native_handler_runtime::CallbackFailure,
        // The original Native diagnostic and recursive corruption fact remain available
        // to SQLite's error handler; neither is a replacement for Throwable getMessage.
        diagnostic: String,
        corrupt: bool,
    },
}
impl Error {
    // Foreign OpenHelper callbacks transfer only Frame-owned DatabaseError handles.
    // Primitive SQL errors have no APP vtable. Any original cause/readout does: retain
    // the actual image in the resident Runtime, recursively through SQLite wrapping.
    pub(super) fn retain_callback_source(&mut self, source: &native_application_abi::Reference) {
        match self {
            Self::Original(failure) | Self::DeclaredOriginal { original: failure, .. } =>
                *failure = failure.clone(),
            Self::SqliteCause { cause, .. } => cause.retain_callback_source(source),
            _ => {},
        }
    }
    #[cfg(target_os = "android")]
    pub(super) fn into_cursor_failure(self) -> crate::native_database_cursor::contract::CursorFailure {
        let class = self.exception_class();
        let message = match &self {
            Self::Sqlite { message, .. } | Self::SqliteCause { message, .. } |
            Self::Policy(message) | Self::IllegalArgument(message) |
            Self::Invalid(message) | Self::Other(message) => Some(message.to_utf16_vec()),
            // An original foreign exception's message is not its diagnostic Display text.
            Self::Original(_) | Self::DeclaredOriginal { .. } => None,
        };
        match self {
            Self::Original(original) =>
                crate::native_database_cursor::contract::CursorFailure::original(original),
            Self::DeclaredOriginal { original, .. } => {
                let mut failure = crate::native_database_cursor::contract::CursorFailure::original(original);
                failure.class = class;
                failure
            },
            Self::SqliteCause { cause, .. } => {
                let cause = cause.into_cursor_failure();
                let Some(retained) = native_throwable_sdk::retained_cause(&cause.original) else {
                    // Preserve this opaque original producer; never recreate its cause from Display.
                    return crate::native_database_cursor::contract::CursorFailure::original(cause.original);
                };
                super::cursor_exceptions::construct(class, message, Some(retained))
            },
            _error if class != DatabaseExceptionClass::Unknown => super::cursor_exceptions::construct(class, message, None),
            error => crate::native_database_cursor::contract::CursorFailure::original(native_handler_runtime::CallbackFailure::new(error)),
        }
    }
    pub(super) fn is_sqlite(&self) -> bool {
        self.exception_class().is_sqlite_exception()
    }
    pub(super) fn is_runtime_exception(&self) -> bool {
        match self {
            Self::Sqlite { .. } | Self::SqliteCause { .. } | Self::IllegalArgument(_) => true,
            Self::DeclaredOriginal { original: failure, .. } | Self::Original(failure) => native_throwable_sdk::borrowed_readout(failure)
                .map_or(false, |readout| readout.operations.runtime_exception),
            // Mixed legacy text categories have no producer declaration of Throwable type.
            Self::Invalid(_) | Self::Policy(_) | Self::Other(_) => cfg!(not(target_os = "android")),
        }
    }
    fn exception_class(&self) -> DatabaseExceptionClass {
        use DatabaseExceptionClass as Class;
        match self {
            Self::Sqlite { code, .. } => match code & 0xff {
                10 => Class::SqliteDiskIo,
                11 | 26 => Class::SqliteDatabaseCorrupt,
                19 => Class::SqliteConstraint,
                4 => Class::SqliteAbort,
                101 => Class::SqliteDone,
                13 => Class::SqliteFull,
                21 => Class::SqliteMisuse,
                3 => Class::SqliteAccessPerm,
                5 => Class::SqliteDatabaseLocked,
                6 => Class::SqliteTableLocked,
                8 => Class::SqliteReadOnlyDatabase,
                14 => Class::SqliteCantOpenDatabase,
                18 => Class::SqliteBlobTooBig,
                25 => Class::SqliteBindOrColumnIndexOutOfRange,
                7 => Class::SqliteOutOfMemory,
                20 => Class::SqliteDatatypeMismatch,
                9 => Class::OperationCanceled,
                _ => Class::Sqlite,
            },
            // SQLiteConnection.setLocaleFromConfiguration wraps a non-SQLite
            // RuntimeException in a *generic* SQLiteException, retaining the cause.
            Self::SqliteCause { .. } => Class::Sqlite,
            Self::IllegalArgument(_) => Class::IllegalArgument,
            Self::DeclaredOriginal { class, .. } => *class,
            Self::Original(original) => match native_throwable_sdk::catch_membership(original) {
                Some(native_throwable_sdk::CatchMembership::DatabaseException(class)) =>
                    Class::from_abi(i32::from(class)),
                Some(native_throwable_sdk::CatchMembership::IllegalArgument |
                    native_throwable_sdk::CatchMembership::NumberFormat) => Class::IllegalArgument,
                _ => Class::Unknown,
            },
            // These mixed/opaque producers do not retain a Java exception class.
            Self::Policy(_) | Self::Invalid(_) | Self::Other(_) => Class::Unknown,
        }
    }
    fn is_corrupt(&self) -> bool {
        match self {
            Self::Sqlite { code, .. } => matches!(code & 0xff, 11 | 26),
            Self::SqliteCause { cause, .. } => cause.is_corrupt(),
            Self::DeclaredOriginal { corrupt, .. } => *corrupt,
            Self::Original(original) => {
                let mut readout = native_throwable_sdk::borrowed_readout(original);
                while let Some(current) = readout {
                    let membership = unsafe { current.root() }
                        .and_then(|root| unsafe { root.description.as_ref() })
                        .and_then(|description| description.catch_membership());
                    if membership == Some(native_throwable_sdk::CatchMembership::DatabaseException(
                        DatabaseExceptionClass::SqliteDatabaseCorrupt as u8)) { return true; }
                    // The enclosing same failure owns the entire immutable cause chain.
                    // This mirrors the original loop, not a copied exception/class registry.
                    readout = unsafe { current.cause() }.ok().flatten();
                }
                false
            },
            _ => false,
        }
    }
    pub(super) fn into_handle(self) -> *mut std::ffi::c_void {
        #[cfg(target_os = "android")]
        let error = if matches!(&self, Self::Original(_) | Self::DeclaredOriginal { .. })
            || self.exception_class() == DatabaseExceptionClass::Unknown {
            self
        } else {
            // This is the original Native SQLite throw boundary. Capture once before
            // exporting DatabaseError; every SDK read then retains this same Throwable.
            let diagnostic = self.to_string();
            let corrupt = self.is_corrupt();
            let failure = self.into_cursor_failure();
            Self::DeclaredOriginal { class: failure.class, original: failure.original,
                diagnostic, corrupt }
        };
        #[cfg(not(target_os = "android"))]
        let error = self;
        Box::into_raw(Box::new(error)).cast()
    }
}
impl std::fmt::Display for Error {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Sqlite { message, .. } | Self::SqliteCause { message, .. } |
            Self::Policy(message) | Self::IllegalArgument(message) |
            Self::Invalid(message) | Self::Other(message) =>
                formatter.write_str(message),
            Self::Original(error) => std::fmt::Display::fmt(error, formatter),
            Self::DeclaredOriginal { diagnostic, .. } => formatter.write_str(diagnostic),
        }
    }
}
impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::SqliteCause { cause, .. } => Some(cause.as_ref()),
            Self::Original(error) | Self::DeclaredOriginal { original: error, .. } => Some(error),
            _ => None,
        }
    }
}
impl From<String> for Error { fn from(value: String) -> Self { Self::Other(value) } }
impl From<&str> for Error { fn from(value: &str) -> Self { Self::Other(value.to_owned()) } }

/// # Safety
/// Consumes one owned SQLite error handle, including its owned cause chain.
#[no_mangle]
pub unsafe extern "C" fn native_framework_sqlite_error_drop(raw: *mut std::ffi::c_void) {
    drop(Box::from_raw(raw.cast::<Error>()));
}
/// # Safety
/// Live borrowed SQLite error. The result is a private class ABI discriminant,
/// neither a raw SQLite result nor a DatabaseUtils Parcel exception code.
#[no_mangle]
pub unsafe extern "C" fn native_framework_sqlite_error_exception_class(raw: *const std::ffi::c_void,
    original: *mut *mut std::ffi::c_void) -> i32 {
    if let Some(output) = original.as_mut() {
        *output = match &*raw.cast::<Error>() {
            Error::Original(failure) | Error::DeclaredOriginal { original: failure, .. } =>
                failure.clone().into_owned_handle(),
            _ => std::ptr::null_mut(),
        };
    }
    (*raw.cast::<Error>()).exception_class() as i32
}
/// # Safety
/// Live borrowed SQLite error. Only explicitly classified original argument failures match;
/// the older mixed Invalid category must not be reinterpreted by message text.
#[no_mangle]
pub unsafe extern "C" fn native_framework_sqlite_error_is_illegal_argument(raw: *const std::ffi::c_void) -> bool {
    (*raw.cast::<Error>()).exception_class() == DatabaseExceptionClass::IllegalArgument
}
/// # Safety
/// Live borrowed SQLite error. Tests original CORRUPT/NOTADB classification through causes.
#[no_mangle]
pub unsafe extern "C" fn native_framework_sqlite_error_is_corrupt(raw: *const std::ffi::c_void) -> bool {
    (*raw.cast::<Error>()).is_corrupt()
}
/// # Safety
/// Live borrowed error and synchronous UTF-8 sink. No callback may unwind through C.
#[no_mangle]
pub unsafe extern "C" fn native_framework_sqlite_error_text(raw: *const std::ffi::c_void,
    context: *mut std::ffi::c_void, receive: unsafe extern "C" fn(*mut std::ffi::c_void, *const u8, usize)) {
    let text = (*raw.cast::<Error>()).to_string();
    receive(context, text.as_ptr(), text.len());
}
/// # Safety
/// Borrowed non-null valid UTF-8 text; returns one owned non-SQLite error.
/// Existing Context error descriptions do not thereby become fabricated SQL exceptions.
#[no_mangle]
pub unsafe extern "C" fn native_framework_sqlite_error_other(text: *const u8, length: usize,
    original: *mut std::ffi::c_void) -> *mut std::ffi::c_void {
    if !original.is_null() {
        return Error::Original(native_handler_runtime::CallbackFailure::from_owned_handle(original)).into_handle();
    }
    Error::Other(std::str::from_utf8(if length == 0 { &[] } else { std::slice::from_raw_parts(text, length) })
        .expect("SQLite non-SQL error ABI requires UTF-8").to_owned()).into_handle()
}
