// Copyright (C) 2019 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! frameworks/base/core/java/com/android/internal/util/TraceBuffer.java.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
use native_application_abi::Reference;
use native_core_oj::{native_file_output_stream::FileOutputStream,
    native_file_path_owner::{FilePath, OperationError}};
use native_handler_runtime::CallbackFailure;
use parking_lot::ReentrantMutex;
use std::{collections::VecDeque, ffi::c_void,
    sync::{Arc, Mutex, atomic::{AtomicI32, Ordering}}};

/// One same mutable framework ProtoOutputStream owner.
pub type Proto = Arc<Mutex<crate::native_proto_output::Output>>;
/// Default-provider buffer used by the actual platform consumers.
pub type TraceBuffer = Buffer<Mutex<crate::native_proto_output::Output>, ProtoOutputStreamProvider>;
/// Synchronous original eviction/reset consumer; captures must not strongly retain the buffer.
pub type Dequeued<T> = Arc<dyn Fn(&T) -> Result<(), CallbackFailure> + Send + Sync>;

/// Original provider capability; serialization is selected by the actual producer.
/// The queue contains the same proto owners, never byte/size snapshots.
pub trait TraceOutput {
    /// Writes one original OutputStream byte-array operation, preserving its failure.
    fn write_bytes(&mut self, bytes: &[u8]) -> Result<(), CallbackFailure>;
}
impl TraceOutput for FileOutputStream {
    /// Writes one original OutputStream byte-array operation, preserving its failure.
    fn write_bytes(&mut self, bytes: &[u8]) -> Result<(), CallbackFailure> {
        self.write(bytes).map_err(stream_failure)
    }
}
/// Original provider operations for one actual proto representation.
pub trait ProtoProvider<T: Clone> {
    /// The original encapsulating proto type.
    type Header;
    /// Reads the current proto size, rather than an insertion-time snapshot.
    fn get_item_size(&self, proto: &T) -> Result<i32, CallbackFailure>;
    /// Serializes the same current proto, keeping any compaction state in that owner.
    fn get_bytes(&self, proto: &T) -> Result<Vec<u8>, CallbackFailure>;
    /// Writes the encapsulating proto and the live same-owner queue.
    fn write(&self, header: &Self::Header, queue: &QueueView<'_, T>, output: &mut dyn TraceOutput)
        -> Result<(), CallbackFailure>;
}

/// Live read-only queue view required by the actual providers. A provider's
/// callbacks receive one owned proto at a time, with no data borrow held across it.
pub struct Entries<T> { entries: Mutex<VecDeque<T>> }
/// Per-operation proto leases, retired by the caller after its exclusion gate.
/// - entries / borrowed original queue / live traversal / enclosing operation.
/// - selected / owned temporary proto leases / protects callback arguments / operation RETURN.
pub struct QueueView<'a, T> { entries: &'a Entries<T>, selected: Mutex<Vec<T>> }
impl<T> Entries<T> {
    fn view(&self) -> QueueView<'_, T> { QueueView { entries: self, selected: Mutex::new(Vec::new()) } }
}
impl<T: Clone> QueueView<'_, T> {
    /// Current queue element count.
    pub fn size(&self) -> usize {
        self.entries.entries.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len()
    }
    /// Visits the bounded traversal without holding a queue borrow across callbacks.
    pub fn for_each(&self, mut visit: impl FnMut(&T) -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure> {
        let count = self.size();
        for index in 0..count {
            let item = self.entries.entries.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(index).cloned().ok_or_else(native_throwable_sdk::concurrent_modification_failure)?;
            self.selected.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(item.clone());
            visit(&item)?;
        }
        Ok(())
    }
}

