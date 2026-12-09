// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Narrow in-process client for framework-t's shared stats collection owner.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_network_template_client::NetworkTemplate;
use native_throwable_print_abi::{BorrowedException, CallResult, Cause, PrintStreamOrWriter};
use native_throwable_text_abi::Description;
use std::ffi::c_void;
use std::fmt;
use std::ptr::NonNull;

#[derive(Clone, Copy, Default)]
#[repr(C)]
/// Five original NetworkStats.Entry counters passed as one C ABI value.
pub struct UsageData {
    /// Received bytes.
    pub rx_bytes: i64,
    /// Received packets.
    pub rx_packets: i64,
    /// Transmitted bytes.
    pub tx_bytes: i64,
    /// Transmitted packets.
    pub tx_packets: i64,
    /// Operation count.
    pub operations: i64,
}

/// The original NetworkIdentity fields, including nullable Java UTF-16 strings.
#[derive(Clone, Eq, PartialEq)]
pub struct NetworkIdentity {
    /// Legacy network type.
    pub network_type: i32,
    /// Radio access technology type.
    pub rat_type: i32,
    /// Nullable subscriber identifier with original UTF-16 code units.
    pub subscriber_id: Option<Vec<u16>>,
    /// Nullable Wi-Fi network key with original UTF-16 code units.
    pub wifi_network_key: Option<Vec<u16>>,
    /// Roaming identity flag.
    pub roaming: bool,
    /// Metered identity flag.
    pub metered: bool,
    /// Default-network identity flag.
    pub default_network: bool,
    /// OEM-managed flag bits.
    pub oem_managed: i32,
    /// Subscription identifier.
    pub sub_id: i32,
}
impl NetworkIdentity {
    /// Converts an optional Rust text value to the original nullable UTF-16 field.
    pub fn utf16(value: Option<&str>) -> Option<Vec<u16>> {
        value.map(|s| s.to_utf16_vec())
    }
}
#[repr(C)]
struct IdentityFields {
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
/// Shared owner lease to the original mutable NetworkIdentitySet object.
pub struct IdentitySet(NonNull<c_void>);
// Each handle owns a separate Box<Arc<Mutex<IdentitySet>>> in the framework-t DSO.
// The owner clones/releases the Arc and locks the identity for every mutable operation.
unsafe impl Send for IdentitySet {}
unsafe impl Sync for IdentitySet {}
impl IdentitySet {
    /// Creates a new identity set in the framework-t owner.
    pub fn new() -> Self {
        Self(
            NonNull::new(unsafe { nsc_identity_set_new() }).expect("IdentitySet allocation failed"),
        )
    }
    /// HashSet.add: false means the same identity was already present.
    pub fn add(&self, value: &NetworkIdentity) -> Result<bool, OwnerError> {
        let (subscriber_id, subscriber_id_len) = optional(&value.subscriber_id);
        let (wifi_network_key, wifi_network_key_len) = optional(&value.wifi_network_key);
        let fields = IdentityFields {
            network_type: value.network_type,
            rat_type: value.rat_type,
            subscriber_id,
            subscriber_id_len,
            wifi_network_key,
            wifi_network_key_len,
            roaming: value.roaming,
            metered: value.metered,
            default_network: value.default_network,
            oem_managed: value.oem_managed,
            sub_id: value.sub_id,
        };
        let mut added = false;
        let mut error = std::ptr::null_mut();
        let ok = unsafe { nsc_identity_set_add(self.0.as_ptr(), &fields, &mut added, &mut error) };
        result(ok, error).map(|()| added)
    }
}
fn optional(value: &Option<Vec<u16>>) -> (*const u16, usize) {
    value
        .as_ref()
        .map(|v| (v.as_ptr(), v.len()))
        .unwrap_or((std::ptr::null(), 0))
}
impl Default for IdentitySet {
    fn default() -> Self {
        Self::new()
    }
}
impl Clone for IdentitySet {
    fn clone(&self) -> Self {
        Self(NonNull::new(unsafe { nsc_identity_set_clone(self.0.as_ptr()) }).unwrap())
    }
}
impl Drop for IdentitySet {
    fn drop(&mut self) {
        unsafe {
            nsc_identity_set_release(self.0.as_ptr());
        }
    }
}

/// Strong lease to one shared mutable NetworkStatsCollection object.
pub struct Collection(NonNull<c_void>);
/// Weak lease used by Recorder's original mComplete cache.
pub struct WeakCollection(NonNull<c_void>);
// Each strong handle owns a separate Box<Arc<Mutex<NetworkStatsCollection>>> in the
// framework-t DSO. Its operations lock that shared collection; stream callbacks borrow
// their caller's buffers only for the duration of a synchronous ABI call. Clone/release
// operate on the handle's Arc, so a cloned lease can be used on another thread.
unsafe impl Send for Collection {}
unsafe impl Sync for Collection {}
// A weak handle likewise owns a separate Box<Weak<Mutex<NetworkStatsCollection>>>;
// upgrade and release run in the owner DSO and use Arc's atomic reference counts.
unsafe impl Send for WeakCollection {}
unsafe impl Sync for WeakCollection {}
impl Collection {
    /// Constructs an empty Collection with the requested bucket duration.
    pub fn new(bucket_duration_millis: i64) -> Self {
        Self(
            NonNull::new(unsafe { nsc_collection_new(bucket_duration_millis) })
                .expect("Collection allocation failed"),
        )
    }
    /// Creates a weak lease that can later observe release of this same object.
    pub fn downgrade(&self) -> WeakCollection {
        WeakCollection(NonNull::new(unsafe { nsc_collection_downgrade(self.0.as_ptr()) }).unwrap())
    }
    /// Resets this Collection without replacing its shared object identity.
    pub fn reset(&self) {
        unsafe {
            nsc_collection_reset(self.0.as_ptr());
        }
    }
    /// Returns the original dirty flag.
    pub fn is_dirty(&self) -> bool {
        unsafe { nsc_collection_is_dirty(self.0.as_ptr()) }
    }
    /// Clears the original dirty flag after successful persistence.
    pub fn clear_dirty(&self) {
        unsafe {
            nsc_collection_clear_dirty(self.0.as_ptr());
        }
    }
    /// Returns the sum of recorded received and transmitted bytes.
    pub fn get_total_bytes(&self) -> i64 {
        unsafe { nsc_collection_total_bytes(self.0.as_ptr()) }
    }
    /// Returns the earliest recorded bucket start.
    pub fn get_start_millis(&self) -> i64 {
        unsafe { nsc_collection_start(self.0.as_ptr()) }
    }
    /// Returns the latest recorded bucket end.
    pub fn get_end_millis(&self) -> i64 {
        unsafe { nsc_collection_end(self.0.as_ptr()) }
    }
    /// Original sentinel-based isEmpty, including a collection with no recorded buckets.
    pub fn is_empty(&self) -> bool {
        unsafe { nsc_collection_is_empty(self.0.as_ptr()) }
    }
    /// Recorder.getTotalSinceBootLocked's original DEVICE-access, all-time summary.
    pub fn summary_total(&self, template: &NetworkTemplate) -> Result<UsageData, OwnerError> {
        let mut value = UsageData::default();
        let mut error = std::ptr::null_mut();
        let ok = unsafe {
            nsc_collection_summary_total(
                self.0.as_ptr(),
                template.as_owner_reference(),
                &mut value,
                &mut error,
            )
        };
        result(ok, error).map(|()| value)
    }
    /// Records one identity/UID/set/tag interval and its counters.
    #[allow(clippy::too_many_arguments)] // Original recordData key, interval and entry value.
    pub fn record_data(
        &self,
        ident: &IdentitySet,
        uid: i32,
        set: i32,
        tag: i32,
        start: i64,
        end: i64,
        entry: UsageData,
    ) -> Result<(), OwnerError> {
        let mut error = std::ptr::null_mut();
        let ok = unsafe {
            nsc_collection_record_data(
                self.0.as_ptr(),
                ident.0.as_ptr(),
                uid,
                set,
                tag,
                start,
                end,
                entry,
                &mut error,
            )
        };
        result(ok, error)
    }
    /// Merges another Collection's entries into this same mutable object.
    pub fn record_collection(&self, other: &Collection) -> Result<(), OwnerError> {
        let mut error = std::ptr::null_mut();
        let ok = unsafe {
            nsc_collection_record_collection(self.0.as_ptr(), other.0.as_ptr(), &mut error)
        };
        result(ok, error)
    }
    /// Removes histories for the selected UIDs.
    pub fn remove_uids(&self, uids: &[i32]) -> Result<(), OwnerError> {
        let mut error = std::ptr::null_mut();
        let ok = unsafe {
            nsc_collection_remove_uids(self.0.as_ptr(), uids.as_ptr(), uids.len(), &mut error)
        };
        result(ok, error)
    }
    /// Trims histories before the requested cutoff.
    pub fn remove_history_before(&self, cutoff: i64) -> Result<(), OwnerError> {
        let mut error = std::ptr::null_mut();
        let ok =
            unsafe { nsc_collection_remove_history_before(self.0.as_ptr(), cutoff, &mut error) };
        result(ok, error)
    }
    /// Reads synchronously. The caller adapts both original InputStream read forms without
    /// moving its error across the DSO; completed histories remain committed on later failure.
    pub fn read_with<E, F, G>(&self, mut read: F, mut read_byte: G) -> Result<(), Error<E>>
    where
        F: FnMut(&mut [u8]) -> Result<i32, E>,
        G: FnMut() -> Result<i32, E>,
    {
        struct Context<'a, E, F, G> {
            read: &'a mut F,
            read_byte: &'a mut G,
            error: Option<E>,
        }
        unsafe extern "C" fn callback<E, F, G>(
            context: *mut c_void,
            bytes: *mut u8,
            len: usize,
        ) -> i32
        where
            F: FnMut(&mut [u8]) -> Result<i32, E>,
            G: FnMut() -> Result<i32, E>,
        {
            let context = &mut *(context as *mut Context<'_, E, F, G>);
            match (context.read)(std::slice::from_raw_parts_mut(bytes, len)) {
                Ok(n) => n,
                Err(e) => {
                    context.error = Some(e);
                    -2
                }
            }
        }
        unsafe extern "C" fn byte_callback<E, F, G>(context: *mut c_void) -> i32
        where
            F: FnMut(&mut [u8]) -> Result<i32, E>,
            G: FnMut() -> Result<i32, E>,
        {
            let context = &mut *(context as *mut Context<'_, E, F, G>);
            match (context.read_byte)() {
                Ok(n) => n,
                Err(e) => {
                    context.error = Some(e);
                    -2
                }
            }
        }
        let mut context = Context {
            read: &mut read,
            read_byte: &mut read_byte,
            error: None,
        };
        let ops = ReadOps {
            context: (&mut context as *mut Context<'_, E, F, G>).cast(),
            read: callback::<E, F, G>,
            read_byte: byte_callback::<E, F, G>,
        };
        let mut error = std::ptr::null_mut();
        let ok = unsafe { nsc_collection_read(self.0.as_ptr(), &ops, &mut error) };
        stream_result(ok, error, context.error)
    }
    /// Writes through the original bulk/single-byte OutputStream forms, then flushes after
    /// Collection's DataOutput writes complete.
    pub fn write_with<E, F, G, H>(
        &self,
        mut write: F,
        mut write_byte: G,
        mut flush: H,
    ) -> Result<(), Error<E>>
    where
        F: FnMut(&[u8]) -> Result<(), E>,
        G: FnMut(u8) -> Result<(), E>,
        H: FnMut() -> Result<(), E>,
    {
        struct Context<'a, E, F, G, H> {
            write: &'a mut F,
            write_byte: &'a mut G,
            flush: &'a mut H,
            error: Option<E>,
        }
        unsafe extern "C" fn write_callback<E, F, G, H>(
            context: *mut c_void,
            bytes: *const u8,
            len: usize,
        ) -> bool
        where
            F: FnMut(&[u8]) -> Result<(), E>,
            G: FnMut(u8) -> Result<(), E>,
            H: FnMut() -> Result<(), E>,
        {
            let context = &mut *(context as *mut Context<'_, E, F, G, H>);
            match (context.write)(std::slice::from_raw_parts(bytes, len)) {
                Ok(()) => true,
                Err(e) => {
                    context.error = Some(e);
                    false
                }
            }
        }
        unsafe extern "C" fn byte_callback<E, F, G, H>(context: *mut c_void, byte: u8) -> bool
        where
            F: FnMut(&[u8]) -> Result<(), E>,
            G: FnMut(u8) -> Result<(), E>,
            H: FnMut() -> Result<(), E>,
        {
            let context = &mut *(context as *mut Context<'_, E, F, G, H>);
            match (context.write_byte)(byte) {
                Ok(()) => true,
                Err(e) => {
                    context.error = Some(e);
                    false
                }
            }
        }
        unsafe extern "C" fn flush_callback<E, F, G, H>(context: *mut c_void) -> bool
        where
            F: FnMut(&[u8]) -> Result<(), E>,
            G: FnMut(u8) -> Result<(), E>,
            H: FnMut() -> Result<(), E>,
        {
            let context = &mut *(context as *mut Context<'_, E, F, G, H>);
            match (context.flush)() {
                Ok(()) => true,
                Err(e) => {
                    context.error = Some(e);
                    false
                }
            }
        }
        let mut context = Context {
            write: &mut write,
            write_byte: &mut write_byte,
            flush: &mut flush,
            error: None,
        };
        let ops = WriteOps {
            context: (&mut context as *mut Context<'_, E, F, G, H>).cast(),
            write: write_callback::<E, F, G, H>,
            write_byte: byte_callback::<E, F, G, H>,
            flush: flush_callback::<E, F, G, H>,
        };
        let mut error = std::ptr::null_mut();
        let ok = unsafe { nsc_collection_write(self.0.as_ptr(), &ops, &mut error) };
        stream_result(ok, error, context.error)
    }
}
impl Clone for Collection {
    fn clone(&self) -> Self {
        Self(NonNull::new(unsafe { nsc_collection_clone(self.0.as_ptr()) }).unwrap())
    }
}
impl Drop for Collection {
    fn drop(&mut self) {
        unsafe {
            nsc_collection_release(self.0.as_ptr());
        }
    }
}
impl WeakCollection {
    /// Acquires a strong lease if Recorder's cached Collection still exists.
    pub fn upgrade(&self) -> Option<Collection> {
        NonNull::new(unsafe { nsc_collection_upgrade(self.0.as_ptr()) }).map(Collection)
    }
}
impl Drop for WeakCollection {
    fn drop(&mut self) {
        unsafe {
            nsc_collection_weak_release(self.0.as_ptr());
        }
    }
}

/// Original framework-t Collection failure and its owner-held throwable lease.
pub struct OwnerError(NonNull<c_void>);
// The pointer is one owned ErrorRecord from the framework-t DSO. Its failure metadata is
// immutable; its root/cause is a retained Throwable lease whose readout and print operations
// are thread-safe under the shared Throwable contract. Moves transfer that one owner lease;
// concurrent borrows cannot race release because Drop requires exclusive ownership.
unsafe impl Send for OwnerError {}
unsafe impl Sync for OwnerError {}
impl fmt::Debug for OwnerError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("CollectionOwnerError")
            .field("kind", &self.kind())
            .field("message", &self.message())
            .finish()
    }
}
impl fmt::Display for OwnerError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let class = match self.kind() {
            1 => "java.io.EOFException",
            9 => "java.io.UTFDataFormatException",
            2 => "java.net.ProtocolException",
            3 => "java.lang.IllegalArgumentException",
            4 => "java.lang.NullPointerException",
            5 => "java.lang.ArithmeticException",
            6 => "java.lang.OutOfMemoryError",
            8 => "java.lang.IndexOutOfBoundsException",
            10 => "java.util.ConcurrentModificationException",
            _ => "java.lang.IllegalStateException",
        };
        match self.message() {
            Some(message) => write!(formatter, "{class}: {message}"),
            None => formatter.write_str(class),
        }
    }
}
impl std::error::Error for OwnerError {}
impl OwnerError {
    /// Returns the narrow owner error category.
    pub fn kind(&self) -> u32 {
        unsafe { nsc_error_kind(self.0.as_ptr()) }
    }
    /// Whether this failure belongs to Recorder's IOException catch.
    pub fn is_io(&self) -> bool {
        matches!(self.kind(), 1 | 2 | 9)
    }
    /// Whether this failure belongs to Recorder's OutOfMemoryError catch.
    pub fn is_oom(&self) -> bool {
        self.kind() == 6
    }
    /// Returns the original exception message when present.
    pub fn message(&self) -> Option<String> {
        let mut len = 0;
        let ptr = unsafe { nsc_error_message(self.0.as_ptr(), &mut len) };
        if ptr.is_null() {
            None
        } else {
            Some(
                String::from_utf8_lossy(unsafe { std::slice::from_raw_parts(ptr, len) })
                    .into_owned(),
            )
        }
    }
    /// Returns the original exception class and message for diagnostics.
    pub fn description(&self) -> Description {
        let class = match self.kind() {
            1 => "java.io.EOFException",
            9 => "java.io.UTFDataFormatException",
            2 => "java.net.ProtocolException",
            3 => "java.lang.IllegalArgumentException",
            4 => "java.lang.NullPointerException",
            5 => "java.lang.ArithmeticException",
            6 => "java.lang.OutOfMemoryError",
            8 => "java.lang.IndexOutOfBoundsException",
            10 => "java.util.ConcurrentModificationException",
            _ => "java.lang.IllegalStateException",
        };
        Description::utf8(class, self.message().as_deref())
    }
    /// Borrows the original throwable while this owner error remains live.
    pub fn exception_readout(&self) -> Option<BorrowedException> {
        let mut readout = BorrowedException::UNAVAILABLE;
        if unsafe { nsc_error_readout(self.0.as_ptr(), &mut readout) } {
            Some(readout)
        } else {
            None
        }
    }
    /// Transfers the owner lease to the shared Throwable print/Log path.
    pub fn into_cause(self) -> Cause {
        let readout = self
            .exception_readout()
            .unwrap_or(BorrowedException::UNAVAILABLE);
        let context = self.0.as_ptr();
        std::mem::forget(self);
        Cause {
            context,
            release: Some(nsc_error_release_void),
            describe: Some(nsc_error_describe),
            print_stack: Some(nsc_error_print),
            readout,
        }
    }
}
impl Drop for OwnerError {
    fn drop(&mut self) {
        unsafe {
            nsc_error_release(self.0.as_ptr());
        }
    }
}
/// Collection operation failure, preserving the caller's original stream error object.
pub enum Error<E> {
    /// The caller's input/output stream raised an error.
    Stream(E),
    /// The Collection's own parsing or mutation raised an error.
    Owner(OwnerError),
}
impl<E> Error<E> {
    /// Whether the owner failure is OutOfMemoryError.
    pub fn is_oom(&self) -> bool {
        matches!(self, Self::Owner(owner) if owner.is_oom())
    }
    /// Tests Recorder's IOException catch using the caller's stream classification.
    pub fn is_io_with(&self, stream_is_io: impl FnOnce(&E) -> bool) -> bool {
        match self {
            Self::Stream(e) => stream_is_io(e),
            Self::Owner(e) => e.is_io(),
        }
    }
    /// Describes the original stream or owner error without changing its ownership.
    pub fn description_with(
        &self,
        stream_description: impl FnOnce(&E) -> Description,
    ) -> Description {
        match self {
            Self::Stream(e) => stream_description(e),
            Self::Owner(e) => e.description(),
        }
    }
    /// Borrows the original stream or owner throwable readout.
    pub fn exception_readout_with(
        &self,
        stream_readout: impl FnOnce(&E) -> Option<BorrowedException>,
    ) -> Option<BorrowedException> {
        match self {
            Self::Stream(e) => stream_readout(e),
            Self::Owner(e) => e.exception_readout(),
        }
    }
}
fn result(ok: bool, error: *mut c_void) -> Result<(), OwnerError> {
    if ok {
        Ok(())
    } else {
        Err(OwnerError(
            NonNull::new(error).expect("owner returned no failure"),
        ))
    }
}
fn stream_result<E>(ok: bool, error: *mut c_void, stream_error: Option<E>) -> Result<(), Error<E>> {
    if ok {
        return Ok(());
    }
    let owner = OwnerError(NonNull::new(error).expect("owner returned no failure"));
    if owner.kind() == 7 {
        if let Some(e) = stream_error {
            return Err(Error::Stream(e));
        }
    }
    Err(Error::Owner(owner))
}
#[repr(C)]
struct ReadOps {
    context: *mut c_void,
    read: unsafe extern "C" fn(*mut c_void, *mut u8, usize) -> i32,
    read_byte: unsafe extern "C" fn(*mut c_void) -> i32,
}
#[repr(C)]
struct WriteOps {
    context: *mut c_void,
    write: unsafe extern "C" fn(*mut c_void, *const u8, usize) -> bool,
    write_byte: unsafe extern "C" fn(*mut c_void, u8) -> bool,
    flush: unsafe extern "C" fn(*mut c_void) -> bool,
}
extern "C" {
    fn nsc_error_release(p: *mut c_void);
    fn nsc_error_kind(p: *const c_void) -> u32;
    fn nsc_error_message(p: *const c_void, len: *mut usize) -> *const u8;
    fn nsc_error_readout(p: *const c_void, output: *mut BorrowedException) -> bool;
    fn nsc_error_release_void(p: *mut c_void);
    fn nsc_error_describe(
        p: *const c_void,
        output: *mut c_void,
        emit: unsafe extern "C" fn(*mut c_void, *const u8, usize),
    );
    fn nsc_error_print(p: *const c_void, target: *const PrintStreamOrWriter) -> CallResult;
    fn nsc_identity_set_new() -> *mut c_void;
    fn nsc_identity_set_clone(p: *const c_void) -> *mut c_void;
    fn nsc_identity_set_release(p: *mut c_void);
    fn nsc_identity_set_add(
        p: *const c_void,
        fields: *const IdentityFields,
        added: *mut bool,
        error: *mut *mut c_void,
    ) -> bool;
    fn nsc_collection_new(duration: i64) -> *mut c_void;
    fn nsc_collection_clone(p: *const c_void) -> *mut c_void;
    fn nsc_collection_release(p: *mut c_void);
    fn nsc_collection_downgrade(p: *const c_void) -> *mut c_void;
    fn nsc_collection_weak_release(p: *mut c_void);
    fn nsc_collection_upgrade(p: *const c_void) -> *mut c_void;
    fn nsc_collection_reset(p: *const c_void);
    fn nsc_collection_is_dirty(p: *const c_void) -> bool;
    fn nsc_collection_clear_dirty(p: *const c_void);
    fn nsc_collection_total_bytes(p: *const c_void) -> i64;
    fn nsc_collection_start(p: *const c_void) -> i64;
    fn nsc_collection_end(p: *const c_void) -> i64;
    fn nsc_collection_is_empty(p: *const c_void) -> bool;
    fn nsc_collection_summary_total(
        p: *const c_void,
        template: *const c_void,
        output: *mut UsageData,
        error: *mut *mut c_void,
    ) -> bool;
    fn nsc_collection_record_data(
        p: *const c_void,
        ident: *const c_void,
        uid: i32,
        set: i32,
        tag: i32,
        start: i64,
        end: i64,
        entry: UsageData,
        error: *mut *mut c_void,
    ) -> bool;
    fn nsc_collection_record_collection(
        p: *const c_void,
        other: *const c_void,
        error: *mut *mut c_void,
    ) -> bool;
    fn nsc_collection_remove_uids(
        p: *const c_void,
        uids: *const i32,
        len: usize,
        error: *mut *mut c_void,
    ) -> bool;
    fn nsc_collection_remove_history_before(
        p: *const c_void,
        cutoff: i64,
        error: *mut *mut c_void,
    ) -> bool;
    fn nsc_collection_read(p: *const c_void, ops: *const ReadOps, error: *mut *mut c_void) -> bool;
    fn nsc_collection_write(
        p: *const c_void,
        ops: *const WriteOps,
        error: *mut *mut c_void,
    ) -> bool;
}
