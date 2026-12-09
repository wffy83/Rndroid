// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! UiModeManagerService's reached Settings.Secure contrast read on the shared resolver.

#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_decimal_parse;
#[cfg(native_framework_libcore)]
use crate::native_floating_decimal as native_float_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use native_application_abi::SharedReference;

/// One typed view of the process-shared SettingsProvider holders; no new cache or authority.
#[derive(Clone)]
pub struct NativeUiModeSettingsClient {
    reference: SharedReference,
}

impl NativeUiModeSettingsClient {
    pub(super) fn new(reference: SharedReference) -> Self { Self { reference } }

    fn owner(&self) -> &NativeSystemServerSettingsClient {
        unsafe { &*self.reference.as_ptr().cast::<NativeSystemServerSettingsClient>() }
    }

    /// UiModeManagerService's `Settings.Secure.getIntForUser` on its original
    /// Context resolver. Settings supplies the default for absent or malformed
    /// stored text; provider failures still propagate to the caller.
    pub fn secure_int_for_user(&self, key: &str, default: i32, user: i32)
        -> Result<i32, ContentError> {
        self.owner().read_name_value_typed(CALL_GET_SECURE, key, user)
            .map(|value| value.and_then(|text| native_decimal_parse::i32_from_utf16(
                &text.to_utf16_vec())).unwrap_or(default))
    }

    /// UiModeManagerService's `Settings.Secure.getLongForUser`, including the
    /// same default/error split as the original Settings API.
    pub fn secure_long_for_user(&self, key: &str, default: i64, user: i32)
        -> Result<i64, ContentError> {
        self.owner().read_name_value_typed(CALL_GET_SECURE, key, user)
            .map(|value| value.and_then(|text| native_decimal_parse::i64_from_utf16(
                &text.to_utf16_vec())).unwrap_or(default))
    }

    /// `Settings.Secure.getFloatForUser(CONTRAST_LEVEL, 0f, user)` including an absent or
    /// malformed value's default and a provider failure's original error boundary.
    pub fn contrast_level_for_user(&self, user: i32) -> Result<f32, ContentError> {
        self.owner().read_name_value_typed(CALL_GET_SECURE, "contrast_level", user)
            .map(|value| value.and_then(|text| native_float_client::parse(&text).ok())
                .unwrap_or(0.0))
    }
}
