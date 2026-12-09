// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/Intent.java
// Copyright (C) 2006 The Android Open Source Project

//! The original ClipData and Item references used by Intent's public SDK.

#![deny(unsafe_op_in_unsafe_fn)]

use super::Utf16Intent;
use crate::native_handler_runtime::CallbackFailure;
use super::parcelable_array_abi::ParcelableArrayLoan;
use crate::native_bundle_object::{BundleReference, Parcelable, ParcelableArrayItem};
use crate::native_intent::clip_data::{ClipData, ClipDescription, ClipItem};
use native_application_abi::{DeclaredReferenceClass, Reference, ReferenceClass};
use native_uri_abi::{Text, UriReference};
use std::{collections::HashSet, ffi::c_void, ptr, sync::{Arc, Mutex}};

type SdkClip = ClipData<Utf16Intent>;
type SdkItem = ClipItem<Utf16Intent>;
type SdkIntent = Mutex<Utf16Intent>;

static CLIP_CLASS: DeclaredReferenceClass = DeclaredReferenceClass::new();
static ITEM_CLASS: DeclaredReferenceClass = DeclaredReferenceClass::new();
// The shared mutations which can close a cycle through an Intent or ClipData.
// Serialize edge validation and publication, not reads, callbacks or Parcel writes.
static OWNERSHIP_EDITS: Mutex<()> = Mutex::new(());

fn invalid(message: &str) -> CallbackFailure {
    native_throwable_sdk::illegal_argument_message(Some(&message.encode_utf16().collect::<Vec<_>>()))
}

// API: C:android.content.ClipData#<init>(CharSequence,String[],android.content.ClipData.Item)
unsafe extern "C" fn retain<T>(data: *const c_void) { unsafe { Arc::<T>::increment_strong_count(data.cast()); } }
// API: C:android.content.ClipData#<init>(CharSequence,String[],android.content.ClipData.Item)
unsafe extern "C" fn release<T>(data: *const c_void) { unsafe { Arc::<T>::decrement_strong_count(data.cast()); } }

fn issue<T>(value: Arc<T>, class: &'static DeclaredReferenceClass) -> Reference {
    unsafe { Reference::from_class_parts(Arc::into_raw(value).cast(), retain::<T>, release::<T>, class.identity()) }
}

