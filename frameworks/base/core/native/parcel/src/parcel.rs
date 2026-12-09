// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Parcel.java: native storage/two pools and basic values/buffers.
//!
//! Holding table:
//! * Parcel -> Body: member / exclusive live object; transfers to its original bounded
//!   owned/holder pool on explicit recycle, or dies at the last legal Rust owner.
//! * Body -> native: member (owned) / scoped external borrow (holder) / AParcel
//!   carrier around the one libbinder Parcel;
//!   owned bodies destroy that Parcel, borrowed holders only destroy the carrier.
//! * pool -> Body.next: member / exclusive original pool chain, removed before init;
//!   the single process pool mutex protects only these two chains/counts.
//! * Body -> helper/cookies/squash caches: members / original per-instance references;
//!   clone helper before a callback, clear cookies before freeBuffer, and drop
//!   replaced references outside the pool lock. Later value/container members
//!   use these same fields, not a second Parcel or a second auxiliary-state map.
//! * helper snapshot -> subclass receiver: external loan / one virtual call /
//!   released after callback completion even if that callback replaces the field.
//! Live helper/cache objects may contain local Rc/RefCell data. The private
//! pooled capability is issued only after DEFAULT/no-receiver and every empty
//! auxiliary field have been checked; their last release precedes the pool lock.
//!
//! Java explicitly forbids touching a Parcel after recycle. A Rust handle then
//! keeps only the double-recycle diagnostic; its exclusive Body moves into the
//! pool. Illegal stale aliases cannot revive or race a subsequently obtained Body.
//! Drop replaces finalize and destroys storage; it never implicitly recycles.
//! The mature appendFrom algorithm requires different native source/destination
//! storage (its memcpy/source pointer are not self-reallocation safe). The safe
//! API enforces that exclusive destination vs shared source borrow. obtain_holder
//! retains its source's exclusive loan; two safe holders cannot alias that source.
//! No public C handle for appendFrom is introduced by this subunit.
//! mNativeSize has no reads/writes in this Android 14 source and needs no Native
//! field. Global allocation counters remain exclusively in libbinder.

use crate::native_parcel_owner::native;
use binder::binder_impl::{BorrowedParcel, Parcel as NativeParcel};
use binder::unstable_api::AsNative;
use binder::SpIBinder;
use native_binder_death::proxy;
use native_handler_runtime::CallbackFailure;
use native_utf16::EncodeUtf16 as _;
use std::any::Any;
use std::ffi::c_void;
use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::Mutex;

/// Original reply flag set by the Binder owner for an allow-blocking object.
pub const FLAG_IS_REPLY_FROM_BLOCKING_ALLOWED_OBJECT: i32 = 1;
/// Original generated-client flag requesting allow-blocking propagation.
pub const FLAG_PROPAGATE_ALLOW_BLOCKING: i32 = 2;
const POOL_SIZE: usize = 32;

/// The overridable four methods of Parcel.ReadWriteHelper.
/// Call NoHelper methods when accessing the same Parcel to avoid recursion.
/// Callbacks receive a short exclusive borrow and may replace their own helper.
/// They must not retain the Parcel, a native view, or raw pointers beyond the call.
/// Receivers are local to the live Parcel's thread; Rc/RefCell state is permitted.
pub trait StringReadWrite {
    /// Original default writeString8 body.
    fn write_string8(
        &self,
        parcel: &mut Parcel,
        value: Option<&[u16]>,
    ) -> Result<(), CallbackFailure> {
        parcel.write_string8_no_helper(value)
    }
    /// Original default writeString16 body.
    fn write_string16(
        &self,
        parcel: &mut Parcel,
        value: Option<&[u16]>,
    ) -> Result<(), CallbackFailure> {
        parcel.write_string16_no_helper(value)
    }
    /// Original default readString8 body.
    fn read_string8(&self, parcel: &mut Parcel) -> Result<Option<Vec<u16>>, CallbackFailure> {
        parcel.read_string8_no_helper()
    }
    /// Original default readString16 body.
    fn read_string16(&self, parcel: &mut Parcel) -> Result<Option<Vec<u16>>, CallbackFailure> {
        parcel.read_string16_no_helper()
    }
}

/// Original helper reference. DEFAULT is a canonical, allocation-free identity;
/// a separately constructed base helper still makes hasReadWriteHelper true.
/// Holding table: methods / local member Rc / synchronous virtual calls /
/// final helper replacement or final owning Parcel/callback snapshot release.
#[derive(Clone)]
pub struct ReadWriteHelper {
    canonical: bool,
    methods: Option<Rc<dyn StringReadWrite>>,
}
impl ReadWriteHelper {
    /// Original process-wide ReadWriteHelper.DEFAULT identity.
    pub const DEFAULT: Self = Self {
        canonical: true,
        methods: None,
    };
    /// Original public base-class constructor, distinct from DEFAULT.
    pub const fn new() -> Self {
        Self {
            canonical: false,
            methods: None,
        }
    }
    /// A real subclass receiver; its four default methods may be overridden.
    pub fn subclass(methods: Rc<dyn StringReadWrite>) -> Self {
        Self {
            canonical: false,
            methods: Some(methods),
        }
    }
    /// Original virtual helper writeString8; the base implementation bypasses helpers.
    pub fn write_string8(
        &self,
        parcel: &mut Parcel<'_>,
        value: Option<&[u16]>,
    ) -> Result<(), CallbackFailure> {
        match &self.methods {
            Some(methods) => methods.write_string8(parcel, value),
            None => parcel.write_string8_no_helper(value),
        }
    }
    /// Original virtual helper writeString16.
    pub fn write_string16(
        &self,
        parcel: &mut Parcel<'_>,
        value: Option<&[u16]>,
    ) -> Result<(), CallbackFailure> {
        match &self.methods {
            Some(methods) => methods.write_string16(parcel, value),
            None => parcel.write_string16_no_helper(value),
        }
    }
    /// Original virtual helper readString8.
    pub fn read_string8(
        &self,
        parcel: &mut Parcel<'_>,
    ) -> Result<Option<Vec<u16>>, CallbackFailure> {
        match &self.methods {
            Some(methods) => methods.read_string8(parcel),
            None => parcel.read_string8_no_helper(),
        }
    }
    /// Original virtual helper readString16.
    pub fn read_string16(
        &self,
        parcel: &mut Parcel<'_>,
    ) -> Result<Option<Vec<u16>>, CallbackFailure> {
        match &self.methods {
            Some(methods) => methods.read_string16(parcel),
            None => parcel.read_string16_no_helper(),
        }
    }
}
impl Default for ReadWriteHelper {
    fn default() -> Self {
        Self::new()
    }
}

