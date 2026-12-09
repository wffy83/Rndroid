// SPDX-License-Identifier: GPL-2.0-only WITH Classpath-exception-2.0
//! Original ReentrantReadWriteLock.NonfairSync for AppSearchImpl. Its read and
//! write modes share the original AQS queue/state and Thread park/interrupt
//! owner. No service-local wait queue, extra thread or replacement scheduler.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_aqs_exclusive::Exclusive as Aqs;
#[cfg(not(native_framework_libcore))]
use native_core_oj::native_throwable_sdk_owner;
use native_handler_runtime::CallbackFailure;
use native_thread_client::Thread;
use std::{marker::PhantomData, rc::Rc, sync::{Mutex, MutexGuard}};

const SHARED_UNIT: u32 = 1 << 16;
const MAX_COUNT: u32 = (1 << 16) - 1;
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
fn maximum_count() -> CallbackFailure {
    unsafe { native_throwable_sdk::constructor_failure(crate::native_throwable_sdk_owner::error_message(
        Some(&"Maximum lock count exceeded".to_utf16_vec()))) }
}
fn illegal_monitor(message: Option<&str>) -> CallbackFailure {
    let message = message.map(|value| value.to_utf16_vec());
    unsafe { native_throwable_sdk::constructor_failure(crate::native_throwable_sdk_owner::illegal_monitor_state(message.as_deref())) }
}
fn thread_id(thread: &Thread) -> Result<i64, CallbackFailure> {
    thread.identity_fields().map(|identity| identity.id).ok_or_else(|| CallbackFailure::new(
        std::io::Error::new(std::io::ErrorKind::InvalidData,
            "NativeBoundary: read/write lock requires the original constructed current Thread")))
}
/// The actual per-instance NonfairSync and read HoldCounter fields. Native
/// short borrows replace only the Java ThreadLocal lookup/cache mechanism.
/// Keep this object at its stable original address while a hold is live.
struct ReadHolds { first_reader: Option<Thread>, first_count: u32, counters: Vec<(i64, u32)> }
/// Original nonfair read/write Sync with the same AQS state and queue.
pub struct ReentrantReadWriteLock { aqs: Aqs, read_holds: Mutex<ReadHolds> }
impl Default for ReentrantReadWriteLock { fn default() -> Self { Self::new() } }
impl ReentrantReadWriteLock {
    /// Original default constructor selects NonfairSync, state zero and no
    /// exclusive owner or read holds. The AQS queue remains lazily null.
    pub fn new() -> Self { Self { aqs: Aqs::new(), read_holds: Mutex::new(ReadHolds {
        first_reader: None, first_count: 0, counters: Vec::new() }) } }
    fn try_write(&self, current: &Thread) -> Result<bool, CallbackFailure> {
        let state = self.aqs.state() as u32;
        let writes = state & MAX_COUNT;
        if state != 0 {
            if writes == 0 || !self.aqs.is_owner(current) { return Ok(false); }
            if writes == MAX_COUNT { return Err(maximum_count()); }
            self.aqs.set_state(state.wrapping_add(1) as i32);
            return Ok(true);
        }
        // NonfairSync.writerShouldBlock is false: a new writer may barge.
        if !self.aqs.compare_state(0, 1) { return Ok(false); }
        self.aqs.set_owner(Some(current.clone()));
        Ok(true)
    }
    fn try_read(&self, current: &Thread, id: i64) -> Result<bool, CallbackFailure> {
        loop {
            let state = self.aqs.state() as u32;
            let writes = state & MAX_COUNT;
            if writes != 0 {
                if !self.aqs.is_owner(current) { return Ok(false); }
            } else if self.aqs.apparently_first_queued_is_exclusive() {
                let holds = lock(&self.read_holds);
                let first = holds.first_reader.as_ref().map_or(false, |reader| reader.as_ptr() == current.as_ptr());
                if !first && !holds.counters.iter().any(|(holder, count)| *holder == id && *count != 0) { return Ok(false); }
            }
            if state >> 16 == MAX_COUNT { return Err(maximum_count()); }
            if !self.aqs.compare_state(state as i32, state.wrapping_add(SHARED_UNIT) as i32) { continue; }
            // The original shared-state CAS commits BEFORE its HoldCounter
            // lookup/allocation. A failed latter step does not roll it back.
            let mut holds = lock(&self.read_holds);
            if state >> 16 == 0 {
                holds.first_reader = Some(current.clone());
                holds.first_count = 1;
            } else if holds.first_reader.as_ref().map_or(false, |reader| reader.as_ptr() == current.as_ptr()) {
                holds.first_count += 1;
            } else if let Some(position) = holds.counters.iter().position(|(holder, _)| *holder == id) {
                holds.counters[position].1 += 1;
            } else {
                if holds.counters.try_reserve(1).is_err() {
                    drop(holds);
                    return Err(native_throwable_sdk::out_of_memory_failure());
                }
                holds.counters.push((id, 1));
            }
            return Ok(true);
        }
    }
    /// Original WriteLock.lock, uninterruptible and reentrant on the same
    /// Thread. Only a successful acquisition constructs the original hold.
    pub fn write(&self) -> Result<Guard<'_>, CallbackFailure> {
        let current = Thread::current();
        self.aqs.acquire_fallible(false, || self.try_write(&current))?;
        Ok(Guard { owner: self, mode: Mode::Write, thread: current,
            id: 0, _thread_affinity: PhantomData })
    }
    /// Original ReadLock.lock and shared propagation. A writer can downgrade
    /// by acquiring read on itself; a reader cannot upgrade without releasing.
    pub fn read(&self) -> Result<Guard<'_>, CallbackFailure> {
        let current = Thread::current();
        let id = thread_id(&current)?;
        self.aqs.acquire_fallible(true, || self.try_read(&current, id))?;
        Ok(Guard { owner: self, mode: Mode::Read, thread: current,
            id, _thread_affinity: PhantomData })
    }
    fn unlock_write(&self, current: &Thread) -> Result<(), CallbackFailure> {
        self.aqs.release(|| {
            if !self.aqs.is_owner(current) { return Err(illegal_monitor(None)); }
            let state = (self.aqs.state() as u32).wrapping_sub(1);
            let free = state & MAX_COUNT == 0;
            if free { self.aqs.set_owner(None); }
            self.aqs.set_state(state as i32);
            Ok(free)
        })
    }
    fn unlock_read(&self, current: &Thread, id: i64) -> Result<(), CallbackFailure> {
        {
            let mut holds = lock(&self.read_holds);
            if holds.first_reader.as_ref().map_or(false, |reader| reader.as_ptr() == current.as_ptr()) {
                if holds.first_count == 1 { holds.first_reader = None; }
                else { holds.first_count -= 1; }
            } else if let Some(position) = holds.counters.iter().position(|(holder, _)| *holder == id) {
                if holds.counters[position].1 == 1 { holds.counters.remove(position); }
                else { holds.counters[position].1 -= 1; }
            } else {
                drop(holds);
                return Err(illegal_monitor(Some("attempt to unlock read lock, not locked by current thread")));
            }
        }
        let released = loop {
            let state = self.aqs.state() as u32;
            let next = state.wrapping_sub(SHARED_UNIT);
            if self.aqs.compare_state(state as i32, next as i32) { break next == 0; }
        };
        if released { self.aqs.release_shared(|| true); }
        Ok(())
    }
}
enum Mode { Read, Write }
/// One original same-thread hold. The Java finally unlock is RAII here;
/// moving a live hold to another Thread is prohibited by its native type.
pub struct Guard<'a> { owner: &'a ReentrantReadWriteLock, mode: Mode,
    thread: Thread, id: i64, _thread_affinity: PhantomData<Rc<()>> }
impl Drop for Guard<'_> {
    fn drop(&mut self) {
        let result = match self.mode { Mode::Read => self.owner.unlock_read(&self.thread, self.id),
            Mode::Write => self.owner.unlock_write(&self.thread) };
        // Only the holder-created Guard can invoke this private release. The
        // acquired count and Thread identity have not escaped to another API.
        assert!(result.is_ok(), "same-thread original read/write hold release");
    }
}
