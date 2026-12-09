// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Binder defaults and BinderProxy's per-object blocking warning state.
//! State is shared across Framework images, never stored in ProcessState or a service client.
use std::{cell::Cell, ffi::c_void, sync::atomic::{AtomicBool, Ordering}};
use native_monitor_client::Monitor;
use once_cell::sync::Lazy;

static WARN_ON_BLOCKING: AtomicBool = AtomicBool::new(false);
thread_local! { static THREAD_WARN: Cell<Option<bool>> = Cell::new(None); }
struct Proxy { warn: AtomicBool }
static PROXY_CREATION: Lazy<Monitor> = Lazy::new(Monitor::new);
extern "C" {
    fn native_framework_binder_proxy_find(binder: *const c_void, proxy: *mut bool) -> *const c_void;
    fn native_framework_binder_proxy_attach(binder: *const c_void, record: *mut c_void) -> *const c_void;
    fn native_framework_binder_debug_build() -> bool;
    fn native_framework_binder_allow_blocking_impl(binder: *mut c_void);
}
unsafe fn proxy_record(binder: *const c_void) -> *const Proxy {
    let mut proxy = false;
    let existing = native_framework_binder_proxy_find(binder, &mut proxy);
    if !proxy || !existing.is_null() { return existing.cast(); }
    // Original BinderProxy shared creation monitor, not a new non-reentrant native lock.
    let _guard = PROXY_CREATION.enter();
    let existing = native_framework_binder_proxy_find(binder, &mut proxy);
    if !existing.is_null() { return existing.cast(); }
    let record = Box::into_raw(Box::new(Proxy {
        warn: AtomicBool::new(WARN_ON_BLOCKING.load(Ordering::SeqCst)),
    }));
    let previous = native_framework_binder_proxy_attach(binder, record.cast());
    if previous.is_null() { record } else { drop(Box::from_raw(record)); previous.cast() }
}
/// Original javaObjectForIBinder/BinderProxy.getInstance captures the current
/// process default at the first conversion, before any subsequent global
/// setWarnOnBlocking or per-object allow/default/copy/transact operation.
/// # Safety
/// binder is null or a borrowed platform IBinder retained through this call.
// ABI-INTEROP: javaObjectForIBinder
#[no_mangle]
pub unsafe extern "C" fn native_framework_binder_proxy_materialize(binder: *const c_void) {
    if !binder.is_null() { let _ = proxy_record(binder); }
}
/// Export the client entry from Rust; the allocating DSO's C++ conversion stays private.
/// # Safety
/// binder borrows a live AIBinder throughout the synchronous call.
#[no_mangle]
pub unsafe extern "C" fn native_framework_binder_allow_blocking(binder: *mut c_void) {
    native_framework_binder_allow_blocking_impl(binder);
}
fn thread_warn() -> bool {
    THREAD_WARN.with(|slot| match slot.get() {
        Some(value) => value,
        None => { let value = WARN_ON_BLOCKING.load(Ordering::SeqCst); slot.set(Some(value)); value },
    })
}
/// Binder.setWarnOnBlocking: changes only the default, not existing proxies or ThreadLocals.
pub fn set_warn_on_blocking(value: bool) {
    WARN_ON_BLOCKING.store(value, Ordering::SeqCst);
}
/// Original thread-local override. No libbinder scheduling or calling-identity change.
#[no_mangle]
pub extern "C" fn native_framework_binder_allow_blocking_for_thread() {
    THREAD_WARN.with(|slot| slot.set(Some(false)));
}
/// Original defaultBlockingForCurrentThread captures the current process default.
#[no_mangle]
pub extern "C" fn native_framework_binder_default_blocking_for_thread() {
    THREAD_WARN.with(|slot| slot.set(Some(WARN_ON_BLOCKING.load(Ordering::SeqCst))));
}
/// # Safety
/// Called once by the Binder attachment destructor, after all Binder references have gone away.
#[no_mangle]
pub unsafe extern "C" fn native_framework_binder_proxy_record_destroy(record: *mut c_void) {
    drop(Box::from_raw(record.cast::<Proxy>()));
}
/// # Safety
/// binder is null or a borrowed platform IBinder, retained throughout this call.
#[no_mangle]
pub unsafe extern "C" fn native_framework_binder_allow_platform(binder: *const c_void) {
    let record = proxy_record(binder);
    if let Some(record) = record.as_ref() { record.warn.store(false, Ordering::SeqCst); }
    // Original native-Java Binders have no Proxy warning field; local C++
    // BinderProxy objects use the same record as remote proxies above.
}
/// # Safety
/// binder is null or a borrowed platform IBinder, retained throughout this call.
#[no_mangle]
pub unsafe extern "C" fn native_framework_binder_default_platform(binder: *const c_void) {
    let record = proxy_record(binder);
    if let Some(record) = record.as_ref() {
        record.warn.store(WARN_ON_BLOCKING.load(Ordering::SeqCst), Ordering::SeqCst);
    }
}
/// # Safety
/// Both platform Binder objects remain retained throughout the call; null/local are unchanged.
#[no_mangle]
pub unsafe extern "C" fn native_framework_binder_copy_allow_platform(from: *const c_void, to: *const c_void) {
    let from = proxy_record(from);
    let to = proxy_record(to);
    if let (Some(from), Some(to)) = (from.as_ref(), to.as_ref()) {
        to.warn.store(from.warn.load(Ordering::SeqCst), Ordering::SeqCst);
    }
}
/// BinderProxy.transact's warning entry for the currently selected generated C++ callers.
/// Returns its cached warnOnBlocking for reply handling. The current methods have no
/// PropagateAllowBlocking consumer; general Parcel propagation/other proxy entries remain open.
/// # Safety
/// binder borrows the retained platform target. No native Binder lock may be held: logging
/// can reenter Framework Binder. The caller must not confuse this with libbinder CallRestriction.
#[no_mangle]
pub unsafe extern "C" fn native_framework_binder_proxy_begin(binder: *const c_void, flags: u32) -> bool {
    let record = proxy_record(binder);
    let Some(record) = record.as_ref() else { return false; };
    let warn = record.warn.load(Ordering::SeqCst);
    // Preserve Java short-circuiting: allowed objects/oneway calls do not initialize ThreadLocal.
    if warn && flags & 1 == 0 && thread_warn() {
        // Two volatile operations, not compare-exchange: Java permits concurrent first warnings.
        record.warn.store(false, Ordering::SeqCst);
        let message = "Outgoing transactions from this process must be FLAG_ONEWAY";
        let cause = format!("java.lang.Throwable\n{}", std::backtrace::Backtrace::force_capture());
        if native_framework_binder_debug_build() {
            crate::native_log_wtf::wtf(crate::native_log_wtf::MAIN, "Binder", message, Some(&cause));
        } else {
            crate::native_log_wtf::warning(crate::native_log_wtf::MAIN, "Binder", &format!("{message}\n{cause}"));
        }
        false
    } else { warn }
}
