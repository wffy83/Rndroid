// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Process-shared android.accounts.Account.sAccessedAccounts identity set.
//! The value type remains in Account's Rust client; this is only its original static state.
use std::{ffi::c_void, sync::Mutex};
use native_monitor_client::Monitor;
use once_cell::sync::Lazy;

static MONITOR: Lazy<Monitor> = Lazy::new(Monitor::new);
static ACCESSED: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

/// # Safety
/// UTF-8 name/type and callback context remain live throughout this synchronous call.
/// The callback must not unwind; it runs under the original reentrant Account monitor.
#[no_mangle]
pub unsafe extern "C" fn native_account_parcel_access(
    name: *const u8,
    name_len: usize,
    kind: *const u8,
    kind_len: usize,
    context: *mut c_void,
    accessed_callback: unsafe extern "C" fn(*mut c_void),
) {
    let _monitor = MONITOR.enter();
    let name = std::str::from_utf8_unchecked(std::slice::from_raw_parts(name, name_len));
    let kind = std::str::from_utf8_unchecked(std::slice::from_raw_parts(kind, kind_len));
    let mut accessed = ACCESSED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if accessed.iter().any(|(n, k)| n == name && k == kind) {
        return;
    }
    accessed.push((name.to_owned(), kind.to_owned()));
    // Reentrant calls may mutate the set. Keep the Android monitor, but no Rust data
    // lock or exclusive borrow, across ServiceManager, Binder and Log callbacks.
    drop(accessed);
    accessed_callback(context);
}

// The C ABI has no owned output and no cleanup method: the original static set lives
// until process death, and Account equality deliberately ignores accessId.
