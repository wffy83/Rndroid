// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ContentResolver's process-local C boundary. Views are borrowed for the synchronous call;
//! resolver handles and explicitly transferred exception handles carry one owned reference.
#![allow(missing_docs)]
use std::ffi::c_void;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Bytes {
    pub data: *const u8,
    pub len: usize,
}

#[repr(C)]
pub struct Utf16String {
    pub data: *const u16,
    pub len: usize,
    pub is_null: bool,
}

#[repr(C)]
pub struct Value {
    // 0 null, 1 string, 2 integer, 3 float, 4 boolean, 5 blob, 6 String[], 7 MemoryIntArray,
    // 8 ParcelableList, 9 RemoteCallback (one-Binder body), 10 IBinder, 11 int[], 12 Parcelable.
    pub kind: u32,
    pub bytes: Bytes,
    pub integer: i64,
    pub float: f64,
    pub boolean: bool,
    pub strings: *const Utf16String,
    pub strings_len: usize,
    /// Borrowed handle to the one shared MemoryIntArray owner, retained by receiver.
    pub memory_int_array: *mut c_void,
    /// Borrowed same shared Bundle ArrayList; retained before this synchronous view returns.
    pub parcelable_list: *const c_void,
    /// Borrowed AIBinder for the original RemoteCallback Parcelable body. Receiver retains
    /// it before this synchronous call returns. This extends the existing Bundle API layout.
    pub remote_callback: *mut c_void,
    /// Borrowed original IBinder for kind10, with no Parcelable envelope.
    pub binder: *mut c_void,
    /// Same logical Frame holder for a local Binder object. Exactly one of
    /// binder/binder_logical is nonnull; the receiver retains the holder before return.
    pub binder_logical: *const native_binder_constructor_abi::Reference,
    /// Borrowed constructor-issued local subclass, retained synchronously.
    pub binder_declaration: *const native_binder_constructor_abi::Declaration,
    /// Kind11 original int[]; readable elements borrowed until the synchronous call returns.
    pub integers: *const i32,
    /// Number of readable original int[] elements.
    pub integers_len: usize,
    /// Original kind12 object and its declaring operations, synchronously borrowed.
    pub parcelable: *const native_bundle_object_abi::ParcelableReference,
}

#[repr(C)]
pub struct NamedValue {
    pub name: Bytes,
    pub value: Value,
}

#[repr(C)]
pub struct Call {
    pub authority: Bytes,
    pub method: Bytes,
    pub argument: Bytes,
    pub has_argument: bool,
    pub extras: *const NamedValue,
    pub extras_len: usize,
    pub has_extras: bool,
}

#[repr(C)]
pub struct CallResult {
    pub values: *const NamedValue,
    pub values_len: usize,
    pub has_values: bool,
    pub generation: u64,
}

/// Borrowed original Context attribution. Provider operations use the attribution of the
/// current read, not the Context which first populated Settings' static provider holder.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Attribution {
    pub pid: i32,
    pub uid: u32,
    pub package: Bytes,
    pub tag: Bytes,
    pub has_tag: bool,
}

#[repr(C)]
pub struct Query {
    pub uri: Bytes,
    pub projection: *const Bytes,
    pub projection_len: usize,
    pub has_projection: bool,
    pub arguments: *const NamedValue,
    pub arguments_len: usize,
    pub has_arguments: bool,
}

#[repr(C)]
pub struct QueryRow {
    pub values: *const Value,
    pub values_len: usize,
}

#[repr(C)]
pub struct QueryResult {
    pub columns: *const Bytes,
    pub columns_len: usize,
    pub rows: *const QueryRow,
    pub rows_len: usize,
    pub generation: u64,
}

