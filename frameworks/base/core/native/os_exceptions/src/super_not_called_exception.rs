// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/SuperNotCalledException.java
//   Copyright (C) 2013 The Android Open Source Project

//! Complete android.util.SuperNotCalledException source unit: sole nullable String constructor.
//! Holding table: original / member / same CoreOj base Throwable / final drop.
use native_handler_runtime::CallbackFailure;
/// Original concrete exception; no VM class registry or duplicate Throwable fields.
pub struct SuperNotCalledException {
    original: CallbackFailure,
}
impl SuperNotCalledException {
    /// Original String constructor; preserve null and arbitrary UTF-16.
    pub fn with_message(message: Option<&[u16]>) -> Result<Self, CallbackFailure> {
        Ok(Self {
            original: super::android_runtime_exception::AndroidRuntimeException::declared(
                super::ExceptionClass {
                    membership: super::CatchMembership::SuperNotCalled,
                    ..super::declaration("android.util.SuperNotCalledException", true, 0, false)
                },
                super::ExceptionMessage::Direct(message),
                None,
            )?
            .into_failure(),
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
