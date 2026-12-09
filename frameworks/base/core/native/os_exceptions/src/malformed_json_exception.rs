// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/MalformedJsonException.java
//   Copyright (C) 2011 The Android Open Source Project

//! frameworks/base/core/java/android/util/MalformedJsonException.java.
//! Java serialVersionUID, where present, belongs to removed Java Object serialization;
//! Native does not invent a replacement serialization/wire protocol.
use native_handler_runtime::CallbackFailure;
/// Holding table: original / member / same CoreOj Throwable fields / final drop.
pub struct MalformedJsonException {
    original: CallbackFailure,
}
impl MalformedJsonException {
    /// Original nullable String constructor, preserving arbitrary UTF-16 units.
    pub fn with_message(message: Option<&[u16]>) -> Result<Self, CallbackFailure> {
        let class = super::ExceptionClass {
            name: "android.util.MalformedJsonException",
            runtime: false,
            membership: super::CatchMembership::IOException,
            parcel_code: 0,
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