/// One original per-consumer buffer. Holding table:
/// - provider / owned producer capability / live size, bytes and write / buffer drop.
/// - entries / owned same proto owners / FIFO tracing data / eviction, successful reset or drop.
/// - dequeued / owned optional consumer / original synchronous eviction/reset callback / buffer drop.
/// - gate / owner-private recursive exclusion / add, reset, file write, status and callbacks / drop.
/// There is no monitor wait-set: the private Java notify has no wait consumer.
/// Capacity/getters remain independent relaxed fields, as the original unsynchronized
/// methods; safe short queue locks do not create another authority or callback domain.
/// Removed proto owners retire after the data lock and exclusion gate are released.
/// Queue storage always holds Arc<T>: retaining under its short lock cannot invoke
/// user Clone code. Existing callbacks do not structurally reenter the queue.
/// Compatibility limitation (no current consumer): a custom provider/dequeue that
/// removes entries during traversal follows the native live logical queue cursor,
/// rather than Java ArrayDeque's private physical-array cursor. This is not used
/// to claim arbitrary Java container-mutation compatibility.
pub struct Buffer<T, P> {
    capacity: AtomicI32,
    used: AtomicI32,
    gate: ReentrantMutex<()>,
    entries: Entries<Arc<T>>,
    provider: P,
    dequeued: Option<Dequeued<Arc<T>>>,
}
impl<T, P> Buffer<T, P> {
    /// Original three-argument constructor with actual provider and optional consumer.
    pub fn with_provider(capacity: i32, provider: P, dequeued: Option<Dequeued<Arc<T>>>) -> Self {
        // The original constructor's reset sees the necessarily empty new queue;
        // no provider/consumer operation is invoked during construction.
        Self { capacity: AtomicI32::new(capacity), used: AtomicI32::new(0),
            gate: ReentrantMutex::new(()), entries: Entries { entries: Mutex::new(VecDeque::new()) },
            provider, dequeued }
    }
    /// Original unsynchronized setter; changing capacity alone does not evict.
    pub fn set_capacity(&self, capacity: i32) { self.capacity.store(capacity, Ordering::Relaxed); }
    /// Capacity minus current usage with original signed-int wrapping.
    pub fn get_available_space(&self) -> i32 {
        self.capacity.load(Ordering::Relaxed).wrapping_sub(self.used.load(Ordering::Relaxed))
    }
    /// Current queue element count.
    pub fn size(&self) -> usize {
        self.entries.entries.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len()
    }
    /// Original test-visible current usage.
    pub fn get_buffer_size(&self) -> i32 { self.used.load(Ordering::Relaxed) }
    /// Original three-line status while holding this buffer exclusion domain.
    pub fn get_status(&self) -> String {
        let _gate = self.gate.lock();
        format!("Buffer size: {} bytes\nBuffer usage: {} bytes\nElements in the buffer: {}",
            self.capacity.load(Ordering::Relaxed), self.get_buffer_size(), self.size())
    }
}
impl Buffer<Mutex<crate::native_proto_output::Output>, ProtoOutputStreamProvider> {
    /// Original default-provider, no-consumer constructor.
    pub fn new(capacity: i32) -> Self { Self::with_dequeued(capacity, None) }
    /// Original default-provider constructor with a dequeue callback.
    pub fn with_dequeued(capacity: i32, dequeued: Option<Dequeued<Proto>>) -> Self {
        Self::with_provider(capacity, ProtoOutputStreamProvider, dequeued)
    }
}
impl<T, P> Buffer<T, P> {
    /// Calls the original callbacks before clearing; a callback failure keeps its prefix.
    pub fn reset_buffer(&self) -> Result<(), CallbackFailure> {
        let selected = self.entries.view();
        let gate = self.gate.lock();
        if let Some(dequeued) = &self.dequeued {
            if let Err(failure) = selected.for_each(|item| dequeued(item)) {
                drop(gate); drop(selected); return Err(failure);
            }
        }
        let retired = std::mem::take(&mut *self.entries.entries.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner));
        self.used.store(0, Ordering::Relaxed);
        drop(gate);
        drop(retired);
        drop(selected);
        Ok(())
    }
}
impl<T, P: ProtoProvider<Arc<T>>> Buffer<T, P> {
    /// Original live-size insertion and FIFO eviction, preserving partial failure state.
    pub fn add(&self, proto: Arc<T>) -> Result<(), CallbackFailure> {
        let size = self.provider.get_item_size(&proto)?;
        if size > self.capacity.load(Ordering::Relaxed) {
            return Err(native_throwable_sdk::illegal_state_message(Some(&format!(
                "Trace object too large for the buffer. Buffer size:{} Object size: {}",
                self.capacity.load(Ordering::Relaxed), size).encode_utf16().collect::<Vec<_>>())));
        }
        let mut proto = Some(proto);
        let gate = self.gate.lock();
        let mut retired = Vec::new();
        // Preserve the original cached availableSpace value across each dequeue callback.
        let result = (|| {
            let mut available = self.get_available_space();
            while available < size {
                let item = self.entries.entries.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .pop_front().ok_or_else(|| native_throwable_sdk::illegal_state_message(Some(
                        &"No element to discard from buffer".encode_utf16().collect::<Vec<_>>())))?;
                retired.push(item);
                let item = retired.last().unwrap();
                // Java compound assignment reads used before the provider callback.
                let used = self.used.load(Ordering::Relaxed);
                let item_size = self.provider.get_item_size(item)?;
                self.used.store(used.wrapping_sub(item_size), Ordering::Relaxed);
                available = self.get_available_space();
                if let Some(dequeued) = &self.dequeued { dequeued(item)?; }
            }
            self.entries.entries.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .push_back(proto.take().unwrap());
            self.used.store(self.used.load(Ordering::Relaxed).wrapping_add(size), Ordering::Relaxed);
            Ok(())
        })();
        drop(gate);
        drop(retired);
        drop(proto);
        result
    }
    /// Original test-visible byte equality against each current proto.
    pub fn contains(&self, other: &[u8]) -> Result<bool, CallbackFailure> {
        let count = self.size();
        for index in 0..count {
            let item = self.entries.entries.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(index).cloned().ok_or_else(native_throwable_sdk::concurrent_modification_failure)?;
            if self.provider.get_bytes(&item)? == other { return Ok(true); }
        }
        Ok(false)
    }
    /// Original delete/open/readable/write/flush/close sequence under the buffer gate.
    pub fn write_trace_to_file(&self, file: &FilePath, header: &P::Header)
        -> Result<(), CallbackFailure> {
        let selected = self.entries.view();
        let gate = self.gate.lock();
        file.delete().map_err(file_failure)?;
        let mut stream = FileOutputStream::open(file.as_utf16(), false).map_err(stream_failure)?;
        let result = (|| {
            file.set_readable(true, false).map_err(file_failure)?;
            self.provider.write(header, &selected, &mut stream)?;
            // FileOutputStream inherits OutputStream.flush's no-op.
            Ok(())
        })();
        // try-with-resources closes on success and every provider/policy/write failure,
        // retaining the actual primary and the original close failure when both fail.
        let closed = stream.close().map_err(stream_failure);
        let result = match (result, closed) {
            (Err(primary), Err(close)) => Err(native_throwable_sdk::suppress_close(primary, close)),
            (Err(primary), _) => Err(primary),
            (_, closed) => closed,
        };
        drop(gate);
        drop(selected);
        drop(stream);
        result
    }
}
fn stream_failure(error: native_core_oj::native_file_output_stream::Error) -> CallbackFailure {
    match error.into_uncaught() {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        Err(original) => CallbackFailure::new(original),
    }
}
fn file_failure(error: native_core_oj::native_file_path_owner::QueryError) -> CallbackFailure {
    match OperationError::from(error).into_policy_uncaught() {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        Err(original) => CallbackFailure::new(original),
    }
}

