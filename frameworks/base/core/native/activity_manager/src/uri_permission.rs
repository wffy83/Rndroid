// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! IActivityManager.checkUriPermission's original Uri argument.
//! The canonical Framework Stub/Bp retains the same object for local calls and
//! serializes its actual Parcelable body only for a real proxy.
use binder::{SpIBinder, Strong};
use native_uri_abi::UriReference;
use super::INativeActivityManager;

/// Calls the already evaluated original nullable-service receiver after its
/// caller has evaluated both URI helpers and its own null-dereference point.
pub fn check_uri_permission(service: &Strong<dyn INativeActivityManager>, uri: &UriReference,
    pid: i32, uid: i32, mode: i32, user: i32, caller_token: Option<&SpIBinder>)
    -> binder::Result<i32> {
    // SAFETY: this platform-only argument is issued by the unique Framework Uri
    // owner. Retain the original allocation over the call/CF, never a field copy.
    let uri = unsafe { crate::native_uri::retain_reference(uri) };
    service.checkUriPermission(Some(&uri), pid, uid, mode, user, caller_token)
}
