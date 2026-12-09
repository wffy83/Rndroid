// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original five-argument ThreadPoolExecutor constructor with an unbounded LBQ.
//! Queue/factory state is allocated here, in the shared Runtime owner, not its consumer.

use super::{DefaultThreadFactory, Factory, LinkedBlockingQueue, Pool, WorkQueue};
use std::{ffi::c_void, sync::Arc};

/// Constructs the same TPE used by each ShortcutBitmapSaver. TimeUnit.toNanos has already
/// produced `keep_alive_ns`; the selected queue is the original unbounded LinkedBlockingQueue.
/// Constructor validation is performed by the existing Pool owner. Construction starts no
/// worker, and dropping the returned reference is not an implicit shutdown.
///
/// # Safety
/// The calling thread is an attached original Runtime Thread. The caller owns the returned
/// reference and releases it using the existing native_thread_pool_release operation.
/// failure is writable and initially null. On a failed shared-Core constructor it receives
/// the owned original CallbackFailure; success leaves the slot unchanged.
// API: C:java.util.concurrent.ThreadPoolExecutor#<init>(int,int,long,java.util.concurrent.TimeUnit,java.util.concurrent.BlockingQueue<java.lang.Runnable>)
#[no_mangle]
pub unsafe extern "C" fn native_thread_pool_lbq_create(
    core: i32,
    maximum: i32,
    keep_alive_ns: i64,
    failure:*mut *mut c_void,
) -> *const c_void {
    let queue = WorkQueue::Fixed(LinkedBlockingQueue::new());
    let factory = DefaultThreadFactory::new();
    publish(Pool::new(core, maximum, keep_alive_ns, queue, Factory::Default(factory)), failure)
}

// Shared original constructor failure, after queue/factory creation and validation.
pub(super) unsafe fn publish(pool: Option<Arc<Pool>>, failure: *mut *mut c_void) -> *const c_void {
    match pool {
        Some(pool)=>Arc::into_raw(pool).cast(),
        None=>{
            #[cfg(native_core_shared_owners)]
            failure.write(native_throwable_sdk::constructor_failure(
                crate::native_throwable_sdk_owner::pool_illegal_argument()).into_owned_handle());
            #[cfg(not(native_core_shared_owners))]
            {let _=failure;}
            std::ptr::null()
        }
    }
}
