// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/AttributionSource.java
// Copyright (C) 2021 The Android Open Source Project

//! Original AttributionSource default Binder identity; no attribution registration authority.

#[cfg(not(native_framework_libcore))]
extern crate self as native_attribution_source;
#[cfg(not(native_framework_libcore))]
extern crate native_build_time_owner;

use binder::binder_impl::{Binder, BorrowedParcel, TransactionCode};
use binder::{declare_binder_interface, BinderFeatures, Interface, StatusCode, Strong};
use once_cell::sync::OnceCell;
mod state_print;
pub use native_attribution_source_state::StateObject;
pub use state_print::attribution_to_string_utf16;
#[cfg(not(native_framework_libcore))]
pub use state_print::PrintError;

/// Descriptor-only Binder token, with no application transactions or service authority.
pub trait DefaultToken: Interface {}
declare_binder_interface! {
    DefaultToken["android.content.AttributionSource"] {
        native: BnDefaultToken(on_transact),
        proxy: BpDefaultToken,
    }
}
impl DefaultToken for Binder<BnDefaultToken> {}
impl DefaultToken for BpDefaultToken {}
struct Token;
impl Interface for Token {}
impl DefaultToken for Token {}
fn on_transact(
    _: &dyn DefaultToken,
    _: TransactionCode,
    _: &BorrowedParcel<'_>,
    _: &mut BorrowedParcel<'_>,
) -> Result<(), StatusCode> {
    Err(StatusCode::UNKNOWN_TRANSACTION)
}
static DEFAULT_TOKEN: OnceCell<Strong<dyn DefaultToken>> = OnceCell::new();
pub(in crate::native_attribution_source) fn is_original_default_token(token: &binder::SpIBinder) -> bool {
    DEFAULT_TOKEN.get().map_or(false, |original| original.as_binder() == *token)
}
/// Borrows the original process-wide identity and retains its Binder for the caller.
pub fn default_token() -> binder::SpIBinder {
    DEFAULT_TOKEN.get_or_init(|| BnDefaultToken::new_binder(Token, BinderFeatures::default()))
        .as_binder()
}
