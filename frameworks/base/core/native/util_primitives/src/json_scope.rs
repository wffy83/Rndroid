// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/JsonScope.java
//   Copyright (C) 2010 The Android Open Source Project

//! frameworks/base/core/java/android/util/JsonScope.java.
//! Original enum values; Rust discriminants replace only VM Enum/Class objects.
use native_handler_runtime::CallbackFailure;
/// Original canonical enum values in declaration order, with no reference fields or GC dependence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum JsonScope {
    /// Original EMPTY_ARRAY.
    EmptyArray,
    /// Original NONEMPTY_ARRAY.
    NonemptyArray,
    /// Original EMPTY_OBJECT.
    EmptyObject,
    /// Original DANGLING_NAME.
    DanglingName,
    /// Original NONEMPTY_OBJECT.
    NonemptyObject,
    /// Original EMPTY_DOCUMENT.
    EmptyDocument,
    /// Original NONEMPTY_DOCUMENT.
    NonemptyDocument,
    /// Original CLOSED.
    Closed,
}
impl JsonScope {
    /// Original declaration ordinal.
    pub fn ordinal(self) -> i32 {
        self as i32
    }
    /// Original name/toString spelling; no case folding or localized rendering.
    pub fn name(self) -> &'static str {
        match self {
            Self::EmptyArray => "EMPTY_ARRAY",
            Self::NonemptyArray => "NONEMPTY_ARRAY",
            Self::EmptyObject => "EMPTY_OBJECT",
            Self::DanglingName => "DANGLING_NAME",
            Self::NonemptyObject => "NONEMPTY_OBJECT",
            Self::EmptyDocument => "EMPTY_DOCUMENT",
            Self::NonemptyDocument => "NONEMPTY_DOCUMENT",
            Self::Closed => "CLOSED",
        }
    }
    /// Original values(): independent array with the same canonical elements.
    pub fn values() -> [Self; 8] {
        [
            Self::EmptyArray,
            Self::NonemptyArray,
            Self::EmptyObject,
            Self::DanglingName,
            Self::NonemptyObject,
            Self::EmptyDocument,
            Self::NonemptyDocument,
            Self::Closed,
        ]
    }
    /// Android 14 Enum.valueOf null message and exact UTF-16/case-sensitive names.
    /// VM class lookup/cache is replaced by the immutable declaration above.
    pub fn value_of(name: Option<&[u16]>) -> Result<Self, CallbackFailure> {
        let name = name.ok_or_else(|| {
            native_throwable_sdk::null_pointer_message(Some(&[
                110, 97, 109, 101, 32, 61, 61, 32, 110, 117, 108, 108,
            ]))
        })?;
        for value in Self::values().into_iter().rev() {
            if name.iter().copied().eq(value.name().encode_utf16()) {
                return Ok(value);
            }
        }
        let prefix = "No enum constant android.util.JsonScope.";
        let mut message = Vec::new();
        message
            .try_reserve_exact(prefix.len() + name.len())
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        message.extend(prefix.encode_utf16());
        message.extend_from_slice(name);
        Err(native_throwable_sdk::illegal_argument_message(Some(
            &message,
        )))
    }
}
impl std::fmt::Display for JsonScope {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}
