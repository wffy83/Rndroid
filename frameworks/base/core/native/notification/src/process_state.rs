// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Process-shared owner of `Notification.processAllowlistToken`.
//!
//! This file is the one Framework shared DSO state; Notification value/Builder code may remain
//! in rlibs linked by multiple images without duplicating this original process static.

use binder::unstable_api::{new_spibinder, AIBinder, AsNative};
use binder::SpIBinder;
use std::sync::Mutex;

extern "C" {
    fn AIBinder_incStrong(binder: *mut AIBinder);
    fn AIBinder_decStrong(binder: *mut AIBinder);
}

static PROCESS_ALLOWLIST_TOKEN: Mutex<Option<SpIBinder>> = Mutex::new(None);

/// Store a borrowed Binder reference exactly at NMS construction. Assignment releases the
/// previous strong reference, matching the original static field's ordinary replacement.
/// # Safety
/// `token` is null or a live borrowed AIBinder held strongly by the caller through this call.
#[no_mangle]
pub unsafe extern "C" fn native_notification_set_process_allowlist_token(token: *mut AIBinder) {
    let next = if token.is_null() {
        None
    } else {
        AIBinder_incStrong(token);
        let value = new_spibinder(token);
        if value.is_none() {
            AIBinder_decStrong(token);
        }
        value
    };
    *PROCESS_ALLOWLIST_TOKEN
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = next;
}

/// Transfer one new strong reference to a client. The client adopts it with `new_spibinder`.
/// # Safety
/// The caller must adopt a nonnull result exactly once and eventually release it.
#[no_mangle]
pub unsafe extern "C" fn native_notification_get_process_allowlist_token() -> *mut AIBinder {
    PROCESS_ALLOWLIST_TOKEN
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .as_ref()
        .map_or(std::ptr::null_mut(), |token| {
            let mut retained = token.clone();
            let raw = retained.as_native_mut();
            AIBinder_incStrong(raw);
            raw
        })
}