/// Borrowed original SQL query overload. Nullable arrays and their nullable UTF-16
/// elements remain distinct from empty arrays and empty Strings.
#[cfg(target_os = "android")]
#[repr(C)]
pub struct CursorQuery {
    pub uri: *const native_uri_abi::UriReference,
    pub projection: *const Utf16String,
    pub projection_len: usize,
    pub has_projection: bool,
    pub selection: Utf16String,
    pub selection_args: *const Utf16String,
    pub selection_args_len: usize,
    pub has_selection_args: bool,
    pub sort_order: Utf16String,
}
/// Original SQL delete overload, with nullable selection and nullable String[] elements.
#[cfg(target_os = "android")]
#[repr(C)]
pub struct Delete {
    /// Borrowed same non-null URI argument, retained by a storing receiver.
    pub uri: *const native_uri_abi::UriReference,
    /// Original nullable SQL selection.
    pub selection: Utf16String,
    /// Borrowed original nullable selectionArgs array.
    pub selection_args: *const Utf16String,
    /// Number of elements, not String byte lengths.
    pub selection_args_len: usize,
    /// Distinguishes a null array from an empty one.
    pub has_selection_args: bool,
}
/// A null view is the original nullable Cursor result. A non-null view transfers
/// one reference to the same Framework Cursor, not a row snapshot.
#[cfg(target_os = "android")]
pub type CursorReceiver = unsafe extern "C" fn(*mut c_void,
    *const native_database_cursor_abi::CursorReference);
/// A nullable Uri borrowed synchronously; the receiver retains this same object.
#[cfg(target_os = "android")]
pub type UriReceiver = unsafe extern "C" fn(*mut c_void,
    *const native_uri_abi::UriReference);

pub const INVALID_URI: u32 = 1;
pub const INVALID_ATTRIBUTION: u32 = 2;
pub const INVALID_USER: u32 = 3;
pub const PROVIDER_NOT_FOUND: u32 = 4;
pub const PROVIDER_NOT_READY: u32 = 5;
pub const PROVIDER_DEAD: u32 = 6;
pub const NULL_POINTER: u32 = 7;
pub const PERMISSION_DENIED: u32 = 8;
pub const OPERATION: u32 = 9;
pub const ORIGINAL: u32 = 10;
pub const REMOTE_OBSERVER: u32 = 11;
pub const NOTIFICATION_STATUS: u32 = 12;
pub const REMOTE_PROVIDER: u32 = 13;
pub const DATABASE: u32 = 14;
pub const DATABASE_TRANSPORT: u32 = 15;

#[repr(C)]
pub struct Error {
    pub kind: u32,
    pub detail: Bytes,
    pub user_id: i32,
    // Pure SQLite owner exception-class ABI discriminant, not a result/Parcel code.
    pub database_class: i32,
    pub has_database_message: bool,
    // Original transfers a CallbackFailure owner handle. Status variants carry the NDK
    // fields plus the original LocalException object/readout, never a Rust Status object.
    pub failure: *mut c_void,
    pub exception: i32,
    pub transaction: i32,
    pub service_specific: i32,
    pub request_size: i32,
    pub has_request_size: bool,
    pub object: *mut c_void,
    pub readout: *const c_void,
    pub retain: Option<unsafe extern "C" fn(*mut c_void)>,
    pub release: Option<unsafe extern "C" fn(*mut c_void)>,
}

// A null result means the provider returned null, distinct from a null values bundle.
pub type ResultReceiver = unsafe extern "C" fn(*mut c_void, *const CallResult);
pub type QueryResultReceiver = unsafe extern "C" fn(*mut c_void, *const QueryResult);
pub type ErrorReceiver = unsafe extern "C" fn(*mut c_void, *const Error);

