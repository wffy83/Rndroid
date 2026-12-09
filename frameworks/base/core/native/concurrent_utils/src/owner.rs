// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/util/ConcurrentUtils.java
//   Copyright (C) 2016 The Android Open Source Project

//! ConcurrentUtils.newFixedThreadPool's original per-instance named ThreadFactory.
use native_thread_client::{Thread, UncaughtFailure};
#[cfg(not(native_framework_libcore))]
use native_thread_client::{Run, ThreadTarget};
#[cfg(native_framework_libcore)]
use native_thread_client::RustRun;
mod wait;
#[cfg(native_framework_libcore)]
pub use wait::{wait_for_future_no_interrupt, WaitError};
#[cfg(not(native_framework_libcore))]
use native_thread_pool_executor_client::{FactoryOutcome, ThreadFactory};
use std::{ffi::c_void, sync::atomic::{AtomicI32, Ordering}};
#[cfg(native_framework_libcore)]
use crate::native_thread_pool_executor::{RustThreadFactory, RustThreadPool};
#[cfg(native_framework_libcore)]
use std::sync::Arc;

struct NamedFactory {
    prefix: Vec<u16>,
    thread_num: AtomicI32,
    priority: i32,
}
impl NamedFactory {
    fn new(prefix: &[u16], priority: i32) -> Self {
        Self { prefix: prefix.to_vec(), priority, thread_num: AtomicI32::new(0) }
    }

    fn next_name(&self) -> Vec<u16> {
        let number = self.thread_num.fetch_add(1, Ordering::SeqCst).wrapping_add(1);
        let mut name = self.prefix.clone();
        name.extend(number.to_string().encode_utf16());
        name
    }
}

#[cfg(native_framework_libcore)]
struct PriorityRun { body: Arc<dyn RustRun>, priority: i32 }

#[cfg(native_framework_libcore)]
impl RustRun for PriorityRun {
    unsafe fn run(&self, thread: *const c_void) -> UncaughtFailure {
        match crate::native_process_priority::set_current_thread_priority(self.priority) {
            Ok(()) => self.body.run(thread),
            Err(error) => error.into_uncaught(),
        }
    }
}

#[cfg(native_framework_libcore)]
impl RustThreadFactory for NamedFactory {
    unsafe fn new_thread(&self, body: Arc<dyn RustRun>) -> Result<Thread, UncaughtFailure> {
        // Inherit the original creating Thread's state at newThread, not pool construction.
        let run = Arc::new(PriorityRun { body, priority: self.priority });
        Thread::from_construction(crate::native_thread::create_named_rust(&self.next_name(), 0, run))
            .map_err(|error| error.uncaught().expect("original Thread constructor failure"))
    }
}

/// Original named, fixed-size executor. Construction starts no workers.
#[cfg(native_framework_libcore)]
pub fn new_fixed_thread_pool(size: i32, name: &[u16], priority: i32)
    -> Result<RustThreadPool, native_handler_runtime::CallbackFailure> {
    RustThreadPool::fixed_with_rust_factory(size, Arc::new(NamedFactory::new(name, priority)))
}

#[cfg(not(native_framework_libcore))]
struct PriorityRun { body: ThreadTarget, priority: i32 }

#[cfg(not(native_framework_libcore))]
unsafe extern "C" fn invoke(context: *mut c_void, thread: *const c_void) -> UncaughtFailure {
    let run = &*context.cast::<PriorityRun>();
    match crate::native_process_priority::set_current_thread_priority(run.priority) {
        // The Process owner supplies its original error and printing/capture operations.
        Err(error) => error.into_uncaught(),
        Ok(()) => {
            let body = run.body.as_raw();
            (body.invoke)(body.context, thread)
        }
    }
}
#[cfg(not(native_framework_libcore))]
unsafe extern "C" fn release_run(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<PriorityRun>()));
}
#[cfg(not(native_framework_libcore))]
unsafe extern "C" fn new_thread(context: *mut c_void, body: ThreadTarget) -> FactoryOutcome {
    let factory = &*context.cast::<NamedFactory>();
    let name = factory.next_name();
    let wrapper = Box::into_raw(Box::new(PriorityRun { body, priority: factory.priority }));
    let target = ThreadTarget::from_raw(Run { context: wrapper.cast(), invoke, release: release_run });
    // new Thread(name): inherit the caller's original group/daemon/priority here, not at
    // factory creation as Executors.DefaultThreadFactory would do.
    match Thread::with_target(&name, 0, target, None) {
        Ok(thread) => FactoryOutcome::Constructed(thread.into_raw()),
        Err(error) => FactoryOutcome::Thrown(error.uncaught().expect("original Thread constructor failure")),
    }
}
#[cfg(not(native_framework_libcore))]
unsafe extern "C" fn release_factory(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<NamedFactory>()));
}
/// Creates the original per-pool factory, without reserving a default-factory pool number.
/// # Safety
/// Prefix is borrowed UTF-16 for this call. The returned factory owns its context; the caller
/// transfers it to the shared executor or releases it once, keeping this image loaded.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_concurrent_utils_named_factory(prefix: *const u16, length: usize,
    priority: i32) -> ThreadFactory {
    let prefix = if length == 0 { &[] } else { std::slice::from_raw_parts(prefix, length) };
    ThreadFactory { context: Box::into_raw(Box::new(NamedFactory::new(prefix, priority))).cast(),
        new_thread, release: release_factory }
}
