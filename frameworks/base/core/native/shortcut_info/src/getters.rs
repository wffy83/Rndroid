// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/pm/ShortcutInfo.java
// Copyright (C) 2016 The Android Open Source Project

//! ShortcutInfo's value getters at the NativeSDK boundary. No service lookup or authority.
//!
//! The existing Shortcut Binder value projection carries Intent extras inline. getIntent
//! therefore clones that last projected Intent, including its original persistable extras;
//! it neither returns a reference to the caller's snapshot nor fabricates a default Intent.

use binder::binder_impl::BorrowedParcel;
use native_shortcut_service_aidl::aidl::com::android::server::pm::nativeshortcut::{
    NativeIntent::NativeIntent, NativeShortcutInfo::NativeShortcutInfo,
};
use std::ffi::c_void;

const FLAG_IMMUTABLE: i32 = 1 << 8;

fn result(value: binder::Result<()>) -> *mut c_void {
    match value {
        Ok(()) => std::ptr::null_mut(),
        Err(status) => native_binder_death::failure::status_to_callback_failure(status)
            .into_owned_handle(),
    }
}

/// Original ShortcutInfo.isImmutable on the returned value's actual flags.
// API: M:android.content.pm.ShortcutInfo#isImmutable()
#[no_mangle]
pub extern "C" fn native_shortcut_info_is_immutable(flags: i32) -> bool {
    flags & FLAG_IMMUTABLE != 0
}

/// Original getId, without truncation, normalization or a new ShortcutService query.
///
/// # Safety
/// `snapshot` is a live scratch AParcel positioned at its complete existing NativeShortcutInfo
/// value. `output` is an empty writable scratch AParcel. Neither handle is retained. These
/// transport cursors are not the ShortcutInfo object or its Android observable state.
// API: M:android.content.pm.ShortcutInfo#getId()
#[no_mangle]
pub unsafe extern "C" fn native_shortcut_info_get_id(
    snapshot: *mut c_void,
    output: *mut c_void,
) -> *mut c_void {
    result((|| -> binder::Result<()> {
        let source = BorrowedParcel::from_raw(snapshot.cast())
            .ok_or(binder::StatusCode::UNEXPECTED_NULL)?;
        let info: NativeShortcutInfo = source.read()?;
        let mut target = BorrowedParcel::from_raw(output.cast())
            .ok_or(binder::StatusCode::UNEXPECTED_NULL)?;
        target.write(&info.r#id)?;
        Ok(())
    })())
}

/// Original getIntent: a nullable independent copy of the last Intent, with its extras.
/// An absent last Intent remains null so the actual caller's setFlags dereference throws.
///
/// # Safety
/// The two live scratch AParcels follow getId's contract. The consumer adopts the existing
/// nullable NativeIntent projection; no owner-specific Rust value or allocator crosses ABI.
// API: M:android.content.pm.ShortcutInfo#getIntent()
#[no_mangle]
pub unsafe extern "C" fn native_shortcut_info_get_intent(
    snapshot: *mut c_void,
    output: *mut c_void,
) -> *mut c_void {
    result((|| -> binder::Result<()> {
        let source = BorrowedParcel::from_raw(snapshot.cast())
            .ok_or(binder::StatusCode::UNEXPECTED_NULL)?;
        let info: NativeShortcutInfo = source.read()?;
        let intent: Option<NativeIntent> = info.r#intents.last().cloned();
        let mut target = BorrowedParcel::from_raw(output.cast())
            .ok_or(binder::StatusCode::UNEXPECTED_NULL)?;
        target.write(&intent)?;
        Ok(())
    })())
}