unsafe fn retain_reference<T>(reference: &Reference, class: &'static DeclaredReferenceClass)
    -> Result<Arc<T>, CallbackFailure> {
    if !reference.has_class(class.identity()) { return Err(invalid("Unexpected ClipData reference class")); }
    let data = reference.as_ptr().cast::<T>();
    unsafe { Arc::increment_strong_count(data); Ok(Arc::from_raw(data)) }
}

unsafe fn required<'a, T>(value: *const T) -> Result<&'a T, CallbackFailure> {
    unsafe { value.as_ref() }.ok_or_else(native_throwable_sdk::null_pointer_failure)
}

fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn complete(result: Result<(), CallbackFailure>) -> *mut c_void {
    result.err().map_or(ptr::null_mut(), CallbackFailure::into_owned_handle)
}

fn uri(value: &UriReference) -> Result<Arc<crate::native_uri::Uri>, CallbackFailure> {
    if !value.object.has_class(ReferenceClass::URI) { return Err(invalid("Expected an original Uri reference")); }
    Ok(unsafe { crate::native_uri::retain_reference(value) })
}

unsafe fn key<'a>(data: *const u8, length: usize) -> Result<&'a str, CallbackFailure> {
    let bytes = if length == 0 { &[][..] } else { unsafe { std::slice::from_raw_parts(data, length) } };
    std::str::from_utf8(bytes).map_err(CallbackFailure::new)
}

fn extras(intent: &SdkIntent) -> BundleReference {
    lock(intent).extras.get_or_insert_with(BundleReference::new).clone()
}

fn uri_parcelable(uri: Arc<crate::native_uri::Uri>) -> Parcelable {
    unsafe { Parcelable::from_owned(crate::native_uri::parcelable_reference(uri)) }
}

enum Node { Clip(Arc<SdkClip>), Intent(Arc<SdkIntent>) }

impl Node {
    fn key(&self) -> (*const (), bool) {
        match self {
            Self::Clip(clip) => (Arc::as_ptr(clip).cast(), false),
            Self::Intent(intent) => (Arc::as_ptr(intent).cast(), true),
        }
    }
}

fn check_new_edges(from: Node, targets: impl IntoIterator<Item = Node>) -> Result<(), CallbackFailure> {
    let destination = from.key();
    let mut seen = HashSet::new();
    let mut queue: Vec<_> = targets.into_iter().collect();
    while let Some(node) = queue.pop() {
        let key = node.key();
        if key == destination { return Err(invalid("Intent and ClipData references cannot form a cycle")); }
        if !seen.insert(key) { continue; }
        match node {
            Node::Clip(clip) => queue.extend(clip.items().iter()
                .filter_map(|item| item.intent().cloned().map(Node::Intent))),
            Node::Intent(intent) => {
                let state = lock(&intent);
                let mut embedded = vec![&*state];
                while let Some(intent) = embedded.pop() {
                    queue.extend(intent.clip_data.iter().cloned().map(Node::Clip));
                    if let Some(extras) = &intent.extras {
                        extras.visit_resident_intents(|target| queue.push(Node::Intent(Arc::clone(target))));
                    }
                    embedded.extend(intent.selector.as_deref());
                    embedded.extend(intent.original_intent.as_deref());
                }
            }
        }
    }
    Ok(())
}

/// Keeps each original element alive for the same Intent Bundle slot and AIDL body.
/// # Safety
/// The supplied array and key are synchronous loans, with live class-owner references.
// API: M:android.content.Intent#putExtra(String,android.os.Parcelable[])
#[no_mangle]
pub unsafe extern "C" fn native_intent_sdk_put_parcelable_array_extra(intent: *const Reference,
    name: *const u8, name_length: usize, items: *const ParcelableArrayLoan, count: usize, present: bool) -> *mut c_void {
    complete((|| {
        let intent = unsafe { super::loan(intent)? };
        let name = if name.is_null() { None } else { Some(unsafe { key(name, name_length)? }) };
        let items = present.then(|| {
            let loans = if count == 0 { &[][..] } else { unsafe { std::slice::from_raw_parts(items, count) } };
            let mut entries = Vec::with_capacity(loans.len());
            for loan in loans {
                let item = match unsafe { (loan.intent.as_ref(), loan.other.as_ref()) } {
                    (Some(target), None) => Some(ParcelableArrayItem::Intent(unsafe { super::original(target)? })),
                    (None, Some(other)) => Some(ParcelableArrayItem::Other(unsafe { Parcelable::retain(other) })),
                    (None, None) => None,
                    _ => return Err(invalid("Parcelable array slot has two owners")),
                };
                entries.push(item);
            }
            Ok::<Arc<[_]>, CallbackFailure>(entries.into())
        }).transpose()?;
        let existing = lock(&intent).extras.clone();
        if let Some(existing) = existing { existing.unparcel()?; }
        let edit = lock(&OWNERSHIP_EDITS);
        if let Some(items) = &items {
            let targets = items.iter().flatten().filter_map(|item| match item {
                ParcelableArrayItem::Intent(target) => Some(Node::Intent(Arc::clone(target))),
                ParcelableArrayItem::Other(_) => None,
            });
            check_new_edges(Node::Intent(Arc::clone(&intent)), targets)?;
        }
        let retired = extras(&intent).replace_parcelable_array(name, items.clone());
        drop(edit);
        retired.map(drop)
    })())
}

/// Constructs an Item from the original text, optional HTML, Intent and Uri.
/// # Safety
/// The optional inputs are live API loans and output accepts an owned Reference.
// API: C:android.content.ClipData.Item#<init>(CharSequence,String,android.content.Intent,android.net.Uri)
#[no_mangle]
pub unsafe extern "C" fn native_clip_item_sdk_new(text: *const Reference, html: Text,
    intent: *const Reference, uri_input: *const UriReference, output: *mut Reference) -> *mut c_void {
    complete((|| {
        let text = unsafe { text.as_ref() }.map(crate::native_spannable::sdk::resident_from_reference).transpose()?;
        let html = unsafe { html.borrowed() }.map(<[u16]>::to_vec);
        let intent = unsafe { intent.as_ref() }.map(|value| unsafe { super::original(value) }).transpose()?;
        let uri = unsafe { uri_input.as_ref() }.map(uri).transpose()?;
        let item = ClipItem::new(text, html, intent, uri)?;
        unsafe { output.write(issue(Arc::new(item), &ITEM_CLASS)); }
        Ok(())
    })())
}

/// Constructs a ClipData with the original Item and MIME types.
/// # Safety
/// All nonnull inputs are synchronous loans and output accepts an owned Reference.
// API: C:android.content.ClipData#<init>(CharSequence,String[],android.content.ClipData.Item)
#[no_mangle]
pub unsafe extern "C" fn native_clip_data_sdk_new(label: *const Reference,
    mime_types: *const Text, mime_count: usize, item: *const Reference, output: *mut Reference) -> *mut c_void {
    complete((|| {
        let item = unsafe { retain_reference::<SdkItem>(required(item)?, &ITEM_CLASS)? };
        let label = unsafe { label.as_ref() }.map(crate::native_spannable::sdk::resident_from_reference).transpose()?;
        let types = if mime_count == 0 { &[][..] } else { unsafe { std::slice::from_raw_parts(mime_types, mime_count) } };
        let mut description = ClipDescription::default();
        description.label = label;
        description.mime_types = Some(types.iter().map(|text| unsafe { text.borrowed() }.map(<[u16]>::to_vec)).collect());
        let value = ClipData::new(description, vec![item])?;
        unsafe { output.write(issue(Arc::new(value), &CLIP_CLASS)); }
        Ok(())
    })())
}

/// Appends the supplied Item to this same ClipData.
/// # Safety
/// Both references are live synchronous loans from their respective owners.
// API: M:android.content.ClipData#addItem(android.content.ClipData.Item)
#[no_mangle]
pub unsafe extern "C" fn native_clip_data_sdk_add_item(clip: *const Reference, item: *const Reference) -> *mut c_void {
    complete((|| {
        let clip = unsafe { retain_reference::<SdkClip>(required(clip)?, &CLIP_CLASS)? };
        let item = unsafe { retain_reference::<SdkItem>(required(item)?, &ITEM_CLASS)? };
        let _edit = lock(&OWNERSHIP_EDITS);
        if let Some(intent) = item.intent() {
            check_new_edges(Node::Clip(Arc::clone(&clip)), [Node::Intent(Arc::clone(intent))])?;
        }
        clip.add_item(item);
        Ok(())
    })())
}

/// The original Item count.
/// # Safety
/// ClipData is a live loan and the result is writable.
// API: M:android.content.ClipData#getItemCount()
#[no_mangle]
pub unsafe extern "C" fn native_clip_data_sdk_item_count(clip: *const Reference, count: *mut i32) -> *mut c_void {
    complete((|| {
        let clip = unsafe { retain_reference::<SdkClip>(required(clip)?, &CLIP_CLASS)? };
        unsafe { count.write(i32::try_from(clip.len()).map_err(CallbackFailure::new)?); }
        Ok(())
    })())
}

/// Retains the actual Item at this position.
/// # Safety
/// ClipData is a live loan and output accepts an owned Reference.
// API: M:android.content.ClipData#getItemAt(int)
#[no_mangle]
pub unsafe extern "C" fn native_clip_data_sdk_item_at(clip: *const Reference, index: i32, output: *mut Reference) -> *mut c_void {
    complete((|| {
        let clip = unsafe { retain_reference::<SdkClip>(required(clip)?, &CLIP_CLASS)? };
        let item = usize::try_from(index).ok().and_then(|index| clip.item_at(index))
            .ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds(index))?;
        unsafe { output.write(issue(item, &ITEM_CLASS)); }
        Ok(())
    })())
}

