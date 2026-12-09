// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! frameworks/base/core/java/com/android/internal/util/XmlSerializerWrapper.java.
//!
//! The wrapper's only behavior beyond direct invocation is its constructor's
//! requireNonNull. XmlUtils' Native typed adapter retains the concrete serializer
//! and calls it directly, eliminating the Java wrapper and its inheritance.
//!
//! This folds all original members: set/getFeature, set/getProperty, both
//! setOutput overloads, startDocument, endDocument, set/getPrefix, getDepth,
//! getNamespace, getName, startTag, attribute, endTag, both text overloads,
//! cdsect, entityRef, processingInstruction, comment, docdecl,
//! ignorableWhitespace and flush. Each call stays on the same delegate, on the
//! caller's thread, with its original nullable arguments, error, side effects
//! and return value. The fluent methods return the delegate's result, never a
//! replacement wrapper; direct Native calls retain that same identity too.
//! There is no catch, implicit flush, output close or state in the wrapper.
//!
//! Holding table (no Native wrapper fields):
//! - mWrapped -> returned T / member transferred to the actual consumer, or a
//!   scoped borrow of its existing owner / same output and formatting state /
//!   consumer release or the borrow's end; independent owned handles stay owned.
//! Removing the wrapper allocation changes no output close/flush boundary.
//! Native escaping users keep the original owning handle; scoped borrows end
//! before their owner and do not recreate Java implicit graph retention.
//! No same-name test exists in AOSP coretests/utiltests, CTS, libcore or
//! modules-utils. This module does not implement another serializer engine.

use native_handler_runtime::CallbackFailure;

/// Original message-less Objects.requireNonNull(wrapped). The returned handle
/// or borrow is exactly the supplied delegate, without allocation or projection.
/// Non-null Rust owners can call their serializer directly without this check.
pub fn require_delegate<T>(wrapped: Option<T>) -> Result<T, CallbackFailure> {
    wrapped.ok_or_else(native_throwable_sdk::null_pointer_failure)
}
