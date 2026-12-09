// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Thin SDK for the original Settings.Global.getUriFor(String).#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;

/// Returns the original Global setting URI from the shared Settings owner.
pub fn global_uri_for(name: &str) -> native_uri_client::Uri {
    extern "C" { fn native_settings_global_uri_for(name: *const u16, length: usize,
        output: *mut native_uri_abi::UriReference); }
    let units = name.to_utf16_vec();
    let mut output = std::mem::MaybeUninit::uninit();
    unsafe { native_settings_global_uri_for(units.as_ptr(), units.len(), output.as_mut_ptr()); }
    native_uri_client::Uri::from_reference(&unsafe { output.assume_init() })
}
