// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Global.getUriFor reuses this class's SAME original CONTENT_URI field.
//! URI construction has no provider query or per-consumer cache.
use std::sync::Arc;

/// # Safety
/// name borrows length UTF-16 units; output receives one canonical Uri lease.
// API: M:android.provider.Settings.Global#getUriFor(String)
#[no_mangle]
pub unsafe extern "C" fn native_settings_global_uri_for(name: *const u16, length: usize,
    output: *mut native_uri_abi::UriReference) {
    let name = if length == 0 { &[] } else { std::slice::from_raw_parts(name, length) };
    output.write(crate::native_uri::sdk_reference(Arc::new(super::global_content_uri().with_appended_path(Some(name)))));
}
