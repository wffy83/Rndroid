// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/compat/CompatChanges.java
// Copyright (C) 2020 The Android Open Source Project

//! Stateless CompatChanges entry points; original static fields live only in the shared DSO.
#![allow(missing_docs)]

#[cfg(not(native_framework_libcore))]
use native_property_invalidated_cache_client as property_cache;
#[cfg(not(native_framework_libcore))]
extern crate self as native_compat_changes_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[cfg(not(native_framework_libcore))]
mod abi;
#[cfg(native_framework_libcore)]
use crate::native_compat_changes::abi;
pub use abi::{Complete, DESCRIPTOR, LocalCompat, Query, StatusRef};
#[cfg(native_framework_libcore)]
pub use crate::native_system_properties::WriteError as PropertyWriteError;
#[cfg(not(native_framework_libcore))]
pub use property_cache::PropertyWriteError;
#[cfg(not(native_framework_libcore))]
use property_cache::WriteResult;
use std::ffi::c_void;
extern "C" {
    fn native_compat_changes_query(query: *const Query, complete: Complete, output: *mut c_void);
    #[cfg(not(native_framework_libcore))]
    fn native_compat_changes_invalidate() -> WriteResult;
    fn native_compat_changes_disable();
}
/// Original ChangeIdStateCache.disable, only for isolated tests (no re-enable operation).
pub fn disable_for_test() { unsafe { native_compat_changes_disable(); } }
pub fn invalidate() -> Result<(), PropertyWriteError> {
    #[cfg(native_framework_libcore)]
    { crate::native_compat_changes::invalidate_cache() }
    #[cfg(not(native_framework_libcore))]
    unsafe { native_compat_changes_invalidate().into_result() }
}
pub fn is_change_enabled_by_package(change_id: i64, package: &str, user_id: i32) -> binder::Result<bool> {
    is_change_enabled_by_package_nullable(change_id, Some(package), user_id)
}
/// Original package query accepts a null String at runtime; it remains distinct from "" in the
/// shared ChangeIdStateCache key and from the UID-query variant.
pub fn is_change_enabled_by_package_nullable(change_id: i64, package: Option<&str>, user_id: i32)
    -> binder::Result<bool> {
    let units = package.map(|package| package.to_utf16_vec());
    is_change_enabled_by_package_utf16(change_id, units.as_deref(), user_id)
}
/// Same shared ChangeIdStateCache package query with the original nullable String units.
pub fn is_change_enabled_by_package_utf16(change_id: i64, package: Option<&[u16]>, user_id: i32)
    -> binder::Result<bool> {
    query(Query { by_uid: false, change_id,
        package: package.map_or(std::ptr::null(), <[u16]>::as_ptr),
        package_len: package.map_or(0, <[u16]>::len), uid: 0, user_id })
}
pub fn is_change_enabled_by_uid(change_id: i64, uid: i32) -> binder::Result<bool> {
    query(Query { by_uid: true, change_id, package: std::ptr::null(), package_len: 0, uid, user_id: 0 })
}
fn query(query: Query) -> binder::Result<bool> {
    unsafe extern "C" fn receive(output: *mut c_void, value: bool, status: StatusRef) {
        *output.cast::<Option<binder::Result<bool>>>() = Some(status.copy_result().map(|()| value));
    }
    let mut result = None;
    unsafe { native_compat_changes_query(&query, receive, (&mut result as *mut Option<binder::Result<bool>>).cast()); }
    result.expect("synchronous CompatChanges query")
}