/// Original stateless Parcelable.Creator<String>.
pub struct StringCreator;
/// Original Parcel.STRING_CREATOR, using this Parcel's helper-aware string read.
pub const STRING_CREATOR: StringCreator = StringCreator;
impl StringCreator {
    /// Original createFromParcel delegates to Parcel.readString, including null.
    pub fn create_from_parcel(
        &self,
        parcel: &mut Parcel<'_>,
    ) -> Result<Option<Vec<u16>>, CallbackFailure> {
        parcel.read_string()
    }
    /// Original new String[size], initially all null references.
    pub fn new_array(&self, length: i32) -> Result<Vec<Option<Vec<u16>>>, CallbackFailure> {
        if length < 0 {
            return Err(native_throwable_sdk::negative_array_size_message(Some(
                &length.to_string().to_utf16_vec(),
            )));
        }
        let mut array = Vec::new();
        array
            .try_reserve_exact(length as usize)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        array.resize_with(length as usize, || None);
        Ok(array)
    }
}

// The advanced cookie/squash algorithms belong to the later registered
// subunit. Their original per-instance leases live here so lifecycle cleanup
// cannot become an independent side table. No container/creator codec is added.
#[derive(Default)]
struct Auxiliary {
    class_cookies: Option<Box<dyn Any>>,
    allow_squashing: bool,
    written_squashable_parcelables: Option<Box<dyn Any>>,
    read_squashable_parcelables: Option<Box<dyn Any>>,
}
impl Auxiliary {
    fn reset_squashing(&mut self) -> Result<(), CallbackFailure> {
        squashing_diagnostic(self.allow_squashing)?;
        self.written_squashable_parcelables = None;
        self.read_squashable_parcelables = None;
        self.allow_squashing = false;
        Ok(())
    }
}

fn squashing_diagnostic(allow_squashing: bool) -> Result<(), CallbackFailure> {
    if allow_squashing {
        crate::native_log_wtf::wtf_message(
            crate::native_log_wtf::SYSTEM,
            "Parcel",
            "allowSquashing wasn't restored.",
        )
        .map_err(log_failure)?;
    }
    Ok(())
}

enum Carrier {
    Owned(NativeParcel),
    Holder(*mut c_void),
}
impl Carrier {
    fn pointer(&self) -> *mut c_void {
        match self {
            Self::Owned(native) => native.as_native().cast_mut().cast(),
            Self::Holder(pointer) => *pointer,
        }
    }
    fn borrow(&self) -> BorrowedParcel<'_> {
        // Same exclusive native storage, bounded by its live Parcel/Body. The
        // holder uses a borrowed view, never NDK Parcel::from_raw (whose Send
        // contract forbids a carrier indirectly pointing into a dispatch stack).
        unsafe { BorrowedParcel::from_raw(self.pointer().cast()).expect("live native carrier") }
    }
}
impl Drop for Carrier {
    fn drop(&mut self) {
        if let Self::Holder(pointer) = self {
            unsafe {
                native::native_parcel_destroy_carrier(*pointer);
            }
        }
    }
}
struct Body {
    native: Option<Carrier>,
    owns_native: bool,
    flags: i32,
    helper: ReadWriteHelper,
    auxiliary: Auxiliary,
    next: Option<PooledBody>,
}

