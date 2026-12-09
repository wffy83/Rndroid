// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/view/View.java
//   Copyright (C) 2006 The Android Open Source Project

//! The original unkeyed tag, carried intact across the View SDK boundary.
use native_application_abi::{Reference, ReferenceClass, SharedReference, SourceBinding};
use native_java_lang_string_sdk::Utf16String;
use std::ffi::c_void;

pub(super) type Equals = unsafe extern "C" fn(
    ReferenceClass, &ViewTag, Option<&ViewTag>, &mut bool,
) -> *mut c_void;

#[derive(Clone)]
#[repr(C)]
#[allow(dead_code, reason = "The Framework build runs the tag's equality callback")]
pub(super) enum SharedTag {
    // The class witness and optional callback accompany the same Arc lease.
    Object(SharedReference, ReferenceClass, Option<Equals>),
    String(Utf16String),
    StyledText(SharedReference),
}

#[derive(Clone)]
#[repr(C)]
pub(super) struct LocalTag {
    pub(super) value: Reference,
    pub(super) class: ReferenceClass,
    pub(super) equals: Option<Equals>,
    // Keep the original code loaded until after the last Rc release. This
    // inward source does not retain the Application or its view hierarchy.
    pub(super) _code: SourceBinding,
}

#[derive(Clone)]
#[repr(C)]
pub(super) enum Value {
    Shared(SharedTag),
    Local(LocalTag),
    View(Reference, usize),
}

/// Strong ownership of the original unkeyed tag and its equality behavior.
#[derive(Clone)]
#[repr(transparent)]
pub struct ViewTag(pub(super) Value);

impl ViewTag {
    /// Retains the same immutable String value and its arbitrary UTF-16 units.
    pub fn from_string(value: Utf16String) -> Self {
        Self(Value::Shared(SharedTag::String(value)))
    }

    /// Borrows the same String value if this tag came from the String owner.
    pub fn as_string(&self) -> Option<&Utf16String> {
        match &self.0 {
            Value::Shared(SharedTag::String(value)) => Some(value),
            _ => None,
        }
    }

    // Only the Framework constructor publishes the original styled text loan.
    #[allow(dead_code)]
    pub(super) fn styled_text(value: SharedReference) -> Self {
        Self(Value::Shared(SharedTag::StyledText(value)))
    }

    pub(super) fn styled_text_reference(&self) -> Option<&Reference> {
        match &self.0 {
            Value::Shared(SharedTag::StyledText(value)) => Some(value.as_reference()),
            _ => None,
        }
    }

    // Used by the SDK build of this transport. The supplied comparer, if any,
    // interprets this exact shared allocation after admitting its class.
    #[allow(dead_code)]
    pub(super) unsafe fn object(value: SharedReference, class: ReferenceClass, equals: Option<Equals>) -> Self {
        Self(Value::Shared(SharedTag::Object(value, class, equals)))
    }

    #[allow(dead_code)]
    pub(super) fn reference(&self) -> Option<&Reference> {
        match &self.0 {
            Value::Shared(SharedTag::Object(value, ..)) => Some(value.as_reference()),
            Value::Local(value) => Some(&value.value),
            _ => None,
        }
    }
}
