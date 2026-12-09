// SPDX-License-Identifier: GPL-2.0-only WITH Classpath-exception-2.0
//! Owned reference to the one shared CountDownLatch owner, not a service-private counter.
use std::{ffi::c_void, ptr::NonNull};
use native_thread_abi::UncaughtFailure;

mod abi;
use abi::OwnedLatch;
pub use abi::Interrupted;
extern "C" {
    fn native_count_down_latch_create(count: i32, output: *mut OwnedLatch,
        failure: &mut UncaughtFailure) -> bool;
    fn native_count_down_latch_count_down(raw: *const c_void);
    fn native_count_down_latch_get_count(raw: *const c_void) -> i64;
    fn native_count_down_latch_await(raw: *const c_void, failure: &mut UncaughtFailure) -> bool;
    fn native_count_down_latch_await_nanos(raw: *const c_void, nanos: i64,
        failure: &mut UncaughtFailure) -> i32;
}
/// Original CountDownLatch, including shared AQS interruptible await.
pub struct CountDownLatch {
    object: NonNull<c_void>,
    destroy: unsafe extern "C" fn(*mut c_void),
}
// Mutable count/queue state belongs to the shared AQS/Sync owner. Each call borrows this handle.
unsafe impl Send for CountDownLatch {}
unsafe impl Sync for CountDownLatch {}
impl CountDownLatch {
    /// Original CountDownLatch(int), including the original negative-count exception.
    /// Calls the shared CoreOj SDK constructor; APP clients never read private Rust owner layout.
    pub fn new(count: i32) -> Result<Self, UncaughtFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        let mut failure = UncaughtFailure::success();
        if unsafe { native_count_down_latch_create(count, output.as_mut_ptr(), &mut failure) } {
            let output = unsafe { output.assume_init() };
            Ok(Self { object: NonNull::new(output.object).expect("latch allocation"), destroy: output.destroy })
        } else { Err(failure) }
    }
    /// Original constant-one construction used by HalVibration's field initializer.
    pub fn one() -> Self {
        Self::new(1).unwrap_or_else(|_| unreachable!("constant positive count"))
    }
    /// Original CAS decrement; subsequent calls after zero do nothing.
    pub fn count_down(&self) { unsafe { native_count_down_latch_count_down(self.object.as_ptr()); } }
    /// Original getCount's volatile AQS state read, widened to long.
    pub fn count(&self) -> i64 { unsafe { native_count_down_latch_get_count(self.object.as_ptr()) } }
    /// AOSP CountDownLatch.await() using the original shared AQS queue and Thread identity.
    pub fn await_interruptibly(&self) -> Result<(), Interrupted> {
        let mut failure = UncaughtFailure::success();
        if unsafe { native_count_down_latch_await(self.object.as_ptr(), &mut failure) } { Ok(()) }
        else { Err(Interrupted::new(failure)) }
    }
    /// Original timed await after TimeUnit.toNanos, on this same latch/AQS queue.
    /// A pending interrupt takes precedence even over a zero count; timeout returns false.
    /// Err consumes the interrupt flag, leaving restoration to the original caller's catch.
    pub fn await_nanos_interruptibly(&self, nanos: i64) -> Result<bool, Interrupted> {
        let mut failure = UncaughtFailure::success();
        match unsafe { native_count_down_latch_await_nanos(self.object.as_ptr(), nanos, &mut failure) } {
            1 => Ok(true),
            0 => Ok(false),
            -1 => Err(Interrupted::new(failure)),
            _ => unreachable!("CountDownLatch timed await result"),
        }
    }
}
impl Drop for CountDownLatch {
    fn drop(&mut self) { unsafe { (self.destroy)(self.object.as_ptr()); } }
}
