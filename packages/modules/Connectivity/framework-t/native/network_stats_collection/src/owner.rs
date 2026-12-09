// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Framework-t's original network identity/history/collection value owner.
//! The exported ABI contains only opaque leases, scalars and synchronous byte callbacks.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
mod collection;
mod history;
mod identity;

use collection::NetworkStatsCollection;
use identity::{Identity, IdentitySet};
use crate::{DataInputFailure, DataInputStream, DataOutputFailure, DataOutputStream};
use native_handler_runtime::CallbackFailure;
use crate::native_system_time::current_time_millis;
use native_throwable_print_abi::{
    BorrowedException, CallResult, Cause, FormatCode,
};
use std::ffi::c_void;
use std::slice;
use std::sync::{Arc, Mutex, Weak};

#[derive(Clone, Copy, Default)]
#[repr(C)]
/// Five original NetworkStats.Entry counters passed by value across the owner C ABI.
pub struct UsageData {
    rx_bytes: i64,
    rx_packets: i64,
    tx_bytes: i64,
    tx_packets: i64,
    operations: i64,
}

impl UsageData {
    fn is_negative(self) -> bool {
        self.rx_bytes < 0
            || self.rx_packets < 0
            || self.tx_bytes < 0
            || self.tx_packets < 0
            || self.operations < 0
    }
    fn is_empty(self) -> bool {
        self.rx_bytes == 0
            && self.rx_packets == 0
            && self.tx_bytes == 0
            && self.tx_packets == 0
            && self.operations == 0
    }
}