/// Original default provider, backed by the same shared framework proto encoder.
pub struct ProtoOutputStreamProvider;
impl ProtoProvider<Proto> for ProtoOutputStreamProvider {
    type Header = Proto;
    /// Reads the current proto size, rather than an insertion-time snapshot.
    fn get_item_size(&self, proto: &Proto) -> Result<i32, CallbackFailure> {
        Ok(proto.lock().unwrap_or_else(std::sync::PoisonError::into_inner).raw_size())
    }
    /// Serializes the same current proto, keeping any compaction state in that owner.
    fn get_bytes(&self, proto: &Proto) -> Result<Vec<u8>, CallbackFailure> {
        let mut proto = proto.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let depth = proto.depth();
        if depth != 0 {
            return Err(native_throwable_sdk::illegal_argument_message(Some(&format!(
                "Trying to compact with {depth} missing calls to endObject").encode_utf16().collect::<Vec<_>>())));
        }
        proto.get_bytes().map_err(CallbackFailure::new)
    }
    /// Writes the encapsulating proto and the live same-owner queue.
    fn write(&self, header: &Proto, queue: &QueueView<'_, Proto>, output: &mut dyn TraceOutput)
        -> Result<(), CallbackFailure> {
        output.write_bytes(&self.get_bytes(header)?)?;
        queue.for_each(|proto| output.write_bytes(&self.get_bytes(proto)?))
    }
}

// The two current APP consumers expose construction only; their positive tracer
// methods remain their own unfinished units. Keep their real provider/consumer
// owners, without inventing callable operations or using the default provider.
// Holding: provider/dequeued / owned actual APP References / original fields / buffer drop;
// code / independent APP code lease / protects their release callbacks / released last.
struct CustomProvider { _provider: Reference, _dequeued: Reference, _code: Reference }
type CustomBuffer = Buffer<Reference, CustomProvider>;
/// # Safety
/// References are matching allocating-owner pairs. The independent code lease
/// protects both original final release callbacks and outlives their return.
// API: C:com.android.internal.util.TraceBuffer#<init>(int,ProtoProvider,Consumer)
#[no_mangle]
pub unsafe extern "C" fn native_trace_buffer_create_custom(capacity: i32,
    provider: *const Reference, dequeued: *const Reference, code: *const Reference) -> *const c_void {
    let code = (*code).clone();
    Arc::into_raw(Arc::new(CustomBuffer::with_provider(capacity,
        CustomProvider { _provider: (*provider).clone(), _dequeued: (*dequeued).clone(), _code: code },
        None))).cast()
}
/// # Safety
/// buffer is one unconsumed APP constructor SDK reference from the matched owner.
// API: C:com.android.internal.util.TraceBuffer#<init>(int,ProtoProvider,Consumer)
#[no_mangle]
pub unsafe extern "C" fn native_trace_buffer_release(buffer: *const c_void) {
    Arc::<CustomBuffer>::decrement_strong_count(buffer.cast());
}