// A pool entry is a separate, private ownership capability. Live Body is NOT
// Send: its carrier may point into a thread's original Binder dispatch frame.
// The only constructor below accepts owned storage or an already detached empty
// holder. Its next entries have passed the same constructor recursively.
struct PooledBody(Box<Body>);
impl PooledBody {
    fn new(body: Box<Body>) -> Self {
        assert!(
            match &body.native {
                Some(Carrier::Owned(_)) => body.owns_native,
                None => !body.owns_native,
                Some(Carrier::Holder(_)) => false,
            },
            "a pool entry must not retain borrowed native storage"
        );
        assert!(
            body.helper.canonical
                && body.helper.methods.is_none()
                && body.auxiliary.class_cookies.is_none()
                && body.auxiliary.written_squashable_parcelables.is_none()
                && body.auxiliary.read_squashable_parcelables.is_none()
                && !body.auxiliary.allow_squashing
                && body.flags == 0,
            "a pool entry must have DEFAULT helper and no live business state"
        );
        Self(body)
    }
}
// PooledBody::new establishes the actual carrier ownership, independently of
// any lifetime spelling. A live helper/cache may be !Send and MUST be released
// on its owning thread before this conversion. The checked DEFAULT helper and
// empty auxiliary fields retain no such object; only owned NDK storage (Send)
// or an empty holder remains. No mutable Body access is exposed on a pooled
// entry, and extraction consumes it before init can install a holder/helper.
unsafe impl Send for PooledBody {}
impl Body {
    fn allocate() -> Result<Box<Self>, CallbackFailure> {
        let value = Self {
            native: None,
            owns_native: false,
            flags: 0,
            helper: ReadWriteHelper::DEFAULT,
            auxiliary: Auxiliary::default(),
            next: None,
        };
        // This replaces the original new Parcel object allocation; unlike
        // infallible Box::new, its failure is the original OutOfMemoryError.
        let pointer =
            unsafe { std::alloc::alloc(std::alloc::Layout::new::<Self>()).cast::<Self>() };
        if pointer.is_null() {
            return Err(native_throwable_sdk::out_of_memory_failure());
        }
        unsafe {
            pointer.write(value);
            Ok(Box::from_raw(pointer))
        }
    }
    unsafe fn init(&mut self, borrowed: *mut c_void) -> Result<(), CallbackFailure> {
        let carrier = native::native_parcel_create(borrowed);
        if carrier.is_null() {
            return Err(native_throwable_sdk::out_of_memory_failure());
        }
        self.native = Some(if borrowed.is_null() {
            Carrier::Owned(
                NativeParcel::from_raw(carrier.cast()).expect("nonnull owned native carrier"),
            )
        } else {
            Carrier::Holder(carrier)
        });
        self.owns_native = borrowed.is_null();
        Ok(())
    }
}
impl Drop for Body {
    fn drop(&mut self) {
        // Java's finalize does not recycle; a finalizer's thrown exception is
        // ignored. Preserve the original reset diagnostic, then always release
        // native storage in Rust even when that finalizer diagnostic fails.
        let _ = self.auxiliary.reset_squashing();
        self.native = None;
    }
}

struct Pools {
    owned: Option<PooledBody>,
    holder: Option<PooledBody>,
    owned_size: usize,
    holder_size: usize,
}
static POOLS: Mutex<Pools> = Mutex::new(Pools {
    owned: None,
    holder: None,
    owned_size: 0,
    holder_size: 0,
});

/// The original Parcel object with exclusive access to its original native
/// storage and per-instance state. This new API is !Send and !Sync for BOTH
/// owned and borrowed objects; no current consumer transfers it across threads.
/// A 'static borrow does not prove storage ownership. Future owned transfer
/// requires an actual distinct ownership capability, not a lifetime assertion.
/// Every view/callback is bounded by an exclusive borrow.
/// Explicit recycle releases buffers and returns the Body to one of two pools;
/// ordinary Drop destroys it, replacing the original finalize-only release.
pub struct Parcel<'a> {
    body: Option<Box<Body>>,
    recycled: bool,
    _source: PhantomData<&'a mut BorrowedParcel<'a>>,
}
/// Synchronous original obtain(long) holder over a real borrowed Binder Parcel.
/// The lifetime prevents the holder escaping its dispatch or deleting its source.
/// Explicit recycle returns its empty Body to the holder pool; Drop only destroys
/// the nonowning carrier. Neither path frees or clears the caller's native data.
pub type ParcelHolder<'a> = Parcel<'a>;

fn original_status(code: i32) -> Result<(), CallbackFailure> {
    if code == 0 {
        Ok(())
    } else {
        Err(native_binder_failure_sdk::status_to_callback_failure(
            proxy::parcel_write_failure(code),
        ))
    }
}
fn log_failure(failure: crate::native_log_wtf::LogPrintFailure) -> CallbackFailure {
    #[cfg(target_os = "android")]
    {
        failure.into_callback_failure()
    }
    #[cfg(not(target_os = "android"))]
    {
        CallbackFailure::new(failure)
    }
}
fn runtime(message: &str) -> CallbackFailure {
    native_throwable_sdk::runtime_exception_message(Some(&message.to_utf16_vec()))
}
fn array_region<'a>(
    bytes: &'a [u8],
    offset: i32,
    length: i32,
) -> Result<&'a [u8], CallbackFailure> {
    checked_array_range(bytes.len(), offset, length).map(|range| &bytes[range])
}

fn checked_array_range(size: usize, offset: i32, length: i32)
    -> Result<std::ops::Range<usize>, CallbackFailure> {
    if offset < 0
        || length < 0
        || offset as usize > size
        || length as usize > size - offset as usize
    {
        return Err(native_throwable_sdk::array_index_out_of_bounds_message(
            Some(
                &format!(
                    "length={}; regionStart={offset}; regionLength={length}",
                    size
                )
                .to_utf16_vec(),
            ),
        ));
    }
    Ok(offset as usize..offset as usize + length as usize)
}