/// Retains the Item's nullable original Intent.
/// # Safety
/// Item is a live loan. On success both outputs are exclusive and `present` gates the Reference.
// API: M:android.content.ClipData.Item#getIntent()
#[no_mangle]
pub unsafe extern "C" fn native_clip_item_sdk_intent(item: *const Reference, present: *mut bool,
    output: *mut Reference) -> *mut c_void {
    complete((|| {
        let item = unsafe { retain_reference::<SdkItem>(required(item)?, &ITEM_CLASS)? };
        let value = item.intent().cloned();
        unsafe {
            present.write(value.is_some());
            if let Some(value) = value { output.write(super::issued_reference(value)); }
        }
        Ok(())
    })())
}

/// Retains the Item's nullable original Uri.
/// # Safety
/// Item is a live loan. On success both outputs are exclusive and `present` gates the UriReference.
// API: M:android.content.ClipData.Item#getUri()
#[no_mangle]
pub unsafe extern "C" fn native_clip_item_sdk_uri(item: *const Reference, present: *mut bool,
    output: *mut UriReference) -> *mut c_void {
    complete((|| {
        let item = unsafe { retain_reference::<SdkItem>(required(item)?, &ITEM_CLASS)? };
        let uri = item.uri().cloned();
        unsafe {
            present.write(uri.is_some());
            if let Some(uri) = uri { output.write(crate::native_uri::sdk_reference(uri)); }
        }
        Ok(())
    })())
}