/// The lease is allocated by the original resolver image; the Settings shared DSO owns only
/// this retained capability, never a copy of ContentResolver's provider map or endpoint.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Provider {
    pub data: *const c_void,
    pub retain: unsafe extern "C" fn(*const c_void),
    pub release: unsafe extern "C" fn(*const c_void),
    /// ContentProviderClient.release(): closes this same object once, distinct from dropping
    /// a reference. Errors retain the producer's original lease and pre-error partial state.
    // API: M:android.content.ContentProviderClient#release()
    pub close: unsafe extern "C" fn(*const c_void, *mut bool, *mut c_void, ErrorReceiver),
    pub call: unsafe extern "C" fn(*const c_void, *const Attribution, *const Call,
        *mut c_void, ResultReceiver, ErrorReceiver),
    pub query: unsafe extern "C" fn(*const c_void, *const Attribution, *const Query,
        *mut c_void, QueryResultReceiver, ErrorReceiver),
    /// Original SQL query with cancellationSignal=null and this client's captured attribution.
    // API: M:android.content.ContentProviderClient#query(android.net.Uri,String[],String,String[],String)
    #[cfg(target_os = "android")]
    pub query_cursor: unsafe extern "C" fn(*const c_void, *const CursorQuery,
        *mut c_void, CursorReceiver) -> native_database_cursor_abi::Failure,
    /// Original captured-attribution MIME query on this exact ContentProviderClient.
    // API: M:android.content.ContentProviderClient#getType(android.net.Uri)
    #[cfg(target_os = "android")]
pub get_type: unsafe extern "C" fn(*const c_void, *const native_uri_abi::UriReference,
        *mut c_void, native_database_cursor_abi::TextReceiver) -> native_database_cursor_abi::Failure,
    /// Original nullable ContentValues insert on this client's captured attribution.
    // API: M:android.content.ContentProviderClient#insert(android.net.Uri,android.content.ContentValues)
    #[cfg(target_os = "android")]
    pub insert: unsafe extern "C" fn(*const c_void, *const native_uri_abi::UriReference, *const native_content_values_abi::Reference,
        *mut c_void, UriReceiver) -> native_database_cursor_abi::Failure,
    /// Original delete SQL overload, not the legacy generic mutation carrier.
    // API: M:android.content.ContentProviderClient#delete(android.net.Uri,String,String[])
    #[cfg(target_os = "android")]
    pub delete: unsafe extern "C" fn(*const c_void, *const Delete, *mut i32)
        -> native_database_cursor_abi::Failure,
}

pub type ProviderReceiver = unsafe extern "C" fn(*mut c_void, Provider);
/// A null pointer is the original successful absent provider acquisition. A non-null view
/// transfers one Provider lease; the receiver consumes the fields synchronously.
pub type NullableProviderReceiver = unsafe extern "C" fn(*mut c_void, *const Provider);
pub type AttributionReceiver = unsafe extern "C" fn(*mut c_void, Attribution);

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Resolver {
    /// Static identity of the issuing object layout.
    pub issuer: *const c_void,
    pub data: *const c_void,
    pub retain: unsafe extern "C" fn(*const c_void),
    pub release: unsafe extern "C" fn(*const c_void),
    pub attribution: unsafe extern "C" fn(*const c_void, *mut c_void, AttributionReceiver),
    pub call: unsafe extern "C" fn(*const c_void, i32, *const Call, *mut c_void,
        ResultReceiver, ErrorReceiver),
    pub acquire_stable: unsafe extern "C" fn(*const c_void, Bytes, i32, *mut c_void,
        ProviderReceiver, ErrorReceiver),
    // API: M:android.content.ContentResolver#acquireContentProviderClient(android.net.Uri)
    #[cfg(target_os = "android")]
    pub acquire_provider_client: unsafe extern "C" fn(*const c_void, *const native_uri_abi::UriReference, *mut c_void,
        NullableProviderReceiver, ErrorReceiver),
    /// Original force-execution/stable-wrapper SQL query on this Context resolver.
    // API: M:android.content.ContentResolver#query(android.net.Uri,String[],String,String[],String)
    #[cfg(target_os = "android")]
    pub query_cursor: unsafe extern "C" fn(*const c_void, *const CursorQuery,
        *mut c_void, CursorReceiver) -> native_database_cursor_abi::Failure,
}

pub type ResolverReceiver = unsafe extern "C" fn(*mut c_void, Resolver);
