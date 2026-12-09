// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The exception class produced by the original Framework SQLite owner.
//! These are private ABI discriminants, not SQLite result or DatabaseUtils Parcel codes.

/// The outer Java exception class corresponding to a classified SQLite-owner failure.
/// `Unknown` preserves an opaque producer rather than guessing whether it was an
/// Exception or an Error from its display text.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(i32)]
pub enum DatabaseExceptionClass {
    /// The producer did not retain its original Java exception class.
    Unknown = 0,
    /// `android.database.sqlite.SQLiteException`.
    Sqlite = 1,
    /// `android.database.sqlite.SQLiteDiskIOException`.
    SqliteDiskIo = 2,
    /// `android.database.sqlite.SQLiteDatabaseCorruptException`.
    SqliteDatabaseCorrupt = 3,
    /// `android.database.sqlite.SQLiteConstraintException`.
    SqliteConstraint = 4,
    /// `android.database.sqlite.SQLiteAbortException`.
    SqliteAbort = 5,
    /// `android.database.sqlite.SQLiteDoneException`.
    SqliteDone = 6,
    /// `android.database.sqlite.SQLiteFullException`.
    SqliteFull = 7,
    /// `android.database.sqlite.SQLiteMisuseException`.
    SqliteMisuse = 8,
    /// `android.database.sqlite.SQLiteAccessPermException`.
    SqliteAccessPerm = 9,
    /// `android.database.sqlite.SQLiteDatabaseLockedException`.
    SqliteDatabaseLocked = 10,
    /// `android.database.sqlite.SQLiteTableLockedException`.
    SqliteTableLocked = 11,
    /// `android.database.sqlite.SQLiteReadOnlyDatabaseException`.
    SqliteReadOnlyDatabase = 12,
    /// `android.database.sqlite.SQLiteCantOpenDatabaseException`.
    SqliteCantOpenDatabase = 13,
    /// `android.database.sqlite.SQLiteBlobTooBigException`.
    SqliteBlobTooBig = 14,
    /// `android.database.sqlite.SQLiteBindOrColumnIndexOutOfRangeException`.
    SqliteBindOrColumnIndexOutOfRange = 15,
    /// `android.database.sqlite.SQLiteOutOfMemoryException`, which is an Exception.
    SqliteOutOfMemory = 16,
    /// `android.database.sqlite.SQLiteDatatypeMismatchException`.
    SqliteDatatypeMismatch = 17,
    /// `android.os.OperationCanceledException`, produced for SQLITE_INTERRUPT.
    OperationCanceled = 18,
    /// `java.lang.IllegalArgumentException` from an explicit owner producer.
    IllegalArgument = 19,
}

impl DatabaseExceptionClass {
    /// Decode a borrowed owner C ABI result; an invalid discriminant is an ABI error.
    pub fn from_abi(value: i32) -> Self {
        Self::try_from_abi(value)
            .unwrap_or_else(|| panic!("unknown SQLite exception class ABI discriminant: {value}"))
    }

    /// Decode an untrusted transport field without claiming an unknown class.
    pub fn try_from_abi(value: i32) -> Option<Self> {
        match value {
            0 => Some(Self::Unknown),
            1 => Some(Self::Sqlite),
            2 => Some(Self::SqliteDiskIo),
            3 => Some(Self::SqliteDatabaseCorrupt),
            4 => Some(Self::SqliteConstraint),
            5 => Some(Self::SqliteAbort),
            6 => Some(Self::SqliteDone),
            7 => Some(Self::SqliteFull),
            8 => Some(Self::SqliteMisuse),
            9 => Some(Self::SqliteAccessPerm),
            10 => Some(Self::SqliteDatabaseLocked),
            11 => Some(Self::SqliteTableLocked),
            12 => Some(Self::SqliteReadOnlyDatabase),
            13 => Some(Self::SqliteCantOpenDatabase),
            14 => Some(Self::SqliteBlobTooBig),
            15 => Some(Self::SqliteBindOrColumnIndexOutOfRange),
            16 => Some(Self::SqliteOutOfMemory),
            17 => Some(Self::SqliteDatatypeMismatch),
            18 => Some(Self::OperationCanceled),
            19 => Some(Self::IllegalArgument),
            _ => None,
        }
    }

    /// Java `instanceof SQLiteException`, testing the outer class only.
    pub fn is_sqlite_exception(self) -> bool {
        !matches!(self, Self::Unknown | Self::OperationCanceled | Self::IllegalArgument)
    }

    /// Java `instanceof Exception` when the producer retained enough class metadata.
    /// An opaque class may be an Exception or an Error; it must not be guessed.
    pub fn is_java_exception(self) -> Option<bool> {
        if self == Self::Unknown { None } else { Some(true) }
    }

    /// Code used by `DatabaseUtils.writeExceptionToParcel`, not a SQLite result code.
    /// Other/opaque exceptions require their own original Parcel fallback semantics.
    pub fn database_utils_parcel_code(self) -> Option<i32> {
        match self {
            Self::Unknown => None,
            Self::IllegalArgument => Some(2),
            Self::SqliteAbort => Some(4),
            Self::SqliteConstraint => Some(5),
            Self::SqliteDatabaseCorrupt => Some(6),
            Self::SqliteFull => Some(7),
            Self::SqliteDiskIo => Some(8),
            Self::OperationCanceled => Some(11),
            _ => Some(9),
        }
    }

