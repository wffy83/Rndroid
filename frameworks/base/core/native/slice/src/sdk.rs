// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/slice/Slice.java
// Copyright (C) 2017 The Android Open Source Project

//! Stateless facade for the shared platform Slice.Builder.
use native_application_abi::Reference;
use native_bundle_object_client::{Parcelable, ParcelableReference};
use native_handler_runtime::CallbackFailure;
use native_icon_sdk::Icon;
use native_pending_intent_sdk::PendingIntent;
use native_slice_abi as abi;
use native_uri_client::{Text, Uri};
use std::{ffi::c_void, mem::MaybeUninit, ptr};

/// Caller-owned Builder handle; the shared Framework owns the original Builder state.
pub struct SliceBuilder(abi::BuilderReference);

/// Original SliceSpec.getType/getRevision. The borrowed object must be the real
/// SliceSpec issued by Framework, not merely a matching Parcelable class name.
pub fn read_spec(value: &Parcelable) -> Option<(Option<Vec<u16>>, i32)> {
    extern "C" {
        fn native_slice_spec_sdk_read(value: *const ParcelableReference, output: *mut c_void,
            receive: unsafe extern "C" fn(*mut c_void, *const u16, usize, i32)) -> bool;
    }
    // API: M:android.app.slice.SliceSpec#getType(), M:android.app.slice.SliceSpec#getRevision()
    unsafe extern "C" fn receive(output: *mut c_void, text: *const u16, count: usize, revision: i32) {
        let kind = (!text.is_null()).then(|| std::slice::from_raw_parts(text, count).to_vec());
        output.cast::<(Option<Vec<u16>>, i32)>().write((kind, revision));
    }
    let mut output = MaybeUninit::<(Option<Vec<u16>>, i32)>::uninit();
    unsafe { native_slice_spec_sdk_read(value.as_reference(), output.as_mut_ptr().cast(), receive)
        .then(|| output.assume_init()) }
}

impl SliceBuilder {
    /// Original Builder(Uri, SliceSpec), accepting an absent spec for sub-slices.
    pub fn new(uri: &Uri, spec: Option<(&[u16], i32)>) -> Result<Self, CallbackFailure> {
        let (kind, revision) = spec.map_or((None, 0), |(kind, revision)| (Some(kind), revision));
        let mut output = MaybeUninit::uninit();
        checked(unsafe { abi::native_slice_builder_sdk_new(uri.as_reference(),
            Text::new(kind), revision, output.as_mut_ptr()) })?;
        Ok(Self(unsafe { output.assume_init() }))
    }

    /// Original addText, including a null CharSequence.
    pub fn add_text(&mut self, text: Option<&[u16]>, subtype: Option<&str>, hints: &[&str])
        -> Result<(), CallbackFailure> {
        let mut item = item(abi::TEXT);
        item.text = Text::new(text);
        self.add(item, subtype, hints)
    }

    /// Original addIcon retains any Icon supported by its actual declaring owner.
    pub fn add_icon(&mut self, icon: &Icon, hints: &[&str]) -> Result<(), CallbackFailure> {
        let mut item = item(abi::IMAGE);
        item.reference = icon.as_reference();
        self.add(item, None, hints)
    }

    /// Original addSubSlice, leaving child hints and Uri intact.
    pub fn add_sub_slice(&mut self, child: &Parcelable) -> Result<(), CallbackFailure> {
        self.add_child(abi::SLICE, None, child)
    }

    /// Original addAction retains the PendingIntent and nested Slice.
    pub fn add_action(&mut self, action: &PendingIntent, child: &Parcelable)
        -> Result<(), CallbackFailure> {
        self.add_child(abi::ACTION, Some(action.as_reference()), child)
    }

    /// Original addLong for the template's timestamp and TTL.
    pub fn add_long(&mut self, value: i64, subtype: &str, hints: &[&str])
        -> Result<(), CallbackFailure> {
        let mut item = item(abi::LONG);
        item.number = value;
        self.add(item, Some(subtype), hints)
    }

    fn add_child(&mut self, kind: u32, action: Option<&Reference>, child: &Parcelable)
        -> Result<(), CallbackFailure> {
        let mut item = item(kind);
        item.reference = action.map_or(ptr::null(), |value| value);
        item.child = child.as_reference();
        self.add(item, None, &[])
    }

    fn add(&mut self, mut item: abi::Item, subtype: Option<&str>, hints: &[&str])
        -> Result<(), CallbackFailure> {
        let subtype: Option<Vec<_>> = subtype.map(|value| value.encode_utf16().collect());
        let labels = encode_hints(hints);
        let views = hint_views(&labels);
        item.subtype = Text::new(subtype.as_deref());
        item.hints = views.as_ptr();
        item.hint_count = views.len();
        checked(unsafe { (self.0.add)(self.0.data, &item) })
    }

    /// Original addHints and build. The caller takes one reference to the original Slice.
    pub fn build(&self, hints: &[&str]) -> Result<Parcelable, CallbackFailure> {
        let labels = encode_hints(hints);
        let views = hint_views(&labels);
        let mut output = MaybeUninit::<ParcelableReference>::uninit();
        checked(unsafe { (self.0.build)(self.0.data, views.as_ptr(), views.len(), output.as_mut_ptr()) })?;
        Ok(unsafe { Parcelable::from_owned(output.assume_init()) })
    }
}

impl Drop for SliceBuilder {
    fn drop(&mut self) { unsafe { (self.0.release)(self.0.data); } }
}

fn item(kind: u32) -> abi::Item {
    abi::Item {
        kind,
        reference: ptr::null(),
        child: ptr::null(),
        subtype: Text::new(None),
        text: Text::new(None),
        hints: ptr::null(),
        hint_count: 0,
        number: 0,
    }
}

fn encode_hints(hints: &[&str]) -> Vec<Vec<u16>> {
    hints.iter().map(|label| label.encode_utf16().collect()).collect()
}

fn hint_views(labels: &[Vec<u16>]) -> Vec<Text> {
    labels.iter().map(|value| Text::new(Some(value))).collect()
}

fn checked(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}
