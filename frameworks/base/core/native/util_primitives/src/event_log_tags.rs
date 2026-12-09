// Copyright (C) 2008 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! android/util/EventLogTags.java, all declared members. Android 14 deliberately
//! leaves this deprecated class nonfunctional: neither constructor reads tags,
//! and both get overloads always return null. Generated EventLogTags classes and
//! android.util.EventLog remain distinct owners and keep their actual behavior.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
use native_core_oj::native_java_lang_string::value::SharedUtf16;

/// Original static nested Description; its final fields remain read-only.
/// - name / original nullable String member / description name / final drop.
pub struct Description {
    tag: i32,
    name: Option<SharedUtf16>,
}
impl Description {
    /// Original package-visible constructor, preserving the nullable same String.
    pub fn new(tag: i32, name: Option<SharedUtf16>) -> Self {
        Self { tag, name }
    }
    /// Original public final mTag field.
    pub fn tag(&self) -> i32 {
        self.tag
    }
    /// Original public final mName field, borrowing the same Core String object.
    pub fn name(&self) -> Option<&SharedUtf16> {
        self.name.as_ref()
    }
}

/// Original deprecated receiver. It declares no fields, references, or resources.
#[derive(Default)]
pub struct EventLogTags;
impl EventLogTags {
    /// Original no-argument constructor: no file is opened and no IOException is thrown.
    pub fn new() -> Self {
        Self
    }
    /// Original BufferedReader constructor. Its input is never dereferenced,
    /// retained, read or closed, including a null input; no Reader implementation
    /// is required for this unused synchronous argument.
    pub fn with_reader<R: ?Sized>(_input: Option<&R>) -> Self {
        Self
    }
    /// Original get(String), including null: always returns null without reading name.
    pub fn get_by_name(&self, _name: Option<&SharedUtf16>) -> Option<Description> {
        None
    }
    /// Original get(int): always returns null without a tag lookup.
    pub fn get_by_tag(&self, _tag: i32) -> Option<Description> {
        None
    }
}