pub(crate) enum Failure {
    Protocol(String),
    IllegalArgument(&'static str),
    NullPointer(&'static str),
    NullPointerNoMessage,
    ConcurrentModification,
    Arithmetic(&'static str),
    IndexOutOfBounds,
    Allocation,
    Stream,
    Foreign {
        kind: u32,
        message: Option<String>,
        cause: Cause,
    },
    ForeignMetadata {
        kind: u32,
        message: Option<String>,
    },
}
impl Failure {
    fn kind(&self) -> u32 {
        match self {
            Self::Protocol(_) => 2,
            Self::IllegalArgument(_) => 3,
            Self::NullPointer(_) | Self::NullPointerNoMessage => 4,
            Self::ConcurrentModification => 10,
            Self::Arithmetic(_) => 5,
            Self::IndexOutOfBounds => 8,
            Self::Allocation => 6,
            Self::Stream => 7,
            Self::Foreign { kind, .. } | Self::ForeignMetadata { kind, .. } => *kind,
        }
    }
    fn message(&self) -> Option<&str> {
        match self {
            Self::Protocol(s) => Some(s),
            Self::IllegalArgument(s) | Self::NullPointer(s) | Self::Arithmetic(s) => Some(s),
            Self::Foreign { message, .. } | Self::ForeignMetadata { message, .. } => {
                message.as_deref()
            }
            _ => None,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
/// Synchronous DataInput callback used only while a Collection read is active.
pub struct ReadOps {
    context: *mut c_void,
    read: unsafe extern "C" fn(*mut c_void, *mut u8, usize) -> i32,
    read_byte: unsafe extern "C" fn(*mut c_void) -> i32,
}
#[repr(C)]
#[derive(Clone, Copy)]
/// Synchronous DataOutput callbacks used only while a Collection write is active.
pub struct WriteOps {
    context: *mut c_void,
    write: unsafe extern "C" fn(*mut c_void, *const u8, usize) -> bool,
    write_byte: unsafe extern "C" fn(*mut c_void, u8) -> bool,
    flush: unsafe extern "C" fn(*mut c_void) -> bool,
}
pub(crate) struct Reader {
    stream: DataInputStream,
    source: ReadOps,
}

fn upstream_failure(original: Option<(u32, CallbackFailure)>) -> Failure {
    let Some((kind, original)) = original else {
        return Failure::Stream;
    };
    let message = native_throwable_sdk::borrowed_readout(&original)
        .and_then(|readout| {
            let root = unsafe { readout.root()? };
            let description = unsafe { &*root.description };
            description.message().map(String::from_utf16_lossy)
        });
    let cause = native_throwable_sdk::retained_cause(&original)
        .expect("original Data stream exception");
    Failure::Foreign { kind, message, cause }
}

fn input_failure(error: DataInputFailure) -> Failure {
    upstream_failure(error.into_owner_failure())
}

impl Reader {
    fn u8(&mut self) -> Result<u8, Failure> {
        let source = self.source;
        self.stream.read_byte(|| unsafe { (source.read_byte)(source.context) }).map_err(input_failure)
    }

    fn i32(&mut self) -> Result<i32, Failure> {
        let source = self.source;
        self.stream.read_int(|bytes| source.read_into(bytes)).map_err(input_failure)
    }

    fn i64(&mut self) -> Result<i64, Failure> {
        let source = self.source;
        self.stream.read_long(|bytes| source.read_into(bytes)).map_err(input_failure)
    }

    fn utf(&mut self) -> Result<Vec<u16>, Failure> {
        let source = self.source;
        self.stream.read_utf(|bytes| source.read_into(bytes)).map_err(input_failure)
    }
}

impl ReadOps {
    fn read_into(&self, bytes: &mut [u8]) -> i32 {
        unsafe { (self.read)(self.context, bytes.as_mut_ptr(), bytes.len()) }
    }
}

pub(crate) struct Writer {
    stream: DataOutputStream,
    source: WriteOps,
}

fn output_failure(error: DataOutputFailure) -> Failure {
    upstream_failure(error.into_owner_failure())
}

impl Writer {
    fn u8(&mut self, value: u8) -> Result<(), Failure> {
        let source = self.source;
        self.stream.write_byte(value, |byte| source.write_byte(byte)).map_err(output_failure)
    }

    fn i32(&mut self, value: i32) -> Result<(), Failure> {
        let source = self.source;
        self.stream.write_int(value, |byte| source.write_byte(byte)).map_err(output_failure)
    }

    fn i64(&mut self, value: i64) -> Result<(), Failure> {
        let source = self.source;
        self.stream.write_long(value, |bytes| source.write_bytes(bytes)).map_err(output_failure)
    }

    fn utf(&mut self, value: &[u16]) -> Result<(), Failure> {
        let source = self.source;
        self.stream.write_utf(value, |bytes| source.write_bytes(bytes)).map_err(output_failure)
    }

    fn flush(&mut self) -> Result<(), Failure> {
        let source = self.source;
        if unsafe { (source.flush)(source.context) } { Ok(()) } else { Err(Failure::Stream) }
    }
}

impl WriteOps {
    fn write_byte(&self, value: u8) -> bool {
        unsafe { (self.write_byte)(self.context, value) }
    }

    fn write_bytes(&self, bytes: &[u8]) -> bool {
        unsafe { (self.write)(self.context, bytes.as_ptr(), bytes.len()) }
    }
}

type IdentityLease = Arc<Mutex<IdentitySet>>;
type CollectionLease = Arc<Mutex<NetworkStatsCollection>>;
type CollectionWeak = Weak<Mutex<NetworkStatsCollection>>;

/// Owner-held error and its original throwable lease; fields never cross the C ABI.
pub struct ErrorRecord {
    failure: Failure,
    local: Option<native_handler_runtime::CallbackFailure>,
    original: Option<Cause>,
}
// One transferred ErrorRecord owns an immutable failure and a retained Throwable lease.
// Locally captured leaves are Arc-backed with a synchronized suppression list; foreign
// DataInput/Output causes carry their independently retained, immutable owner leaves.
// Readout/description only borrow through the live record, and Drop consumes its lease once.
unsafe impl Send for ErrorRecord {}
unsafe impl Sync for ErrorRecord {}
impl ErrorRecord {
    fn new(failure: Failure) -> Self {
        let failure = match failure {
            Failure::Foreign {
                kind,
                message,
                cause,
            } => {
                return Self {
                    failure: Failure::ForeignMetadata { kind, message },
                    local: None,
                    original: Some(cause),
                };
            }
            other => other,
        };
        if matches!(failure, Failure::Stream) {
            return Self {
                failure,
                local: None,
                original: None,
            };
        }
        let local = match &failure {
            Failure::Protocol(message) => Some(native_throwable_sdk::protocol_message(
                Some(&message.to_utf16_vec()))),
            Failure::IllegalArgument(message) => Some(native_throwable_sdk::illegal_argument_message(
                Some(&message.to_utf16_vec()))),
            Failure::NullPointer(message) => Some(native_throwable_sdk::null_pointer_message(
                Some(&message.to_utf16_vec()))),
            Failure::NullPointerNoMessage => Some(native_throwable_sdk::null_pointer_failure()),
            Failure::ConcurrentModification => Some(native_throwable_sdk::concurrent_modification_failure()),
            Failure::Arithmetic(message) => Some(native_throwable_sdk::arithmetic_message(
                Some(&message.to_utf16_vec()))),
            Failure::IndexOutOfBounds => Some(native_throwable_sdk::index_out_of_bounds_failure()),
            Failure::Allocation => Some(native_throwable_sdk::out_of_memory_failure()),
            // Foreign/Stream already return above. ForeignMetadata is only stored together
            // with the original foreign Cause, never a locally reconstructed class.
            Failure::Foreign { .. } | Failure::ForeignMetadata { .. } | Failure::Stream => None,
        };
        Self { failure, local, original: None }
    }

    fn readout(&self) -> Option<BorrowedException> {
        if let Some(original) = self.original {
            return Some(original.readout);
        }
        self.local.as_ref().and_then(native_throwable_sdk::borrowed_readout)
    }
}
impl Drop for ErrorRecord {
    fn drop(&mut self) {
        if let Some(original) = self.original {
            if let Some(release) = original.release {
                unsafe {
                    release(original.context);
                }
            }
        }
    }
}
fn report(result: Result<(), Failure>, error: *mut *mut ErrorRecord) -> bool {
    match result {
        Ok(()) => true,
        Err(failure) => {
            unsafe {
                *error = Box::into_raw(Box::new(ErrorRecord::new(failure)));
            }
            false
        }
    }
}
/// Releases one owner error lease, accepting a null pointer.
///
/// # Safety
/// `error` is null or an owned pointer returned by this Collection owner.
#[no_mangle]
pub unsafe extern "C" fn nsc_error_release(error: *mut ErrorRecord) {
    if !error.is_null() {
        drop(Box::from_raw(error));
    }
}
/// Returns the original exception category for an owner error.
///
/// # Safety
/// `error` points to a live owner error for this call.
#[no_mangle]
pub unsafe extern "C" fn nsc_error_kind(error: *const ErrorRecord) -> u32 {
    (*error).failure.kind()
}
/// Borrows an error message through the owner lease; null means no message.
///
/// # Safety
/// `error` remains live, and `len` is writable; returned bytes remain borrowed.
#[no_mangle]
pub unsafe extern "C" fn nsc_error_message(
    error: *const ErrorRecord,
    len: *mut usize,
) -> *const u8 {
    if let Some(message) = (*error).failure.message() {
        *len = message.len();
        message.as_ptr()
    } else {
        *len = 0;
        std::ptr::null()
    }
}
/// Borrows the original throwable readout, if the failure has a local cause.
///
/// # Safety
/// `error` remains live and `output` is writable through one readout value.
#[no_mangle]
pub unsafe extern "C" fn nsc_error_readout(
    error: *const ErrorRecord,
    output: *mut BorrowedException,
) -> bool {
    if let Some(readout) = (*error).readout() {
        *output = readout;
        true
    } else {
        false
    }
}
/// Releases an owner error through the opaque cause-destruction ABI.
///
/// # Safety
/// `error` is null or an owned Collection error lease.
#[no_mangle]
pub unsafe extern "C" fn nsc_error_release_void(error: *mut c_void) {
    nsc_error_release(error.cast());
}
/// Emits the original throwable description through the caller's byte sink.
///
/// # Safety
/// `error` remains live; `output` and `emit` form a valid synchronous sink.
#[no_mangle]
pub unsafe extern "C" fn nsc_error_describe(
    error: *const c_void,
    output: *mut c_void,
    emit: unsafe extern "C" fn(*mut c_void, *const u8, usize),
) {
    let error = &*error.cast::<ErrorRecord>();
    if let Some(original) = error.original {
        if let Some(describe) = original.describe {
            describe(original.context, output, emit);
        }
    } else if let Some(original) = &error.local {
        let description = original.to_string();
        emit(output, description.as_ptr(), description.len());
    }
}
/// Prints the original throwable stack to the shared Throwable target.
///
/// # Safety
/// `error` remains live and `target` is a valid shared Throwable output target.
#[no_mangle]
pub unsafe extern "C" fn nsc_error_print(
    error: *const c_void,
    target: *const native_throwable_print_abi::PrintStreamOrWriter,
) -> CallResult {
    let error = &*error.cast::<ErrorRecord>();
    if let Some(original) = error.original {
        if let Some(print) = original.print_stack {
            return print(original.context, target);
        }
    } else if let Some(readout) = error.local.as_ref().and_then(native_throwable_sdk::borrowed_readout) {
        if let Some(print) = readout.operations.print_stack {
            return print(readout.context, target);
        }
    }
    CallResult::FormatCode(FormatCode::UnsupportedReadout)
}

/// Allocates one shared NetworkIdentitySet lease.
#[no_mangle]
pub extern "C" fn nsc_identity_set_new() -> *mut IdentityLease {
    Box::into_raw(Box::new(Arc::new(Mutex::new(IdentitySet::default()))))
}
/// Clones the lease while preserving the same NetworkIdentitySet identity.
///
/// # Safety
/// `p` points to a live identity-set lease.
#[no_mangle]
pub unsafe extern "C" fn nsc_identity_set_clone(p: *const IdentityLease) -> *mut IdentityLease {
    Box::into_raw(Box::new((*p).clone()))
}
/// Releases one NetworkIdentitySet lease, accepting null.
///
/// # Safety
/// `p` is null or one owned lease from this owner.
#[no_mangle]
pub unsafe extern "C" fn nsc_identity_set_release(p: *mut IdentityLease) {
    if !p.is_null() {
        drop(Box::from_raw(p));
    }
}
#[repr(C)]
/// Borrowed fields for one original NetworkIdentity constructor call.
pub struct IdentityFields {
    network_type: i32,
    rat_type: i32,
    subscriber_id: *const u16,
    subscriber_id_len: usize,
    wifi_network_key: *const u16,
    wifi_network_key_len: usize,
    roaming: bool,
    metered: bool,
    default_network: bool,
    oem_managed: i32,
    sub_id: i32,
}
/// Adds an identity and returns whether the original set changed.
///
/// # Safety
/// `p` and `fields` remain live; non-null UTF-16 fields cover their lengths; `added`
/// and `error` are writable, with `error` receiving an owned lease on failure.
#[no_mangle]
pub unsafe extern "C" fn nsc_identity_set_add(
    p: *const IdentityLease,
    fields: *const IdentityFields,
    added: *mut bool,
    error: *mut *mut ErrorRecord,
) -> bool {
    let f = &*fields;
    let optional = |p: *const u16, n: usize| -> Result<Option<Vec<u16>>, Failure> {
        if p.is_null() {
            Ok(None)
        } else {
            let mut value = Vec::new();
            value.try_reserve(n).map_err(|_| Failure::Allocation)?;
            value.extend_from_slice(slice::from_raw_parts(p, n));
            Ok(Some(value))
        }
    };
    let identity = (|| {
        Ok::<Identity, Failure>(Identity {
            network_type: f.network_type,
            rat_type: f.rat_type,
            subscriber_id: optional(f.subscriber_id, f.subscriber_id_len)?,
            wifi_network_key: optional(f.wifi_network_key, f.wifi_network_key_len)?,
            roaming: f.roaming,
            metered: f.metered,
            default_network: f.default_network,
            oem_managed: f.oem_managed,
            sub_id: f.sub_id,
        })
    })();
    match identity.and_then(|identity| (*p).lock().unwrap().add(identity)) {
        Ok(value) => {
            *added = value;
            true
        }
        Err(failure) => report(Err(failure), error),
    }
}

/// Allocates an empty Collection with the original bucket duration.
#[no_mangle]
pub extern "C" fn nsc_collection_new(duration: i64) -> *mut CollectionLease {
    Box::into_raw(Box::new(Arc::new(Mutex::new(NetworkStatsCollection::new(
        duration,
    )))))
}
/// Clones the lease while retaining the same mutable Collection object.
///
/// # Safety
/// `p` points to a live Collection lease.
#[no_mangle]
pub unsafe extern "C" fn nsc_collection_clone(p: *const CollectionLease) -> *mut CollectionLease {
    Box::into_raw(Box::new((*p).clone()))
}
/// Releases one Collection lease, accepting null.
///
/// # Safety
/// `p` is null or one owned lease from this owner.
#[no_mangle]
pub unsafe extern "C" fn nsc_collection_release(p: *mut CollectionLease) {
    if !p.is_null() {
        drop(Box::from_raw(p));
    }
}
/// Acquires a weak lease to the same Collection object.
///
/// # Safety
/// `p` points to a live Collection lease.
#[no_mangle]
pub unsafe extern "C" fn nsc_collection_downgrade(
    p: *const CollectionLease,
) -> *mut CollectionWeak {
    Box::into_raw(Box::new(Arc::downgrade(&*p)))
}
/// Releases one weak Collection lease, accepting null.
///
/// # Safety
/// `p` is null or one owned weak lease from this owner.
#[no_mangle]
pub unsafe extern "C" fn nsc_collection_weak_release(p: *mut CollectionWeak) {
    if !p.is_null() {
        drop(Box::from_raw(p));
    }
}
/// Upgrades a weak lease or returns null when the Collection was released.
///
/// # Safety
/// `p` points to a live weak Collection lease.
#[no_mangle]
pub unsafe extern "C" fn nsc_collection_upgrade(p: *const CollectionWeak) -> *mut CollectionLease {
    (*p).upgrade()
        .map(|v| Box::into_raw(Box::new(v)))
        .unwrap_or(std::ptr::null_mut())
}
/// Resets the same mutable Collection to its original empty state.
///
/// # Safety
/// `p` points to a live Collection lease.
#[no_mangle]
pub unsafe extern "C" fn nsc_collection_reset(p: *const CollectionLease) {
    (*p).lock().unwrap().reset();
}
/// Reads the Collection's dirty bit under its owner lock.
///
/// # Safety
/// `p` points to a live Collection lease.
#[no_mangle]
pub unsafe extern "C" fn nsc_collection_is_dirty(p: *const CollectionLease) -> bool {
    (*p).lock().unwrap().dirty
}
/// Clears the Collection's dirty bit under its owner lock.
///
/// # Safety
/// `p` points to a live Collection lease.
#[no_mangle]
pub unsafe extern "C" fn nsc_collection_clear_dirty(p: *const CollectionLease) {
    (*p).lock().unwrap().dirty = false;
}
/// Reads the total byte count of the same Collection object.
///
/// # Safety
/// `p` points to a live Collection lease.
#[no_mangle]
pub unsafe extern "C" fn nsc_collection_total_bytes(p: *const CollectionLease) -> i64 {
    (*p).lock().unwrap().total_bytes
}
/// Reads the earliest bucket start of the same Collection object.
///
/// # Safety
/// `p` points to a live Collection lease.
#[no_mangle]
pub unsafe extern "C" fn nsc_collection_start(p: *const CollectionLease) -> i64 {
    (*p).lock().unwrap().start
}
/// Reads the latest bucket end of the same Collection object.
///
/// # Safety
/// `p` points to a live Collection lease.
#[no_mangle]
pub unsafe extern "C" fn nsc_collection_end(p: *const CollectionLease) -> i64 {
    (*p).lock().unwrap().end
}
/// Matches Collection.isEmpty's start/end sentinels, including after partial recovery.
///
/// # Safety
/// `p` points to a live Collection lease.
#[no_mangle]
pub unsafe extern "C" fn nsc_collection_is_empty(p: *const CollectionLease) -> bool {
    let state = (*p).lock().unwrap();
    state.start == i64::MAX && state.end == i64::MIN
}
/// Runs getSummary over the Recorder's DEVICE/minimum-to-maximum query and returns
/// the five getTotal(null) counters. Template matching stays with its original owner.
///
/// # Safety
/// `p` and `template` borrow live owner references; `output` and `error` are writable.
#[no_mangle]
pub unsafe extern "C" fn nsc_collection_summary_total(
    p: *const CollectionLease,
    template: *const c_void,
    output: *mut UsageData,
    error: *mut *mut ErrorRecord,
) -> bool {
    let now = current_time_millis();
    match (*p).lock().unwrap().summary_total(template, now) {
        Ok(value) => {
            *output = value;
            true
        }
        Err(failure) => report(Err(failure), error),
    }
}
/// Records one original identity/UID/set/tag interval and its five counters.
///
/// # Safety
/// `p` and `ident` remain live; `error` is writable for an owned failure lease.
#[allow(clippy::too_many_arguments)] // Original recordData key, interval, value and failure sink.
#[no_mangle]
pub unsafe extern "C" fn nsc_collection_record_data(
    p: *const CollectionLease,
    ident: *const IdentityLease,
    uid: i32,
    set: i32,
    tag: i32,
    start: i64,
    end: i64,
    entry: UsageData,
    error: *mut *mut ErrorRecord,
) -> bool {
    report(
        (*p).lock()
            .unwrap()
            .record_data((*ident).clone(), uid, set, tag, start, end, entry),
        error,
    )
}
/// Merges another Collection, preserving a shared self-reference without deadlock.
///
/// # Safety
/// `p` and `other` remain live; `error` is writable for an owned failure lease.
#[no_mangle]
pub unsafe extern "C" fn nsc_collection_record_collection(
    p: *const CollectionLease,
    other: *const CollectionLease,
    error: *mut *mut ErrorRecord,
) -> bool {
    if Arc::ptr_eq(&*p, &*other) {
        // Only self-combination needs a snapshot to avoid reacquiring the same monitor.
        let snapshot = { (*other).lock().unwrap().try_snapshot() };
        match snapshot {
            Ok(source) => report((*p).lock().unwrap().record_collection(&source), error),
            Err(failure) => report(Err(failure), error),
        }
    } else {
        let source = (*other).lock().unwrap();
        report((*p).lock().unwrap().record_collection(&source), error)
    }
}
/// Removes all matching UID histories from the Collection.
///
/// # Safety
/// `p` remains live, `uids` covers `len` elements, and `error` is writable.
#[no_mangle]
pub unsafe extern "C" fn nsc_collection_remove_uids(
    p: *const CollectionLease,
    uids: *const i32,
    len: usize,
    error: *mut *mut ErrorRecord,
) -> bool {
    report(
        (*p).lock()
            .unwrap()
            .remove_uids(slice::from_raw_parts(uids, len)),
        error,
    )
}
/// Removes histories before the requested cutoff, preserving dirty-state semantics.
///
/// # Safety
/// `p` remains live and `error` is writable for an owned failure lease.
#[no_mangle]
pub unsafe extern "C" fn nsc_collection_remove_history_before(
    p: *const CollectionLease,
    cutoff: i64,
    error: *mut *mut ErrorRecord,
) -> bool {
    report((*p).lock().unwrap().remove_history_before(cutoff), error)
}
/// Reads one Collection stream incrementally through the caller's synchronous input.
///
/// # Safety
/// `p` remains live; `ops` and its callback remain valid during this call; `error`
/// is writable for an owned failure lease.
#[no_mangle]
pub unsafe extern "C" fn nsc_collection_read(
    p: *const CollectionLease,
    ops: *const ReadOps,
    error: *mut *mut ErrorRecord,
) -> bool {
    let source = *ops;
    let stream = match DataInputStream::new() {
        Ok(stream) => stream,
        Err(failure) => return report(Err(input_failure(failure)), error),
    };
    let mut reader = Reader { stream, source };
    report(
        NetworkStatsCollection::read_into(&mut reader, |key, history| {
            (*p).lock().unwrap().record_history(key, &history)
        }),
        error,
    )
}
/// Writes and flushes the Collection through the caller's synchronous output.
///
/// # Safety
/// `p` remains live; `ops` and its callbacks remain valid during this call; `error`
/// is writable for an owned failure lease.
#[no_mangle]
pub unsafe extern "C" fn nsc_collection_write(
    p: *const CollectionLease,
    ops: *const WriteOps,
    error: *mut *mut ErrorRecord,
) -> bool {
    let mut writer = Writer { stream: DataOutputStream::default(), source: *ops };
    report(
        NetworkStatsCollection::write_from(&*p, &mut writer).and_then(|()| writer.flush()),
        error,
    )
}
