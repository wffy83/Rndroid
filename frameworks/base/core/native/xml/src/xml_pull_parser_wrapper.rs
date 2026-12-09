// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! frameworks/base/core/java/com/android/internal/util/XmlPullParserWrapper.java.
//!
//! This file has no parser behavior: its constructor checks mWrapped and every
//! other member invokes that exact parser once, returning its unmodified result.
//! Native XmlUtils already uses the parser owner's concrete type/PullReader, so
//! the wrapper allocation and Java inheritance disappear. After this check the
//! caller keeps that same owner handle (or borrow) and calls it directly.
//!
//! All original forwards are thereby folded into the delegate: set/getFeature,
//! set/getProperty, both setInput overloads, getInputEncoding,
//! defineEntityReplacementText, getNamespaceCount/Prefix/Uri, getNamespace(prefix),
//! getDepth, getPositionDescription, getLineNumber, getColumnNumber, isWhitespace,
//! getText, getTextCharacters, getNamespace(), getName, getPrefix,
//! isEmptyElementTag, getAttributeCount/Namespace/Name/Prefix/Type,
//! isAttributeDefault, both getAttributeValue overloads, getEventType, next,
//! nextToken, require, nextText and nextTag. In particular the wrapper does not
//! validate nullable arguments, copy text/holder arrays/properties, catch or
//! reclassify failures, close input, or add synchronization.
//!
//! Holding table (no Native wrapper fields):
//! - mWrapped -> returned T / member transferred to the actual consumer, or a
//!   scoped borrow of its existing owner / same cursor and delegate state /
//!   consumer release or the borrow's end; independent owned handles stay owned.
//! Removing the wrapper allocation changes no resource close boundary. A Native
//! borrow cannot escape its owner; an escaping parser must carry the original
//! owning handle, rather than depend on Java's implicit wrapper reachability.
//! No same-name test exists in AOSP coretests/utiltests, CTS, libcore or
//! modules-utils. This module does not claim to implement the parser itself.

use native_handler_runtime::CallbackFailure;

/// Original Objects.requireNonNull(wrapped), including its message-less NPE.
/// Moving T preserves the original owning handle; no retain, projection or new
/// parser is introduced. Callers with a non-null Rust value need no check.
pub fn require_delegate<T>(wrapped: Option<T>) -> Result<T, CallbackFailure> {
    wrapped.ok_or_else(native_throwable_sdk::null_pointer_failure)
}
