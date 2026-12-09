// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ZygoteProcess wait retry and escaping-failure regression samples.
use super::*;
use std::cell::{Cell, RefCell};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};

pub(super) fn run() {
    connection_success_does_not_warn_sleep_or_report();
    retry_success_preserves_warning_sleep_order();
    all_401_failures_sleep_before_wtf_and_keep_original_failure();
    normally_returning_wtf_allows_normal_completion();
    typed_failure_keeps_original_readout_and_final_release();
    println!("ZygoteProcess.waitForConnectionToZygote: 5 samples passed");
}

fn connection_success_does_not_warn_sleep_or_report() {
    let calls = Cell::new(0);
    let result: Result<(), ()> = wait_for_connection(
        || {
            calls.set(calls.get() + 1);
            0
        },
        |_| panic!("a successful ABI reply must not warn"),
        || panic!("a successful ABI reply must not sleep"),
        || panic!("a successful ABI reply must not report WTF"),
    );
    assert_eq!(result, Ok(()));
    assert_eq!(calls.get(), 1);
}

fn retry_success_preserves_warning_sleep_order() {
    let events = RefCell::new(Vec::new());
    let mut replies = [111, 4, 0].into_iter();
    let result: Result<(), ()> = wait_for_connection(
        || {
            events.borrow_mut().push("query");
            replies.next().unwrap()
        },
        |_| events.borrow_mut().push("warning"),
        || events.borrow_mut().push("sleep"),
        || panic!("retry success must not report WTF"),
    );
    assert_eq!(result, Ok(()));
    assert_eq!(
        *events.borrow(),
        ["query", "warning", "sleep", "query", "warning", "sleep", "query",]
    );
}

#[derive(Debug)]
struct Producer(Arc<AtomicUsize>);
impl std::fmt::Display for Producer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("original producer failure")
    }
}
impl std::error::Error for Producer {}
impl Drop for Producer {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

fn all_401_failures_sleep_before_wtf_and_keep_original_failure() {
    let events = RefCell::new(Vec::new());
    let destroyed = Arc::new(AtomicUsize::new(0));
    let failure = CallbackFailure::new(Producer(destroyed.clone()));
    let original = failure.clone();
    let result = wait_for_connection(
        || {
            events.borrow_mut().push("query");
            111
        },
        |_| events.borrow_mut().push("warning"),
        || events.borrow_mut().push("sleep"),
        || {
            events.borrow_mut().push("wtf");
            Err(failure)
        },
    );
    let events = events.into_inner();
    assert_eq!(events.len(), 401 * 3 + 1);
    for attempt in events[..401 * 3].chunks_exact(3) {
        assert_eq!(attempt, ["query", "warning", "sleep"]);
    }
    assert_eq!(events.last(), Some(&"wtf"));
    // Exercise the actual canonical SDK lease across the C++-opaque handle boundary.
    let handle = result.unwrap_err().into_owned_handle();
    let returned = unsafe { CallbackFailure::from_owned_handle(handle) };
    assert_eq!(returned, original);
    let uncaught = uncaught_failure(returned);
    assert!(uncaught.readout.context.is_null());
    assert!(uncaught.print_stack.is_none());
    assert_eq!(destroyed.load(Ordering::SeqCst), 0);
    drop(original);
    assert_eq!(destroyed.load(Ordering::SeqCst), 0);
    unsafe {
        uncaught.error.destroy.unwrap()(uncaught.error.payload);
    }
    assert_eq!(destroyed.load(Ordering::SeqCst), 1);
}

fn normally_returning_wtf_allows_normal_completion() {
    let queries = Cell::new(0);
    let sleeps = Cell::new(0);
    let reports = Cell::new(0);
    let result: Result<(), ()> = wait_for_connection(
        || {
            queries.set(queries.get() + 1);
            111
        },
        |_| (),
        || sleeps.set(sleeps.get() + 1),
        || {
            reports.set(reports.get() + 1);
            Ok(())
        },
    );
    assert_eq!(result, Ok(()));
    assert_eq!((queries.get(), sleeps.get(), reports.get()), (401, 401, 1));
}

unsafe extern "C" fn release_producer(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<Producer>()));
}
unsafe extern "C" fn print_producer(
    _: *const c_void,
    _: *const native_throwable_print_abi::PrintStreamOrWriter,
) -> native_throwable_print_abi::CallResult {
    native_throwable_print_abi::CallResult::FormatCode(
        native_throwable_print_abi::FormatCode::UnsupportedReadout,
    )
}

fn typed_failure_keeps_original_readout_and_final_release() {
    let destroyed = Arc::new(AtomicUsize::new(0));
    let payload = Box::into_raw(Box::new(Producer(destroyed.clone()))).cast::<c_void>();
    let mut original = UncaughtFailure::success();
    original.error = Failure {
        payload,
        destroy: Some(release_producer),
        describe: None,
    };
    original.print_stack = Some(print_producer);
    original.thread_death = true;
    original.readout.context = payload;
    original.readout.operations.thread_death = true;
    let failure = unsafe { CallbackFailure::from_uncaught(original) };
    let handle = failure.into_owned_handle();
    let uncaught = uncaught_failure(unsafe { CallbackFailure::from_owned_handle(handle) });
    assert_eq!(uncaught.readout.context, payload);
    assert!(uncaught.thread_death);
    assert!(uncaught.readout.operations.thread_death);
    assert!(uncaught.print_stack.is_some());
    assert_eq!(destroyed.load(Ordering::SeqCst), 0);
    unsafe {
        uncaught.error.destroy.unwrap()(uncaught.error.payload);
    }
    assert_eq!(destroyed.load(Ordering::SeqCst), 1);
}
