// Copyright (C) 2011 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! android.util.Base64DataException.java, its one declared constructor.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
use native_handler_runtime::CallbackFailure;
/// Same canonical IOException subclass; no private Throwable fields or factory.
/// - original / owned superclass / message, stack and actual IO catch fact / last holder.
pub struct Base64DataException(native_throwable_sdk::Throwable);
impl Base64DataException {
    /// Original nullable-detail constructor, including its actual construction failure.
    pub fn new(detail: Option<&[u16]>) -> Result<Self, CallbackFailure> {
        unsafe {
            native_throwable_sdk::from_constructor(
                native_core_oj::native_throwable_sdk_owner::io_subclass_message(
                    "android.util.Base64DataException",
                    detail,
                ),
            )
        }
        .map(Self)
    }
    /// Borrows the same superclass object and its original stack/suppression state.
    pub fn as_throwable(&self) -> &native_throwable_sdk::Throwable {
        &self.0
    }
    /// Throws that same object without recapture or text conversion.
    pub fn into_failure(self) -> CallbackFailure {
        self.0.into_callback_failure()
    }
}
pub(super) fn bad_data() -> CallbackFailure {
    match Base64DataException::new(Some(&[98, 97, 100, 32, 98, 97, 115, 101, 45, 54, 52])) {
        Ok(original) => original.into_failure(),
        Err(failure) => failure,
    }
}