    /// Class constructed by `DatabaseUtils.readExceptionFromParcel` for this code.
    pub fn from_database_utils_parcel_code(code: i32) -> Option<Self> {
        match code {
            2 => Some(Self::IllegalArgument),
            4 => Some(Self::SqliteAbort),
            5 => Some(Self::SqliteConstraint),
            6 => Some(Self::SqliteDatabaseCorrupt),
            7 => Some(Self::SqliteFull),
            8 => Some(Self::SqliteDiskIo),
            9 => Some(Self::Sqlite),
            11 => Some(Self::OperationCanceled),
            _ => None,
        }
    }
}


impl DatabaseExceptionClass {
    /// Original declaring binary name, shared by the SQLite producer and its wire decoder.
    /// Unknown is not a substitute class or proof that an opaque failure is an Exception.
    pub const fn binary_name(self) -> Option<&'static str> {
        Some(match self {
            Self::Sqlite => "android.database.sqlite.SQLiteException",
            Self::SqliteDiskIo => "android.database.sqlite.SQLiteDiskIOException",
            Self::SqliteDatabaseCorrupt => "android.database.sqlite.SQLiteDatabaseCorruptException",
            Self::SqliteConstraint => "android.database.sqlite.SQLiteConstraintException",
            Self::SqliteAbort => "android.database.sqlite.SQLiteAbortException",
            Self::SqliteDone => "android.database.sqlite.SQLiteDoneException",
            Self::SqliteFull => "android.database.sqlite.SQLiteFullException",
            Self::SqliteMisuse => "android.database.sqlite.SQLiteMisuseException",
            Self::SqliteAccessPerm => "android.database.sqlite.SQLiteAccessPermException",
            Self::SqliteDatabaseLocked => "android.database.sqlite.SQLiteDatabaseLockedException",
            Self::SqliteTableLocked => "android.database.sqlite.SQLiteTableLockedException",
            Self::SqliteReadOnlyDatabase => "android.database.sqlite.SQLiteReadOnlyDatabaseException",
            Self::SqliteCantOpenDatabase => "android.database.sqlite.SQLiteCantOpenDatabaseException",
            Self::SqliteBlobTooBig => "android.database.sqlite.SQLiteBlobTooBigException",
            Self::SqliteBindOrColumnIndexOutOfRange => "android.database.sqlite.SQLiteBindOrColumnIndexOutOfRangeException",
            Self::SqliteOutOfMemory => "android.database.sqlite.SQLiteOutOfMemoryException",
            Self::SqliteDatatypeMismatch => "android.database.sqlite.SQLiteDatatypeMismatchException",
            Self::OperationCanceled => "android.os.OperationCanceledException",
            Self::IllegalArgument => "java.lang.IllegalArgumentException",
            Self::Unknown => return None,
        })
    }
    /// ParcelableException's finite wire names for the 17 real SQLite constructors.
    /// This is decoding, never local catch classification or a registering factory.
    pub fn from_parcel_name(name: &[u16]) -> Option<Self> {
        (1..=17).filter_map(Self::try_from_abi).find(|kind|
            name.iter().copied().eq(kind.binary_name().expect("known SQLite producer").encode_utf16()))
    }
}

/// Original SQLiteException/SQLException message/cause construction shared by the
/// actual cursor producer and ParcelableException. This same Framework-owned rlib
/// contains no database, cursor, connection, global state or copied SQLite engine.
/// Holding table: cause / transferred member / actual original error / constructor
/// failure or final shared fields drop. Message and the original same-build Core
/// constructor are borrowed only through this call; no constructor is registered or stored.
/// # Safety
/// `construct` must supply the original Core exception_fields implementation. A cause
/// transfers one valid resident original reference under that constructor's contract.
#[cfg(target_os = "android")]
pub unsafe fn exception_fields(class: DatabaseExceptionClass, message: Option<&[u16]>,
    cause: Option<native_throwable_print_abi::Cause>,
    construct: for<'a> unsafe fn(native_throwable_text_abi::ExceptionClass,
        native_throwable_text_abi::ExceptionMessage<'a>, Option<native_throwable_print_abi::Cause>,
        bool, bool) -> native_throwable_sdk::ConstructorResult)
    -> Result<native_handler_runtime::CallbackFailure, native_handler_runtime::CallbackFailure> {
    use native_throwable_text_abi::CatchMembership;
    use native_throwable_text_abi::{ExceptionClass, ExceptionMessage};
    let Some(name) = class.binary_name() else {
        if let Some(cause) = cause { if let Some(release) = cause.release { unsafe { release(cause.context); } } }
        return Err(native_handler_runtime::CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Unsupported, "opaque SQLite producer has no declared constructor")));
    };
    let result = unsafe { construct(ExceptionClass { name, runtime: true,
        membership: if class == DatabaseExceptionClass::IllegalArgument { CatchMembership::IllegalArgument }
            else { CatchMembership::DatabaseException(class as u8) },
        parcel_code: if class == DatabaseExceptionClass::IllegalArgument { -3 } else { 0 },
        dead_system: false }, ExceptionMessage::Direct(message), cause, true, true) };
    unsafe { native_throwable_sdk::from_constructor(result) }.map(|value| value.into_callback_failure())
}
