// SPDX-License-Identifier: GPL-2.0-only WITH Classpath-exception-2.0
//! CountDownLatch, Sync's original count state, interruptible await and shared release.
#![allow(missing_docs)]
use crate::native_aqs_exclusive::Exclusive as Aqs;
use native_thread_abi::UncaughtFailure;
use std::ffi::c_void;

mod abi;
use abi::OwnedLatch;
pub use abi::Interrupted;
struct Sync { aqs: Aqs }
impl Sync {
    fn try_acquire_shared(&self) -> bool { self.aqs.state() == 0 }
    fn try_release_shared(&self) -> bool {
        loop {
            let count = self.aqs.state();
            if count == 0 { return false; }
            let next = count.wrapping_sub(1);
            if self.aqs.compare_state(count, next) { return next == 0; }
        }
    }
}
/// Original CountDownLatch stored directly in its Rust consumer.
pub struct CountDownLatch { sync: Sync }

impl CountDownLatch {
    /// Validates the count before constructing the original AQS state.
    pub fn new(count: i32) -> Result<Self, UncaughtFailure> {
        if count < 0 {
            use native_throwable_print_abi::{leaf, BorrowedException, LocalExceptionReadout};
            use native_throwable_text_abi::{CatchMembership, Description};
            extern "C" { fn native_stack_trace_capture() -> *mut c_void; }
            let trace = unsafe { native_stack_trace_capture() };
            let description = Description::utf8("java.lang.IllegalArgumentException", Some("count < 0"))
                .with_catch_membership(CatchMembership::IllegalArgument);
            let describe = if description.code() == 0 {
                Some(leaf::native_throwable_leaf_describe_utf8 as native_throwable_text_abi::Describe)
            } else { None };
            let root = unsafe { leaf::native_throwable_leaf_create(description, trace) };
            return Err(UncaughtFailure {
                error: native_thread_abi::Failure { payload: root,
                    destroy: Some(leaf::native_throwable_leaf_release), describe },
                thread_death: false, print_stack: Some(leaf::native_throwable_leaf_print),
                readout: BorrowedException { context: root, operations: LocalExceptionReadout { print_no_args: None,
                    describe, print_stack: Some(leaf::native_throwable_leaf_print),
                    leaf_view: Some(leaf::native_throwable_leaf_view), root_view: None, get_cause: None,
                    unknown_host: false, dead_system: false, java_error: false,
                    thread_death: false, runtime_exception: true,
                } },
            });
        }
        let aqs = Aqs::new();
        aqs.set_state(count);
        Ok(Self { sync: Sync { aqs } })
    }

    pub fn one() -> Self {
        Self::new(1).unwrap_or_else(|_| unreachable!("constant positive count"))
    }

    pub fn count_down(&self) {
        self.sync.aqs.release_shared(|| self.sync.try_release_shared());
    }

    pub fn count(&self) -> i64 { i64::from(self.sync.aqs.state()) }

    pub fn await_interruptibly(&self) -> Result<(), Interrupted> {
        self.sync.aqs.acquire_shared_interruptibly(|| self.sync.try_acquire_shared())
            .map_err(Interrupted::new)
    }

    pub fn await_nanos_interruptibly(&self, nanos: i64) -> Result<bool, Interrupted> {
        self.sync.aqs.try_acquire_shared_nanos(nanos, || self.sync.try_acquire_shared())
            .map_err(Interrupted::new)
    }
}

// API: C:java.util.concurrent.CountDownLatch#<init>(int)
#[no_mangle]
unsafe extern "C" fn native_count_down_latch_create(count: i32,
    output: *mut OwnedLatch, failure: &mut UncaughtFailure) -> bool {
    match CountDownLatch::new(count) {
        Ok(latch) => {
            output.write(OwnedLatch { object: Box::into_raw(Box::new(latch)).cast(), destroy: release_latch });
            true
        }
        Err(error) => { *failure = error; false }
    }
}

// API: C:java.util.concurrent.CountDownLatch#<init>(int)
unsafe extern "C" fn release_latch(raw: *mut c_void) {
    drop(Box::from_raw(raw.cast::<CountDownLatch>()));
}

// API: M:java.util.concurrent.CountDownLatch#countDown()
#[no_mangle]
unsafe extern "C" fn native_count_down_latch_count_down(raw: *const c_void) {
    (*raw.cast::<CountDownLatch>()).count_down();
}

// API: M:java.util.concurrent.CountDownLatch#getCount()
#[no_mangle]
unsafe extern "C" fn native_count_down_latch_get_count(raw: *const c_void) -> i64 {
    (*raw.cast::<CountDownLatch>()).count()
}

// API: M:java.util.concurrent.CountDownLatch#await()
#[no_mangle]
unsafe extern "C" fn native_count_down_latch_await(
    raw: *const c_void, failure: &mut UncaughtFailure,
) -> bool {
    match (*raw.cast::<CountDownLatch>()).await_interruptibly() {
        Ok(()) => true,
        Err(error) => { *failure = error.into_uncaught(); false }
    }
}

// API: M:java.util.concurrent.CountDownLatch#await(long,java.util.concurrent.TimeUnit)
#[no_mangle]
unsafe extern "C" fn native_count_down_latch_await_nanos(
    raw: *const c_void, nanos: i64, failure: &mut UncaughtFailure,
) -> i32 {
    match (*raw.cast::<CountDownLatch>()).await_nanos_interruptibly(nanos) {
        Ok(true) => 1,
        Ok(false) => 0,
        Err(error) => { *failure = error.into_uncaught(); -1 }
    }
}
