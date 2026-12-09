// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/OutcomeReceiver.java
//   Copyright (C) 2020 The Android Open Source Project

//! frameworks/base/core/java/android/os/OutcomeReceiver.java.
use native_handler_runtime::CallbackFailure;
/// Original callback interface. It owns no fields; concrete implementations
/// retain their actual captures at the original queue/API escape boundary.
/// R/E are the consumer's real value/Throwable representations, not VM erasure.
/// No Send/Sync or thread/Executor restriction is added by this interface.
pub trait OutcomeReceiver<R, E> {
    /// Original abstract onResult; missing overrides fail compilation.
    fn on_result(&self, result: R) -> Result<(), CallbackFailure>;
    /// Original empty default onError. The annotation does not insert a null
    /// check; null remains expressible in the caller's E representation.
    fn on_error(&self, _error: E) -> Result<(), CallbackFailure> {
        Ok(())
    }
}