impl Parcel<'_> {
    fn body(&self) -> &Body {
        self.body
            .as_deref()
            .expect("Parcel must not be touched after recycle")
    }
    fn body_mut(&mut self) -> &mut Body {
        self.body
            .as_deref_mut()
            .expect("Parcel must not be touched after recycle")
    }
    fn native(&self) -> &Carrier {
        self.body()
            .native
            .as_ref()
            .expect("live Parcel has its native storage")
    }
    fn pointer(&self) -> *const c_void {
        self.native().pointer()
    }
    fn pointer_mut(&mut self) -> *mut c_void {
        self.native().pointer()
    }

    /// Original obtain(), taking only from the owned pool and allocating on miss.
    pub fn obtain() -> Result<Parcel<'static>, CallbackFailure> {
        let body = {
            let mut pools = POOLS.lock().unwrap();
            match pools.owned.take() {
                None => None,
                Some(mut body) => {
                    pools.owned = body.0.next.take();
                    pools.owned_size -= 1;
                    Some(body.0)
                }
            }
        };
        let mut body = match body {
            Some(body) => body,
            None => {
                let mut body = Body::allocate()?;
                unsafe {
                    body.init(std::ptr::null_mut())?;
                }
                body
            }
        };
        body.helper = ReadWriteHelper::DEFAULT;
        Ok(Parcel {
            body: Some(body),
            recycled: false,
            _source: PhantomData,
        })
    }

    /// Original obtain(IBinder): obtain first, then mark the same native Parcel.
    pub fn obtain_for_binder(binder: &mut SpIBinder) -> Result<Parcel<'static>, CallbackFailure> {
        let mut parcel = Self::obtain()?;
        unsafe {
            native::native_parcel_mark_for_binder(
                parcel.pointer_mut(),
                binder.as_native_mut().cast(),
            );
        }
        Ok(parcel)
    }

    /// Original obsolete obtain(int), which always throws UnsupportedOperationException.
    pub fn obtain_int(_native: i32) -> Result<Parcel<'static>, CallbackFailure> {
        Err(native_throwable_sdk::unsupported_operation_message(None))
    }

    /// Original obtain(long), selecting the holder pool even for a zero pointer.
    /// A zero pointer creates owned storage and recycle then selects the owned pool.
    /// # Safety
    /// A nonnull pointer is the original mutable android::Parcel, exclusively
    /// borrowed until this handle is recycled/dropped. The caller must prevent
    /// escapes, deletion and independently reentrant access throughout that borrow.
    pub unsafe fn obtain_native<'a>(native: *mut c_void) -> Result<Parcel<'a>, CallbackFailure> {
        let body = {
            let mut pools = POOLS.lock().unwrap();
            match pools.holder.take() {
                None => None,
                Some(mut body) => {
                    pools.holder = body.0.next.take();
                    pools.holder_size -= 1;
                    Some(body.0)
                }
            }
        };
        let mut body = match body {
            Some(body) => body,
            None => Body::allocate()?,
        };
        body.init(native)?;
        Ok(Parcel {
            body: Some(body),
            recycled: false,
            _source: PhantomData,
        })
    }

    /// Lifetime-bounded original obtain(long) for an actual NDK Binder dispatch.
    pub fn obtain_holder<'a>(
        source: &'a mut BorrowedParcel<'_>,
    ) -> Result<ParcelHolder<'a>, CallbackFailure> {
        let native = unsafe { native::native_parcel_platform(source.as_native_mut().cast()) };
        unsafe { Self::obtain_native(native) }
    }

    /// Borrow this SAME native Parcel for an existing mature Binder/SDK call.
    /// Neither the view nor pointers derived from it may escape. An independently
    /// reentrant C callback must not reconstruct a second mutable Parcel reference;
    /// helper reentry instead receives this exclusive Parcel borrow directly.
    pub fn with_borrowed<R>(&mut self, call: impl FnOnce(&mut BorrowedParcel<'_>) -> R) -> R {
        let native = self
            .body_mut()
            .native
            .as_mut()
            .expect("live Parcel has its native storage");
        call(&mut native.borrow())
    }

    /// Original recycle: mark recycled, clear cookies, freeBuffer, then push to
    /// the matching bounded pool. A second recycle reports the original WTF.
    pub fn recycle(&mut self) -> Result<(), CallbackFailure> {
        if self.recycled {
            return self.double_recycle();
        }
        self.recycled = true;
        let cookies = self.body_mut().auxiliary.class_cookies.take();
        drop(cookies);
        self.free_buffer()?;
        let mut body = self.body.take().expect("first recycle has a Body");
        let owned = body.owns_native;
        // Original mNativePtr = 0 BEFORE pool lock for the borrowed holder.
        if !owned {
            body.native = None;
        }
        // Detach/destroy the borrowed carrier before constructing the only
        // Send capability. Pool-full destruction and all releases stay outside
        // the mutex; the live public Parcel never gains this capability.
        let mut body = PooledBody::new(body);
        let mut pools = POOLS.lock().unwrap();
        let size = if owned {
            pools.owned_size
        } else {
            pools.holder_size
        };
        if size < POOL_SIZE {
            if owned {
                body.0.next = pools.owned.take();
                pools.owned = Some(body);
                pools.owned_size += 1;
            } else {
                body.0.next = pools.holder.take();
                pools.holder = Some(body);
                pools.holder_size += 1;
            }
        } else {
            drop(pools);
            drop(body); // native destruction and helper releases never hold pool sync.
        }
        Ok(())
    }
    fn double_recycle(&self) -> Result<(), CallbackFailure> {
        let here = native_throwable_sdk::throwable_message(None)?;
        let trace = unsafe { crate::native_log_output::get_stack_trace_string(Some(here.readout())) }
            .map_err(native_throwable_sdk::callback_failure_from_print_completion)?;
        let prefix = "Recycle called on unowned Parcel. (recycle twice?) Here: ";
        let suffix = " Original recycle call (if DEBUG_RECYCLE): ";
        let mut message = Vec::new();
        message
            .try_reserve_exact(prefix.len() + trace.len() + suffix.len())
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        message.extend(prefix.encode_utf16());
        message.extend_from_slice(&trace);
        message.extend(suffix.encode_utf16());
        // DEBUG_RECYCLE is false in this source, so the original mStack cause is null.
        unsafe {
            crate::native_log_wtf::wtf_exception_units(
                crate::native_log_wtf::MAIN,
                "Parcel",
                Some(&message),
                crate::native_log_wtf::Cause {
                    context: std::ptr::null_mut(),
                    release: None,
                    describe: None,
                    print_stack: None,
                    readout: native_throwable_print_abi::BorrowedException::UNAVAILABLE,
                },
            )
        }
        .map_err(log_failure)?;
        Ok(())
    }
    fn free_buffer(&mut self) -> Result<(), CallbackFailure> {
        self.body_mut().flags = 0;
        // No field borrow spans the original WTF handler or a retired cache's
        // last release. As in Java, a diagnostic failure skips the following reset.
        squashing_diagnostic(self.body().auxiliary.allow_squashing)?;
        let written = self
            .body_mut()
            .auxiliary
            .written_squashable_parcelables
            .take();
        drop(written);
        let read = self.body_mut().auxiliary.read_squashable_parcelables.take();
        drop(read);
        self.body_mut().auxiliary.allow_squashing = false;
        if self.body().owns_native {
            unsafe {
                native::native_parcel_free_buffer(self.pointer_mut());
            }
        }
        self.set_read_write_helper(None);
        Ok(())
    }

    /// Original setReadWriteHelper(null) selects DEFAULT.
    pub fn set_read_write_helper(&mut self, helper: Option<ReadWriteHelper>) {
        let old = std::mem::replace(
            &mut self.body_mut().helper,
            helper.unwrap_or(ReadWriteHelper::DEFAULT),
        );
        drop(old);
    }
    /// Original DEFAULT identity test, including distinct new base helpers.
    pub fn has_read_write_helper(&self) -> bool {
        !self.body().helper.canonical
    }
    /// Original getFlags.
    pub fn flags(&self) -> i32 {
        self.body().flags
    }
    /// Original setFlags.
    pub fn set_flags(&mut self, flags: i32) {
        self.body_mut().flags = flags;
    }
    /// Original addFlags.
    pub fn add_flags(&mut self, flags: i32) {
        self.body_mut().flags |= flags;
    }
    /// Original bit-mask test used by this Parcel's Binder/exception members.
    pub fn has_flags(&self, flags: i32) -> bool {
        (self.flags() & flags) == flags
    }
    /// Original generated-client blocking propagation flag.
    pub fn set_propagate_allow_blocking(&mut self) {
        self.add_flags(FLAG_PROPAGATE_ALLOW_BLOCKING);
    }
    /// Original libbinder sensitive-buffer policy; no shadow Rust byte buffer.
    pub fn mark_sensitive(&mut self) {
        self.with_borrowed(|parcel| parcel.mark_sensitive());
    }
    /// Original nativeIsForRpc.
    pub fn is_for_rpc(&self) -> bool {
        unsafe { native::native_parcel_is_for_rpc(self.pointer()) }
    }
    /// Original native data size, preserving jint width.
    pub fn data_size(&self) -> i32 {
        self.native().borrow().get_data_size()
    }
    /// Original native data availability and libbinder's overflow/fatal policy.
    pub fn data_avail(&self) -> i32 {
        unsafe { native::native_parcel_data_avail(self.pointer()) }
    }
    /// Original native data position, preserving jint width.
    pub fn data_position(&self) -> i32 {
        self.native().borrow().get_data_position()
    }
    /// Original native data capacity.
    pub fn data_capacity(&self) -> i32 {
        unsafe { native::native_parcel_data_capacity(self.pointer()) }
    }
    /// Original setDataSize and unchecked signalExceptionForError.
    pub fn set_data_size(&mut self, size: i32) -> Result<(), CallbackFailure> {
        original_status(unsafe { native::native_parcel_set_data_size(self.pointer_mut(), size) })
    }
    /// Original setDataCapacity and unchecked signalExceptionForError.
    pub fn set_data_capacity(&mut self, size: i32) -> Result<(), CallbackFailure> {
        original_status(unsafe {
            native::native_parcel_set_data_capacity(self.pointer_mut(), size)
        })
    }
    /// Original setDataPosition: native size_t/fatal policy is unchanged.
    pub fn set_data_position(&mut self, position: i32) {
        unsafe {
            native::native_parcel_set_data_position(self.pointer_mut(), position);
        }
    }
    /// Original pushAllowFds returns the previous policy of this actual Parcel.
    pub fn push_allow_fds(&mut self, allow: bool) -> bool {
        self.with_borrowed(|parcel| proxy::push_allow_fds(parcel, allow))
    }
    /// Original restoreAllowFds.
    pub fn restore_allow_fds(&mut self, previous: bool) {
        self.with_borrowed(|parcel| proxy::restore_allow_fds(parcel, previous));
    }
    /// Original native hasFileDescriptors on this Parcel's actual object table.
    pub fn has_file_descriptors(&self) -> bool {
        proxy::has_file_descriptors(&self.native().borrow())
    }
    /// Original native range validation and FD query.
    pub fn has_file_descriptors_in_range(
        &self,
        offset: i32,
        length: i32,
    ) -> Result<bool, CallbackFailure> {
        proxy::has_file_descriptors_in_range(&self.native().borrow(), offset, length)
    }
    /// Original shared native allocation byte count, without a Rust estimate.
    pub fn global_alloc_size() -> i64 {
        unsafe { native::native_parcel_global_alloc_size() }
    }
    /// Original shared native allocation count.
    pub fn global_alloc_count() -> i64 {
        unsafe { native::native_parcel_global_alloc_count() }
    }
    /// Original open ashmem bytes retained by this actual libbinder Parcel.
    pub fn open_ashmem_size(&self) -> i64 {
        unsafe { native::native_parcel_open_ashmem_size(self.pointer()) }
    }

    /// Original marshall, with RPC/object rejection before array allocation.
    pub fn marshall(&self) -> Result<Vec<u8>, CallbackFailure> {
        let mut array = ByteArray::default();
        let branch = unsafe {
            native::native_parcel_marshall(
                self.pointer(),
                (&mut array as *mut ByteArray).cast(),
                allocate_bytes,
            )
        };
        match branch {
            1 => Err(runtime("Tried to marshall an RPC Parcel.")),
            2 => Err(runtime(
                "Tried to marshall a Parcel that contains objects (binders or FDs).",
            )),
            _ => array
                .finish()
                .map(|value| value.expect("nonnull Parcel marshals an array")),
        }
    }
    /// Original unmarshall's negative-length no-op and valid slice/cursor order.
    /// Native safety difference: original JNI's unchecked nonnegative out-of-bounds
    /// memcpy is replaced by ArrayIndexOutOfBoundsException before ANY native
    /// mutation. A null input retains ART GetPrimitiveArrayCritical's JniAbort
    /// at the original acquisition prefix (the VM-free process abort below).
    /// Native allocation failures now propagate the original status instead of
    /// dereferencing writeInplace(nullptr), after the original resize prefix.
    pub fn unmarshall(
        &mut self,
        bytes: Option<&[u8]>,
        offset: i32,
        length: i32,
    ) -> Result<(), CallbackFailure> {
        if length < 0 {
            return Ok(());
        }
        let bytes = bytes.unwrap_or_else(|| std::process::abort());
        let region = array_region(bytes, offset, length)?;
        original_status(unsafe {
            native::native_parcel_unmarshall(self.pointer_mut(), region.as_ptr(), length)
        })
    }
    /// Original appendFrom between DIFFERENT native Parcels transfers bytes and
    /// native object references. Its exclusive/shared borrows exclude same-body
    /// append, whose source pointer can be invalidated by original libbinder.
    pub fn append_from(
        &mut self,
        source: &Parcel,
        offset: i32,
        length: i32,
    ) -> Result<(), CallbackFailure> {
        original_status(unsafe {
            native::native_parcel_append_from(self.pointer_mut(), source.pointer(), offset, length)
        })
    }
    /// Original complete-data comparison, preserving the exact native ordering
    /// value. Its complete libbinder body reads dataSize/data/memcmp despite the
    /// historical non-const declaration: both borrows stay shared and identical
    /// operands are valid. No mutable NDK view or exclusive carrier is created.
    pub fn compare_data(&self, other: &Parcel) -> i32 {
        unsafe { native::native_parcel_compare_data(self.pointer(), other.pointer()) }
    }
    /// Original compareData(a,offsetA,b,offsetB,length), including zero-length validation.
    pub fn compare_data_in_range(
        &self,
        offset: i32,
        other: &Parcel,
        other_offset: i32,
        length: i32,
    ) -> Result<bool, CallbackFailure> {
        let mut same = false;
        original_status(unsafe {
            native::native_parcel_compare_range(
                self.pointer(),
                offset,
                other.pointer(),
                other_offset,
                length,
                &mut same,
            )
        })?;
        Ok(same)
    }

    /// Original reply-header write, sharing AppOps and StrictMode with BinderProxy.
    pub fn write_no_exception(&mut self) -> Result<(), CallbackFailure> {
        self.with_borrowed(crate::native_parcel_owner::write_no_exception)
    }

    /// Original readExceptionCode consumes only AppOps/StrictMode headers and the code.
    pub fn read_exception_code(&mut self) -> Result<i32, CallbackFailure> {
        self.with_borrowed(|reply| crate::native_parcel_owner::read_exception_code(reply))
    }

    /// Original synchronous exception read on this same storage and cursor.
    pub fn read_exception(&mut self) -> Result<(), CallbackFailure> {
        self.with_borrowed(|reply| crate::native_parcel_owner::read_original_sync_exception(reply))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }

    /// Original readException(code,msg), after a caller consumed those two fields.
    pub fn read_exception_with_message(&mut self, code: i32, message: Option<&[u16]>)
        -> Result<(), CallbackFailure> {
        self.with_borrowed(|reply| crate::native_parcel_owner::read_exception_with_message(reply, code, message))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }

    /// Original ordinary scalar exception write, preserving the same error on escape.
    pub fn write_exception(&mut self, original: &CallbackFailure) -> Result<(), CallbackFailure> {
        self.with_borrowed(|reply| crate::native_parcel_owner::write_scalar_exception(reply, original))
    }

    /// Original writeInt, preserving unchecked native error identity.
    pub fn write_int(&mut self, value: i32) -> Result<(), CallbackFailure> {
        self.with_borrowed(|p| proxy::write_int(p, value))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    /// Original writeLong.
    pub fn write_long(&mut self, value: i64) -> Result<(), CallbackFailure> {
        self.with_borrowed(|p| proxy::write_long(p, value))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    /// Original writeFloat (raw IEEE bits).
    pub fn write_float(&mut self, value: f32) -> Result<(), CallbackFailure> {
        self.with_borrowed(|p| proxy::write_float(p, value))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    /// Original writeDouble (raw IEEE bits).
    pub fn write_double(&mut self, value: f64) -> Result<(), CallbackFailure> {
        original_status(unsafe { native::native_parcel_write_double(self.pointer_mut(), value) })
    }
    /// Original writeBoolean, an int32 1 or 0.
    pub fn write_boolean(&mut self, value: bool) -> Result<(), CallbackFailure> {
        self.write_int(i32::from(value))
    }
    /// Original writeByte, sign extended to int32.
    pub fn write_byte(&mut self, value: i8) -> Result<(), CallbackFailure> {
        self.write_int(i32::from(value))
    }
    /// Original value-returning readInt; short read is native zero, not an NDK error.
    pub fn read_int(&mut self) -> i32 {
        proxy::read_int(&self.native().borrow())
    }
    /// Original value-returning readLong.
    pub fn read_long(&mut self) -> i64 {
        proxy::read_long(&self.native().borrow())
    }
    /// Original value-returning readFloat.
    pub fn read_float(&mut self) -> f32 {
        proxy::read_float(&self.native().borrow())
    }
    /// Original value-returning readDouble.
    pub fn read_double(&mut self) -> f64 {
        unsafe { native::native_parcel_read_double(self.pointer()) }
    }
    /// Original readBoolean accepts every nonzero int32.
    pub fn read_boolean(&mut self) -> bool {
        self.read_int() != 0
    }
    /// Original readByte masks to the low byte, then narrows to signed byte.
    pub fn read_byte(&mut self) -> i8 {
        (self.read_int() & 0xff) as i8
    }

    /// Original writeSize: require the value at its first getWidth, then width/height.
    pub fn write_size(
        &mut self,
        value: Option<&crate::native_size_owner::Size>,
    ) -> Result<(), CallbackFailure> {
        let value = value.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.write_int(value.width())?;
        self.write_int(value.height())
    }
    /// Original readSize constructs the original immutable Size owner after two ints.
    pub fn read_size(&mut self) -> crate::native_size_owner::Size {
        let width = self.read_int();
        let height = self.read_int();
        crate::native_size_owner::Size::new(width, height)
    }
    /// Original writeSizeF, preserving width/height order and the actual SizeF value.
    pub fn write_size_f(
        &mut self,
        value: Option<&crate::native_size_owner::size_f::SizeF>,
    ) -> Result<(), CallbackFailure> {
        let value = value.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.write_float(value.width())?;
        self.write_float(value.height())
    }
    /// Original readSizeF reads both floats before the original finite constructor.
    pub fn read_size_f(&mut self) -> Result<crate::native_size_owner::size_f::SizeF, CallbackFailure> {
        let width = self.read_float();
        let height = self.read_float();
        crate::native_size_owner::size_f::SizeF::new(width, height)
    }

    /// Original writeString alias for writeString16 through the helper.
    pub fn write_string(&mut self, value: Option<&[u16]>) -> Result<(), CallbackFailure> {
        self.write_string16(value)
    }
    /// Original helper-aware modified UTF-8 string writer.
    pub fn write_string8(&mut self, value: Option<&[u16]>) -> Result<(), CallbackFailure> {
        let helper = self.body().helper.clone();
        helper.write_string8(self, value)
    }
    /// Original helper-aware UTF-16 string writer.
    pub fn write_string16(&mut self, value: Option<&[u16]>) -> Result<(), CallbackFailure> {
        let helper = self.body().helper.clone();
        helper.write_string16(self, value)
    }
    /// Original writeStringNoHelper alias for UTF-16.
    pub fn write_string_no_helper(&mut self, value: Option<&[u16]>) -> Result<(), CallbackFailure> {
        self.write_string16_no_helper(value)
    }
    /// Original JNI modified UTF-8 writer, bypassing this object's helper.
    pub fn write_string8_no_helper(
        &mut self,
        value: Option<&[u16]>,
    ) -> Result<(), CallbackFailure> {
        self.with_borrowed(|p| proxy::write_string8_utf16(p, value))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    /// Original JNI UTF-16 writer, bypassing this object's helper.
    pub fn write_string16_no_helper(
        &mut self,
        value: Option<&[u16]>,
    ) -> Result<(), CallbackFailure> {
        self.with_borrowed(|p| proxy::write_string16(p, value))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    /// Original readString alias for helper-aware readString16.
    pub fn read_string(&mut self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        self.read_string16()
    }
    /// Original helper-aware modified UTF-8 string reader.
    pub fn read_string8(&mut self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        let helper = self.body().helper.clone();
        helper.read_string8(self)
    }
    /// Original helper-aware UTF-16 string reader.
    pub fn read_string16(&mut self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        let helper = self.body().helper.clone();
        helper.read_string16(self)
    }
    /// Original readStringNoHelper alias for UTF-16.
    pub fn read_string_no_helper(&mut self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        self.read_string16_no_helper()
    }
    /// Original JNI modified UTF-8 reader with fallible returned String allocation.
    pub fn read_string8_no_helper(&mut self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        proxy::read_string8_original(&self.native().borrow())
    }
    /// Original JNI UTF-16 reader with fallible returned String allocation.
    pub fn read_string16_no_helper(&mut self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        proxy::read_string16_original(&self.native().borrow())
    }

    /// Original writeByteArray(nullable full array).
    pub fn write_byte_array(&mut self, bytes: Option<&[u8]>) -> Result<(), CallbackFailure> {
        self.with_borrowed(|p| proxy::write_byte_array(p, bytes))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    /// Original nullable-array test precedes ArrayUtils slice validation and writing.
    pub fn write_byte_array_range(
        &mut self,
        bytes: Option<&[u8]>,
        offset: i32,
        length: i32,
    ) -> Result<(), CallbackFailure> {
        match bytes {
            None => self.write_int(-1),
            Some(bytes) => self.write_byte_array(Some(array_region(bytes, offset, length)?)),
        }
    }
    /// Original createByteArray, including allocation before native readInplace.
    pub fn create_byte_array(&mut self) -> Result<Option<Vec<u8>>, CallbackFailure> {
        proxy::create_byte_array(&self.native().borrow())
    }
    /// Original readByteArray(dest): mismatch throws RuntimeException at the
    /// length prefix; a qualifying null dest preserves the original JniAbort
    /// (GetPrimitiveArrayCritical(null)), with no fabricated Throwable.
    pub fn read_byte_array(&mut self, dest: Option<&mut [u8]>) -> Result<(), CallbackFailure> {
        let (pointer, length) = dest.map_or((std::ptr::null_mut(), 0), |dest| {
            (dest.as_mut_ptr(), dest.len())
        });
        match unsafe { native::native_parcel_read_byte_array(self.pointer(), pointer, length) } {
            1 => Ok(()),
            2 => std::process::abort(),
            _ => Err(runtime("bad array lengths")),
        }
    }
    /// Original writeBlob, retaining libbinder's shared-memory/FD implementation.
    pub fn write_blob(&mut self, bytes: Option<&[u8]>) -> Result<(), CallbackFailure> {
        let (pointer, length) =
            bytes.map_or((std::ptr::null(), 0), |bytes| (bytes.as_ptr(), bytes.len()));
        original_status(unsafe {
            native::native_parcel_write_blob(self.pointer_mut(), pointer, length)
        })
    }
    /// Original nullable-blob slice overload, validating before its length prefix.
    pub fn write_blob_range(
        &mut self,
        bytes: Option<&[u8]>,
        offset: i32,
        length: i32,
    ) -> Result<(), CallbackFailure> {
        match bytes {
            None => self.write_int(-1),
            Some(bytes) => self.write_blob(Some(array_region(bytes, offset, length)?)),
        }
    }
    /// Original readBlob; native Blob mapping is released on success and failure.
    pub fn read_blob(&mut self) -> Result<Option<Vec<u8>>, CallbackFailure> {
        read_blob_from_native(self.pointer())
    }
}

fn read_blob_from_native(pointer: *const c_void) -> Result<Option<Vec<u8>>, CallbackFailure> {
    let mut array = ByteArray::default();
    original_status(unsafe {
        native::native_parcel_read_blob(pointer, (&mut array as *mut ByteArray).cast(), allocate_bytes)
    })?;
    array.finish()
}

/// Reads Parcel.readBlob from the same incoming Binder Parcel and cursor.
#[cfg(native_framework_libcore)]
pub(crate) fn read_blob_from(parcel: &BorrowedParcel<'_>) -> Result<Option<Vec<u8>>, CallbackFailure> {
    read_blob_from_native(parcel.as_native().cast())
}

/// Writes an original fixed Java byte[] range through libbinder's Blob transport.
#[cfg(native_framework_libcore)]
pub(crate) fn write_blob_from_array(parcel: &mut BorrowedParcel<'_>, bytes: &crate::native_byte_array_storage::ByteArray,
    offset: i32, length: i32) -> Result<(), CallbackFailure> {
    let range = checked_array_range(bytes.len() as usize, offset, length)?;
    let pointer = parcel.as_native_mut().cast();
    let result = bytes.with_bytes(|bytes| {
        let value = &bytes[range];
        // Libbinder consumes the loan synchronously and never calls the array owner back.
        unsafe { native::native_parcel_write_blob(pointer, value.as_ptr(), value.len()) }
    });
    original_status(result)
}

impl crate::native_size_owner::size_f::FloatParcel for Parcel<'_> {
    fn write_float(&mut self, value: f32) -> Result<(), CallbackFailure> {
        Parcel::write_float(self, value)
    }
    fn read_float(&mut self) -> f32 {
        Parcel::read_float(self)
    }
}

// Original thermal Parcelable calls borrow this same Parcel and its current
// ReadWriteHelper. The value owner owns only the field ordering/validation.
impl crate::native_parcel_value_io::Read for Parcel<'_> {
    fn read_int(&mut self) -> i32 {
        Parcel::read_int(self)
    }
    fn read_long(&mut self) -> i64 {
        Parcel::read_long(self)
    }
    fn read_float(&mut self) -> f32 {
        Parcel::read_float(self)
    }
    fn read_string(&mut self) -> binder::Result<Option<Vec<u16>>> {
        Parcel::read_string(self).map_err(native_binder_failure_sdk::callback_failure_to_status)
    }
}
impl crate::native_parcel_value_io::Write for Parcel<'_> {
    fn write_int(&mut self, value: i32) -> binder::Result<()> {
        Parcel::write_int(self, value)
            .map_err(native_binder_failure_sdk::callback_failure_to_status)
    }
    fn write_long(&mut self, value: i64) -> binder::Result<()> {
        Parcel::write_long(self, value)
            .map_err(native_binder_failure_sdk::callback_failure_to_status)
    }
    fn write_float(&mut self, value: f32) -> binder::Result<()> {
        Parcel::write_float(self, value)
            .map_err(native_binder_failure_sdk::callback_failure_to_status)
    }
    fn write_string(&mut self, value: Option<&[u16]>) -> binder::Result<()> {
        Parcel::write_string(self, value)
            .map_err(native_binder_failure_sdk::callback_failure_to_status)
    }
}

#[derive(Default)]
struct ByteArray {
    value: Option<Vec<u8>>,
    failure: Option<CallbackFailure>,
}
impl ByteArray {
    fn finish(self) -> Result<Option<Vec<u8>>, CallbackFailure> {
        match self.failure {
            Some(original) => Err(original),
            None => Ok(self.value),
        }
    }
}
// ABI-INTEROP: android_os_Parcel_marshall, android_os_Parcel_readBlob
unsafe extern "C" fn allocate_bytes(context: *mut c_void, length: usize) -> *mut u8 {
    let array = &mut *context.cast::<ByteArray>();
    let mut bytes = Vec::new();
    if bytes.try_reserve_exact(length).is_err() {
        array.failure = Some(native_throwable_sdk::out_of_memory_failure());
        return std::ptr::null_mut();
    }
    bytes.resize(length, 0);
    let pointer = bytes.as_mut_ptr();
    array.value = Some(bytes);
    pointer
}
