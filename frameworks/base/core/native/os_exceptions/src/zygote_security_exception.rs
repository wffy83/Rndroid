// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/os/ZygoteSecurityException.java
//   Copyright (C) 2007 The Android Open Source Project

//! Complete com.android.internal.os.ZygoteSecurityException source unit: sole nullable String constructor.
//! Holding table: original / member / same CoreOj base Throwable / final drop.
use native_handler_runtime::CallbackFailure;
/// Original concrete exception; no VM class registry or duplicate Throwable fields.
pub struct ZygoteSecurityException {
    original: CallbackFailure,
}
impl ZygoteSecurityException {
    /// Original String constructor; preserve null and arbitrary UTF-16.
    pub fn with_message(message: Option<&[u16]>) -> Result<Self, CallbackFailure> {
        Ok(Self {
            original: super::construct_checked(
                super::declaration(
                    "com.android.internal.os.ZygoteSecurityException",
                    true,
                    0,
                    false,
                ),
                super::ExceptionMessage::Direct(message),
                None,
                true,
                true,
            )?,
        })
    }
    /// Borrows the same original exception without recapturing.
    pub fn as_failure(&self) -> &CallbackFailure {
        &self.original
    }
    /// Transfers the same original exception.
    pub fn into_failure(self) -> CallbackFailure {
        self.original
    }
}
