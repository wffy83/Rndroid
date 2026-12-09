// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Selected original modules-utils-build SdkLevel predicate; Build.VERSION stays shared.

/// Original SdkLevel.isAtLeastU, including its SDK-33 prerelease codename condition.
pub fn is_at_least_u() -> Result<bool, native_handler_runtime::CallbackFailure> {
    let sdk = native_framework::native_build_version::sdk_int()?;
    if sdk >= 34 { return Ok(true); }
    if sdk != 33 { return Ok(false); }
    let codename = native_framework::native_build_version::codename()?;
    Ok(!codename.iter().copied().eq("REL".encode_utf16()) && codename.iter().copied().cmp("UpsideDownCake".encode_utf16())
        != std::cmp::Ordering::Less)
}
