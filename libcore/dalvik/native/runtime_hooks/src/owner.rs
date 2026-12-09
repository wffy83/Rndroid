// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! dalvik.system.RuntimeHooks time-zone supplier authority.
#![allow(missing_docs)]
use crate::native_runtime_hooks_abi::{Failure, Supplier, Text, ThreadFailure, UncaughtFailure};
use native_throwable_print_abi::{leaf, BorrowedException, LocalExceptionReadout};
use native_throwable_text_abi::Description;
use parking_lot::Mutex;
use std::{ffi::c_void, sync::Arc};
struct Callback(Supplier);
// The ABI requires thread-shareable supplier context and non-unwinding callbacks.
unsafe impl Send for Callback {}
unsafe impl Sync for Callback {}
impl Drop for Callback {
    fn drop(&mut self) {
        unsafe { (self.0.release)(self.0.context) }
    }
}
static SUPPLIER: Mutex<Option<Arc<Callback>>> = Mutex::new(None);

unsafe fn setter_failure(class: &'static str, message: Option<&str>) -> UncaughtFailure {
    extern "C" { fn native_stack_trace_capture() -> *mut c_void; }
    // Construct at the original throw site, capture before the original nullable message.
    let trace = native_stack_trace_capture();
    let failure = leaf::native_throwable_leaf_create(Description::utf8(class, message), trace);
    let describe = if (*leaf::native_throwable_leaf_view(failure).description).code() == 0 {
        Some(leaf::native_throwable_leaf_describe_utf8 as unsafe extern "C" fn(_, _, _))
    } else { None };
    UncaughtFailure {
        error: ThreadFailure { payload: failure, destroy: Some(leaf::native_throwable_leaf_release), describe },
        thread_death: false, print_stack: Some(leaf::native_throwable_leaf_print),
        readout: BorrowedException { context: failure, operations: LocalExceptionReadout { print_no_args: None,
            describe, print_stack: Some(leaf::native_throwable_leaf_print),
            leaf_view: Some(leaf::native_throwable_leaf_view), root_view: None, get_cause: None,
            java_error: false, thread_death: false, runtime_exception: true, unknown_host: false, dead_system: false,
        } },
    }
}
#[no_mangle]
pub extern "C" fn native_runtime_hooks_supplier_create(callbacks: Supplier) -> *const c_void {
    Arc::into_raw(Arc::new(Callback(callbacks))).cast()
}
#[no_mangle]
pub extern "C" fn native_runtime_hooks_supplier_acquire() -> *const c_void {
    SUPPLIER
        .lock()
        .as_ref()
        .map_or(std::ptr::null(), |s| Arc::into_raw(s.clone()).cast())
}
#[no_mangle]
/// # Safety
/// supplier is a live acquired reference; context/text are valid for the call.
/// A returned failure transfers its original payload to the caller.
pub unsafe extern "C" fn native_runtime_hooks_supplier_get(
    supplier: *const c_void,
    context: *mut c_void,
    text: Text,
) -> Failure {
    let cb = &(*supplier.cast::<Callback>()).0;
    (cb.get)(cb.context, context, text)
}
#[no_mangle]
/// # Safety
/// supplier is one unreleased reference from create or acquire.
pub unsafe extern "C" fn native_runtime_hooks_supplier_release(supplier: *const c_void) {
    drop(Arc::from_raw(supplier.cast::<Callback>()));
}
#[no_mangle]
/// # Safety
/// supplier is null or borrowed from a live create/acquire reference.
pub unsafe extern "C" fn native_runtime_hooks_set_time_zone_supplier(
    supplier: *const c_void,
) -> UncaughtFailure {
    // Original unsynchronized read/check precedes requireNonNull and assignment. Do not turn
    // those statements into an exclusive check-and-set or retain a lock across construction.
    if SUPPLIER.lock().is_some() {
        return setter_failure("java.lang.UnsupportedOperationException",
            Some("zoneIdSupplier instance already set"));
    }
    if supplier.is_null() {
        return setter_failure("java.lang.NullPointerException", None);
    }
    Arc::increment_strong_count(supplier.cast::<Callback>());
    let previous = SUPPLIER.lock().replace(Arc::from_raw(supplier.cast::<Callback>()));
    drop(previous);
    // Original publication precedes invalidation, without holding a supplier lock
    // across the separate TimeZone owner or any later callback.
    native_time_zone_abi::native_time_zone_set_default(std::ptr::null());
    UncaughtFailure::success()
}