/// Replaces this original Intent's nullable ClipData reference.
/// # Safety
/// Both nonnull references are live synchronous loans.
// API: M:android.content.Intent#setClipData(android.content.ClipData)
#[no_mangle]
pub unsafe extern "C" fn native_intent_sdk_set_clip_data(intent: *const Reference, clip: *const Reference) -> *mut c_void {
    complete((|| {
        let intent = unsafe { super::loan(intent)? };
        let clip = unsafe { clip.as_ref() }.map(|value| unsafe { retain_reference::<SdkClip>(value, &CLIP_CLASS) }).transpose()?;
        let edit = lock(&OWNERSHIP_EDITS);
        if let Some(clip) = &clip {
            check_new_edges(Node::Intent(Arc::clone(&intent)), [Node::Clip(Arc::clone(clip))])?;
        }
        let previous = std::mem::replace(&mut lock(&intent).clip_data, clip);
        drop(edit);
        drop(previous);
        Ok(())
    })())
}

/// Retains this Intent's actual nullable ClipData.
/// # Safety
/// Intent is a live loan and output accepts an owned Reference only when present.
// API: M:android.content.Intent#getClipData()
#[no_mangle]
pub unsafe extern "C" fn native_intent_sdk_clip_data(intent: *const Reference, present: *mut bool,
    output: *mut Reference) -> *mut c_void {
    complete((|| {
        let intent = unsafe { super::loan(intent)? };
        let value = lock(&intent).clip_data.clone();
        unsafe {
            present.write(value.is_some());
            if let Some(value) = value { output.write(issue(value, &CLIP_CLASS)); }
        }
        Ok(())
    })())
}

/// Retains the original nullable Uri as a Parcelable extra of this Intent.
/// # Safety
/// Intent, the key bytes and any Uri are live synchronous inputs.
// API: M:android.content.Intent#putExtra(String,android.os.Parcelable)
#[no_mangle]
pub unsafe extern "C" fn native_intent_sdk_put_uri_extra(intent: *const Reference, name: *const u8,
    length: usize, value: *const UriReference) -> *mut c_void {
    complete((|| {
        let intent = unsafe { super::loan(intent)? };
        let key = unsafe { key(name, length)? };
        let value = unsafe { value.as_ref() }.map(uri).transpose()?.map(uri_parcelable);
        extras(&intent).put_parcelable(Some(key), value)
    })())
}

/// Retains the nullable Uri list as the original Parcelable ArrayList extra.
/// # Safety
/// Intent, name bytes, and all present list elements are live synchronous inputs.
// API: M:android.content.Intent#putParcelableArrayListExtra(String,java.util.ArrayList<?extendsandroid.os.Parcelable>)
#[no_mangle]
pub unsafe extern "C" fn native_intent_sdk_put_uri_list_extra(intent: *const Reference, name: *const u8,
    length: usize, list: *const *const UriReference, count: usize, present: bool) -> *mut c_void {
    complete((|| {
        let intent = unsafe { super::loan(intent)? };
        let key = unsafe { key(name, length)? };
        if !present { return extras(&intent).put_parcelable(Some(key), None); }
        let list = if count == 0 { &[][..] } else { unsafe { std::slice::from_raw_parts(list, count) } };
        let values = list.iter().map(|value| unsafe { value.as_ref() }.map(uri).transpose()
            .map(|uri| uri.map(uri_parcelable).map(Arc::new))).collect::<Result<Vec<_>, _>>()?;
        extras(&intent).put_parcelable_array_list(Some(key), values)
    })())
}
