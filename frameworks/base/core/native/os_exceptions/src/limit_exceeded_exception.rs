// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/LimitExceededException.java
//   Copyright (C) 2020 The Android Open Source Project

//! frameworks/base/core/java/android/os/LimitExceededException.java.
//! Java serialVersionUID, where present, belongs to removed Java Object serialization;
//! Native does not invent a replacement serialization/wire protocol.
use native_handler_runtime::CallbackFailure;
/// Holding table: original / member / same CoreOj Throwable fields / final drop.
pub struct LimitExceededException {
    original: CallbackFailure,
}
impl LimitExceededException {
    /// Original no-argument constructor; cause remains uninitialized.
    pub fn new() -> Result<Self, CallbackFailure> {
        Self::with_message(None)
    }
    /// Original nullable String constructor, preserving arbitrary UTF-16 units.
    pub fn with_message(message: Option<&[u16]>) -> Result<Self, CallbackFailure> {
        let class = super::ExceptionClass {
            name: "android.os.LimitExceededException",
            runtime: true,
            membership: super::CatchMembership::IllegalState,
            parcel_code: -5,
            dead_system: false,
        };
        Ok(Self {
            original: super::construct_checked(
                class,
                super::ExceptionMessage::Direct(message),
                None,
                true,
                true,
            )?,
        })
    }
    /// Borrow the actual constructed Throwable without recapture.
    pub fn as_failure(&self) -> &CallbackFailure {
        &self.original
    }
    /// Transfer the same original exception and fields.
    pub fn into_failure(self) -> CallbackFailure {
        self.original
    }
}
