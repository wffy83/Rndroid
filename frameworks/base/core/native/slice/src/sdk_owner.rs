// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/slice/Slice.java
// Copyright (C) 2017 The Android Open Source Project

//! Original platform Builder operations on the issuer's unique mutable allocation.
use super::{Builder, Icon, ItemValue, Result, Slice, SliceSpec, StringArray};
use native_handler_runtime::CallbackFailure;
use crate::native_slice_abi as abi;
use crate::native_spannable::PlainText;
use native_throwable_sdk::{illegal_argument_message, null_pointer_failure};
use native_uri_abi::{Text, UriReference};
use std::{ffi::c_void, ptr};

/// Original Slice.Builder(Uri, SliceSpec).
/// # Safety
/// The Uri is a live owner-issued reference. Spec units and output are borrowed
/// until return. Output is initialized only on success.
// API: C:android.app.slice.Slice.Builder#<init>(android.net.Uri,android.app.slice.SliceSpec)
#[no_mangle]
pub unsafe extern "C" fn native_slice_builder_sdk_new(uri: *const UriReference,
    spec: Text, revision: i32, output: *mut abi::BuilderReference) -> *mut c_void {
    let Some(uri) = uri.as_ref() else { return null_pointer_failure().into_owned_handle(); };
    let uri = crate::native_uri::retain_reference(uri);
    let spec = spec.borrowed().map(|kind| SliceSpec::new(Some(kind.to_vec()), revision));
    let builder = Box::new(Builder { uri, spec, items: Vec::new() });
    output.write(abi::BuilderReference {
        data: Box::into_raw(builder).cast(),
        release,
        add,
        build,
    });
    ptr::null_mut()
}

// API: C:android.app.slice.Slice.Builder#<init>(android.net.Uri,android.app.slice.SliceSpec)
unsafe extern "C" fn release(data: *mut c_void) {
    drop(Box::from_raw(data.cast::<Builder>()));
}

unsafe fn hints(values: *const Text, count: usize) -> Result<StringArray> {
    if count == 0 {
        return Ok(Some(Vec::new()));
    }
    if values.is_null() || count > i32::MAX as usize {
        return Err(null_pointer_failure());
    }
    let values = std::slice::from_raw_parts(values, count);
    Ok(Some(values.iter().map(|value| value.borrowed().map(<[u16]>::to_vec)).collect()))
}

// API: M:android.app.slice.Slice.Builder#addText(CharSequence,String,java.util.List<java.lang.String>), M:android.app.slice.Slice.Builder#addIcon(android.graphics.drawable.Icon,String,java.util.List<java.lang.String>), M:android.app.slice.Slice.Builder#addSubSlice(android.app.slice.Slice,String), M:android.app.slice.Slice.Builder#addAction(android.app.PendingIntent,android.app.slice.Slice,String), M:android.app.slice.Slice.Builder#addLong(long,String,java.util.List<java.lang.String>)
unsafe extern "C" fn add(data: *mut c_void, input: *const abi::Item) -> *mut c_void {
    let append = || {
        let builder = &mut *data.cast::<Builder>();
        let input = input.as_ref().ok_or_else(null_pointer_failure)?;
        let child = || input.child.as_ref().and_then(Slice::retain_parcelable)
            .ok_or_else(null_pointer_failure);
        let value = match input.kind {
            abi::TEXT => ItemValue::Text(input.text.borrowed().map(|text| PlainText::from_owned(text.to_vec()))),
            abi::IMAGE => ItemValue::Image(Icon::from_reference(input.reference.as_ref()
                .ok_or_else(null_pointer_failure)?)?),
            abi::SLICE => ItemValue::Slice(child()?),
            abi::ACTION => {
                let reference = input.reference.as_ref().ok_or_else(null_pointer_failure)?;
                let action = crate::native_pending_intent_client::sdk_owner::retain_reference(reference)?;
                ItemValue::Action(Some(action), child()?)
            }
            abi::LONG => ItemValue::Long(input.number),
            _ => return Err(illegal_argument_message(None)),
        };
        let labels = hints(input.hints, input.hint_count)?;
        builder.push(value, input.subtype.borrowed().map(<[u16]>::to_vec), labels);
        Ok::<(), CallbackFailure>(())
    };
    append().err().map_or(ptr::null_mut(), CallbackFailure::into_owned_handle)
}

// API: M:android.app.slice.Slice.Builder#build()
unsafe extern "C" fn build(data: *const c_void, labels: *const Text, count: usize,
    output: *mut native_bundle_object_abi::ParcelableReference) -> *mut c_void {
    let builder = &*data.cast::<Builder>();
    match hints(labels, count) {
        Ok(hints) => {
            output.write(builder.build(hints).into_parcelable().into_owned());
            ptr::null_mut()
        }
        Err(original) => original.into_owned_handle(),
    }
}
